// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};

use crate::RequestSample;

/// Prices in USD per one million tokens.
///
/// Optional rates fall back to the base rate of their side
/// (cached / cache-write -> input, reasoning -> output).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Pricing {
    pub input_per_mtok: f64,
    pub output_per_mtok: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_per_mtok: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_per_mtok: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_per_mtok: Option<f64>,
    /// Flat fee per request (some agent platforms bill per call).
    #[serde(default)]
    pub per_request: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CostBreakdown {
    pub input_usd: f64,
    pub cached_input_usd: f64,
    pub cache_write_usd: f64,
    pub output_usd: f64,
    pub reasoning_usd: f64,
    pub request_fees_usd: f64,
    /// What caching saved compared with paying the full input rate.
    pub cache_savings_usd: f64,
}

impl CostBreakdown {
    pub fn total(&self) -> f64 {
        self.input_usd
            + self.cached_input_usd
            + self.cache_write_usd
            + self.output_usd
            + self.reasoning_usd
            + self.request_fees_usd
    }

    pub fn add(&mut self, o: &CostBreakdown) {
        self.input_usd += o.input_usd;
        self.cached_input_usd += o.cached_input_usd;
        self.cache_write_usd += o.cache_write_usd;
        self.output_usd += o.output_usd;
        self.reasoning_usd += o.reasoning_usd;
        self.request_fees_usd += o.request_fees_usd;
        self.cache_savings_usd += o.cache_savings_usd;
    }
}

const M: f64 = 1_000_000.0;

impl Pricing {
    pub fn breakdown(&self, s: &RequestSample) -> CostBreakdown {
        let cached = s.cached_input_tokens.min(s.input_tokens);
        let cache_write = s.cache_write_tokens.min(s.input_tokens - cached);
        let uncached = s.input_tokens - cached - cache_write;
        let reasoning = s.reasoning_tokens.min(s.output_tokens);
        let visible = s.output_tokens - reasoning;

        let cached_rate = self.cached_input_per_mtok.unwrap_or(self.input_per_mtok);
        let cw_rate = self.cache_write_per_mtok.unwrap_or(self.input_per_mtok);
        let r_rate = self.reasoning_per_mtok.unwrap_or(self.output_per_mtok);

        CostBreakdown {
            input_usd: uncached as f64 * self.input_per_mtok / M,
            cached_input_usd: cached as f64 * cached_rate / M,
            cache_write_usd: cache_write as f64 * cw_rate / M,
            output_usd: visible as f64 * self.output_per_mtok / M,
            reasoning_usd: reasoning as f64 * r_rate / M,
            request_fees_usd: self.per_request,
            cache_savings_usd: cached as f64 * (self.input_per_mtok - cached_rate) / M,
        }
    }

    pub fn cost(&self, s: &RequestSample) -> f64 {
        self.breakdown(s).total()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cost_with_cache_and_reasoning() {
        let p = Pricing {
            input_per_mtok: 3.0,
            output_per_mtok: 15.0,
            cached_input_per_mtok: Some(0.3),
            cache_write_per_mtok: Some(3.75),
            reasoning_per_mtok: None,
            per_request: 0.0,
        };
        let s = RequestSample {
            input_tokens: 1_000_000,
            cached_input_tokens: 500_000,
            cache_write_tokens: 100_000,
            output_tokens: 200_000,
            reasoning_tokens: 100_000,
            ..Default::default()
        };
        let b = p.breakdown(&s);
        assert!((b.input_usd - 1.2).abs() < 1e-9); // 400k * 3
        assert!((b.cached_input_usd - 0.15).abs() < 1e-9); // 500k * 0.3
        assert!((b.cache_write_usd - 0.375).abs() < 1e-9);
        assert!((b.output_usd - 1.5).abs() < 1e-9);
        assert!((b.reasoning_usd - 1.5).abs() < 1e-9);
        assert!((b.cache_savings_usd - 1.35).abs() < 1e-9);
        assert!((b.total() - 4.725).abs() < 1e-9);
    }
}
