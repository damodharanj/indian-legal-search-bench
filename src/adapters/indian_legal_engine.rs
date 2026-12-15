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

const DEFAULT_BASE_URL: &str = "http://127.0.0.1:8080";
const MAX_RETRIES: u32 = 2;

/// Adapter for `indian-legal-pipeline-digest` (`indian-legal-engine` / `mcp-indian-law`).
///
/// Works against both a local instance (`http://127.0.0.1:8080`) and a hosted
/// deployment via `INDIAN_LEGAL_ENGINE_URL` + optional `INDIAN_LEGAL_ENGINE_API_KEY`.
pub struct IndianLegalEngineProvider {
    client: Client,
    base_url: String,
    api_key: Option<String>,
    telemetry: TelemetryClient,
    per_call_inr: f64,
}

impl IndianLegalEngineProvider {
    pub fn from_env(telemetry: TelemetryClient) -> anyhow::Result<Self> {
        let base_url = std::env::var("INDIAN_LEGAL_ENGINE_URL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_string())
            .trim_end_matches('/')
            .to_string();
        let api_key = std::env::var("INDIAN_LEGAL_ENGINE_API_KEY")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let per_call_inr = std::env::var("INDIAN_LEGAL_ENGINE_PER_CALL_INR")
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self {
            client,
            base_url,
            api_key,
            telemetry,
            per_call_inr,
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
    ) -> Result<(StatusCode, Value), ProviderError> {
        let url = format!("{}{endpoint}", self.base_url);
        let mut last_err: Option<ProviderError> = None;

        for attempt in 0..=MAX_RETRIES {
            let started = Instant::now();
            let mut req = self.client.request(Method::GET, &url);
            if let Some(key) = &self.api_key {
                req = req.bearer_auth(key);
            }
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
                        tokio::time::sleep(Duration::from_millis(200 * 2u64.pow(attempt))).await;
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

            let _ = self.telemetry.record_call(CallRecord {
                provider: self.name().to_string(),
                track: Track::Direct,
                task_id: Some(task_id.to_string()),
                endpoint: endpoint.to_string(),
                http_status: status.as_u16(),
                retry_count: attempt,
                ttfb_ms,
                total_latency_ms: total_ms,
                raw_billing_units: if status.is_success() {
                    self.per_call_inr
                } else {
                    0.0
                },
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
                    let wait_ms = if status == StatusCode::TOO_MANY_REQUESTS {
                        2000 * 2u64.pow(attempt)
                    } else {
                        500 * 2u64.pow(attempt)
                    };
                    tokio::time::sleep(Duration::from_millis(wait_ms)).await;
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

        Err(last_err.unwrap_or_else(|| ProviderError::Internal(anyhow::anyhow!("exhausted retries"))))
    }

    fn is_repealed_status(val: &Value) -> bool {
        if val.get("repealed").and_then(|v| v.as_bool()).unwrap_or(false) {
            return true;
        }
        val.get("status")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case("repealed"))
            .unwrap_or(false)
    }

    /// Format `(act_name, section)` into a clean citation string accepted by `/api/v1/resolve`.
    fn format_resolve_citation(act: &str, sec: &str) -> String {
        let lower = act.to_lowercase();
        let short = if lower.contains("indian penal code") {
            "IPC"
        } else if lower.contains("bharatiya nyaya sanhita") {
            "BNS"
        } else if lower.contains("code of criminal procedure") {
            "CrPC"
        } else if lower.contains("bharatiya nagarik suraksha") {
            "BNSS"
        } else if lower.contains("indian evidence act") {
            "IEA"
        } else if lower.contains("bharatiya sakshya") {
            "BSA"
        } else if lower.contains("digital personal data protection") {
            "DPDP Act"
        } else if lower.contains("constitution of india") {
            return format!("Article {sec}");
        } else {
            return format!("{act} {sec}");
        };
        format!("{short} {sec}")
    }
}

#[async_trait]
impl LegalProvider for IndianLegalEngineProvider {
    fn name(&self) -> &str {
        "indian_legal_engine"
    }

    fn capabilities(&self) -> BTreeSet<Capability> {
        [Capability::Legislation, Capability::Mcp]
            .into_iter()
            .collect()
    }

    async fn search_statutes(
        &self,
        task_id: &str,
        req: StatuteQuery,
    ) -> Result<Artifact, ProviderError> {
        // 1. Prefer deterministic `/api/v1/resolve` when act_name + section are supplied.
        if let (Some(act), Some(sec)) = (&req.act_name, &req.section) {
            let citation = Self::format_resolve_citation(act, sec);
            let (status, resp) = self
                .send_get(task_id, "/api/v1/resolve", &[("citation", citation.clone())])
                .await?;
            if status == StatusCode::NOT_FOUND
                || status == StatusCode::BAD_REQUEST
                || resp.get("not_found").and_then(|v| v.as_bool()).unwrap_or(false)
            {
                return Ok(Artifact {
                    task_id: task_id.to_string(),
                    provider: self.name().to_string(),
                    track: Track::Direct,
                    status: ArtifactStatus::NotFound,
                    payload: json!({
                        "target_act": act,
                        "target_section": sec,
                        "statutory_text": ""
                    }),
                    sources: vec![],
                });
            }
            // Do not fall back to fuzzy BM25 search when an explicit (act, section) citation fails to resolve.
            if !status.is_success() {
                return Err(ProviderError::Http {
                    provider: self.name().to_string(),
                    status: status.as_u16(),
                    message: resp.to_string(),
                });
            }
            if status.is_success() {
                let is_repealed = Self::is_repealed_status(&resp);
                let act_id = resp.get("act_id").and_then(|v| v.as_str()).unwrap_or("");
                let sec_num = resp
                    .get("section_number")
                    .or_else(|| resp.get("section"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(sec);
                let mut act_title = resp
                    .get("act_name")
                    .or_else(|| resp.get("act_title"))
                    .or_else(|| resp.get("title"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(act)
                    .to_string();
                let mut text = resp
                    .get("body")
                    .or_else(|| resp.get("content"))
                    .or_else(|| resp.get("snippet"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let mut offence_meta = resp.get("offence_meta").cloned().unwrap_or(Value::Null);
                let mut effective_date = resp
                    .get("effective_date")
                    .or_else(|| resp.get("enacted_date"))
                    .cloned()
                    .unwrap_or(Value::Null);

                // Follow pointer to fetch full section text when /resolve omits body.
                if text.is_empty() && !act_id.is_empty() && !sec_num.is_empty() {
                    let sec_ep = format!("/api/v1/statutes/{act_id}/sections/{sec_num}");
                    if let Ok((sec_status, sec_resp)) = self.send_get(task_id, &sec_ep, &[]).await {
                        if sec_status.is_success() {
                            if let Some(t) = sec_resp
                                .get("body")
                                .or_else(|| sec_resp.get("content"))
                                .or_else(|| sec_resp.get("text"))
                                .and_then(|v| v.as_str())
                            {
                                text = t.to_string();
                            }
                            if let Some(name) = sec_resp
                                .get("act_name")
                                .or_else(|| sec_resp.get("act_title"))
                                .and_then(|v| v.as_str())
                            {
                                act_title = name.to_string();
                            }
                            if offence_meta.is_null() {
                                offence_meta = sec_resp
                                    .get("offence_meta")
                                    .or_else(|| sec_resp.get("metadata").and_then(|m| m.get("offence_meta")))
                                    .cloned()
                                    .unwrap_or(Value::Null);
                            }
                            if effective_date.is_null() {
                                effective_date = sec_resp
                                    .get("effective_date")
                                    .or_else(|| sec_resp.get("enacted_date"))
                                    .cloned()
                                    .unwrap_or(Value::Null);
                            }
                        }
                    }
                }

                return Ok(Artifact {
                    task_id: task_id.to_string(),
                    provider: self.name().to_string(),
                    track: Track::Direct,
                    status: if is_repealed {
                        ArtifactStatus::Repealed
                    } else {
                        ArtifactStatus::Found
                    },
                    payload: json!({
                        "target_act": act_title,
                        "target_section": sec_num,
                        "state": req.state,
                        "statutory_text": text,
                        "is_repealed": is_repealed,
                        "effective_date": effective_date,
                        "offence_meta": offence_meta,
                        "successor_citations": resp.get("successor_citations").cloned().unwrap_or(json!([]))
                    }),
                    sources: vec![SourceRef {
                        uri: format!("{}/api/v1/resolve?citation={citation}", self.base_url),
                        citation,
                        retrieved_at: Utc::now(),
                    }],
                });
            }
        }

        // 2. Fallback to BM25 `/api/v1/search`.
        let q = match &req.act_name {
            Some(act) if !req.query.to_lowercase().contains(&act.to_lowercase()) => {
                format!("{act} {}", req.query)
            }
            _ => req.query.clone(),
        };
        let (status, resp) = self
            .send_get(
                task_id,
                "/api/v1/search",
                &[("q", q.clone()), ("limit", "5".to_string())],
            )
            .await?;
        if status == StatusCode::NOT_FOUND {
            return Ok(Artifact {
                task_id: task_id.to_string(),
                provider: self.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::NotFound,
                payload: json!({ "statutory_text": "" }),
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
            .get("results")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if results.is_empty() {
            return Ok(Artifact {
                task_id: task_id.to_string(),
                provider: self.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::NotFound,
                payload: json!({ "statutory_text": "" }),
                sources: vec![],
            });
        }

        let top = &results[0];
        let is_repealed = Self::is_repealed_status(top);
        let act_id = top.get("act_id").and_then(|v| v.as_str()).unwrap_or("");
        let act_title = top
            .get("act_title")
            .or_else(|| top.get("title"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let sec_num = top
            .get("section_number")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let snippet = top
            .get("snippet")
            .or_else(|| top.get("body"))
            .and_then(|v| v.as_str())
            .unwrap_or("");

        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: if is_repealed {
                ArtifactStatus::Repealed
            } else {
                ArtifactStatus::Found
            },
            payload: json!({
                "target_act": act_title,
                "target_section": sec_num,
                "state": req.state,
                "statutory_text": snippet,
                "is_repealed": is_repealed,
                "act_id": act_id
            }),
            sources: vec![SourceRef {
                uri: format!("{}/api/v1/statutes/{act_id}/sections/{sec_num}", self.base_url),
                citation: format!("{act_title}, s. {sec_num}"),
                retrieved_at: Utc::now(),
            }],
        })
    }

    async fn map_criminal_code(
        &self,
        task_id: &str,
        req: CodeMapQuery,
    ) -> Result<Artifact, ProviderError> {
        let citation = format!("{} {}", req.source_code, req.source_section);
        let (status, resp) = self
            .send_get(task_id, "/api/v1/resolve", &[("citation", citation.clone())])
            .await?;
        if status == StatusCode::NOT_FOUND
            || resp.get("not_found").and_then(|v| v.as_bool()).unwrap_or(false)
        {
            return Ok(Artifact {
                task_id: task_id.to_string(),
                provider: self.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::NotFound,
                payload: json!({ "statutory_text": "" }),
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

        let succ = resp
            .get("successor_citations")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first());
        let target_act_id = succ
            .and_then(|s| s.get("act_id"))
            .or_else(|| resp.get("act_id"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let target_act = succ
            .and_then(|s| s.get("act_name").or_else(|| s.get("act_title")).or_else(|| s.get("act")))
            .or_else(|| resp.get("act_name"))
            .or_else(|| resp.get("act_title"))
            .and_then(|v| v.as_str())
            .unwrap_or(&req.target_code);
        let target_section = succ
            .and_then(|s| s.get("section_number").or_else(|| s.get("section")))
            .or_else(|| resp.get("section_number"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let mut text = resp
            .get("body")
            .or_else(|| resp.get("content"))
            .or_else(|| resp.get("snippet"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let mut offence_meta = resp.get("offence_meta").cloned().unwrap_or(Value::Null);

        if text.is_empty() && !target_act_id.is_empty() && !target_section.is_empty() {
            let sec_ep = format!("/api/v1/statutes/{target_act_id}/sections/{target_section}");
            if let Ok((sec_status, sec_resp)) = self.send_get(task_id, &sec_ep, &[]).await {
                if sec_status.is_success() {
                    if let Some(t) = sec_resp
                        .get("body")
                        .or_else(|| sec_resp.get("content"))
                        .or_else(|| sec_resp.get("text"))
                        .and_then(|v| v.as_str())
                    {
                        text = t.to_string();
                    }
                    if offence_meta.is_null() {
                        offence_meta = sec_resp
                            .get("offence_meta")
                            .or_else(|| sec_resp.get("metadata").and_then(|m| m.get("offence_meta")))
                            .cloned()
                            .unwrap_or(Value::Null);
                    }
                }
            }
        }

        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Found,
            payload: json!({
                "source_code": req.source_code,
                "source_section": req.source_section,
                "target_act": target_act,
                "target_section": target_section,
                "statutory_text": text,
                "is_repealed": false,
                "offence_meta": offence_meta,
                "raw": resp
            }),
            sources: vec![SourceRef {
                uri: format!("{}/api/v1/resolve?citation={citation}", self.base_url),
                citation: format!("{target_act}, s. {target_section}"),
                retrieved_at: Utc::now(),
            }],
        })
    }

    async fn search_cases(
        &self,
        task_id: &str,
        _req: CaseSearchQuery,
    ) -> Result<Artifact, ProviderError> {
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Unsupported,
            payload: json!({ "reason": "indian_legal_engine covers statutory law only (no case law corpus)" }),
            sources: vec![],
        })
    }

    async fn get_case_document(
        &self,
        task_id: &str,
        _doc_id: &str,
        _include_citations: bool,
    ) -> Result<Artifact, ProviderError> {
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Unsupported,
            payload: json!({ "reason": "indian_legal_engine covers statutory law only (no case law corpus)" }),
            sources: vec![],
        })
    }

    async fn lookup_docket(
        &self,
        task_id: &str,
        _req: DocketQuery,
    ) -> Result<Artifact, ProviderError> {
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Unsupported,
            payload: json!({ "reason": "indian_legal_engine covers statutory law only (no live eCourts dockets)" }),
            sources: vec![],
        })
    }
}
