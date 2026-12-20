// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

import { Card } from "../components/ui";

const ROWS: [string, string, string][] = [
  ["TTFT", "Time to first token", "Send → first generated token (reasoning or answer). Dominated by queueing + prefill. The latency a user feels before anything appears."],
  ["TTFB", "Time to first byte", "Send → response headers. Network + gateway overhead; a big gap between TTFB and TTFT is model queueing/prefill."],
  ["First reasoning / answer token", "Thinking vs visible output", "For reasoning models, when thinking starts vs when the visible answer starts."],
  ["TPOT", "Time per output token", "(E2E − TTFT) / (output tokens − 1). Average decode speed of one request, in ms per token."],
  ["ITL", "Inter-token latency", "Gap between consecutive stream chunks, over every chunk of every request. The tail (p99) shows stutter; servers that batch tokens into chunks show bimodal ITL."],
  ["E2E", "End-to-end latency", "Send → last byte."],
  ["E2E incl. queueing", "User-perceived latency (open loop)", "Measured from the *intended* send time, so client-side backpressure is not hidden (no coordinated omission)."],
  ["Scheduling lag", "Load generator delay", "Actual − intended send time. If large, the client (max in flight) is limiting the offered load."],
  ["Decode tok/s", "Per-request generation speed", "1000 / TPOT."],
  ["Prefill tok/s", "Prompt processing speed (approx.)", "Input tokens / TTFT. Only meaningful at low load (TTFT also includes queueing)."],
  ["Output / total tok/s", "System throughput", "Tokens generated (or in+out) per second of wall time, across all concurrent requests."],
  ["Requests/s", "Request throughput", "Completed requests per second of wall time."],
  ["Mean concurrency", "Little's law", "Σ latency / wall time — the concurrency the server actually experienced."],
  ["Goodput", "SLO-meeting throughput", "Requests/s that succeeded and met every TTFT / TPOT / E2E threshold. The number to size capacity on."],
  ["Stalls", "Stream hiccups", "ITL gaps above the stall threshold (default 250 ms)."],
  ["Tokens per chunk", "Stream granularity", "Output tokens / stream events. >1 means the server batches tokens per SSE event, which hides true ITL."],
  ["Cost / request, / 1M tokens, / hour", "Economics", "From your per-1M-token prices, with cached input, cache writes and reasoning tokens priced separately."],
  ["Error rate", "Reliability", "Classified: rate_limited (429), client_4xx, server_5xx, timeout, connect, stream_broken, parse, empty_response, assertion_failed."],
  ["Tool calls / steps", "Agent behaviour", "Counted from tool-call deltas (OpenAI/Anthropic/Gemini) or configured agent events (generic protocol)."],
];

export default function MetricsPage() {
  return (
    <>
      <div className="page-head">
        <div>
          <h1>Metric guide</h1>
          <div className="sub">How photonllm measures each number. Times use a monotonic clock on the client.</div>
        </div>
      </div>
      <Card>
        <div className="table-wrap">
          <table className="data">
            <thead>
              <tr>
                <th className="left">metric</th>
                <th className="left">what</th>
                <th className="left">definition</th>
              </tr>
            </thead>
            <tbody>
              {ROWS.map(([a, b, c]) => (
                <tr key={a}>
                  <td className="left strong">{a}</td>
                  <td className="left">{b}</td>
                  <td className="left" style={{ whiteSpace: "normal" }}>
                    {c}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </Card>
      <Card title="Measurement notes">
        <ul className="muted" style={{ lineHeight: 1.7, margin: 0 }}>
          <li>Percentiles are exact (all samples sorted, linear interpolation like numpy), not sketches.</li>
          <li>Warmup requests are excluded. Failed requests are excluded from latency percentiles but counted in error rate and cost.</li>
          <li>Token counts come from the server's usage data when available; otherwise they are estimated with the o200k tokenizer and flagged.</li>
          <li>Non-streaming targets have no ITL; their TTFT equals E2E.</li>
          <li>Localhost targets bypass HTTP proxies automatically — a proxy adds latency to every number.</li>
          <li>On Windows the timer resolution is raised to 1 ms during runs so open-loop schedules stay accurate.</li>
        </ul>
      </Card>
    </>
  );
}
