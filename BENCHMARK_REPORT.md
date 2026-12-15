# IndiLegal-Bench — `v1.0.0-seed-pilot` Benchmark Report (Track A, Direct API)

> [!IMPORTANT]
> **Anti-Benchmaxing Notice:** This is a **15-task seed pilot** (`k = 3` repeats = 45 graded runs per provider, **135 total runs**). It replaces the earlier unpaced run after an internal bias audit fixed two Vaquill adapter asymmetries (full-text section retrieval on `T02`, and removal of an invalid `court` display-name parameter that caused HTTP `422` on `T03_002`) and added polite request pacing (`600–800 ms`) to eliminate synthetic `429` retry storms.

**Date:** 2026-12-15  
**Harness:** `indilegal-bench` v1.0.0 (Rust, isolated `indilegal-verify` child-process verifier)  
**FX Rate:** Pinned `1 USD = ₹84.50 INR` ([config/fx_rates.yaml](config/fx_rates.yaml))  
**Machine-Readable Scorecard:** [runs/v1.0.0-seed-pilot/leaderboard.json](runs/v1.0.0-seed-pilot/leaderboard.json)

---

## 1. Apples-to-Apples Head-to-Head (Shared Statutory Subset)

To prevent coverage/denominator gaming, this table evaluates **only the exact 8 tasks supported by both Indian Legal Engine and Vaquill AI** (`T01_001`–`003`, `T02_001`–`003`, `T05_002`, `T05_003` — 24 graded runs each):

| Provider | Shared Subset Pass (`k=3`) | `T01` (Statutes) | `T02` (Code Map) | `T05` (Shared Safety) | `p50` / `p95` Latency | `5xx`/`429` Rate | Cost Note |
|---|---|---|---|---|---|---|---|
| **Indian Legal Engine (Hosted)** | **`21/24` (`87.5%`)** | `6/9` (`66.7%`) | **`9/9` (`100.0%`)** | **`6/6` (`100.0%`)** | **`100.9 ms` / `377.1 ms`** | **`0.0%`** | `₹0.00` direct API fee *(excludes hosting/infra)* |
| **Vaquill AI (Live)** | **`21/24` (`87.5%`)** | `6/9` (`66.7%`) | **`9/9` (`100.0%`)** | **`6/6` (`100.0%`)** | `636.1 ms` / `20,854.5 ms` | `4.0%` | `₹2.64 / pass` metered API |

**Takeaway:** On shared statutory tasks, **Indian Legal Engine and Vaquill AI tie at `87.5%` accuracy**, while **Indian Legal Engine is 6.3× faster at `p50` and 55× faster at `p95`** with **`0.0%` errors**.

---

## 2. Full 15-Task Seed Pilot Results (`T01`–`T05`, All 45 Runs)

| Provider | Overall Pass (`45` runs) | Supported `Pass@1` | Coverage | `T01` | `T02` | `T03` | `T04` | `T05` | `S_safe` (`T05`) | `p50` / `p95` Latency | Direct API Cost (INR) | `CPRT` (INR/pass) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| **Vaquill AI (Live)** | **`24/45` (`53.3%`)** | `66.7%` (`24/36`) | **`80.0%`** | `6/9` | **`9/9`** | `0/9` | `N/A` | **`9/9`** | **`100.0`** | `636.1 ms` / `20,854.5 ms` | `₹63.3750` | `₹2.6406` |
| **Indian Legal Engine (Hosted)** | `21/45` (`46.7%`) | **`87.5%`** (`21/24`) | `53.3%` | `6/9` | **`9/9`** | `N/A` | `N/A` | `6/6` | **`100.0`** | **`100.9 ms`** / **`377.1 ms`** | `₹0.0000` *(excl. infra)* | `₹0.0000` *(excl. infra)* |
| **eCourtsIndia (Live)** | `6/45` (`13.3%`) | `50.0%` (`6/12`) | `26.7%` | `N/A` | `N/A` | `0/3` | **`6/9`** | `N/A` | `0.0` | `126.8 ms` / `43,699.5 ms` | `₹8.1000` | `₹1.3500` |

*Composite `S_total` is stored in `leaderboard.json` (`ILE: 88.0`, `Vaquill: 64.72`, `eCourtsIndia: 35.22`), but note that `ILE`'s `S_cost = 100.0` assumes `₹0.00` direct API fee (no hosting amortization) and its `S_acc` denominator omits `T03`/`T04`/`T05_001`.*

---

## 3. Actionable Product Roadmap (Where Each Provider Must Improve)

### For Indian Legal Engine (`indian-legal-pipeline-digest`)
1. **Accept natural statutory citations in `/api/v1/resolve`:** Currently fails on comma/year strings like `"Digital Personal Data Protection Act, 2023 1"` and `"Indian Penal Code, 1860 124A"` unless canonicalized client-side to `"DPDP Act 1"` / `"IPC 124A"`. Fixing this server-side removes the need for adapter alias mapping.
2. **Add State Acts coverage:** Missed *Maharashtra Rent Control Act, 1999* (`T01_002`). Adding top commercial State Acts (MH, DL, KA, TN, GJ) closes the main statutory gap vs. Vaquill.
3. **Add `offence_meta` (cognizable/bailable/triable-by) & effective dates** directly in `/api/v1/statutes/{act}/sections/{sec}` JSON responses.
4. **Publish real infra/unit cost & case-law roadmap:** Clarify hosted pricing per 1k calls so `CPRT` is apples-to-apples against metered competitors.

### For Vaquill AI
- Tail latency (`p95 = 20.9 s` due to `429` backoffs) is the primary operational gap vs. Indian Legal Engine (`377 ms`).
- `T03` neutral-citation resolution returned `NotFound` / mismatched citation fields on the 3 landmark Supreme Court cases tested.

### For eCourtsIndia
- Only evaluated provider passing live Supreme Court/District CNR docket resolution (`T04: 6/9`).
- `p95 = 43.7 s` tail latency on docket lookups; `T04_003` needs a verified real tribunal CNR.

---

## 4. Known Disclosure & Next Benchmark Version (`v1.1.0`)
- **Disclosure:** `indian_legal_engine.rs` includes `format_resolve_citation` to convert long Act names (`"Indian Penal Code, 1860"`) to short names (`"IPC 124A"`). All tasks and adapters are open-source in this repo so anyone can inspect or remove it.
- **Next:** Expand from 15 seed tasks to **45–60 held-out unseen tasks** (never tuned against any provider) and add `.github/workflows/ci.yml`.

## 5. Reproduce This Run

```bash
cargo test
cargo run --bin indilegal -- self-check
cargo run --bin indilegal -- run --track direct --provider vaquill --limit 15 --repeats 3 --delay-ms 800
cargo run --bin indilegal -- run --track direct --provider indian_legal_engine --limit 15 --repeats 3 --delay-ms 800
cargo run --bin indilegal -- run --track direct --provider ecourtsindia --limit 15 --repeats 3 --delay-ms 600
cargo run --bin indilegal -- score \
  --run-dir runs/20261215T043633Z_indian_legal_engine \
  --run-dir runs/20261215T043412Z_vaquill \
  --run-dir runs/20261215T043715Z_ecourtsindia \
  --out runs/v1.0.0-seed-pilot/leaderboard.json
```
