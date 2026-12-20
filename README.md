# photonllm

Latency, throughput and cost benchmarking for LLM APIs and agent endpoints. It ships as one Rust binary that serves a web UI and also runs headless from the CLI.

Point it at a URL and a token, choose a load shape, and get TTFT, TPOT, ITL, E2E, goodput and $/1M tokens. Every raw per-request sample is kept so you can dig into the results.

## Quick start

```bash
# build (needs Rust + Node)
cd web && npm ci && npm run build && cd ..
cargo build --release

# try it without an API key: a fake LLM with known latency
./target/release/photonllm mock --ttft-ms 150 --itl-ms 15 --max-concurrency 8

# web UI on http://127.0.0.1:7878
./target/release/photonllm serve

# or headless / CI
./target/release/photonllm init > bench.yaml
./target/release/photonllm run bench.yaml --out report.json --samples samples.jsonl
./target/release/photonllm quick --url https://api.openai.com/v1 -m <model> --api-key-env OPENAI_API_KEY -c 8 -n 50
```

## What it measures

| Group | Metrics |
|---|---|
| Latency | TTFT, TTFB, time to first reasoning token, time to first answer token, TPOT, ITL (every chunk gap), E2E, E2E including client queueing, scheduling lag |
| Speed | per-request decode tok/s, prefill tok/s (approximate), output / input / total tok/s, req/s, mean concurrency (Little's law) |
| Quality of service | goodput under TTFT/TPOT/E2E SLOs, stalls, tokens per chunk, error rate by class (429, 4xx, 5xx, timeout, connect, stream broken, parse, empty, assertion) |
| Cost | per request, per successful request, per SLO-meeting request, per 1M tokens, per 1M output tokens, $/hour at the measured rate, cache savings (cached input, cache writes and reasoning priced separately) |
| Agents | tool calls, agent step events, end-to-end task latency, multi-turn conversations with growing context |

Every latency metric is reported as mean, p50, p90, p95, p99, p99.9, max and σ. Percentiles are exact, not sketched. The UI's **Metric guide** page defines each metric.

## Protocols

- **OpenAI-compatible**: OpenAI, vLLM, SGLang, TGI, Ollama, LM Studio, llama.cpp, Groq, Together, Fireworks, OpenRouter, Mistral, DeepSeek and others.
- **Anthropic Messages**: streaming, thinking and tool-use blocks, and cache read/write usage.
- **Google Gemini**: `streamGenerateContent`, including thought parts and `usageMetadata`.
- **Generic HTTP / agent**: a JSON body template (`{{prompt}}`, `{{messages}}`, `{{max_tokens}}`, `{{model}}`, `{{request_id}}`) plus JSON pointers that pick out content, reasoning, tool calls, usage, errors and done events. Supports SSE, NDJSON or a single JSON response.

## Load shapes

The `concurrency` mode is closed-loop. The `rate` mode is open-loop, using Poisson or constant arrivals. Open-loop latency is measured from the intended send time, so it doesn't suffer from coordinated omission.

The other modes are `burst`, `sweep` (explicit concurrency or rate levels), `ramp` and `trace` (replay JSONL arrivals). A sweep report shows the throughput/latency curve, the stage with maximum goodput and where saturation sets in.

The workload can be synthetic prompts with an exact token count, drawn from fixed, uniform, normal or lognormal length distributions. It can also be a fixed prompt or a JSONL dataset (`prompt`, `messages` or ShareGPT `conversations`).

## Design notes

- **Crates:** `photon-core` (pure metric math), `photon-providers` (protocol adapters and the timed executor), `photon-engine` (load generation), `photon-store` (SQLite and OS keyring), `photon-server` (axum API, WebSocket and embedded UI), `photon-mock` (deterministic fake LLM) and `photonllm` (the CLI).
- **One clock for every protocol:** adapters are pure parsers, and the executor owns the network and the clock.
- **Secrets stay in the OS keyring:** API keys are stored in Windows Credential Manager, macOS Keychain or the Linux keyring. Reports and the database only ever hold redacted configs.
- **No proxy for localhost:** loopback targets bypass `HTTP(S)_PROXY` automatically. Remote targets can set `proxy: none` or `proxy: <url>`, because a proxy adds latency to every measurement.
- **1 ms timers on Windows:** during runs the timer resolution is raised to 1 ms, so open-loop schedules and the mock stay accurate.
- **Accuracy is tested:** `crates/photon-engine/tests/accuracy.rs` runs the real engine against the mock and checks that the injected TTFT, ITL, queueing and errors are recovered.

## License

Copyright 2026 Vinay Kumar. Licensed under the [Apache License, Version 2.0](LICENSE).

You may use, modify and redistribute photonllm, including commercially. Redistributions and derived works must include `LICENSE`, keep `NOTICE` and all copyright and attribution notices (in the source, the CLI and the web UI's About page), and state which files were changed. See [NOTICE](NOTICE).

## Development

```bash
cargo test --workspace            # unit + accuracy + API tests
cargo clippy --workspace --all-targets -- -D warnings
cd web && npm run dev             # UI with hot reload, proxies /api to :7878
```
