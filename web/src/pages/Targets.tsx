// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "react-router-dom";
import { api, type Pricing, type Protocol, type TargetConfig, type TargetRecord, type TestResult } from "../api";
import { Card, ErrorBox, Field, NumberInput } from "../components/ui";
import { ms } from "../lib/format";
import { GENERIC_TEMPLATES, PRESETS } from "../lib/presets";

interface Draft {
  id?: string;
  name: string;
  target: TargetConfig;
  pricing: Pricing | null;
  apiKey: string;
  hasSecret: boolean;
  /** URL the stored key was saved for. */
  savedUrl?: string;
  headersText: string;
  extraText: string;
  genericText: string;
}

const EMPTY: Draft = {
  name: "",
  target: { protocol: "openai", url: "", model: "", stream: true, include_usage: true, proxy: "auto", http_version: "http1" },
  pricing: null,
  apiKey: "",
  hasSecret: false,
  headersText: "",
  extraText: "",
  genericText: JSON.stringify(GENERIC_TEMPLATES["OpenAI-style SSE stream"], null, 2),
};

function fromRecord(r: TargetRecord): Draft {
  return {
    id: r.id,
    name: r.name,
    target: { ...r.target, proxy: r.target.proxy ?? "auto" },
    pricing: r.pricing ?? null,
    apiKey: "",
    hasSecret: r.has_secret,
    savedUrl: r.target.url,
    headersText: r.target.headers && Object.keys(r.target.headers).length ? JSON.stringify(r.target.headers, null, 2) : "",
    extraText: r.target.extra_body ? JSON.stringify(r.target.extra_body, null, 2) : "",
    genericText: JSON.stringify(r.target.generic ?? GENERIC_TEMPLATES["OpenAI-style SSE stream"], null, 2),
  };
}

/** scheme://host:port — a stored key is only ever sent to the origin it was saved for. */
function origin(url: string): string {
  const m = url.trim().toLowerCase().match(/^([a-z][a-z0-9+.-]*):\/\/([^/?#]*)/);
  return m ? `${m[1]}://${m[2]}` : url.trim().toLowerCase();
}

function parseJson(label: string, text: string): unknown {
  if (!text.trim()) return undefined;
  try {
    return JSON.parse(text);
  } catch (e) {
    throw new Error(`${label}: invalid JSON (${(e as Error).message})`);
  }
}

function build(d: Draft): TargetConfig {
  const t: TargetConfig = { ...d.target };
  t.headers = (parseJson("Headers", d.headersText) as Record<string, string>) ?? {};
  t.extra_body = parseJson("Extra body", d.extraText) ?? null;
  t.generic = t.protocol === "generic" ? (parseJson("Generic spec", d.genericText) as TargetConfig["generic"]) : null;
  return t;
}

export default function TargetsPage() {
  const qc = useQueryClient();
  const targets = useQuery({ queryKey: ["targets"], queryFn: api.targets });
  const [d, setD] = useState<Draft>(EMPTY);
  const [formError, setFormError] = useState<string | null>(null);
  const [test, setTest] = useState<TestResult | null>(null);
  const set = (p: Partial<Draft>) => setD((x) => ({ ...x, ...p }));
  const setT = (p: Partial<TargetConfig>) => setD((x) => ({ ...x, target: { ...x.target, ...p } }));

  const save = useMutation({
    mutationFn: async () => {
      const body = { name: d.name || d.target.model || "target", target: build(d), pricing: d.pricing, api_key: d.apiKey || undefined };
      return d.id ? api.updateTarget(d.id, body) : api.createTarget(body);
    },
    onSuccess: (r) => {
      qc.invalidateQueries({ queryKey: ["targets"] });
      setD(fromRecord(r));
    },
  });
  const del = useMutation({
    mutationFn: (id: string) => api.deleteTarget(id),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ["targets"] });
      setD(EMPTY);
      setTest(null);
    },
  });
  const tester = useMutation({
    mutationFn: () => api.testTarget({ target: build(d), target_id: d.id, api_key: d.apiKey || undefined }),
    onMutate: () => setTest(null),
    onSuccess: setTest,
  });

  const guard = (f: () => void) => () => {
    try {
      setFormError(null);
      f();
    } catch (e) {
      setFormError((e as Error).message);
    }
  };

  const applyPreset = (name: string) => {
    const p = PRESETS.find((x) => x.name === name);
    if (!p) return;
    setD((x) => ({
      ...x,
      name: x.name || p.name,
      target: { ...x.target, protocol: p.protocol, url: p.url, api_key_env: p.local ? null : (x.target.api_key_env ?? null) },
    }));
  };

  return (
    <>
      <div className="page-head">
        <div>
          <h1>Targets</h1>
          <div className="sub">An LLM API or agent endpoint to benchmark. API keys go to your OS keyring, never to the database or reports.</div>
        </div>
      </div>
      <div className="split">
        <div>
          <Card
            title={d.id ? `Edit “${d.name}”` : "New target"}
            actions={
              d.id ? (
                <button className="small ghost" onClick={() => { setD(EMPTY); setTest(null); }}>
                  + New
                </button>
              ) : null
            }
          >
            <div className="fields">
              <Field label="Start from preset" wide>
                <select value="" onChange={(e) => applyPreset(e.target.value)}>
                  <option value="">Choose a provider…</option>
                  {PRESETS.map((p) => (
                    <option key={p.name}>{p.name}</option>
                  ))}
                </select>
              </Field>
              <Field label="Name">
                <input value={d.name} onChange={(e) => set({ name: e.target.value })} placeholder="e.g. vLLM on A100" />
              </Field>
              <Field label="Protocol">
                <select value={d.target.protocol} onChange={(e) => setT({ protocol: e.target.value as Protocol })}>
                  <option value="openai">OpenAI-compatible</option>
                  <option value="anthropic">Anthropic Messages</option>
                  <option value="gemini">Google Gemini</option>
                  <option value="generic">Generic HTTP / agent</option>
                </select>
              </Field>
              <Field label="Model" help={d.target.protocol === "generic" ? "Optional; available as {{model}}" : "Exactly as the API expects it"}>
                <input value={d.target.model} onChange={(e) => setT({ model: e.target.value })} placeholder="model id" />
              </Field>
              <Field
                label="URL"
                wide
                help={
                  d.hasSecret && d.savedUrl && origin(d.savedUrl) !== origin(d.target.url) && !d.apiKey
                    ? "⚠ Different server than the stored key was saved for — saving will remove the stored key. Re-enter it to keep using one."
                    : "Base URL (…/v1) or a full endpoint URL"
                }
              >
                <input value={d.target.url} onChange={(e) => setT({ url: e.target.value })} placeholder="https://…" />
              </Field>
              <Field label={d.hasSecret ? "API key (stored — leave blank to keep)" : "API key"} help="Saved in the OS keyring">
                <input type="password" autoComplete="off" value={d.apiKey} onChange={(e) => set({ apiKey: e.target.value })} placeholder={d.hasSecret ? "••••••••" : "sk-…"} />
              </Field>
              <Field label="…or env variable" help="Read when the run starts">
                <input value={d.target.api_key_env ?? ""} onChange={(e) => setT({ api_key_env: e.target.value || null })} placeholder="OPENAI_API_KEY" />
              </Field>
              <Field label="Proxy" help="A proxy adds latency to every measurement">
                <select
                  value={d.target.proxy === "auto" || d.target.proxy === "none" ? d.target.proxy : "url"}
                  onChange={(e) => setT({ proxy: e.target.value === "url" ? "http://" : e.target.value })}
                >
                  <option value="auto">Auto (env, bypass for localhost)</option>
                  <option value="none">Never</option>
                  <option value="url">Custom URL</option>
                </select>
              </Field>
              <Field label="HTTP version" help="HTTP/1.1: concurrency N = N connections. HTTP/2 multiplexes requests on one connection.">
                <select value={d.target.http_version ?? "http1"} onChange={(e) => setT({ http_version: e.target.value as TargetConfig["http_version"] })}>
                  <option value="http1">HTTP/1.1 (default)</option>
                  <option value="auto">Auto (HTTP/2 if offered via TLS)</option>
                  <option value="http2">HTTP/2 only</option>
                </select>
              </Field>
              {d.target.proxy !== "auto" && d.target.proxy !== "none" && (
                <Field label="Proxy URL">
                  <input value={d.target.proxy} onChange={(e) => setT({ proxy: e.target.value })} />
                </Field>
              )}
              <div className="field">
                <span className="field-label">Streaming</span>
                <label className="check">
                  <input type="checkbox" checked={d.target.stream ?? true} onChange={(e) => setT({ stream: e.target.checked })} /> Stream responses (needed for TTFT / ITL)
                </label>
                {d.target.protocol === "openai" && (
                  <label className="check">
                    <input type="checkbox" checked={d.target.include_usage ?? true} onChange={(e) => setT({ include_usage: e.target.checked })} /> Request usage in stream
                  </label>
                )}
              </div>
              {d.target.protocol === "openai" && (
                <Field label="Max-tokens parameter" help="Newer OpenAI reasoning models need max_completion_tokens">
                  <select value={d.target.max_tokens_param ?? ""} onChange={(e) => setT({ max_tokens_param: e.target.value || null })}>
                    <option value="">max_tokens</option>
                    <option value="max_completion_tokens">max_completion_tokens</option>
                  </select>
                </Field>
              )}
            </div>

            {d.target.protocol === "generic" && (
              <div style={{ marginTop: 16 }}>
                <div className="row" style={{ justifyContent: "space-between", marginBottom: 6 }}>
                  <span className="field-label">Generic request / response spec (JSON)</span>
                  <select style={{ width: "auto" }} value="" onChange={(e) => e.target.value && set({ genericText: JSON.stringify(GENERIC_TEMPLATES[e.target.value], null, 2) })}>
                    <option value="">Load template…</option>
                    {Object.keys(GENERIC_TEMPLATES).map((k) => (
                      <option key={k}>{k}</option>
                    ))}
                  </select>
                </div>
                <textarea rows={14} value={d.genericText} onChange={(e) => set({ genericText: e.target.value })} spellCheck={false} />
                <div className="field-help">
                  Body placeholders: <code>{"{{prompt}}"}</code> <code>{"{{messages}}"}</code> <code>{"{{max_tokens}}"}</code> <code>{"{{model}}"}</code>{" "}
                  <code>{"{{system}}"}</code> <code>{"{{request_id}}"}</code>. Response fields are JSON pointers (e.g. <code>/choices/0/delta/content</code>).
                </div>
              </div>
            )}

            <details style={{ marginTop: 16 }}>
              <summary className="muted">Headers, extra body & pricing</summary>
              <div className="fields" style={{ marginTop: 12 }}>
                <Field label="Extra headers (JSON)" wide>
                  <textarea rows={3} value={d.headersText} onChange={(e) => set({ headersText: e.target.value })} placeholder='{"X-Org": "team-a"}' spellCheck={false} />
                </Field>
                <Field label="Extra body (JSON, merged into every request)" wide>
                  <textarea rows={3} value={d.extraText} onChange={(e) => set({ extraText: e.target.value })} placeholder='{"ignore_eos": true}' spellCheck={false} />
                </Field>
                <PricingFields value={d.pricing} onChange={(pricing) => set({ pricing })} />
              </div>
            </details>

            <ErrorBox error={formError ?? save.error ?? tester.error ?? del.error} />
            <div className="row" style={{ marginTop: 16 }}>
              <button onClick={guard(() => tester.mutate())} disabled={tester.isPending || !d.target.url}>
                {tester.isPending ? "Testing…" : "Test connection"}
              </button>
              <button className="primary" onClick={guard(() => save.mutate())} disabled={save.isPending || !d.target.url}>
                {d.id ? "Save changes" : "Save target"}
              </button>
              {d.id && (
                <>
                  <Link className="btn" to={`/new?target=${d.id}`}>
                    Benchmark it →
                  </Link>
                  <button className="danger ghost" onClick={() => confirm(`Delete target “${d.name}”?`) && del.mutate(d.id!)}>
                    Delete
                  </button>
                </>
              )}
            </div>
            {test && <TestView r={test} />}
          </Card>
        </div>
        <div className="sticky">
          <Card title="Saved targets">
            {targets.data?.length === 0 && <div className="muted">None yet.</div>}
            <div className="stack" style={{ gap: 8 }}>
              {targets.data?.map((t) => (
                <div key={t.id} className="target-card">
                  <div style={{ minWidth: 0 }}>
                    <a href="#" onClick={(e) => { e.preventDefault(); setD(fromRecord(t)); setTest(null); }}>
                      {t.name}
                    </a>
                    <div className="muted" style={{ fontSize: 12, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                      {t.target.protocol} · {t.target.model || "–"} · {t.target.url}
                    </div>
                  </div>
                  <Link className="btn small" to={`/new?target=${t.id}`}>
                    Run
                  </Link>
                </div>
              ))}
            </div>
          </Card>
        </div>
      </div>
    </>
  );
}

export function PricingFields({ value, onChange }: { value: Pricing | null; onChange: (p: Pricing | null) => void }) {
  const p = value ?? { input_per_mtok: 0, output_per_mtok: 0 };
  const upd = (k: keyof Pricing, v: number | null) => {
    const next = { ...p, [k]: v ?? (k === "input_per_mtok" || k === "output_per_mtok" ? 0 : null) } as Pricing;
    const empty = !next.input_per_mtok && !next.output_per_mtok && !next.cached_input_per_mtok && !next.cache_write_per_mtok && !next.reasoning_per_mtok && !next.per_request;
    onChange(empty ? null : next);
  };
  return (
    <>
      <Field label="Input $ / 1M tokens" help="Enables cost metrics">
        <NumberInput value={value?.input_per_mtok} onChange={(v) => upd("input_per_mtok", v)} min={0} />
      </Field>
      <Field label="Output $ / 1M tokens">
        <NumberInput value={value?.output_per_mtok} onChange={(v) => upd("output_per_mtok", v)} min={0} />
      </Field>
      <Field label="Cached input $ / 1M" help="Defaults to input price">
        <NumberInput value={value?.cached_input_per_mtok} onChange={(v) => upd("cached_input_per_mtok", v)} min={0} />
      </Field>
      <Field label="Cache write $ / 1M">
        <NumberInput value={value?.cache_write_per_mtok} onChange={(v) => upd("cache_write_per_mtok", v)} min={0} />
      </Field>
      <Field label="Reasoning $ / 1M" help="Defaults to output price">
        <NumberInput value={value?.reasoning_per_mtok} onChange={(v) => upd("reasoning_per_mtok", v)} min={0} />
      </Field>
      <Field label="Fee per request $">
        <NumberInput value={value?.per_request} onChange={(v) => upd("per_request", v)} min={0} />
      </Field>
    </>
  );
}

function TestView({ r }: { r: TestResult }) {
  return (
    <div className={`alert ${r.ok ? "st-good-bg" : "st-critical-bg"}`} style={{ marginTop: 16 }}>
      <div>
        <span aria-hidden>{r.ok ? "✓" : "✕"}</span> <b>{r.ok ? "Connected" : "Failed"}</b>
        {r.status != null && <span className="muted"> · HTTP {r.status}</span>}
      </div>
      <dl className="kv" style={{ marginTop: 8 }}>
        <dt>TTFB</dt>
        <dd>{ms(r.ttfb_ms)}</dd>
        <dt>TTFT</dt>
        <dd>{ms(r.ttft_ms)}</dd>
        <dt>E2E</dt>
        <dd>{ms(r.e2e_ms)}</dd>
        <dt>Stream chunks</dt>
        <dd>{r.chunks}</dd>
        <dt>Usage</dt>
        <dd>
          {r.usage.input_tokens ?? "?"} in / {r.usage.output_tokens ?? "?"} out
          {r.usage.output_tokens == null && <span className="muted"> (not reported — photonllm will estimate tokens)</span>}
        </dd>
        {r.reasoning_chars > 0 && (
          <>
            <dt>Reasoning</dt>
            <dd>{r.reasoning_chars} chars</dd>
          </>
        )}
        {r.tool_calls > 0 && (
          <>
            <dt>Tool calls</dt>
            <dd>{r.tool_calls}</dd>
          </>
        )}
        {r.answer && (
          <>
            <dt>Answer</dt>
            <dd>{r.answer}</dd>
          </>
        )}
        {r.error && (
          <>
            <dt>Error</dt>
            <dd>
              {r.error.kind}: {r.error.message}
            </dd>
          </>
        )}
      </dl>
    </div>
  );
}
