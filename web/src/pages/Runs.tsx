// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import { useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import { api } from "../api";
import { ErrorBox, StatusBadge } from "../components/ui";
import { ago, ms, num, pct, usd, when } from "../lib/format";

export default function RunsPage() {
  const nav = useNavigate();
  const runs = useQuery({
    queryKey: ["runs"],
    queryFn: api.runs,
    refetchInterval: (q) => (q.state.data?.some((r) => r.status === "running") ? 2000 : false),
  });
  const [picked, setPicked] = useState<string[]>([]);
  const toggle = (id: string) => setPicked((p) => (p.includes(id) ? p.filter((x) => x !== id) : p.length >= 8 ? p : [...p, id]));

  const hasRuns = (runs.data?.length ?? 0) > 0;
  const done = runs.data?.filter((r) => r.status === "completed").length ?? 0;
  const requests = runs.data?.reduce((n, r) => n + (r.headline.requests ?? 0), 0) ?? 0;

  return (
    <>
      <section className="hero">
        <div className="eyebrow">
          <span aria-hidden>●</span> Runs locally · OpenAI, Anthropic, Gemini & any agent endpoint
        </div>
        <h1>Measure how fast your LLM API really responds</h1>
        <p className="sub">
          Time to first token, per-token speed, inter-token jitter, throughput under load, goodput against your SLOs and the cost of every
          request, measured from your own machine against your own endpoint.
        </p>
        <div className="row">
          <Link className="btn primary" to="/new">
            ▶ Start a benchmark
          </Link>
          <Link className="btn" to="/targets">
            Add a target
          </Link>
          <Link className="btn" to="/metrics">
            How it measures
          </Link>
        </div>
      </section>

      {!hasRuns && runs.data && (
        <div className="grid3" style={{ marginBottom: 32 }}>
          {[
            ["01", "Add a target", "Point photonllm at any chat or agent URL and paste a key. It goes to the OS keyring, never into reports."],
            ["02", "Pick a load shape", "Fixed concurrency, open-loop request rate, bursts, sweeps to find the saturation point, or replay a trace."],
            ["03", "Read the results", "Percentiles for TTFT, TPOT, ITL and E2E, throughput and goodput curves, and cost per request and per 1M tokens."],
          ].map(([n, t, d]) => (
            <div key={n} className="feature">
              <h3>
                <span className="num">{n}</span> {t}
              </h3>
              <p>{d}</p>
            </div>
          ))}
        </div>
      )}

      <div className="section-title">
        <div>
          <h2>Recent runs</h2>
          {hasRuns && (
            <div className="sub">
              {done} completed · {requests.toLocaleString()} requests measured · stored locally with every raw sample
            </div>
          )}
        </div>
        <div className="row">
          <button disabled={picked.length < 2} onClick={() => nav(`/compare?ids=${picked.join(",")}`)}>
            Compare selected {picked.length >= 2 ? `(${picked.length})` : ""}
          </button>
        </div>
      </div>
      <ErrorBox error={runs.error} />
      <div className="card">
        {runs.data && runs.data.length === 0 ? (
          <div className="empty">
            No runs yet. <Link to="/targets">Add a target</Link>, then <Link to="/new">start a benchmark</Link>.
            <div className="muted" style={{ marginTop: 8 }}>
              No API key handy? <code>photonllm mock</code> starts a fake LLM at <code>http://127.0.0.1:8089/v1</code>.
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
                    <td title={when(r.created_at)}>{ago(r.created_at)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>

      <div className="section-title">
        <h2>Explore</h2>
      </div>
      <div className="tiles">
        <Link className="tile" to="/targets">
          <span>
            Targets<small>APIs and agent endpoints you benchmark</small>
          </span>
        </Link>
        <Link className="tile" to="/compare">
          <span>
            Compare runs<small>Side-by-side latency, throughput and cost</small>
          </span>
        </Link>
        <Link className="tile" to="/metrics">
          <span>
            Metric guide<small>How TTFT, TPOT, ITL and goodput are measured</small>
          </span>
        </Link>
        <Link className="tile" to="/new">
          <span>
            Export to CI<small>Every run has a bench.yaml for the headless CLI</small>
          </span>
        </Link>
      </div>
    </>
  );
}
