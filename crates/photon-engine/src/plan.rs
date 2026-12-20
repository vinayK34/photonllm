// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Compile a [`LoadConfig`] into executable stages.
//!
//! Every load mode reduces to a list of stages, each either *closed loop*
//! (N workers) or *open loop* (an arrival process). Sweeps and ramps are just
//! several stages.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context};
use photon_core::StageMeta;
use rand::rngs::StdRng;
use rand_distr::{Distribution, Exp};
use serde::Deserialize;

use crate::config::{Arrival, LoadConfig, LoadMode, SweepOn};
use crate::workload::JobOverride;

const DEFAULT_MAX_IN_FLIGHT: u32 = 4096;

#[derive(Debug, Clone, Deserialize)]
pub struct TraceEntry {
    /// Offset from the start of the trace, in milliseconds.
    #[serde(alias = "timestamp_ms", alias = "offset_ms", alias = "timestamp")]
    pub at_ms: f64,
    #[serde(flatten)]
    pub job: JobOverride,
}

#[derive(Debug, Clone)]
pub enum Arrivals {
    Constant { rps: f64 },
    Poisson { rps: f64 },
    Burst { size: u32, interval_s: f64 },
    Trace(Arc<Vec<TraceEntry>>),
}

#[derive(Debug, Clone)]
pub enum Driver {
    Closed { concurrency: u32 },
    Open { arrivals: Arrivals, max_in_flight: u32 },
}

#[derive(Debug, Clone)]
pub struct Stage {
    pub meta: StageMeta,
    pub driver: Driver,
    pub duration: Option<Duration>,
    pub max_requests: Option<u64>,
    pub warmup: bool,
}

/// Generates arrival offsets (seconds since stage start).
pub struct ArrivalGen {
    arrivals: Arrivals,
    i: u64,
    t: f64,
}

impl ArrivalGen {
    pub fn new(arrivals: Arrivals) -> Self {
        ArrivalGen { arrivals, i: 0, t: 0.0 }
    }

    pub fn next(&mut self, rng: &mut StdRng) -> Option<(f64, Option<JobOverride>)> {
        let i = self.i;
        self.i += 1;
        match &self.arrivals {
            Arrivals::Constant { rps } => Some((i as f64 / rps, None)),
            Arrivals::Poisson { rps } => {
                if i > 0 {
                    self.t += Exp::new(*rps).ok()?.sample(rng);
                }
                Some((self.t, None))
            }
            Arrivals::Burst { size, interval_s } => Some(((i / *size.max(&1) as u64) as f64 * interval_s, None)),
            Arrivals::Trace(entries) => {
                let e = entries.get(i as usize)?;
                let base = entries.first().map(|f| f.at_ms).unwrap_or(0.0);
                Some(((e.at_ms - base) / 1000.0, Some(e.job.clone())))
            }
        }
    }
}

fn load_trace(path: &str) -> anyhow::Result<Vec<TraceEntry>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading trace {path}"))?;
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        out.push(serde_json::from_str::<TraceEntry>(line).with_context(|| format!("{path}:{}", i + 1))?);
    }
    out.sort_by(|a, b| a.at_ms.total_cmp(&b.at_ms));
    if out.is_empty() {
        bail!("trace {path} is empty");
    }
    Ok(out)
}

impl LoadConfig {
    fn stop(&self) -> (Option<Duration>, Option<u64>) {
        (self.duration_s.filter(|d| *d > 0.0).map(Duration::from_secs_f64), self.requests.filter(|r| *r > 0))
    }

    fn rate_arrivals(&self, rps: f64) -> anyhow::Result<Arrivals> {
        if !(rps > 0.0 && rps.is_finite()) {
            bail!("rate must be > 0 (got {rps})");
        }
        Ok(match self.arrival {
            Arrival::Poisson => Arrivals::Poisson { rps },
            Arrival::Constant => Arrivals::Constant { rps },
        })
    }

    fn level_stage(&self, index: u32, level: f64) -> anyhow::Result<Stage> {
        let (duration, max_requests) = self.stop();
        let max_in_flight = self.max_in_flight.unwrap_or(DEFAULT_MAX_IN_FLIGHT);
        Ok(match self.sweep_on {
            SweepOn::Concurrency => {
                let c = level.round().max(1.0) as u32;
                Stage {
                    meta: StageMeta { index, label: format!("c={c}"), concurrency: Some(c), target_rps: None },
                    driver: Driver::Closed { concurrency: c },
                    duration,
                    max_requests,
                    warmup: false,
                }
            }
            SweepOn::Rate => Stage {
                meta: StageMeta { index, label: format!("rps={level}"), concurrency: None, target_rps: Some(level) },
                driver: Driver::Open { arrivals: self.rate_arrivals(level)?, max_in_flight },
                duration,
                max_requests,
                warmup: false,
            },
        })
    }

    /// Compile into stages (not including warmup).
    pub fn compile(&self) -> anyhow::Result<Vec<Stage>> {
        let (duration, max_requests) = self.stop();
        let needs_stop = !matches!(self.mode, LoadMode::Trace);
        if needs_stop && duration.is_none() && max_requests.is_none() {
            bail!("load needs a stop condition: set duration_s and/or requests");
        }
        let max_in_flight = self.max_in_flight.unwrap_or(DEFAULT_MAX_IN_FLIGHT);

        let stages = match self.mode {
            LoadMode::Concurrency => {
                let c = self.concurrency.unwrap_or(1).max(1);
                vec![Stage {
                    meta: StageMeta { index: 0, label: format!("c={c}"), concurrency: Some(c), target_rps: None },
                    driver: Driver::Closed { concurrency: c },
                    duration,
                    max_requests,
                    warmup: false,
                }]
            }
            LoadMode::Rate => {
                let rps = self.rps.context("load.rps is required for mode=rate")?;
                vec![Stage {
                    meta: StageMeta { index: 0, label: format!("rps={rps}"), concurrency: None, target_rps: Some(rps) },
                    driver: Driver::Open { arrivals: self.rate_arrivals(rps)?, max_in_flight },
                    duration,
                    max_requests,
                    warmup: false,
                }]
            }
            LoadMode::Burst => {
                let size = self.burst_size.context("load.burst_size is required for mode=burst")?.max(1);
                let interval_s = self.burst_interval_s.unwrap_or(1.0).max(0.0);
                vec![Stage {
                    meta: StageMeta {
                        index: 0,
                        label: format!("burst {size} every {interval_s}s"),
                        concurrency: None,
                        target_rps: (interval_s > 0.0).then(|| size as f64 / interval_s),
                    },
                    driver: Driver::Open { arrivals: Arrivals::Burst { size, interval_s }, max_in_flight },
                    duration,
                    max_requests,
                    warmup: false,
                }]
            }
            LoadMode::Sweep => {
                if self.levels.is_empty() {
                    bail!("load.levels is required for mode=sweep (e.g. [1, 2, 4, 8, 16])");
                }
                self.levels.iter().enumerate().map(|(i, l)| self.level_stage(i as u32, *l)).collect::<Result<_, _>>()?
            }
            LoadMode::Ramp => {
                let from = self.ramp_from.context("load.ramp_from is required for mode=ramp")?;
                let to = self.ramp_to.context("load.ramp_to is required for mode=ramp")?;
                let steps = self.ramp_steps.unwrap_or(5).max(2);
                (0..steps)
                    .map(|i| {
                        let level = from + (to - from) * i as f64 / (steps - 1) as f64;
                        let level = if self.sweep_on == SweepOn::Concurrency {
                            level.round()
                        } else {
                            (level * 100.0).round() / 100.0
                        };
                        self.level_stage(i, level)
                    })
                    .collect::<Result<_, _>>()?
            }
            LoadMode::Trace => {
                let path = self.trace_path.as_deref().context("load.trace_path is required for mode=trace")?;
                let entries = Arc::new(load_trace(path)?);
                vec![Stage {
                    meta: StageMeta {
                        index: 0,
                        label: format!("trace ({} requests)", entries.len()),
                        concurrency: None,
                        target_rps: None,
                    },
                    driver: Driver::Open { arrivals: Arrivals::Trace(entries), max_in_flight },
                    duration,
                    max_requests,
                    warmup: false,
                }]
            }
        };
        Ok(stages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    #[test]
    fn ramp_levels() {
        let l = LoadConfig {
            mode: LoadMode::Ramp,
            ramp_from: Some(1.0),
            ramp_to: Some(16.0),
            ramp_steps: Some(4),
            requests: Some(10),
            ..Default::default()
        };
        let s = l.compile().unwrap();
        let c: Vec<_> = s.iter().map(|s| s.meta.concurrency.unwrap()).collect();
        assert_eq!(c, vec![1, 6, 11, 16]);
    }

    #[test]
    fn poisson_mean_rate() {
        let mut g = ArrivalGen::new(Arrivals::Poisson { rps: 10.0 });
        let mut rng = StdRng::seed_from_u64(7);
        let mut last = 0.0;
        for _ in 0..10_000 {
            last = g.next(&mut rng).unwrap().0;
        }
        let rate = 10_000.0 / last;
        assert!((rate - 10.0).abs() < 0.5, "rate {rate}");
    }

    #[test]
    fn needs_stop_condition() {
        let l = LoadConfig { requests: None, duration_s: None, ..Default::default() };
        assert!(l.compile().is_err());
    }
}
