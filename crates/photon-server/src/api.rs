// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::Json;
use photon_core::Pricing;
use photon_engine::RunConfig;
use photon_providers::{ChatRequest, Executor, Message, TargetConfig};
use photon_store::{secrets, TargetRecord};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::error::{ApiError, ApiResult};
use crate::guard;
use crate::AppState;

pub async fn health() -> Json<Value> {
    Json(json!({"ok": true, "version": env!("CARGO_PKG_VERSION")}))
}

// ---- targets -----------------------------------------------------------

#[derive(Deserialize)]
pub struct TargetBody {
    pub name: String,
    pub target: TargetConfig,
    #[serde(default)]
    pub pricing: Option<Pricing>,
    /// New API key. Omit to keep the stored one; empty string removes it.
    #[serde(default)]
    pub api_key: Option<String>,
}

/// Keyring access is a synchronous OS call (D-Bus on Linux can block for seconds),
/// so it runs on the blocking pool instead of an async worker.
async fn keyring<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> ApiResult<T> {
    Ok(tokio::task::spawn_blocking(f).await.map_err(anyhow::Error::from)??)
}

pub async fn secret_get(id: &str) -> ApiResult<Option<String>> {
    let id = id.to_owned();
    keyring(move || secrets::get(&id)).await
}

async fn apply_secret(id: &str, api_key: Option<&str>, has_secret: bool) -> ApiResult<bool> {
    let id = id.to_owned();
    match api_key.map(str::to_owned) {
        None => Ok(has_secret),
        Some(k) if k.is_empty() => {
            keyring(move || secrets::delete(&id)).await?;
            Ok(false)
        }
        Some(k) => {
            keyring(move || secrets::set(&id, &k)).await?;
            Ok(true)
        }
    }
}

pub async fn list_targets(State(st): State<AppState>) -> ApiResult<Json<Vec<TargetRecord>>> {
    Ok(Json(st.store.list_targets().await?))
}

pub async fn get_target(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<TargetRecord>> {
    st.store.get_target(&id).await?.map(Json).ok_or_else(|| ApiError::not_found("target"))
}

pub async fn create_target(State(st): State<AppState>, Json(b): Json<TargetBody>) -> ApiResult<Json<TargetRecord>> {
    let id = uuid::Uuid::new_v4().to_string();
    // Literal keys in the config are moved to the keyring as well.
    let key = b.api_key.clone().or_else(|| b.target.api_key.clone());
    let has_secret = apply_secret(&id, key.as_deref(), false).await?;
    let rec = TargetRecord {
        id: id.clone(),
        name: b.name,
        target: TargetConfig { api_key: None, ..b.target },
        pricing: b.pricing,
        has_secret,
        created_at: String::new(),
        updated_at: String::new(),
    };
    st.store.upsert_target(&rec).await?;
    Ok(Json(st.store.get_target(&id).await?.expect("just inserted")))
}

pub async fn update_target(
    State(st): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<TargetBody>,
) -> ApiResult<Json<TargetRecord>> {
    let existing = st.store.get_target(&id).await?.ok_or_else(|| ApiError::not_found("target"))?;
    let key = b.api_key.clone().or_else(|| b.target.api_key.clone());
    // A stored key is bound to the server it was entered for. Moving the target to a
    // different scheme/host/port without supplying a key again drops the old key, so
    // a key can never be redirected to another server by editing the URL.
    let moved = guard::origin_of(&existing.target.url) != guard::origin_of(&b.target.url);
    let key = match (moved, key) {
        (true, None) if existing.has_secret => Some(String::new()),
        (_, k) => k,
    };
    let has_secret = apply_secret(&id, key.as_deref(), existing.has_secret).await?;
    let rec = TargetRecord {
        name: b.name,
        target: TargetConfig { api_key: None, ..b.target },
        pricing: b.pricing,
        has_secret,
        ..existing
    };
    st.store.upsert_target(&rec).await?;
    Ok(Json(st.store.get_target(&id).await?.expect("exists")))
}

pub async fn delete_target(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let kid = id.clone();
    if let Err(e) = keyring(move || secrets::delete(&kid)).await {
        tracing::warn!("target {id}: could not remove API key from OS keyring: {}", e.1);
    }
    let deleted = st.store.delete_target(&id).await?;
    Ok(Json(json!({"deleted": deleted})))
}

/// Load a stored target with its secret filled in.
pub async fn resolve_target(st: &AppState, id: &str) -> ApiResult<TargetRecord> {
    let mut rec = st.store.get_target(id).await?.ok_or_else(|| ApiError::not_found("target"))?;
    if rec.has_secret {
        rec.target.api_key = secret_get(id).await?;
    }
    Ok(rec)
}

#[derive(Deserialize)]
pub struct TestBody {
    #[serde(default)]
    pub target_id: Option<String>,
    #[serde(default)]
    pub target: Option<TargetConfig>,
    #[serde(default)]
    pub api_key: Option<String>,
}

/// Send one small request and report what happened — a connectivity + parsing check.
pub async fn test_target(State(st): State<AppState>, Json(b): Json<TestBody>) -> ApiResult<Json<Value>> {
    let mut target = match (&b.target, &b.target_id) {
        (Some(t), _) => t.clone(),
        (None, Some(id)) => resolve_target(&st, id).await?.target,
        (None, None) => return Err(ApiError::bad_request("target or target_id required")),
    };
    // Editing an existing target without retyping the key: fall back to the stored one,
    // but only while the URL still points at the server the key was saved for.
    if target.api_key.is_none() && target.api_key_env.is_none() {
        target.api_key = match (&b.api_key, &b.target_id) {
            (Some(k), _) if !k.is_empty() => Some(k.clone()),
            (_, Some(id)) => match st.store.get_target(id).await? {
                Some(saved)
                    if saved.has_secret && guard::origin_of(&saved.target.url) == guard::origin_of(&target.url) =>
                {
                    secret_get(id).await?
                }
                _ => None,
            },
            _ => None,
        };
    }
    let resolved = target.resolve().map_err(|e| ApiError::bad_request(format!("{e:#}")))?;
    let exec = Executor::new(resolved, Duration::from_secs(60), 1)?;
    let req = ChatRequest {
        system: None,
        messages: vec![Message::user("Reply with a short friendly greeting of about ten words.")],
        max_tokens: 64,
        temperature: None,
    };
    let m = exec.execute(&req).await;
    Ok(Json(json!({
        "ok": m.error.is_none(),
        "status": m.status,
        "ttfb_ms": m.ttfb_ms,
        "ttft_ms": m.ttft_ms,
        "e2e_ms": m.e2e_ms,
        "chunks": m.chunk_ms.len(),
        "usage": m.usage,
        "tool_calls": m.tool_calls,
        "answer": m.answer.chars().take(400).collect::<String>(),
        "reasoning_chars": m.other_generated.chars().count(),
        "error": m.error.as_ref().map(|(k, msg)| json!({"kind": k, "message": msg})),
    })))
}

// ---- runs --------------------------------------------------------------

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    pub limit: Option<i64>,
}

pub async fn list_runs(State(st): State<AppState>, Query(q): Query<ListQuery>) -> ApiResult<impl IntoResponse> {
    Ok(Json(st.store.list_runs(q.limit.unwrap_or(200)).await?))
}

pub async fn get_run(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<impl IntoResponse> {
    let run = st.store.get_run(&id).await?.ok_or_else(|| ApiError::not_found("run"))?;
    Ok(Json(run))
}

pub async fn run_samples(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<impl IntoResponse> {
    Ok(Json(st.store.samples(&id).await?))
}

pub async fn delete_run(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if st.live.lock().expect("live").contains_key(&id) {
        return Err(ApiError::bad_request("run is still active; cancel it first"));
    }
    Ok(Json(json!({"deleted": st.store.delete_run(&id).await?})))
}

// ---- YAML --------------------------------------------------------------

pub async fn to_yaml(Json(cfg): Json<RunConfig>) -> ApiResult<impl IntoResponse> {
    let y = serde_yaml::to_string(&cfg.redacted())?;
    Ok(([(header::CONTENT_TYPE, "application/yaml")], y))
}

pub async fn from_yaml(body: String) -> ApiResult<Json<RunConfig>> {
    RunConfig::from_yaml(&body).map(Json).map_err(|e| ApiError::bad_request(format!("{e:#}")))
}
