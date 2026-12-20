// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};

use crate::RequestSample;

/// Per-request service-level objectives used for goodput.
/// A request counts as "good" when it succeeded and met every set threshold.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Slo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttft_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tpot_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub e2e_ms: Option<f64>,
}

impl Slo {
    pub fn is_empty(&self) -> bool {
        self.ttft_ms.is_none() && self.tpot_ms.is_none() && self.e2e_ms.is_none()
    }

    pub fn met(&self, s: &RequestSample) -> bool {
        if !s.ok() {
            return false;
        }
        fn within(limit: Option<f64>, value: Option<f64>) -> bool {
            match (limit, value) {
                (None, _) => true,
                (Some(l), Some(v)) => v <= l,
                // A threshold was set but the metric is not measurable.
                (Some(_), None) => false,
            }
        }
        within(self.ttft_ms, s.ttft_ms)
            && within(self.tpot_ms, s.tpot_ms().or(s.ttft_ms.map(|_| 0.0)))
            && within(self.e2e_ms, Some(s.e2e_incl_queue_ms()))
    }
}
