pub mod ecourtsindia;
pub mod indian_legal_engine;
pub mod mock;
pub mod vaquill;

use crate::schema::{Artifact, Capability, FxRatesConfig, TelemetryEvent, Track};
use async_trait::async_trait;
use chrono::Utc;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("unsupported capability: {0}")]
    UnsupportedCapability(String),
    #[error("rate limited (HTTP 429) by {provider}")]
    RateLimited { provider: String },
    #[error("upstream HTTP {status} from {provider}: {message}")]
    Http {
        provider: String,
        status: u16,
        message: String,
    },
    #[error("timeout after {ms}ms")]
    Timeout { ms: u64 },
    #[error("internal provider error: {0}")]
    Internal(#[from] anyhow::Error),
}

/// Request parameters for `LegalProvider::search_statutes`.
#[derive(Debug, Clone)]
pub struct StatuteQuery {
    pub query: String,
    pub act_name: Option<String>,
    pub section: Option<String>,
    pub state: Option<String>,
}

/// Request parameters for `LegalProvider::map_criminal_code`.
#[derive(Debug, Clone)]
pub struct CodeMapQuery {
    pub source_code: String,
    pub source_section: String,
    pub target_code: String,
}

/// Request parameters for `LegalProvider::search_cases`.
#[derive(Debug, Clone)]
pub struct CaseSearchQuery {
    pub query: String,
    pub neutral_citation: Option<String>,
    pub court: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
}

/// Request parameters for `LegalProvider::lookup_docket`.
#[derive(Debug, Clone)]
pub struct DocketQuery {
    pub cnr: Option<String>,
    pub party_name: Option<String>,
    pub court: Option<String>,
    pub tribunal: Option<String>,
}

/// Normalized provider interface per Section 4.1 of SPEC.md.
#[async_trait]
pub trait LegalProvider: Send + Sync {
    fn name(&self) -> &str;
    fn capabilities(&self) -> BTreeSet<Capability>;

    async fn search_statutes(
        &self,
        task_id: &str,
        req: StatuteQuery,
    ) -> Result<Artifact, ProviderError>;

    async fn map_criminal_code(
        &self,
        task_id: &str,
        req: CodeMapQuery,
    ) -> Result<Artifact, ProviderError>;

    async fn search_cases(
        &self,
        task_id: &str,
        req: CaseSearchQuery,
    ) -> Result<Artifact, ProviderError>;

    async fn get_case_document(
        &self,
        task_id: &str,
        doc_id: &str,
        include_citations: bool,
    ) -> Result<Artifact, ProviderError>;

    async fn lookup_docket(
        &self,
        task_id: &str,
        req: DocketQuery,
    ) -> Result<Artifact, ProviderError>;
}

/// Parameters for recording a single outbound call through `TelemetryClient`.
#[derive(Debug, Clone)]
pub struct CallRecord {
    pub provider: String,
    pub track: Track,
    pub task_id: Option<String>,
    pub endpoint: String,
    pub http_status: u16,
    pub retry_count: u32,
    pub ttfb_ms: f64,
    pub total_latency_ms: f64,
    pub raw_billing_units: f64,
    pub unit_currency: String,
    pub llm_model: Option<String>,
    pub input_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub llm_cost_inr: Option<f64>,
}

/// Non-bypassable telemetry client per Section 4.2 of SPEC.md.
///
/// All outbound HTTP and MCP requests MUST route through this wrapper so
/// latency, retry, 429 rate-limit, and INR cost fields are always captured.
#[derive(Clone)]
pub struct TelemetryClient {
    fx: FxRatesConfig,
    events: Arc<Mutex<Vec<TelemetryEvent>>>,
}

impl TelemetryClient {
    pub fn new(fx: FxRatesConfig) -> Self {
        Self {
            fx,
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn from_fx_path(path: &Path) -> anyhow::Result<Self> {
        Ok(Self::new(FxRatesConfig::load_from_path(path)?))
    }

    /// Record a call and return the normalized `TelemetryEvent`.
    pub fn record_call(&self, rec: CallRecord) -> anyhow::Result<TelemetryEvent> {
        let api_cost_inr = self.fx.to_inr(rec.raw_billing_units, &rec.unit_currency)?;
        let event = TelemetryEvent {
            timestamp: Utc::now(),
            provider: rec.provider,
            track: rec.track,
            task_id: rec.task_id,
            endpoint: rec.endpoint,
            http_status: rec.http_status,
            retry_count: rec.retry_count,
            rate_limited: rec.http_status == 429,
            ttfb_ms: rec.ttfb_ms,
            total_latency_ms: rec.total_latency_ms,
            raw_billing_units: rec.raw_billing_units,
            unit_currency: rec.unit_currency,
            api_cost_inr,
            llm_model: rec.llm_model,
            input_tokens: rec.input_tokens,
            cached_tokens: rec.cached_tokens,
            reasoning_tokens: rec.reasoning_tokens,
            output_tokens: rec.output_tokens,
            llm_cost_inr: rec.llm_cost_inr,
        };
        let mut guard = self.events.lock().expect("telemetry mutex poisoned");
        guard.push(event.clone());
        Ok(event)
    }

    pub fn snapshot(&self) -> Vec<TelemetryEvent> {
        let guard = self.events.lock().expect("telemetry mutex poisoned");
        guard.clone()
    }

    /// Flush all recorded telemetry events to a JSONL file.
    pub fn write_jsonl(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let events = self.snapshot();
        let mut out = String::new();
        for ev in &events {
            out.push_str(&serde_json::to_string(ev)?);
            out.push('\n');
        }
        std::fs::write(path, out)?;
        Ok(())
    }
}
