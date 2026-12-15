use crate::schema::{FailureCode, VerifyResult};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Locates the `indilegal-verify` binary next to the current executable or via `target/debug`.
fn resolve_verifier_bin() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("indilegal-verify");
            if candidate.exists() {
                return candidate;
            }
            if let Some(parent) = dir.parent() {
                let candidate = parent.join("indilegal-verify");
                if candidate.exists() {
                    return candidate;
                }
            }
        }
    }
    if let Some(p) = std::env::var_os("CARGO_BIN_EXE_indilegal-verify") {
        return PathBuf::from(p);
    }
    PathBuf::from("indilegal-verify")
}

/// Runs the standalone `indilegal-verify` binary in an isolated child process.
///
/// Strict isolation: only `task_dir` (`task.toml`) and `artifact_path` (`artifact.json`)
/// are passed to the verifier — never tool logs, raw API payloads, or LLM reasoning text.
pub fn run_isolated_verifier(task_dir: &Path, artifact_path: &Path) -> VerifyResult {
    let bin = resolve_verifier_bin();
    let output = match Command::new(&bin)
        .arg("--task")
        .arg(task_dir)
        .arg("--artifact")
        .arg(artifact_path)
        .env_clear()
        .output()
    {
        Ok(out) => out,
        Err(err) => {
            return VerifyResult::fail(
                FailureCode::ApiError,
                format!("failed to spawn indilegal-verify at {}: {err}", bin.display()),
            );
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    match serde_json::from_str::<VerifyResult>(stdout.trim()) {
        Ok(result) => result,
        Err(err) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            VerifyResult::fail(
                FailureCode::SchemaInvalid,
                format!(
                    "indilegal-verify emitted invalid JSON (exit={:?}): {err}; stdout={stdout}; stderr={stderr}",
                    output.status.code()
                ),
            )
        }
    }
}
