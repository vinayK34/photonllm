// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};

/// Classified failure of a single request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// HTTP 429.
    RateLimited,
    /// Any other 4xx.
    Client4xx,
    /// Any 5xx.
    Server5xx,
    /// Request exceeded the configured timeout.
    Timeout,
    /// DNS / TCP / TLS failure before a response.
    Connect,
    /// The stream broke after headers were received.
    StreamBroken,
    /// The response could not be parsed for this protocol.
    Parse,
    /// The endpoint answered successfully but produced no output.
    EmptyResponse,
    /// An assertion on the response content failed.
    AssertionFailed,
    Other,
}

impl ErrorKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorKind::RateLimited => "rate_limited",
            ErrorKind::Client4xx => "client_4xx",
            ErrorKind::Server5xx => "server_5xx",
            ErrorKind::Timeout => "timeout",
            ErrorKind::Connect => "connect",
            ErrorKind::StreamBroken => "stream_broken",
            ErrorKind::Parse => "parse",
            ErrorKind::EmptyResponse => "empty_response",
            ErrorKind::AssertionFailed => "assertion_failed",
            ErrorKind::Other => "other",
        }
    }

    pub fn from_status(status: u16) -> ErrorKind {
        match status {
            429 => ErrorKind::RateLimited,
            400..=499 => ErrorKind::Client4xx,
            500..=599 => ErrorKind::Server5xx,
            _ => ErrorKind::Other,
        }
    }
}

/// HTTP protocol version a response was received over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum HttpVersion {
    #[serde(rename = "HTTP/1.0")]
    Http10,
    #[serde(rename = "HTTP/1.1")]
    Http11,
    #[serde(rename = "HTTP/2")]
    Http2,
    #[serde(rename = "HTTP/3")]
    Http3,
}

impl HttpVersion {
    pub fn as_str(&self) -> &'static str {
        match self {
            HttpVersion::Http10 => "HTTP/1.0",
            HttpVersion::Http11 => "HTTP/1.1",
            HttpVersion::Http2 => "HTTP/2",
            HttpVersion::Http3 => "HTTP/3",
        }
    }
}

/// Token usage, normalized across providers.
///
/// Normalization rules (adapters must follow them):
/// * `input_tokens` is the **total** prompt size, including cached and
///   cache-write tokens.
/// * `output_tokens` is the **total** generated size, including reasoning.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cached_input_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
}

impl Usage {
    /// Overlay fields that are present in `other`.
    pub fn merge(&mut self, other: &Usage) {
        fn pick(dst: &mut Option<u64>, src: Option<u64>) {
            if src.is_some() {
                *dst = src;
            }
        }
        pick(&mut self.input_tokens, other.input_tokens);
        pick(&mut self.output_tokens, other.output_tokens);
        pick(&mut self.cached_input_tokens, other.cached_input_tokens);
        pick(&mut self.cache_write_tokens, other.cache_write_tokens);
        pick(&mut self.reasoning_tokens, other.reasoning_tokens);
    }
}

/// The raw timeline and accounting of one request.
///
/// Run-relative times (`scheduled_ms`, `sent_ms`) are offsets from the run
/// start. Request-relative times (`ttfb_ms`, `ttft_ms`, `chunk_ms`, ...) are
/// offsets from `sent_ms`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RequestSample {
    pub seq: u64,
    pub stage: u32,
    /// Conversation id (several samples share it in multi-turn workloads).
    pub conversation: u64,
    /// 0-based turn inside the conversation.
    pub turn: u32,
    pub warmup: bool,
    /// When the load generator *intended* to send this request.
    pub scheduled_ms: f64,
    /// When the request was actually sent.
    pub sent_ms: f64,
    /// Response headers received.
    pub ttfb_ms: Option<f64>,
    /// First generated token of any kind (reasoning or answer).
    pub ttft_ms: Option<f64>,
    /// First visible answer token.
    pub first_answer_ms: Option<f64>,
    /// First reasoning/thinking token.
    pub first_reasoning_ms: Option<f64>,
    /// Request complete (last byte).
    pub e2e_ms: f64,
    /// Arrival time of every output-bearing stream event.
    pub chunk_ms: Vec<f64>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
    /// True when token counts were estimated client-side (no usage returned).
    pub tokens_estimated: bool,
    pub tool_calls: u32,
    pub output_chars: u64,
    pub status: Option<u16>,
    /// Protocol the response arrived over (None if no response).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<HttpVersion>,
    pub error: Option<ErrorKind>,
    pub error_message: Option<String>,
}

impl RequestSample {
    pub fn ok(&self) -> bool {
        self.error.is_none()
    }

    /// Time per output token after the first one.
    pub fn tpot_ms(&self) -> Option<f64> {
        let ttft = self.ttft_ms?;
        if self.output_tokens < 2 {
            return None;
        }
        Some((self.e2e_ms - ttft) / (self.output_tokens - 1) as f64)
    }

    /// Gaps between consecutive output-bearing stream events.
    pub fn itls(&self) -> impl Iterator<Item = f64> + '_ {
        self.chunk_ms.windows(2).map(|w| w[1] - w[0])
    }

    /// Decode speed of this request: tokens/s after the first token.
    pub fn decode_tps(&self) -> Option<f64> {
        self.tpot_ms().filter(|t| *t > 0.0).map(|t| 1000.0 / t)
    }

    /// Prompt-processing throughput approximation: input tokens / TTFT.
    pub fn prefill_tps(&self) -> Option<f64> {
        let ttft = self.ttft_ms?;
        (ttft > 0.0 && self.input_tokens > 0).then(|| self.input_tokens as f64 / (ttft / 1000.0))
    }

    /// Time between intended and actual send (load-generator backpressure).
    pub fn sched_lag_ms(&self) -> f64 {
        (self.sent_ms - self.scheduled_ms).max(0.0)
    }

    /// Latency as experienced by a user who arrived at `scheduled_ms`.
    pub fn e2e_incl_queue_ms(&self) -> f64 {
        self.e2e_ms + self.sched_lag_ms()
    }

    pub fn end_ms(&self) -> f64 {
        self.sent_ms + self.e2e_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tpot_and_itl() {
        let s = RequestSample {
            ttft_ms: Some(100.0),
            e2e_ms: 190.0,
            output_tokens: 10,
            chunk_ms: vec![100.0, 110.0, 125.0, 130.0],
            ..Default::default()
        };
        assert_eq!(s.tpot_ms(), Some(10.0));
        assert_eq!(s.itls().collect::<Vec<_>>(), vec![10.0, 15.0, 5.0]);
        assert_eq!(s.decode_tps(), Some(100.0));
    }

    #[test]
    fn tpot_needs_two_tokens() {
        let s = RequestSample { ttft_ms: Some(1.0), e2e_ms: 2.0, output_tokens: 1, ..Default::default() };
        assert_eq!(s.tpot_ms(), None);
    }
}
