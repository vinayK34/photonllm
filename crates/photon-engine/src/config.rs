// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

use photon_core::{Pricing, Slo};
use photon_providers::TargetConfig;
use serde::{Deserialize, Serialize};

use crate::workload::WorkloadConfig;

fn d_timeout() -> f64 {
    120.0
}
fn d_stall() -> f64 {
    250.0
}

/// Everything needed to run a benchmark. Serializable as YAML/JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub target: TargetConfig,
    #[serde(default)]
    pub workload: WorkloadConfig,
    #[serde(default)]
    pub load: LoadConfig,
    #[serde(default)]
    pub slo: Slo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing: Option<Pricing>,
    /// Per-request timeout.
    #[serde(default = "d_timeout")]
    pub timeout_s: f64,
    /// Requests sent (and discarded) before measuring, to warm connections and caches.
    #[serde(default)]
    pub warmup_requests: u32,
    #[serde(default = "d_stall")]
    pub stall_threshold_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assertion: Option<Assertion>,
}

impl RunConfig {
    pub fn from_yaml(s: &str) -> anyhow::Result<Self> {
        Ok(serde_yaml::from_str(s)?)
    }

    pub fn redacted(&self) -> RunConfig {
        RunConfig { target: self.target.redacted(), ..self.clone() }
    }
}

/// Simple correctness check on the answer; failures count as errors (`assertion_failed`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Assertion {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contains: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_contains: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_output_tokens: Option<u64>,
}

impl Assertion {
    pub fn check(&self, answer: &str, output_tokens: u64) -> Result<(), String> {
        if let Some(c) = &self.contains {
            if !answer.contains(c.as_str()) {
                return Err(format!("answer does not contain {c:?}"));
            }
        }
        if let Some(c) = &self.not_contains {
            if answer.contains(c.as_str()) {
                return Err(format!("answer contains {c:?}"));
            }
        }
        if let Some(n) = self.min_output_tokens {
            if output_tokens < n {
                return Err(format!("only {output_tokens} output tokens (< {n})"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadMode {
    /// N virtual users in a closed loop.
    #[default]
    Concurrency,
    /// Open-loop arrivals at a target request rate.
    Rate,
    /// Groups of simultaneous requests at a fixed interval.
    Burst,
    /// One stage per explicit level (concurrency or rate).
    Sweep,
    /// Evenly spaced levels between `ramp_from` and `ramp_to`.
    Ramp,
    /// Replay arrivals from a JSONL trace.
    Trace,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arrival {
    /// Exponential inter-arrival times (realistic independent users).
    #[default]
    Poisson,
    /// Perfectly even spacing.
    Constant,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SweepOn {
    #[default]
    Concurrency,
    Rate,
}

/// Flat load description (easy to edit in YAML and in a web form).
/// Stop conditions (`duration_s`, `requests`) apply per stage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadConfig {
    #[serde(default)]
    pub mode: LoadMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concurrency: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rps: Option<f64>,
    #[serde(default)]
    pub arrival: Arrival,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst_size: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst_interval_s: Option<f64>,
    #[serde(default)]
    pub sweep_on: SweepOn,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ramp_from: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ramp_to: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ramp_steps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<u64>,
    /// Open-loop safety cap on simultaneous requests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_in_flight: Option<u32>,
}

impl Default for LoadConfig {
    fn default() -> Self {
        LoadConfig {
            mode: LoadMode::Concurrency,
            concurrency: Some(1),
            rps: None,
            arrival: Arrival::Poisson,
            burst_size: None,
            burst_interval_s: None,
            sweep_on: SweepOn::Concurrency,
            levels: vec![],
            ramp_from: None,
            ramp_to: None,
            ramp_steps: None,
            trace_path: None,
            duration_s: None,
            requests: Some(10),
            max_in_flight: None,
        }
    }
}
