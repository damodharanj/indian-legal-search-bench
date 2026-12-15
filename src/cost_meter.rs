use crate::schema::{FxRatesConfig, TelemetryEvent};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Aggregated cost ledger entry for a single task execution (or run).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CostLedgerEntry {
    pub task_id: String,
    pub provider: String,
    pub api_calls: u64,
    pub api_cost_inr: f64,
    pub llm_cost_inr: f64,
    pub total_cost_inr: f64,
    pub total_latency_ms: f64,
    pub rate_limited_count: u64,
    pub error_count: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// Request & token ledger converting billing units to normalized INR.
#[derive(Debug, Clone)]
pub struct CostMeter {
    fx: FxRatesConfig,
    events: Vec<TelemetryEvent>,
}

impl CostMeter {
    pub fn new(fx: FxRatesConfig) -> Self {
        Self {
            fx,
            events: Vec::new(),
        }
    }

    pub fn from_fx_path(path: &Path) -> anyhow::Result<Self> {
        Ok(Self::new(FxRatesConfig::load_from_path(path)?))
    }

    pub fn convert_to_inr(&self, raw_units: f64, currency: &str) -> anyhow::Result<f64> {
        self.fx.to_inr(raw_units, currency)
    }

    pub fn record(&mut self, mut event: TelemetryEvent) -> anyhow::Result<TelemetryEvent> {
        // Always recompute api_cost_inr from raw_billing_units + pinned FX rate for auditability.
        event.api_cost_inr = self.convert_to_inr(event.raw_billing_units, &event.unit_currency)?;
        self.events.push(event.clone());
        Ok(event)
    }

    pub fn events(&self) -> &[TelemetryEvent] {
        &self.events
    }

    pub fn total_api_cost_inr(&self) -> f64 {
        self.events.iter().map(|e| e.api_cost_inr).sum()
    }

    pub fn total_llm_cost_inr(&self) -> f64 {
        self.events.iter().filter_map(|e| e.llm_cost_inr).sum()
    }

    pub fn total_cost_inr(&self) -> f64 {
        self.total_api_cost_inr() + self.total_llm_cost_inr()
    }

    /// Summarize ledger grouped by `(provider, task_id)`.
    pub fn summarize_by_task(&self) -> Vec<CostLedgerEntry> {
        let mut map: BTreeMap<(String, String), CostLedgerEntry> = BTreeMap::new();
        for ev in &self.events {
            let task_key = ev.task_id.clone().unwrap_or_else(|| "_unassigned".to_string());
            let entry = map
                .entry((ev.provider.clone(), task_key.clone()))
                .or_insert_with(|| CostLedgerEntry {
                    task_id: task_key,
                    provider: ev.provider.clone(),
                    ..Default::default()
                });
            entry.api_calls += 1;
            entry.api_cost_inr += ev.api_cost_inr;
            entry.llm_cost_inr += ev.llm_cost_inr.unwrap_or(0.0);
            entry.total_cost_inr = entry.api_cost_inr + entry.llm_cost_inr;
            entry.total_latency_ms += ev.total_latency_ms;
            if ev.rate_limited || ev.http_status == 429 {
                entry.rate_limited_count += 1;
            }
            if ev.http_status >= 500 || ev.http_status == 429 {
                entry.error_count += 1;
            }
            entry.input_tokens += ev.input_tokens.unwrap_or(0);
            entry.output_tokens += ev.output_tokens.unwrap_or(0);
        }
        map.into_values().collect()
    }

    /// Write all recorded events as immutable JSONL lines.
    pub fn write_jsonl(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = String::new();
        for ev in &self.events {
            out.push_str(&serde_json::to_string(ev)?);
            out.push('\n');
        }
        std::fs::write(path, out)?;
        Ok(())
    }
}
