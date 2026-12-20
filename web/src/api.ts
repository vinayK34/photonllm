// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

// Typed client for the photonllm HTTP API. Types mirror the Rust structs.

export type Protocol = "openai" | "anthropic" | "gemini" | "generic";

export interface GenericSpec {
  method?: string;
  body?: unknown;
  framing?: "sse" | "ndjson" | "whole";
  auth_header?: string | null;
  auth_prefix?: string | null;
  content?: string | null;
  reasoning?: string | null;
  raw_text?: boolean;
  event_type?: string | null;
  tool_call?: string | null;
  tool_call_events?: string[];
  step_events?: string[];
  done_events?: string[];
  done_data?: string | null;
  error?: string | null;
  usage?: { input?: string | null; output?: string | null; cached?: string | null; reasoning?: string | null };
}

export interface TargetConfig {
  protocol: Protocol;
  url: string;
  model: string;
  api_key?: string | null;
  api_key_env?: string | null;
  headers?: Record<string, string>;
  extra_body?: unknown;
  stream?: boolean;
  include_usage?: boolean;
  max_tokens_param?: string | null;
  generic?: GenericSpec | null;
  proxy?: string;
  http_version?: "http1" | "auto" | "http2";
}

export interface Pricing {
  input_per_mtok: number;
  output_per_mtok: number;
  cached_input_per_mtok?: number | null;
  cache_write_per_mtok?: number | null;
  reasoning_per_mtok?: number | null;
  per_request?: number;
}

export interface TargetRecord {
  id: string;
  name: string;
  target: TargetConfig;
  pricing?: Pricing | null;
  has_secret: boolean;
  created_at: string;
  updated_at: string;
}

export type Length = number | { dist: "fixed"; value: number } | { dist: "uniform"; min: number; max: number } | { dist: "normal" | "lognormal"; mean: number; stddev: number };

export interface WorkloadConfig {
  source?: "synthetic" | "fixed" | "dataset";
  prompt?: string | null;
  dataset_path?: string | null;
  input_tokens?: Length;
  output_tokens?: Length;
  system_prompt?: string | null;
  temperature?: number | null;
  unique_prefix?: boolean;
  turns?: number;
}

export type LoadMode = "concurrency" | "rate" | "burst" | "sweep" | "ramp" | "trace";

export interface LoadConfig {
  mode: LoadMode;
  concurrency?: number | null;
  rps?: number | null;
  arrival?: "poisson" | "constant";
  burst_size?: number | null;
  burst_interval_s?: number | null;
  sweep_on?: "concurrency" | "rate";
  levels?: number[];
  ramp_from?: number | null;
  ramp_to?: number | null;
  ramp_steps?: number | null;
  trace_path?: string | null;
  duration_s?: number | null;
  requests?: number | null;
  max_in_flight?: number | null;
}

export interface Slo {
  ttft_ms?: number | null;
  tpot_ms?: number | null;
  e2e_ms?: number | null;
}

export interface RunConfig {
  name?: string | null;
  target: TargetConfig;
  workload?: WorkloadConfig;
  load: LoadConfig;
  slo?: Slo;
  pricing?: Pricing | null;
  timeout_s?: number;
  warmup_requests?: number;
  stall_threshold_ms?: number;
  seed?: number | null;
  assertion?: { contains?: string | null; not_contains?: string | null; min_output_tokens?: number | null } | null;
}

export interface Summary {
  count: number;
  mean: number;
  stddev: number;
  min: number;
  max: number;
  p50: number;
  p90: number;
  p95: number;
  p99: number;
  p999: number;
}

type S = Summary | null | undefined;

export interface StageReport {
  meta: { index: number; label: string; concurrency?: number; target_rps?: number };
  latency: {
    ttft_ms: S; ttfb_ms: S; first_answer_ms: S; first_reasoning_ms: S; tpot_ms: S; itl_ms: S;
    e2e_ms: S; e2e_incl_queue_ms: S; sched_lag_ms: S; decode_tps: S; prefill_tps: S;
    input_tokens: S; output_tokens: S;
  };
  throughput: {
    duration_s: number; requests: number; successes: number; failures: number; rps: number; success_rps: number;
    input_tps: number; output_tps: number; total_tps: number; mean_concurrency: number;
    total_input_tokens: number; total_output_tokens: number; total_cached_input_tokens: number; total_reasoning_tokens: number;
  };
  errors: { error_rate: number; by_kind: Record<string, number>; by_status: Record<string, number>; examples: string[] };
  goodput?: { slo: Slo; good_requests: number; attainment: number; goodput_rps: number } | null;
  cost?: {
    total_usd: number; per_request_usd: number; per_success_usd: number; per_good_request_usd?: number | null;
    per_mtok_usd: number; per_mtok_output_usd: number; usd_per_hour: number; per_request: S;
    breakdown: { input_usd: number; cached_input_usd: number; cache_write_usd: number; output_usd: number; reasoning_usd: number; request_fees_usd: number; cache_savings_usd: number };
  } | null;
  stream: {
    stall_threshold_ms: number; stalls: number; requests_with_stalls: number; tokens_per_chunk: S;
    chunks_per_request: S; estimated_token_requests: number; tool_calls: number;
    http_versions?: Record<string, number>;
  };
}

export interface RunReport {
  photon_version: string;
  name?: string | null;
  started_at: string;
  finished_at: string;
  cancelled: boolean;
  config: RunConfig;
  overall: StageReport;
  stages: StageReport[];
  sweep?: { max_throughput_stage: number; max_goodput_stage?: number | null; saturation_stage?: number | null } | null;
}

export type RunStatus = "running" | "completed" | "failed" | "cancelled";

export interface RunRecord {
  id: string;
  name?: string | null;
  target_id?: string | null;
  status: RunStatus;
  config: RunConfig;
  report?: RunReport | null;
  error?: string | null;
  created_at: string;
  finished_at?: string | null;
}

export interface RunSummary {
  id: string;
  name?: string | null;
  target_id?: string | null;
  status: RunStatus;
  protocol?: string | null;
  model?: string | null;
  mode?: string | null;
  error?: string | null;
  created_at: string;
  finished_at?: string | null;
  headline: {
    requests?: number; error_rate?: number; ttft_p50_ms?: number; ttft_p99_ms?: number; tpot_p50_ms?: number;
    itl_p99_ms?: number; e2e_p50_ms?: number; output_tps?: number; rps?: number; cost_usd?: number; stages?: number;
  };
}

export interface RequestSample {
  seq: number;
  stage: number;
  conversation: number;
  turn: number;
  warmup: boolean;
  scheduled_ms: number;
  sent_ms: number;
  ttfb_ms?: number | null;
  ttft_ms?: number | null;
  first_answer_ms?: number | null;
  first_reasoning_ms?: number | null;
  e2e_ms: number;
  chunk_ms: number[];
  input_tokens: number;
  output_tokens: number;
  cached_input_tokens: number;
  cache_write_tokens: number;
  reasoning_tokens: number;
  tokens_estimated: boolean;
  tool_calls: number;
  output_chars: number;
  status?: number | null;
  error?: string | null;
  error_message?: string | null;
}

export interface LiveTick {
  type: "tick";
  t_s: number;
  stage: number;
  in_flight: number;
  completed: number;
  errors: number;
  rps: number;
  output_tps: number;
  ttft_p50_ms?: number | null;
  ttft_p95_ms?: number | null;
  tpot_p50_ms?: number | null;
  itl_p50_ms?: number | null;
  e2e_p50_ms?: number | null;
  e2e_p95_ms?: number | null;
}

export type RunEvent =
  | { type: "started"; stages: StageReport["meta"][] }
  | { type: "stage_started"; index: number; label: string }
  | LiveTick
  | { type: "stage_finished"; report: StageReport }
  | { type: "finished" }
  | { type: "closed"; status: RunStatus | "unknown"; error?: string | null };

export interface TestResult {
  ok: boolean;
  status?: number | null;
  ttfb_ms?: number | null;
  ttft_ms?: number | null;
  e2e_ms: number;
  chunks: number;
  usage: { input_tokens?: number | null; output_tokens?: number | null; cached_input_tokens?: number | null; reasoning_tokens?: number | null };
  tool_calls: number;
  answer: string;
  reasoning_chars: number;
  error?: { kind: string; message: string } | null;
}

/** Drop null/undefined/"" recursively so serde defaults apply on the server. */
export function clean<T>(v: T): T {
  if (Array.isArray(v)) return v.map(clean) as T;
  if (v && typeof v === "object") {
    const out: Record<string, unknown> = {};
    for (const [k, x] of Object.entries(v as Record<string, unknown>)) {
      if (x === null || x === undefined || x === "" || (typeof x === "number" && Number.isNaN(x))) continue;
      out[k] = clean(x);
    }
    return out as T;
  }
  return v;
}

export class ApiError extends Error {
  constructor(
    message: string,
    public status: number,
  ) {
    super(message);
  }
}

async function req<T>(method: string, path: string, body?: unknown, raw = false): Promise<T> {
  const res = await fetch(`/api${path}`, {
    method,
    headers: body !== undefined && !raw ? { "content-type": "application/json" } : undefined,
    body: body === undefined ? undefined : raw ? (body as string) : JSON.stringify(body),
  });
  const text = await res.text();
  if (!res.ok) {
    let msg = text;
    try {
      msg = JSON.parse(text).error ?? text;
    } catch {
      /* not JSON */
    }
    throw new ApiError(msg || `${res.status} ${res.statusText}`, res.status);
  }
  const type = res.headers.get("content-type") ?? "";
  return (type.includes("json") ? JSON.parse(text) : text) as T;
}

export interface About {
  name: string;
  version: string;
  copyright: string;
  authors: string;
  license: string;
  repository: string;
  notice: string;
  license_text: string;
}

export const api = {
  about: () => req<About>("GET", "/about"),
  targets: () => req<TargetRecord[]>("GET", "/targets"),
  createTarget: (b: { name: string; target: TargetConfig; pricing?: Pricing | null; api_key?: string }) =>
    req<TargetRecord>("POST", "/targets", clean(b)),
  updateTarget: (id: string, b: { name: string; target: TargetConfig; pricing?: Pricing | null; api_key?: string }) =>
    req<TargetRecord>("PUT", `/targets/${id}`, clean(b)),
  deleteTarget: (id: string) => req<{ deleted: boolean }>("DELETE", `/targets/${id}`),
  testTarget: (b: { target?: TargetConfig; target_id?: string; api_key?: string }) =>
    req<TestResult>("POST", "/targets/test", clean(b)),
  runs: () => req<RunSummary[]>("GET", "/runs"),
  run: (id: string) => req<RunRecord>("GET", `/runs/${id}`),
  samples: (id: string) => req<RequestSample[]>("GET", `/runs/${id}/samples`),
  createRun: (b: { target_id?: string; config: RunConfig; force?: boolean }) => req<{ id: string }>("POST", "/runs", clean(b)),
  cancelRun: (id: string) => req<{ cancelled: boolean }>("POST", `/runs/${id}/cancel`),
  deleteRun: (id: string) => req<{ deleted: boolean }>("DELETE", `/runs/${id}`),
  toYaml: (cfg: RunConfig) => req<string>("POST", "/yaml", clean(cfg)),
  fromYaml: (yaml: string) => req<RunConfig>("POST", "/yaml/parse", yaml, true),
  exportUrl: (id: string, format: "json" | "csv" | "md") => `/api/runs/${id}/export?format=${format}`,
  liveUrl: (id: string) => `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/api/runs/${id}/live`,
};
