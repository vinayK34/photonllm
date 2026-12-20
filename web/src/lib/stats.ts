// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import type { RequestSample } from "../api";

export function sorted(values: number[]): number[] {
  return values.filter(Number.isFinite).sort((a, b) => a - b);
}

export function quantile(s: number[], p: number): number {
  if (!s.length) return NaN;
  const r = (p / 100) * (s.length - 1);
  const lo = Math.floor(r);
  const hi = Math.ceil(r);
  return s[lo] + (s[hi] - s[lo]) * (r - lo);
}

export interface Bin {
  x0: number;
  x1: number;
  count: number;
  overflow?: boolean;
}

/** Histogram over [min, p99.5]; anything above lands in a final overflow bin.
 *  `integer` data (token counts) gets whole-number bin widths. */
export function histogram(values: number[], maxBins = 40, integer = false): Bin[] {
  const s = sorted(values);
  if (!s.length) return [];
  const lo = s[0];
  const cap = quantile(s, 99.5);
  const hi = cap > lo ? cap : lo + 1;
  // Freedman–Diaconis width, bounded to a readable bin count.
  const iqr = quantile(s, 75) - quantile(s, 25);
  const fd = iqr > 0 ? (2 * iqr) / Math.cbrt(s.length) : (hi - lo) / 10;
  let n = Math.max(5, Math.min(maxBins, Math.ceil((hi - lo) / fd)));
  let w = (hi - lo) / n;
  if (integer) {
    w = Math.max(1, Math.ceil(w));
    n = Math.max(1, Math.ceil((hi - lo + 1) / w));
  }
  const bins: Bin[] = Array.from({ length: n }, (_, i) => ({ x0: lo + i * w, x1: lo + (i + 1) * w, count: 0 }));
  let overflow = 0;
  for (const v of s) {
    if (v > hi) overflow++;
    else bins[Math.min(n - 1, Math.floor((v - lo) / w))].count++;
  }
  if (overflow) bins.push({ x0: hi, x1: s[s.length - 1], count: overflow, overflow: true });
  return bins;
}

/** Empirical CDF points, thinned to at most `max` points. */
export function cdf(values: number[], max = 400): [number, number][] {
  const s = sorted(values);
  if (!s.length) return [];
  const step = Math.max(1, Math.floor(s.length / max));
  const out: [number, number][] = [];
  for (let i = 0; i < s.length; i += step) out.push([s[i], ((i + 1) / s.length) * 100]);
  out.push([s[s.length - 1], 100]);
  return out;
}

export function tpot(s: RequestSample): number | null {
  if (s.ttft_ms == null || s.output_tokens < 2) return null;
  return (s.e2e_ms - s.ttft_ms) / (s.output_tokens - 1);
}

export function itls(s: RequestSample): number[] {
  const out: number[] = [];
  for (let i = 1; i < s.chunk_ms.length; i++) out.push(s.chunk_ms[i] - s.chunk_ms[i - 1]);
  return out;
}

/** Decimal places needed to tell adjacent bin edges apart. */
export function binDigits(bins: Bin[]): number {
  const w = bins.length ? bins[0].x1 - bins[0].x0 : 1;
  return w > 0 ? Math.max(0, Math.min(4, Math.ceil(-Math.log10(w)) + 1)) : 0;
}
