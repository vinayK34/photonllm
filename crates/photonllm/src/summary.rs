// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Human-readable terminal output.

use std::fmt::Write;

use photon_core::{StageReport, Summary};
use photon_engine::{LiveTick, RunReport};

fn ms(v: Option<f64>) -> String {
    match v {
        None => "-".into(),
        Some(x) if x >= 10_000.0 => format!("{:.1}s", x / 1000.0),
        Some(x) if x >= 100.0 => format!("{x:.0}ms"),
        Some(x) => format!("{x:.1}ms"),
    }
}

pub fn live_line(label: &str, t: &LiveTick) -> String {
    format!(
        "[{:>5.0}s {label}] in-flight {:>3}  done {:>5}  err {:>3} | {:>6.2} req/s {:>7.0} tok/s | TTFT p50 {} p95 {} | ITL p50 {} | E2E p50 {}   ",
        t.t_s,
        t.in_flight,
        t.completed,
        t.errors,
        t.rps,
        t.output_tps,
        ms(t.ttft_p50_ms),
        ms(t.ttft_p95_ms),
        ms(t.itl_p50_ms),
        ms(t.e2e_p50_ms),
    )
}

fn row(out: &mut String, name: &str, s: &Option<Summary>, unit_ms: bool) {
    let Some(s) = s else { return };
    let f = |x: f64| if unit_ms { ms(Some(x)) } else { format!("{x:.1}") };
    let _ = writeln!(
        out,
        "  {name:<22}{:>10}{:>10}{:>10}{:>10}{:>10}{:>10}{:>10}",
        f(s.mean),
        f(s.p50),
        f(s.p90),
        f(s.p95),
        f(s.p99),
        f(s.max),
        s.count
    );
}

fn stage(out: &mut String, r: &StageReport) {
    let t = &r.throughput;
    let _ = writeln!(out, "── {} ──", r.meta.label);
    let _ = writeln!(
        out,
        "  requests {} ok / {} failed in {:.1}s   {:.2} req/s   output {:.0} tok/s   total {:.0} tok/s   mean concurrency {:.1}",
        t.successes, t.failures, t.duration_s, t.rps, t.output_tps, t.total_tps, t.mean_concurrency
    );
    let _ = writeln!(
        out,
        "  {:<22}{:>10}{:>10}{:>10}{:>10}{:>10}{:>10}{:>10}",
        "metric", "mean", "p50", "p90", "p95", "p99", "max", "n"
    );
    let l = &r.latency;
    row(out, "TTFT", &l.ttft_ms, true);
    row(out, "TTFB (headers)", &l.ttfb_ms, true);
    row(out, "first reasoning token", &l.first_reasoning_ms, true);
    row(out, "first answer token", &l.first_answer_ms, true);
    row(out, "TPOT", &l.tpot_ms, true);
    row(out, "ITL", &l.itl_ms, true);
    row(out, "E2E", &l.e2e_ms, true);
    if l.sched_lag_ms.as_ref().is_some_and(|s| s.p99 > 5.0) {
        row(out, "E2E incl. queueing", &l.e2e_incl_queue_ms, true);
        row(out, "scheduling lag", &l.sched_lag_ms, true);
    }
    row(out, "decode tok/s (per req)", &l.decode_tps, false);
    row(out, "prefill tok/s (approx)", &l.prefill_tps, false);
    row(out, "input tokens", &l.input_tokens, false);
    row(out, "output tokens", &l.output_tokens, false);

    let s = &r.stream;
    if !s.http_versions.is_empty() {
        let v: Vec<String> = s.http_versions.iter().map(|(k, n)| format!("{k}×{n}")).collect();
        let _ = writeln!(out, "  http: {}", v.join(", "));
    }
    if s.stalls > 0 || s.estimated_token_requests > 0 || s.tool_calls > 0 {
        let _ = writeln!(
            out,
            "  stream: {} stalls >{}ms in {} requests, {} tool calls, {} requests with estimated tokens",
            s.stalls, s.stall_threshold_ms, s.requests_with_stalls, s.tool_calls, s.estimated_token_requests
        );
    }
    if let Some(g) = &r.goodput {
        let _ =
            writeln!(out, "  goodput: {:.2} req/s ({:.1}% of requests met SLO)", g.goodput_rps, g.attainment * 100.0);
    }
    if let Some(c) = &r.cost {
        let _ = writeln!(
            out,
            "  cost: ${:.4} total   ${:.6}/request   ${:.3}/1M tokens   ${:.2}/hour at this rate   cache saved ${:.4}",
            c.total_usd, c.per_request_usd, c.per_mtok_usd, c.usd_per_hour, c.breakdown.cache_savings_usd
        );
    }
    if !r.errors.by_kind.is_empty() {
        let kinds: Vec<String> = r.errors.by_kind.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let _ = writeln!(out, "  errors ({:.1}%): {}", r.errors.error_rate * 100.0, kinds.join(", "));
        for e in &r.errors.examples {
            let _ = writeln!(out, "    · {e}");
        }
    }
}

pub fn render(r: &RunReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "\nphotonllm {} — {} ({:?} {}){}",
        r.photon_version,
        r.name.as_deref().unwrap_or("run"),
        r.config.target.protocol,
        r.config.target.model,
        if r.cancelled { " [cancelled]" } else { "" }
    );
    if r.stages.len() > 1 {
        for s in &r.stages {
            stage(&mut out, s);
        }
        if let Some(sw) = &r.sweep {
            let label =
                |i: u32| r.stages.iter().find(|s| s.meta.index == i).map(|s| s.meta.label.clone()).unwrap_or_default();
            let _ = writeln!(out, "── sweep ──\n  max throughput at {}", label(sw.max_throughput_stage));
            if let Some(g) = sw.max_goodput_stage {
                let _ = writeln!(out, "  max goodput at {}", label(g));
            }
            if let Some(s) = sw.saturation_stage {
                let _ = writeln!(out, "  saturation begins around {}", label(s));
            }
        }
    }
    stage(&mut out, &r.overall);
    let _ =
        writeln!(out, "\nphotonllm · Copyright 2026 Vinay Kumar · Apache-2.0 · https://github.com/vinayK34/photonllm");
    out
}
