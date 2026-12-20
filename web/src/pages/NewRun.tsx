// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import { useEffect, useMemo, useState } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useNavigate, useSearchParams } from "react-router-dom";
import { api, ApiError, type Length, type LoadConfig, type LoadMode, type RunConfig, type WorkloadConfig } from "../api";
import { Card, ErrorBox, Field, NumberInput } from "../components/ui";
import { PricingFields } from "./Targets";

const DEFAULT: Omit<RunConfig, "target"> = {
  name: "",
  workload: { source: "synthetic", input_tokens: 512, output_tokens: 128, unique_prefix: true, turns: 1 },
  load: { mode: "concurrency", concurrency: 4, requests: 40, arrival: "poisson", sweep_on: "concurrency", levels: [1, 2, 4, 8, 16] },
  slo: {},
  pricing: null,
  timeout_s: 120,
  warmup_requests: 2,
  stall_threshold_ms: 250,
};

const MODES: { id: LoadMode; label: string; help: string }[] = [
  { id: "concurrency", label: "Concurrency", help: "N virtual users, each sending the next request as soon as the previous one finishes (closed loop)." },
  { id: "rate", label: "Request rate", help: "Requests arrive at a target rate regardless of responses (open loop). Shows queueing without coordinated omission." },
  { id: "burst", label: "Burst", help: "Groups of simultaneous requests at a fixed interval — tests cold queues and autoscaling." },
  { id: "sweep", label: "Sweep", help: "One stage per level. Finds the throughput/latency trade-off and the saturation point." },
  { id: "ramp", label: "Ramp", help: "Evenly spaced levels between two values." },
  { id: "trace", label: "Trace replay", help: "Replay arrivals (and token sizes) from a JSONL file: {\"at_ms\": 0, \"input_tokens\": 300, \"output_tokens\": 80}." },
];

function LengthInput({ value, onChange }: { value: Length | undefined; onChange: (l: Length) => void }) {
  const v: Length = value ?? 128;
  const kind = typeof v === "number" ? "fixed" : v.dist;
  const set = (k: string) => {
    const mean = typeof v === "number" ? v : "mean" in v ? v.mean : "value" in v ? v.value : (v.min + v.max) / 2;
    if (k === "fixed") onChange(Math.round(mean));
    else if (k === "uniform") onChange({ dist: "uniform", min: Math.round(mean / 2), max: Math.round(mean * 1.5) });
    else onChange({ dist: k as "normal" | "lognormal", mean, stddev: Math.round(mean / 4) });
  };
  return (
    <div className="row" style={{ flexWrap: "nowrap" }}>
      <select value={kind} onChange={(e) => set(e.target.value)} style={{ width: 110 }}>
        <option value="fixed">fixed</option>
        <option value="uniform">uniform</option>
        <option value="normal">normal</option>
        <option value="lognormal">lognormal</option>
      </select>
      {typeof v === "number" && <NumberInput value={v} min={1} step={1} onChange={(x) => onChange(x ?? 1)} />}
      {typeof v === "object" && v.dist === "uniform" && (
        <>
          <NumberInput value={v.min} min={1} step={1} onChange={(x) => onChange({ ...v, min: x ?? 1 })} placeholder="min" />
          <NumberInput value={v.max} min={1} step={1} onChange={(x) => onChange({ ...v, max: x ?? 1 })} placeholder="max" />
        </>
      )}
      {typeof v === "object" && (v.dist === "normal" || v.dist === "lognormal") && (
        <>
          <NumberInput value={v.mean} min={1} onChange={(x) => onChange({ ...v, mean: x ?? 1 })} placeholder="mean" />
          <NumberInput value={v.stddev} min={0} onChange={(x) => onChange({ ...v, stddev: x ?? 0 })} placeholder="σ" />
        </>
      )}
    </div>
  );
}

export default function NewRunPage() {
  const nav = useNavigate();
  const [params] = useSearchParams();
  const targets = useQuery({ queryKey: ["targets"], queryFn: api.targets });
  const [targetId, setTargetId] = useState<string>(params.get("target") ?? "");
  const [cfg, setCfg] = useState<Omit<RunConfig, "target">>(DEFAULT);
  const [levelsText, setLevelsText] = useState("1, 2, 4, 8, 16");
  const [yaml, setYaml] = useState("");
  const [importText, setImportText] = useState<string | null>(null);

  // Re-run: copy configuration from an existing run.
  const from = params.get("from");
  useEffect(() => {
    if (!from) return;
    api.run(from).then((r) => {
      const { target: _target, ...rest } = r.config;
      setCfg({ ...DEFAULT, ...rest, name: `${r.config.name ?? "run"} (again)` });
      if (r.target_id) setTargetId(r.target_id);
      if (rest.load.levels?.length) setLevelsText(rest.load.levels.join(", "));
    });
  }, [from]);

  useEffect(() => {
    if (!targetId && targets.data?.length) setTargetId(targets.data[0].id);
  }, [targets.data, targetId]);

  const target = targets.data?.find((t) => t.id === targetId);
  const setW = (p: Partial<WorkloadConfig>) => setCfg((c) => ({ ...c, workload: { ...c.workload, ...p } }));
  const setL = (p: Partial<LoadConfig>) => setCfg((c) => ({ ...c, load: { ...c.load, ...p } }));
  const w = cfg.workload!;
  const l = cfg.load;

  const full: RunConfig | null = useMemo(() => {
    if (!target) return null;
    const levels = levelsText.split(/[,\s]+/).map(Number).filter((x) => Number.isFinite(x) && x > 0);
    const load: LoadConfig = { ...l, levels: l.mode === "sweep" ? levels : [] };
    return { ...cfg, name: cfg.name || null, load, pricing: cfg.pricing ?? target.pricing ?? null, target: target.target };
  }, [cfg, target, levelsText, l]);

  useEffect(() => {
    if (!full) return;
    const h = setTimeout(() => api.toYaml(full).then(setYaml, (e) => setYaml(`# ${e.message}`)), 250);
    return () => clearTimeout(h);
  }, [full]);

  const start = useMutation({
    mutationFn: async () => {
      try {
        return await api.createRun({ target_id: targetId, config: full! });
      } catch (e) {
        // 409: another run is active. Running both skews both, so ask first.
        if (e instanceof ApiError && e.status === 409 && confirm(`${e.message}\n\nStart anyway?`)) {
          return api.createRun({ target_id: targetId, config: full!, force: true });
        }
        throw e;
      }
    },
    onSuccess: (r) => nav(`/runs/${r.id}`),
  });
  const importYaml = useMutation({
    mutationFn: (text: string) => api.fromYaml(text),
    onSuccess: (c) => {
      const { target: _t, ...rest } = c;
      setCfg({ ...DEFAULT, ...rest });
      if (rest.load.levels?.length) setLevelsText(rest.load.levels.join(", "));
      setImportText(null);
    },
  });

  const modeHelp = MODES.find((m) => m.id === l.mode)?.help;
  const stop = (
    <>
      <Field label={l.mode === "sweep" || l.mode === "ramp" ? "Requests per stage" : "Requests"} help="Stop after this many (and/or duration)">
        <NumberInput value={l.requests} min={1} step={1} onChange={(v) => setL({ requests: v })} />
      </Field>
      <Field label={l.mode === "sweep" || l.mode === "ramp" ? "Duration per stage (s)" : "Duration (s)"}>
        <NumberInput value={l.duration_s} min={1} onChange={(v) => setL({ duration_s: v })} />
      </Field>
    </>
  );

  if (targets.data && targets.data.length === 0) {
    return (
      <div className="empty">
        Add a target first. <a href="/targets">Go to Targets →</a>
      </div>
    );
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>New benchmark</h1>
          <div className="sub">Configure the load, then watch latency and throughput live.</div>
        </div>
        <div className="row">
          <button onClick={() => setImportText(importText === null ? "" : null)}>Import YAML</button>
          <button className="primary" disabled={!full || start.isPending} onClick={() => start.mutate()}>
            {start.isPending ? "Starting…" : "▶ Start benchmark"}
          </button>
        </div>
      </div>
      <ErrorBox error={start.error ?? importYaml.error} />
      {importText !== null && (
        <Card title="Import YAML config" actions={<button className="primary small" onClick={() => importYaml.mutate(importText)}>Apply</button>}>
          <textarea rows={10} value={importText} onChange={(e) => setImportText(e.target.value)} placeholder="Paste a bench.yaml (the target section is ignored; pick a saved target below)" />
        </Card>
      )}
      <div className="split">
        <div>
          <Card title="Target">
            <div className="fields">
              <Field label="Saved target">
                <select value={targetId} onChange={(e) => setTargetId(e.target.value)}>
                  {targets.data?.map((t) => (
                    <option key={t.id} value={t.id}>
                      {t.name}
                    </option>
                  ))}
                </select>
              </Field>
              <Field label="Run name">
                <input value={cfg.name ?? ""} onChange={(e) => setCfg({ ...cfg, name: e.target.value })} placeholder="optional" />
              </Field>
            </div>
            {target && (
              <div className="muted" style={{ marginTop: 8, fontSize: 12 }}>
                {target.target.protocol} · {target.target.model || "–"} · {target.target.url} · {target.target.stream === false ? "non-streaming" : "streaming"}
                {!target.has_secret && !target.target.api_key_env && " · no API key"}
              </div>
            )}
          </Card>

          <Card title="Workload" help="What each request looks like">
            <div className="fields">
              <Field label="Prompts">
                <select value={w.source} onChange={(e) => setW({ source: e.target.value as WorkloadConfig["source"] })}>
                  <option value="synthetic">Synthetic (exact token count)</option>
                  <option value="fixed">Fixed prompt</option>
                  <option value="dataset">Dataset file (JSONL)</option>
                </select>
              </Field>
              {w.source === "synthetic" && (
                <Field label="Input tokens" help="o200k tokens">
                  <LengthInput value={w.input_tokens} onChange={(v) => setW({ input_tokens: v })} />
                </Field>
              )}
              <Field label="Max output tokens" help="Use ignore_eos (vLLM) for exact lengths">
                <LengthInput value={w.output_tokens} onChange={(v) => setW({ output_tokens: v })} />
              </Field>
              <Field label="Turns per conversation" help=">1 = multi-turn with growing context">
                <NumberInput value={w.turns} min={1} step={1} onChange={(v) => setW({ turns: v ?? 1 })} />
              </Field>
              <Field label="Temperature">
                <NumberInput value={w.temperature} min={0} step={0.1} onChange={(v) => setW({ temperature: v })} placeholder="server default" />
              </Field>
              {w.source === "fixed" && (
                <Field label="Prompt" wide>
                  <textarea rows={4} value={w.prompt ?? ""} onChange={(e) => setW({ prompt: e.target.value })} />
                </Field>
              )}
              {w.source === "dataset" && (
                <Field label="Dataset path (on the server)" wide help="Lines with prompt, messages, or ShareGPT conversations">
                  <input value={w.dataset_path ?? ""} onChange={(e) => setW({ dataset_path: e.target.value })} placeholder="C:\data\sharegpt.jsonl" />
                </Field>
              )}
              <Field label="System prompt" wide>
                <input value={w.system_prompt ?? ""} onChange={(e) => setW({ system_prompt: e.target.value })} placeholder="optional" />
              </Field>
              <div className="field wide">
                <label className="check">
                  <input type="checkbox" checked={w.unique_prefix ?? true} onChange={(e) => setW({ unique_prefix: e.target.checked })} />
                  Unique prefix per request (defeats prefix caching; untick to measure cache benefits)
                </label>
              </div>
            </div>
          </Card>

          <Card title="Load shape">
            <div className="seg" role="tablist" style={{ marginBottom: 8 }}>
              {MODES.map((m) => (
                <button key={m.id} className={l.mode === m.id ? "active" : ""} onClick={() => setL({ mode: m.id })}>
                  {m.label}
                </button>
              ))}
            </div>
            <p className="muted" style={{ margin: "4px 0 12px", fontSize: 13 }}>
              {modeHelp}
            </p>
            <div className="fields">
              {l.mode === "concurrency" && (
                <Field label="Concurrent users">
                  <NumberInput value={l.concurrency} min={1} step={1} onChange={(v) => setL({ concurrency: v })} />
                </Field>
              )}
              {l.mode === "rate" && (
                <Field label="Requests per second">
                  <NumberInput value={l.rps} min={0.01} onChange={(v) => setL({ rps: v })} />
                </Field>
              )}
              {l.mode === "burst" && (
                <>
                  <Field label="Burst size">
                    <NumberInput value={l.burst_size} min={1} step={1} onChange={(v) => setL({ burst_size: v })} />
                  </Field>
                  <Field label="Interval (s)">
                    <NumberInput value={l.burst_interval_s} min={0} onChange={(v) => setL({ burst_interval_s: v })} />
                  </Field>
                </>
              )}
              {(l.mode === "sweep" || l.mode === "ramp") && (
                <Field label="Sweep over">
                  <select value={l.sweep_on} onChange={(e) => setL({ sweep_on: e.target.value as LoadConfig["sweep_on"] })}>
                    <option value="concurrency">Concurrency</option>
                    <option value="rate">Request rate</option>
                  </select>
                </Field>
              )}
              {l.mode === "sweep" && (
                <Field label="Levels" help="Comma separated">
                  <input value={levelsText} onChange={(e) => setLevelsText(e.target.value)} />
                </Field>
              )}
              {l.mode === "ramp" && (
                <>
                  <Field label="From">
                    <NumberInput value={l.ramp_from} min={0} onChange={(v) => setL({ ramp_from: v })} />
                  </Field>
                  <Field label="To">
                    <NumberInput value={l.ramp_to} min={0} onChange={(v) => setL({ ramp_to: v })} />
                  </Field>
                  <Field label="Steps">
                    <NumberInput value={l.ramp_steps} min={2} step={1} onChange={(v) => setL({ ramp_steps: v })} />
                  </Field>
                </>
              )}
              {l.mode === "trace" && (
                <Field label="Trace path (on the server)" wide>
                  <input value={l.trace_path ?? ""} onChange={(e) => setL({ trace_path: e.target.value })} />
                </Field>
              )}
              {(l.mode === "rate" || l.mode === "trace" || (l.mode === "sweep" && l.sweep_on === "rate") || (l.mode === "ramp" && l.sweep_on === "rate")) && (
                <>
                  {l.mode !== "trace" && (
                    <Field label="Arrivals">
                      <select value={l.arrival} onChange={(e) => setL({ arrival: e.target.value as LoadConfig["arrival"] })}>
                        <option value="poisson">Poisson (realistic)</option>
                        <option value="constant">Constant spacing</option>
                      </select>
                    </Field>
                  )}
                  <Field label="Max in flight" help="Client-side cap; waiting shows as scheduling lag">
                    <NumberInput value={l.max_in_flight} min={1} step={1} onChange={(v) => setL({ max_in_flight: v })} placeholder="4096" />
                  </Field>
                </>
              )}
              {stop}
            </div>
          </Card>

          <div className="grid2">
            <Card title="SLOs → goodput" help="A request is 'good' if it succeeds and meets every threshold">
              <div className="fields">
                <Field label="TTFT ≤ (ms)">
                  <NumberInput value={cfg.slo?.ttft_ms} min={0} onChange={(v) => setCfg({ ...cfg, slo: { ...cfg.slo, ttft_ms: v } })} />
                </Field>
                <Field label="TPOT ≤ (ms)">
                  <NumberInput value={cfg.slo?.tpot_ms} min={0} onChange={(v) => setCfg({ ...cfg, slo: { ...cfg.slo, tpot_ms: v } })} />
                </Field>
                <Field label="E2E ≤ (ms)" help="Includes client queueing">
                  <NumberInput value={cfg.slo?.e2e_ms} min={0} onChange={(v) => setCfg({ ...cfg, slo: { ...cfg.slo, e2e_ms: v } })} />
                </Field>
                <Field label="Answer must contain">
                  <input
                    value={cfg.assertion?.contains ?? ""}
                    onChange={(e) => setCfg({ ...cfg, assertion: e.target.value ? { ...cfg.assertion, contains: e.target.value } : null })}
                    placeholder="optional"
                  />
                </Field>
              </div>
            </Card>
            <Card title="Execution">
              <div className="fields">
                <Field label="Warmup requests" help="Excluded from results">
                  <NumberInput value={cfg.warmup_requests} min={0} step={1} onChange={(v) => setCfg({ ...cfg, warmup_requests: v ?? 0 })} />
                </Field>
                <Field label="Timeout (s)">
                  <NumberInput value={cfg.timeout_s} min={1} onChange={(v) => setCfg({ ...cfg, timeout_s: v ?? 120 })} />
                </Field>
                <Field label="Stall threshold (ms)" help="ITL gap counted as a stall">
                  <NumberInput value={cfg.stall_threshold_ms} min={1} onChange={(v) => setCfg({ ...cfg, stall_threshold_ms: v ?? 250 })} />
                </Field>
                <Field label="Seed" help="Reproducible prompts & arrivals">
                  <NumberInput value={cfg.seed} min={0} step={1} onChange={(v) => setCfg({ ...cfg, seed: v })} placeholder="random" />
                </Field>
              </div>
            </Card>
          </div>

          <Card title="Cost" help="Defaults to the target's pricing">
            <div className="fields">
              <PricingFields value={cfg.pricing ?? target?.pricing ?? null} onChange={(p) => setCfg({ ...cfg, pricing: p })} />
            </div>
          </Card>
        </div>
        <div className="sticky">
          <Card
            title="bench.yaml"
            help="Run the same benchmark headless: photonllm run bench.yaml"
            actions={
              <button
                className="small"
                onClick={() => {
                  const a = document.createElement("a");
                  a.href = URL.createObjectURL(new Blob([yaml], { type: "application/yaml" }));
                  a.download = "bench.yaml";
                  a.click();
                }}
              >
                Download
              </button>
            }
          >
            <pre className="code">{yaml || "…"}</pre>
          </Card>
        </div>
      </div>
    </>
  );
}
