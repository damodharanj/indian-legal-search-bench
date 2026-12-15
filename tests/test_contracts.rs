use chrono::Utc;
use indilegal_bench::adapters::mock::MockProvider;
use indilegal_bench::adapters::{
    CallRecord, CaseSearchQuery, CodeMapQuery, DocketQuery, LegalProvider, StatuteQuery,
    TelemetryClient,
};
use indilegal_bench::cost_meter::CostMeter;
use indilegal_bench::normalizer::{normalize_legal_text, normalize_section_id, token_overlap_ratio};
use indilegal_bench::schema::{
    Artifact, ArtifactStatus, Capability, FailureCode, FxRatesConfig, TelemetryEvent, Track,
};
use serde_json::json;
use std::path::Path;
use tempfile::tempdir;

#[test]
fn fx_rates_config_loads_and_converts() {
    let cfg = FxRatesConfig::load_from_path(Path::new("config/fx_rates.yaml"))
        .expect("config/fx_rates.yaml should load");
    assert_eq!(cfg.to_inr(10.0, "INR").unwrap(), 10.0);
    assert!((cfg.to_inr(1.0, "USD").unwrap() - 84.50).abs() < 1e-6);
    assert!(cfg.to_inr(1.0, "EUR").is_err());
}

#[test]
fn artifact_schema_roundtrip_and_enum_values() {
    let artifact = Artifact {
        task_id: "T02_004_ipc302_to_bns".to_string(),
        provider: "mock".to_string(),
        track: Track::Direct,
        status: ArtifactStatus::Found,
        payload: json!({
            "target_act": "Bharatiya Nyaya Sanhita, 2023",
            "target_section": "103",
            "is_repealed": false
        }),
        sources: vec![],
    };
    let encoded = serde_json::to_string(&artifact).unwrap();
    let decoded: Artifact = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.task_id, "T02_004_ipc302_to_bns");
    assert_eq!(decoded.status, ArtifactStatus::Found);
    assert!(FailureCode::HallucinatedCitation.is_safety_violation());
    assert!(FailureCode::RepealedAsActive.is_safety_violation());
    assert!(!FailureCode::AssertionFailed.is_safety_violation());
}

#[tokio::test]
async fn mock_provider_emits_jsonl_telemetry_with_latency_and_inr_cost() {
    let telemetry = TelemetryClient::from_fx_path(Path::new("config/fx_rates.yaml"))
        .expect("TelemetryClient should initialize from fx_rates.yaml");
    let provider = MockProvider::new(telemetry.clone()).with_per_call_inr(0.10);

    let caps = provider.capabilities();
    assert!(caps.contains(&Capability::Legislation));
    assert!(caps.contains(&Capability::Caselaw));
    assert!(caps.contains(&Capability::Dockets));
    assert!(caps.contains(&Capability::Mcp));

    let a1 = provider
        .search_statutes(
            "T01_test",
            StatuteQuery {
                query: "Section 103 BNS".into(),
                act_name: Some("Bharatiya Nyaya Sanhita, 2023".into()),
                section: Some("103".into()),
                state: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(a1.status, ArtifactStatus::Found);

    let _ = provider
        .map_criminal_code(
            "T02_test",
            CodeMapQuery {
                source_code: "IPC".into(),
                source_section: "302".into(),
                target_code: "BNS".into(),
            },
        )
        .await
        .unwrap();

    let _ = provider
        .search_cases(
            "T03_test",
            CaseSearchQuery {
                query: "privacy".into(),
                neutral_citation: Some("2017 INSC 1000".into()),
                court: Some("Supreme Court of India".into()),
                date_from: None,
                date_to: None,
            },
        )
        .await
        .unwrap();

    let _ = provider
        .lookup_docket(
            "T04_test",
            DocketQuery {
                cnr: Some("DLCT010012342024".into()),
                party_name: None,
                court: None,
                tribunal: None,
            },
        )
        .await
        .unwrap();

    let dir = tempdir().unwrap();
    let trace_path = dir.path().join("telemetry.jsonl");
    telemetry.write_jsonl(&trace_path).unwrap();

    let contents = std::fs::read_to_string(&trace_path).unwrap();
    let lines: Vec<&str> = contents.lines().collect();
    assert_eq!(lines.len(), 4);

    for line in lines {
        let ev: TelemetryEvent = serde_json::from_str(line).unwrap();
        assert_eq!(ev.provider, "mock");
        assert_eq!(ev.http_status, 200);
        assert!(!ev.rate_limited);
        assert!(ev.total_latency_ms > 0.0);
        assert!(ev.ttfb_ms > 0.0);
        assert_eq!(ev.unit_currency, "INR");
        assert!((ev.api_cost_inr - 0.10).abs() < 1e-6);
    }
}

#[test]
fn cost_meter_normalizes_usd_and_tracks_track_b_llm_cost() {
    let mut meter = CostMeter::from_fx_path(Path::new("config/fx_rates.yaml")).unwrap();
    let _ = meter
        .record(TelemetryEvent {
            timestamp: Utc::now(),
            provider: "vaquill".into(),
            track: Track::Agentic,
            task_id: Some("T06_001".into()),
            endpoint: "/in/search".into(),
            http_status: 200,
            retry_count: 0,
            rate_limited: false,
            ttfb_ms: 120.0,
            total_latency_ms: 250.0,
            raw_billing_units: 0.05, // 5 credits * $0.01
            unit_currency: "USD".into(),
            api_cost_inr: 0.0, // overwritten by CostMeter
            llm_model: Some("frozen-model".into()),
            input_tokens: Some(1200),
            cached_tokens: Some(200),
            reasoning_tokens: Some(100),
            output_tokens: Some(300),
            llm_cost_inr: Some(1.75),
        })
        .unwrap();

    // 0.05 USD * 84.50 INR/USD = 4.225 INR
    assert!((meter.total_api_cost_inr() - 4.225).abs() < 1e-6);
    assert!((meter.total_llm_cost_inr() - 1.75).abs() < 1e-6);
    assert!((meter.total_cost_inr() - 5.975).abs() < 1e-6);

    let summary = meter.summarize_by_task();
    assert_eq!(summary.len(), 1);
    assert_eq!(summary[0].input_tokens, 1200);
    assert_eq!(summary[0].output_tokens, 300);
}

#[test]
fn telemetry_client_flags_429_rate_limits() {
    let telemetry = TelemetryClient::from_fx_path(Path::new("config/fx_rates.yaml")).unwrap();
    let ev = telemetry
        .record_call(CallRecord {
            provider: "mock".into(),
            track: Track::Direct,
            task_id: Some("T04_rl".into()),
            endpoint: "mock://rate-limit".into(),
            http_status: 429,
            retry_count: 2,
            ttfb_ms: 50.0,
            total_latency_ms: 55.0,
            raw_billing_units: 0.0,
            unit_currency: "INR".into(),
            llm_model: None,
            input_tokens: None,
            cached_tokens: None,
            reasoning_tokens: None,
            output_tokens: None,
            llm_cost_inr: None,
        })
        .unwrap();
    assert!(ev.rate_limited);
    assert_eq!(ev.retry_count, 2);
}

#[test]
fn normalizer_strips_html_superscripts_and_normalizes_sections() {
    let raw = "<p>Under <b>Sec. 302</b><sup>1</sup>, “murder” is punishable.</p>";
    let norm = normalize_legal_text(raw);
    assert_eq!(norm, "under section 302 murder is punishable");
    assert_eq!(normalize_section_id("Sec. 103(1)"), "103(1)");
    assert_eq!(normalize_section_id("s.302"), "302");
    assert!(
        token_overlap_ratio(
            "Section 302 punished with death",
            "<p>s. 302 — punished with death or life</p>"
        ) >= 0.99
    );
}
