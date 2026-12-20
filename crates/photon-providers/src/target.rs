// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};

use crate::generic::GenericSpec;
use crate::Protocol;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtocolKind {
    /// OpenAI Chat Completions and every compatible server
    /// (vLLM, TGI, SGLang, Ollama, LM Studio, llama.cpp, Groq, Together, OpenRouter, Azure, ...).
    Openai,
    Anthropic,
    Gemini,
    /// Any HTTP chat / agent endpoint described by a request template and JSON pointers.
    Generic,
}

fn yes() -> bool {
    true
}

/// User-facing target description (serializable, may reference secrets by env var).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetConfig {
    pub protocol: ProtocolKind,
    /// Base URL (e.g. `https://api.openai.com/v1`) or a full endpoint URL.
    pub url: String,
    #[serde(default)]
    pub model: String,
    /// Literal API key. Prefer `api_key_env`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// Name of an environment variable holding the API key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// JSON merged into the request body (e.g. `{"ignore_eos": true}` for vLLM).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_body: Option<serde_json::Value>,
    #[serde(default = "yes")]
    pub stream: bool,
    /// OpenAI: send `stream_options.include_usage` (disable for servers that reject it).
    #[serde(default = "yes")]
    pub include_usage: bool,
    /// OpenAI: name of the output-length parameter (`max_tokens` by default;
    /// newer OpenAI reasoning models need `max_completion_tokens`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens_param: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generic: Option<GenericSpec>,
    /// HTTP proxy handling. A proxy adds latency to every measurement.
    #[serde(default)]
    pub proxy: ProxyMode,
    /// HTTP protocol. HTTP/1.1 by default so "concurrency N" means N connections.
    #[serde(default)]
    pub http_version: HttpVersionMode,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HttpVersionMode {
    /// One request per connection at a time (N concurrent requests = N connections).
    #[default]
    Http1,
    /// Negotiate via TLS ALPN: HTTP/2 if the server offers it (requests may multiplex).
    Auto,
    /// Force HTTP/2 (prior knowledge; also works for cleartext h2c servers).
    Http2,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    /// Use HTTP(S)_PROXY from the environment, except for loopback targets.
    #[default]
    Auto,
    /// Never use a proxy.
    None,
    /// Use this proxy URL.
    #[serde(untagged)]
    Url(String),
}

impl TargetConfig {
    /// A copy that is safe to persist or print.
    pub fn redacted(&self) -> TargetConfig {
        let mut t = self.clone();
        if t.api_key.is_some() {
            t.api_key = Some("***".into());
        }
        for (k, v) in t.headers.iter_mut() {
            let k = k.to_ascii_lowercase();
            if k.contains("auth") || k.contains("key") || k.contains("token") {
                *v = "***".into();
            }
        }
        t
    }

    pub fn resolve(&self) -> anyhow::Result<ResolvedTarget> {
        let api_key = match (&self.api_key, &self.api_key_env) {
            (Some(k), _) if !k.is_empty() => Some(k.clone()),
            (_, Some(env)) if !env.is_empty() => {
                Some(std::env::var(env).with_context(|| format!("environment variable {env} is not set"))?)
            }
            _ => None,
        };
        if self.url.trim().is_empty() {
            bail!("target url is empty");
        }
        if self.protocol == ProtocolKind::Generic && self.generic.is_none() {
            bail!("protocol 'generic' requires a 'generic' spec");
        }
        if matches!(self.protocol, ProtocolKind::Openai | ProtocolKind::Anthropic | ProtocolKind::Gemini)
            && self.model.is_empty()
        {
            bail!("target model is required for protocol {:?}", self.protocol);
        }
        Ok(ResolvedTarget {
            protocol: self.protocol,
            url: self.url.trim().trim_end_matches('/').to_string(),
            model: self.model.clone(),
            api_key,
            headers: self.headers.clone(),
            extra_body: self.extra_body.clone(),
            stream: self.stream,
            include_usage: self.include_usage,
            max_tokens_param: self.max_tokens_param.clone(),
            generic: self.generic.clone(),
            proxy: self.proxy.clone(),
            http_version: self.http_version,
        })
    }
}

/// Target with secrets resolved. Never serialize this.
#[derive(Clone)]
pub struct ResolvedTarget {
    pub protocol: ProtocolKind,
    pub url: String,
    pub model: String,
    pub api_key: Option<String>,
    pub headers: BTreeMap<String, String>,
    pub extra_body: Option<serde_json::Value>,
    pub stream: bool,
    pub include_usage: bool,
    pub max_tokens_param: Option<String>,
    pub generic: Option<GenericSpec>,
    pub proxy: ProxyMode,
    pub http_version: HttpVersionMode,
}

impl ResolvedTarget {
    /// True when the URL points at this machine (localhost, 127.0.0.0/8, ::1).
    pub fn is_loopback(&self) -> bool {
        let rest = self.url.split("://").nth(1).unwrap_or(&self.url);
        let authority = rest.split('/').next().unwrap_or("");
        let host = if authority.starts_with('[') {
            authority.trim_start_matches('[').split(']').next().unwrap_or("")
        } else {
            authority.rsplit_once(':').map(|(h, _)| h).unwrap_or(authority)
        };
        host.eq_ignore_ascii_case("localhost")
            || host.parse::<std::net::IpAddr>().map(|ip| ip.is_loopback()).unwrap_or(false)
    }

    pub fn protocol_impl(&self) -> Arc<dyn Protocol> {
        match self.protocol {
            ProtocolKind::Openai => Arc::new(crate::openai::OpenAi),
            ProtocolKind::Anthropic => Arc::new(crate::anthropic::Anthropic),
            ProtocolKind::Gemini => Arc::new(crate::gemini::Gemini),
            ProtocolKind::Generic => {
                Arc::new(crate::generic::Generic(self.generic.clone().unwrap_or_else(GenericSpec::openai_like)))
            }
        }
    }

    /// Apply user headers on top of a request.
    pub(crate) fn apply_headers(&self, mut rb: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        for (k, v) in &self.headers {
            rb = rb.header(k, v);
        }
        rb
    }
}

/// Deep-merge `extra` into `base` (objects merge, everything else replaces).
pub fn merge_json(base: &mut serde_json::Value, extra: &serde_json::Value) {
    match (base, extra) {
        (serde_json::Value::Object(b), serde_json::Value::Object(e)) => {
            for (k, v) in e {
                merge_json(b.entry(k.clone()).or_insert(serde_json::Value::Null), v);
            }
        }
        (b, e) => *b = e.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(url: &str) -> ResolvedTarget {
        TargetConfig {
            protocol: ProtocolKind::Openai,
            url: url.into(),
            model: "m".into(),
            api_key: None,
            api_key_env: None,
            headers: Default::default(),
            extra_body: None,
            stream: true,
            include_usage: true,
            max_tokens_param: None,
            generic: None,
            proxy: ProxyMode::Auto,
            http_version: Default::default(),
        }
        .resolve()
        .unwrap()
    }

    #[test]
    fn loopback_detection() {
        assert!(t("http://127.0.0.1:8089/v1").is_loopback());
        assert!(t("http://localhost/v1").is_loopback());
        assert!(t("http://[::1]:80/v1").is_loopback());
        assert!(!t("https://api.openai.com/v1").is_loopback());
    }

    #[test]
    fn proxy_mode_yaml() {
        let p: ProxyMode = serde_json::from_str("\"none\"").unwrap();
        assert_eq!(p, ProxyMode::None);
        let p: ProxyMode = serde_json::from_str("\"http://proxy:8080\"").unwrap();
        assert_eq!(p, ProxyMode::Url("http://proxy:8080".into()));
    }
}
