// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Minimal, dependency-free HTML helpers. Everything that comes from config or
//! measurements goes through [`esc`].

use std::fmt::Write;

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

pub fn ms(v: Option<f64>) -> String {
    match v {
        None => "–".into(),
        Some(x) if !x.is_finite() => "–".into(),
        Some(x) if x >= 10_000.0 => format!("{:.1} s", x / 1000.0),
        Some(x) if x >= 1000.0 => format!("{:.2} s", x / 1000.0),
        Some(x) if x >= 100.0 => format!("{x:.0} ms"),
        Some(x) => format!("{x:.1} ms"),
    }
}

pub fn tps(v: Option<f64>) -> String {
    v.filter(|x| x.is_finite()).map(|x| format!("{x:.0} tok/s")).unwrap_or_else(|| "–".into())
}

pub fn usd(v: Option<f64>) -> String {
    match v {
        None => "–".into(),
        Some(0.0) => "free".into(),
        Some(x) if x < 0.1 => format!("${x:.3}"),
        Some(x) => format!("${x:.2}"),
    }
}

pub fn pct(v: f64) -> String {
    format!("{:.1}%", v * 100.0)
}

pub struct Meta<'a> {
    pub title: &'a str,
    pub description: &'a str,
    /// Path beginning with `/`, e.g. `/models/llama-3-70b/`.
    pub path: &'a str,
    pub base_url: &'a str,
}

const NAV: &[(&str, &str)] = &[
    ("/", "Leaderboard"),
    ("/models/", "Models"),
    ("/providers/", "Providers"),
    ("/methodology/", "Methodology"),
    ("/download/", "Download"),
];

pub const REPO: &str = "https://github.com/vinayK34/photonllm";

/// Wrap page body in the shared layout (header, footer, SEO tags).
pub fn layout(m: &Meta, body: &str, json_ld: Option<&str>) -> String {
    let canonical = format!("{}{}", m.base_url.trim_end_matches('/'), m.path);
    let mut nav = String::new();
    for (href, label) in NAV {
        let active = if *href == "/" {
            m.path == "/" || ["/ttft/", "/latency/", "/price/"].contains(&m.path)
        } else {
            m.path.starts_with(href)
        };
        let _ = write!(nav, r#"<a href="{href}"{}>{label}</a>"#, if active { r#" class="active""# } else { "" });
    }
    let ld = json_ld.map(|j| format!(r#"<script type="application/ld+json">{j}</script>"#)).unwrap_or_default();
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<meta name="description" content="{desc}">
<link rel="canonical" href="{canonical}">
<meta property="og:type" content="website">
<meta property="og:title" content="{title}">
<meta property="og:description" content="{desc}">
<meta property="og:url" content="{canonical}">
<meta name="twitter:card" content="summary">
<meta name="author" content="Vinay Kumar">
<link rel="icon" href="data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'><circle cx='16' cy='16' r='7' fill='%23338ced'/><circle cx='16' cy='16' r='13' fill='none' stroke='%23338ced' stroke-width='2' opacity='.5'/></svg>">
<link rel="stylesheet" href="/assets/site.css">
<script>try{{var t=localStorage.getItem('photonllm-theme');if(t)document.documentElement.dataset.theme=t;}}catch(e){{}}</script>
{ld}
</head>
<body>
<header class="topbar"><div class="topbar-inner">
<a class="brand" href="/"><span class="brand-dot"></span> photonllm</a>
<nav class="topnav" aria-label="Main">{nav}</nav>
<div class="topbar-actions">
<a class="icon-btn" href="{REPO}" aria-label="Source on GitHub" title="Source on GitHub"><svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true" fill="currentColor"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8Z"/></svg></a>
<button class="icon-btn" id="theme" aria-label="Toggle light or dark mode" title="Toggle theme">◐</button>
<a class="btn primary" href="/download/">Benchmark your API</a>
</div></div></header>
<main class="container">
{body}
</main>
<footer class="site-foot"><div class="site-foot-inner">
<span><b>photonllm</b> · open-source LLM API speed benchmarks · measurements are reproducible with the free CLI</span>
<span class="foot-links"><a href="/methodology/">Methodology</a><a href="/data/latest.json">Open data</a><a href="{REPO}">Source</a><span>© 2026 Vinay Kumar · Apache-2.0</span></span>
</div></footer>
<script>
document.getElementById('theme').onclick=function(){{var d=document.documentElement,n=(d.dataset.theme||(matchMedia('(prefers-color-scheme: light)').matches?'light':'dark'))==='dark'?'light':'dark';d.dataset.theme=n;try{{localStorage.setItem('photonllm-theme',n)}}catch(e){{}}}};
document.querySelectorAll('table.sortable').forEach(function(t){{t.querySelectorAll('th[data-k]').forEach(function(th,i){{th.tabIndex=0;th.onclick=th.onkeydown=function(e){{if(e.type==='keydown'&&e.key!=='Enter')return;var idx=Array.prototype.indexOf.call(th.parentNode.children,th),b=t.tBodies[0],rows=Array.from(b.rows),asc=th.dataset.dir!=='asc';rows.sort(function(x,y){{var a=parseFloat(x.cells[idx].dataset.v),c=parseFloat(y.cells[idx].dataset.v);if(isNaN(a))return 1;if(isNaN(c))return -1;return asc?a-c:c-a}});th.parentNode.querySelectorAll('th').forEach(function(h){{h.removeAttribute('data-dir');h.removeAttribute('aria-sort')}});th.dataset.dir=asc?'asc':'desc';th.setAttribute('aria-sort',asc?'ascending':'descending');rows.forEach(function(r,j){{b.appendChild(r);var rk=r.querySelector('.rank');if(rk)rk.textContent=j+1}})}}}})}});
</script>
</body>
</html>
"##,
        title = esc(m.title),
        desc = esc(m.description),
        canonical = esc(&canonical),
    )
}
