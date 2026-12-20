// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Report exports: JSON (full report), CSV (raw samples), Markdown (shareable summary).

use std::fmt::Write;

use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use photon_core::{StageReport, Summary};
use photon_engine::RunReport;
use serde::Deserialize;

use crate::error::{ApiError, ApiResult};
use crate::AppState;

#[derive(Deserialize)]
pub struct ExportQuery {
    #[serde(default)]
    pub format: Option<String>,
}

pub async fn export_run(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ExportQuery>,
) -> ApiResult<Response> {
    let run = st.store.get_run(&id).await?.ok_or_else(|| ApiError::not_found("run"))?;
    let short = &id[..8.min(id.len())];
    let attach = |ext: &str| format!("attachment; filename=\"photonllm-{short}.{ext}\"");
    match q.format.as_deref().unwrap_or("json") {
        "json" => {
            let body = serde_json::to_vec_pretty(&run.report)?;
            Ok((
                [(header::CONTENT_TYPE, "application/json".to_string()), (header::CONTENT_DISPOSITION, attach("json"))],
                body,
            )
                .into_response())
        }
        "csv" => {
            let samples = st.store.samples(&id).await?;
            let mut out = String::from(
                "seq,stage,conversation,turn,warmup,scheduled_ms,sent_ms,sched_lag_ms,ttfb_ms,ttft_ms,first_reasoning_ms,first_answer_ms,tpot_ms,e2e_ms,chunks,input_tokens,output_tokens,cached_input_tokens,reasoning_tokens,tokens_estimated,tool_calls,status,error\n",
            );
            let o = |v: Option<f64>| v.map(|x| format!("{x:.3}")).unwrap_or_default();
            for s in samples {
                let _ = writeln!(
                    out,
                    "{},{},{},{},{},{:.3},{:.3},{:.3},{},{},{},{},{},{:.3},{},{},{},{},{},{},{},{},{}",
                    s.seq,
                    s.stage,
                    s.conversation,
                    s.turn,
                    s.warmup,
                    s.scheduled_ms,
                    s.sent_ms,
                    s.sched_lag_ms(),
                    o(s.ttfb_ms),
                    o(s.ttft_ms),
                    o(s.first_reasoning_ms),
                    o(s.first_answer_ms),
                    o(s.tpot_ms()),
                    s.e2e_ms,
                    s.chunk_ms.len(),
                    s.input_tokens,
                    s.output_tokens,
                    s.cached_input_tokens,
                    s.reasoning_tokens,
                    s.tokens_estimated,
                    s.tool_calls,
                    s.status.map(|c| c.to_string()).unwrap_or_default(),
                    s.error.map(|e| e.as_str()).unwrap_or_default(),
                );
            }
            Ok(([(header::CONTENT_TYPE, "text/csv".to_string()), (header::CONTENT_DISPOSITION, attach("csv"))], out)
                .into_response())
        }
        "md" | "markdown" => {
            let report: RunReport = run
                .report
                .map(serde_json::from_value)
                .transpose()?
                .ok_or_else(|| ApiError::bad_request("run has no report yet"))?;
            Ok((
                [(header::CONTENT_TYPE, "text/markdown".to_string()), (header::CONTENT_DISPOSITION, attach("md"))],
                markdown(&report),
            )
                .into_response())
        }
        other => Err(ApiError::bad_request(format!("unknown format {other:?} (json, csv, md)"))),
    }
}

fn md_row(out: &mut String, name: &str, s: &Option<Summary>, unit: &str) {
    if let Some(s) = s {
        let _ = writeln!(
            out,
            "| {name} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {unit} |",
            s.mean, s.p50, s.p90, s.p95, s.p99, s.max
        );
    }
}

fn md_stage(out: &mut String, r: &StageReport) {
    let t = &r.throughput;
    let _ = writeln!(out, "### {}\n", r.meta.label);
    let _ = writeln!(
        out,
        "**{}** requests ({} failed, {:.1}% errors) in {:.1}s · **{:.2} req/s** · **{:.0} output tok/s** · {:.0} total tok/s · mean concurrency {:.1}\n",
        t.requests,
        t.failures,
        r.errors.error_rate * 100.0,
        t.duration_s,
        t.rps,
        t.output_tps,
        t.total_tps,
        t.mean_concurrency
    );
    let _ = writeln!(
        out,
        "| metric | mean | p50 | p90 | p95 | p99 | max | unit |\n|---|---:|---:|---:|---:|---:|---:|---|"
    );
    let l = &r.latency;
    md_row(out, "TTFT", &l.ttft_ms, "ms");
    md_row(out, "TTFB", &l.ttfb_ms, "ms");
    md_row(out, "TPOT", &l.tpot_ms, "ms");
    md_row(out, "ITL", &l.itl_ms, "ms");
    md_row(out, "E2E", &l.e2e_ms, "ms");
    md_row(out, "E2E incl. queueing", &l.e2e_incl_queue_ms, "ms");
    md_row(out, "Decode speed", &l.decode_tps, "tok/s");
    md_row(out, "Input tokens", &l.input_tokens, "tok");
    md_row(out, "Output tokens", &l.output_tokens, "tok");
    if let Some(g) = &r.goodput {
        let _ = writeln!(out, "\nGoodput: **{:.2} req/s** ({:.1}% met SLO)", g.goodput_rps, g.attainment * 100.0);
    }
    if let Some(c) = &r.cost {
        let _ = writeln!(
            out,
            "\nCost: **${:.4}** total · ${:.6}/request · ${:.3}/1M tokens · ${:.2}/hour at this rate",
            c.total_usd, c.per_request_usd, c.per_mtok_usd, c.usd_per_hour
        );
    }
    let _ = writeln!(out);
}

pub fn markdown(r: &RunReport) -> String {
    let mut out = String::new();
    let t = &r.config.target;
    let _ = writeln!(out, "# photonllm report — {}\n", r.name.as_deref().unwrap_or("run"));
    let _ = writeln!(
        out,
        "- Target: `{:?}` · model `{}` · `{}`\n- Load: `{:?}` · streaming: {}\n- Started: {} · photonllm {}\n",
        t.protocol, t.model, t.url, r.config.load.mode, t.stream, r.started_at, r.photon_version
    );
    if r.stages.len() > 1 {
        let _ = writeln!(
            out,
            "## Sweep\n\n| stage | req/s | output tok/s | TTFT p50 | TTFT p99 | TPOT p50 | E2E p50 | errors |\n|---|---:|---:|---:|---:|---:|---:|---:|"
        );
        let p = |s: &Option<Summary>, f: fn(&Summary) -> f64| {
            s.as_ref().map(|x| format!("{:.0}", f(x))).unwrap_or("-".into())
        };
        for s in &r.stages {
            let _ = writeln!(
                out,
                "| {} | {:.2} | {:.0} | {} | {} | {} | {} | {:.1}% |",
                s.meta.label,
                s.throughput.rps,
                s.throughput.output_tps,
                p(&s.latency.ttft_ms, |x| x.p50),
                p(&s.latency.ttft_ms, |x| x.p99),
                p(&s.latency.tpot_ms, |x| x.p50),
                p(&s.latency.e2e_ms, |x| x.p50),
                s.errors.error_rate * 100.0
            );
        }
        let _ = writeln!(out);
    }
    let _ = writeln!(out, "## Results\n");
    md_stage(&mut out, &r.overall);
    let _ = writeln!(
        out,
        "---\n_Generated by [photonllm](https://github.com/vinayK34/photonllm) {} · {} · {}_",
        r.photon_version,
        crate::about::COPYRIGHT,
        crate::about::LICENSE_ID
    );
    out
}
