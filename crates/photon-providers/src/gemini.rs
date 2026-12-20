// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Google Gemini `generateContent` / `streamGenerateContent`.

use photon_core::Usage;
use serde_json::{json, Value};

use crate::protocol::{u64_at, ChatRequest, Delta, Protocol};
use crate::sse::SseEvent;
use crate::target::{merge_json, ResolvedTarget};

pub struct Gemini;

pub fn endpoint(url: &str, model: &str, stream: bool) -> String {
    if url.contains(":generateContent") || url.contains(":streamGenerateContent") {
        return url.to_string();
    }
    let base = if url.ends_with("/v1beta") || url.ends_with("/v1") || url.ends_with("/v1alpha") {
        url.to_string()
    } else {
        format!("{url}/v1beta")
    };
    if stream {
        format!("{base}/models/{model}:streamGenerateContent?alt=sse")
    } else {
        format!("{base}/models/{model}:generateContent")
    }
}

/// Gemini's `candidatesTokenCount` excludes thoughts; photon's output includes them.
fn parse_usage(u: &Value) -> Option<Usage> {
    if !u.is_object() {
        return None;
    }
    let cand = u64_at(u, "/candidatesTokenCount");
    let thoughts = u64_at(u, "/thoughtsTokenCount");
    let output = match (cand, thoughts) {
        (None, None) => None,
        (c, t) => Some(c.unwrap_or(0) + t.unwrap_or(0)),
    };
    Some(Usage {
        input_tokens: u64_at(u, "/promptTokenCount"),
        output_tokens: output,
        cached_input_tokens: u64_at(u, "/cachedContentTokenCount"),
        cache_write_tokens: None,
        reasoning_tokens: thoughts,
    })
}

fn parse_response(v: &Value, out: &mut Vec<Delta>) {
    if let Some(err) = v.get("error") {
        out.push(Delta::Error(err.to_string()));
        return;
    }
    if let Some(cands) = v.get("candidates").and_then(|c| c.as_array()) {
        for c in cands {
            let Some(parts) = c.pointer("/content/parts").and_then(|p| p.as_array()) else { continue };
            for p in parts {
                if let Some(t) = p.get("text").and_then(|t| t.as_str()).filter(|s| !s.is_empty()) {
                    if p.get("thought").and_then(|x| x.as_bool()) == Some(true) {
                        out.push(Delta::Reasoning(t.into()));
                    } else {
                        out.push(Delta::Content(t.into()));
                    }
                }
                if let Some(fc) = p.get("functionCall") {
                    out.push(Delta::ToolCall { name: fc.get("name").and_then(|n| n.as_str()).map(String::from) });
                }
            }
        }
    }
    if let Some(u) = v.get("usageMetadata").and_then(parse_usage) {
        out.push(Delta::Usage(u));
    }
}

impl Protocol for Gemini {
    fn build(
        &self,
        client: &reqwest::Client,
        target: &ResolvedTarget,
        req: &ChatRequest,
    ) -> anyhow::Result<reqwest::RequestBuilder> {
        let contents: Vec<Value> = req
            .messages
            .iter()
            .map(|m| {
                let role = if m.role == "assistant" { "model" } else { "user" };
                json!({"role": role, "parts": [{"text": m.content}]})
            })
            .collect();
        let mut gen = json!({"maxOutputTokens": req.max_tokens});
        if let Some(t) = req.temperature {
            gen["temperature"] = json!(t);
        }
        let mut body = json!({"contents": contents, "generationConfig": gen});
        if let Some(sys) = &req.system {
            body["systemInstruction"] = json!({"parts": [{"text": sys}]});
        }
        if let Some(extra) = &target.extra_body {
            merge_json(&mut body, extra);
        }
        let mut rb = client.post(endpoint(&target.url, &target.model, target.stream)).json(&body);
        if let Some(k) = &target.api_key {
            rb = rb.header("x-goog-api-key", k);
        }
        Ok(target.apply_headers(rb))
    }

    fn parse_event(&self, ev: &SseEvent, out: &mut Vec<Delta>) {
        if let Ok(v) = serde_json::from_str::<Value>(&ev.data) {
            parse_response(&v, out);
        }
    }

    fn parse_whole(&self, body: &[u8], out: &mut Vec<Delta>) {
        if let Ok(v) = serde_json::from_slice::<Value>(body) {
            // Non-SSE stream bodies are a JSON array of responses.
            match &v {
                Value::Array(items) => items.iter().for_each(|i| parse_response(i, out)),
                _ => parse_response(&v, out),
            }
        }
        out.push(Delta::Done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chunk_with_thoughts() {
        let mut out = vec![];
        let data = r#"{"candidates":[{"content":{"parts":[{"text":"think","thought":true},{"text":"Hi"}],"role":"model"}}],
            "usageMetadata":{"promptTokenCount":7,"candidatesTokenCount":3,"thoughtsTokenCount":5}}"#;
        Gemini.parse_event(&SseEvent { event: None, data: data.into() }, &mut out);
        assert_eq!(out[0], Delta::Reasoning("think".into()));
        assert_eq!(out[1], Delta::Content("Hi".into()));
        match &out[2] {
            Delta::Usage(u) => {
                assert_eq!(u.output_tokens, Some(8));
                assert_eq!(u.reasoning_tokens, Some(5));
            }
            d => panic!("{d:?}"),
        }
    }

    #[test]
    fn endpoint_building() {
        assert_eq!(
            endpoint("https://generativelanguage.googleapis.com", "gemini-2.5-flash", true),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse"
        );
    }
}
