// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! photon-site: the public leaderboard at photonllm.ai.
//!
//! * [`fleet`] — which endpoints are benchmarked and the fixed benchmark profile
//! * [`data`] — append-only JSONL history per endpoint
//! * [`pages`] — static HTML generation (SEO-friendly, no backend)

pub mod data;
pub mod fleet;
mod html;
pub mod pages;
mod svg;

use std::path::Path;

use anyhow::Context;

/// Render the whole site into `out` (the directory is created; stale files are left alone).
pub fn write_site(fleet: &fleet::Fleet, data_dir: &Path, out: &Path) -> anyhow::Result<usize> {
    let hist = data::load(data_dir)?;
    let site = pages::build(fleet, &hist, chrono::Utc::now());
    for p in &site.pages {
        let rel = p.path.trim_start_matches('/');
        let file = if rel.is_empty() { out.join("index.html") } else { out.join(rel).join("index.html") };
        write(&file, &p.html)?;
    }
    for (rel, body) in &site.files {
        write(&out.join(rel), body)?;
    }
    Ok(site.pages.len())
}

fn write(path: &Path, body: &str) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, body).with_context(|| format!("writing {}", path.display()))
}
