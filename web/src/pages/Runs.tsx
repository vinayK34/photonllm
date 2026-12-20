// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import { useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import { api } from "../api";
import { ErrorBox, StatusBadge } from "../components/ui";
import { ms, num, pct, usd, when } from "../lib/format";

export default function RunsPage() {
  const nav = useNavigate();
  const runs = useQuery({
    queryKey: ["runs"],
    queryFn: api.runs,
    refetchInterval: (q) => (q.state.data?.some((r) => r.status === "running") ? 2000 : false),
  });
  const [picked, setPicked] = useState<string[]>([]);
  const toggle = (id: string) => setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : p.length >= 8 ? p : [...p, id]));

  return (
    <>
      <div className="page-head">
        <div>
          <h1>Benchmark runs</h1>
          <div className="sub">Every run is stored locally with its raw per-request samples.</div>
        </div>
        <div className="row">
          <button disabled={picked.length < 2} onClick={() => nav(`/compare?ids=${picked.join(",")}`)}>
            Compare {picked.length >= 2 ? `(${picked.length})` : ""}
          </button>
          <Link className="btn primary" to="/new">
            + New benchmark
          </Link>
        </div>
      </div>
      <ErrorBox error={runs.error} />
      <div className="card">
        {runs.data && runs.data.length === 0 ? (
          <div className="empty">
            No runs yet. <Link to="/targets">Add a target</Link>, then <Link to="/new">start a benchmark</Link>.
            <div className="muted" style={{ marginTop: 8 }}>
              Tip: <code>photonllm mock</code> starts a fake LLM at http://127.0.0.1:8089/v1 to try things out.
            </div>
          </div>
        ) : (
          <div className="table-wrap">
            <table className="data">
              <thead>
                <tr>
                  <th className="left" aria-label="select for comparison" />
                  <th className="left">run</th>
                  <th className="left">status</th>
                  <th className="left">model</th>
                  <th className="left">load</th>
                  <th>requests</th>
                  <th>TTFT p50</th>
                  <th>TTFT p99</th>
                  <th>TPOT p50</th>
                  <th>E2E p50</th>
                  <th>out tok/s</th>
                  <th>errors</th>
                  <th>cost</th>
                  <th>started</th>
                </tr>
              </thead>
              <tbody>
                {runs.data?.map((r) => (
                  <tr key={r.id}>
                    <td className="left">
                      <input
                        type="checkbox"
                        aria-label={`select ${r.name ?? r.id}`}
                        checked={picked.includes(r.id)}
                        disabled={r.status === "running" || !r.headline.requests}
                        onChange={() => toggle(r.id)}
                      />
                    </td>
                    <td className="left">
                      <Link to={`/runs/${r.id}`}>{r.name || r.id.slice(0, 8)}</Link>
                    </td>
                    <td className="left" title={r.error ?? undefined}>
                      <StatusBadge status={r.status} />
                    </td>
                    <td className="left">
                      {r.model} <span className="muted">· {r.protocol}</span>
                    </td>
                    <td className="left">
                      {r.mode}
                      {r.headline.stages && r.headline.stages > 1 ? <span className="muted"> · {r.headline.stages} stages</span> : null}
                    </td>
                    <td>{r.headline.requests ?? "–"}</td>
                    <td>{ms(r.headline.ttft_p50_ms)}</td>
                    <td>{ms(r.headline.ttft_p99_ms)}</td>
                    <td>{ms(r.headline.tpot_p50_ms)}</td>
                    <td>{ms(r.headline.e2e_p50_ms)}</td>
                    <td>{num(r.headline.output_tps, 0)}</td>
                    <td>{pct(r.headline.error_rate)}</td>
                    <td>{usd(r.headline.cost_usd)}</td>
                    <td>{when(r.created_at)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>
    </>
  );
}
