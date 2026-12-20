// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! The leaderboard fleet: which endpoints are benchmarked, and how.
//!
//! Every entry is measured with the *same* profile so results are comparable.
//! Entries run one after another (never concurrently) so they cannot disturb
//! each other's numbers.

use std::collections::BTreeSet;
use std::time::Duration;

use anyhow::{bail, Context};
use chrono::{DateTime, NaiveDate, Utc};
use photon_core::Pricing;
use photon_engine::{Length, LoadConfig, LoadMode, RunConfig, WorkloadConfig};
use photon_providers::TargetConfig;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

fn d_input() -> u32 {
    256
}
fn d_output() -> u32 {
    128
}
fn d_requests() -> u64 {
    4
}
fn d_warmup() -> u32 {
    1
}
fn d_timeout() -> f64 {
    60.0
}
fn yes() -> bool {
    true
}

/// The benchmark applied to every entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default = "d_input")]
    pub input_tokens: u32,
    #[serde(default = "d_output")]
    pub output_tokens: u32,
    /// Sequential requests per entry and run (concurrency 1 = single-user latency).
    #[serde(default = "d_requests")]
    pub requests: u64,
    #[serde(default = "d_warmup")]
    pub warmup_requests: u32,
    #[serde(default = "d_timeout")]
    pub timeout_s: f64,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            input_tokens: d_input(),
            output_tokens: d_output(),
            requests: d_requests(),
            warmup_requests: d_warmup(),
            timeout_s: d_timeout(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// Stable URL slug, e.g. `groq-llama-3-70b`. Never change it once published.
    pub id: String,
    /// Display name of the model, e.g. "Llama 3 70B".
    pub name: String,
    /// Display name of the provider, e.g. "Groq".
    pub provider: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Prices in USD per 1M tokens (shown as cost; optional).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing: Option<Pricing>,
    /// Announced future prices; the newest one whose date has arrived replaces `pricing`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pricing_changes: Vec<PriceChange>,
    /// Where the price was taken from (shown on the site).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing_source: Option<String>,
    #[serde(flatten)]
    pub target: TargetConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sponsor {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub text: String,
}

fn d_base() -> String {
    "https://photonllm.ai".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteConfig {
    /// Absolute origin used for canonical URLs and the sitemap.
    #[serde(default = "d_base")]
    pub base_url: String,
    /// Custom domain written to a CNAME file (GitHub/Cloudflare Pages).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cname: Option<String>,
    /// A clearly labeled sponsor placement, shown outside the rankings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sponsor: Option<Sponsor>,
}

impl Default for SiteConfig {
    fn default() -> Self {
        SiteConfig { base_url: d_base(), cname: None, sponsor: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceChange {
    /// First day (UTC) the new price applies.
    pub from: NaiveDate,
    pub pricing: Pricing,
}

impl Entry {
    /// The price in effect on `day`.
    pub fn pricing_on(&self, day: NaiveDate) -> Option<&Pricing> {
        self.pricing_changes
            .iter()
            .filter(|c| c.from <= day)
            .max_by_key(|c| c.from)
            .map(|c| &c.pricing)
            .or(self.pricing.as_ref())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fleet {
    /// Shown on the site: where the measurements are taken from.
    pub region: String,
    #[serde(default)]
    pub site: SiteConfig,
    #[serde(default)]
    pub profile: Profile,
    pub entries: Vec<Entry>,
}

pub fn is_slug(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

impl Fleet {
    pub fn load(path: &std::path::Path) -> anyhow::Result<Fleet> {
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let fleet: Fleet = serde_yaml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        fleet.validate()?;
        Ok(fleet)
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        let mut seen = BTreeSet::new();
        for e in &self.entries {
            if !is_slug(&e.id) {
                bail!("entry id {:?} must be lowercase letters, digits and dashes", e.id);
            }
            if !seen.insert(&e.id) {
                bail!("duplicate entry id {:?}", e.id);
            }
            if e.target.api_key.is_some() {
                bail!("entry {:?}: put the key in an environment variable (api_key_env), never in fleet.yaml", e.id);
            }
        }
        Ok(())
    }

    fn run_config(&self, e: &Entry) -> RunConfig {
        RunConfig {
            name: Some(format!("leaderboard {}", e.id)),
            target: e.target.clone(),
            workload: WorkloadConfig {
                input_tokens: Length::Fixed(self.profile.input_tokens),
                output_tokens: Length::Fixed(self.profile.output_tokens),
                unique_prefix: true,
                ..Default::default()
            },
            load: LoadConfig {
                mode: LoadMode::Concurrency,
                concurrency: Some(1),
                requests: Some(self.profile.requests),
                ..Default::default()
            },
            slo: Default::default(),
            pricing: e.pricing_on(Utc::now().date_naive()).cloned(),
            timeout_s: self.profile.timeout_s,
            warmup_requests: self.profile.warmup_requests,
            stall_threshold_ms: 250.0,
            seed: None,
            assertion: None,
        }
    }
}

/// One measurement of one entry. Compact on purpose: it is appended to history forever.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LbResult {
    pub id: String,
    pub ts: DateTime<Utc>,
    pub region: String,
    pub photon_version: String,
    pub requests: u64,
    pub failures: u64,
    pub error_rate: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttft_p50_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttft_p90_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttfb_p50_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tpot_p50_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub itl_p99_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub e2e_p50_ms: Option<f64>,
    /// Per-request decode speed (tokens/s after the first token), median.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tps_p50: Option<f64>,
    /// Median stream events per request. Few events = buffered answer (speed unmeasurable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chunks_p50: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens_mean: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Below this many stream events per answer, "tokens per second" would divide by a burst
/// of a few milliseconds and report nonsense (e.g. 18,000 tok/s). Such runs are "buffered".
pub const MIN_STREAM_CHUNKS: f64 = 8.0;

impl LbResult {
    /// Usable for ranking: at least one request succeeded.
    pub fn ok(&self) -> bool {
        self.failures < self.requests && self.ttft_p50_ms.is_some()
    }

    /// Output speed, only when the answer actually streamed in enough pieces to measure it.
    pub fn measured_tps(&self) -> Option<f64> {
        match self.chunks_p50 {
            Some(c) if c >= MIN_STREAM_CHUNKS => self.output_tps_p50,
            _ => None,
        }
    }
}

pub enum Outcome {
    Measured(Box<LbResult>),
    Skipped(String),
}

/// Benchmark one entry with the fleet profile.
pub async fn run_entry(fleet: &Fleet, e: &Entry) -> anyhow::Result<Outcome> {
    if !e.enabled {
        return Ok(Outcome::Skipped("disabled".into()));
    }
    if let Some(env) = e.target.api_key_env.as_deref().filter(|v| !v.is_empty()) {
        if std::env::var(env).map(|v| v.is_empty()).unwrap_or(true) {
            return Ok(Outcome::Skipped(format!("{env} is not set")));
        }
    }
    let cfg = fleet.run_config(e);
    // Hard cap per entry so one hung provider cannot stall the whole schedule.
    let budget = Duration::from_secs_f64(
        fleet.profile.timeout_s * (fleet.profile.requests + fleet.profile.warmup_requests as u64 + 1) as f64,
    );
    let cancel = CancellationToken::new();
    let run = photon_engine::run(cfg, None, cancel.clone());
    let out = match tokio::time::timeout(budget, run).await {
        Ok(r) => r?,
        Err(_) => {
            cancel.cancel();
            bail!("entry {} exceeded its {}s budget", e.id, budget.as_secs());
        }
    };
    let o = &out.report.overall;
    let l = &o.latency;
    let p50 = |s: &Option<photon_core::Summary>| s.as_ref().map(|x| x.p50);
    let http = o.stream.http_versions.iter().max_by_key(|(_, n)| **n).map(|(v, _)| v.clone());
    Ok(Outcome::Measured(Box::new(LbResult {
        id: e.id.clone(),
        ts: Utc::now(),
        region: fleet.region.clone(),
        photon_version: env!("CARGO_PKG_VERSION").into(),
        requests: o.throughput.requests,
        failures: o.throughput.failures,
        error_rate: o.errors.error_rate,
        ttft_p50_ms: p50(&l.ttft_ms),
        ttft_p90_ms: l.ttft_ms.as_ref().map(|x| x.p90),
        ttfb_p50_ms: p50(&l.ttfb_ms),
        tpot_p50_ms: p50(&l.tpot_ms),
        itl_p99_ms: l.itl_ms.as_ref().map(|x| x.p99),
        e2e_p50_ms: p50(&l.e2e_ms),
        output_tps_p50: p50(&l.decode_tps),
        chunks_p50: o.stream.chunks_per_request.as_ref().map(|s| s.p50),
        output_tokens_mean: l.output_tokens.as_ref().map(|x| x.mean),
        http,
        error: o.errors.examples.first().cloned(),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduled_price_change() {
        let e: Entry = serde_yaml::from_str(
            "{id: g, name: G, provider: P, protocol: gemini, url: 'http://x', model: m,
              pricing: {input_per_mtok: 0.75, output_per_mtok: 3.75},
              pricing_changes: [{from: 2027-01-01, pricing: {input_per_mtok: 1.5, output_per_mtok: 7.5}}]}",
        )
        .unwrap();
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert_eq!(e.pricing_on(d("2026-12-31")).unwrap().input_per_mtok, 0.75);
        assert_eq!(e.pricing_on(d("2027-01-01")).unwrap().output_per_mtok, 7.5);
    }

    #[test]
    fn slugs() {
        assert_eq!(slugify("Llama 3.1 70B (Groq)"), "llama-3-1-70b-groq");
        assert!(is_slug("groq-llama-3-70b"));
        assert!(!is_slug("Groq Llama"));
    }

    #[test]
    fn rejects_literal_keys() {
        let f: Fleet = serde_yaml::from_str(
            "region: test\nentries:\n  - {id: a, name: A, provider: P, protocol: openai, url: 'http://x/v1', model: m, api_key: sk-123}\n",
        )
        .unwrap();
        assert!(f.validate().is_err());
    }
}
