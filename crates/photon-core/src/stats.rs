// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};

/// Distribution summary of a metric.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub count: usize,
    pub mean: f64,
    pub stddev: f64,
    pub min: f64,
    pub max: f64,
    pub p50: f64,
    pub p90: f64,
    pub p95: f64,
    pub p99: f64,
    pub p999: f64,
}

impl Summary {
    /// Exact summary (sorts the values). Non-finite values are dropped.
    pub fn from_values(values: impl IntoIterator<Item = f64>) -> Option<Summary> {
        let mut v: Vec<f64> = values.into_iter().filter(|x| x.is_finite()).collect();
        if v.is_empty() {
            return None;
        }
        v.sort_by(|a, b| a.total_cmp(b));
        let n = v.len() as f64;
        let mean = v.iter().sum::<f64>() / n;
        let var = if v.len() > 1 { v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0) } else { 0.0 };
        Some(Summary {
            count: v.len(),
            mean,
            stddev: var.sqrt(),
            min: v[0],
            max: v[v.len() - 1],
            p50: percentile_sorted(&v, 50.0),
            p90: percentile_sorted(&v, 90.0),
            p95: percentile_sorted(&v, 95.0),
            p99: percentile_sorted(&v, 99.0),
            p999: percentile_sorted(&v, 99.9),
        })
    }
}

/// Linear-interpolated percentile over sorted data (same definition as numpy's default).
pub fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    match sorted.len() {
        0 => f64::NAN,
        1 => sorted[0],
        n => {
            let rank = (p / 100.0).clamp(0.0, 1.0) * (n - 1) as f64;
            let lo = rank.floor() as usize;
            let hi = rank.ceil() as usize;
            sorted[lo] + (sorted[hi] - sorted[lo]) * (rank - lo as f64)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_match_numpy() {
        let s = Summary::from_values((1..=10).map(|x| x as f64)).unwrap();
        assert_eq!(s.p50, 5.5);
        assert!((s.p90 - 9.1).abs() < 1e-9);
        assert_eq!(s.min, 1.0);
        assert_eq!(s.max, 10.0);
        assert_eq!(s.mean, 5.5);
    }

    #[test]
    fn empty_is_none() {
        assert!(Summary::from_values(Vec::<f64>::new()).is_none());
        assert!(Summary::from_values([f64::NAN]).is_none());
    }
}
