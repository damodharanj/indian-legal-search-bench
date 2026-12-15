# AGENTS.md — IndiLegal-Bench (Rust)

This repository implements **IndiLegal-Bench**, a deterministic evaluation harness for Indian legal data APIs written in **Rust** (`cargo`).

## Key Documents
- `SPEC.md` — Master engineering specification (v1.0.0, Rust adaptation)
- `IMPLEMENTATION_PLAN.md` — Phased plan and verification gates

## Rules
1. **Mock-First Policy:** Phases 1–2 run exclusively against `MockProvider` and local fixtures. Never make live external API calls until Phase 3 is approved and credentials exist in `.env`.
2. **Zero Silent Fallbacks:** Never stub out failing verifier assertions or swallow HTTP errors. Surface exact `failure_code` values in JSONL traces and reports.
3. **Strict Verifier Isolation:** `indilegal-verify` (`src/bin/verify.rs`) may read **only** `artifact.json` and the task's `task.toml` ground truth — never tool logs, raw API payloads, or LLM reasoning text.
4. **Non-Bypassable Telemetry:** All outbound HTTP and MCP requests must route through `TelemetryClient` (`src/adapters/mod.rs`).

## Common Commands
```bash
cargo build                              # Build lib + indilegal + indilegal-verify
cargo test --test test_contracts         # Phase 1 gate
cargo test --test test_verifiers         # Phase 2 gate
cargo run --bin indilegal -- self-check  # Run all gold/bad fixture verifier checks
```
