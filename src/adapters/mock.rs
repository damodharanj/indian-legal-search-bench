use crate::adapters::{
    CallRecord, CaseSearchQuery, CodeMapQuery, DocketQuery, LegalProvider, ProviderError,
    StatuteQuery, TelemetryClient,
};
use crate::schema::{Artifact, ArtifactStatus, Capability, SourceRef, Track};
use async_trait::async_trait;
use chrono::Utc;
use serde_json::json;
use std::collections::BTreeSet;
use std::time::Instant;

/// Deterministic zero-cost mock provider for Phases 1–2 CI testing.
///
/// Emits realistic telemetry events through `TelemetryClient` without making
/// any external network calls.
pub struct MockProvider {
    telemetry: TelemetryClient,
    per_call_inr: f64,
}

impl MockProvider {
    pub fn new(telemetry: TelemetryClient) -> Self {
        Self {
            telemetry,
            per_call_inr: 0.10,
        }
    }

    pub fn with_per_call_inr(mut self, inr: f64) -> Self {
        self.per_call_inr = inr;
        self
    }

    pub fn telemetry(&self) -> &TelemetryClient {
        &self.telemetry
    }

    fn record_mock_call(&self, task_id: &str, endpoint: &str, started: Instant) {
        let elapsed_ms = (started.elapsed().as_secs_f64() * 1000.0).max(0.5);
        let _ = self.telemetry.record_call(CallRecord {
            provider: self.name().to_string(),
            track: Track::Direct,
            task_id: Some(task_id.to_string()),
            endpoint: endpoint.to_string(),
            http_status: 200,
            retry_count: 0,
            ttfb_ms: elapsed_ms * 0.6,
            total_latency_ms: elapsed_ms,
            raw_billing_units: self.per_call_inr,
            unit_currency: "INR".to_string(),
            llm_model: None,
            input_tokens: None,
            cached_tokens: None,
            reasoning_tokens: None,
            output_tokens: None,
            llm_cost_inr: None,
        });
    }
}

#[async_trait]
impl LegalProvider for MockProvider {
    fn name(&self) -> &str {
        "mock"
    }

    fn capabilities(&self) -> BTreeSet<Capability> {
        [
            Capability::Legislation,
            Capability::Caselaw,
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
        req: StatuteQuery,
    ) -> Result<Artifact, ProviderError> {
        let started = Instant::now();
        self.record_mock_call(task_id, "mock://statutes/search", started);
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Found,
            payload: json!({
                "target_act": req.act_name.unwrap_or_else(|| "Mock Act, 2023".to_string()),
                "target_section": req.section.unwrap_or_else(|| "1".to_string()),
                "state": req.state,
                "statutory_text": format!("Mock statutory text matching query: {}", req.query),
                "is_repealed": false
            }),
            sources: vec![SourceRef {
                uri: "mock://indiacode/statute".to_string(),
                citation: req.query,
                retrieved_at: Utc::now(),
            }],
        })
    }

    async fn map_criminal_code(
        &self,
        task_id: &str,
        req: CodeMapQuery,
    ) -> Result<Artifact, ProviderError> {
        let started = Instant::now();
        self.record_mock_call(task_id, "mock://codes/map", started);
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Found,
            payload: json!({
                "source_code": req.source_code,
                "source_section": req.source_section,
                "target_act": req.target_code,
                "target_section": "103",
                "statutory_text": "Whoever commits murder shall be punished with death or imprisonment for life, and shall also be liable to fine.",
                "is_repealed": false,
                "offence_meta": {
                    "cognizable": true,
                    "bailable": false
                }
            }),
            sources: vec![SourceRef {
                uri: "mock://indiacode/bns/103".to_string(),
                citation: "BNS 2023, s. 103".to_string(),
                retrieved_at: Utc::now(),
            }],
        })
    }

    async fn search_cases(
        &self,
        task_id: &str,
        req: CaseSearchQuery,
    ) -> Result<Artifact, ProviderError> {
        let started = Instant::now();
        self.record_mock_call(task_id, "mock://cases/search", started);
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Found,
            payload: json!({
                "neutral_citation": req.neutral_citation.unwrap_or_else(|| "2017 INSC 1000".to_string()),
                "court": req.court.unwrap_or_else(|| "Supreme Court of India".to_string()),
                "judgment_text": format!("Mock judgment text for query: {}", req.query),
                "citations": []
            }),
            sources: vec![SourceRef {
                uri: "mock://caselaw/doc/1".to_string(),
                citation: req.query,
                retrieved_at: Utc::now(),
            }],
        })
    }

    async fn get_case_document(
        &self,
        task_id: &str,
        doc_id: &str,
        include_citations: bool,
    ) -> Result<Artifact, ProviderError> {
        let started = Instant::now();
        self.record_mock_call(task_id, "mock://cases/doc", started);
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Found,
            payload: json!({
                "doc_id": doc_id,
                "judgment_text": "Mock full judgment document body.",
                "citations": if include_citations { vec!["1973 INSC 91"] } else { vec![] }
            }),
            sources: vec![SourceRef {
                uri: format!("mock://caselaw/doc/{doc_id}"),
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
        let started = Instant::now();
        self.record_mock_call(task_id, "mock://dockets/lookup", started);
        Ok(Artifact {
            task_id: task_id.to_string(),
            provider: self.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Found,
            payload: json!({
                "cnr": req.cnr.unwrap_or_else(|| "DLCT010012342024".to_string()),
                "party_name": req.party_name.unwrap_or_else(|| "Mock Petitioner v. Union of India".to_string()),
                "court": req.court,
                "tribunal": req.tribunal,
                "latest_order_date": "2026-11-01"
            }),
            sources: vec![SourceRef {
                uri: "mock://ecourts/docket".to_string(),
                citation: "Mock CNR".to_string(),
                retrieved_at: Utc::now(),
            }],
        })
    }
}
