// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Server-rendered SVG charts (no JavaScript, indexable, light/dark via CSS vars).
//! Mark specs: one y-axis from zero, 2 px lines, 8 px end marker, hairline grid,
//! and a native tooltip (<title>) on every point as the hover layer.

use std::fmt::Write;

use chrono::{DateTime, Utc};

use crate::html::esc;

pub struct Point {
    pub ts: DateTime<Utc>,
    pub v: f64,
}

/// Time-series line chart for one metric of one entry.
pub fn line(points: &[Point], label: &str, fmt: &dyn Fn(f64) -> String) -> String {
    let (w, h) = (640.0, 200.0);
    let (left, right, top, bottom) = (64.0, 16.0, 14.0, 28.0);
    let pts: Vec<&Point> = points.iter().filter(|p| p.v.is_finite()).collect();
    if pts.len() < 2 {
        return format!(
            r#"<p class="muted chart-empty">Not enough history yet for {} — check back after a few runs.</p>"#,
            esc(label)
        );
    }
    let t0 = pts.first().unwrap().ts.timestamp() as f64;
    let t1 = (pts.last().unwrap().ts.timestamp() as f64).max(t0 + 1.0);
    let vmax = pts.iter().map(|p| p.v).fold(0.0, f64::max).max(1e-9) * 1.15;
    let x = |t: f64| left + (t - t0) / (t1 - t0) * (w - left - right);
    let y = |v: f64| top + (1.0 - v / vmax) * (h - top - bottom);

    let mut s = format!(
        r#"<svg class="chart" viewBox="0 0 {w} {h}" role="img" aria-label="{} over time" preserveAspectRatio="none">"#,
        esc(label)
    );
    for i in 0..=3 {
        let v = vmax * i as f64 / 3.0;
        let yy = y(v);
        let _ = write!(
            s,
            r#"<line class="grid" x1="{left}" x2="{}" y1="{yy:.1}" y2="{yy:.1}"/><text class="tick" x="{}" y="{:.1}" text-anchor="end">{}</text>"#,
            w - right,
            left - 8.0,
            yy + 4.0,
            esc(&fmt(v))
        );
    }
    let path: Vec<String> = pts.iter().map(|p| format!("{:.1},{:.1}", x(p.ts.timestamp() as f64), y(p.v))).collect();
    let _ = write!(s, r#"<polyline class="series" points="{}"/>"#, path.join(" "));
    for p in &pts {
        let (cx, cy) = (x(p.ts.timestamp() as f64), y(p.v));
        let _ = write!(
            s,
            r#"<circle class="hit" cx="{cx:.1}" cy="{cy:.1}" r="9"><title>{} · {}</title></circle>"#,
            p.ts.format("%b %d %H:%M UTC"),
            esc(&fmt(p.v))
        );
    }
    let last = pts.last().unwrap();
    let _ = write!(s, r#"<circle class="end" cx="{:.1}" cy="{:.1}" r="4"/>"#, x(last.ts.timestamp() as f64), y(last.v));
    let _ = write!(
        s,
        r#"<text class="tick" x="{left}" y="{}">{}</text><text class="tick" x="{}" y="{}" text-anchor="end">{}</text></svg>"#,
        h - 8.0,
        pts.first().unwrap().ts.format("%b %d"),
        w - right,
        h - 8.0,
        last.ts.format("%b %d")
    );
    s
}

/// Compact 7-day sparkline for table rows (decorative; the number beside it is the data).
pub fn spark(values: &[f64]) -> String {
    let v: Vec<f64> = values.iter().copied().filter(|x| x.is_finite()).collect();
    if v.len() < 2 {
        return String::new();
    }
    let (w, h) = (80.0, 22.0);
    let max = v.iter().cloned().fold(0.0, f64::max).max(1e-9);
    let pts: Vec<String> = v
        .iter()
        .enumerate()
        .map(|(i, x)| format!("{:.1},{:.1}", i as f64 / (v.len() - 1) as f64 * w, h - 2.0 - x / max * (h - 4.0)))
        .collect();
    format!(
        r#"<svg class="spark" viewBox="0 0 {w} {h}" aria-hidden="true"><polyline points="{}"/></svg>"#,
        pts.join(" ")
    )
}
