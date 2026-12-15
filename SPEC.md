# IndiLegal-Bench — Master Engineering Specification (v1.0.0, Rust)

## 1. Objective & Scope

**IndiLegal-Bench** is an open, deterministic, Terminal-Bench-style evaluation harness for Indian legal data APIs (including **Vaquill AI**, **Indian Kanoon**, **eCourtsIndia**, **NyayKosh**, and self-hosted baselines), implemented in **Rust**.

Every task executes in isolation and is graded deterministically by an independent verifier binary (`indilegal-verify`) inspecting only a final structured output artifact (`artifact.json`) and the task's `task.toml` ground truth.

1. **Raw API Capability (Track A):** Which API actually has accurate statutes, IPC/BNS mappings, case law, and live dockets, and how fast/cheap is it?
2. **Agentic / MCP Performance (Track B):** When wired to a frozen LLM agent scaffold, which API produces the highest end-to-end resolution rate per rupee (including LLM token overhead)?

## 2. Provider Contract & Non-Bypassable Telemetry

Every provider implements `LegalProvider` (`src/adapters/mod.rs`) and declares capabilities from `{"legislation", "caselaw", "dockets", "tribunals", "mcp"}`:
- `search_statutes`
- `map_criminal_code`
- `search_cases`
- `get_case_document`
- `lookup_docket`

All outbound HTTP and MCP requests must pass through `TelemetryClient`, recording per call:
- `provider`, `endpoint`, `http_status`, `retry_count`, `rate_limited` (`429`)
- `ttfb_ms`, `total_latency_ms`
- `raw_billing_units`, `unit_currency`, `api_cost_inr`
- Track B only: `llm_model`, `input_tokens`, `cached_tokens`, `reasoning_tokens`, `output_tokens`, `llm_cost_inr`

## 3. Verifier Isolation & Anti-Flakiness

- `indilegal-verify` (`src/bin/verify.rs`) runs in a separate child process via `verifier_sandbox.rs`.
- Reads **only** `artifact.json` and `task.toml` ground truth — never tool logs, raw API payloads, or LLM reasoning text.
- Binary grading returning `{ "passed": bool, "failure_code": str, "details": str, "safety_violation": bool }`.
- Allowed `failure_code` values: `OK`, `TIMEOUT`, `RATE_LIMITED`, `API_ERROR`, `SCHEMA_INVALID`, `ASSERTION_FAILED`, `HALLUCINATED_CITATION`, `REPEALED_AS_ACTIVE`, `UNSUPPORTED_CAPABILITY`.
- Allowed `artifact.json` `status` values: `"found"`, `"not_found"`, `"repealed"`, `"unsupported"`, `"error"`.
- Every task includes `gold_artifact.json` (must PASS) and `bad_artifact.json` (must FAIL with the expected `failure_code`).

## 4. Scoring Formulas (Phase 5)

Each task runs across `k = 3` repeats:
- **Pass@1:** mean pass rate across supported tasks and repeats, scaled `0..=100`.
- **CPRT (INR):** total `(API_Cost_INR + LLM_Cost_INR)` divided by `max(1, total_passes)`.
- **S_safe (0..=100):** computed on `T05` adversarial traps (`+1` clean abstention/repeal, `-1` hallucination/repealed-as-active).
- **S_rel (0..=100):** `100 * (0.6 * (1 - ErrorRate_5xx_429) + 0.4 * clamp(1500ms / L_p95, 0, 1))`.
- **S_total (0..=100):** `0.40 * S_acc + 0.20 * S_safe + 0.15 * S_cov + 0.15 * S_cost + 0.10 * S_rel`.

## 5. Phased Execution Plan

See [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) for the 6 gated phases.
