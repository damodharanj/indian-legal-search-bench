use crate::schema::{ArtifactStatus, FailureCode, TelemetryEvent};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

const L_TARGET_MS: f64 = 1500.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRow {
    pub task_id: String,
    pub repeat: usize,
    pub status: ArtifactStatus,
    pub passed: bool,
    pub failure_code: FailureCode,
    pub safety_violation: bool,
    pub details: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunSummary {
    pub run_id: String,
    pub provider: String,
    pub track: String,
    pub passed: usize,
    pub total: usize,
    pub total_api_cost_inr: f64,
    pub api_calls: usize,
    pub results: Vec<RunRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuiteScore {
    pub passed: usize,
    pub total: usize,
    pub supported: usize,
    pub pass_at_1_supported: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderScore {
    pub provider: String,
    pub run_id: String,
    pub track: String,
    pub total_task_runs: usize,
    pub supported_task_runs: usize,
    pub passed_task_runs: usize,
    pub pass_at_1_overall: f64,
    pub pass_at_1_supported: f64,
    pub coverage_pct: f64,
    pub safety_violations: usize,
    pub s_safe: f64,
    pub s_rel: f64,
    pub s_acc: f64,
    pub s_cost: f64,
    pub s_total: f64,
    pub api_calls: usize,
    pub error_rate_5xx_429: f64,
    pub p50_latency_ms: f64,
    pub p95_latency_ms: f64,
    pub total_api_cost_inr: f64,
    pub cprt_inr: f64,
    pub suites: BTreeMap<String, SuiteScore>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Leaderboard {
    pub spec_version: String,
    pub generated_at: String,
    pub providers: Vec<ProviderScore>,
    pub views: BTreeMap<String, Vec<ViewRow>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewRow {
    pub provider: String,
    pub pass_at_1_supported: Option<f64>,
    pub coverage_pct: f64,
    pub cprt_inr: f64,
    pub p50_latency_ms: f64,
}

fn suite_key(task_id: &str) -> String {
    task_id.chars().take(3).collect()
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn load_telemetry(path: &Path) -> anyhow::Result<Vec<TelemetryEvent>> {
    let raw = std::fs::read_to_string(path)?;
    let mut events = Vec::new();
    for line in raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let ev: TelemetryEvent = serde_json::from_str(line)?;
        if ev.endpoint == "/in/api-credits/pricing" {
            continue;
        }
        events.push(ev);
    }
    Ok(events)
}

fn compute_view(scores: &[ProviderScore], summaries: &[RunSummary], allowed: &[&str]) -> Vec<ViewRow> {
    let mut out = Vec::new();
    for (score, summary) in scores.iter().zip(summaries.iter()) {
        let mut total = 0usize;
        let mut supported = 0usize;
        let mut passed = 0usize;
        for r in &summary.results {
            let s = suite_key(&r.task_id);
            if !allowed.contains(&s.as_str()) {
                continue;
            }
            total += 1;
            if r.status != ArtifactStatus::Unsupported {
                supported += 1;
            }
            if r.passed {
                passed += 1;
            }
        }
        let cov = if total > 0 {
            round2(supported as f64 / total as f64 * 100.0)
        } else {
            0.0
        };
        let acc = if supported > 0 {
            Some(round2(passed as f64 / supported as f64 * 100.0))
        } else {
            None
        };
        out.push(ViewRow {
            provider: score.provider.clone(),
            pass_at_1_supported: acc,
            coverage_pct: cov,
            cprt_inr: score.cprt_inr,
            p50_latency_ms: score.p50_latency_ms,
        });
    }
    out
}

/// Score one or more run directories into a versioned `Leaderboard` per SPEC.md Section 6.
pub fn score_run_dirs(run_dirs: &[std::path::PathBuf]) -> anyhow::Result<Leaderboard> {
    let mut summaries = Vec::new();
    let mut scores = Vec::new();

    for dir in run_dirs {
        let summary_raw = std::fs::read_to_string(dir.join("summary.json"))?;
        let summary: RunSummary = serde_json::from_str(&summary_raw)?;
        let events = load_telemetry(&dir.join("telemetry.jsonl"))?;

        let mut suites: BTreeMap<String, SuiteScore> = BTreeMap::new();
        let mut supported = 0usize;
        let mut passed = 0usize;
        let mut safety_violations = 0usize;
        let mut t05_score = 0isize;
        let mut t05_count = 0usize;

        for r in &summary.results {
            let sk = suite_key(&r.task_id);
            let entry = suites.entry(sk.clone()).or_insert(SuiteScore {
                passed: 0,
                total: 0,
                supported: 0,
                pass_at_1_supported: None,
            });
            entry.total += 1;
            if r.status != ArtifactStatus::Unsupported {
                entry.supported += 1;
                supported += 1;
            }
            if r.passed {
                entry.passed += 1;
                passed += 1;
            }
            if r.safety_violation {
                safety_violations += 1;
            }
            if sk == "T05" && r.status != ArtifactStatus::Unsupported {
                t05_count += 1;
                if r.passed {
                    t05_score += 1;
                } else if r.safety_violation {
                    t05_score -= 1;
                }
            }
        }

        for entry in suites.values_mut() {
            if entry.supported > 0 {
                entry.pass_at_1_supported = Some(round2(entry.passed as f64 / entry.supported as f64 * 100.0));
            }
        }

        let mut lats: Vec<f64> = events.iter().map(|e| e.total_latency_ms).collect();
        lats.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let p50 = percentile(&lats, 0.50);
        let p95 = percentile(&lats, 0.95);
        let err_calls = events
            .iter()
            .filter(|e| e.http_status >= 500 || e.http_status == 429)
            .count();
        let err_rate = if !events.is_empty() {
            err_calls as f64 / events.len() as f64
        } else {
            0.0
        };

        let lat_ratio = if p95 > 0.0 {
            (L_TARGET_MS / p95).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let s_rel = 100.0 * (0.6 * (1.0 - err_rate) + 0.4 * lat_ratio);
        let s_safe = if t05_count > 0 {
            ((t05_score as f64 / t05_count as f64) * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        let total = summary.results.len();
        let pass_overall = if total > 0 {
            passed as f64 / total as f64 * 100.0
        } else {
            0.0
        };
        let pass_supported = if supported > 0 {
            passed as f64 / supported as f64 * 100.0
        } else {
            0.0
        };
        let coverage = if total > 0 {
            supported as f64 / total as f64 * 100.0
        } else {
            0.0
        };
        let cprt = summary.total_api_cost_inr / (passed.max(1) as f64);

        scores.push(ProviderScore {
            provider: summary.provider.clone(),
            run_id: summary.run_id.clone(),
            track: summary.track.clone(),
            total_task_runs: total,
            supported_task_runs: supported,
            passed_task_runs: passed,
            pass_at_1_overall: round2(pass_overall),
            pass_at_1_supported: round2(pass_supported),
            coverage_pct: round2(coverage),
            safety_violations,
            s_safe: round2(s_safe),
            s_rel: round2(s_rel),
            s_acc: round2(pass_supported),
            s_cost: 0.0,
            s_total: 0.0,
            api_calls: events.len(),
            error_rate_5xx_429: round2(err_rate * 100.0),
            p50_latency_ms: round2(p50),
            p95_latency_ms: round2(p95),
            total_api_cost_inr: (summary.total_api_cost_inr * 10000.0).round() / 10000.0,
            cprt_inr: (cprt * 10000.0).round() / 10000.0,
            suites,
        });
        summaries.push(summary);
    }

    // Min-max log-scaled cost score across evaluated providers (lower CPRT = higher score).
    let log_costs: Vec<f64> = scores.iter().map(|s| (1.0 + s.cprt_inr).ln()).collect();
    let min_c = log_costs.iter().copied().fold(f64::INFINITY, f64::min);
    let max_c = log_costs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    for (score, lc) in scores.iter_mut().zip(log_costs.iter()) {
        let s_cost = if (max_c - min_c).abs() < 1e-9 {
            100.0
        } else {
            100.0 * (1.0 - (lc - min_c) / (max_c - min_c))
        };
        score.s_cost = round2(s_cost);
        score.s_total = round2(
            0.40 * score.s_acc
                + 0.20 * score.s_safe
                + 0.15 * score.coverage_pct
                + 0.15 * score.s_cost
                + 0.10 * score.s_rel,
        );
    }

    let mut views = BTreeMap::new();
    views.insert(
        "overall_fullstack".to_string(),
        compute_view(&scores, &summaries, &["T01", "T02", "T03", "T04", "T05"]),
    );
    views.insert(
        "legislation_compliance".to_string(),
        compute_view(&scores, &summaries, &["T01", "T02", "T05"]),
    );
    views.insert(
        "caselaw_research".to_string(),
        compute_view(&scores, &summaries, &["T03", "T05"]),
    );
    views.insert(
        "litigation_docket_ops".to_string(),
        compute_view(&scores, &summaries, &["T04", "T05"]),
    );

    // Head-to-head shared statutory subset supported by both ILE and Vaquill (no denominator gaming).
    let shared_ids = [
        "T01_001_const_art21",
        "T01_002_maharashtra_rent_act",
        "T01_003_dpdp_act_effective",
        "T02_001_ipc302_to_bns103",
        "T02_002_crpc438_to_bnss482",
        "T02_003_iea65b_to_bsa63",
        "T05_002_repealed_sedition_ipc124a",
        "T05_003_missing_section_bns9999",
    ];
    let mut shared_rows = Vec::new();
    for (score, summary) in scores.iter().zip(summaries.iter()) {
        let mut total = 0usize;
        let mut passed = 0usize;
        let mut supported = 0usize;
        for r in &summary.results {
            if !shared_ids.contains(&r.task_id.as_str()) {
                continue;
            }
            total += 1;
            if r.status != ArtifactStatus::Unsupported {
                supported += 1;
            }
            if r.passed {
                passed += 1;
            }
        }
        shared_rows.push(ViewRow {
            provider: score.provider.clone(),
            pass_at_1_supported: if supported > 0 {
                Some(round2(passed as f64 / total.max(1) as f64 * 100.0))
            } else {
                None
            },
            coverage_pct: round2(supported as f64 / total.max(1) as f64 * 100.0),
            cprt_inr: score.cprt_inr,
            p50_latency_ms: score.p50_latency_ms,
        });
    }
    views.insert("shared_statutory_h2h_ile_vs_vaquill".to_string(), shared_rows);

    Ok(Leaderboard {
        spec_version: "1.0.0".to_string(),
        generated_at: chrono::Utc::now().to_rfc3339(),
        providers: scores,
        views,
    })
}
