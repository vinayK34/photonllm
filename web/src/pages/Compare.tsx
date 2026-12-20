// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import { useMemo } from "react";
import { useQueries, useQuery } from "@tanstack/react-query";
import { Link, useSearchParams } from "react-router-dom";
import { api, type RunRecord, type StageReport } from "../api";
import { barOption, Chart } from "../components/Chart";
import { Card } from "../components/ui";
import { ms, num, pct, usd, when } from "../lib/format";
import { useTokens } from "../lib/theme";

interface Metric {
  name: string;
  get: (r: StageReport) => number | null | undefined;
  fmt: (v: number) => string;
  better: "lower" | "higher";
}

const METRICS: Metric[] = [
  { name: "TTFT p50", get: (r) => r.latency.ttft_ms?.p50, fmt: ms, better: "lower" },
  { name: "TTFT p99", get: (r) => r.latency.ttft_ms?.p99, fmt: ms, better: "lower" },
  { name: "TPOT p50", get: (r) => r.latency.tpot_ms?.p50, fmt: ms, better: "lower" },
  { name: "TPOT p99", get: (r) => r.latency.tpot_ms?.p99, fmt: ms, better: "lower" },
  { name: "ITL p99", get: (r) => r.latency.itl_ms?.p99, fmt: ms, better: "lower" },
  { name: "E2E p50", get: (r) => r.latency.e2e_ms?.p50, fmt: ms, better: "lower" },
  { name: "E2E p99", get: (r) => r.latency.e2e_ms?.p99, fmt: ms, better: "lower" },
  { name: "Output tok/s", get: (r) => r.throughput.output_tps, fmt: (v) => num(v, 0), better: "higher" },
  { name: "Requests/s", get: (r) => r.throughput.rps, fmt: (v) => num(v, 2), better: "higher" },
  { name: "Decode tok/s (per req) p50", get: (r) => r.latency.decode_tps?.p50, fmt: (v) => num(v, 1), better: "higher" },
  { name: "Error rate", get: (r) => r.errors.error_rate, fmt: (v) => pct(v), better: "lower" },
  { name: "Goodput req/s", get: (r) => r.goodput?.goodput_rps, fmt: (v) => num(v, 2), better: "higher" },
  { name: "Cost / 1M tokens", get: (r) => r.cost?.per_mtok_usd, fmt: usd, better: "lower" },
  { name: "Cost / request", get: (r) => r.cost?.per_request_usd, fmt: usd, better: "lower" },
];

const CHARTS = ["TTFT p50", "TPOT p50", "E2E p50", "Output tok/s"];

export default function ComparePage() {
  const t = useTokens();
  const [params, setParams] = useSearchParams();
  const ids = (params.get("ids") ?? "").split(",").filter(Boolean);
  const list = useQuery({ queryKey: ["runs"], queryFn: api.runs });
  const runs = useQueries({ queries: ids.map((id) => ({ queryKey: ["run", id], queryFn: () => api.run(id) })) });
  const loaded = runs.map((q) => q.data).filter((r): r is RunRecord => !!r?.report);
  const names = loaded.map((r) => r.name || `${r.config.target.model} · ${r.id.slice(0, 6)}`);

  // Indices holding the best value per metric; ties share the star, all-equal gets none.
  const best = useMemo(
    () =>
      METRICS.map((m) => {
        const vals = loaded.map((r) => m.get(r.report!.overall));
        const finite = vals.filter((v): v is number => v != null && Number.isFinite(v));
        if (finite.length < 2) return new Set<number>();
        const top = m.better === "lower" ? Math.min(...finite) : Math.max(...finite);
        const winners = vals.flatMap((v, i) => (v === top ? [i] : []));
        return new Set(winners.length === finite.length ? [] : winners);
      }),
    [loaded],
  );

  const toggle = (id: string) => {
    const next = ids.includes(id) ? ids.filter((x) => x !== id) : ids.length >= 8 ? ids : [...ids, id];
    setParams({ ids: next.join(",") });
  };

  return (
    <>
      <div className="page-head">
        <div>
          <h1>Compare runs</h1>
          <div className="sub">Overall results side by side. ★ marks the best value per metric.</div>
        </div>
      </div>
      <Card title="Runs">
        <div className="row">
          {list.data
            ?.filter((r) => r.status !== "running" && r.headline.requests)
            .slice(0, 40)
            .map((r) => (
              <label key={r.id} className="badge" style={{ cursor: "pointer" }}>
                <input type="checkbox" checked={ids.includes(r.id)} onChange={() => toggle(r.id)} /> {r.name || r.id.slice(0, 8)}{" "}
                <span className="muted">{r.model}</span>
              </label>
            ))}
        </div>
      </Card>
      {loaded.length < 2 ? (
        <div className="empty">Pick at least two completed runs.</div>
      ) : (
        <>
          <Card title="Metrics">
            <div className="table-wrap">
              <table className="data">
                <thead>
                  <tr>
                    <th>metric</th>
                    {loaded.map((r, i) => (
                      <th key={r.id}>
                        <Link to={`/runs/${r.id}`}>{names[i]}</Link>
                        <div className="muted" style={{ fontWeight: 400 }}>
                          {r.config.target.protocol} · {r.config.load.mode} · {when(r.created_at)}
                        </div>
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {METRICS.map((m, mi) => (
                    <tr key={m.name}>
                      <td title={`${m.better} is better`}>
                        {m.name} <span className="muted">{m.better === "lower" ? "↓" : "↑"}</span>
                      </td>
                      {loaded.map((r, i) => {
                        const v = m.get(r.report!.overall);
                        return (
                          <td key={r.id} className={best[mi].has(i) ? "best" : ""}>
                            {v == null ? "–" : m.fmt(v)}
                          </td>
                        );
                      })}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </Card>
          <div className="grid2">
            {CHARTS.map((name) => {
              const m = METRICS.find((x) => x.name === name)!;
              const mi = METRICS.indexOf(m);
              return (
                <Card key={name} title={`${name} ${m.better === "lower" ? "(lower is better)" : "(higher is better)"}`}>
                  <Chart
                    label={`${name} by run`}
                    option={barOption(t, names, loaded.map((r) => m.get(r.report!.overall) ?? null), { fmt: m.fmt, highlight: best[mi].size === 1 ? [...best[mi]][0] : undefined })}
                  />
                </Card>
              );
            })}
          </div>
        </>
      )}
    </>
  );
}
