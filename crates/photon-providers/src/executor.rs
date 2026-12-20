// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Sends one request and measures its timeline.

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use photon_core::{ErrorKind, HttpVersion, Usage};
use tokio::time::timeout_at;

use crate::protocol::{ChatRequest, Delta, Framing, Protocol};
use crate::sse::{LineFramer, SseEvent, SseParser};
use crate::target::{HttpVersionMode, ProxyMode, ResolvedTarget};

/// Everything observed about one request. Times are ms since the request was sent.
#[derive(Debug, Clone, Default)]
pub struct Measured {
    pub ttfb_ms: Option<f64>,
    pub ttft_ms: Option<f64>,
    pub first_answer_ms: Option<f64>,
    pub first_reasoning_ms: Option<f64>,
    pub e2e_ms: f64,
    pub chunk_ms: Vec<f64>,
    pub usage: Usage,
    /// Visible answer text.
    pub answer: String,
    /// Reasoning + tool-argument text (counted for token estimation).
    pub other_generated: String,
    pub tool_calls: u32,
    pub agent_events: u32,
    pub status: Option<u16>,
    pub http: Option<HttpVersion>,
    pub error: Option<(ErrorKind, String)>,
    done: bool,
}

impl Measured {
    fn fail(&mut self, kind: ErrorKind, msg: impl Into<String>) {
        if self.error.is_none() {
            self.error = Some((kind, msg.into()));
        }
    }

    /// Apply one delta observed at time `t`; returns true if it carried generated output.
    fn on_delta(&mut self, d: Delta, t: f64) -> bool {
        match d {
            Delta::Content(s) => {
                self.first_answer_ms.get_or_insert(t);
                self.ttft_ms.get_or_insert(t);
                self.answer.push_str(&s);
                true
            }
            Delta::Reasoning(s) => {
                self.first_reasoning_ms.get_or_insert(t);
                self.ttft_ms.get_or_insert(t);
                self.other_generated.push_str(&s);
                true
            }
            Delta::ToolArgs(s) => {
                self.ttft_ms.get_or_insert(t);
                self.other_generated.push_str(&s);
                true
            }
            Delta::ToolCall { name } => {
                self.tool_calls += 1;
                self.ttft_ms.get_or_insert(t);
                if let Some(n) = name {
                    self.other_generated.push_str(&n);
                }
                true
            }
            Delta::Event => {
                self.agent_events += 1;
                false
            }
            Delta::Usage(u) => {
                self.usage.merge(&u);
                false
            }
            Delta::Done => {
                self.done = true;
                false
            }
            Delta::Error(msg) => {
                self.fail(ErrorKind::Other, truncate(&msg, 500));
                self.done = true;
                false
            }
        }
    }

    fn produced_anything(&self) -> bool {
        !self.answer.is_empty() || !self.other_generated.is_empty() || self.tool_calls > 0
    }
}

pub struct Executor {
    client: reqwest::Client,
    target: Arc<ResolvedTarget>,
    protocol: Arc<dyn Protocol>,
    timeout: Duration,
}

impl Executor {
    pub fn new(target: ResolvedTarget, timeout: Duration, max_connections: usize) -> anyhow::Result<Self> {
        let mut builder = reqwest::Client::builder();
        builder = match &target.proxy {
            ProxyMode::None => builder.no_proxy(),
            ProxyMode::Auto if target.is_loopback() => builder.no_proxy(),
            ProxyMode::Auto => builder,
            ProxyMode::Url(u) => builder.proxy(reqwest::Proxy::all(u)?),
        };
        builder = match target.http_version {
            HttpVersionMode::Http1 => builder.http1_only(),
            HttpVersionMode::Auto => builder,
            HttpVersionMode::Http2 => builder.http2_prior_knowledge(),
        };
        let client = builder
            .pool_max_idle_per_host(max_connections.max(1))
            .pool_idle_timeout(Duration::from_secs(90))
            .tcp_nodelay(true)
            .connect_timeout(Duration::from_secs(30))
            .user_agent(concat!("photonllm/", env!("CARGO_PKG_VERSION")))
            .build()?;
        let protocol = target.protocol_impl();
        Ok(Self { client, target: Arc::new(target), protocol, timeout })
    }

    pub fn target(&self) -> &ResolvedTarget {
        &self.target
    }

    pub async fn execute(&self, req: &ChatRequest) -> Measured {
        let mut m = Measured::default();
        let rb = match self.protocol.build(&self.client, &self.target, req) {
            Ok(rb) => rb,
            Err(e) => {
                m.fail(ErrorKind::Other, format!("building request: {e:#}"));
                return m;
            }
        };

        let t0 = Instant::now();
        let deadline = tokio::time::Instant::from_std(t0 + self.timeout);
        let ms = move || t0.elapsed().as_secs_f64() * 1000.0;

        let resp = match timeout_at(deadline, rb.send()).await {
            Err(_) => {
                m.fail(ErrorKind::Timeout, "timed out waiting for response headers");
                m.e2e_ms = ms();
                return m;
            }
            Ok(Err(e)) => {
                m.fail(classify(&e), error_chain(&e));
                m.e2e_ms = ms();
                return m;
            }
            Ok(Ok(r)) => r,
        };
        m.ttfb_ms = Some(ms());
        m.http = http_version(resp.version());
        let status = resp.status();
        m.status = Some(status.as_u16());

        if !status.is_success() {
            let body = timeout_at(deadline, resp.bytes()).await.ok().and_then(|r| r.ok()).unwrap_or_default();
            m.fail(
                ErrorKind::from_status(status.as_u16()),
                format!("HTTP {}: {}", status.as_u16(), truncate(&String::from_utf8_lossy(&body), 300)),
            );
            m.e2e_ms = ms();
            return m;
        }

        let framing = self.protocol.framing(&self.target);
        let mut deltas = Vec::with_capacity(8);
        match framing {
            Framing::Whole => match timeout_at(deadline, resp.bytes()).await {
                Err(_) => m.fail(ErrorKind::Timeout, "timed out reading body"),
                Ok(Err(e)) => m.fail(ErrorKind::StreamBroken, error_chain(&e)),
                Ok(Ok(body)) => {
                    let t = ms();
                    self.protocol.parse_whole(&body, &mut deltas);
                    let mut produced = false;
                    for d in deltas.drain(..) {
                        produced |= m.on_delta(d, t);
                    }
                    if produced {
                        m.chunk_ms.push(t);
                    } else if m.error.is_none() {
                        m.fail(
                            ErrorKind::Parse,
                            format!("no output recognized in body: {}", truncate(&String::from_utf8_lossy(&body), 200)),
                        );
                    }
                }
            },
            Framing::Sse | Framing::Ndjson => {
                let mut stream = resp.bytes_stream();
                let mut sse = SseParser::default();
                let mut lines = LineFramer::default();
                let mut events: Vec<SseEvent> = Vec::with_capacity(8);
                let mut ended = false;
                while !m.done {
                    events.clear();
                    match timeout_at(deadline, stream.next()).await {
                        Err(_) => {
                            m.fail(ErrorKind::Timeout, "timed out mid-stream");
                            break;
                        }
                        Ok(None) => {
                            ended = true;
                            match framing {
                                Framing::Sse => sse.finish(&mut events),
                                _ => {
                                    if let Some(rest) = lines.take_rest() {
                                        push_ndjson(rest, &mut events);
                                    }
                                }
                            }
                        }
                        Ok(Some(Err(e))) => {
                            m.fail(ErrorKind::StreamBroken, error_chain(&e));
                            break;
                        }
                        Ok(Some(Ok(bytes))) => match framing {
                            Framing::Sse => sse.push(&bytes, &mut events),
                            _ => {
                                lines.push(&bytes);
                                while let Some(l) = lines.next_line() {
                                    push_ndjson(l, &mut events);
                                }
                            }
                        },
                    }
                    let t = ms();
                    for ev in &events {
                        self.protocol.parse_event(ev, &mut deltas);
                        let mut produced = false;
                        for d in deltas.drain(..) {
                            produced |= m.on_delta(d, t);
                        }
                        if produced {
                            m.chunk_ms.push(t);
                        }
                    }
                    if ended {
                        break;
                    }
                }
            }
        }
        m.e2e_ms = ms();
        if m.error.is_none() && !m.produced_anything() {
            m.fail(ErrorKind::EmptyResponse, "response contained no generated output");
        }
        m
    }
}

fn http_version(v: reqwest::Version) -> Option<HttpVersion> {
    match v {
        reqwest::Version::HTTP_10 => Some(HttpVersion::Http10),
        reqwest::Version::HTTP_11 => Some(HttpVersion::Http11),
        reqwest::Version::HTTP_2 => Some(HttpVersion::Http2),
        reqwest::Version::HTTP_3 => Some(HttpVersion::Http3),
        _ => None,
    }
}

fn push_ndjson(line: String, out: &mut Vec<SseEvent>) {
    if !line.trim().is_empty() {
        out.push(SseEvent { event: None, data: line });
    }
}

fn classify(e: &reqwest::Error) -> ErrorKind {
    if e.is_timeout() {
        ErrorKind::Timeout
    } else if e.is_connect() {
        ErrorKind::Connect
    } else {
        ErrorKind::Other
    }
}

fn error_chain(e: &dyn std::error::Error) -> String {
    let mut s = e.to_string();
    let mut src = e.source();
    while let Some(inner) = src {
        s.push_str(": ");
        s.push_str(&inner.to_string());
        src = inner.source();
    }
    truncate(&s, 500)
}

fn truncate(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    let mut end = n;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}
