// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! End-to-end accuracy tests: the engine must recover the latency the mock injects.

use photon_engine::{run, LoadConfig, LoadMode, RunConfig, RunOutput, WorkloadConfig};
use photon_mock::MockConfig;
use photon_providers::{ProtocolKind, TargetConfig};
use tokio_util::sync::CancellationToken;

async fn mock(cfg: MockConfig) -> String {
    let addr = photon_mock::spawn(cfg, "127.0.0.1:0".parse().unwrap()).await.unwrap();
    format!("http://{addr}")
}

fn config(protocol: ProtocolKind, base: &str, load: LoadConfig) -> RunConfig {
    let url = match protocol {
        ProtocolKind::Openai => format!("{base}/v1"),
        ProtocolKind::Anthropic => base.to_string(),
        ProtocolKind::Gemini => format!("{base}/v1beta"),
        ProtocolKind::Generic => format!("{base}/v1/chat/completions"),
    };
    RunConfig {
        name: None,
        target: TargetConfig {
            protocol,
            url,
            model: "mock".into(),
            api_key: Some("test-key".into()),
            api_key_env: None,
            headers: Default::default(),
            extra_body: None,
            stream: true,
            include_usage: true,
            max_tokens_param: None,
            generic: None,
            proxy: Default::default(),
            http_version: Default::default(),
        },
        workload: WorkloadConfig {
            input_tokens: photon_engine::Length::Fixed(64),
            output_tokens: photon_engine::Length::Fixed(20),
            ..Default::default()
        },
        load,
        slo: Default::default(),
        pricing: None,
        timeout_s: 30.0,
        warmup_requests: 0,
        stall_threshold_ms: 250.0,
        seed: Some(42),
        assertion: None,
    }
}

fn closed(c: u32, n: u64) -> LoadConfig {
    LoadConfig { mode: LoadMode::Concurrency, concurrency: Some(c), requests: Some(n), ..Default::default() }
}

async fn go(cfg: RunConfig) -> RunOutput {
    run(cfg, None, CancellationToken::new()).await.expect("run")
}

fn assert_within(name: &str, v: f64, lo: f64, hi: f64) {
    assert!(v >= lo && v <= hi, "{name} = {v:.2} not in [{lo}, {hi}]");
}

async fn check_protocol(protocol: ProtocolKind) {
    let base = mock(MockConfig { ttft_ms: 100.0, itl_ms: 10.0, ..Default::default() }).await;
    let out = go(config(protocol, &base, closed(4, 16))).await;
    let r = &out.report.overall;
    assert_eq!(r.throughput.requests, 16, "{protocol:?}");
    assert_eq!(r.throughput.failures, 0, "{protocol:?} errors: {:?}", r.errors);
    let l = &r.latency;
    // Windows timers are coarse even at 1 ms resolution; allow generous upper bounds.
    assert_within("ttft p50", l.ttft_ms.as_ref().unwrap().p50, 95.0, 160.0);
    assert_within("itl p50", l.itl_ms.as_ref().unwrap().p50, 7.0, 18.0);
    assert_within("tpot p50", l.tpot_ms.as_ref().unwrap().p50, 8.0, 18.0);
    assert_eq!(l.output_tokens.as_ref().unwrap().p50, 20.0);
    assert_eq!(r.stream.estimated_token_requests, 0, "{protocol:?} should report usage");
    assert!(r.latency.ttfb_ms.as_ref().unwrap().p50 < l.ttft_ms.as_ref().unwrap().p50 + 1.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn openai_timing_matches_mock() {
    check_protocol(ProtocolKind::Openai).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn anthropic_timing_matches_mock() {
    check_protocol(ProtocolKind::Anthropic).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn gemini_timing_matches_mock() {
    check_protocol(ProtocolKind::Gemini).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn generic_spec_matches_mock() {
    let base = mock(MockConfig { ttft_ms: 100.0, itl_ms: 10.0, ..Default::default() }).await;
    let mut cfg = config(ProtocolKind::Generic, &base, closed(2, 6));
    cfg.target.generic = Some(photon_providers::generic::GenericSpec::openai_like());
    let out = go(cfg).await;
    let r = &out.report.overall;
    assert_eq!(r.throughput.failures, 0, "{:?}", r.errors);
    assert_within("ttft p50", r.latency.ttft_ms.as_ref().unwrap().p50, 95.0, 160.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn non_streaming_ttft_equals_e2e() {
    let base = mock(MockConfig { ttft_ms: 50.0, itl_ms: 5.0, ..Default::default() }).await;
    let mut cfg = config(ProtocolKind::Openai, &base, closed(1, 3));
    cfg.target.stream = false;
    let out = go(cfg).await;
    let l = &out.report.overall.latency;
    assert_eq!(out.report.overall.throughput.failures, 0);
    assert!(l.ttft_ms.as_ref().unwrap().p50 >= 140.0); // 50 + 19*5
    assert!(l.itl_ms.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn open_loop_exposes_queueing() {
    // Server handles one request at a time (~100 ms each); arrivals at 20 rps overload it.
    let base = mock(MockConfig { ttft_ms: 50.0, itl_ms: 2.5, max_concurrency: Some(1), ..Default::default() }).await;
    let load = LoadConfig {
        mode: LoadMode::Rate,
        rps: Some(20.0),
        arrival: photon_engine::Arrival::Constant,
        requests: Some(20),
        ..Default::default()
    };
    let out = go(config(ProtocolKind::Openai, &base, load)).await;
    let l = &out.report.overall.latency;
    // Without coordinated omission, late requests see the server-side queue in TTFT.
    assert!(l.ttft_ms.as_ref().unwrap().p95 > 600.0, "ttft p95 {:?}", l.ttft_ms);
    assert!(out.report.overall.throughput.rps < 15.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn client_backpressure_is_scheduling_lag() {
    let base = mock(MockConfig { ttft_ms: 50.0, itl_ms: 2.5, ..Default::default() }).await;
    let load = LoadConfig {
        mode: LoadMode::Rate,
        rps: Some(50.0),
        arrival: photon_engine::Arrival::Constant,
        requests: Some(15),
        max_in_flight: Some(1),
        ..Default::default()
    };
    let out = go(config(ProtocolKind::Openai, &base, load)).await;
    let l = &out.report.overall.latency;
    assert!(l.sched_lag_ms.as_ref().unwrap().p95 > 500.0, "{:?}", l.sched_lag_ms);
    assert!(l.e2e_incl_queue_ms.as_ref().unwrap().p95 > l.e2e_ms.as_ref().unwrap().p95);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn errors_are_classified() {
    let base = mock(MockConfig { error_rate: 1.0, ..Default::default() }).await;
    let out = go(config(ProtocolKind::Openai, &base, closed(2, 10))).await;
    let r = &out.report.overall;
    assert_eq!(r.throughput.failures, 10);
    let classified: u64 =
        r.errors.by_kind.iter().filter(|(k, _)| *k == "rate_limited" || *k == "server_5xx").map(|(_, v)| v).sum();
    assert_eq!(classified, 10, "{:?}", r.errors.by_kind);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn multi_turn_and_sweep() {
    let base = mock(MockConfig { ttft_ms: 20.0, itl_ms: 2.0, ..Default::default() }).await;
    let load = LoadConfig { mode: LoadMode::Sweep, levels: vec![1.0, 2.0], requests: Some(2), ..Default::default() };
    let mut cfg = config(ProtocolKind::Openai, &base, load);
    cfg.workload.turns = 3;
    let out = go(cfg).await;
    assert_eq!(out.report.stages.len(), 2);
    // 2 conversations x 3 turns per stage.
    assert_eq!(out.samples.len(), 12);
    let last_turn = out.samples.iter().filter(|s| s.turn == 2).count();
    assert_eq!(last_turn, 4);
    // Later turns carry the growing context.
    let t0 = out.samples.iter().find(|s| s.turn == 0).unwrap().input_tokens;
    let t2 = out.samples.iter().find(|s| s.turn == 2).unwrap().input_tokens;
    assert!(t2 > t0);
    assert!(out.report.sweep.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn http_version_is_selectable_and_recorded() {
    let base = mock(MockConfig { ttft_ms: 10.0, itl_ms: 1.0, ..Default::default() }).await;
    let out = go(config(ProtocolKind::Openai, &base, closed(4, 8))).await;
    assert_eq!(out.report.overall.stream.http_versions.get("HTTP/1.1"), Some(&8), "HTTP/1.1 is the default");

    let mut cfg = config(ProtocolKind::Openai, &base, closed(4, 8));
    cfg.target.http_version = photon_providers::HttpVersionMode::Http2;
    let out = go(cfg).await;
    assert_eq!(out.report.overall.stream.http_versions.get("HTTP/2"), Some(&8), "{:?}", out.report.overall.errors);
}
