// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Generic HTTP chat / agent endpoint.
//!
//! The request is a JSON template; the response is interpreted with
//! JSON pointers (RFC 6901) and event-name lists. This lets photonllm time
//! agent frameworks (LangServe, custom FastAPI/Express agents, Dify, Flowise,
//! n8n webhooks, ...) without writing code.
//!
//! Template placeholders inside string values:
//! `{{prompt}}` (last user message), `{{system}}`, `{{model}}`, `{{request_id}}`.
//! A string that is exactly `{{messages}}` becomes the OpenAI-style messages
//! array; exactly `{{max_tokens}}` / `{{temperature}}` become numbers.

use std::sync::atomic::{AtomicU64, Ordering};

use photon_core::Usage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::protocol::{ChatRequest, Delta, Framing, Protocol};
use crate::sse::SseEvent;
use crate::target::ResolvedTarget;

fn post() -> String {
    "POST".into()
}
fn sse() -> Framing {
    Framing::Sse
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsagePointers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GenericSpec {
    #[serde(default = "post")]
    pub method: String,
    /// Request body template. `null` sends no body.
    #[serde(default)]
    pub body: Value,
    #[serde(default = "sse")]
    pub framing: Framing,
    /// Header used for the API key (default `Authorization`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_header: Option<String>,
    /// Prefix for the key value (default `Bearer ` when the header is Authorization).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_prefix: Option<String>,
    /// Pointer to answer text in each event (e.g. `/choices/0/delta/content`, `/text`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Pointer to reasoning text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    /// Treat non-JSON event data as answer text.
    #[serde(default)]
    pub raw_text: bool,
    /// Pointer to the event type inside the JSON (otherwise the SSE `event:` name is used).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_type: Option<String>,
    /// Pointer whose presence (non-null) signals a tool call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call: Option<String>,
    /// Event types that count as tool calls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_call_events: Vec<String>,
    /// Event types that count as agent steps (recorded as events).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub step_events: Vec<String>,
    /// Event types that end the response.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub done_events: Vec<String>,
    /// Raw data value that ends the response (e.g. `[DONE]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_data: Option<String>,
    /// Pointer to an error message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub usage: UsagePointers,
}

impl GenericSpec {
    /// A spec equivalent to an OpenAI-compatible streaming endpoint (good starting point).
    pub fn openai_like() -> Self {
        GenericSpec {
            method: "POST".into(),
            body: json!({
                "model": "{{model}}",
                "messages": "{{messages}}",
                "max_tokens": "{{max_tokens}}",
                "stream": true
            }),
            framing: Framing::Sse,
            auth_header: None,
            auth_prefix: None,
            content: Some("/choices/0/delta/content".into()),
            reasoning: Some("/choices/0/delta/reasoning_content".into()),
            raw_text: false,
            event_type: None,
            tool_call: Some("/choices/0/delta/tool_calls/0/id".into()),
            tool_call_events: vec![],
            step_events: vec![],
            done_events: vec![],
            done_data: Some("[DONE]".into()),
            error: Some("/error".into()),
            usage: UsagePointers {
                input: Some("/usage/prompt_tokens".into()),
                output: Some("/usage/completion_tokens".into()),
                cached: Some("/usage/prompt_tokens_details/cached_tokens".into()),
                reasoning: Some("/usage/completion_tokens_details/reasoning_tokens".into()),
            },
        }
    }
}

static REQ_COUNTER: AtomicU64 = AtomicU64::new(0);

fn request_id() -> String {
    let n = REQ_COUNTER.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("photon-{t:x}-{n}")
}

pub fn render(template: &Value, target: &ResolvedTarget, req: &ChatRequest, rid: &str) -> Value {
    match template {
        Value::String(s) => match s.as_str() {
            "{{messages}}" => {
                let mut msgs = Vec::new();
                if let Some(sys) = &req.system {
                    msgs.push(json!({"role": "system", "content": sys}));
                }
                msgs.extend(req.messages.iter().map(|m| json!({"role": m.role, "content": m.content})));
                Value::Array(msgs)
            }
            "{{max_tokens}}" => json!(req.max_tokens),
            "{{temperature}}" => req.temperature.map(|t| json!(t)).unwrap_or(Value::Null),
            _ => Value::String(
                s.replace("{{prompt}}", req.last_user())
                    .replace("{{system}}", req.system.as_deref().unwrap_or(""))
                    .replace("{{model}}", &target.model)
                    .replace("{{request_id}}", rid),
            ),
        },
        Value::Array(a) => Value::Array(a.iter().map(|v| render(v, target, req, rid)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), render(v, target, req, rid))).collect()),
        v => v.clone(),
    }
}

fn str_at<'a>(v: &'a Value, ptr: &Option<String>) -> Option<&'a str> {
    ptr.as_deref().and_then(|p| v.pointer(p)).and_then(|x| x.as_str()).filter(|s| !s.is_empty())
}

fn u64_ptr(v: &Value, ptr: &Option<String>) -> Option<u64> {
    ptr.as_deref().and_then(|p| v.pointer(p)).and_then(|x| x.as_u64())
}

fn interpret(spec: &GenericSpec, event_name: Option<&str>, v: &Value, out: &mut Vec<Delta>) {
    if let Some(e) = spec.error.as_deref().and_then(|p| v.pointer(p)).filter(|e| !e.is_null()) {
        out.push(Delta::Error(e.as_str().map(String::from).unwrap_or_else(|| e.to_string())));
        return;
    }
    let ty = str_at(v, &spec.event_type).or(event_name);
    if let Some(r) = str_at(v, &spec.reasoning) {
        out.push(Delta::Reasoning(r.into()));
    }
    if let Some(c) = str_at(v, &spec.content) {
        out.push(Delta::Content(c.into()));
    }
    let tool_by_ptr = spec.tool_call.as_deref().and_then(|p| v.pointer(p)).is_some_and(|x| !x.is_null());
    let tool_by_event = ty.is_some_and(|t| spec.tool_call_events.iter().any(|e| e == t));
    if tool_by_ptr || tool_by_event {
        out.push(Delta::ToolCall { name: None });
    } else if ty.is_some_and(|t| spec.step_events.iter().any(|e| e == t)) {
        out.push(Delta::Event);
    }
    let u = Usage {
        input_tokens: u64_ptr(v, &spec.usage.input),
        output_tokens: u64_ptr(v, &spec.usage.output),
        cached_input_tokens: u64_ptr(v, &spec.usage.cached),
        cache_write_tokens: None,
        reasoning_tokens: u64_ptr(v, &spec.usage.reasoning),
    };
    if u != Usage::default() {
        out.push(Delta::Usage(u));
    }
    if ty.is_some_and(|t| spec.done_events.iter().any(|e| e == t)) {
        out.push(Delta::Done);
    }
}

/// Protocol driven by a [`GenericSpec`].
pub struct Generic(pub GenericSpec);

impl Protocol for Generic {
    fn build(
        &self,
        client: &reqwest::Client,
        target: &ResolvedTarget,
        req: &ChatRequest,
    ) -> anyhow::Result<reqwest::RequestBuilder> {
        let spec = &self.0;
        let rid = request_id();
        let method = reqwest::Method::from_bytes(spec.method.to_ascii_uppercase().as_bytes())?;
        let url = target.url.replace("{{request_id}}", &rid).replace("{{model}}", &target.model);
        let mut rb = client.request(method, url);
        if !spec.body.is_null() {
            rb = rb.json(&render(&spec.body, target, req, &rid));
        }
        if let Some(k) = &target.api_key {
            let header = spec.auth_header.as_deref().unwrap_or("Authorization");
            let default_prefix = if header.eq_ignore_ascii_case("authorization") { "Bearer " } else { "" };
            let prefix = spec.auth_prefix.as_deref().unwrap_or(default_prefix);
            rb = rb.header(header, format!("{prefix}{k}"));
        }
        Ok(target.apply_headers(rb))
    }

    fn framing(&self, _target: &ResolvedTarget) -> Framing {
        self.0.framing
    }

    fn parse_event(&self, ev: &SseEvent, out: &mut Vec<Delta>) {
        let data = ev.data.trim();
        if self.0.done_data.as_deref() == Some(data) {
            out.push(Delta::Done);
            return;
        }
        match serde_json::from_str::<Value>(data) {
            Ok(v) => interpret(&self.0, ev.event.as_deref(), &v, out),
            Err(_) => {
                if self.0.raw_text && !data.is_empty() {
                    out.push(Delta::Content(ev.data.clone()));
                }
                if ev.event.as_deref().is_some_and(|t| self.0.done_events.iter().any(|e| e == t)) {
                    out.push(Delta::Done);
                }
            }
        }
    }

    fn parse_whole(&self, body: &[u8], out: &mut Vec<Delta>) {
        match serde_json::from_slice::<Value>(body) {
            Ok(Value::Array(items)) => items.iter().for_each(|i| interpret(&self.0, None, i, out)),
            Ok(v) => interpret(&self.0, None, &v, out),
            Err(_) if self.0.raw_text => {
                let s = String::from_utf8_lossy(body);
                if !s.trim().is_empty() {
                    out.push(Delta::Content(s.into_owned()));
                }
            }
            Err(_) => {}
        }
        out.push(Delta::Done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Message;

    fn target(spec: GenericSpec) -> ResolvedTarget {
        ResolvedTarget {
            protocol: crate::ProtocolKind::Generic,
            url: "http://x".into(),
            model: "m".into(),
            api_key: None,
            headers: Default::default(),
            extra_body: None,
            stream: true,
            include_usage: true,
            max_tokens_param: None,
            generic: Some(spec),
            proxy: Default::default(),
            http_version: Default::default(),
        }
    }

    #[test]
    fn renders_template() {
        let spec = GenericSpec {
            body: json!({"input": {"question": "{{prompt}}", "history": "{{messages}}"}, "n": "{{max_tokens}}", "m": "use {{model}}"}),
            ..GenericSpec::openai_like()
        };
        let t = target(spec.clone());
        let req = ChatRequest { messages: vec![Message::user("hello")], max_tokens: 7, ..Default::default() };
        let v = render(&spec.body, &t, &req, "r1");
        assert_eq!(v["input"]["question"], "hello");
        assert_eq!(v["input"]["history"][0]["content"], "hello");
        assert_eq!(v["n"], 7);
        assert_eq!(v["m"], "use m");
    }

    #[test]
    fn agent_events() {
        let spec = GenericSpec {
            body: Value::Null,
            content: Some("/data/chunk".into()),
            event_type: Some("/event".into()),
            tool_call_events: vec!["on_tool_start".into()],
            step_events: vec!["on_chain_start".into()],
            done_events: vec!["end".into()],
            ..GenericSpec::openai_like()
        };
        let p = Generic(spec);
        let mut out = vec![];
        for d in [
            r#"{"event":"on_chain_start"}"#,
            r#"{"event":"on_tool_start","name":"search"}"#,
            r#"{"event":"on_chat_model_stream","data":{"chunk":"Hi"}}"#,
            r#"{"event":"end"}"#,
        ] {
            p.parse_event(&SseEvent { event: None, data: d.into() }, &mut out);
        }
        assert_eq!(out, vec![Delta::Event, Delta::ToolCall { name: None }, Delta::Content("Hi".into()), Delta::Done]);
    }
}
