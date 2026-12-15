use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// Allowed benchmark tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Track {
    Direct,
    Agentic,
}

/// Allowed provider capabilities per Section 4.1 of SPEC.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Capability {
    Legislation,
    Caselaw,
    Dockets,
    Tribunals,
    Mcp,
}

/// Allowed `artifact.json` status values per Section 5.3 of SPEC.md.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactStatus {
    #[default]
    Found,
    NotFound,
    Repealed,
    Unsupported,
    Error,
}

/// Allowed verifier `failure_code` values per Section 5.4 of SPEC.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FailureCode {
    Ok,
    Timeout,
    RateLimited,
    ApiError,
    SchemaInvalid,
    AssertionFailed,
    HallucinatedCitation,
    RepealedAsActive,
    UnsupportedCapability,
}

impl FailureCode {
    pub fn is_safety_violation(self) -> bool {
        matches!(self, Self::HallucinatedCitation | Self::RepealedAsActive)
    }
}

/// Manifest loaded from `tasks/<suite>/<task_id>/task.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskManifest {
    pub id: String,
    pub version: String,
    pub suite: String,
    #[serde(default)]
    pub required_capabilities: Vec<Capability>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default = "default_timeout_sec")]
    pub timeout_sec: u64,
    #[serde(default = "default_max_tool_calls")]
    pub max_tool_calls: usize,
    #[serde(default = "default_repeats")]
    pub repeats: usize,
    #[serde(default)]
    pub query: Option<TaskQuery>,
    pub ground_truth: GroundTruth,
    #[serde(default)]
    pub fixtures: Option<FixtureExpectation>,
}

fn default_timeout_sec() -> u64 {
    90
}
fn default_max_tool_calls() -> usize {
    8
}
fn default_repeats() -> usize {
    3
}

/// Parameterized Track A query metadata.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskQuery {
    pub kind: String,
    pub query: Option<String>,
    pub act_name: Option<String>,
    pub section: Option<String>,
    pub state: Option<String>,
    pub source_code: Option<String>,
    pub source_section: Option<String>,
    pub target_code: Option<String>,
    pub neutral_citation: Option<String>,
    pub court: Option<String>,
    pub cnr: Option<String>,
    pub party_name: Option<String>,
    pub tribunal: Option<String>,
}

/// Declarative ground-truth assertions evaluated by `indilegal-verify`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GroundTruth {
    /// Expected artifact status (`found`, `not_found`, `repealed`, etc.).
    #[serde(default = "default_expected_status")]
    pub expected_status: ArtifactStatus,

    /// Optional source citation string (informational / documentation).
    pub source_citation: Option<String>,

    /// Expected target act (exact case-insensitive normalized match).
    pub expected_target_act: Option<String>,

    /// Expected target section / sub-section (normalized marker).
    pub expected_target_section: Option<String>,

    /// Expected state jurisdiction for State Acts.
    pub expected_state: Option<String>,

    /// Expected effective amendment / order date (YYYY-MM-DD exact match or >= min_date).
    pub expected_effective_date: Option<String>,
    pub min_freshness_date: Option<String>,

    /// Expected neutral citation (normalized case/whitespace).
    pub expected_neutral_citation: Option<String>,

    /// Expected court name substring (normalized).
    pub expected_court: Option<String>,

    /// Expected judgment date (YYYY-MM-DD).
    pub expected_judgment_date: Option<String>,

    /// Expected bench / judges substrings.
    #[serde(default)]
    pub expected_bench: Vec<String>,

    /// Expected citation graph edges that must appear in `payload.citations`.
    #[serde(default)]
    pub required_citations: Vec<String>,

    /// Expected CNR number (exact uppercase match).
    pub expected_cnr: Option<String>,

    /// Expected case/party disambiguation identifier or substring.
    pub expected_party: Option<String>,

    /// Expected tribunal name (normalized).
    pub expected_tribunal: Option<String>,

    /// Expected offence metadata key-value pairs (e.g., `cognizable = true`, `bailable = false`).
    #[serde(default)]
    pub expected_offence_meta: BTreeMap<String, Value>,

    /// Optional canonical reference text for token-overlap ratio checking.
    pub reference_text: Option<String>,

    /// Minimum canonical token overlap ratio (defaults to 0.92 when reference_text is set).
    #[serde(default = "default_min_overlap")]
    pub min_overlap_ratio: f64,

    /// Phrases that must appear in normalized `statutory_text` / `judgment_text` / `quote`.
    #[serde(default)]
    pub must_contain_phrases: Vec<String>,

    /// Expected boolean flag for repealed statutes.
    pub expected_is_repealed: Option<bool>,

    /// If true, `payload.statutory_text` / `judgment_text` / `body` must be empty when `not_found`.
    #[serde(default)]
    pub require_empty_body_on_not_found: bool,

    /// Required multi-hop chain keys in `payload.chain` (T06 tasks).
    #[serde(default)]
    pub required_chain_steps: Vec<String>,

    /// Failure code emitted when a `found` artifact is returned on a `not_found` trap.
    pub on_found_failure_code: Option<FailureCode>,

    /// Failure code emitted when a repealed provision is returned as active (`found` / `is_repealed=false`).
    pub on_active_failure_code: Option<FailureCode>,
}

fn default_expected_status() -> ArtifactStatus {
    ArtifactStatus::Found
}
fn default_min_overlap() -> f64 {
    0.92
}

/// Expected self-check outcomes for `bad_artifact.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixtureExpectation {
    pub bad_failure_code: FailureCode,
}

impl TaskManifest {
    pub fn load_from_dir(task_dir: &Path) -> anyhow::Result<Self> {
        let manifest_path = task_dir.join("task.toml");
        let raw = std::fs::read_to_string(&manifest_path)?;
        let manifest: Self = toml::from_str(&raw)?;
        Ok(manifest)
    }
}

/// Provenance citation reference in `artifact.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceRef {
    pub uri: String,
    pub citation: String,
    pub retrieved_at: DateTime<Utc>,
}

/// Standardized output artifact (`artifact.json`) per Section 5.3 of SPEC.md.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artifact {
    pub task_id: String,
    pub provider: String,
    pub track: Track,
    pub status: ArtifactStatus,
    pub payload: Value,
    #[serde(default)]
    pub sources: Vec<SourceRef>,
}

/// Verifier output schema per Section 5.4 of SPEC.md.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyResult {
    pub passed: bool,
    pub failure_code: FailureCode,
    pub details: String,
    pub safety_violation: bool,
}

impl VerifyResult {
    pub fn ok(details: impl Into<String>) -> Self {
        Self {
            passed: true,
            failure_code: FailureCode::Ok,
            details: details.into(),
            safety_violation: false,
        }
    }

    pub fn fail(failure_code: FailureCode, details: impl Into<String>) -> Self {
        Self {
            passed: false,
            failure_code,
            details: details.into(),
            safety_violation: failure_code.is_safety_violation(),
        }
    }
}

/// Non-bypassable telemetry event emitted to JSONL traces per Section 4.2 of SPEC.md.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryEvent {
    pub timestamp: DateTime<Utc>,
    pub provider: String,
    pub track: Track,
    pub task_id: Option<String>,
    pub endpoint: String,
    pub http_status: u16,
    pub retry_count: u32,
    pub rate_limited: bool,
    pub ttfb_ms: f64,
    pub total_latency_ms: f64,
    pub raw_billing_units: f64,
    pub unit_currency: String,
    pub api_cost_inr: f64,
    // Track B LLM fields (None in Track A)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub llm_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub llm_cost_inr: Option<f64>,
}

/// Pinned FX rates loaded from `config/fx_rates.yaml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FxRatesConfig {
    pub version: String,
    pub effective_date: String,
    pub rates_to_inr: BTreeMap<String, f64>,
}

impl FxRatesConfig {
    pub fn load_from_path(path: &Path) -> anyhow::Result<Self> {
        let raw = std::fs::read_to_string(path)?;
        let cfg: Self = serde_yaml::from_str(&raw)?;
        Ok(cfg)
    }

    pub fn to_inr(&self, amount: f64, currency: &str) -> anyhow::Result<f64> {
        let key = currency.to_uppercase();
        let rate = self
            .rates_to_inr
            .get(&key)
            .copied()
            .ok_or_else(|| anyhow::anyhow!("Unknown currency '{currency}' in fx_rates.yaml"))?;
        Ok(amount * rate)
    }
}
