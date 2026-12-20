// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::cost::CostBreakdown;
use crate::{Pricing, RequestSample, Slo, Summary};

/// Inputs that shape a report but are not part of the samples.
#[derive(Debug, Clone, Default)]
pub struct ReportOptions {
    pub pricing: Option<Pricing>,
    pub slo: Slo,
    /// An inter-token gap above this counts as a stall.
    pub stall_threshold_ms: f64,
}

/// Describes the load shape of a stage.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StageMeta {
    pub index: u32,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concurrency: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_rps: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LatencyStats {
    pub ttft_ms: Option<Summary>,
    pub ttfb_ms: Option<Summary>,
    pub first_answer_ms: Option<Summary>,
    pub first_reasoning_ms: Option<Summary>,
    pub tpot_ms: Option<Summary>,
    pub itl_ms: Option<Summary>,
    pub e2e_ms: Option<Summary>,
    /// E2E measured from the intended send time (open-loop "user" latency).
    pub e2e_incl_queue_ms: Option<Summary>,
    pub sched_lag_ms: Option<Summary>,
    pub decode_tps: Option<Summary>,
    pub prefill_tps: Option<Summary>,
    pub input_tokens: Option<Summary>,
    pub output_tokens: Option<Summary>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Throughput {
    pub duration_s: f64,
    pub requests: u64,
    pub successes: u64,
    pub failures: u64,
    pub rps: f64,
    pub success_rps: f64,
    pub input_tps: f64,
    pub output_tps: f64,
    pub total_tps: f64,
    /// Little's law: sum(latency) / wall time.
    pub mean_concurrency: f64,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
    pub total_cached_input_tokens: u64,
    pub total_reasoning_tokens: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ErrorStats {
    pub error_rate: f64,
    pub by_kind: BTreeMap<String, u64>,
    pub by_status: BTreeMap<String, u64>,
    /// A few distinct example messages for debugging.
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Goodput {
    pub slo: Slo,
    pub good_requests: u64,
    /// Fraction of all requests that met the SLO.
    pub attainment: f64,
    pub goodput_rps: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CostStats {
    pub total_usd: f64,
    pub breakdown: CostBreakdown,
    pub per_request_usd: f64,
    pub per_success_usd: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_good_request_usd: Option<f64>,
    /// Blended cost per million tokens (input + output).
    pub per_mtok_usd: f64,
    /// Cost of one million *output* tokens at the observed input/output mix.
    pub per_mtok_output_usd: f64,
    /// Projected spend if this load were sustained for an hour.
    pub usd_per_hour: f64,
    pub per_request: Option<Summary>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StreamStats {
    pub stall_threshold_ms: f64,
    pub stalls: u64,
    pub requests_with_stalls: u64,
    pub tokens_per_chunk: Option<Summary>,
    pub chunks_per_request: Option<Summary>,
    /// Requests whose token counts were estimated client-side.
    pub estimated_token_requests: u64,
    pub tool_calls: u64,
    /// Responses per HTTP version (e.g. {"HTTP/1.1": 120}).
    #[serde(default)]
    pub http_versions: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StageReport {
    pub meta: StageMeta,
    pub latency: LatencyStats,
    pub throughput: Throughput,
    pub errors: ErrorStats,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goodput: Option<Goodput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<CostStats>,
    pub stream: StreamStats,
}

fn summarize<'a, I, F>(it: I, f: F) -> Option<Summary>
where
    I: Iterator<Item = &'a RequestSample>,
    F: Fn(&RequestSample) -> Option<f64>,
{
    Summary::from_values(it.filter_map(f))
}

/// Aggregate a set of samples. Warmup samples must be filtered by the caller.
pub fn build_stage_report(meta: StageMeta, samples: &[&RequestSample], opts: &ReportOptions) -> StageReport {
    let ok = || samples.iter().copied().filter(|s| s.ok());

    let latency = LatencyStats {
        ttft_ms: summarize(ok(), |s| s.ttft_ms),
        ttfb_ms: summarize(ok(), |s| s.ttfb_ms),
        first_answer_ms: summarize(ok(), |s| s.first_answer_ms),
        first_reasoning_ms: summarize(ok(), |s| s.first_reasoning_ms),
        tpot_ms: summarize(ok(), |s| s.tpot_ms()),
        itl_ms: Summary::from_values(ok().flat_map(|s| s.itls())),
        e2e_ms: summarize(ok(), |s| Some(s.e2e_ms)),
        e2e_incl_queue_ms: summarize(ok(), |s| Some(s.e2e_incl_queue_ms())),
        sched_lag_ms: summarize(samples.iter().copied(), |s| Some(s.sched_lag_ms())),
        decode_tps: summarize(ok(), |s| s.decode_tps()),
        prefill_tps: summarize(ok(), |s| s.prefill_tps()),
        input_tokens: summarize(ok(), |s| Some(s.input_tokens as f64)),
        output_tokens: summarize(ok(), |s| Some(s.output_tokens as f64)),
    };

    // Wall time: first intended start to last completion.
    let start = samples.iter().map(|s| s.scheduled_ms.min(s.sent_ms)).fold(f64::INFINITY, f64::min);
    let end = samples.iter().map(|s| s.end_ms()).fold(f64::NEG_INFINITY, f64::max);
    let duration_s = if samples.is_empty() { 0.0 } else { ((end - start) / 1000.0).max(1e-9) };
    let per_s = |x: f64| if duration_s > 0.0 { x / duration_s } else { 0.0 };

    let requests = samples.len() as u64;
    let successes = ok().count() as u64;
    let sum = |f: fn(&RequestSample) -> u64| ok().map(f).sum::<u64>();
    let total_in = sum(|s| s.input_tokens);
    let total_out = sum(|s| s.output_tokens);
    let throughput = Throughput {
        duration_s,
        requests,
        successes,
        failures: requests - successes,
        rps: per_s(requests as f64),
        success_rps: per_s(successes as f64),
        input_tps: per_s(total_in as f64),
        output_tps: per_s(total_out as f64),
        total_tps: per_s((total_in + total_out) as f64),
        mean_concurrency: per_s(samples.iter().map(|s| s.e2e_ms).sum::<f64>() / 1000.0),
        total_input_tokens: total_in,
        total_output_tokens: total_out,
        total_cached_input_tokens: sum(|s| s.cached_input_tokens),
        total_reasoning_tokens: sum(|s| s.reasoning_tokens),
    };

    let mut errors = ErrorStats::default();
    for s in samples.iter().filter(|s| !s.ok()) {
        *errors.by_kind.entry(s.error.unwrap().as_str().to_string()).or_default() += 1;
        if let Some(code) = s.status {
            *errors.by_status.entry(code.to_string()).or_default() += 1;
        }
        if let Some(m) = &s.error_message {
            if errors.examples.len() < 5 && !errors.examples.contains(m) {
                errors.examples.push(m.clone());
            }
        }
    }
    errors.error_rate = if requests > 0 { throughput.failures as f64 / requests as f64 } else { 0.0 };

    let goodput = (!opts.slo.is_empty()).then(|| {
        let good = samples.iter().filter(|s| opts.slo.met(s)).count() as u64;
        Goodput {
            slo: opts.slo.clone(),
            good_requests: good,
            attainment: if requests > 0 { good as f64 / requests as f64 } else { 0.0 },
            goodput_rps: per_s(good as f64),
        }
    });

    let cost = opts.pricing.as_ref().map(|p| {
        let mut breakdown = CostBreakdown::default();
        let mut per_req = Vec::with_capacity(samples.len());
        for s in samples.iter() {
            let b = p.breakdown(s);
            per_req.push(b.total());
            breakdown.add(&b);
        }
        let total = breakdown.total();
        let div = |a: f64, b: f64| if b > 0.0 { a / b } else { 0.0 };
        CostStats {
            total_usd: total,
            breakdown,
            per_request_usd: div(total, requests as f64),
            per_success_usd: div(total, successes as f64),
            per_good_request_usd: goodput.as_ref().map(|g| div(total, g.good_requests as f64)),
            per_mtok_usd: div(total, (total_in + total_out) as f64 / 1e6),
            per_mtok_output_usd: div(total, total_out as f64 / 1e6),
            usd_per_hour: per_s(total) * 3600.0,
            per_request: Summary::from_values(per_req),
        }
    });

    let stalls_per_req: Vec<u64> =
        ok().map(|s| s.itls().filter(|g| *g > opts.stall_threshold_ms).count() as u64).collect();
    let stream = StreamStats {
        stall_threshold_ms: opts.stall_threshold_ms,
        stalls: stalls_per_req.iter().sum(),
        requests_with_stalls: stalls_per_req.iter().filter(|c| **c > 0).count() as u64,
        tokens_per_chunk: summarize(ok(), |s| {
            (!s.chunk_ms.is_empty()).then(|| s.output_tokens as f64 / s.chunk_ms.len() as f64)
        }),
        chunks_per_request: summarize(ok(), |s| (!s.chunk_ms.is_empty()).then_some(s.chunk_ms.len() as f64)),
        estimated_token_requests: ok().filter(|s| s.tokens_estimated).count() as u64,
        tool_calls: ok().map(|s| s.tool_calls as u64).sum(),
        http_versions: samples.iter().filter_map(|s| s.http).fold(BTreeMap::new(), |mut m, v| {
            *m.entry(v.as_str().to_string()).or_default() += 1;
            m
        }),
    };

    StageReport { meta, latency, throughput, errors, goodput, cost, stream }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorKind;

    fn sample(sent: f64, ttft: f64, e2e: f64, out: u64) -> RequestSample {
        RequestSample {
            scheduled_ms: sent,
            sent_ms: sent,
            ttft_ms: Some(ttft),
            e2e_ms: e2e,
            input_tokens: 100,
            output_tokens: out,
            chunk_ms: (0..out).map(|i| ttft + i as f64 * 10.0).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn throughput_and_goodput() {
        let a = sample(0.0, 100.0, 1000.0, 91);
        let b = sample(0.0, 300.0, 1000.0, 71);
        let mut c = sample(0.0, 0.0, 500.0, 0);
        c.error = Some(ErrorKind::RateLimited);
        c.status = Some(429);
        c.ttft_ms = None;
        let opts = ReportOptions {
            slo: Slo { ttft_ms: Some(200.0), ..Default::default() },
            pricing: Some(Pricing { input_per_mtok: 1.0, output_per_mtok: 2.0, ..Default::default() }),
            stall_threshold_ms: 250.0,
        };
        let r = build_stage_report(StageMeta::default(), &[&a, &b, &c], &opts);
        assert_eq!(r.throughput.requests, 3);
        assert_eq!(r.throughput.successes, 2);
        assert!((r.throughput.duration_s - 1.0).abs() < 1e-9);
        assert!((r.throughput.output_tps - 162.0).abs() < 1e-9);
        assert_eq!(r.errors.by_kind["rate_limited"], 1);
        let g = r.goodput.unwrap();
        assert_eq!(g.good_requests, 1);
        assert_eq!(r.latency.itl_ms.unwrap().p50, 10.0);
        assert!(r.cost.unwrap().total_usd > 0.0);
        assert!((r.throughput.mean_concurrency - 2.5).abs() < 1e-9);
    }
}
