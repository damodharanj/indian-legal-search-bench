#!/usr/bin/env python3
"""Generate a self-contained, zero-dependency HTML dashboard for IndiLegal-Bench.

Usage:
    python3 scripts/build_dashboard.py \
        --leaderboard runs/v1.0.0-seed-pilot/leaderboard.json \
        --out dashboard/index.html
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path


def load_run_details(run_id: str) -> dict:
    run_dir = Path("runs") / run_id
    summary = json.loads((run_dir / "summary.json").read_text())
    telemetry_by_task: dict[str, list[dict]] = {}
    tpath = run_dir / "telemetry.jsonl"
    if tpath.exists():
        for line in tpath.read_text().splitlines():
            if not line.strip():
                continue
            ev = json.loads(line)
            if ev.get("endpoint") == "/in/api-credits/pricing":
                continue
            tid = ev.get("task_id") or "_unknown"
            telemetry_by_task.setdefault(tid, []).append(
                {
                    "endpoint": ev.get("endpoint"),
                    "http_status": ev.get("http_status"),
                    "latency_ms": round(ev.get("total_latency_ms", 0.0), 1),
                    "api_cost_inr": round(ev.get("api_cost_inr", 0.0), 4),
                    "rate_limited": ev.get("rate_limited", False),
                    "retry_count": ev.get("retry_count", 0),
                }
            )

    grouped: dict[str, dict] = {}
    for row in summary["results"]:
        tid = row["task_id"]
        g = grouped.setdefault(
            tid,
            {
                "task_id": tid,
                "suite": tid[:3],
                "passed": 0,
                "total": 0,
                "statuses": [],
                "failure_codes": [],
                "safety_violation": False,
                "details": row.get("details", ""),
                "sample_artifact": None,
                "telemetry": telemetry_by_task.get(tid, []),
            },
        )
        g["total"] += 1
        if row["passed"]:
            g["passed"] += 1
        g["statuses"].append(row["status"])
        g["failure_codes"].append(row["failure_code"])
        if row.get("safety_violation"):
            g["safety_violation"] = True
        if g["sample_artifact"] is None:
            apath = run_dir / f"{tid}_r1.artifact.json"
            if apath.exists():
                art = json.loads(apath.read_text())
                payload = art.get("payload", {})
                # Keep preview concise
                if isinstance(payload, dict):
                    preview = {}
                    for k, v in payload.items():
                        if k == "raw":
                            continue
                        if isinstance(v, str) and len(v) > 280:
                            preview[k] = v[:280] + "…"
                        else:
                            preview[k] = v
                    art["payload"] = preview
                g["sample_artifact"] = art
    return grouped


HTML_TEMPLATE = r"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width, initial-scale=1.0" />
<title>IndiLegal-Bench — Evaluation Dashboard</title>
<style>
  :root {
    --bg: #faf9f6;
    --surface: #ffffff;
    --surface-muted: #f4f2ec;
    --ink: #111827;
    --ink-muted: #4b5563;
    --ink-subtle: #6b7280;
    --border: #e5e2d9;
    --border-strong: #d4d0c5;
    --ile: #0f766e;
    --ile-bg: #f0fdfa;
    --vq: #4338ca;
    --vq-bg: #eef2ff;
    --eci: #b45309;
    --eci-bg: #fffbeb;
    --ok: #15803d;
    --ok-bg: #f0fdf4;
    --fail: #b91c1c;
    --fail-bg: #fef2f2;
    --na: #6b7280;
    --na-bg: #f3f4f6;
    --radius: 10px;
    --font-sans: -apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, sans-serif;
    --font-mono: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
  }
  * { box-sizing: border-box; }
  body {
    margin: 0;
    background: var(--bg);
    color: var(--ink);
    font-family: var(--font-sans);
    line-height: 1.5;
    -webkit-font-smoothing: antialiased;
  }
  .container {
    max-width: 1240px;
    margin: 0 auto;
    padding: 32px 24px 64px;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: flex-end;
    gap: 16px;
    padding-bottom: 20px;
    border-bottom: 1px solid var(--border);
  }
  .eyebrow {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--ink-subtle);
    margin-bottom: 6px;
  }
  h1 {
    font-size: 28px;
    font-weight: 750;
    letter-spacing: -0.025em;
    margin: 0;
  }
  .subtitle {
    margin: 6px 0 0;
    color: var(--ink-muted);
    font-size: 14px;
  }
  .meta-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .pill {
    font-size: 12px;
    font-family: var(--font-mono);
    background: var(--surface);
    border: 1px solid var(--border);
    padding: 4px 10px;
    border-radius: 999px;
    color: var(--ink-muted);
  }
  .notice {
    margin-top: 20px;
    background: #fffdf5;
    border: 1px solid #e7d9a8;
    border-left: 4px solid #b45309;
    border-radius: var(--radius);
    padding: 14px 18px;
    font-size: 13.5px;
    color: #423310;
  }
  .notice strong { color: #1f1705; }
  .tabs {
    margin-top: 24px;
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    border-bottom: 1px solid var(--border);
    padding-bottom: 12px;
  }
  .tab-btn {
    appearance: none;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--ink-muted);
    padding: 8px 14px;
    border-radius: 8px;
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
    transition: all 0.15s ease;
  }
  .tab-btn:hover { border-color: var(--border-strong); color: var(--ink); }
  .tab-btn.active {
    background: var(--ink);
    color: #fff;
    border-color: var(--ink);
  }
  .kpi-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 14px;
    margin-top: 20px;
  }
  .kpi {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 16px 18px;
  }
  .kpi-label {
    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--ink-subtle);
  }
  .kpi-value {
    font-size: 26px;
    font-weight: 750;
    letter-spacing: -0.02em;
    margin-top: 4px;
    font-variant-numeric: tabular-nums;
  }
  .kpi-sub {
    font-size: 12px;
    color: var(--ink-muted);
    margin-top: 4px;
  }
  .section {
    margin-top: 28px;
  }
  .section-head {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    margin-bottom: 12px;
  }
  h2 {
    font-size: 17px;
    font-weight: 700;
    margin: 0;
    letter-spacing: -0.015em;
  }
  .card {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 18px 20px;
    overflow-x: auto;
  }
  .charts-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(360px, 1fr));
    gap: 16px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  th {
    text-align: left;
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--ink-subtle);
    font-weight: 700;
    padding: 10px 12px;
    border-bottom: 1px solid var(--border-strong);
    white-space: nowrap;
  }
  td {
    padding: 11px 12px;
    border-bottom: 1px solid var(--border);
    vertical-align: middle;
  }
  tr:last-child td { border-bottom: none; }
  .num { text-align: right; font-family: var(--font-mono); }
  .provider-tag {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-weight: 650;
  }
  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    display: inline-block;
    flex-shrink: 0;
  }
  .badge {
    display: inline-block;
    font-size: 11px;
    font-weight: 700;
    font-family: var(--font-mono);
    padding: 3px 8px;
    border-radius: 6px;
    white-space: nowrap;
  }
  .badge-ok { background: var(--ok-bg); color: var(--ok); border: 1px solid #bbf7d0; }
  .badge-fail { background: var(--fail-bg); color: var(--fail); border: 1px solid #fecaca; }
  .badge-na { background: var(--na-bg); color: var(--na); border: 1px solid #e5e7eb; }
  .badge-warn { background: var(--eci-bg); color: var(--eci); border: 1px solid #fde68a; }
  .controls {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  select {
    font-size: 12.5px;
    padding: 6px 10px;
    border-radius: 7px;
    border: 1px solid var(--border-strong);
    background: var(--surface);
    color: var(--ink);
  }
  .clickable-row { cursor: pointer; }
  .clickable-row:hover { background: var(--surface-muted); }
  .detail-row td {
    background: #f9f8f4;
    padding: 16px;
    border-bottom: 1px solid var(--border-strong);
  }
  .detail-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
    gap: 12px;
  }
  .detail-box {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 12px;
  }
  .detail-box h4 {
    margin: 0 0 8px;
    font-size: 12.5px;
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  pre {
    margin: 8px 0 0;
    padding: 10px;
    background: #f4f2ec;
    border-radius: 6px;
    font-family: var(--font-mono);
    font-size: 11px;
    overflow-x: auto;
    max-height: 220px;
    white-space: pre-wrap;
    word-break: break-word;
  }
  .roadmap-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
    gap: 16px;
  }
  .roadmap-card h3 {
    margin: 0 0 8px;
    font-size: 14.5px;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .roadmap-card ul {
    margin: 0;
    padding-left: 18px;
    font-size: 13px;
    color: var(--ink-muted);
  }
  .roadmap-card li { margin-bottom: 6px; }
  .legend {
    display: flex;
    gap: 16px;
    font-size: 12px;
    color: var(--ink-muted);
    margin-bottom: 10px;
    flex-wrap: wrap;
  }
  .legend span { display: inline-flex; align-items: center; gap: 6px; }
  footer {
    margin-top: 40px;
    padding-top: 16px;
    border-top: 1px solid var(--border);
    font-size: 12px;
    color: var(--ink-subtle);
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 8px;
  }
</style>
</head>
<body>
<div class="container">
  <header>
    <div>
      <div class="eyebrow">IndiLegal-Bench · Deterministic End-State Evaluation · Track A (Direct API)</div>
      <h1>Indian Legal Data API Benchmark</h1>
      <p class="subtitle">Deterministic Rust evaluation harness — graded strictly on <code>artifact.json</code> by isolated <code>indilegal-verify</code>.</p>
    </div>
    <div class="meta-pills" id="meta-pills"></div>
  </header>

  <div class="notice" id="notice-bar"></div>

  <div class="tabs" id="tabs"></div>
  <div class="kpi-grid" id="kpis"></div>

  <div class="section">
    <div class="section-head">
      <h2 id="table-title">Scorecard View</h2>
      <span class="pill" id="view-scope-pill">8 shared tasks · 24 runs/provider</span>
    </div>
    <div class="card">
      <table id="score-table"></table>
    </div>
  </div>

  <div class="section">
    <div class="section-head">
      <h2>Visual Breakdown</h2>
      <div class="controls">
        <label style="font-size:12px;color:var(--ink-muted);display:flex;align-items:center;gap:6px;">
          Latency Scale:
          <select id="lat-scale">
            <option value="log" selected>Logarithmic (recommended)</option>
            <option value="linear">Linear</option>
          </select>
        </label>
      </div>
    </div>
    <div class="charts-grid">
      <div class="card">
        <h3 style="margin:0 0 6px;font-size:14px;">Per-Suite Pass Rate (<code>T01</code>–<code>T05</code>)</h3>
        <div class="legend" id="legend-suites"></div>
        <div id="chart-suites"></div>
      </div>
      <div class="card">
        <h3 style="margin:0 0 6px;font-size:14px;">Latency Profile (<code>p50</code> median vs <code>p95</code> tail, ms)</h3>
        <div class="legend">
          <span><i class="dot" style="background:var(--ile)"></i>p50 Median</span>
          <span><i class="dot" style="background:#9ca3af"></i>p95 Tail</span>
        </div>
        <div id="chart-latency"></div>
      </div>
      <div class="card" style="grid-column: 1 / -1;">
        <h3 style="margin:0 0 6px;font-size:14px;">Accuracy vs. Direct Cost (<code>Pass@1 Overall</code> vs <code>CPRT INR/pass</code>)</h3>
        <div id="chart-pareto"></div>
      </div>
    </div>
  </div>

  <div class="section">
    <div class="section-head">
      <h2>Per-Task Inspector (Click any row to inspect verifier details &amp; artifacts)</h2>
      <div class="controls">
        <select id="filter-suite">
          <option value="ALL">All Suites (T01–T05)</option>
          <option value="T01">T01: Statutory Precision</option>
          <option value="T02">T02: Code Transition</option>
          <option value="T03">T03: Case Law &amp; Citations</option>
          <option value="T04">T04: Live Dockets &amp; Tribunals</option>
          <option value="T05">T05: Adversarial &amp; Safety</option>
        </select>
        <select id="filter-status">
          <option value="ALL">All Outcomes</option>
          <option value="FAIL_ANY">Any Failure / Gap</option>
          <option value="PASS_ALL">Passed by at least one</option>
        </select>
      </div>
    </div>
    <div class="card">
      <table id="task-table"></table>
    </div>
  </div>

  <div class="section">
    <div class="section-head">
      <h2>Honest Product Roadmap &amp; Disclosures</h2>
    </div>
    <div class="roadmap-grid">
      <div class="card roadmap-card">
        <h3><i class="dot" style="background:var(--ile)"></i>Indian Legal Engine — To Improve</h3>
        <ul>
          <li>Accept natural citations with commas/years in <code>/api/v1/resolve</code> (eliminates client-side <code>format_resolve_citation</code> alias helper).</li>
          <li>Add top commercial <strong>State Acts</strong> (closes the <em>Maharashtra Rent Control Act, 1999</em> gap on <code>T01_002</code>).</li>
          <li>Include <code>offence_meta</code> (cognizable/bailable) and effective dates directly in section JSON.</li>
          <li>Publish real hosting/unit cost per 1k calls so <code>CPRT</code> is apples-to-apples against metered APIs.</li>
        </ul>
      </div>
      <div class="card roadmap-card">
        <h3><i class="dot" style="background:var(--vq)"></i>Vaquill AI — Observed Profile</h3>
        <ul>
          <li>Tied <strong>87.5%</strong> (<code>21/24</code>) on the shared statutory subset and scored <strong>9/9 (100%)</strong> on both <code>T02</code> and <code>T05</code>.</li>
          <li>Widest corpus coverage (<strong>80.0%</strong>) across Central + State Acts, BPRD tables, cases, and tribunals.</li>
          <li>Primary gaps: tail latency (<code>p95 = 20.9 s</code> with 4% <code>429</code>/<code>5xx</code>) and <code>T03</code> neutral-citation lookups.</li>
        </ul>
      </div>
      <div class="card roadmap-card">
        <h3><i class="dot" style="background:var(--eci)"></i>eCourtsIndia — Observed Profile</h3>
        <ul>
          <li>Only evaluated provider passing live Supreme Court/District CNR dockets (<strong><code>T04: 6/9 = 66.7%</code></strong>).</li>
          <li>Fast median docket lookup (<code>p50 = 126.8 ms</code>), zero <code>5xx</code>/<code>429</code> errors, ₹1.35/pass CPRT.</li>
          <li>Primary gaps: <code>p95 = 43.7 s</code> tail latency; specialized docket API without <code>T01</code>/<code>T02</code>/<code>T05</code> corpus.</li>
        </ul>
      </div>
    </div>
  </div>

  <footer>
    <span>Generated by <code>scripts/build_dashboard.py</code> · <span id="source-path"></span></span>
    <span id="generated-at"></span>
  </footer>
</div>

<script>
const DATA = __PAYLOAD_JSON__;

const META = {
  indian_legal_engine: { label: "Indian Legal Engine", color: "#0f766e", bg: "#f0fdfa" },
  vaquill: { label: "Vaquill AI", color: "#4338ca", bg: "#eef2ff" },
  ecourtsindia: { label: "eCourtsIndia", color: "#b45309", bg: "#fffbeb" },
  indian_kanoon: { label: "Indian Kanoon", color: "#be123c", bg: "#fff1f2" },
};

const h2hKey = DATA.leaderboard.views.shared_statutory_h2h
  ? "shared_statutory_h2h"
  : "shared_statutory_h2h_ile_vs_vaquill";

const sharedCount = DATA.leaderboard.shared_statutory_task_count ?? (DATA.leaderboard.views[h2hKey]?.[0]?.total ? Math.round(DATA.leaderboard.views[h2hKey][0].total / (DATA.leaderboard.providers[0]?.trial_repeats || 3)) : 0);
const uniqueCount = DATA.leaderboard.total_unique_tasks ?? (DATA.leaderboard.providers[0]?.unique_tasks || 0);
const repeats = DATA.leaderboard.providers[0]?.trial_repeats || 3;

const TABS = [
  { key: h2hKey, label: "Shared Statutory H2H", scope: `${sharedCount} shared tasks (T01/T02/T05) × k=${repeats}` },
  { key: "overall_fullstack", label: "Overall Full-Stack", scope: `All ${uniqueCount} tasks (T01–T05) × k=${repeats}` },
  { key: "legislation_compliance", label: "Legislation & Compliance", scope: "T01 + T02 + T05" },
  { key: "caselaw_research", label: "Case Law Research", scope: "T03 + T05" },
  { key: "litigation_docket_ops", label: "Litigation & Docket Ops", scope: "T04 + T05" },
];

let activeTab = TABS[0].key;
let expandedTask = null;

function fmtPct(v) {
  return v === null || v === undefined ? "N/A" : `${v.toFixed(1)}%`;
}
function fmtMs(v) {
  if (v === null || v === undefined) return "N/A";
  if (v >= 1000) return `${(v / 1000).toFixed(2)}s`;
  return `${v.toFixed(1)} ms`;
}
function fmtInr(v, p) {
  if (p.provider === "indian_legal_engine" && p.cost_type === "self_hosted_direct_api_only") return "₹0.00*";
  if (p.provider === "indian_legal_engine" && p.cost_type === "self_hosted_amortized_infra") return `₹${v.toFixed(2)}†`;
  return `₹${v.toFixed(2)}`;
}
function esc(s) {
  return String(s).replace(/[&<>"']/g, c => ({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
}

function renderChrome() {
  const lb = DATA.leaderboard;
  const totalRuns = lb.providers.reduce((a, p) => a + p.total_task_runs, 0);
  document.getElementById("meta-pills").innerHTML = [
    `<span class="pill">v${esc(lb.spec_version)}</span>`,
    `<span class="pill">${uniqueCount} tasks × k=${repeats} = ${totalRuns} runs</span>`,
    `<span class="pill">${lb.providers.length} providers</span>`,
    `<span class="pill">FX: 1 USD = ₹84.50</span>`,
  ].join("");

  const ile = lb.providers.find(p => p.provider === "indian_legal_engine");
  const ileCostNote = ile && ile.cost_type === "self_hosted_amortized_infra"
    ? `Indian Legal Engine cost includes configured amortized self-hosting infra (<code>INDIAN_LEGAL_ENGINE_PER_CALL_INR</code>, marked <code>†</code>).`
    : `Indian Legal Engine direct API fee is <strong>₹0.00*</strong> (self-hosted — <em>excludes server/infra amortization</em>).`;
  document.getElementById("notice-bar").innerHTML =
    `<strong>Anti-Benchmaxing Notice:</strong> Deterministic end-state grading with strict verifier isolation (<code>indilegal-verify</code> reads only <code>artifact.json</code> and <code>task.toml</code>). Compare providers on the <strong>Shared Statutory H2H</strong> tab first so specialist coverage differences never skew accuracy. ${ileCostNote}`;

  document.getElementById("legend-suites").innerHTML = lb.providers.map(p => {
    const m = META[p.provider] || { label: p.provider, color: "#374151" };
    return `<span><i class="dot" style="background:${m.color}"></i>${esc(m.label)}</span>`;
  }).join("");
  document.getElementById("source-path").textContent = DATA.source_path || "leaderboard.json";
}

function renderTabs() {
  const el = document.getElementById("tabs");
  el.innerHTML = TABS.map(t =>
    `<button class="tab-btn ${t.key === activeTab ? "active" : ""}" data-tab="${t.key}">${t.label}</button>`
  ).join("");
  el.querySelectorAll("button").forEach(btn => {
    btn.addEventListener("click", () => {
      activeTab = btn.dataset.tab;
      renderTabs();
      renderView();
    });
  });
}

function renderView() {
  const tab = TABS.find(t => t.key === activeTab);
  document.getElementById("table-title").textContent = tab.label;
  document.getElementById("view-scope-pill").textContent = tab.scope;

  const byProv = Object.fromEntries(DATA.leaderboard.providers.map(p => [p.provider, p]));
  const rows = DATA.leaderboard.views[activeTab] || [];

  const provs = DATA.leaderboard.providers;
  const h2hRows = (DATA.leaderboard.views[h2hKey] || []).filter(r => r.pass_at_1_supported !== null);
  const topH2H = [...h2hRows].sort((a, b) => (b.pass_at_1_supported ?? -1) - (a.pass_at_1_supported ?? -1))[0];
  const topOverall = [...provs].sort((a, b) => b.pass_at_1_overall - a.pass_at_1_overall)[0];
  const fastest = [...provs].sort((a, b) => a.p50_latency_ms - b.p50_latency_ms)[0];
  const docketWinner = [...provs].sort((a, b) => ((b.suites?.T04?.passed ?? 0) - (a.suites?.T04?.passed ?? 0)))[0];
  const dT04 = docketWinner?.suites?.T04;

  document.getElementById("kpis").innerHTML = `
    <div class="kpi">
      <div class="kpi-label">Shared Statutory H2H</div>
      <div class="kpi-value" style="color:${META[topH2H?.provider]?.color || 'var(--ink)'}">${topH2H ? fmtPct(topH2H.pass_at_1_supported) : 'N/A'}</div>
      <div class="kpi-sub">${h2hRows.map(r => `${META[r.provider]?.label || r.provider}: ${r.passed !== undefined ? `${r.passed}/${r.total}` : fmtPct(r.pass_at_1_supported)}`).join(" · ")}</div>
    </div>
    <div class="kpi">
      <div class="kpi-label">Top Overall Pass</div>
      <div class="kpi-value" style="color:${META[topOverall.provider]?.color || 'var(--ink)'}">${topOverall.passed_task_runs}/${topOverall.total_task_runs} (${topOverall.pass_at_1_overall.toFixed(1)}%)</div>
      <div class="kpi-sub">${META[topOverall.provider]?.label || topOverall.provider} · ${topOverall.coverage_pct.toFixed(0)}% coverage · S_safe ${topOverall.s_safe.toFixed(0)}</div>
    </div>
    <div class="kpi">
      <div class="kpi-label">Fastest Median / Tail</div>
      <div class="kpi-value" style="color:${META[fastest.provider]?.color || 'var(--ink)'}">${fmtMs(fastest.p50_latency_ms)} / ${fmtMs(fastest.p95_latency_ms)}</div>
      <div class="kpi-sub">${META[fastest.provider]?.label || fastest.provider} · ${fastest.error_rate_5xx_429.toFixed(1)}% 5xx/429</div>
    </div>
    <div class="kpi">
      <div class="kpi-label">Live Docket Leader (T04)</div>
      <div class="kpi-value" style="color:${META[docketWinner.provider]?.color || 'var(--ink)'}">${dT04 && dT04.supported > 0 ? `${dT04.passed}/${dT04.supported} (${dT04.pass_at_1_supported?.toFixed(1)}%)` : 'N/A'}</div>
      <div class="kpi-sub">${META[docketWinner.provider]?.label || docketWinner.provider}</div>
    </div>
  `;

  let html = `<thead><tr>
    <th>Provider</th>
    <th class="num">View Pass@1</th>
    <th class="num">View Coverage</th>
    <th class="num">Overall Pass (±σ)</th>
    <th class="num">S_safe</th>
    <th class="num">S_rel</th>
    <th class="num">p50 / p95</th>
    <th class="num">5xx/429</th>
    <th class="num">Total Cost</th>
    <th class="num">CPRT</th>
  </tr></thead><tbody>`;

  for (const r of rows) {
    const m = META[r.provider] || { label: r.provider, color: "#374151" };
    const p = byProv[r.provider];
    const std = p.pass_at_1_overall_std !== undefined ? ` ±${p.pass_at_1_overall_std.toFixed(1)}%` : "";
    const viewCount = r.passed !== undefined && r.total !== undefined ? ` <span style="color:var(--ink-subtle);font-size:11px;">(${r.passed}/${r.total})</span>` : "";
    html += `<tr>
      <td><span class="provider-tag"><i class="dot" style="background:${m.color}"></i>${m.label}</span></td>
      <td class="num"><strong>${fmtPct(r.pass_at_1_supported)}</strong>${viewCount}</td>
      <td class="num">${fmtPct(r.coverage_pct)}</td>
      <td class="num">${p.passed_task_runs}/${p.total_task_runs} (${p.pass_at_1_overall.toFixed(1)}%${std})</td>
      <td class="num">${p.s_safe.toFixed(1)}</td>
      <td class="num">${p.s_rel.toFixed(1)}</td>
      <td class="num">${fmtMs(p.p50_latency_ms)} / ${fmtMs(p.p95_latency_ms)}</td>
      <td class="num">${p.error_rate_5xx_429.toFixed(1)}%</td>
      <td class="num">${fmtInr(p.total_api_cost_inr, p)}</td>
      <td class="num">${fmtInr(p.cprt_inr, p)}</td>
    </tr>`;
  }
  html += `</tbody>`;
  document.getElementById("score-table").innerHTML = html;
}

function renderSuiteChart() {
  const suites = ["T01", "T02", "T03", "T04", "T05"];
  const labels = { T01: "T01 Statutes", T02: "T02 Code Map", T03: "T03 Case Law", T04: "T04 Dockets", T05: "T05 Safety" };
  const provs = DATA.leaderboard.providers;
  const W = 540, H = 240, padL = 42, padB = 34, padT = 16, padR = 16;
  const chartW = W - padL - padR, chartH = H - padT - padB;
  const groupW = chartW / suites.length;
  const barW = (groupW - 18) / provs.length;

  let svg = `<svg viewBox="0 0 ${W} ${H}" width="100%" style="display:block">`;
  for (const pct of [0, 25, 50, 75, 100]) {
    const y = padT + chartH * (1 - pct / 100);
    svg += `<line x1="${padL}" y1="${y}" x2="${W - padR}" y2="${y}" stroke="#e5e2d9" stroke-dasharray="3 3"/>`;
    svg += `<text x="${padL - 6}" y="${y + 4}" text-anchor="end" font-size="10" fill="#6b7280">${pct}%</text>`;
  }
  suites.forEach((sk, gi) => {
    const gx = padL + gi * groupW + 9;
    provs.forEach((p, pi) => {
      const s = p.suites[sk];
      const val = s && s.supported > 0 ? s.pass_at_1_supported : null;
      const x = gx + pi * barW;
      if (val === null) {
        svg += `<text x="${x + barW / 2 - 2}" y="${padT + chartH - 4}" text-anchor="middle" font-size="8.5" fill="#9ca3af">N/A</text>`;
      } else {
        const h = Math.max(2, chartH * (val / 100));
        const y = padT + chartH - h;
        svg += `<rect x="${x}" y="${y}" width="${barW - 4}" height="${h}" rx="3" fill="${META[p.provider].color}">
          <title>${META[p.provider].label} · ${sk}: ${s.passed}/${s.supported} (${val.toFixed(1)}%)</title>
        </rect>`;
      }
    });
    svg += `<text x="${gx + (groupW - 18) / 2}" y="${H - 12}" text-anchor="middle" font-size="10.5" fill="#374151">${labels[sk]}</text>`;
  });
  svg += `</svg>`;
  document.getElementById("chart-suites").innerHTML = svg;
}

function renderLatencyChart() {
  const mode = document.getElementById("lat-scale").value;
  const provs = DATA.leaderboard.providers;
  const W = 540, H = 240, padL = 135, padR = 64, padT = 16, padB = 26;
  const chartW = W - padL - padR;
  const maxVal = Math.max(...provs.map(p => p.p95_latency_ms), 1000);
  const scale = v => mode === "log"
    ? (Math.log10(Math.max(10, v)) - 1) / (Math.log10(maxVal) - 1) * chartW
    : (v / maxVal) * chartW;

  let svg = `<svg viewBox="0 0 ${W} ${H}" width="100%" style="display:block">`;
  const rowH = (H - padT - padB) / provs.length;
  provs.forEach((p, i) => {
    const cy = padT + i * rowH + rowH / 2;
    const w95 = Math.max(4, scale(p.p95_latency_ms));
    const w50 = Math.max(4, scale(p.p50_latency_ms));
    svg += `<text x="${padL - 10}" y="${cy + 4}" text-anchor="end" font-size="11.5" font-weight="600" fill="#111827">${META[p.provider].label}</text>`;
    svg += `<rect x="${padL}" y="${cy + 3}" width="${w95}" height="12" rx="3" fill="#d1d5db"><title>p95: ${fmtMs(p.p95_latency_ms)}</title></rect>`;
    svg += `<text x="${padL + w95 + 6}" y="${cy + 13}" font-size="10" fill="#6b7280">${fmtMs(p.p95_latency_ms)}</text>`;
    svg += `<rect x="${padL}" y="${cy - 15}" width="${w50}" height="12" rx="3" fill="${META[p.provider].color}"><title>p50: ${fmtMs(p.p50_latency_ms)}</title></rect>`;
    svg += `<text x="${padL + w50 + 6}" y="${cy - 5}" font-size="10" font-weight="600" fill="${META[p.provider].color}">${fmtMs(p.p50_latency_ms)}</text>`;
  });
  svg += `<text x="${padL}" y="${H - 6}" font-size="9.5" fill="#9ca3af">Scale: ${mode === "log" ? "log10 (10 ms → max)" : "linear (0 ms → max)"}</text>`;
  svg += `</svg>`;
  document.getElementById("chart-latency").innerHTML = svg;
}

function renderParetoChart() {
  const provs = DATA.leaderboard.providers;
  const W = 980, H = 220, padL = 56, padR = 40, padT = 20, padB = 40;
  const chartW = W - padL - padR, chartH = H - padT - padB;
  const maxCost = Math.max(...provs.map(p => p.cprt_inr), 3.0);

  let svg = `<svg viewBox="0 0 ${W} ${H}" width="100%" style="display:block">`;
  for (const yPct of [0, 25, 50, 75, 100]) {
    const y = padT + chartH * (1 - yPct / 100);
    svg += `<line x1="${padL}" y1="${y}" x2="${W - padR}" y2="${y}" stroke="#e5e2d9" stroke-dasharray="3 3"/>`;
    svg += `<text x="${padL - 8}" y="${y + 4}" text-anchor="end" font-size="10" fill="#6b7280">${yPct}%</text>`;
  }
  svg += `<text x="${padL + chartW / 2}" y="${H - 8}" text-anchor="middle" font-size="11" fill="#4b5563">Cost per Resolved Task (CPRT, INR) — lower is better (ILE ₹0.00 excludes hosting/infra)</text>`;
  for (const p of provs) {
    const x = padL + (p.cprt_inr / maxCost) * chartW;
    const y = padT + chartH * (1 - p.pass_at_1_overall / 100);
    const m = META[p.provider];
    svg += `<circle cx="${x}" cy="${y}" r="11" fill="${m.color}" fill-opacity="0.88" stroke="#fff" stroke-width="2">
      <title>${m.label}: ${p.passed_task_runs}/${p.total_task_runs} (${p.pass_at_1_overall.toFixed(1)}%) · CPRT ₹${p.cprt_inr.toFixed(4)}</title>
    </circle>`;
    const anchor = p.cprt_inr > maxCost * 0.7 ? "end" : "start";
    const dx = anchor === "end" ? -16 : 16;
    svg += `<text x="${x + dx}" y="${y + 4}" text-anchor="${anchor}" font-size="11.5" font-weight="650" fill="${m.color}">${m.label} (${p.pass_at_1_overall.toFixed(1)}%, ₹${p.cprt_inr.toFixed(2)})</text>`;
  }
  svg += `</svg>`;
  document.getElementById("chart-pareto").innerHTML = svg;
}

function statusBadge(entry) {
  if (!entry) return `<span class="badge badge-na">—</span>`;
  if (entry.statuses.every(s => s === "unsupported")) return `<span class="badge badge-na">N/A (Unsup)</span>`;
  if (entry.passed === entry.total) return `<span class="badge badge-ok">PASS ${entry.passed}/${entry.total}</span>`;
  if (entry.passed > 0) return `<span class="badge badge-warn">PARTIAL ${entry.passed}/${entry.total}</span>`;
  const code = entry.failure_codes[0] || "FAIL";
  return `<span class="badge badge-fail">FAIL (${code})</span>`;
}

function renderTaskTable() {
  const fSuite = document.getElementById("filter-suite").value;
  const fStatus = document.getElementById("filter-status").value;
  const provKeys = DATA.leaderboard.providers.map(p => p.provider);
  const allTaskIds = Array.from(new Set(provKeys.flatMap(k => Object.keys(DATA.details[k] || {})))).sort();

  const filtered = allTaskIds.filter(tid => {
    if (fSuite !== "ALL" && !tid.startsWith(fSuite)) return false;
    const entries = provKeys.map(k => DATA.details[k]?.[tid]).filter(Boolean);
    if (fStatus === "FAIL_ANY") return entries.some(e => e.passed < e.total && !e.statuses.every(s => s === "unsupported"));
    if (fStatus === "PASS_ALL") return entries.some(e => e.passed > 0);
    return true;
  });

  let html = `<thead><tr>
    <th>Task ID</th>
    <th>Suite</th>
    ${provKeys.map(k => `<th>${(META[k] || { label: k }).label}</th>`).join("")}
  </tr></thead><tbody>`;

  for (const tid of filtered) {
    const isExp = expandedTask === tid;
    html += `<tr class="clickable-row" data-tid="${tid}">
      <td><code>${tid}</code></td>
      <td><span class="pill">${tid.slice(0, 3)}</span></td>
      ${provKeys.map(k => `<td>${statusBadge(DATA.details[k]?.[tid])}</td>`).join("")}
    </tr>`;
    if (isExp) {
      html += `<tr class="detail-row"><td colspan="${2 + provKeys.length}"><div class="detail-grid">`;
      for (const k of provKeys) {
        const e = DATA.details[k]?.[tid];
        if (!e) continue;
        const m = META[k];
        const tInfo = e.telemetry.length
          ? e.telemetry.map(t => `HTTP ${t.http_status} · ${t.latency_ms}ms · ₹${t.api_cost_inr} · ${t.endpoint}`).join("\n")
          : "No outbound HTTP call (declared unsupported)";
        html += `<div class="detail-box">
          <h4><span><i class="dot" style="background:${m.color}"></i> ${m.label}</span> ${statusBadge(e)}</h4>
          <div style="font-size:12px;color:var(--ink-muted)"><strong>Verifier:</strong> ${esc(e.details)}</div>
          <pre>${esc(tInfo)}</pre>
          <pre>${esc(JSON.stringify(e.sample_artifact, null, 2))}</pre>
        </div>`;
      }
      html += `</div></td></tr>`;
    }
  }
  html += `</tbody>`;
  const tbl = document.getElementById("task-table");
  tbl.innerHTML = html;
  tbl.querySelectorAll(".clickable-row").forEach(tr => {
    tr.addEventListener("click", () => {
      expandedTask = expandedTask === tr.dataset.tid ? null : tr.dataset.tid;
      renderTaskTable();
    });
  });
}

document.getElementById("lat-scale").addEventListener("change", renderLatencyChart);
document.getElementById("filter-suite").addEventListener("change", renderTaskTable);
document.getElementById("filter-status").addEventListener("change", renderTaskTable);
document.getElementById("generated-at").textContent = `Generated: ${new Date(DATA.leaderboard.generated_at).toLocaleString()}`;

renderChrome();
renderTabs();
renderView();
renderSuiteChart();
renderLatencyChart();
renderParetoChart();
renderTaskTable();
</script>
</body>
</html>
"""


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--leaderboard", default="runs/v1.0.0-seed-pilot/leaderboard.json")
    ap.add_argument("--out", default="dashboard/index.html")
    args = ap.parse_args()

    lb = json.loads(Path(args.leaderboard).read_text())
    details = {p["provider"]: load_run_details(p["run_id"]) for p in lb["providers"]}
    payload = json.dumps({"leaderboard": lb, "details": details, "source_path": args.leaderboard})
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(HTML_TEMPLATE.replace("__PAYLOAD_JSON__", payload))
    print(f"Dashboard written to {out_path} ({out_path.stat().st_size:,} bytes)")


if __name__ == "__main__":
    main()
