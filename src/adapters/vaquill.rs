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

const DEFAULT_BASE_URL: &str = "https://api.vaquill.ai/api/v1";
const DEFAULT_DOLLAR_PER_CREDIT: f64 = 0.01;
const MAX_RETRIES: u32 = 3;

/// Live Vaquill AI adapter (`https://api.vaquill.ai/api/v1`).
///
/// Uses live credit pricing from `GET /in/api-credits/pricing` and exact
/// `creditsConsumed` values returned on every metered API response.
pub struct VaquillProvider {
    client: Client,
    base_url: String,
    api_key: String,
    telemetry: TelemetryClient,
    dollar_per_credit: f64,
}

impl VaquillProvider {
    pub fn from_env(telemetry: TelemetryClient) -> anyhow::Result<Self> {
        let api_key = std::env::var("VAQUILL_API_KEY")
            .map_err(|_| anyhow::anyhow!("VAQUILL_API_KEY not set in environment / .env"))?;
        if api_key.trim().is_empty() {
            anyhow::bail!("VAQUILL_API_KEY is empty");
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self {
            client,
            base_url: DEFAULT_BASE_URL.to_string(),
            api_key,
            telemetry,
            dollar_per_credit: DEFAULT_DOLLAR_PER_CREDIT,
        })
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        self
    }

    /// Fetch live `dollarPerCredit` from the free `/in/api-credits/pricing` endpoint.
    pub async fn refresh_pricing(&mut self) -> Result<f64, ProviderError> {
        let (status, body) = self
            .send_json(None, Method::GET, "/in/api-credits/pricing", None, &[])
            .await?;
        if status.is_success() {
            if let Some(dpc) = body.get("dollarPerCredit").and_then(|v| v.as_f64()) {
                self.dollar_per_credit = dpc;
            }
            return Ok(self.dollar_per_credit);
        }
        Err(ProviderError::Http {
            provider: self.name().to_string(),
            status: status.as_u16(),
            message: body.to_string(),
        })
    }

    async fn send_json(
        &self,
        task_id: Option<&str>,
        method: Method,
        endpoint: &str,
        json_body: Option<Value>,
        query: &[(&str, String)],
    ) -> Result<(StatusCode, Value), ProviderError> {
        let url = format!("{}{endpoint}", self.base_url);
        let mut last_err: Option<ProviderError> = None;

        for attempt in 0..=MAX_RETRIES {
            let started = Instant::now();
            let mut req = self
                .client
                .request(method.clone(), &url)
                .bearer_auth(&self.api_key);
            if !query.is_empty() {
                req = req.query(query);
            }
            if let Some(b) = &json_body {
                req = req.json(b);
            }

            let resp = match req.send().await {
                Ok(r) => r,
                Err(err) => {
                    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                    let _ = self.telemetry.record_call(CallRecord {
                        provider: self.name().to_string(),
                        track: Track::Direct,
                        task_id: task_id.map(str::to_string),
                        endpoint: endpoint.to_string(),
                        http_status: 0,
                        retry_count: attempt,
                        ttfb_ms: elapsed_ms,
                        total_latency_ms: elapsed_ms,
                        raw_billing_units: 0.0,
                        unit_currency: "USD".to_string(),
                        llm_model: None,
                        input_tokens: None,
                        cached_tokens: None,
                        reasoning_tokens: None,
                        output_tokens: None,
                        llm_cost_inr: None,
                    });
                    if err.is_timeout() {
                        last_err = Some(ProviderError::Timeout {
                            ms: elapsed_ms as u64,
                        });
                    } else {
                        last_err = Some(ProviderError::Internal(anyhow::anyhow!(err)));
                    }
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

            let credits = parsed
                .get("creditsConsumed")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let usd_cost = credits * self.dollar_per_credit;

            let _ = self.telemetry.record_call(CallRecord {
                provider: self.name().to_string(),
                track: Track::Direct,
                task_id: task_id.map(str::to_string),
                endpoint: endpoint.to_string(),
                http_status: status.as_u16(),
                retry_count: attempt,
                ttfb_ms,
                total_latency_ms: total_ms,
                raw_billing_units: usd_cost,
                unit_currency: "USD".to_string(),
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

        Err(last_err.unwrap_or_else(|| {
            ProviderError::Internal(anyhow::anyhow!("exhausted retries"))
        }))
    }
}

#[async_trait]
impl LegalProvider for VaquillProvider {
    fn name(&self) -> &str {
        "vaquill"
    }

    fn capabilities(&self) -> BTreeSet<Capability> {
        [
            Capability::Legislation,
            Capability::Caselaw,
            Capability::Tribunals,
            Capability::Mcp,
        ]
        .into_iter()
        .collect()
    }

    async fn search_statutes(
        &self,
        task_id: &str,
        req: StatuteQuery,
    ) -> Result<Artifact, ProviderError> {
        let q = match &req.act_name {
            Some(act) if !req.query.to_lowercase().contains(&act.to_lowercase()) => {
                if let Some(sec) = &req.section {
                    format!("{act} section {sec} {}", req.query)
                } else {
                    format!("{act} {}", req.query)
                }
            }
            _ => req.query.clone(),
        };
        let mut body = json!({
            "query": q,
        });
        if let Some(state) = &req.state {
            body["state"] = Value::String(state.clone());
        }

        let (status, resp) = self
            .send_json(Some(task_id), Method::POST, "/in/acts/search", Some(body), &[])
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
                payload: json!({
                    "target_act": req.act_name,
                    "target_section": req.section,
                    "statutory_text": ""
                }),
                sources: vec![],
            });
        }

        let top = &results[0];
        let act_status = top
            .get("actStatus")
            .and_then(|v| v.as_str())
            .unwrap_or("in_force");
        let is_repealed = act_status.eq_ignore_ascii_case("repealed");
        let title = top.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let section_num = top
            .get("sectionNumber")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let act_id = top.get("actId").and_then(|v| v.as_str()).unwrap_or("");
        let content = top.get("content").and_then(|v| v.as_str()).unwrap_or("");
        let state = top.get("state").cloned().unwrap_or(Value::Null);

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
                "target_act": title,
                "target_section": section_num,
                "state": state,
                "statutory_text": content,
                "is_repealed": is_repealed,
                "act_id": act_id
            }),
            sources: vec![SourceRef {
                uri: format!("{}/in/acts/{act_id}/sections/{section_num}", self.base_url),
                citation: format!("{title}, s. {section_num}"),
                retrieved_at: Utc::now(),
            }],
        })
    }

    async fn map_criminal_code(
        &self,
        task_id: &str,
        req: CodeMapQuery,
    ) -> Result<Artifact, ProviderError> {
        let code = req.source_code.to_lowercase();
        let endpoint = format!("/in/acts/corresponding-provisions/{code}");
        let query = vec![("section", req.source_section.clone())];

        let (status, resp) = self
            .send_json(Some(task_id), Method::GET, &endpoint, None, &query)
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

        let first_row = resp
            .get("results")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first());
        let raw_target_act = resp
            .get("newAct")
            .or_else(|| resp.get("targetAct"))
            .or_else(|| resp.get("correspondingAct"))
            .or_else(|| first_row.and_then(|r| r.get("newAct")))
            .and_then(|v| v.as_str())
            .unwrap_or(&req.target_code);
        let target_act = match raw_target_act.to_uppercase().as_str() {
            "BNS" => "Bharatiya Nyaya Sanhita, 2023",
            "BNSS" => "Bharatiya Nagarik Suraksha Sanhita, 2023",
            "BSA" => "Bharatiya Sakshya Adhiniyam, 2023",
            "IPC" => "Indian Penal Code, 1860",
            "CRPC" => "Code of Criminal Procedure, 1973",
            "IEA" => "Indian Evidence Act, 1872",
            _ => raw_target_act,
        };
        let raw_sec = first_row
            .and_then(|r| r.get("newSection"))
            .or_else(|| resp.get("targetSection"))
            .or_else(|| resp.get("correspondingSection"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        // Strip trailing subsection like "103(1)" -> "103" for base section comparison.
        let target_section = raw_sec.split('(').next().unwrap_or(raw_sec).trim();
        let mut text = first_row
            .and_then(|r| r.get("subject"))
            .or_else(|| resp.get("content"))
            .or_else(|| resp.get("text"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        // Fetch full statutory section text for parity with ILE's pointer follow-up.
        if !target_section.is_empty() {
            let search_body = json!({
                "query": format!("{target_act} section {target_section} {text}")
            });
            if let Ok((s_status, s_resp)) = self
                .send_json(Some(task_id), Method::POST, "/in/acts/search", Some(search_body), &[])
                .await
            {
                if s_status.is_success() {
                    if let Some(arr) = s_resp.get("results").and_then(|v| v.as_array()) {
                        let matching = arr.iter().find(|item| {
                            item.get("sectionNumber")
                                .and_then(|v| v.as_str())
                                .map(|sn| sn.split('(').next().unwrap_or(sn).trim() == target_section)
                                .unwrap_or(false)
                        }).or_else(|| arr.first());
                        if let Some(m) = matching {
                            if let Some(full_txt) = m.get("content").and_then(|v| v.as_str()) {
                                text = format!("{text}\n{full_txt}");
                            }
                        }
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
                "raw": resp
            }),
            sources: vec![SourceRef {
                uri: format!("{}{endpoint}", self.base_url),
                citation: format!("{target_act}, s. {target_section}"),
                retrieved_at: Utc::now(),
            }],
        })
    }

    async fn search_cases(
        &self,
        task_id: &str,
        req: CaseSearchQuery,
    ) -> Result<Artifact, ProviderError> {
        // Helper to normalize court object `{ "name": "Supreme Court of India", ... }` to string.
        fn extract_court(v: &Value) -> Value {
            match v.get("court") {
                Some(Value::String(s)) => Value::String(s.clone()),
                Some(Value::Object(map)) => map
                    .get("name")
                    .and_then(|n| n.as_str())
                    .map(|s| Value::String(s.to_string()))
                    .unwrap_or(Value::Null),
                _ => Value::Null,
            }
        }

        // Helper to extract neutral citation from `neutralCitation` or normalized `caseId` (e.g. `2017_INSC_801` -> `2017 INSC 801`).
        fn extract_neutral(v: &Value) -> String {
            if let Some(cit) = v.get("neutralCitation").and_then(|x| x.as_str()) {
                let t = cit.trim();
                if !t.is_empty() {
                    return t.to_string();
                }
            }
            if let Some(cid) = v.get("caseId").and_then(|x| x.as_str()) {
                let parts: Vec<&str> = cid.split('_').collect();
                if parts.len() == 3
                    && parts[0].len() == 4
                    && parts[0].chars().all(|c| c.is_ascii_digit())
                    && parts[1].chars().all(|c| c.is_ascii_uppercase())
                    && parts[2].chars().all(|c| c.is_ascii_digit())
                {
                    return format!("{} {} {}", parts[0], parts[1], parts[2]);
                }
            }
            String::new()
        }

        // Prefer exact citation resolution when neutral_citation is provided.
        if let Some(cit) = &req.neutral_citation {
            let (status, resp) = self
                .send_json(
                    Some(task_id),
                    Method::GET,
                    "/in/cases/resolve",
                    None,
                    &[("citation", cit.clone())],
                )
                .await?;
            if status == StatusCode::NOT_FOUND {
                return Ok(Artifact {
                    task_id: task_id.to_string(),
                    provider: self.name().to_string(),
                    track: Track::Direct,
                    status: ArtifactStatus::NotFound,
                    payload: json!({ "neutral_citation": cit, "judgment_text": "" }),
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

            let explicitly_not_found = resp
                .pointer("/result/found")
                .and_then(|v| v.as_bool())
                .map(|b| !b)
                .unwrap_or(false)
                || resp
                    .pointer("/result/status")
                    .and_then(|v| v.as_str())
                    .map(|s| s.eq_ignore_ascii_case("not_found"))
                    .unwrap_or(false);

            if explicitly_not_found {
                return Ok(Artifact {
                    task_id: task_id.to_string(),
                    provider: self.name().to_string(),
                    track: Track::Direct,
                    status: ArtifactStatus::NotFound,
                    payload: json!({ "neutral_citation": cit, "judgment_text": "" }),
                    sources: vec![],
                });
            }

            let matched = resp
                .pointer("/result/case")
                .or_else(|| resp.get("case"))
                .or_else(|| resp.get("result"))
                .unwrap_or(&resp);
            let found_cit = extract_neutral(matched);
            let case_id = matched.get("caseId").and_then(|v| v.as_str()).unwrap_or("");
            if found_cit.is_empty() && case_id.is_empty() {
                return Ok(Artifact {
                    task_id: task_id.to_string(),
                    provider: self.name().to_string(),
                    track: Track::Direct,
                    status: ArtifactStatus::NotFound,
                    payload: json!({ "neutral_citation": cit, "judgment_text": "" }),
                    sources: vec![],
                });
            }

            let mut court = extract_court(matched);
            let mut decision_date = matched.get("decisionDate").cloned().unwrap_or(Value::Null);
            let mut bench = matched.get("judges").cloned().unwrap_or(json!([]));
            let mut citations = matched.get("citations").cloned().unwrap_or(json!([]));
            let mut judgment_text = matched
                .get("body")
                .or_else(|| matched.get("summary"))
                .or_else(|| matched.get("excerpt"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            // Fetch full judgment body when resolve metadata omits body text.
            if judgment_text.is_empty() && !case_id.is_empty() {
                let detail_ep = format!("/in/cases/{case_id}");
                if let Ok((d_status, d_resp)) = self
                    .send_json(
                        Some(task_id),
                        Method::GET,
                        &detail_ep,
                        None,
                        &[("include", "body".to_string())],
                    )
                    .await
                {
                    if d_status.is_success() {
                        let d_case = d_resp.get("case").unwrap_or(&d_resp);
                        if let Some(body) = d_case
                            .get("body")
                            .or_else(|| d_case.get("text"))
                            .or_else(|| d_case.get("summary"))
                            .and_then(|v| v.as_str())
                        {
                            judgment_text = body.to_string();
                        }
                        if court.is_null() {
                            court = extract_court(d_case);
                        }
                        if decision_date.is_null() {
                            decision_date =
                                d_case.get("decisionDate").cloned().unwrap_or(Value::Null);
                        }
                        if bench.as_array().map(|a| a.is_empty()).unwrap_or(true) {
                            if let Some(j) = d_case.get("judges") {
                                bench = j.clone();
                            }
                        }
                        if citations.as_array().map(|a| a.is_empty()).unwrap_or(true) {
                            if let Some(c) = d_case.get("citations") {
                                citations = c.clone();
                            }
                        }
                    }
                }
            }

            return Ok(Artifact {
                task_id: task_id.to_string(),
                provider: self.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::Found,
                payload: json!({
                    "case_id": case_id,
                    "neutral_citation": found_cit,
                    "court": court,
                    "judgment_date": decision_date,
                    "bench": bench,
                    "judgment_text": judgment_text,
                    "citations": citations
                }),
                sources: vec![SourceRef {
                    uri: format!("{}/in/cases/{case_id}", self.base_url),
                    citation: found_cit,
                    retrieved_at: Utc::now(),
                }],
            });
        }

        let query = vec![("q", req.query.clone())];
        let (status, resp) = self
            .send_json(Some(task_id), Method::GET, "/in/cases/search", None, &query)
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
                payload: json!({ "judgment_text": "" }),
                sources: vec![],
            });
        }
        let top = &results[0];
        let case_id = top.get("caseId").and_then(|v| v.as_str()).unwrap_or("");
        let neutral = extract_neutral(top);
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Found,
            payload: json!({
                "case_id": case_id,
                "neutral_citation": neutral,
                "court": extract_court(top),
                "judgment_date": top.get("decisionDate").cloned().unwrap_or(Value::Null),
                "bench": top.get("judges").cloned().unwrap_or(json!([])),
                "judgment_text": top.get("snippet").or_else(|| top.get("summary")).cloned().unwrap_or(json!("")),
                "citations": top.get("citations").cloned().unwrap_or(json!([]))
            }),
            sources: vec![SourceRef {
                uri: format!("{}/in/cases/{case_id}", self.base_url),
                citation: neutral,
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
        let endpoint = format!("/in/cases/{doc_id}");
        let (status, resp) = self
            .send_json(Some(task_id), Method::GET, &endpoint, None, &[])
            .await?;
        if status == StatusCode::NOT_FOUND {
            return Ok(Artifact {
                task_id: task_id.to_string(),
                provider: self.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::NotFound,
                payload: json!({ "doc_id": doc_id, "judgment_text": "" }),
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
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Found,
            payload: resp,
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
        // Vaquill supports tribunal matters, not District/HC eCourts CNR dockets.
        if let Some(tribunal) = &req.tribunal {
            let mut query = vec![("tribunal", tribunal.to_lowercase())];
            if let Some(party) = &req.party_name {
                query.push(("q", party.clone()));
            }
            if let Some(cnr) = &req.cnr {
                query.push(("caseNumber", cnr.clone()));
            }
            let (status, resp) = self
                .send_json(
                    Some(task_id),
                    Method::GET,
                    "/in/tribunals/matters",
                    None,
                    &query,
                )
                .await?;
            if status.is_success() {
                let items = resp
                    .get("results")
                    .or_else(|| resp.get("matters"))
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                if items.is_empty() {
                    return Ok(Artifact {
                        task_id: task_id.to_string(),
                        provider: self.name().to_string(),
                        track: Track::Direct,
                        status: ArtifactStatus::NotFound,
                        payload: json!({ "tribunal": tribunal }),
                        sources: vec![],
                    });
                }
                let top = &items[0];
                return Ok(Artifact {
                    task_id: task_id.to_string(),
                    provider: self.name().to_string(),
                    track: Track::Direct,
                    status: ArtifactStatus::Found,
                    payload: json!({
                        "cnr": top.get("caseNumber").or(req.cnr.as_ref().map(|_| &Value::Null)).cloned().unwrap_or(Value::Null),
                        "party_name": top.get("title").cloned().unwrap_or(Value::Null),
                        "tribunal": tribunal,
                        "latest_order_date": top.get("decisionDate").cloned().unwrap_or(Value::Null),
                    }),
                    sources: vec![SourceRef {
                        uri: format!("{}/in/tribunals/matters", self.base_url),
                        citation: tribunal.clone(),
                        retrieved_at: Utc::now(),
                    }],
                });
            }
        }

        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Unsupported,
            payload: json!({ "reason": "vaquill does not expose live eCourts CNR dockets" }),
            sources: vec![],
        })
    }
}
