// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Rolling live statistics emitted once per second during a run.

use photon_core::stats::percentile_sorted;
use photon_core::RequestSample;
use serde::{Deserialize, Serialize};

/// Window over which live rates and percentiles are computed.
pub const WINDOW_MS: f64 = 5_000.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LiveTick {
    pub t_s: f64,
    pub stage: u32,
    pub in_flight: u64,
    pub completed: u64,
    pub errors: u64,
    pub rps: f64,
    pub output_tps: f64,
    pub ttft_p50_ms: Option<f64>,
    pub ttft_p95_ms: Option<f64>,
    pub tpot_p50_ms: Option<f64>,
    pub itl_p50_ms: Option<f64>,
    pub e2e_p50_ms: Option<f64>,
    pub e2e_p95_ms: Option<f64>,
}

fn pct(mut v: Vec<f64>, p: f64) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(percentile_sorted(&v, p))
}

/// Compute a tick from samples (in completion order) at run time `now_ms`.
pub fn tick(samples: &[RequestSample], now_ms: f64, stage: u32, in_flight: u64) -> LiveTick {
    let from = now_ms - WINDOW_MS;
    let window: Vec<&RequestSample> =
        samples.iter().rev().take_while(|s| s.end_ms() >= from).filter(|s| !s.warmup).collect();
    let span_s = (WINDOW_MS.min(now_ms) / 1000.0).max(1e-3);
    let ok: Vec<&&RequestSample> = window.iter().filter(|s| s.ok()).collect();

    LiveTick {
        t_s: now_ms / 1000.0,
        stage,
        in_flight,
        completed: samples.iter().filter(|s| !s.warmup).count() as u64,
        errors: samples.iter().filter(|s| !s.warmup && !s.ok()).count() as u64,
        rps: window.len() as f64 / span_s,
        output_tps: ok.iter().map(|s| s.output_tokens).sum::<u64>() as f64 / span_s,
        ttft_p50_ms: pct(ok.iter().filter_map(|s| s.ttft_ms).collect(), 50.0),
        ttft_p95_ms: pct(ok.iter().filter_map(|s| s.ttft_ms).collect(), 95.0),
        tpot_p50_ms: pct(ok.iter().filter_map(|s| s.tpot_ms()).collect(), 50.0),
        itl_p50_ms: pct(ok.iter().flat_map(|s| s.itls()).collect(), 50.0),
        e2e_p50_ms: pct(ok.iter().map(|s| s.e2e_ms).collect(), 50.0),
        e2e_p95_ms: pct(ok.iter().map(|s| s.e2e_ms).collect(), 95.0),
    }
}
