// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../web/dist"]
struct Assets;

fn file(path: &str) -> Option<Response> {
    let f = Assets::get(path)?;
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    Some(([(header::CONTENT_TYPE, mime.as_ref()), (header::CACHE_CONTROL, cache)], f.data).into_response())
}

/// Serve the SPA: real files when they exist, index.html for client-side routes.
pub async fn static_handler(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") {
        return (StatusCode::NOT_FOUND, "unknown API route").into_response();
    }
    if !path.is_empty() {
        if let Some(r) = file(path) {
            return r;
        }
    }
    file("index.html").unwrap_or_else(|| (StatusCode::NOT_FOUND, "UI not built").into_response())
}
