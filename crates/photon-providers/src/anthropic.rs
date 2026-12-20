// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Anthropic Messages API.

use photon_core::Usage;
use serde_json::{json, Value};

use crate::protocol::{u64_at, ChatRequest, Delta, Protocol};
use crate::sse::SseEvent;
use crate::target::{merge_json, ResolvedTarget};

pub struct Anthropic;

pub const API_VERSION: &str = "2023-06-01";

pub fn endpoint(url: &str) -> String {
    if url.ends_with("/messages") {
        url.to_string()
    } else if url.ends_with("/v1") {
        format!("{url}/messages")
    } else {
        format!("{url}/v1/messages")
    }
}

/// Anthropic reports input, cache-read and cache-creation separately; normalize to
/// the photon convention where `input_tokens` is the total prompt size.
fn parse_usage(u: &Value) -> Option<Usage> {
    if !u.is_object() {
        return None;
    }
    let base = u64_at(u, "/input_tokens");
    let read = u64_at(u, "/cache_read_input_tokens");
    let write = u64_at(u, "/cache_creation_input_tokens");
    let input = base.map(|b| b + read.unwrap_or(0) + write.unwrap_or(0));
    Some(Usage {
        input_tokens: input,
        output_tokens: u64_at(u, "/output_tokens"),
        cached_input_tokens: read,
        cache_write_tokens: write,
        reasoning_tokens: None,
    })
}

fn parse_content_block(b: &Value, out: &mut Vec<Delta>) {
    match b.get("type").and_then(|t| t.as_str()) {
        Some("text") => {
            if let Some(t) = b.get("text").and_then(|t| t.as_str()).filter(|s| !s.is_empty()) {
                out.push(Delta::Content(t.into()));
            }
        }
        Some("thinking") => {
            if let Some(t) = b.get("thinking").and_then(|t| t.as_str()).filter(|s| !s.is_empty()) {
                out.push(Delta::Reasoning(t.into()));
            }
        }
        Some("tool_use") | Some("server_tool_use") => {
            out.push(Delta::ToolCall { name: b.get("name").and_then(|n| n.as_str()).map(String::from) });
        }
        _ => {}
    }
}

impl Protocol for Anthropic {
    fn build(
        &self,
        client: &reqwest::Client,
        target: &ResolvedTarget,
        req: &ChatRequest,
    ) -> anyhow::Result<reqwest::RequestBuilder> {
        let messages: Vec<Value> = req.messages.iter().map(|m| json!({"role": m.role, "content": m.content})).collect();
        let mut body = json!({
            "model": target.model,
            "messages": messages,
            "max_tokens": req.max_tokens,
            "stream": target.stream,
        });
        if let Some(sys) = &req.system {
            body["system"] = json!(sys);
        }
        if let Some(t) = req.temperature {
            body["temperature"] = json!(t);
        }
        if let Some(extra) = &target.extra_body {
            merge_json(&mut body, extra);
        }
        let mut rb = client.post(endpoint(&target.url)).header("anthropic-version", API_VERSION).json(&body);
        if let Some(k) = &target.api_key {
            rb = rb.header("x-api-key", k);
        }
        Ok(target.apply_headers(rb))
    }

    fn parse_event(&self, ev: &SseEvent, out: &mut Vec<Delta>) {
        let Ok(v) = serde_json::from_str::<Value>(&ev.data) else { return };
        let kind = v.get("type").and_then(|t| t.as_str()).or(ev.event.as_deref()).unwrap_or("");
        match kind {
            "message_start" => {
                if let Some(u) = v.pointer("/message/usage").and_then(parse_usage) {
                    // output_tokens in message_start is a placeholder; keep only input side.
                    out.push(Delta::Usage(Usage { output_tokens: None, ..u }));
                }
            }
            "content_block_start" => {
                if let Some(b) = v.get("content_block") {
                    parse_content_block(b, out);
                }
            }
            "content_block_delta" => {
                let d = &v["delta"];
                match d.get("type").and_then(|t| t.as_str()) {
                    Some("text_delta") => {
                        if let Some(t) = d["text"].as_str().filter(|s| !s.is_empty()) {
                            out.push(Delta::Content(t.into()));
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(t) = d["thinking"].as_str().filter(|s| !s.is_empty()) {
                            out.push(Delta::Reasoning(t.into()));
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(t) = d["partial_json"].as_str().filter(|s| !s.is_empty()) {
                            out.push(Delta::ToolArgs(t.into()));
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(u) = v.get("usage").and_then(parse_usage) {
                    // message_delta carries cumulative output_tokens (and sometimes input).
                    let u = Usage { input_tokens: u.input_tokens.filter(|x| *x > 0), ..u };
                    out.push(Delta::Usage(u));
                }
            }
            "message_stop" => out.push(Delta::Done),
            "error" => out.push(Delta::Error(v.get("error").unwrap_or(&v).to_string())),
            _ => {}
        }
    }

    fn parse_whole(&self, body: &[u8], out: &mut Vec<Delta>) {
        let Ok(v) = serde_json::from_slice::<Value>(body) else { return };
        if v.get("type").and_then(|t| t.as_str()) == Some("error") {
            out.push(Delta::Error(v["error"].to_string()));
            return;
        }
        if let Some(blocks) = v.get("content").and_then(|c| c.as_array()) {
            for b in blocks {
                parse_content_block(b, out);
            }
        }
        if let Some(u) = v.get("usage").and_then(parse_usage) {
            out.push(Delta::Usage(u));
        }
        out.push(Delta::Done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(data: &str) -> SseEvent {
        SseEvent { event: None, data: data.into() }
    }

    #[test]
    fn parses_stream() {
        let p = Anthropic;
        let mut out = vec![];
        p.parse_event(&ev(r#"{"type":"message_start","message":{"usage":{"input_tokens":10,"cache_read_input_tokens":90,"cache_creation_input_tokens":0,"output_tokens":1}}}"#), &mut out);
        p.parse_event(
            &ev(r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#),
            &mut out,
        );
        p.parse_event(
            &ev(r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"let me"}}"#),
            &mut out,
        );
        p.parse_event(
            &ev(r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hello"}}"#),
            &mut out,
        );
        p.parse_event(&ev(r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"t","name":"search","input":{}}}"#), &mut out);
        p.parse_event(
            &ev(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":42}}"#),
            &mut out,
        );
        p.parse_event(&ev(r#"{"type":"message_stop"}"#), &mut out);

        let mut usage = Usage::default();
        for d in &out {
            if let Delta::Usage(u) = d {
                usage.merge(u);
            }
        }
        assert_eq!(usage.input_tokens, Some(100));
        assert_eq!(usage.cached_input_tokens, Some(90));
        assert_eq!(usage.output_tokens, Some(42));
        assert!(out.contains(&Delta::Reasoning("let me".into())));
        assert!(out.contains(&Delta::Content("Hello".into())));
        assert!(out.contains(&Delta::ToolCall { name: Some("search".into()) }));
        assert_eq!(out.last(), Some(&Delta::Done));
    }

    #[test]
    fn endpoint_normalization() {
        assert_eq!(endpoint("https://api.anthropic.com"), "https://api.anthropic.com/v1/messages");
        assert_eq!(endpoint("https://api.anthropic.com/v1"), "https://api.anthropic.com/v1/messages");
    }
}
