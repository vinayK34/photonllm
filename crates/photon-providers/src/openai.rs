// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! OpenAI Chat Completions (and the large family of compatible servers).

use photon_core::Usage;
use serde_json::{json, Value};

use crate::protocol::{u64_at, ChatRequest, Delta, Protocol};
use crate::sse::SseEvent;
use crate::target::{merge_json, ResolvedTarget};

pub struct OpenAi;

pub fn endpoint(url: &str) -> String {
    if url.ends_with("/chat/completions") {
        url.to_string()
    } else {
        format!("{url}/chat/completions")
    }
}

pub fn body(target: &ResolvedTarget, req: &ChatRequest) -> Value {
    let mut messages = Vec::new();
    if let Some(sys) = &req.system {
        messages.push(json!({"role": "system", "content": sys}));
    }
    for m in &req.messages {
        messages.push(json!({"role": m.role, "content": m.content}));
    }
    let mut body = json!({
        "model": target.model,
        "messages": messages,
        "stream": target.stream,
    });
    let param = target.max_tokens_param.as_deref().unwrap_or("max_tokens");
    body[param] = json!(req.max_tokens);
    if let Some(t) = req.temperature {
        body["temperature"] = json!(t);
    }
    if target.stream && target.include_usage {
        body["stream_options"] = json!({"include_usage": true});
    }
    if let Some(extra) = &target.extra_body {
        merge_json(&mut body, extra);
    }
    body
}

pub fn parse_usage(u: &Value) -> Option<Usage> {
    if !u.is_object() {
        return None;
    }
    Some(Usage {
        input_tokens: u64_at(u, "/prompt_tokens"),
        output_tokens: u64_at(u, "/completion_tokens"),
        cached_input_tokens: u64_at(u, "/prompt_tokens_details/cached_tokens"),
        cache_write_tokens: None,
        reasoning_tokens: u64_at(u, "/completion_tokens_details/reasoning_tokens"),
    })
}

fn text_of(v: Option<&Value>) -> Option<&str> {
    v.and_then(|x| x.as_str()).filter(|s| !s.is_empty())
}

fn parse_message_like(m: &Value, out: &mut Vec<Delta>) {
    if let Some(r) = text_of(m.get("reasoning_content")).or_else(|| text_of(m.get("reasoning"))) {
        out.push(Delta::Reasoning(r.to_string()));
    }
    if let Some(c) = text_of(m.get("content")) {
        out.push(Delta::Content(c.to_string()));
    }
    if let Some(calls) = m.get("tool_calls").and_then(|t| t.as_array()) {
        for c in calls {
            let name = c.pointer("/function/name").and_then(|n| n.as_str());
            if c.get("id").and_then(|i| i.as_str()).is_some() || name.is_some() {
                out.push(Delta::ToolCall { name: name.map(String::from) });
            }
            if let Some(args) = text_of(c.pointer("/function/arguments")) {
                out.push(Delta::ToolArgs(args.to_string()));
            }
        }
    }
}

impl Protocol for OpenAi {
    fn build(
        &self,
        client: &reqwest::Client,
        target: &ResolvedTarget,
        req: &ChatRequest,
    ) -> anyhow::Result<reqwest::RequestBuilder> {
        let mut rb = client.post(endpoint(&target.url)).json(&body(target, req));
        if let Some(k) = &target.api_key {
            rb = rb.bearer_auth(k);
        }
        Ok(target.apply_headers(rb))
    }

    fn parse_event(&self, ev: &SseEvent, out: &mut Vec<Delta>) {
        let data = ev.data.trim();
        if data == "[DONE]" {
            out.push(Delta::Done);
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else { return };
        if let Some(err) = v.get("error") {
            out.push(Delta::Error(err.to_string()));
            return;
        }
        if let Some(choices) = v.get("choices").and_then(|c| c.as_array()) {
            for ch in choices {
                if let Some(d) = ch.get("delta") {
                    parse_message_like(d, out);
                } else if let Some(t) = text_of(ch.get("text")) {
                    // legacy /completions style chunks
                    out.push(Delta::Content(t.to_string()));
                }
            }
        }
        if let Some(u) = v.get("usage").and_then(parse_usage) {
            out.push(Delta::Usage(u));
        }
    }

    fn parse_whole(&self, body: &[u8], out: &mut Vec<Delta>) {
        let Ok(v) = serde_json::from_slice::<Value>(body) else { return };
        if let Some(err) = v.get("error") {
            out.push(Delta::Error(err.to_string()));
            return;
        }
        if let Some(choices) = v.get("choices").and_then(|c| c.as_array()) {
            for ch in choices {
                if let Some(m) = ch.get("message") {
                    parse_message_like(m, out);
                }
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
    fn parses_stream_chunks() {
        let p = OpenAi;
        let mut out = vec![];
        p.parse_event(&ev(r#"{"choices":[{"delta":{"role":"assistant","content":""}}]}"#), &mut out);
        assert!(out.is_empty());
        p.parse_event(&ev(r#"{"choices":[{"delta":{"reasoning_content":"hmm"}}]}"#), &mut out);
        p.parse_event(&ev(r#"{"choices":[{"delta":{"content":"Hi"}}]}"#), &mut out);
        p.parse_event(
            &ev(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"f","arguments":""}}]}}]}"#),
            &mut out,
        );
        p.parse_event(
            &ev(r#"{"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":4},"completion_tokens_details":{"reasoning_tokens":2}}}"#),
            &mut out,
        );
        p.parse_event(&ev("[DONE]"), &mut out);
        assert_eq!(out[0], Delta::Reasoning("hmm".into()));
        assert_eq!(out[1], Delta::Content("Hi".into()));
        assert_eq!(out[2], Delta::ToolCall { name: Some("f".into()) });
        match &out[3] {
            Delta::Usage(u) => {
                assert_eq!(u.input_tokens, Some(10));
                assert_eq!(u.cached_input_tokens, Some(4));
                assert_eq!(u.reasoning_tokens, Some(2));
            }
            d => panic!("unexpected {d:?}"),
        }
        assert_eq!(out[4], Delta::Done);
    }

    #[test]
    fn endpoint_normalization() {
        assert_eq!(endpoint("https://api.openai.com/v1"), "https://api.openai.com/v1/chat/completions");
        assert_eq!(endpoint("http://x/v1/chat/completions"), "http://x/v1/chat/completions");
    }
}
