// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Project attribution, shipped inside the binary so it travels with every copy.

use axum::Json;
use serde_json::{json, Value};

pub const COPYRIGHT: &str = "Copyright 2026 Vinay Kumar";
pub const LICENSE_ID: &str = "Apache-2.0";
pub const NOTICE: &str = include_str!("../../../NOTICE");
pub const LICENSE: &str = include_str!("../../../LICENSE");

pub async fn about() -> Json<Value> {
    Json(json!({
        "name": "photonllm",
        "version": env!("CARGO_PKG_VERSION"),
        "copyright": COPYRIGHT,
        "authors": env!("CARGO_PKG_AUTHORS"),
        "license": LICENSE_ID,
        "repository": env!("CARGO_PKG_REPOSITORY"),
        "notice": NOTICE,
        "license_text": LICENSE,
    }))
}
