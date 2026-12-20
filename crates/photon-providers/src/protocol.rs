// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

use photon_core::Usage;
use serde::{Deserialize, Serialize};

use crate::sse::SseEvent;
use crate::target::ResolvedTarget;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    pub content: String,
}

impl Message {
    pub fn user(content: impl Into<String>) -> Self {
        Self { role: "user".into(), content: content.into() }
    }
    pub fn assistant(content: impl Into<String>) -> Self {
        Self { role: "assistant".into(), content: content.into() }
    }
}

/// A protocol-neutral chat request.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChatRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    pub messages: Vec<Message>,
    pub max_tokens: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
}

impl ChatRequest {
    /// The concatenated prompt text (used by templates and token estimation).
    pub fn prompt_text(&self) -> String {
        let mut s = String::new();
        if let Some(sys) = &self.system {
            s.push_str(sys);
            s.push('\n');
        }
        for m in &self.messages {
            s.push_str(&m.content);
            s.push('\n');
        }
        s
    }

    pub fn last_user(&self) -> &str {
        self.messages.iter().rev().find(|m| m.role == "user").map(|m| m.content.as_str()).unwrap_or("")
    }
}

/// One meaningful thing that happened in the response stream.
#[derive(Debug, Clone, PartialEq)]
pub enum Delta {
    /// Visible answer text.
    Content(String),
    /// Reasoning / thinking text.
    Reasoning(String),
    /// A new tool call started.
    ToolCall {
        name: Option<String>,
    },
    /// Streamed tool-call arguments (generated tokens).
    ToolArgs(String),
    /// A generic agent event that is neither text nor a tool call (step boundary etc).
    Event,
    Usage(Usage),
    Done,
    /// The server reported an error inside the stream.
    Error(String),
}

/// How response bodies are framed on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Framing {
    Sse,
    Ndjson,
    /// A single JSON (or text) document.
    Whole,
}

pub trait Protocol: Send + Sync {
    fn build(
        &self,
        client: &reqwest::Client,
        target: &ResolvedTarget,
        req: &ChatRequest,
    ) -> anyhow::Result<reqwest::RequestBuilder>;

    fn framing(&self, target: &ResolvedTarget) -> Framing {
        if target.stream {
            Framing::Sse
        } else {
            Framing::Whole
        }
    }

    /// Translate one streamed event (SSE event or NDJSON line) into deltas.
    fn parse_event(&self, ev: &SseEvent, out: &mut Vec<Delta>);

    /// Translate a complete (non-streamed) body into deltas.
    fn parse_whole(&self, body: &[u8], out: &mut Vec<Delta>);
}

/// Helper: read an optional u64 at a JSON pointer.
pub(crate) fn u64_at(v: &serde_json::Value, ptr: &str) -> Option<u64> {
    v.pointer(ptr).and_then(|x| x.as_u64())
}
