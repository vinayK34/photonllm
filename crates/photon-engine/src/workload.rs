// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Prompt generation: synthetic (token-exact), fixed, or from a JSONL dataset.

use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{bail, Context};
use photon_providers::{tokens, Message};
use rand::rngs::StdRng;
use rand::Rng;
use rand_distr::{Distribution, LogNormal, Normal};
use serde::{Deserialize, Serialize};

fn yes() -> bool {
    true
}
fn one() -> u32 {
    1
}
fn d_in() -> Length {
    Length::Fixed(256)
}
fn d_out() -> Length {
    Length::Fixed(128)
}

/// A token count: either a plain number or a distribution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Length {
    Fixed(u32),
    Dist(LengthDist),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "dist", rename_all = "snake_case")]
pub enum LengthDist {
    Fixed {
        value: u32,
    },
    Uniform {
        min: u32,
        max: u32,
    },
    Normal {
        mean: f64,
        stddev: f64,
    },
    /// Long-tailed; parameterized by the mean and stddev of the resulting lengths.
    Lognormal {
        mean: f64,
        stddev: f64,
    },
}

impl Length {
    pub fn sample(&self, rng: &mut StdRng) -> u32 {
        let v = match self {
            Length::Fixed(v) | Length::Dist(LengthDist::Fixed { value: v }) => *v as f64,
            Length::Dist(LengthDist::Uniform { min, max }) => rng.gen_range(*min.min(max)..=*max.max(min)) as f64,
            Length::Dist(LengthDist::Normal { mean, stddev }) => {
                Normal::new(*mean, stddev.max(0.0)).map(|d| d.sample(rng)).unwrap_or(*mean)
            }
            Length::Dist(LengthDist::Lognormal { mean, stddev }) => {
                let (m, s) = (mean.max(1.0), stddev.max(0.0));
                let sigma2 = (1.0 + (s * s) / (m * m)).ln();
                let mu = m.ln() - sigma2 / 2.0;
                LogNormal::new(mu, sigma2.sqrt()).map(|d| d.sample(rng)).unwrap_or(m)
            }
        };
        v.round().max(1.0) as u32
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptSource {
    /// Generated text with an exact input token count.
    #[default]
    Synthetic,
    /// The same `prompt` every time.
    Fixed,
    /// Lines from a JSONL file (`prompt`, `messages` or ShareGPT `conversations`).
    Dataset,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkloadConfig {
    #[serde(default)]
    pub source: PromptSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dataset_path: Option<String>,
    #[serde(default = "d_in")]
    pub input_tokens: Length,
    #[serde(default = "d_out")]
    pub output_tokens: Length,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    /// Prefix every prompt with a unique nonce to defeat prefix caching.
    #[serde(default = "yes")]
    pub unique_prefix: bool,
    /// Turns per conversation (>1 = multi-turn chat with growing context).
    #[serde(default = "one")]
    pub turns: u32,
}

impl Default for WorkloadConfig {
    fn default() -> Self {
        WorkloadConfig {
            source: PromptSource::Synthetic,
            prompt: None,
            dataset_path: None,
            input_tokens: d_in(),
            output_tokens: d_out(),
            system_prompt: None,
            temperature: None,
            unique_prefix: true,
            turns: 1,
        }
    }
}

/// Per-job override (from a trace entry or dataset line).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct JobOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u32>,
}

/// One conversation to execute.
#[derive(Debug, Clone)]
pub struct Job {
    pub system: Option<String>,
    pub messages: Vec<Message>,
    /// User messages for turns 2..n.
    pub follow_ups: Vec<String>,
    pub max_tokens: u32,
}

#[derive(Debug, Clone)]
struct DatasetItem {
    system: Option<String>,
    messages: Vec<Message>,
    max_tokens: Option<u32>,
}

const INSTRUCTION: &str = "Continue writing the following text. Keep going without stopping or summarizing.\n\n";

const CORPUS: &str = "The quick development of large language models changed how engineers build software. \
Latency matters because people notice delays above a few hundred milliseconds, and throughput matters because \
hardware is expensive. A serving system has to balance batching, scheduling, memory for the key value cache, \
and the cost of prefill against decode. Benchmarks should be reproducible, honest about variance, and report \
tail latency rather than only averages. Light travels fast, but tokens travel at the speed of the slowest \
kernel in the pipeline. Rivers carve canyons over millions of years while markets move in microseconds. \
Every measurement has an observer effect, and a load generator must not become the bottleneck it measures. \
Mountains, oceans, cities and forests appear in stories told across generations, each with its own rhythm. ";

pub struct PromptFactory {
    cfg: WorkloadConfig,
    corpus: Vec<u32>,
    instruction_tokens: u32,
    dataset: Vec<DatasetItem>,
    next_dataset: AtomicUsize,
}

impl PromptFactory {
    pub fn new(cfg: &WorkloadConfig) -> anyhow::Result<Self> {
        let mut corpus = Vec::new();
        let base = tokens::encode(CORPUS);
        while corpus.len() < 32_768 {
            corpus.extend_from_slice(&base);
        }
        let dataset = match cfg.source {
            PromptSource::Dataset => {
                let path =
                    cfg.dataset_path.as_deref().context("workload.dataset_path is required for source=dataset")?;
                load_dataset(path)?
            }
            PromptSource::Fixed if cfg.prompt.as_deref().unwrap_or("").is_empty() => {
                bail!("workload.prompt is required for source=fixed")
            }
            _ => vec![],
        };
        Ok(PromptFactory {
            cfg: cfg.clone(),
            corpus,
            instruction_tokens: tokens::count(INSTRUCTION) as u32,
            dataset,
            next_dataset: AtomicUsize::new(0),
        })
    }

    /// Synthetic text of exactly `n` tokens (o200k), starting at a random corpus offset.
    fn synthetic(&self, n: u32, rng: &mut StdRng) -> String {
        let n = n as usize;
        let start = rng.gen_range(0..self.corpus.len());
        let toks: Vec<u32> = (0..n).map(|i| self.corpus[(start + i) % self.corpus.len()]).collect();
        tokens::decode(&toks)
    }

    fn nonce(&self, seq: u64, rng: &mut StdRng) -> String {
        if self.cfg.unique_prefix {
            format!("[{seq}-{:08x}] ", rng.gen::<u32>())
        } else {
            String::new()
        }
    }

    fn user_prompt(&self, seq: u64, ov: Option<&JobOverride>, rng: &mut StdRng) -> String {
        if let Some(p) = ov.and_then(|o| o.prompt.clone()) {
            return format!("{}{p}", self.nonce(seq, rng));
        }
        match self.cfg.source {
            PromptSource::Fixed => format!("{}{}", self.nonce(seq, rng), self.cfg.prompt.clone().unwrap_or_default()),
            _ => {
                let n = ov.and_then(|o| o.input_tokens).unwrap_or_else(|| self.cfg.input_tokens.sample(rng));
                let nonce = self.nonce(seq, rng);
                let overhead = self.instruction_tokens + tokens::count(&nonce) as u32;
                format!("{nonce}{INSTRUCTION}{}", self.synthetic(n.saturating_sub(overhead).max(1), rng))
            }
        }
    }

    /// Build a job. Takes `&self` so callers can generate prompts without holding a lock.
    pub fn next_job(&self, seq: u64, ov: Option<&JobOverride>, rng: &mut StdRng) -> Job {
        let max_tokens = ov.and_then(|o| o.output_tokens).unwrap_or_else(|| self.cfg.output_tokens.sample(rng));

        if self.cfg.source == PromptSource::Dataset
            && ov.and_then(|o| o.prompt.as_ref()).is_none()
            && !self.dataset.is_empty()
        {
            let i = self.next_dataset.fetch_add(1, Ordering::Relaxed);
            let item = self.dataset[i % self.dataset.len()].clone();
            let mut messages = item.messages;
            if let (true, Some(first)) = (self.cfg.unique_prefix, messages.first_mut()) {
                first.content = format!("{}{}", self.nonce(seq, rng), first.content);
            }
            return Job {
                system: item.system.or_else(|| self.cfg.system_prompt.clone()),
                messages,
                follow_ups: vec![],
                max_tokens: ov.and_then(|o| o.output_tokens).or(item.max_tokens).unwrap_or(max_tokens),
            };
        }

        let first = self.user_prompt(seq, ov, rng);
        let follow_ups = (1..self.cfg.turns.max(1))
            .map(|_| {
                let n = self.cfg.input_tokens.sample(rng).max(16);
                format!("Thanks. Now continue with this new passage:\n\n{}", self.synthetic(n, rng))
            })
            .collect();
        Job { system: self.cfg.system_prompt.clone(), messages: vec![Message::user(first)], follow_ups, max_tokens }
    }
}

fn load_dataset(path: &str) -> anyhow::Result<Vec<DatasetItem>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading dataset {path}"))?;
    let mut items = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let v: serde_json::Value =
            serde_json::from_str(line).with_context(|| format!("{path}:{}: invalid JSON", i + 1))?;
        if let Some(item) = parse_dataset_line(&v) {
            items.push(item);
        }
    }
    if items.is_empty() {
        bail!("dataset {path} has no usable lines (expected prompt, messages or conversations)");
    }
    Ok(items)
}

fn parse_dataset_line(v: &serde_json::Value) -> Option<DatasetItem> {
    let max_tokens =
        ["output_tokens", "max_tokens"].iter().find_map(|k| v.get(*k).and_then(|x| x.as_u64())).map(|x| x as u32);
    let system = v.get("system").and_then(|s| s.as_str()).map(String::from);

    if let Some(p) = v.get("prompt").and_then(|p| p.as_str()) {
        return Some(DatasetItem { system, messages: vec![Message::user(p)], max_tokens });
    }
    if let Some(msgs) = v.get("messages").and_then(|m| m.as_array()) {
        let mut system = system;
        let mut messages = Vec::new();
        for m in msgs {
            let role = m.get("role").and_then(|r| r.as_str()).unwrap_or("user");
            let content = m.get("content").and_then(|c| c.as_str()).unwrap_or("").to_string();
            if role == "system" {
                system = Some(content);
            } else {
                messages.push(Message { role: role.into(), content });
            }
        }
        // Drop a trailing assistant reply so the model has something to answer.
        while messages.last().is_some_and(|m| m.role == "assistant") {
            messages.pop();
        }
        return (!messages.is_empty()).then_some(DatasetItem { system, messages, max_tokens });
    }
    if let Some(conv) = v.get("conversations").and_then(|c| c.as_array()) {
        // ShareGPT: use the first human turn.
        let first =
            conv.iter().find(|t| matches!(t.get("from").and_then(|f| f.as_str()), Some("human") | Some("user")))?;
        let text = first.get("value").and_then(|x| x.as_str())?;
        return Some(DatasetItem { system, messages: vec![Message::user(text)], max_tokens });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    #[test]
    fn synthetic_prompt_hits_token_target() {
        let cfg = WorkloadConfig { input_tokens: Length::Fixed(500), ..Default::default() };
        let f = PromptFactory::new(&cfg).unwrap();
        let mut rng = StdRng::seed_from_u64(1);
        let job = f.next_job(1, None, &mut rng);
        let n = tokens::count(&job.messages[0].content) as i64;
        assert!((n - 500).abs() <= 8, "got {n} tokens");
    }

    #[test]
    fn length_parses_plain_and_dist() {
        let a: Length = serde_json::from_str("128").unwrap();
        assert_eq!(a, Length::Fixed(128));
        let b: Length = serde_json::from_str(r#"{"dist":"uniform","min":10,"max":20}"#).unwrap();
        let mut rng = StdRng::seed_from_u64(1);
        let v = b.sample(&mut rng);
        assert!((10..=20).contains(&v));
    }

    #[test]
    fn dataset_formats() {
        let share = serde_json::json!({"conversations":[{"from":"human","value":"hi"},{"from":"gpt","value":"yo"}]});
        assert_eq!(parse_dataset_line(&share).unwrap().messages[0].content, "hi");
        let msgs = serde_json::json!({"messages":[{"role":"system","content":"s"},{"role":"user","content":"q"},{"role":"assistant","content":"a"}]});
        let it = parse_dataset_line(&msgs).unwrap();
        assert_eq!(it.system.as_deref(), Some("s"));
        assert_eq!(it.messages.len(), 1);
    }
}
