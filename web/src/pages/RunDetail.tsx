// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import { useEffect, useMemo, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import { api, type LiveTick, type RequestSample, type RunEvent, type RunRecord, type RunReport, type StageReport } from "../api";
import { Chart, histogramOption, lineOption, scatterOption, type Series } from "../components/Chart";
import { Card, ErrorBox, PercentileTable, Stat, StatusBadge } from "../components/ui";
import { duration, int, ms, num, pct, usd, when } from "../lib/format";
import { binDigits, cdf, histogram, itls, tpot, type Bin } from "../lib/stats";
import { useTokens } from "../lib/theme";

export default function RunDetailPage() {
  const { id = "" } = useParams();
  const qc = useQueryClient();
  const run = useQuery({ queryKey: ["run", id], queryFn: () => api.run(id) });
  const status = run.data?.status;

  return (
    <>
      <ErrorBox error={run.error} />
      {run.data && <Header run={run.data} />}
      {status === "running" && <LiveView id={id} onClosed={() => { qc.invalidateQueries({ queryKey: ["run", id] }); qc.invalidateQueries({ queryKey: ["runs"] }); }} />}
      {run.data && status !== "running" && run.data.error && <ErrorBox error={run.data.error} />}
      {run.data?.report && status !== "running" && <Results id={id} report={run.data.report} />}
    </>
  );
}

function Header({ run }: { run: RunRecord }) {
  const nav = useNavigate();
  const qc = useQueryClient();
  const cancel = useMutation({ mutationFn: () => api.cancelRun(run.id) });
  const del = useMutation({
    mutationFn: () => api.deleteRun(run.id),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ["runs"] });
      nav("/");
    },
  });
  const t = run.config.target;
  const r = run.report;
  return (
    <>
    <nav className="crumbs" aria-label="Breadcrumb">
      <Link to="/">Runs</Link> <span aria-hidden>›</span> <span>{run.name || run.id.slice(0, 8)}</span>
    </nav>
    <div className="page-head">
      <div>
        <div className="row">
          <h1>{run.name || `Run ${run.id.slice(0, 8)}`}</h1>
          <StatusBadge status={run.status} />
        </div>
        <div className="sub">
          {t.protocol} · <b>{t.model || "–"}</b> · {t.url} · {run.config.load.mode} · started {when(run.created_at)}
          {r && ` · ${duration(r.overall.throughput.duration_s)}`}
        </div>
      </div>
      <div className="row">
        {run.status === "running" ? (
          <button className="danger" onClick={() => cancel.mutate()} disabled={cancel.isPending}>
            ■ Cancel
          </button>
        ) : (
          <>
            {r && (
              <>
                <a className="btn small" href={api.exportUrl(run.id, "md")}>Markdown</a>
                <a className="btn small" href={api.exportUrl(run.id, "csv")}>CSV</a>
                <a className="btn small" href={api.exportUrl(run.id, "json")}>JSON</a>
              </>
            )}
            <Link className="btn small" to={`/new?from=${run.id}`}>
              ↻ Run again
            </Link>
            <button className="small danger ghost" onClick={() => confirm("Delete this run and its samples?") && del.mutate()}>
              Delete
            </button>
          </>
        )}
      </div>
    </div>
    </>
  );
}

// ---- live --------------------------------------------------------------

function LiveView({ id, onClosed }: { id: string; onClosed: () => void }) {
  const t = useTokens();
  const [ticks, setTicks] = useState<LiveTick[]>([]);
  const [stages, setStages] = useState<{ index: number; label: string }[]>([]);
  const [current, setCurrent] = useState<number | null>(null);
  const [done, setDone] = useState<StageReport[]>([]);

  useEffect(() => {
    const ws = new WebSocket(api.liveUrl(id));
    ws.onmessage = (m) => {
      const ev = JSON.parse(m.data) as RunEvent;
      switch (ev.type) {
        case "started":
          setStages(ev.stages);
          break;
        case "stage_started":
          setCurrent(ev.index);
          break;
        case "tick":
          setTicks((x) => (x.length && x[x.length - 1].t_s >= ev.t_s ? x : [...x, ev]));
          break;
        case "stage_finished":
          setDone((d) => [...d, ev.report]);
          break;
        case "closed":
          onClosed();
          break;
      }
    };
    ws.onerror = () => setTimeout(onClosed, 500);
    return () => ws.close();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id]);

  const last = ticks[ticks.length - 1];
  const series = (f: (x: LiveTick) => number | null | undefined) => ticks.map((x) => [x.t_s, f(x) ?? null] as [number, number | null]);
  const progress = stages.length ? (done.length / stages.length) * 100 : 0;

  return (
    <>
      <div className="stats">
        <Stat label="Elapsed" value={last ? duration(last.t_s) : "…"} sub={current !== null && stages[current] ? `stage ${stages[current].label}` : undefined} />
        <Stat label="In flight" value={int(last?.in_flight)} />
        <Stat label="Completed" value={int(last?.completed)} sub={last ? `${last.errors} errors` : undefined} />
        <Stat label="Output tok/s" value={num(last?.output_tps, 0)} sub="last 5 s" />
        <Stat label="TTFT p50" value={ms(last?.ttft_p50_ms)} sub={`p95 ${ms(last?.ttft_p95_ms)}`} />
        <Stat label="ITL p50" value={ms(last?.itl_p50_ms)} sub={`TPOT ${ms(last?.tpot_p50_ms)}`} />
      </div>
      {stages.length > 1 && (
        <Card title={`Stages ${done.length}/${stages.length}`}>
          <div className="progress" aria-label="stage progress">
            <div style={{ width: `${progress}%` }} />
          </div>
          {done.length > 0 && <StageTable stages={done} />}
        </Card>
      )}
      <div className="grid2">
        <Card title="Output throughput" help="Output tokens per second over a rolling 5 s window">
          <Chart label="output tokens per second over time" option={lineOption(t, [{ name: "output tok/s", data: series((x) => x.output_tps) }], { xName: "seconds", yFmt: (v) => num(v, 0) })} />
        </Card>
        <Card title="Time to first token">
          <Chart
            label="TTFT p50 and p95 over time"
            option={lineOption(t, [{ name: "p50", data: series((x) => x.ttft_p50_ms) }, { name: "p95", data: series((x) => x.ttft_p95_ms), slot: 1 }], { xName: "seconds", yFmt: ms })}
          />
        </Card>
        <Card title="Inter-token latency & TPOT">
          <Chart
            label="ITL p50 and TPOT p50 over time"
            option={lineOption(t, [{ name: "ITL p50", data: series((x) => x.itl_p50_ms) }, { name: "TPOT p50", data: series((x) => x.tpot_p50_ms), slot: 1 }], { xName: "seconds", yFmt: ms })}
          />
        </Card>
        <Card title="Requests in flight">
          <Chart label="requests in flight over time" option={lineOption(t, [{ name: "in flight", data: series((x) => x.in_flight) }], { xName: "seconds", yFmt: (v) => num(v, 0) })} />
        </Card>
      </div>
    </>
  );
}

// ---- results -----------------------------------------------------------

type Tab = "overview" | "distributions" | "timeline" | "sweep" | "requests" | "errors" | "config";

function Results({ id, report }: { id: string; report: RunReport }) {
  const samplesQ = useQuery({ queryKey: ["samples", id], queryFn: () => api.samples(id) });
  const multi = report.stages.length > 1;
  const [params, setParams] = useSearchParams();
  const tab = (params.get("tab") as Tab | null) ?? (multi ? "sweep" : "overview");
  const setTab = (t: Tab) => setParams((p) => { p.set("tab", t); return p; }, { replace: true });
  const [stage, setStage] = useState<number | "all">("all");
  const sr: StageReport = stage === "all" ? report.overall : report.stages.find((s) => s.meta.index === stage) ?? report.overall;
  const samples = useMemo(
    () => (samplesQ.data ?? []).filter((s) => !s.warmup && (stage === "all" || s.stage === stage)),
    [samplesQ.data, stage],
  );
  const tabs: [Tab, string][] = [
    ["overview", "Overview"],
    ...(multi ? ([["sweep", "Sweep"]] as [Tab, string][]) : []),
    ["distributions", "Distributions"],
    ["timeline", "Timeline"],
    ["requests", "Requests"],
    ["errors", `Errors${report.overall.throughput.failures ? ` (${report.overall.throughput.failures})` : ""}`],
    ["config", "Config"],
  ];
  return (
    <>
      <div className="tabs" role="tablist">
        {tabs.map(([k, label]) => (
          <button key={k} role="tab" aria-selected={tab === k} className={tab === k ? "active" : ""} onClick={() => setTab(k)}>
            {label}
          </button>
        ))}
      </div>
      {multi && tab !== "sweep" && tab !== "config" && (
        <div className="row" style={{ marginBottom: 16 }}>
          <span className="muted">Stage</span>
          <div className="seg">
            <button className={stage === "all" ? "active" : ""} onClick={() => setStage("all")}>
              all
            </button>
            {report.stages.map((s) => (
              <button key={s.meta.index} className={stage === s.meta.index ? "active" : ""} onClick={() => setStage(s.meta.index)}>
                {s.meta.label}
              </button>
            ))}
          </div>
        </div>
      )}
      {tab === "overview" && <Overview r={sr} />}
      {tab === "sweep" && <Sweep report={report} />}
      {tab === "distributions" && <Distributions samples={samples} loading={samplesQ.isLoading} />}
      {tab === "timeline" && <Timeline samples={samples} />}
      {tab === "requests" && <Requests samples={samples} />}
      {tab === "errors" && <Errors r={sr} samples={samples} />}
      {tab === "config" && <ConfigView report={report} />}
    </>
  );
}

function Overview({ r }: { r: StageReport }) {
  const l = r.latency;
  const th = r.throughput;
  return (
    <>
      <div className="stats">
        <Stat label="TTFT p50" value={ms(l.ttft_ms?.p50)} sub={`p99 ${ms(l.ttft_ms?.p99)}`} title="Time to first token" />
        <Stat label="TPOT p50" value={ms(l.tpot_ms?.p50)} sub={`p99 ${ms(l.tpot_ms?.p99)}`} title="Time per output token" />
        <Stat label="ITL p99" value={ms(l.itl_ms?.p99)} sub={`p50 ${ms(l.itl_ms?.p50)}`} title="Inter-token latency" />
        <Stat label="E2E p50" value={ms(l.e2e_ms?.p50)} sub={`p99 ${ms(l.e2e_ms?.p99)}`} />
        <Stat label="Output tok/s" value={num(th.output_tps, 0)} sub={`${num(th.total_tps, 0)} total tok/s`} />
        <Stat label="Requests/s" value={num(th.rps, 2)} sub={`${int(th.requests)} requests`} />
        <Stat label="Error rate" value={pct(r.errors.error_rate)} sub={`${th.failures} failed`} />
        {r.goodput && <Stat label="Goodput" value={`${num(r.goodput.goodput_rps, 2)}/s`} sub={`${pct(r.goodput.attainment)} met SLO`} />}
        {r.cost && <Stat label="Cost" value={usd(r.cost.total_usd)} sub={`${usd(r.cost.per_mtok_usd)}/1M tok · ${usd(r.cost.usd_per_hour)}/h`} />}
      </div>
      <Card title="Latency percentiles" help="Successful requests only">
        <PercentileTable r={r} />
      </Card>
      <div className="grid2">
        <Card title="Throughput & tokens">
          <dl className="kv">
            <dt>Wall time</dt>
            <dd>{duration(th.duration_s)}</dd>
            <dt>Requests</dt>
            <dd>
              {int(th.successes)} ok / {int(th.failures)} failed
            </dd>
            <dt>Request rate</dt>
            <dd>
              {num(th.rps, 2)}/s ({num(th.success_rps, 2)}/s successful)
            </dd>
            <dt>Output tokens/s</dt>
            <dd>{num(th.output_tps, 1)}</dd>
            <dt>Input tokens/s</dt>
            <dd>{num(th.input_tps, 1)}</dd>
            <dt>Mean concurrency</dt>
            <dd>{num(th.mean_concurrency, 2)} (Little's law)</dd>
            <dt>Tokens</dt>
            <dd>
              {int(th.total_input_tokens)} in · {int(th.total_output_tokens)} out · {int(th.total_cached_input_tokens)} cached · {int(th.total_reasoning_tokens)} reasoning
            </dd>
          </dl>
        </Card>
        <Card title="Streaming behaviour">
          <dl className="kv">
            <dt>Stalls</dt>
            <dd>
              {int(r.stream.stalls)} gaps &gt; {r.stream.stall_threshold_ms} ms in {int(r.stream.requests_with_stalls)} requests
            </dd>
            <dt>Tokens per chunk</dt>
            <dd>
              {num(r.stream.tokens_per_chunk?.mean, 2)} mean (p99 {num(r.stream.tokens_per_chunk?.p99, 1)})
            </dd>
            <dt>Chunks per request</dt>
            <dd>{num(r.stream.chunks_per_request?.p50, 0)} median</dd>
            <dt>Tool calls</dt>
            <dd>{int(r.stream.tool_calls)}</dd>
            <dt>HTTP</dt>
            <dd>
              {Object.entries(r.stream.http_versions ?? {})
                .map(([v, n]) => `${v} × ${n.toLocaleString()}`)
                .join(" · ") || "–"}
            </dd>
            <dt>Estimated tokens</dt>
            <dd>{r.stream.estimated_token_requests ? `${r.stream.estimated_token_requests} requests (server sent no usage; counted with o200k)` : "none — server-reported usage"}</dd>
          </dl>
        </Card>
        {r.cost && (
          <Card title="Cost breakdown">
            <dl className="kv">
              <dt>Total</dt>
              <dd>{usd(r.cost.total_usd)}</dd>
              <dt>Per request</dt>
              <dd>
                {usd(r.cost.per_request_usd)} (per success {usd(r.cost.per_success_usd)}
                {r.cost.per_good_request_usd != null && `, per good ${usd(r.cost.per_good_request_usd)}`})
              </dd>
              <dt>Per 1M tokens</dt>
              <dd>
                {usd(r.cost.per_mtok_usd)} blended · {usd(r.cost.per_mtok_output_usd)} per 1M output
              </dd>
              <dt>Projected</dt>
              <dd>{usd(r.cost.usd_per_hour)} / hour at this rate</dd>
              <dt>Input / cached / output</dt>
              <dd>
                {usd(r.cost.breakdown.input_usd)} / {usd(r.cost.breakdown.cached_input_usd)} / {usd(r.cost.breakdown.output_usd + r.cost.breakdown.reasoning_usd)}
              </dd>
              <dt>Cache savings</dt>
              <dd>{usd(r.cost.breakdown.cache_savings_usd)}</dd>
            </dl>
          </Card>
        )}
      </div>
    </>
  );
}

function StageTable({ stages, best }: { stages: StageReport[]; best?: number }) {
  return (
    <div className="table-wrap" style={{ marginTop: 12 }}>
      <table className="data">
        <thead>
          <tr>
            <th>stage</th>
            <th>requests</th>
            <th>req/s</th>
            <th>output tok/s</th>
            <th>TTFT p50</th>
            <th>TTFT p99</th>
            <th>TPOT p50</th>
            <th>ITL p99</th>
            <th>E2E p50</th>
            <th>goodput</th>
            <th>errors</th>
          </tr>
        </thead>
        <tbody>
          {stages.map((s) => (
            <tr key={s.meta.index}>
              <td className={best === s.meta.index ? "best" : ""}>{s.meta.label}</td>
              <td>{int(s.throughput.requests)}</td>
              <td>{num(s.throughput.rps, 2)}</td>
              <td>{num(s.throughput.output_tps, 0)}</td>
              <td>{ms(s.latency.ttft_ms?.p50)}</td>
              <td>{ms(s.latency.ttft_ms?.p99)}</td>
              <td>{ms(s.latency.tpot_ms?.p50)}</td>
              <td>{ms(s.latency.itl_ms?.p99)}</td>
              <td>{ms(s.latency.e2e_ms?.p50)}</td>
              <td>{s.goodput ? `${num(s.goodput.goodput_rps, 2)}/s` : "–"}</td>
              <td>{pct(s.errors.error_rate)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Sweep({ report }: { report: RunReport }) {
  const t = useTokens();
  const st = report.stages;
  const byConc = st.every((s) => s.meta.concurrency != null);
  const level = (s: StageReport, i: number) => s.meta.concurrency ?? s.meta.target_rps ?? i + 1;
  const xName = byConc ? "concurrency" : "target req/s";
  const pts = (f: (s: StageReport) => number | null | undefined): [number, number | null][] => st.map((s, i) => [level(s, i), f(s) ?? null]);
  const sw = report.sweep;
  const label = (i?: number | null) => st.find((s) => s.meta.index === i)?.meta.label ?? "–";
  const hasGoodput = st.some((s) => s.goodput);
  const curve: Series[] = [{ name: "E2E p50", data: st.map((s) => [s.throughput.output_tps, s.latency.e2e_ms?.p50 ?? null]) }];
  return (
    <>
      {sw && (
        <div className="stats">
          <Stat label="Max throughput at" value={label(sw.max_throughput_stage)} sub={`${num(st.find((s) => s.meta.index === sw.max_throughput_stage)?.throughput.output_tps, 0)} tok/s`} />
          {sw.max_goodput_stage != null && <Stat label="Max goodput at" value={label(sw.max_goodput_stage)} sub={`${num(st.find((s) => s.meta.index === sw.max_goodput_stage)?.goodput?.goodput_rps, 2)} good req/s`} />}
          <Stat label="Saturation" value={sw.saturation_stage != null ? label(sw.saturation_stage) : "not reached"} sub="where throughput flattens and latency climbs" />
        </div>
      )}
      <Card title="Per-stage results">
        <StageTable stages={st} best={sw?.max_goodput_stage ?? sw?.max_throughput_stage} />
      </Card>
      <div className="grid2">
        <Card title="Throughput vs load">
          <Chart label={`output tokens per second by ${xName}`} option={lineOption(t, [{ name: "output tok/s", data: pts((s) => s.throughput.output_tps) }], { xName, yFmt: (v) => num(v, 0), markers: true })} />
        </Card>
        <Card title="TTFT vs load">
          <Chart
            label={`TTFT p50 and p99 by ${xName}`}
            option={lineOption(t, [{ name: "p50", data: pts((s) => s.latency.ttft_ms?.p50) }, { name: "p99", data: pts((s) => s.latency.ttft_ms?.p99), slot: 1 }], { xName, yFmt: ms, markers: true })}
          />
        </Card>
        <Card title="TPOT vs load">
          <Chart
            label={`TPOT p50 and p99 by ${xName}`}
            option={lineOption(t, [{ name: "p50", data: pts((s) => s.latency.tpot_ms?.p50) }, { name: "p99", data: pts((s) => s.latency.tpot_ms?.p99), slot: 1 }], { xName, yFmt: ms, markers: true })}
          />
        </Card>
        <Card title="Latency–throughput curve" help="Each point is a stage. Up-and-left of the knee is where you want to operate.">
          <Chart label="median E2E latency against output throughput" option={lineOption(t, curve, { xName: "output tok/s", yFmt: ms, xFmt: (v) => num(v, 0), markers: true })} />
        </Card>
        {hasGoodput && (
          <Card title="Goodput vs load" help="Requests per second that met every SLO">
            <Chart label={`goodput by ${xName}`} option={lineOption(t, [{ name: "goodput req/s", data: pts((s) => s.goodput?.goodput_rps) }], { xName, yFmt: (v) => num(v, 2), markers: true })} />
          </Card>
        )}
        {st.some((s) => s.cost) && (
          <Card title="Cost per 1M output tokens vs load">
            <Chart label={`cost per million output tokens by ${xName}`} option={lineOption(t, [{ name: "$ / 1M output", data: pts((s) => s.cost?.per_mtok_output_usd) }], { xName, yFmt: usd, markers: true })} />
          </Card>
        )}
      </div>
    </>
  );
}

function Distributions({ samples, loading }: { samples: RequestSample[]; loading: boolean }) {
  const t = useTokens();
  const ok = samples.filter((s) => !s.error);
  const d = useMemo(
    () => ({
      ttft: ok.map((s) => s.ttft_ms).filter((x): x is number => x != null),
      tpot: ok.map(tpot).filter((x): x is number => x != null),
      itl: ok.flatMap(itls),
      e2e: ok.map((s) => s.e2e_ms),
      out: ok.map((s) => s.output_tokens),
    }),
    [ok],
  );
  if (loading) return <div className="empty">Loading samples…</div>;
  if (!ok.length) return <div className="empty">No successful requests in this selection.</div>;
  // Labels precise enough to distinguish bins, even for tightly clustered data.
  const msBins = (bins: Bin[]) => {
    const dg = binDigits(bins);
    return (v: number) => (v >= 1000 && dg <= 1 ? ms(v) : `${v.toFixed(dg)} ms`);
  };
  const h = (values: number[], maxBins = 40) => {
    const bins = histogram(values, maxBins);
    return { bins, fmt: msBins(bins) };
  };
  const H = { ttft: h(d.ttft), tpot: h(d.tpot), itl: h(d.itl, 50), e2e: h(d.e2e) };
  return (
    <div className="grid2">
      <Card title="TTFT distribution">
        <Chart label="histogram of time to first token" option={histogramOption(t, H.ttft.bins, { xName: "TTFT", fmt: H.ttft.fmt })} />
      </Card>
      <Card title="TPOT distribution">
        <Chart label="histogram of time per output token" option={histogramOption(t, H.tpot.bins, { xName: "TPOT", fmt: H.tpot.fmt })} />
      </Card>
      <Card title="Inter-token latency distribution" help="Every gap between stream chunks; a long right tail means stalls">
        <Chart label="histogram of inter-token latency" option={histogramOption(t, H.itl.bins, { xName: "ITL", fmt: H.itl.fmt })} />
      </Card>
      <Card title="E2E distribution">
        <Chart label="histogram of end to end latency" option={histogramOption(t, H.e2e.bins, { xName: "E2E", fmt: H.e2e.fmt })} />
      </Card>
      <Card title="Latency CDF" help="Share of requests at or below a latency">
        <Chart
          label="cumulative distribution of TTFT and E2E"
          option={lineOption(t, [{ name: "TTFT", data: cdf(d.ttft) }, { name: "E2E", data: cdf(d.e2e), slot: 1 }], { xName: "latency", xFmt: ms, yFmt: (v) => `${v.toFixed(0)}%` })}
        />
      </Card>
      <Card title="Output length distribution">
        <Chart label="histogram of output tokens" option={histogramOption(t, histogram(d.out, 40, true), { xName: "output tokens", fmt: (v) => v.toFixed(0) })} />
      </Card>
    </div>
  );
}

function Timeline({ samples }: { samples: RequestSample[] }) {
  const t = useTokens();
  const ok = samples.filter((s) => !s.error);
  const t0 = samples.length ? Math.min(...samples.map((s) => s.scheduled_ms)) : 0;
  const secs = (x: number) => (x - t0) / 1000;
  // Generation rate: spread each request's output tokens over its decode window
  // (first token → last byte) so 1 s buckets do not alias on completion times.
  const perSecond = useMemo(() => {
    const acc = new Map<number, number>();
    for (const s of ok) {
      const a = secs(s.sent_ms + (s.ttft_ms ?? s.e2e_ms));
      const b = secs(s.sent_ms + s.e2e_ms);
      if (b <= a) {
        acc.set(Math.floor(b), (acc.get(Math.floor(b)) ?? 0) + s.output_tokens);
        continue;
      }
      const rate = s.output_tokens / (b - a);
      for (let k = Math.floor(a); k < b; k++) {
        const overlap = Math.min(b, k + 1) - Math.max(a, k);
        if (overlap > 0) acc.set(k, (acc.get(k) ?? 0) + rate * overlap);
      }
    }
    const max = Math.max(0, ...acc.keys());
    return Array.from({ length: max + 1 }, (_, i) => [i, acc.get(i) ?? 0] as [number, number]);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [samples]);
  const inflight = useMemo(() => {
    const ev: [number, number][] = [];
    for (const s of samples) {
      ev.push([secs(s.sent_ms), 1], [secs(s.sent_ms + s.e2e_ms), -1]);
    }
    ev.sort((a, b) => a[0] - b[0]);
    let c = 0;
    return ev.map(([x, d]) => [x, (c += d)] as [number, number]);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [samples]);
  if (!samples.length) return <div className="empty">No samples.</div>;
  return (
    <div className="grid2">
      <Card title="TTFT per request" help="By send time; drifting upwards means queueing">
        <Chart label="TTFT of each request by send time" option={scatterOption(t, ok.filter((s) => s.ttft_ms != null).map((s) => [secs(s.sent_ms), s.ttft_ms!]), { xName: "sent at (s)", yName: "TTFT", xFmt: (v) => v.toFixed(0), yFmt: ms })} />
      </Card>
      <Card title="E2E per request">
        <Chart label="end to end latency of each request by send time" option={scatterOption(t, ok.map((s) => [secs(s.sent_ms), s.e2e_ms]), { xName: "sent at (s)", yName: "E2E", xFmt: (v) => v.toFixed(0), yFmt: ms })} />
      </Card>
      <Card title="Output tokens per second" help="Each request's tokens spread over its decode window">
        <Chart label="output tokens completed per second" option={lineOption(t, [{ name: "tok/s", data: perSecond }], { xName: "seconds", yFmt: (v) => num(v, 0) })} />
      </Card>
      <Card title="Concurrency (requests in flight)">
        <Chart label="requests in flight over time" option={lineOption(t, [{ name: "in flight", data: inflight }], { xName: "seconds", yFmt: (v) => v.toFixed(0), step: true })} />
      </Card>
      <Card title="TTFT vs prompt size" help="Prefill cost: slope ≈ time per input token">
        <Chart label="TTFT by input tokens" option={scatterOption(t, ok.filter((s) => s.ttft_ms != null).map((s) => [s.input_tokens, s.ttft_ms!]), { xName: "input tokens", yName: "TTFT", xFmt: (v) => v.toFixed(0), yFmt: ms })} />
      </Card>
      <Card title="E2E vs output length" help="Decode cost: slope ≈ TPOT">
        <Chart label="E2E by output tokens" option={scatterOption(t, ok.map((s) => [s.output_tokens, s.e2e_ms]), { xName: "output tokens", yName: "E2E", xFmt: (v) => v.toFixed(0), yFmt: ms })} />
      </Card>
    </div>
  );
}

function Requests({ samples }: { samples: RequestSample[] }) {
  const [errorsOnly, setErrorsOnly] = useState(false);
  const [sort, setSort] = useState<"seq" | "ttft" | "e2e">("seq");
  const rows = useMemo(() => {
    const r = samples.filter((s) => !errorsOnly || s.error);
    const key = (s: RequestSample) => (sort === "seq" ? s.seq : sort === "ttft" ? -(s.ttft_ms ?? -1) : -s.e2e_ms);
    return [...r].sort((a, b) => key(a) - key(b)).slice(0, 1000);
  }, [samples, errorsOnly, sort]);
  return (
    <Card
      title={`Requests (${samples.length.toLocaleString()})`}
      actions={
        <div className="row">
          <label className="check">
            <input type="checkbox" checked={errorsOnly} onChange={(e) => setErrorsOnly(e.target.checked)} /> errors only
          </label>
          <select value={sort} onChange={(e) => setSort(e.target.value as typeof sort)} style={{ width: "auto" }}>
            <option value="seq">order sent</option>
            <option value="ttft">slowest TTFT</option>
            <option value="e2e">slowest E2E</option>
          </select>
        </div>
      }
    >
      <div className="table-wrap" style={{ maxHeight: 600 }}>
        <table className="data">
          <thead>
            <tr>
              <th>#</th>
              <th>stage</th>
              <th>turn</th>
              <th>sent at</th>
              <th>sched lag</th>
              <th>TTFB</th>
              <th>TTFT</th>
              <th>TPOT</th>
              <th>E2E</th>
              <th>in</th>
              <th>out</th>
              <th>cached</th>
              <th>chunks</th>
              <th className="left">result</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((s) => (
              <tr key={s.seq}>
                <td>{s.seq}</td>
                <td>{s.stage}</td>
                <td>{s.turn}</td>
                <td>{(s.sent_ms / 1000).toFixed(2)} s</td>
                <td>{ms(Math.max(0, s.sent_ms - s.scheduled_ms))}</td>
                <td>{ms(s.ttfb_ms)}</td>
                <td>{ms(s.ttft_ms)}</td>
                <td>{ms(tpot(s))}</td>
                <td>{ms(s.e2e_ms)}</td>
                <td>{s.input_tokens}</td>
                <td>
                  {s.output_tokens}
                  {s.tokens_estimated ? "*" : ""}
                </td>
                <td>{s.cached_input_tokens || ""}</td>
                <td>{s.chunk_ms.length}</td>
                <td className="left" title={s.error_message ?? undefined}>
                  {s.error ? (
                    <span className="badge st-critical">
                      <span aria-hidden>✕</span> {s.error}
                      {s.status ? ` ${s.status}` : ""}
                    </span>
                  ) : (
                    <span className="badge st-good">
                      <span aria-hidden>✓</span> {s.status ?? "ok"}
                    </span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {samples.length > 1000 && <div className="muted" style={{ marginTop: 8 }}>Showing 1,000 rows — export CSV for all.</div>}
      <div className="muted" style={{ marginTop: 8, fontSize: 12 }}>* token count estimated client-side</div>
    </Card>
  );
}

function Errors({ r, samples }: { r: StageReport; samples: RequestSample[] }) {
  const failed = samples.filter((s) => s.error);
  if (!r.throughput.failures) return <div className="empty">No errors. ✓</div>;
  return (
    <div className="grid2">
      <Card title="By kind">
        <table className="data">
          <tbody>
            {Object.entries(r.errors.by_kind).map(([k, v]) => (
              <tr key={k}>
                <td>{k}</td>
                <td>{v}</td>
                <td>{pct(v / r.throughput.requests)}</td>
              </tr>
            ))}
          </tbody>
        </table>
        {Object.keys(r.errors.by_status).length > 0 && (
          <>
            <h3 style={{ margin: "16px 0 8px" }}>HTTP status</h3>
            <table className="data">
              <tbody>
                {Object.entries(r.errors.by_status).map(([k, v]) => (
                  <tr key={k}>
                    <td>{k}</td>
                    <td>{v}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </>
        )}
      </Card>
      <Card title="Messages">
        <div className="stack" style={{ gap: 8 }}>
          {(r.errors.examples.length ? r.errors.examples : failed.slice(0, 5).map((s) => s.error_message ?? s.error ?? "")).map((m, i) => (
            <pre key={i} className="code" style={{ whiteSpace: "pre-wrap" }}>
              {m}
            </pre>
          ))}
        </div>
      </Card>
    </div>
  );
}

function ConfigView({ report }: { report: RunReport }) {
  const yaml = useQuery({ queryKey: ["yaml", report.started_at], queryFn: () => api.toYaml(report.config) });
  return (
    <Card title="Configuration (secrets redacted)" help="Save as bench.yaml and run headless with: photonllm run bench.yaml">
      <pre className="code">{yaml.data ?? "…"}</pre>
      <div className="muted" style={{ marginTop: 8, fontSize: 12 }}>
        photonllm {report.photon_version} · {when(report.started_at)} → {when(report.finished_at)}
        {report.cancelled && " · cancelled"}
      </div>
    </Card>
  );
}
