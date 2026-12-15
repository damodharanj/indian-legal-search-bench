use anyhow::{bail, Result};
use chrono::Utc;
use clap::{Parser, Subcommand};
use indilegal_bench::adapters::ecourtsindia::EcourtsIndiaProvider;
use indilegal_bench::adapters::indian_legal_engine::IndianLegalEngineProvider;
use indilegal_bench::adapters::mock::MockProvider;
use indilegal_bench::adapters::vaquill::VaquillProvider;
use indilegal_bench::adapters::{
    CaseSearchQuery, CodeMapQuery, DocketQuery, LegalProvider, StatuteQuery, TelemetryClient,
};
use indilegal_bench::schema::{Artifact, ArtifactStatus, FailureCode, TaskManifest, Track};
use indilegal_bench::verifier_sandbox::run_isolated_verifier;
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Parser, Debug)]
#[command(
    name = "indilegal",
    version,
    about = "IndiLegal-Bench deterministic evaluation harness (Rust)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Verify all task gold_artifact.json (must PASS) and bad_artifact.json (must FAIL with exact failure_code).
    SelfCheck {
        /// Directory containing task suites (`T01_*` .. `T06_*`).
        #[arg(long, default_value = "tasks")]
        tasks_dir: PathBuf,
    },
    /// Run benchmark tasks against a provider (`mock`, `vaquill`, `ecourtsindia`).
    Run {
        #[arg(long, default_value = "direct")]
        track: String,
        #[arg(long, default_value = "mock")]
        provider: String,
        #[arg(long, default_value_t = 1)]
        repeats: usize,
        #[arg(long)]
        limit: Option<usize>,
        /// Optional suite prefix filter (e.g., `T01`, `T04`, `T05`).
        #[arg(long)]
        suite: Option<String>,
        /// Polite pacing delay (ms) between task executions to reduce synthetic 429 bursts.
        #[arg(long, default_value_t = 600)]
        delay_ms: u64,
        #[arg(long, default_value = "tasks")]
        tasks_dir: PathBuf,
    },
    /// Score one or more completed run directories into a unified `leaderboard.json`.
    Score {
        #[arg(long, num_args = 1..)]
        run_dir: Vec<PathBuf>,
        #[arg(long, default_value = "runs/v1.0.0/leaderboard.json")]
        out: PathBuf,
    },
}

fn discover_task_dirs(tasks_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    for suite_entry in std::fs::read_dir(tasks_dir)? {
        let suite_path = suite_entry?.path();
        if !suite_path.is_dir() {
            continue;
        }
        for task_entry in std::fs::read_dir(&suite_path)? {
            let task_path = task_entry?.path();
            if task_path.is_dir() && task_path.join("task.toml").exists() {
                dirs.push(task_path);
            }
        }
    }
    dirs.sort();
    Ok(dirs)
}

fn cmd_self_check(tasks_dir: &Path) -> Result<()> {
    let task_dirs = discover_task_dirs(tasks_dir)?;
    if task_dirs.is_empty() {
        bail!("No tasks found under {}", tasks_dir.display());
    }

    let mut passed_checks = 0usize;
    let mut failed_checks = 0usize;

    for task_dir in &task_dirs {
        let manifest = TaskManifest::load_from_dir(task_dir)?;
        let gold = task_dir.join("gold_artifact.json");
        let bad = task_dir.join("bad_artifact.json");

        let gold_res = run_isolated_verifier(task_dir, &gold);
        if gold_res.passed && gold_res.failure_code == FailureCode::Ok {
            println!("[PASS] {} :: gold_artifact.json -> OK", manifest.id);
            passed_checks += 1;
        } else {
            println!(
                "[FAIL] {} :: gold_artifact.json -> {:?} ({})",
                manifest.id, gold_res.failure_code, gold_res.details
            );
            failed_checks += 1;
        }

        let expected_bad_code = manifest
            .fixtures
            .as_ref()
            .map(|f| f.bad_failure_code)
            .ok_or_else(|| anyhow::anyhow!("{} missing [fixtures].bad_failure_code", manifest.id))?;
        let bad_res = run_isolated_verifier(task_dir, &bad);
        if !bad_res.passed && bad_res.failure_code == expected_bad_code {
            println!(
                "[PASS] {} :: bad_artifact.json -> failed with expected {:?}",
                manifest.id, bad_res.failure_code
            );
            passed_checks += 1;
        } else {
            println!(
                "[FAIL] {} :: bad_artifact.json -> expected {:?}, got passed={} code={:?} ({})",
                manifest.id, expected_bad_code, bad_res.passed, bad_res.failure_code, bad_res.details
            );
            failed_checks += 1;
        }
    }

    println!(
        "\nSelf-check summary: {} tasks, {}/{} fixture checks passed",
        task_dirs.len(),
        passed_checks,
        passed_checks + failed_checks
    );

    if failed_checks > 0 {
        bail!("{failed_checks} fixture self-checks failed");
    }
    Ok(())
}

async fn execute_task(provider: &dyn LegalProvider, manifest: &TaskManifest) -> Artifact {
    let Some(q) = &manifest.query else {
        return Artifact {
            task_id: manifest.id.clone(),
            provider: provider.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Unsupported,
            payload: json!({ "reason": "task missing [query] section" }),
            sources: vec![],
        };
    };

    let res = match q.kind.as_str() {
        "statute" => {
            provider
                .search_statutes(
                    &manifest.id,
                    StatuteQuery {
                        query: q.query.clone().unwrap_or_default(),
                        act_name: q.act_name.clone(),
                        section: q.section.clone(),
                        state: q.state.clone(),
                    },
                )
                .await
        }
        "code_map" => {
            provider
                .map_criminal_code(
                    &manifest.id,
                    CodeMapQuery {
                        source_code: q.source_code.clone().unwrap_or_default(),
                        source_section: q.source_section.clone().unwrap_or_default(),
                        target_code: q.target_code.clone().unwrap_or_default(),
                    },
                )
                .await
        }
        "case" => {
            provider
                .search_cases(
                    &manifest.id,
                    CaseSearchQuery {
                        query: q.query.clone().unwrap_or_default(),
                        neutral_citation: q.neutral_citation.clone(),
                        court: q.court.clone(),
                        date_from: None,
                        date_to: None,
                    },
                )
                .await
        }
        "docket" => {
            provider
                .lookup_docket(
                    &manifest.id,
                    DocketQuery {
                        cnr: q.cnr.clone(),
                        party_name: q.party_name.clone(),
                        court: q.court.clone(),
                        tribunal: q.tribunal.clone(),
                    },
                )
                .await
        }
        other => {
            return Artifact {
                task_id: manifest.id.clone(),
                provider: provider.name().to_string(),
                track: Track::Direct,
                status: ArtifactStatus::Unsupported,
                payload: json!({ "reason": format!("query kind '{other}' requires Track B agentic loop") }),
                sources: vec![],
            };
        }
    };

    match res {
        Ok(artifact) => artifact,
        Err(err) => Artifact {
            task_id: manifest.id.clone(),
            provider: provider.name().to_string(),
            track: Track::Direct,
            status: ArtifactStatus::Error,
            payload: json!({ "error": err.to_string() }),
            sources: vec![],
        },
    }
}

async fn cmd_run(
    track: &str,
    provider_name: &str,
    repeats: usize,
    limit: Option<usize>,
    suite: Option<&str>,
    delay_ms: u64,
    tasks_dir: &Path,
) -> Result<()> {
    if track != "direct" {
        bail!("Only --track direct is implemented so far (Track B agent loop is Phase 4)");
    }

    let telemetry = TelemetryClient::from_fx_path(Path::new("config/fx_rates.yaml"))?;
    let provider: Box<dyn LegalProvider> = match provider_name {
        "mock" => Box::new(MockProvider::new(telemetry.clone())),
        "vaquill" => {
            let mut v = VaquillProvider::from_env(telemetry.clone())?;
            let dpc = v.refresh_pricing().await?;
            println!("Vaquill live pricing loaded: dollarPerCredit=${dpc:.4}");
            Box::new(v)
        }
        "ecourtsindia" => Box::new(EcourtsIndiaProvider::from_env(telemetry.clone())?),
        "indian_legal_engine" => Box::new(IndianLegalEngineProvider::from_env(telemetry.clone())?),
        other => bail!("Unknown provider '{other}'. Expected one of: mock, vaquill, ecourtsindia, indian_legal_engine"),
    };

    let mut task_dirs = discover_task_dirs(tasks_dir)?;
    if let Some(prefix) = suite {
        task_dirs.retain(|d| {
            d.file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.starts_with(prefix))
                .unwrap_or(false)
        });
    }
    if let Some(n) = limit {
        task_dirs.truncate(n);
    }
    if task_dirs.is_empty() {
        bail!("No tasks matched filters (suite={suite:?}, limit={limit:?})");
    }

    let run_id = format!("{}_{}", Utc::now().format("%Y%m%dT%H%M%SZ"), provider.name());
    let run_dir = PathBuf::from("runs").join(&run_id);
    std::fs::create_dir_all(&run_dir)?;

    let mut passed_total = 0usize;
    let mut run_total = 0usize;
    let mut rows = Vec::new();

    for task_dir in &task_dirs {
        let manifest = TaskManifest::load_from_dir(task_dir)?;
        for r in 1..=repeats {
            if delay_ms > 0 && run_total > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            }
            let artifact = execute_task(provider.as_ref(), &manifest).await;
            let artifact_path = run_dir.join(format!("{}_r{r}.artifact.json", manifest.id));
            std::fs::write(&artifact_path, serde_json::to_string_pretty(&artifact)?)?;

            let verify = run_isolated_verifier(task_dir, &artifact_path);
            run_total += 1;
            if verify.passed {
                passed_total += 1;
            }
            println!(
                "[{}] {} (r{}) :: status={:?} code={:?} :: {}",
                if verify.passed { "PASS" } else { "FAIL" },
                manifest.id,
                r,
                artifact.status,
                verify.failure_code,
                verify.details
            );
            rows.push(json!({
                "task_id": manifest.id,
                "repeat": r,
                "status": artifact.status,
                "passed": verify.passed,
                "failure_code": verify.failure_code,
                "safety_violation": verify.safety_violation,
                "details": verify.details
            }));
        }
    }

    telemetry.write_jsonl(&run_dir.join("telemetry.jsonl"))?;
    let events = telemetry.snapshot();
    let total_inr: f64 = events.iter().map(|e| e.api_cost_inr).sum();
    let summary = json!({
        "run_id": run_id,
        "provider": provider.name(),
        "track": "direct",
        "passed": passed_total,
        "total": run_total,
        "total_api_cost_inr": total_inr,
        "api_calls": events.len(),
        "results": rows
    });
    std::fs::write(run_dir.join("summary.json"), serde_json::to_string_pretty(&summary)?)?;

    println!(
        "\nRun complete: {run_id}\n  Passed: {passed_total}/{run_total}\n  API calls: {} | Total API cost: ₹{total_inr:.4}\n  Saved to: {}",
        events.len(),
        run_dir.display()
    );
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    let cli = Cli::parse();
    match cli.command {
        Commands::SelfCheck { tasks_dir } => cmd_self_check(&tasks_dir),
        Commands::Run {
            track,
            provider,
            repeats,
            limit,
            suite,
            delay_ms,
            tasks_dir,
        } => cmd_run(&track, &provider, repeats, limit, suite.as_deref(), delay_ms, &tasks_dir).await,
        Commands::Score { run_dir, out } => {
            let lb = indilegal_bench::scorer::score_run_dirs(&run_dir)?;
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&out, serde_json::to_string_pretty(&lb)?)?;
            println!("Leaderboard written to {}", out.display());
            for p in &lb.providers {
                println!(
                    "  {:22} | Pass@1(sup)={:5.1}% | Cov={:5.1}% | Safe={:5.1} | Rel={:5.1} | Cost={:5.1} | S_total={:5.1} | p50={:6.1}ms p95={:7.1}ms | CPRT=₹{:.4}",
                    p.provider,
                    p.pass_at_1_supported,
                    p.coverage_pct,
                    p.s_safe,
                    p.s_rel,
                    p.s_cost,
                    p.s_total,
                    p.p50_latency_ms,
                    p.p95_latency_ms,
                    p.cprt_inr
                );
            }
            Ok(())
        }
    }
}
