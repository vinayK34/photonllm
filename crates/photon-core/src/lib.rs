// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! photon-core: the measurement model of photonllm.
//!
//! Everything here is pure (no I/O): a [`RequestSample`] captures the raw
//! timeline of one request, and [`report::build_report`] turns a set of samples
//! into percentile summaries, throughput, goodput and cost.

pub mod cost;
pub mod report;
pub mod sample;
pub mod slo;
pub mod stats;

pub use cost::Pricing;
pub use report::{build_stage_report, ReportOptions, StageMeta, StageReport};
pub use sample::{ErrorKind, HttpVersion, RequestSample, Usage};
pub use slo::Slo;
pub use stats::Summary;
