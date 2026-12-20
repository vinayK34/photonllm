// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import type { ReactNode } from "react";
import type { RunStatus, StageReport, Summary } from "../api";
import { ms, num } from "../lib/format";

const STATUS: Record<RunStatus | "unknown", { icon: string; label: string; cls: string }> = {
  running: { icon: "●", label: "Running", cls: "st-warning" },
  completed: { icon: "✓", label: "Completed", cls: "st-good" },
  failed: { icon: "✕", label: "Failed", cls: "st-critical" },
  cancelled: { icon: "■", label: "Cancelled", cls: "st-serious" },
  unknown: { icon: "?", label: "Unknown", cls: "" },
};

export function StatusBadge({ status }: { status: RunStatus | "unknown" }) {
  const s = STATUS[status] ?? STATUS.unknown;
  return (
    <span className={`badge ${s.cls}`}>
      <span aria-hidden>{s.icon}</span> {s.label}
    </span>
  );
}

export function Stat({ label, value, sub, title }: { label: string; value: ReactNode; sub?: ReactNode; title?: string }) {
  return (
    <div className="stat" title={title}>
      <div className="stat-label">{label}</div>
      <div className="stat-value">{value}</div>
      {sub !== undefined && <div className="stat-sub">{sub}</div>}
    </div>
  );
}

export function Card({ title, children, actions, help }: { title?: ReactNode; children: ReactNode; actions?: ReactNode; help?: string }) {
  return (
    <section className="card">
      {(title || actions) && (
        <header className="card-head">
          <h3 title={help}>
            {title}
            {help && <span className="help" aria-label={help}> ⓘ</span>}
          </h3>
          <div className="card-actions">{actions}</div>
        </header>
      )}
      {children}
    </section>
  );
}

type Row = { name: string; help: string; s: Summary | null | undefined; unit: "ms" | "tok/s" | "tok" };

export function PercentileTable({ r }: { r: StageReport }) {
  const l = r.latency;
  const rows: Row[] = [
    { name: "TTFT", help: "Time to first token (any generated token, incl. reasoning)", s: l.ttft_ms, unit: "ms" },
    { name: "TTFB", help: "Time to response headers", s: l.ttfb_ms, unit: "ms" },
    { name: "First reasoning token", help: "Time to first thinking/reasoning token", s: l.first_reasoning_ms, unit: "ms" },
    { name: "First answer token", help: "Time to first visible answer token", s: l.first_answer_ms, unit: "ms" },
    { name: "TPOT", help: "Time per output token after the first: (E2E − TTFT) / (tokens − 1)", s: l.tpot_ms, unit: "ms" },
    { name: "ITL", help: "Inter-token latency: gap between consecutive stream chunks", s: l.itl_ms, unit: "ms" },
    { name: "E2E", help: "End-to-end request latency", s: l.e2e_ms, unit: "ms" },
    { name: "E2E incl. queueing", help: "Latency from the intended send time (open-loop user view)", s: l.e2e_incl_queue_ms, unit: "ms" },
    { name: "Scheduling lag", help: "Actual minus intended send time (load generator backpressure)", s: l.sched_lag_ms, unit: "ms" },
    { name: "Decode speed", help: "Per-request output tokens per second after the first token", s: l.decode_tps, unit: "tok/s" },
    { name: "Prefill speed (approx)", help: "Input tokens / TTFT", s: l.prefill_tps, unit: "tok/s" },
    { name: "Input tokens", help: "Prompt size per request", s: l.input_tokens, unit: "tok" },
    { name: "Output tokens", help: "Generated tokens per request", s: l.output_tokens, unit: "tok" },
  ];
  const f = (v: number, unit: Row["unit"]) => (unit === "ms" ? ms(v) : num(v, unit === "tok" ? 0 : 1));
  return (
    <div className="table-wrap">
      <table className="data">
        <thead>
          <tr>
            <th>metric</th>
            <th>mean</th>
            <th>p50</th>
            <th>p90</th>
            <th>p95</th>
            <th>p99</th>
            <th>p99.9</th>
            <th>max</th>
            <th>σ</th>
            <th>n</th>
          </tr>
        </thead>
        <tbody>
          {rows
            .filter((x) => x.s)
            .map(({ name, help, s, unit }) => (
              <tr key={name}>
                <td title={help}>{name}</td>
                <td>{f(s!.mean, unit)}</td>
                <td className="strong">{f(s!.p50, unit)}</td>
                <td>{f(s!.p90, unit)}</td>
                <td>{f(s!.p95, unit)}</td>
                <td className="strong">{f(s!.p99, unit)}</td>
                <td>{f(s!.p999, unit)}</td>
                <td>{f(s!.max, unit)}</td>
                <td>{f(s!.stddev, unit)}</td>
                <td>{s!.count.toLocaleString()}</td>
              </tr>
            ))}
        </tbody>
      </table>
    </div>
  );
}

export function Field({ label, help, children, wide }: { label: string; help?: string; children: ReactNode; wide?: boolean }) {
  return (
    <label className={`field ${wide ? "wide" : ""}`}>
      <span className="field-label">{label}</span>
      {children}
      {help && <span className="field-help">{help}</span>}
    </label>
  );
}

export function NumberInput({
  value,
  onChange,
  min,
  step,
  placeholder,
}: {
  value: number | null | undefined;
  onChange: (v: number | null) => void;
  min?: number;
  step?: number;
  placeholder?: string;
}) {
  return (
    <input
      type="number"
      value={value ?? ""}
      min={min}
      step={step ?? "any"}
      placeholder={placeholder}
      onChange={(e) => onChange(e.target.value === "" ? null : Number(e.target.value))}
    />
  );
}

export function ErrorBox({ error }: { error: unknown }) {
  if (!error) return null;
  return (
    <div className="alert st-critical-bg" role="alert">
      <span aria-hidden>✕</span> {error instanceof Error ? error.message : String(error)}
    </div>
  );
}
