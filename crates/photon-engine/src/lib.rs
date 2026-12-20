// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! photon-engine: turns a [`RunConfig`] into load, samples and a [`RunReport`].

pub mod config;
mod live;
pub mod plan;
pub mod platform;
pub mod run;
pub mod workload;

pub use config::{Arrival, Assertion, LoadConfig, LoadMode, RunConfig, SweepOn};
pub use live::LiveTick;
pub use run::{run, RunEvent, RunOutput, RunReport, SweepSummary};
pub use workload::{Length, LengthDist, PromptSource, WorkloadConfig};
