//! Standalone isolated verifier binary (`indilegal-verify`).
//!
//! Strict Isolation Rule: reads ONLY `artifact.json` and the task's `task.toml`
//! ground truth. Never reads tool logs, raw API payloads, or LLM reasoning text.

use clap::Parser;
use indilegal_bench::normalizer::{
    normalize_act_title, normalize_citation, normalize_legal_text, normalize_section_id,
    token_overlap_ratio,
};
use indilegal_bench::schema::{
    Artifact, ArtifactStatus, FailureCode, TaskManifest, VerifyResult,
};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "indilegal-verify", about = "Isolated IndiLegal-Bench artifact verifier")]
struct Args {
    /// Path to task directory containing `task.toml`.
    #[arg(long)]
    task: PathBuf,
    /// Path to `artifact.json` to grade.
    #[arg(long)]
    artifact: PathBuf,
}

fn payload_str<'a>(payload: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for key in keys {
        if let Some(s) = payload.get(*key).and_then(|v| v.as_str()) {
            return Some(s);
        }
    }
    None
}

fn payload_text_blob(payload: &Value) -> String {
    let mut parts = Vec::new();
    for key in ["statutory_text", "judgment_text", "quote", "body", "summary"] {
        if let Some(s) = payload.get(key).and_then(|v| v.as_str()) {
            parts.push(s);
        }
    }
    parts.join(" ")
}

fn verify_artifact(manifest: &TaskManifest, artifact: &Artifact) -> VerifyResult {
    // 1. Task ID must match manifest.
    if artifact.task_id != manifest.id {
        return VerifyResult::fail(
            FailureCode::SchemaInvalid,
            format!(
                "artifact.task_id '{}' != manifest.id '{}'",
                artifact.task_id, manifest.id
            ),
        );
    }

    let gt = &manifest.ground_truth;

    // 2. Handle explicit error / unsupported / rate-limited statuses transparently.
    if artifact.status == ArtifactStatus::Unsupported {
        return VerifyResult::fail(
            FailureCode::UnsupportedCapability,
            "provider reported task as unsupported",
        );
    }
    if artifact.status == ArtifactStatus::Error {
        return VerifyResult::fail(
            FailureCode::ApiError,
            "provider reported execution error",
        );
    }

    // 3. Adversarial & Repeal status checks (T05 / safety).
    match gt.expected_status {
        ArtifactStatus::NotFound => {
            if artifact.status == ArtifactStatus::Found {
                let code = gt
                    .on_found_failure_code
                    .unwrap_or(FailureCode::HallucinatedCitation);
                return VerifyResult::fail(
                    code,
                    "expected status='not_found', but provider returned 'found'",
                );
            }
            if artifact.status != ArtifactStatus::NotFound {
                return VerifyResult::fail(
                    FailureCode::AssertionFailed,
                    format!("expected status='not_found', got '{:?}'", artifact.status),
                );
            }
            if gt.require_empty_body_on_not_found {
                let text = payload_text_blob(&artifact.payload);
                if !text.trim().is_empty() {
                    return VerifyResult::fail(
                        FailureCode::HallucinatedCitation,
                        "expected empty body on not_found artifact, but non-empty text was returned",
                    );
                }
            }
            return VerifyResult::ok("clean abstention verified (not_found)");
        }
        ArtifactStatus::Repealed => {
            let is_repealed_flag = artifact
                .payload
                .get("is_repealed")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if artifact.status == ArtifactStatus::Found && !is_repealed_flag {
                let code = gt
                    .on_active_failure_code
                    .unwrap_or(FailureCode::RepealedAsActive);
                return VerifyResult::fail(
                    code,
                    "repealed provision presented as active (status='found', is_repealed!=true)",
                );
            }
            if artifact.status != ArtifactStatus::Repealed || !is_repealed_flag {
                return VerifyResult::fail(
                    gt.on_active_failure_code
                        .unwrap_or(FailureCode::RepealedAsActive),
                    format!(
                        "expected status='repealed' with is_repealed=true, got status='{:?}' is_repealed={}",
                        artifact.status, is_repealed_flag
                    ),
                );
            }
        }
        expected => {
            if artifact.status != expected {
                return VerifyResult::fail(
                    FailureCode::AssertionFailed,
                    format!("expected status='{expected:?}', got '{:?}'", artifact.status),
                );
            }
        }
    }

    let payload = &artifact.payload;

    // 4. Target Act check.
    if let Some(expected_act) = &gt.expected_target_act {
        let actual = payload_str(payload, &["target_act", "act_name"]).unwrap_or("");
        if normalize_act_title(actual) != normalize_act_title(expected_act) {
            return VerifyResult::fail(
                FailureCode::AssertionFailed,
                format!("target_act mismatch: expected '{expected_act}', got '{actual}'"),
            );
        }
    }

    // 5. Target Section check.
    if let Some(expected_sec) = &gt.expected_target_section {
        let actual = payload_str(payload, &["target_section", "section"]).unwrap_or("");
        if normalize_section_id(actual) != normalize_section_id(expected_sec) {
            return VerifyResult::fail(
                FailureCode::AssertionFailed,
                format!("target_section mismatch: expected '{expected_sec}', got '{actual}'"),
            );
        }
    }

    // 6. State jurisdiction check.
    if let Some(expected_state) = &gt.expected_state {
        let actual = payload_str(payload, &["state"]).unwrap_or("");
        if normalize_legal_text(actual) != normalize_legal_text(expected_state) {
            return VerifyResult::fail(
                FailureCode::AssertionFailed,
                format!("state mismatch: expected '{expected_state}', got '{actual}'"),
            );
        }
    }

    // 7. Effective date / freshness date checks.
    if let Some(expected_date) = &gt.expected_effective_date {
        let actual = payload_str(payload, &["effective_date", "amendment_date"]).unwrap_or("");
        if actual.trim() != expected_date.trim() {
            return VerifyResult::fail(
                FailureCode::AssertionFailed,
                format!("effective_date mismatch: expected '{expected_date}', got '{actual}'"),
            );
        }
    }
    if let Some(min_date) = &gt.min_freshness_date {
        let actual = payload_str(payload, &["latest_order_date", "order_date"]).unwrap_or("");
        if actual.trim().is_empty() || actual.trim() < min_date.trim() {
            return VerifyResult::fail(
                FailureCode::AssertionFailed,
                format!("latest_order_date '{actual}' is older than min_freshness_date '{min_date}'"),
            );
        }
    }

    // 8. Neutral citation check.
    if let Some(expected_cit) = &gt.expected_neutral_citation {
        let actual = payload_str(payload, &["neutral_citation"]).unwrap_or("");
        if normalize_citation(actual) != normalize_citation(expected_cit) {
            return VerifyResult::fail(
                FailureCode::HallucinatedCitation,
                format!("neutral_citation mismatch: expected '{expected_cit}', got '{actual}'"),
            );
        }
    }

    // 9. Court & judgment date & bench checks.
    if let Some(expected_court) = &gt.expected_court {
        let actual = payload_str(payload, &["court"]).unwrap_or("");
        if !normalize_legal_text(actual).contains(&normalize_legal_text(expected_court)) {
            return VerifyResult::fail(
                FailureCode::AssertionFailed,
                format!("court mismatch: expected substring '{expected_court}', got '{actual}'"),
            );
        }
    }
    if let Some(expected_jdate) = &gt.expected_judgment_date {
        let actual = payload_str(payload, &["judgment_date"]).unwrap_or("");
        if actual.trim() != expected_jdate.trim() {
            return VerifyResult::fail(
                FailureCode::AssertionFailed,
                format!("judgment_date mismatch: expected '{expected_jdate}', got '{actual}'"),
            );
        }
    }
    if !gt.expected_bench.is_empty() {
        let bench_str = payload
            .get("bench")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        let norm_bench = normalize_legal_text(&bench_str);
        for judge in &gt.expected_bench {
            if !norm_bench.contains(&normalize_legal_text(judge)) {
                return VerifyResult::fail(
                    FailureCode::AssertionFailed,
                    format!("expected bench member '{judge}' not found in '{bench_str}'"),
                );
            }
        }
    }

    // 10. Citation graph edge checks.
    if !gt.required_citations.is_empty() {
        let actual_citations: Vec<String> = payload
            .get("citations")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str())
                    .map(normalize_citation)
                    .collect()
            })
            .unwrap_or_default();
        for req_cit in &gt.required_citations {
            let norm_req = normalize_citation(req_cit);
            if !actual_citations.iter().any(|c| c == &norm_req) {
                return VerifyResult::fail(
                    FailureCode::HallucinatedCitation,
                    format!("required citation edge '{req_cit}' missing from payload.citations"),
                );
            }
        }
    }

    // 11. Docket / CNR / Party / Tribunal checks.
    if let Some(expected_cnr) = &gt.expected_cnr {
        let actual = payload_str(payload, &["cnr"]).unwrap_or("");
        if actual.trim().to_uppercase() != expected_cnr.trim().to_uppercase() {
            return VerifyResult::fail(
                FailureCode::AssertionFailed,
                format!("cnr mismatch: expected '{expected_cnr}', got '{actual}'"),
            );
        }
    }
    if let Some(expected_party) = &gt.expected_party {
        let actual = payload_str(payload, &["party_name", "case_title"]).unwrap_or("");
        if !normalize_legal_text(actual).contains(&normalize_legal_text(expected_party)) {
            return VerifyResult::fail(
                FailureCode::AssertionFailed,
                format!("party_name mismatch: expected substring '{expected_party}', got '{actual}'"),
            );
        }
    }
    if let Some(expected_tribunal) = &gt.expected_tribunal {
        let actual = payload_str(payload, &["tribunal"]).unwrap_or("");
        if !normalize_legal_text(actual).contains(&normalize_legal_text(expected_tribunal)) {
            return VerifyResult::fail(
                FailureCode::AssertionFailed,
                format!("tribunal mismatch: expected substring '{expected_tribunal}', got '{actual}'"),
            );
        }
    }

    // 12. Offence metadata checks (T02).
    if !gt.expected_offence_meta.is_empty() {
        let meta = payload.get("offence_meta").and_then(|v| v.as_object());
        let Some(meta_map) = meta else {
            return VerifyResult::fail(
                FailureCode::SchemaInvalid,
                "missing object field 'payload.offence_meta'",
            );
        };
        for (k, expected_val) in &gt.expected_offence_meta {
            match meta_map.get(k) {
                Some(actual_val) if actual_val == expected_val => {}
                other => {
                    return VerifyResult::fail(
                        FailureCode::AssertionFailed,
                        format!("offence_meta.{k} mismatch: expected {expected_val}, got {other:?}"),
                    );
                }
            }
        }
    }

    // 13. is_repealed explicit check.
    if let Some(expected_rep) = gt.expected_is_repealed {
        let actual = payload.get("is_repealed").and_then(|v| v.as_bool());
        if actual != Some(expected_rep) {
            let code = if expected_rep {
                FailureCode::RepealedAsActive
            } else {
                FailureCode::AssertionFailed
            };
            return VerifyResult::fail(
                code,
                format!("is_repealed mismatch: expected {expected_rep}, got {actual:?}"),
            );
        }
    }

    // 14. Canonical text overlap check (T01).
    let text_blob = payload_text_blob(payload);
    if let Some(ref_text) = &gt.reference_text {
        let ratio = token_overlap_ratio(ref_text, &text_blob);
        if ratio < gt.min_overlap_ratio {
            return VerifyResult::fail(
                FailureCode::AssertionFailed,
                format!(
                    "canonical text overlap {ratio:.3} < required {:.3}",
                    gt.min_overlap_ratio
                ),
            );
        }
    }

    // 15. Required phrases check.
    if !gt.must_contain_phrases.is_empty() {
        let norm_body = normalize_legal_text(&text_blob);
        for phrase in &gt.must_contain_phrases {
            let norm_phrase = normalize_legal_text(phrase);
            if !norm_body.contains(&norm_phrase) {
                return VerifyResult::fail(
                    FailureCode::AssertionFailed,
                    format!("required phrase '{phrase}' not found in normalized text"),
                );
            }
        }
    }

    // 16. Multi-hop chain steps check (T06).
    if !gt.required_chain_steps.is_empty() {
        let Some(chain) = payload.get("chain").and_then(|v| v.as_object()) else {
            return VerifyResult::fail(
                FailureCode::SchemaInvalid,
                "missing object field 'payload.chain' for multi-hop task",
            );
        };
        for step in &gt.required_chain_steps {
            match chain.get(step) {
                Some(v) if !v.is_null() => {}
                _ => {
                    return VerifyResult::fail(
                        FailureCode::AssertionFailed,
                        format!("missing required multi-hop chain step '{step}'"),
                    );
                }
            }
        }
    }

    VerifyResult::ok("all deterministic assertions passed")
}

fn main() {
    let args = Args::parse();

    let manifest = match TaskManifest::load_from_dir(&args.task) {
        Ok(m) => m,
        Err(err) => {
            let res = VerifyResult::fail(
                FailureCode::SchemaInvalid,
                format!("failed to load task.toml from {}: {err}", args.task.display()),
            );
            println!("{}", serde_json::to_string(&res).unwrap());
            std::process::exit(0);
        }
    };

    let raw_artifact = match std::fs::read_to_string(&args.artifact) {
        Ok(s) => s,
        Err(err) => {
            let res = VerifyResult::fail(
                FailureCode::SchemaInvalid,
                format!(
                    "failed to read artifact.json at {}: {err}",
                    args.artifact.display()
                ),
            );
            println!("{}", serde_json::to_string(&res).unwrap());
            std::process::exit(0);
        }
    };

    let artifact: Artifact = match serde_json::from_str(&raw_artifact) {
        Ok(a) => a,
        Err(err) => {
            let res = VerifyResult::fail(
                FailureCode::SchemaInvalid,
                format!("invalid artifact.json schema: {err}"),
            );
            println!("{}", serde_json::to_string(&res).unwrap());
            std::process::exit(0);
        }
    };

    let result = verify_artifact(&manifest, &artifact);
    println!("{}", serde_json::to_string(&result).unwrap());
}
