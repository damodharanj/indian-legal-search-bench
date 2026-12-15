# IndiLegal-Bench — `v2.0.0` Benchmark Report (Track A, Direct API)

> [!IMPORTANT]
> **Testimonial-Grade Disclosure & Anti-Benchmaxing Notice:** This report evaluates **57 Track A tasks** (`60` total tasks in repository including `3` Track B `T06` agentic tasks) across `k = 3` repeats = **171 graded runs per provider (513 total graded runs)**. Every artifact is graded deterministically by the isolated child-process binary `indilegal-verify` reading only `artifact.json` and `task.toml` ground truth. Live runs used polite request pacing (`--delay-ms 800`).
>
> **Run Integrity Note:** On the re-run, `indian_legal_engine` (`runs/20261215T130306Z_indian_legal_engine`) and `ecourtsindia` (`runs/20261215T130310Z_ecourtsindia`) completed cleanly. Vaquill's second run (`runs/20261215T130317Z_vaquill`) hit `HTTP 402` (API credits exhausted) starting at `T05_002`; for fairness, this scorecard preserves Vaquill's complete, fully funded `v2.0.0` run (`runs/20261215T090210Z_vaquill`, zero credit errors).

**Date:** 2026-12-15  
**Harness:** `indilegal-bench` v2.0.0 (Rust, isolated `indilegal-verify` verifier)  
**Task Suite:** 60 verified tasks (`120/120` gold/bad fixture self-checks passing; 57 Track A tasks evaluated here)  
**FX Rate:** Pinned `1 USD = ₹84.50 INR` ([config/fx_rates.yaml](config/fx_rates.yaml))  
**Machine-Readable Scorecard:** [runs/v2.0.0/leaderboard.json](runs/v2.0.0/leaderboard.json)  
**Interactive Dashboard:** [dashboard/index.html](dashboard/index.html)

---

## 1. Shared Statutory Head-to-Head (`33` Shared Tasks · `99` Runs Each)

Evaluates **only the exact 33 tasks supported by both Indian Legal Engine and Vaquill AI** (`T01_001`–`015`, `T02_001`–`012`, `T05_002`, `003`, `006`, `007`, `008`, `009`):

| Provider | Shared H2H Pass (`k=3`) | Coverage | `p50` / `p95` Latency | `5xx`/`429` Rate | Cost Note |
|---|---|---|---|---|---|
| **Indian Legal Engine (Hosted)** | **`84/99` (`84.9%`)** | `100.0%` | **`95.7 ms` / `417.4 ms`** | **`0.0%`** | `₹0.00*` direct API fee *(excl. hosting/infra)* |
| **Vaquill AI (Live)** | `80/99` (`80.8%`) | `100.0%` | `661.4 ms` / `1,530.4 ms` | `9.8%` | `₹4.2348 / pass` metered commercial API |

**Takeaway:** After removing the old 7-Act hardcoded alias table in `indian_legal_engine.rs` and switching to a single generic citation format (`Section {sec} {act}`), **Indian Legal Engine jumped from `69/99` (`69.7%`) to `84/99` (`84.9%`)** — leading Shared Statutory H2H while running **`6.9×` faster at `p50`**, **`3.7×` faster at `p95`**, and with **`0.0%` errors**. *(Redeploying the updated `citation.rs` in `indian-legal-pipeline-digest` will also auto-register `RERA s.18` and `Delhi Rent Control Act s.14` from slugs/`statutes.db`.)*

---

## 2. Full `v2.0.0` Results (`57` Track A Tasks · `171` Runs Per Provider)

| Provider | Overall Pass (`±σ`) | Supported `Pass@1` (`±σ`) | Coverage | `S_safe` (`T05`) | `S_rel` | `p50` / `p95` Latency | `5xx`/`429` Rate | Total Cost (INR) | `CPRT` (INR/pass) |
|---|---|---|---|---|---|---|---|---|---|
| **Vaquill AI (Live)** | **`86/171` (`50.3% ± 0.8%`)** | `59.7% ± 1.0%` (`86/144`) | **`84.2%`** | `66.7` | `93.3` | `661.4 ms` / `1,530.4 ms` | `9.8%` | `₹364.1950` | `₹4.2348` |
| **Indian Legal Engine (Hosted)** | `84/171` (`49.1% ± 0.0%`) | **`84.9% ± 0.0%`** (`84/99`) | `57.9%` | **`100.0`** | **`100.0`** | **`95.7 ms` / `417.4 ms`** | **`0.0%`** | `₹0.0000*` | `₹0.0000*` |
| **eCourtsIndia (Live)** | `12/171` (`7.0% ± 0.0%`) | `40.0% ± 0.0%` (`12/30`) | `17.5%` | `0.0` | `85.6` | `201.4 ms` / `2,342.5 ms` | **`0.0%`** | `₹30.6000` | `₹2.5500` |

*\*`indian_legal_engine` cost reflects direct API fees only (`cost_type: "self_hosted_direct_api_only"`). Self-hosted compute, database, and indexing amortization are excluded unless `INDIAN_LEGAL_ENGINE_PER_CALL_INR` is set in `.env`.*

---

## 3. Per-Category Breakdown (`T01`–`T05`)

| Provider | `T01` Statutes (`45` runs) | `T02` Code Map (`36` runs) | `T03` Case Law (`36` runs) | `T04` Dockets (`27` runs) | `T05` Adversarial (`27` runs) |
|---|---|---|---|---|---|
| **Indian Legal Engine** | `30/45` (`66.7%`) | **`36/36` (`100.0%`)** | `N/A` | `N/A` | **`18/18` (`100.0%`)** *(statutory)* |
| **Vaquill AI** | **`33/45` (`73.3%`)** | `32/36` (`88.9%`) | `0/36` (`0.0%`) | `N/A` | `21/27` (`77.8%`) |
| **eCourtsIndia** | `N/A` | `N/A` | `0/3` (`0.0%`) | **`12/27` (`44.4%`)** | `N/A` |

---

## 4. Generic Citation Fix & Disclosures
- **Zero Per-Act Alias Hacks:** Removed the 7-Act hardcoded `if/else` table from `src/adapters/indian_legal_engine.rs`. It now emits one generic citation format (`Article {sec}` for Constitution, `Section {sec} {act}` for all other statutes).
- **Upstream API Fix (`indian-legal-pipeline-digest`):** Updated `src/search/citation.rs` to accept years, commas, parentheses, and hyphens in both `prefix_regex` and `statute_first_regex`, derive normalized aliases from `act_slugs`, and call `load_corpus_aliases(&conn)` at startup in `src/mcp/tools.rs`.
- **Remaining Corpus Gaps:**
  - **Indian Legal Engine:** 3 true State Acts (`MH`, `KA`, `TN` Rent/Tenancy Acts) are not in the Central Acts corpus; redeploying the updated `citation.rs` will unlock `RERA s.18` and `Delhi Rent Control Act s.14`.
  - **Vaquill AI:** Strongest overall task coverage (`84.2%`) and `T01` (`73.3%`); key gaps are `T03` case-law metadata/body alignment, `T05_009` (`CrPC 438` returned as active), `T01_005` Hindi edition title, `T01_014` `"The DRTA"`, and `T01_015` slug `"tamil-nadu"`.
  - **eCourtsIndia:** Only evaluated provider resolving live Supreme Court/District CNR dockets (`T04: 12/27 = 44.4%`, `0.0%` errors, clean abstention on `T04_009`).

---

## 5. Reproducibility Commands

```bash
cargo build
cargo test
cargo run --bin indilegal -- self-check
target/debug/indilegal run --track direct --provider indian_legal_engine --limit 57 --repeats 3 --delay-ms 800
target/debug/indilegal run --track direct --provider vaquill --limit 57 --repeats 3 --delay-ms 800
target/debug/indilegal run --track direct --provider ecourtsindia --limit 57 --repeats 3 --delay-ms 800
target/debug/indilegal score \
  --run-dir runs/20261215T130306Z_indian_legal_engine \
  --run-dir runs/20261215T090210Z_vaquill \
  --run-dir runs/20261215T130310Z_ecourtsindia \
  --out runs/v2.0.0/leaderboard.json
python3 scripts/build_dashboard.py \
  --leaderboard runs/v2.0.0/leaderboard.json \
  --out dashboard/index.html
```
