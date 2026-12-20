// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Builds every page of the static site from the fleet config and history.

use std::collections::BTreeMap;
use std::fmt::Write;

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use crate::fleet::{slugify, Entry, Fleet, LbResult};
use crate::html::{esc, layout, ms, pct, tps, usd, Meta, REPO};
use crate::svg;

/// How many of the latest successful runs a ranking is based on (median).
const RECENT: usize = 8;
/// After this long without a successful run an entry is shown as stale.
const STALE_AFTER_H: i64 = 36;

pub struct Page {
    pub path: String,
    pub html: String,
}

/// One leaderboard row: the entry plus robust (median-of-recent) numbers.
#[derive(Clone)]
pub struct Row<'a> {
    pub e: &'a Entry,
    pub hist: &'a [LbResult],
    pub ttft: Option<f64>,
    pub tps: Option<f64>,
    pub e2e: Option<f64>,
    pub tpot: Option<f64>,
    pub error_rate: f64,
    /// Blended $/1M tokens at a 3:1 input:output ratio.
    pub price: Option<f64>,
    pub last_ok: Option<DateTime<Utc>>,
    pub stale: bool,
    pub runs: usize,
    /// Answers arrive in a few big pieces, so per-token speed cannot be measured.
    pub buffered: bool,
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.retain(|x| x.is_finite());
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 })
}

pub fn rows<'a>(fleet: &'a Fleet, hist: &'a BTreeMap<String, Vec<LbResult>>, now: DateTime<Utc>) -> Vec<Row<'a>> {
    static EMPTY: Vec<LbResult> = Vec::new();
    fleet
        .entries
        .iter()
        .filter(|e| e.enabled)
        .map(|e| {
            let h = hist.get(&e.id).unwrap_or(&EMPTY);
            let recent_all: Vec<&LbResult> = h.iter().rev().take(RECENT).collect();
            let ok: Vec<&LbResult> = recent_all.iter().copied().filter(|r| r.ok()).collect();
            let m = |f: fn(&LbResult) -> Option<f64>| median(ok.iter().filter_map(|r| f(r)).collect());
            let total: u64 = recent_all.iter().map(|r| r.requests).sum();
            let failed: u64 = recent_all.iter().map(|r| r.failures).sum();
            let last_ok = ok.first().map(|r| r.ts);
            Row {
                e,
                hist: h,
                ttft: m(|r| r.ttft_p50_ms),
                tps: m(|r| r.measured_tps()),
                e2e: m(|r| r.e2e_p50_ms),
                tpot: m(|r| r.measured_tps().and(r.tpot_p50_ms)),
                error_rate: if total > 0 { failed as f64 / total as f64 } else { 0.0 },
                price: e.pricing_on(now.date_naive()).map(|p| (3.0 * p.input_per_mtok + p.output_per_mtok) / 4.0),
                last_ok,
                stale: last_ok.is_none_or(|t| now - t > Duration::hours(STALE_AFTER_H)),
                runs: ok.len(),
                // Only runs that recorded their chunk count can prove buffering (older history did not).
                buffered: ok.iter().any(|r| r.chunks_p50.is_some())
                    && ok.iter().filter(|r| r.chunks_p50.is_some()).all(|r| r.measured_tps().is_none()),
            }
        })
        .collect()
}

fn entry_url(e: &Entry) -> String {
    format!("/m/{}/", e.id)
}
fn model_url(e: &Entry) -> String {
    format!("/models/{}/", slugify(&e.name))
}
fn provider_url(e: &Entry) -> String {
    format!("/providers/{}/", slugify(&e.provider))
}
fn compare_url(a: &Entry, b: &Entry) -> String {
    let (x, y) = if a.id <= b.id { (a, b) } else { (b, a) };
    format!("/compare/{}-vs-{}/", x.id, y.id)
}

/// Heading + subheading for a pair. Same model → compare providers; otherwise models.
fn pair_label(a: &Entry, b: &Entry) -> (String, String) {
    if a.name == b.name {
        (format!("{} vs {}", a.provider, b.provider), a.name.clone())
    } else {
        (format!("{} vs {}", a.name, b.name), format!("{} vs {}", a.provider, b.provider))
    }
}

fn pair_tile(a: &Entry, b: &Entry) -> String {
    let (t, sub) = pair_label(a, b);
    format!(r#"<a class="tile" href="{}"><span>{}<small>{}</small></span></a>"#, compare_url(a, b), esc(&t), esc(&sub))
}

fn when(t: Option<DateTime<Utc>>) -> String {
    t.map(|t| t.format("%b %d, %H:%M UTC").to_string()).unwrap_or_else(|| "never".into())
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Speed,
    Ttft,
    Latency,
    Price,
}

impl Sort {
    fn path(self) -> &'static str {
        match self {
            Sort::Speed => "/",
            Sort::Ttft => "/ttft/",
            Sort::Latency => "/latency/",
            Sort::Price => "/price/",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Sort::Speed => "Output speed",
            Sort::Ttft => "Time to first token",
            Sort::Latency => "End-to-end latency",
            Sort::Price => "Price",
        }
    }
    fn key(self, r: &Row) -> Option<f64> {
        match self {
            Sort::Speed => r.tps.map(|v| -v),
            Sort::Ttft => r.ttft,
            Sort::Latency => r.e2e,
            Sort::Price => r.price,
        }
    }
}

fn ranked<'a>(rows: &[Row<'a>], sort: Sort) -> Vec<Row<'a>> {
    let mut v: Vec<Row> = rows.to_vec();
    v.sort_by(|a, b| match (a.stale || a.runs == 0, b.stale || b.runs == 0) {
        (false, true) => std::cmp::Ordering::Less,
        (true, false) => std::cmp::Ordering::Greater,
        _ => match (sort.key(a), sort.key(b)) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            _ => a.e.id.cmp(&b.e.id),
        },
    });
    v
}

fn num_attr(v: Option<f64>) -> String {
    v.filter(|x| x.is_finite()).map(|x| format!("{x:.4}")).unwrap_or_else(|| "NaN".into())
}

/// The main leaderboard table. Bars are scaled within the column only.
fn board_table(rows: &[Row], show_rank: bool) -> String {
    let max_tps = rows.iter().filter_map(|r| r.tps).fold(0.0, f64::max).max(1e-9);
    let mut s = String::from(r#"<div class="table-wrap"><table class="data sortable board"><thead><tr>"#);
    if show_rank {
        s.push_str(r#"<th class="left">#</th>"#);
    }
    s.push_str(r#"<th class="left">Model</th><th class="left">Provider</th><th data-k="tps" title="Median per-request output tokens per second, last 8 runs">Output speed</th><th data-k="ttft" title="Median time to first token, last 8 runs">TTFT</th><th data-k="e2e">E2E latency</th><th data-k="err">Errors</th><th data-k="price" title="Blended $/1M tokens, 3:1 input:output">Price / 1M</th><th class="left">7-day trend</th></tr></thead><tbody>"#);
    for (i, r) in rows.iter().enumerate() {
        let week: Vec<f64> = r
            .hist
            .iter()
            .filter(|x| x.ok() && Utc::now() - x.ts < Duration::days(7))
            .filter_map(|x| x.measured_tps())
            .collect();
        let status = if r.runs == 0 {
            r#" <span class="badge"><span aria-hidden="true" class="st-serious">■</span> no data</span>"#.to_string()
        } else if r.stale {
            format!(
                r#" <span class="badge" title="last success {}"><span aria-hidden="true" class="st-warning">●</span> stale</span>"#,
                when(r.last_ok)
            )
        } else {
            String::new()
        };
        let _ = write!(s, "<tr>");
        if show_rank {
            let _ = write!(s, r#"<td class="left rank">{}</td>"#, i + 1);
        }
        let _ = write!(
            s,
            r#"<td class="left"><a href="{}">{}</a>{status}</td><td class="left"><a class="muted" href="{}">{}</a></td><td data-v="{}" class="barcell"><span class="bar" style="width:{:.0}%"></span><span class="barnum">{}</span></td><td data-v="{}">{}</td><td data-v="{}">{}</td><td data-v="{:.4}">{}</td><td data-v="{}">{}</td><td class="left">{}</td></tr>"#,
            entry_url(r.e),
            esc(&r.e.name),
            provider_url(r.e),
            esc(&r.e.provider),
            num_attr(r.tps.map(|v| -v)),
            r.tps.map(|v| v / max_tps * 100.0).unwrap_or(0.0),
            speed_cell(r),
            num_attr(r.ttft),
            ms(r.ttft),
            num_attr(r.e2e),
            ms(r.e2e),
            r.error_rate,
            pct(r.error_rate),
            num_attr(r.price),
            usd(r.price),
            svg::spark(&week),
        );
    }
    s.push_str("</tbody></table></div>");
    s
}

const BUFFERED_HELP: &str = "This endpoint sends its answer in a few large pieces (for example after silent thinking), so tokens per second cannot be measured honestly. TTFT and end-to-end latency are still exact.";

fn speed_cell(r: &Row) -> String {
    if r.tps.is_none() && r.buffered {
        format!(r#"<span class="badge" title="{}">buffered</span>"#, esc(BUFFERED_HELP))
    } else {
        tps(r.tps)
    }
}

fn sponsor_box(fleet: &Fleet) -> String {
    match &fleet.site.sponsor {
        Some(sp) => format!(
            r#"<aside class="sponsor" aria-label="Sponsored"><span class="sponsor-tag">Sponsored</span><a href="{}" rel="sponsored noopener">{}</a><span class="muted">{}</span></aside>"#,
            esc(&sp.url),
            esc(&sp.name),
            esc(&sp.text)
        ),
        None => r#"<aside class="sponsor open-slot" aria-label="Sponsor slot"><span class="sponsor-tag">Sponsor slot</span><span class="muted">Reach engineers choosing an LLM provider. Sponsorship never affects rankings — <a href="/methodology/#sponsors">policy</a>.</span></aside>"#.into(),
    }
}

const FAQ: &[(&str, &str)] = &[
    ("What is time to first token (TTFT)?", "TTFT is the delay between sending a request and receiving the first generated token. It is what a user feels before anything appears, and is dominated by queueing and prompt processing."),
    ("What does output speed (tokens per second) mean?", "Output speed is how fast a model streams its answer after the first token, per request. photonllm reports the median of tokens per second after the first token, so long answers finish sooner on faster endpoints."),
    ("Why does the same model differ between providers?", "Providers run models on different hardware, quantizations, batch sizes and regions, and their queues are under different load. That is why the leaderboard ranks provider and model pairs, not models alone."),
    ("How can I reproduce these numbers?", "Every entry page shows the exact benchmark configuration. Install the free photonllm CLI and run it against the same endpoint with your own key. Your numbers will reflect your network location."),
];

fn faq_html() -> (String, String) {
    let mut h = String::from(r#"<section class="faq"><h2>Frequently asked questions</h2>"#);
    let mut ld = Vec::new();
    for (q, a) in FAQ {
        let _ = write!(h, "<details><summary>{}</summary><p>{}</p></details>", esc(q), esc(a));
        ld.push(serde_json::json!({"@type": "Question", "name": q, "acceptedAnswer": {"@type": "Answer", "text": a}}));
    }
    h.push_str("</section>");
    (h, serde_json::json!({"@context": "https://schema.org", "@type": "FAQPage", "mainEntity": ld}).to_string())
}

fn leaderboard_page(fleet: &Fleet, rows: &[Row], sort: Sort, updated: Option<DateTime<Utc>>) -> Page {
    let r = ranked(rows, sort);
    let live: Vec<&Row> = r.iter().filter(|x| !x.stale && x.runs > 0).collect();
    let fastest_ttft =
        live.iter().filter(|x| x.ttft.is_some()).min_by(|a, b| a.ttft.unwrap().total_cmp(&b.ttft.unwrap()));
    let fastest_tps = live.iter().filter(|x| x.tps.is_some()).max_by(|a, b| a.tps.unwrap().total_cmp(&b.tps.unwrap()));
    let models = rows.iter().map(|x| slugify(&x.e.name)).collect::<std::collections::BTreeSet<_>>().len();
    let providers = rows.iter().map(|x| slugify(&x.e.provider)).collect::<std::collections::BTreeSet<_>>().len();
    let (title, h1, sub) = match sort {
        Sort::Speed => ("LLM API speed leaderboard — fastest output tokens per second", "LLM API speed leaderboard", "Live, reproducible measurements of how fast LLM APIs respond and stream: output speed, time to first token, end-to-end latency, errors and price — for every model and provider."),
        Sort::Ttft => ("Fastest time to first token (TTFT) — LLM API leaderboard", "Fastest time to first token", "Which LLM APIs start answering soonest. Median TTFT over the latest runs, measured the same way for every provider."),
        Sort::Latency => ("Lowest end-to-end latency — LLM API leaderboard", "Lowest end-to-end latency", "Total time from request to the last token for the same prompt and answer length on every endpoint."),
        Sort::Price => ("Cheapest LLM APIs per million tokens — with measured speed", "Cheapest LLM APIs, with measured speed", "Blended price per million tokens next to measured speed, so you can see what you get for the money."),
    };
    let mut b = String::new();
    let _ = write!(
        b,
        r#"<section class="hero"><div class="eyebrow"><span aria-hidden="true">●</span> Updated {} · measured from {}</div><h1>{}</h1><p class="sub">{}</p><div class="row"><a class="btn primary" href="/download/">▶ Benchmark your own API</a><a class="btn" href="/methodology/">How we measure</a></div></section>"#,
        when(updated),
        esc(&fleet.region),
        esc(h1),
        esc(sub)
    );
    let _ = write!(
        b,
        r#"<div class="stats"><div class="stat"><div class="stat-label">Models tracked</div><div class="stat-value">{models}</div><div class="stat-sub">{providers} providers · {} endpoints</div></div><div class="stat"><div class="stat-label">Fastest first token</div><div class="stat-value">{}</div><div class="stat-sub">{}</div></div><div class="stat"><div class="stat-label">Fastest output</div><div class="stat-value">{}</div><div class="stat-sub">{}</div></div><div class="stat"><div class="stat-label">Benchmark</div><div class="stat-value">{}→{}</div><div class="stat-sub">input → output tokens, sequential</div></div></div>"#,
        rows.len(),
        ms(fastest_ttft.and_then(|x| x.ttft)),
        fastest_ttft.map(|x| esc(&format!("{} · {}", x.e.name, x.e.provider))).unwrap_or_default(),
        tps(fastest_tps.and_then(|x| x.tps)),
        fastest_tps.map(|x| esc(&format!("{} · {}", x.e.name, x.e.provider))).unwrap_or_default(),
        fleet.profile.input_tokens,
        fleet.profile.output_tokens,
    );
    b.push_str(r#"<nav class="tabs" aria-label="Rank by">"#);
    for s in [Sort::Speed, Sort::Ttft, Sort::Latency, Sort::Price] {
        let _ = write!(
            b,
            r#"<a href="{}"{}>{}</a>"#,
            s.path(),
            if s == sort { r#" class="active" aria-current="page""# } else { "" },
            s.label()
        );
    }
    b.push_str("</nav>");
    b.push_str(&sponsor_box(fleet));
    let _ = write!(b, r#"<div class="card">{}</div>"#, board_table(&r, true));
    b.push_str(r#"<p class="muted small">Medians of the latest successful runs. Click a column to re-sort. Stale = no successful run in the last 36 hours. Prices are list prices you configure, blended 3:1 input:output.</p>"#);

    // Popular head-to-heads: top entries against each other.
    let top: Vec<&Row> = live.iter().take(5).copied().collect();
    if top.len() >= 2 {
        b.push_str(r#"<div class="section-title"><h2>Popular comparisons</h2></div><div class="tiles">"#);
        for i in 0..top.len() {
            for j in i + 1..top.len() {
                b.push_str(&pair_tile(top[i].e, top[j].e));
            }
        }
        b.push_str("</div>");
    }
    let (faq, faq_ld) = faq_html();
    b.push_str(&faq);
    let path = sort.path();
    let html = layout(&Meta { title, description: sub, path, base_url: &fleet.site.base_url }, &b, Some(&faq_ld));
    Page { path: path.into(), html }
}

fn reproduce_yaml(fleet: &Fleet, e: &Entry) -> String {
    let mut t = e.target.redacted();
    t.api_key = None;
    let cfg = serde_json::json!({
        "name": format!("reproduce {}", e.id),
        "target": t,
        "workload": {"input_tokens": fleet.profile.input_tokens, "output_tokens": fleet.profile.output_tokens, "unique_prefix": true},
        "load": {"mode": "concurrency", "concurrency": 1, "requests": fleet.profile.requests},
        "warmup_requests": fleet.profile.warmup_requests,
        "timeout_s": fleet.profile.timeout_s,
    });
    serde_yaml::to_string(&cfg).unwrap_or_default()
}

fn entry_page(fleet: &Fleet, rows: &[Row], r: &Row) -> Page {
    let e = r.e;
    let path = entry_url(e);
    let title = format!("{} on {} — speed, TTFT & latency benchmark", e.name, e.provider);
    let desc = format!(
        "{} served by {}: {} output speed, {} time to first token, {} end-to-end latency. Measured every few hours by photonllm.",
        e.name,
        e.provider,
        tps(r.tps),
        ms(r.ttft),
        ms(r.e2e)
    );
    let ok: Vec<&LbResult> = r.hist.iter().filter(|x| x.ok() && Utc::now() - x.ts < Duration::days(30)).collect();
    let series = |f: fn(&LbResult) -> Option<f64>| -> Vec<svg::Point> {
        ok.iter().filter_map(|x| f(x).map(|v| svg::Point { ts: x.ts, v })).collect()
    };
    let mut b = format!(
        r#"<nav class="crumbs"><a href="/">Leaderboard</a> › <a href="{}">{}</a> › <span>{}</span></nav><section class="page-head"><div><h1>{} <span class="muted">on</span> {}</h1><p class="sub">Model <code>{}</code> · <a href="{}">all providers for this model</a> · last success {} · {} successful runs in the ranking window</p></div></section>"#,
        provider_url(e),
        esc(&e.provider),
        esc(&e.name),
        esc(&e.name),
        esc(&e.provider),
        esc(&e.target.model),
        model_url(e),
        when(r.last_ok),
        r.runs
    );
    let _ = write!(
        b,
        r#"<div class="stats"><div class="stat" title="{}"><div class="stat-label">Output speed</div><div class="stat-value">{}</div><div class="stat-sub">{}</div></div><div class="stat"><div class="stat-label">Time to first token</div><div class="stat-value">{}</div><div class="stat-sub">median</div></div><div class="stat"><div class="stat-label">End-to-end</div><div class="stat-value">{}</div><div class="stat-sub">{}→{} tokens</div></div><div class="stat"><div class="stat-label">Time per token</div><div class="stat-value">{}</div><div class="stat-sub">after the first</div></div><div class="stat"><div class="stat-label">Error rate</div><div class="stat-value">{}</div><div class="stat-sub">last {} runs</div></div><div class="stat"><div class="stat-label">Price</div><div class="stat-value">{}</div><div class="stat-sub">per 1M tokens, blended</div></div></div>"#,
        if r.buffered { esc(BUFFERED_HELP) } else { String::new() },
        if r.buffered && r.tps.is_none() { "buffered".to_string() } else { tps(r.tps) },
        if r.buffered && r.tps.is_none() { "answer arrives in large pieces" } else { "median, per request" },
        ms(r.ttft),
        ms(r.e2e),
        fleet.profile.input_tokens,
        fleet.profile.output_tokens,
        ms(r.tpot),
        pct(r.error_rate),
        RECENT,
        usd(r.price)
    );
    if let Some(p) = e.pricing_on(Utc::now().date_naive()) {
        let src = e
            .pricing_source
            .as_deref()
            .map(|u| format!(r#" · <a href="{}" rel="nofollow noopener">source</a>"#, esc(u)))
            .unwrap_or_default();
        let next = e
            .pricing_changes
            .iter()
            .filter(|c| c.from > Utc::now().date_naive())
            .min_by_key(|c| c.from)
            .map(|c| {
                format!(
                    " · changes to ${} in / ${} out on {}",
                    c.pricing.input_per_mtok,
                    c.pricing.output_per_mtok,
                    c.from.format("%b %d, %Y")
                )
            })
            .unwrap_or_default();
        let _ = write!(
            b,
            r#"<p class="muted small">List price ${} input / ${} output per 1M tokens{}{}. Blended price assumes 3 input tokens per output token.</p>"#,
            p.input_per_mtok,
            p.output_per_mtok,
            esc(&next),
            src
        );
    }
    let _ = write!(
        b,
        r#"<div class="grid2"><div class="card"><h3>Output speed, last 30 days</h3>{}</div><div class="card"><h3>Time to first token, last 30 days</h3>{}</div><div class="card"><h3>End-to-end latency, last 30 days</h3>{}</div><div class="card"><h3>Reproduce this benchmark</h3><p class="muted small">Save as <code>bench.yaml</code>, set the key variable, then run <code>photonllm run bench.yaml</code>. <a href="/download/">Get photonllm</a>.</p><pre class="code">{}</pre></div></div>"#,
        svg::line(&series(|x| x.measured_tps()), "output speed", &|v| format!("{v:.0} tok/s")),
        svg::line(&series(|x| x.ttft_p50_ms), "time to first token", &|v| ms(Some(v))),
        svg::line(&series(|x| x.e2e_p50_ms), "end-to-end latency", &|v| ms(Some(v))),
        esc(&reproduce_yaml(fleet, e))
    );
    // Recent runs table (the data behind the charts).
    b.push_str(r#"<div class="section-title"><h2>Recent runs</h2></div><div class="card"><div class="table-wrap"><table class="data"><thead><tr><th class="left">Time (UTC)</th><th>TTFT p50</th><th>TTFT p90</th><th>Output speed</th><th>E2E p50</th><th>ITL p99</th><th>Errors</th><th class="left">HTTP</th></tr></thead><tbody>"#);
    for x in r.hist.iter().rev().take(20) {
        let _ = write!(
            b,
            r#"<tr><td class="left">{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}/{}</td><td class="left">{}</td></tr>"#,
            x.ts.format("%b %d %H:%M"),
            ms(x.ttft_p50_ms),
            ms(x.ttft_p90_ms),
            tps(x.output_tps_p50),
            ms(x.e2e_p50_ms),
            ms(x.itl_p99_ms),
            x.failures,
            x.requests,
            esc(x.http.as_deref().unwrap_or("–"))
        );
    }
    b.push_str("</tbody></table></div></div>");
    // Related comparisons.
    let others: Vec<&Row> = rows.iter().filter(|o| o.e.id != e.id && o.runs > 0).take(8).collect();
    if !others.is_empty() {
        b.push_str(r#"<div class="section-title"><h2>Compare with</h2></div><div class="tiles">"#);
        for o in others {
            let _ = write!(
                b,
                r#"<a class="tile" href="{}"><span>vs {}<small>{}</small></span></a>"#,
                compare_url(e, o.e),
                esc(&o.e.name),
                esc(&o.e.provider)
            );
        }
        b.push_str("</div>");
    }
    let html =
        layout(&Meta { title: &title, description: &desc, path: &path, base_url: &fleet.site.base_url }, &b, None);
    Page { path, html }
}

fn group_page(fleet: &Fleet, kind: &str, name: &str, path: String, group: &[Row]) -> Page {
    let (title, h1, desc) = if kind == "model" {
        (
            format!("{name} speed across providers — TTFT, tokens/s, price"),
            format!("{name} across providers"),
            format!("Which provider serves {name} fastest and cheapest. Output speed, time to first token and end-to-end latency, measured the same way for every provider."),
        )
    } else {
        (
            format!("{name} LLM API speed — every model benchmarked"),
            format!("{name}: model speed"),
            format!("Output speed, time to first token and latency for every model served by {name}, measured by photonllm."),
        )
    };
    let r = ranked(group, Sort::Speed);
    let mut b = format!(
        r#"<nav class="crumbs"><a href="/">Leaderboard</a> › <a href="/{kind}s/">{}s</a> › <span>{}</span></nav><section class="page-head"><div><h1>{}</h1><p class="sub">{}</p></div></section><div class="card">{}</div>"#,
        if kind == "model" { "Model" } else { "Provider" },
        esc(name),
        esc(&h1),
        esc(&desc),
        board_table(&r, true)
    );
    let live: Vec<&Row> = r.iter().filter(|x| x.runs > 0).collect();
    if live.len() >= 2 {
        b.push_str(r#"<div class="section-title"><h2>Head to head</h2></div><div class="tiles">"#);
        for i in 0..live.len().min(6) {
            for j in i + 1..live.len().min(6) {
                b.push_str(&pair_tile(live[i].e, live[j].e));
            }
        }
        b.push_str("</div>");
    }
    let html =
        layout(&Meta { title: &title, description: &desc, path: &path, base_url: &fleet.site.base_url }, &b, None);
    Page { path, html }
}

fn index_page(fleet: &Fleet, kind: &str, groups: &BTreeMap<String, (String, Vec<Row>)>) -> Page {
    let path = format!("/{kind}s/");
    let (title, desc) = if kind == "model" {
        (
            "All benchmarked LLM models — speed by provider",
            "Every model photonllm measures, with the fastest provider for each.",
        )
    } else {
        (
            "All benchmarked LLM API providers — speed by model",
            "Every provider photonllm measures, with their fastest model.",
        )
    };
    let mut b = format!(
        r#"<section class="page-head"><div><h1>{}</h1><p class="sub">{}</p></div></section><div class="card"><div class="table-wrap"><table class="data"><thead><tr><th class="left">{}</th><th>Endpoints</th><th class="left">Fastest</th><th>Output speed</th><th>TTFT</th></tr></thead><tbody>"#,
        if kind == "model" { "Models" } else { "Providers" },
        esc(desc),
        if kind == "model" { "Model" } else { "Provider" }
    );
    for (slug, (name, g)) in groups {
        let best = ranked(g, Sort::Speed).into_iter().find(|r| r.runs > 0);
        let _ = write!(
            b,
            r#"<tr><td class="left"><a href="/{kind}s/{slug}/">{}</a></td><td>{}</td><td class="left">{}</td><td>{}</td><td>{}</td></tr>"#,
            esc(name),
            g.len(),
            best.as_ref()
                .map(|r| esc(if kind == "model" { &r.e.provider } else { &r.e.name }))
                .unwrap_or_else(|| "–".into()),
            tps(best.as_ref().and_then(|r| r.tps)),
            ms(best.as_ref().and_then(|r| r.ttft)),
        );
    }
    b.push_str("</tbody></table></div></div>");
    let html = layout(&Meta { title, description: desc, path: &path, base_url: &fleet.site.base_url }, &b, None);
    Page { path, html }
}

fn compare_page(fleet: &Fleet, a: &Row, b_: &Row) -> Page {
    let path = compare_url(a.e, b_.e);
    let (x, y) = if a.e.id <= b_.e.id { (a, b_) } else { (b_, a) };
    let (head, sub) = pair_label(x.e, y.e);
    let title = if x.e.name == y.e.name {
        format!("{}: {} — which provider is faster?", x.e.name, head)
    } else {
        format!("{} ({}) vs {} ({}) — LLM API speed comparison", x.e.name, x.e.provider, y.e.name, y.e.provider)
    };
    let desc = format!(
        "{} on {} vs {} on {}: output speed, time to first token, latency, errors and price, measured with the same benchmark.",
        x.e.name, x.e.provider, y.e.name, y.e.provider
    );
    type Metric = (&'static str, fn(&Row) -> Option<f64>, fn(Option<f64>) -> String, bool);
    let metrics: [Metric; 5] = [
        ("Output speed", |r| r.tps, tps, true),
        ("Time to first token", |r| r.ttft, ms, false),
        ("End-to-end latency", |r| r.e2e, ms, false),
        ("Time per output token", |r| r.tpot, ms, false),
        ("Price per 1M tokens", |r| r.price, usd, false),
    ];
    let mut t = format!(
        r#"<div class="card"><div class="table-wrap"><table class="data"><thead><tr><th class="left">Metric</th><th><a href="{}">{}</a><div class="muted">{}</div></th><th><a href="{}">{}</a><div class="muted">{}</div></th></tr></thead><tbody>"#,
        entry_url(x.e),
        esc(&x.e.name),
        esc(&x.e.provider),
        entry_url(y.e),
        esc(&y.e.name),
        esc(&y.e.provider)
    );
    let mut verdict = Vec::new();
    for (name, get, fmt, higher) in metrics {
        let (vx, vy) = (get(x), get(y));
        let win = match (vx, vy) {
            (Some(p), Some(q)) if p != q => Some(if (p > q) == higher { 0 } else { 1 }),
            _ => None,
        };
        let cls = |i| if win == Some(i) { r#" class="best""# } else { "" };
        let _ = write!(
            t,
            r#"<tr><td class="left">{name}</td><td{}>{}</td><td{}>{}</td></tr>"#,
            cls(0),
            fmt(vx),
            cls(1),
            fmt(vy)
        );
        if let (Some(p), Some(q), Some(w)) = (vx, vy, win) {
            if name != "Price per 1M tokens" && p > 0.0 && q > 0.0 {
                let ratio = p.max(q) / p.min(q);
                let who = if w == 0 { x } else { y };
                verdict.push(format!(
                    "{} on {} is {:.1}× {}",
                    who.e.name,
                    who.e.provider,
                    ratio,
                    if higher {
                        format!("higher on {}", name.to_lowercase())
                    } else {
                        format!("lower on {}", name.to_lowercase())
                    }
                ));
            }
        }
    }
    let _ = write!(
        t,
        r#"<tr><td class="left">Error rate (recent)</td><td>{}</td><td>{}</td></tr></tbody></table></div></div>"#,
        pct(x.error_rate),
        pct(y.error_rate)
    );
    let mut body = format!(
        r#"<nav class="crumbs"><a href="/">Leaderboard</a> › <span>Compare</span></nav><section class="page-head"><div><h1>{}</h1><p class="sub">{} · ★ marks the better value. Same benchmark, same location, medians of the latest runs.</p></div></section>"#,
        esc(&head),
        esc(&sub)
    );
    if !verdict.is_empty() {
        let _ = write!(
            body,
            r#"<div class="card verdict"><ul>{}</ul></div>"#,
            verdict.iter().map(|v| format!("<li>{}</li>", esc(v))).collect::<String>()
        );
    }
    body.push_str(&t);
    let html =
        layout(&Meta { title: &title, description: &desc, path: &path, base_url: &fleet.site.base_url }, &body, None);
    Page { path, html }
}

fn methodology_page(fleet: &Fleet) -> Page {
    let p = &fleet.profile;
    let body = format!(
        r#"<section class="page-head"><div><h1>Methodology</h1><p class="sub">How every number on photonllm.ai is measured — so you can check it, reproduce it, or challenge it.</p></div></section>
<div class="grid3">
<div class="feature"><h3><span class="num">01</span> Same benchmark everywhere</h3><p>Each endpoint gets the same synthetic prompt of exactly {} input tokens (o200k tokenizer) and is asked for up to {} output tokens, streamed. A unique prefix per request defeats prompt caching.</p></div>
<div class="feature"><h3><span class="num">02</span> One at a time</h3><p>{} sequential requests per run after {} warm-up request(s), concurrency 1, so results describe the latency a single user experiences. Endpoints are measured one after another, never in parallel.</p></div>
<div class="feature"><h3><span class="num">03</span> Robust ranking</h3><p>Rankings use the median of the latest {RECENT} successful runs, so a single slow run cannot move an entry. Entries without a success in {STALE_AFTER_H} hours are marked stale and ranked last.</p></div>
</div>
<div class="card prose">
<h2>Metrics</h2>
<dl class="kv">
<dt>Time to first token (TTFT)</dt><dd>Request sent → first generated token received (reasoning or answer). Includes network, queueing and prompt processing.</dd>
<dt>Output speed</dt><dd>Per request: (output tokens − 1) ÷ (end-to-end − TTFT), in tokens per second. The median across requests is shown. It is only reported when the answer actually streams in at least {min_chunks} pieces; endpoints that buffer the answer (for example after silent thinking) are marked <em>buffered</em> instead of showing an impossible number.</dd>
<dt>End-to-end latency</dt><dd>Request sent → last byte of the response.</dd>
<dt>Time per output token</dt><dd>(End-to-end − TTFT) ÷ (output tokens − 1).</dd>
<dt>Error rate</dt><dd>Failed requests (HTTP errors, timeouts after {}s, broken streams, empty answers) over all requests in the latest runs.</dd>
<dt>Price</dt><dd>List prices per 1M tokens as configured, blended 3:1 input:output. Check the provider for current pricing.</dd>
</dl>
<h2>Where we measure from</h2>
<p>{}. Latency includes the network path from there to each provider, so your numbers will differ by location — run <a href="/download/">the free CLI</a> from your own network to see yours.</p>
<h2>Token counts</h2>
<p>Token counts come from the provider's reported usage when available; otherwise they are counted with the o200k tokenizer and flagged.</p>
<h2 id="sponsors">Sponsorship policy</h2>
<p>Sponsored placements are always labeled "Sponsored", appear outside the ranking tables, and never change measurements, ranking order or which endpoints are included.</p>
<h2>Open source &amp; open data</h2>
<p>The benchmark engine is <a href="{REPO}">open source</a> (Apache-2.0), and the latest results are published as <a href="/data/latest.json">JSON</a>. Found a problem with a measurement? <a href="{REPO}/issues">Open an issue</a>.</p>
</div>"#,
        p.input_tokens,
        p.output_tokens,
        p.requests,
        p.warmup_requests,
        p.timeout_s,
        esc(&fleet.region),
        min_chunks = crate::fleet::MIN_STREAM_CHUNKS
    );
    let html = layout(
        &Meta { title: "Methodology — how photonllm measures LLM API speed", description: "How photonllm.ai measures time to first token, output speed, latency and errors for LLM APIs, and how to reproduce every number.", path: "/methodology/", base_url: &fleet.site.base_url },
        &body,
        None,
    );
    Page { path: "/methodology/".into(), html }
}

fn download_page(fleet: &Fleet) -> Page {
    let body = format!(
        r#"<section class="hero"><h1>Benchmark your own LLM API</h1><p class="sub">photonllm is a free, open-source benchmarking tool. Point it at any OpenAI-compatible, Anthropic, Gemini or custom agent endpoint and get TTFT, output speed, inter-token latency, throughput under load, goodput and cost — from your own machine.</p><div class="row"><a class="btn primary" href="{REPO}/releases/latest">Download the latest release</a><a class="btn" href="{REPO}">View source</a></div></section>
<div class="grid3">
<div class="feature"><h3><span class="num">01</span> Download</h3><p>Grab the binary for Windows, macOS or Linux from the <a href="{REPO}/releases/latest">releases page</a>. One file, no installer.</p></div>
<div class="feature"><h3><span class="num">02</span> Open the UI</h3><p>Run <code>photonllm serve</code> and open <code>http://127.0.0.1:7878</code>. Add a target, paste your key (stored in your OS keyring) and start a benchmark.</p></div>
<div class="feature"><h3><span class="num">03</span> Or use the CLI</h3><p><code>photonllm quick --url https://api.example.com/v1 -m MODEL --api-key-env API_KEY -c 8 -n 50</code> — or <code>photonllm run bench.yaml</code> in CI.</p></div>
</div>
<div class="card prose"><h2>What you can measure that this leaderboard can't</h2><ul><li>Your own region and network path</li><li>Throughput under load: concurrency sweeps, open-loop request rates, bursts, trace replay</li><li>Goodput against your SLOs and the exact cost per request</li><li>Private endpoints: vLLM, TGI, Ollama, internal gateways and agents</li></ul></div>"#
    );
    let html = layout(
        &Meta {
            title: "Download photonllm — free LLM API benchmarking tool",
            description:
                "Free, open-source tool to benchmark LLM API latency, throughput and cost from your own machine.",
            path: "/download/",
            base_url: &fleet.site.base_url,
        },
        &body,
        None,
    );
    Page { path: "/download/".into(), html }
}

#[derive(Serialize)]
struct OpenRow<'a> {
    id: &'a str,
    model: &'a str,
    model_id: &'a str,
    provider: &'a str,
    output_tps: Option<f64>,
    ttft_ms: Option<f64>,
    e2e_ms: Option<f64>,
    tpot_ms: Option<f64>,
    error_rate: f64,
    price_per_mtok_blended: Option<f64>,
    last_success: Option<DateTime<Utc>>,
    stale: bool,
}

pub struct Site {
    pub pages: Vec<Page>,
    /// Extra non-HTML files: (relative path, contents).
    pub files: Vec<(String, String)>,
}

pub fn build(fleet: &Fleet, hist: &BTreeMap<String, Vec<LbResult>>, now: DateTime<Utc>) -> Site {
    let rows = rows(fleet, hist, now);
    let updated = hist.values().filter_map(|h| h.last().map(|r| r.ts)).max();
    let mut pages = Vec::new();
    for s in [Sort::Speed, Sort::Ttft, Sort::Latency, Sort::Price] {
        pages.push(leaderboard_page(fleet, &rows, s, updated));
    }
    for r in &rows {
        pages.push(entry_page(fleet, &rows, r));
    }
    let mut models: BTreeMap<String, (String, Vec<Row>)> = BTreeMap::new();
    let mut providers: BTreeMap<String, (String, Vec<Row>)> = BTreeMap::new();
    for r in &rows {
        models.entry(slugify(&r.e.name)).or_insert_with(|| (r.e.name.clone(), vec![])).1.push(r.clone());
        providers.entry(slugify(&r.e.provider)).or_insert_with(|| (r.e.provider.clone(), vec![])).1.push(r.clone());
    }
    for (slug, (name, g)) in &models {
        pages.push(group_page(fleet, "model", name, format!("/models/{slug}/"), g));
    }
    for (slug, (name, g)) in &providers {
        pages.push(group_page(fleet, "provider", name, format!("/providers/{slug}/"), g));
    }
    pages.push(index_page(fleet, "model", &models));
    pages.push(index_page(fleet, "provider", &providers));
    let live: Vec<&Row> = rows.iter().filter(|r| r.runs > 0).collect();
    for i in 0..live.len() {
        for j in i + 1..live.len() {
            pages.push(compare_page(fleet, live[i], live[j]));
        }
    }
    pages.push(methodology_page(fleet));
    pages.push(download_page(fleet));

    let base = fleet.site.base_url.trim_end_matches('/');
    let mut sitemap = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">"#,
    );
    let lastmod = updated.unwrap_or(now).format("%Y-%m-%d");
    for p in &pages {
        let _ = write!(sitemap, "<url><loc>{}{}</loc><lastmod>{lastmod}</lastmod></url>", esc(base), esc(&p.path));
    }
    sitemap.push_str("</urlset>");

    let open: Vec<OpenRow> = rows
        .iter()
        .map(|r| OpenRow {
            id: &r.e.id,
            model: &r.e.name,
            model_id: &r.e.target.model,
            provider: &r.e.provider,
            output_tps: r.tps,
            ttft_ms: r.ttft,
            e2e_ms: r.e2e,
            tpot_ms: r.tpot,
            error_rate: r.error_rate,
            price_per_mtok_blended: r.price,
            last_success: r.last_ok,
            stale: r.stale,
        })
        .collect();

    let not_found = layout(
        &Meta {
            title: "Page not found — photonllm",
            description: "This page does not exist.",
            path: "/404.html",
            base_url: &fleet.site.base_url,
        },
        r#"<div class="empty"><h1>Page not found</h1><p class="muted">The model or comparison you are looking for may have been renamed.</p><p><a class="btn primary" href="/">Back to the leaderboard</a></p></div>"#,
        None,
    );
    let mut files = vec![
        ("assets/site.css".to_string(), include_str!("../assets/site.css").to_string()),
        ("sitemap.xml".into(), sitemap),
        ("robots.txt".into(), format!("User-agent: *\nAllow: /\nSitemap: {base}/sitemap.xml\n")),
        ("data/latest.json".into(), serde_json::to_string_pretty(&serde_json::json!({"updated": updated, "region": fleet.region, "profile": fleet.profile, "entries": open})).unwrap_or_default()),
        ("404.html".into(), not_found),
    ];
    // GitHub Pages: serve files as-is (skip Jekyll processing).
    files.push((".nojekyll".into(), String::new()));
    if let Some(c) = &fleet.site.cname {
        files.push(("CNAME".into(), format!("{c}\n")));
    }
    Site { pages, files }
}
