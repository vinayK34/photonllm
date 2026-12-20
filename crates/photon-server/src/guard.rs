// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Request guard against DNS rebinding and cross-site requests.
//!
//! The server holds API keys and will send them to target URLs, so it must only
//! answer requests that were addressed to it by name (Host) and that come from
//! its own UI (Origin). A page on another site can neither read responses
//! (Host check defeats DNS rebinding) nor fire state-changing requests
//! (Origin check defeats CSRF and cross-site WebSocket hijacking).

use axum::extract::{Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::AppState;

/// Host part of an authority (`host[:port]` or `[v6]:port`), lowercased.
pub fn host_of(authority: &str) -> String {
    let a = authority.trim();
    let host = if let Some(rest) = a.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        a.rsplit_once(':').map(|(h, p)| if p.chars().all(|c| c.is_ascii_digit()) { h } else { a }).unwrap_or(a)
    };
    host.to_ascii_lowercase()
}

/// `scheme://authority` of a URL, lowercased (used to detect a target moving to another server).
pub fn origin_of(url: &str) -> String {
    let (scheme, rest) = url.trim().split_once("://").unwrap_or(("", url.trim()));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    format!("{}://{}", scheme.to_ascii_lowercase(), authority.to_ascii_lowercase())
}

pub const LOOPBACK_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

pub async fn host_guard(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let allowed = |h: &str| st.allowed_hosts.iter().any(|a| a == h);

    let host = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()).map(host_of);
    if !host.as_deref().is_some_and(allowed) {
        return (StatusCode::FORBIDDEN, "photonllm: unexpected Host header (use --allow-host to permit it)")
            .into_response();
    }
    if let Some(origin) = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        // "null" is an opaque origin (sandboxed iframe, file://) and is never trusted.
        let o = host_of(origin.split_once("://").map(|(_, r)| r).unwrap_or(origin));
        if origin == "null" || !allowed(&o) {
            return (StatusCode::FORBIDDEN, "photonllm: cross-origin request refused").into_response();
        }
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        assert_eq!(host_of("127.0.0.1:7878"), "127.0.0.1");
        assert_eq!(host_of("LOCALHOST"), "localhost");
        assert_eq!(host_of("[::1]:7878"), "::1");
        assert_eq!(host_of("evil.example:7878"), "evil.example");
    }

    #[test]
    fn origins() {
        assert_eq!(origin_of("https://api.openai.com/v1"), "https://api.openai.com");
        assert_eq!(origin_of("https://API.openai.com:443/v1/chat"), "https://api.openai.com:443");
        assert_ne!(origin_of("https://api.openai.com/v1"), origin_of("https://evil.example/v1"));
        assert_eq!(origin_of("http://x:8000/v1?a=1"), "http://x:8000");
    }
}
