# IndiLegal-Bench — Implementation Plan (Rust v1.0.0)

## Goal
Build **IndiLegal-Bench** in **Rust** (`rustc 1.95.0` / `cargo 1.95.0`), implementing the Master Engineering Specification v1.0.0 with strict Mock-First execution (no live external API calls in Phases 1–2) and gated verification between phases.

## Environment
- Workspace: `/Users/saranyadamo/indian-legal-search-bench` (Git initialized)
- Rust toolchain: `rustc 1.95.0`, `cargo 1.95.0`
- JS toolchain (Phase 5 dashboard): `node v26.0.0`, `npm`

## Repository Layout (Rust)

```text
indian-legal-search-bench/
├── Cargo.toml                       # Single crate with lib + `indilegal` & `indilegal-verify` bins
├── SPEC.md                          # Master specification (v1.0.0, Rust implementation)
├── IMPLEMENTATION_PLAN.md           # This plan (tracked in-repo)
├── AGENTS.md                        # Agent/contributor conventions & verification commands
├── README.md
├── .env.example                     # API key template (never commit live keys)
├── .gitignore
├── config/
│   ├── providers.yaml               # Base URLs, auth env vars, capabilities, pricing rules
│   └── fx_rates.yaml                # Pinned USD->INR exchange rate per run
├── src/
│   ├── lib.rs                       # Crate root
│   ├── main.rs                      # CLI (`indilegal run`, `indilegal score`, `indilegal self-check`)
│   ├── bin/
│   │   └── verify.rs                # Standalone isolated verifier (`indilegal-verify`)
│   ├── schema.rs                    # Serde models: TaskManifest, Artifact, VerifyResult, TelemetryEvent
│   ├── normalizer.rs                # Canonical Indian legal text & citation normalizer
│   ├── cost_meter.rs                # Request & token ledger -> normalized INR cost per task
│   ├── verifier_sandbox.rs          # Subprocess wrapper invoking `indilegal-verify` on artifact.json only
│   ├── runner.rs                    # Async tokio runner with k=3 repeats, retries, timeouts (Phase 4)
│   ├── agent_loop.rs                # Frozen single-model agent loop (MCP + REST tools) (Phase 4)
│   ├── scorer.rs                    # Pass@1, CPRT, S_safe, S_rel, S_total, 4 views (Phase 5)
│   └── adapters/
│       ├── mod.rs                   # LegalProvider trait + non-bypassable TelemetryClient
│       ├── mock.rs                  # Deterministic fixture adapter for zero-cost CI
│       ├── vaquill.rs               # Phase 3
│       ├── indian_kanoon.rs         # Phase 3
│       ├── ecourtsindia.rs          # Phase 3
│       └── nyaykosh.rs              # Phase 3
├── tasks/
│   ├── T01_statutes/                # 12 full / 3 seed tasks
│   ├── T02_code_transition/         # 9 full / 3 seed tasks
│   ├── T03_case_law/                # 12 full / 3 seed tasks
│   ├── T04_dockets_tribunals/       # 9 full / 3 seed tasks
│   ├── T05_adversarial_traps/       # 9 full / 3 seed tasks
│   └── T06_multihop_agentic/        # 9 full / 3 seed tasks
├── tests/
│   ├── cassettes/                   # Recorded HTTP fixtures for offline wiremock tests (Phase 3)
│   ├── test_contracts.rs            # Schema, telemetry, and cost metering tests
│   └── test_verifiers.rs            # Anti-flakiness gold/bad verifier self-check
├── runs/                            # Immutable JSONL traces, artifacts, scorecards
└── dashboard/                       # Static Vite + React leaderboard web app (Phase 5)
```

### Verifier Isolation Design (Rust Equivalent of `verify.py`)
Instead of compiling 60 separate verifier binaries, each task directory stores declarative ground-truth assertions in `task.toml` alongside `prompt.md`, `gold_artifact.json`, and `bad_artifact.json`. The crate builds a standalone binary `indilegal-verify --task <task_dir> --artifact <artifact.json>` spawned in an isolated child process by `verifier_sandbox.rs`. It inspects **only** `artifact.json` and the task's `task.toml` ground truth (never tool logs, raw API payloads, or LLM reasoning text) and prints JSON `VerifyResult` to stdout.

## Phased Execution Plan & Verification Gates

### Phase 1: Core Scaffold & Contracts
- Create `Cargo.toml` (`tokio`, `serde`, `serde_json`, `serde_yaml`, `toml`, `clap`, `reqwest`, `async-trait`, `chrono`, `regex`, `thiserror`, `anyhow`; dev: `tempfile`, `wiremock`).
- Create `.gitignore`, `.env.example`, `README.md`, `config/providers.yaml`, `config/fx_rates.yaml`.
- Implement `src/schema.rs`, `src/adapters/mod.rs` (`LegalProvider` trait + non-bypassable `TelemetryClient`), `src/adapters/mock.rs`, `src/cost_meter.rs`, `src/verifier_sandbox.rs`, `src/bin/verify.rs` (skeleton), and `src/main.rs` (CLI skeleton).
- Write `tests/test_contracts.py` → `tests/test_contracts.rs` covering schema validation, JSONL telemetry emission, non-bypassability, and INR cost metering.
- **Gate 1:** `cargo test --test test_contracts` passes 100%; `MockProvider` emits valid JSONL telemetry with latency and INR cost fields.

### Phase 2: Seed Task Suite (18 Tasks) & Verifier Self-Check
- Implement `src/normalizer.rs` (strip HTML tags, footnote superscripts, smart quotes, extra whitespace; normalize `s.` / `Sec.` / `Section` markers; token overlap ratio).
- Implement full deterministic checks in `src/bin/verify.rs` covering all suites `T01`–`T06` and exact `failure_code` reporting.
- Author 18 seed tasks (3 per suite `T01`–`T06`), each with `task.toml`, `prompt.md`, `gold_artifact.json`, and `bad_artifact.json`.
- Wire `indilegal self-check` CLI command and `tests/test_verifiers.rs`.
- **Gate 2:** `cargo test --test test_verifiers` passes 100% (18 gold PASS, 18 bad FAIL with exact expected `failure_code`) and `cargo run -- self-check` exits 0.

### Phase 3: Track A Provider Adapters (Pause for Live API Keys)
- Implement `src/adapters/{vaquill,indian_kanoon,ecourtsindia,nyaykosh}.rs` with exponential backoff on `429`/`5xx` and live/configured pricing lookups.
- Add recorded HTTP fixtures in `tests/cassettes/` and offline `wiremock` unit tests.
- **Pause before any live API calls** until credentials are supplied in `.env`.
- **Gate 3:** Offline cassette tests pass; optional live smoke test (`indilegal run --track direct --limit 3 --provider <name>`) succeeds once keys are provided.

### Phase 4: Track B Agentic / MCP Runner
- Implement `src/agent_loop.rs` (MCP + REST tool bridge, frozen model/prompt, strict `max_tool_calls` and `timeout_sec`, separated API vs. LLM INR cost accounting) and `src/runner.rs` (async `tokio` runner, `k=3` repeats, retries, timeouts).
- **Gate 4:** Identical agent loop executes all 3 `T06` mock tasks deterministically, writing valid `artifact.json` and separated cost logs.

### Phase 5: Scorer & Leaderboard Web App
- Implement `src/scorer.rs` producing `runs/<run_id>/leaderboard.json` (Pass@1, CPRT INR, `S_safe`, `S_rel`, `S_total`, 4 buyer-persona views).
- Scaffold Vite + React app in `dashboard/` with 4 persona tabs, Track A/B toggle, Pass@1 vs. CPRT Pareto scatter chart, and expandable per-task failure inspector.
- **Gate 5:** Verify UI live in browser (all 4 tabs, both track toggles, tooltips, zero console errors, screenshots).

### Phase 6: Scale to 60 Tasks & Release Automation
- Expand suite from 18 to 60 verified tasks (with gold + bad fixtures for every task).
- Finalize `indilegal run --track both --repeats 3`, add `.github/workflows/ci.yml`, and generate `runs/v1.0.0/leaderboard.json`.
- **Gate 6:** Full 60-task mock suite passes CI end-to-end.

## Key Decisions
- **Language:** Rust (`edition = "2021"`, `rust-version = "1.80"`+, tested on `1.95.0`).
- **Scope:** Execute **Phase 1** and **Phase 2** mock-first (zero external API calls) and report Gate 1 & Gate 2 results before advancing to Phase 3.
