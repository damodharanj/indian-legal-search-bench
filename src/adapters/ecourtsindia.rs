use crate::adapters::{
    CallRecord, CaseSearchQuery, CodeMapQuery, DocketQuery, LegalProvider, ProviderError,
    StatuteQuery, TelemetryClient,
};
use crate::schema::{Artifact, ArtifactStatus, Capability, SourceRef, Track};
use async_trait::async_trait;
use chrono::Utc;
use reqwest::{Client, Method, StatusCode};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

const DEFAULT_BASE_URL: &str = "https://webapi.ecourtsindia.com";
const MAX_RETRIES: u32 = 3;

/// Live eCourtsIndia adapter (`https://webapi.ecourtsindia.com`).
///
/// Uses configured per-endpoint INR pricing (PAYG or Enterprise via `ECOURTSINDIA_TIER`).
pub struct EcourtsIndiaProvider {
    client: Client,
    base_url: String,
    api_key: String,
    telemetry: TelemetryClient,
    case_search_inr: f64,
    case_detail_inr: f64,
}

impl EcourtsIndiaProvider {
    pub fn from_env(telemetry: TelemetryClient) -> anyhow::Result<Self> {
        let api_key = std::env::var("ECOURTSINDIA_API_KEY")
            .map_err(|_| anyhow::anyhow!("ECOURTSINDIA_API_KEY not set in environment / .env"))?;
        if api_key.trim().is_empty() {
            anyhow::bail!("ECOURTSINDIA_API_KEY is empty");
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self {
            client,
            base_url: DEFAULT_BASE_URL.to_string(),
            api_key,
            telemetry,
            case_search_inr: 0.60,
            case_detail_inr: 1.50,
        })
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        self
    }

    async fn send_get(
        &self,
        task_id: &str,
        endpoint: &str,
        query: &[(&str, String)],
        call_cost_inr: f64,
    ) -> Result<(StatusCode, Value), ProviderError> {
        let url = format!("{}{endpoint}", self.base_url);
        let mut last_err: Option<ProviderError> = None;

        for attempt in 0..=MAX_RETRIES {
            let started = Instant::now();
            let mut req = self
                .client
                .request(Method::GET, &url)
                .bearer_auth(&self.api_key);
            if !query.is_empty() {
                req = req.query(query);
            }

            let resp = match req.send().await {
                Ok(r) => r,
                Err(err) => {
                    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                    let _ = self.telemetry.record_call(CallRecord {
                        provider: self.name().to_string(),
                        track: Track::Direct,
                        task_id: Some(task_id.to_string()),
                        endpoint: endpoint.to_string(),
                        http_status: 0,
                        retry_count: attempt,
                        ttfb_ms: elapsed_ms,
                        total_latency_ms: elapsed_ms,
                        raw_billing_units: 0.0,
                        unit_currency: "INR".to_string(),
                        llm_model: None,
                        input_tokens: None,
                        cached_tokens: None,
                        reasoning_tokens: None,
                        output_tokens: None,
                        llm_cost_inr: None,
                    });
                    last_err = Some(if err.is_timeout() {
                        ProviderError::Timeout {
                            ms: elapsed_ms as u64,
                        }
                    } else {
                        ProviderError::Internal(anyhow::anyhow!(err))
                    });
                    if attempt < MAX_RETRIES {
                        tokio::time::sleep(Duration::from_millis(250 * 2u64.pow(attempt))).await;
                        continue;
                    }
                    return Err(last_err.unwrap());
                }
            };

            let status = resp.status();
            let ttfb_ms = started.elapsed().as_secs_f64() * 1000.0;
            let raw_text = resp.text().await.unwrap_or_default();
            let total_ms = started.elapsed().as_secs_f64() * 1000.0;
            let parsed: Value = serde_json::from_str(&raw_text)
                .unwrap_or_else(|_| json!({ "raw": raw_text }));

            let billed = if status.is_success() {
                call_cost_inr
            } else {
                0.0
            };

            let _ = self.telemetry.record_call(CallRecord {
                provider: self.name().to_string(),
                track: Track::Direct,
                task_id: Some(task_id.to_string()),
                endpoint: endpoint.to_string(),
                http_status: status.as_u16(),
                retry_count: attempt,
                ttfb_ms,
                total_latency_ms: total_ms,
                raw_billing_units: billed,
                unit_currency: "INR".to_string(),
                llm_model: None,
                input_tokens: None,
                cached_tokens: None,
                reasoning_tokens: None,
                output_tokens: None,
                llm_cost_inr: None,
            });

            if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
                if attempt < MAX_RETRIES {
                    tokio::time::sleep(Duration::from_millis(400 * 2u64.pow(attempt))).await;
                    continue;
                }
                if status == StatusCode::TOO_MANY_REQUESTS {
                    return Err(ProviderError::RateLimited {
                        provider: self.name().to_string(),
                    });
                }
                return Err(ProviderError::Http {
                    provider: self.name().to_string(),
                    status: status.as_u16(),
                    message: raw_text,
                });
            }

            return Ok((status, parsed));
        }

        Err(last_err.unwrap_or_else(|| {
            ProviderError::Internal(anyhow::anyhow!("exhausted retries"))
        }))
    }
}

fn latest_date_from_case(case: &Value) -> Option<String> {
    case.get("nextHearingDate")
        .or_else(|| case.get("decisionDate"))
        .or_else(|| case.get("registrationDate"))
        .or_else(|| case.get("filingDate"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

#[async_trait]
impl LegalProvider for EcourtsIndiaProvider {
    fn name(&self) -> &str {
        "ecourtsindia"
    }

    fn capabilities(&self) -> BTreeSet<Capability> {
        [
            Capability::Legislation,
            Capability::Dockets,
            Capability::Tribunals,
            Capability::Mcp,
        ]
        .into_iter()
        .collect()
    }

    async fn search_statutes(
        &self,
        task_id: &str,
        _req: StatuteQuery,
    ) -> Result<Artifact, ProviderError> {
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Unsupported,
            payload: json!({ "reason": "statute full-text search endpoint not yet wired for ecourtsindia" }),
            sources: vec![],
        })
    }

    async fn map_criminal_code(
        &self,
        task_id: &str,
        _req: CodeMapQuery,
    ) -> Result<Artifact, ProviderError> {
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Unsupported,
            payload: json!({ "reason": "criminal code mapping endpoint not supported by ecourtsindia adapter" }),
            sources: vec![],
        })
    }

    async fn search_cases(
        &self,
        task_id: &str,
        req: CaseSearchQuery,
    ) -> Result<Artifact, ProviderError> {
        // eCourtsIndia indexes court dockets by CNR / party name, not Supreme Court neutral-citation judgment texts.
        if req.neutral_citation.is_some() {
            return Ok(Artifact {
                task_id: task_id.to_string(),
                provider: self.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::Unsupported,
                payload: json!({ "reason": "ecourtsindia is a docket API and does not resolve neutral-citation judgment texts" }),
                sources: vec![],
            });
        }
        let q = req.query.clone();
        let (status, resp) = self
            .send_get(
                task_id,
                "/api/partner/v2/search",
                &[("query", q.clone()), ("pageSize", "3".to_string())],
                self.case_search_inr,
            )
            .await?;

        if status == StatusCode::NOT_FOUND {
            return Ok(Artifact {
                task_id: task_id.to_string(),
                provider: self.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::NotFound,
                payload: json!({ "judgment_text": "" }),
                sources: vec![],
            });
        }
        if !status.is_success() {
            return Err(ProviderError::Http {
                provider: self.name().to_string(),
                status: status.as_u16(),
                message: resp.to_string(),
            });
        }

        let results = resp
            .pointer("/data/results")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if results.is_empty() {
            return Ok(Artifact {
                task_id: task_id.to_string(),
                provider: self.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::NotFound,
                payload: json!({ "judgment_text": "" }),
                sources: vec![],
            });
        }

        let top = &results[0];
        let cnr = top.get("cnr").and_then(|v| v.as_str()).unwrap_or("");
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Found,
            payload: json!({
                "cnr": cnr,
                "court": top.get("courtName").cloned().unwrap_or(Value::Null),
                "judgment_date": top.get("decisionDate").cloned().unwrap_or(Value::Null),
                "bench": top.get("judges").cloned().unwrap_or(json!([])),
                "judgment_text": top.get("aiKeywords").map(|v| v.to_string()).unwrap_or_default(),
                "citations": []
            }),
            sources: vec![SourceRef {
                uri: format!("{}/api/partner/case/{cnr}", self.base_url),
                citation: cnr.to_string(),
                retrieved_at: Utc::now(),
            }],
        })
    }

    async fn get_case_document(
        &self,
        task_id: &str,
        doc_id: &str,
        _include_citations: bool,
    ) -> Result<Artifact, ProviderError> {
        let endpoint = format!("/api/partner/case/{doc_id}");
        let (status, resp) = self
            .send_get(task_id, &endpoint, &[], self.case_detail_inr)
            .await?;
        if status == StatusCode::NOT_FOUND {
            return Ok(Artifact {
                task_id: task_id.to_string(),
                provider: self.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::NotFound,
                payload: json!({ "cnr": doc_id, "judgment_text": "" }),
                sources: vec![],
            });
        }
        if !status.is_success() {
            return Err(ProviderError::Http {
                provider: self.name().to_string(),
                status: status.as_u16(),
                message: resp.to_string(),
            });
        }
        let case = resp
            .pointer("/data/courtCaseData")
            .cloned()
            .unwrap_or(resp);
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Found,
            payload: case,
            sources: vec![SourceRef {
                uri: format!("{}{endpoint}", self.base_url),
                citation: doc_id.to_string(),
                retrieved_at: Utc::now(),
            }],
        })
    }

    async fn lookup_docket(
        &self,
        task_id: &str,
        req: DocketQuery,
    ) -> Result<Artifact, ProviderError> {
        if let Some(cnr) = &req.cnr {
            let endpoint = format!("/api/partner/case/{cnr}");
            let (status, resp) = self
                .send_get(task_id, &endpoint, &[], self.case_detail_inr)
                .await?;
            if status == StatusCode::NOT_FOUND || status == StatusCode::BAD_REQUEST {
                return Ok(Artifact {
                    task_id: task_id.to_string(),
                    provider: self.name().to_string(),
                    track: Track::Direct,
                    status: ArtifactStatus::NotFound,
                    payload: json!({ "cnr": cnr }),
                    sources: vec![],
                });
            }
            if !status.is_success() {
                return Err(ProviderError::Http {
                    provider: self.name().to_string(),
                    status: status.as_u16(),
                    message: resp.to_string(),
                });
            }
            let case = resp
                .pointer("/data/courtCaseData")
                .cloned()
                .unwrap_or_default();
            if case.is_null() {
                return Ok(Artifact {
                    task_id: task_id.to_string(),
                    provider: self.name().to_string(),
                    track: Track::Direct,
                    status: ArtifactStatus::NotFound,
                    payload: json!({ "cnr": cnr }),
                    sources: vec![],
                });
            }
            let petitioners = case
                .get("petitioners")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
            let respondents = case
                .get("respondents")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
            return Ok(Artifact {
                task_id: task_id.to_string(),
                provider: self.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::Found,
                payload: json!({
                    "cnr": case.get("cnr").and_then(|v| v.as_str()).unwrap_or(cnr),
                    "party_name": format!("{petitioners} v. {respondents}"),
                    "court": case.get("courtName").or(case.get("state")).cloned().unwrap_or(Value::Null),
                    "tribunal": req.tribunal,
                    "latest_order_date": latest_date_from_case(&case),
                    "case_status": case.get("caseStatus").cloned().unwrap_or(Value::Null)
                }),
                sources: vec![SourceRef {
                    uri: format!("{}{endpoint}", self.base_url),
                    citation: cnr.clone(),
                    retrieved_at: Utc::now(),
                }],
            });
        }

        let query_str = req.party_name.clone().unwrap_or_default();
        let (status, resp) = self
            .send_get(
                task_id,
                "/api/partner/v2/search",
                &[("query", query_str), ("pageSize", "3".to_string())],
                self.case_search_inr,
            )
            .await?;
        if status == StatusCode::NOT_FOUND {
            return Ok(Artifact {
                task_id: task_id.to_string(),
                provider: self.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::NotFound,
                payload: json!({}),
                sources: vec![],
            });
        }
        if !status.is_success() {
            return Err(ProviderError::Http {
                provider: self.name().to_string(),
                status: status.as_u16(),
                message: resp.to_string(),
            });
        }
        let results = resp
            .pointer("/data/results")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if results.is_empty() {
            return Ok(Artifact {
                task_id: task_id.to_string(),
                provider: self.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::NotFound,
                payload: json!({}),
                sources: vec![],
            });
        }
        let top = &results[0];
        let cnr = top.get("cnr").and_then(|v| v.as_str()).unwrap_or("");
        let petitioners = top
            .get("petitioners")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        let respondents = top
            .get("respondents")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Found,
            payload: json!({
                "cnr": cnr,
                "party_name": format!("{petitioners} v. {respondents}"),
                "court": top.get("courtName").cloned().unwrap_or(Value::Null),
                "tribunal": req.tribunal,
                "latest_order_date": latest_date_from_case(top),
                "case_status": top.get("caseStatus").cloned().unwrap_or(Value::Null)
            }),
            sources: vec![SourceRef {
                uri: format!("{}/api/partner/case/{cnr}", self.base_url),
                citation: cnr.to_string(),
                retrieved_at: Utc::now(),
            }],
        })
    }
}
