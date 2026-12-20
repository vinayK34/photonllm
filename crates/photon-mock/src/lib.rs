// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! A fake LLM server with known latency characteristics.
//!
//! * TTFT = `queue wait` + `ttft_ms` + `prefill_us_per_token * prompt_tokens`
//! * each further token arrives `itl_ms` (± `jitter_ms`) after the previous one
//! * `max_concurrency` simulates a saturated server (requests queue)
//! * `error_rate` injects 429 / 500 responses
//!
//! Token emission uses absolute deadlines so timer error does not accumulate.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use bytes::Bytes;
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, Semaphore};
use tokio::time::{sleep_until, Instant};
use tokio_stream::wrappers::ReceiverStream;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MockConfig {
    pub ttft_ms: f64,
    pub itl_ms: f64,
    pub jitter_ms: f64,
    /// Used when the request does not specify max tokens.
    pub default_output_tokens: u32,
    /// Simulated prefill cost.
    pub prefill_us_per_token: f64,
    pub error_rate: f64,
    pub max_concurrency: Option<usize>,
    /// Emit this many tokens per stream chunk.
    pub tokens_per_chunk: u32,
}

impl Default for MockConfig {
    fn default() -> Self {
        Self {
            ttft_ms: 200.0,
            itl_ms: 20.0,
            jitter_ms: 0.0,
            default_output_tokens: 64,
            prefill_us_per_token: 0.0,
            error_rate: 0.0,
            max_concurrency: None,
            tokens_per_chunk: 1,
        }
    }
}

struct AppState {
    cfg: MockConfig,
    gate: Option<Arc<Semaphore>>,
}

pub fn router(cfg: MockConfig) -> Router {
    // Load the tokenizer now so the first request is not delayed by its initialization.
    photon_providers::tokens::count("warm up");
    let gate = cfg.max_concurrency.map(|n| Arc::new(Semaphore::new(n.max(1))));
    let state = Arc::new(AppState { cfg, gate });
    Router::new()
        .route("/v1/chat/completions", post(openai))
        .route("/v1/messages", post(anthropic))
        .route("/v1beta/models/{model_action}", post(gemini))
        .with_state(state)
}

/// Bind and serve in the background; returns the bound address.
pub async fn spawn(cfg: MockConfig, addr: SocketAddr) -> std::io::Result<SocketAddr> {
    let listener = TcpListener::bind(addr).await?;
    let local = listener.local_addr()?;
    let app = router(cfg);
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            tracing::error!("mock server stopped: {e}");
        }
    });
    Ok(local)
}

pub async fn serve(cfg: MockConfig, addr: SocketAddr) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    axum::serve(listener, router(cfg)).await
}

#[derive(Clone, Copy)]
enum Wire {
    OpenAi,
    Anthropic,
    Gemini,
}

struct Plan {
    prompt_tokens: u64,
    output_tokens: u32,
    stream: bool,
    /// Per-request latency override taken from the model name (see [`model_latency`]).
    ttft_ms: Option<f64>,
    itl_ms: Option<f64>,
}

/// Lets one mock imitate many "providers": a model named e.g. `fast-ttft120-itl8`
/// answers with TTFT 120 ms and 8 ms between tokens. Unknown segments are ignored.
pub fn model_latency(model: &str) -> (Option<f64>, Option<f64>) {
    let mut ttft = None;
    let mut itl = None;
    for part in model.split(['-', '_', '/', ':']) {
        if let Some(v) = part.strip_prefix("ttft").and_then(|n| n.parse::<f64>().ok()) {
            ttft = Some(v);
        } else if let Some(v) = part.strip_prefix("itl").and_then(|n| n.parse::<f64>().ok()) {
            itl = Some(v);
        }
    }
    (ttft, itl)
}

/// Prompt size in o200k tokens over all string content (matches photonllm's own counting).
fn approx_tokens(v: &Value) -> u64 {
    fn collect(v: &Value, out: &mut String) {
        match v {
            Value::String(s) => out.push_str(s),
            Value::Array(a) => a.iter().for_each(|x| collect(x, out)),
            Value::Object(o) => o.values().for_each(|x| collect(x, out)),
            _ => {}
        }
    }
    let mut text = String::new();
    collect(v, &mut text);
    photon_providers::tokens::count(&text).max(1)
}

fn injected_error(cfg: &MockConfig) -> Option<Response> {
    if cfg.error_rate <= 0.0 || rand::thread_rng().gen::<f64>() >= cfg.error_rate {
        return None;
    }
    let (code, msg) = if rand::thread_rng().gen_bool(0.5) {
        (StatusCode::TOO_MANY_REQUESTS, "mock rate limit")
    } else {
        (StatusCode::INTERNAL_SERVER_ERROR, "mock server error")
    };
    Some((code, Json(json!({"error": {"message": msg}}))).into_response())
}

async fn openai(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let (ttft_ms, itl_ms) = model_latency(body["model"].as_str().unwrap_or(""));
    let plan = Plan {
        ttft_ms,
        itl_ms,
        prompt_tokens: approx_tokens(&body["messages"]),
        output_tokens: body["max_tokens"]
            .as_u64()
            .or(body["max_completion_tokens"].as_u64())
            .map(|x| x as u32)
            .unwrap_or(st.cfg.default_output_tokens),
        stream: body["stream"].as_bool().unwrap_or(false),
    };
    respond(st, Wire::OpenAi, plan).await
}

async fn anthropic(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    let (ttft_ms, itl_ms) = model_latency(body["model"].as_str().unwrap_or(""));
    let plan = Plan {
        ttft_ms,
        itl_ms,
        prompt_tokens: approx_tokens(&json!([body["system"], body["messages"]])),
        output_tokens: body["max_tokens"].as_u64().map(|x| x as u32).unwrap_or(st.cfg.default_output_tokens),
        stream: body["stream"].as_bool().unwrap_or(false),
    };
    respond(st, Wire::Anthropic, plan).await
}

async fn gemini(
    State(st): State<Arc<AppState>>,
    Path(model_action): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let (ttft_ms, itl_ms) = model_latency(model_action.split(':').next().unwrap_or(""));
    let plan = Plan {
        ttft_ms,
        itl_ms,
        prompt_tokens: approx_tokens(&body["contents"]),
        output_tokens: body
            .pointer("/generationConfig/maxOutputTokens")
            .and_then(|x| x.as_u64())
            .map(|x| x as u32)
            .unwrap_or(st.cfg.default_output_tokens),
        stream: model_action.ends_with(":streamGenerateContent"),
    };
    respond(st, Wire::Gemini, plan).await
}

fn chunk(wire: Wire, text: &str) -> String {
    match wire {
        Wire::OpenAi => {
            format!(
                "data: {}\n\n",
                json!({"object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {"content": text}}]})
            )
        }
        Wire::Anthropic => format!(
            "event: content_block_delta\ndata: {}\n\n",
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}})
        ),
        Wire::Gemini => {
            format!("data: {}\n\n", json!({"candidates": [{"content": {"role": "model", "parts": [{"text": text}]}}]}))
        }
    }
}

fn prologue(wire: Wire, plan: &Plan) -> Option<String> {
    match wire {
        Wire::Anthropic => Some(format!(
            "event: message_start\ndata: {}\n\n",
            json!({"type": "message_start", "message": {"usage": {"input_tokens": plan.prompt_tokens, "output_tokens": 1}}})
        )),
        _ => None,
    }
}

fn epilogue(wire: Wire, plan: &Plan) -> String {
    let (p, o) = (plan.prompt_tokens, plan.output_tokens);
    match wire {
        Wire::OpenAi => format!(
            "data: {}\n\ndata: [DONE]\n\n",
            json!({"choices": [], "usage": {"prompt_tokens": p, "completion_tokens": o, "total_tokens": p + o as u64}})
        ),
        Wire::Anthropic => format!(
            "event: message_delta\ndata: {}\n\nevent: message_stop\ndata: {}\n\n",
            json!({"type": "message_delta", "delta": {"stop_reason": "max_tokens"}, "usage": {"output_tokens": o}}),
            json!({"type": "message_stop"})
        ),
        Wire::Gemini => format!(
            "data: {}\n\n",
            json!({"candidates": [{"content": {"role": "model", "parts": [{"text": ""}]}, "finishReason": "MAX_TOKENS"}],
                   "usageMetadata": {"promptTokenCount": p, "candidatesTokenCount": o}})
        ),
    }
}

fn whole(wire: Wire, plan: &Plan, text: &str) -> Value {
    let (p, o) = (plan.prompt_tokens, plan.output_tokens);
    match wire {
        Wire::OpenAi => json!({
            "object": "chat.completion",
            "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": "length"}],
            "usage": {"prompt_tokens": p, "completion_tokens": o, "total_tokens": p + o as u64}
        }),
        Wire::Anthropic => json!({
            "type": "message", "role": "assistant",
            "content": [{"type": "text", "text": text}],
            "usage": {"input_tokens": p, "output_tokens": o}
        }),
        Wire::Gemini => json!({
            "candidates": [{"content": {"role": "model", "parts": [{"text": text}]}}],
            "usageMetadata": {"promptTokenCount": p, "candidatesTokenCount": o}
        }),
    }
}

fn token_text(i: u32) -> String {
    const WORDS: [&str; 8] = ["photon", "light", "fast", "token", "stream", "latency", "bench", "mark"];
    format!("{} ", WORDS[i as usize % WORDS.len()])
}

async fn respond(st: Arc<AppState>, wire: Wire, plan: Plan) -> Response {
    if let Some(err) = injected_error(&st.cfg) {
        return err;
    }
    let permit = match &st.gate {
        Some(g) => Some(g.clone().acquire_owned().await.expect("semaphore closed")),
        None => None,
    };
    let mut cfg = st.cfg.clone();
    if let Some(t) = plan.ttft_ms {
        cfg.ttft_ms = t;
    }
    if let Some(i) = plan.itl_ms {
        cfg.itl_ms = i;
    }
    let start = Instant::now();
    let first = start
        + Duration::from_secs_f64(
            (cfg.ttft_ms + cfg.prefill_us_per_token * plan.prompt_tokens as f64 / 1000.0) / 1000.0,
        );
    let n = plan.output_tokens.max(1);
    let per_chunk = cfg.tokens_per_chunk.max(1);
    let deadline_for = move |i: u32| -> Instant {
        let mut jitter = 0.0;
        if cfg.jitter_ms > 0.0 {
            jitter = rand::thread_rng().gen_range(-cfg.jitter_ms..=cfg.jitter_ms);
        }
        let off = (i as f64 * cfg.itl_ms + jitter).max(0.0);
        first + Duration::from_secs_f64(off / 1000.0)
    };

    if !plan.stream {
        sleep_until(deadline_for(n - 1)).await;
        drop(permit);
        let text: String = (0..n).map(token_text).collect();
        return Json(whole(wire, &plan, &text)).into_response();
    }

    let (tx, rx) = mpsc::channel::<Result<Bytes, Infallible>>(32);
    tokio::spawn(async move {
        let _permit = permit;
        if let Some(p) = prologue(wire, &plan) {
            if tx.send(Ok(Bytes::from(p))).await.is_err() {
                return;
            }
        }
        let mut i = 0;
        while i < n {
            let last_in_chunk = (i + per_chunk).min(n) - 1;
            sleep_until(deadline_for(last_in_chunk)).await;
            let text: String = (i..=last_in_chunk).map(token_text).collect();
            if tx.send(Ok(Bytes::from(chunk(wire, &text)))).await.is_err() {
                return;
            }
            i = last_in_chunk + 1;
        }
        let _ = tx.send(Ok(Bytes::from(epilogue(wire, &plan)))).await;
    });

    Response::builder()
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(ReceiverStream::new(rx)))
        .expect("valid response")
}

#[cfg(test)]
mod tests {
    use super::model_latency;

    #[test]
    fn latency_from_model_name() {
        assert_eq!(model_latency("fast-ttft120-itl8"), (Some(120.0), Some(8.0)));
        assert_eq!(model_latency("plain-model"), (None, None));
        assert_eq!(model_latency("org/llama_ttft300"), (Some(300.0), None));
    }
}
