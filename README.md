# IndiLegal-Bench (Rust)

Deterministic, Terminal-Bench-style evaluation harness for Indian legal data APIs (Vaquill AI, Indian Kanoon, eCourtsIndia, NyayKosh, and self-hosted baselines), implemented in **Rust**.

## Quickstart (Mock-First)

```bash
cargo build
cargo test --test test_contracts
cargo test --test test_verifiers
cargo run --bin indilegal -- self-check
```

## Documentation
- [BENCHMARK_REPORT.md](BENCHMARK_REPORT.md) — Published v1.0.0 `k=3` benchmark results & reproduction guide
- [SPEC.md](SPEC.md) — Master Engineering Specification (v1.0.0, Rust adaptation)
- [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) — Phased roadmap and verification gates
- [AGENTS.md](AGENTS.md) — Repository rules and common commands

## Two-Track Architecture
- **Track A (Direct API Mode):** Frozen deterministic query payloads + isolated `indilegal-verify` grading on `artifact.json`. Measures raw corpus accuracy, freshness, latency, and direct API cost (INR).
- **Track B (Agentic / MCP Mode):** Frozen LLM agent loop + tool budget across provider MCP servers or REST wrappers. Measures end-to-end resolution rate and combined API + LLM INR cost per solved query.
