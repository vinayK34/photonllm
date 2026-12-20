// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Active run management and the live WebSocket feed.

use std::sync::{Arc, Mutex};

use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;
use photon_engine::{RunConfig, RunEvent};
use photon_store::RunStatus;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use crate::api::resolve_target;
use crate::error::{ApiError, ApiResult};
use crate::AppState;

/// An in-progress run: cancellation handle plus a replayable event log.
pub struct LiveRun {
    cancel: CancellationToken,
    tx: broadcast::Sender<Arc<str>>,
    history: Mutex<Vec<Arc<str>>>,
}

impl LiveRun {
    fn publish(&self, msg: String) {
        let msg: Arc<str> = msg.into();
        self.history.lock().expect("history").push(msg.clone());
        let _ = self.tx.send(msg);
    }
}

#[derive(Deserialize)]
pub struct CreateRun {
    /// Use a saved target (its secret and default pricing).
    #[serde(default)]
    pub target_id: Option<String>,
    pub config: Value,
    /// Start even if another run is active (results of both will be skewed).
    #[serde(default)]
    pub force: bool,
}

pub async fn create_run(State(st): State<AppState>, Json(b): Json<CreateRun>) -> ApiResult<Json<Value>> {
    let mut raw = b.config;
    let mut pricing_default = None;
    if let Some(id) = &b.target_id {
        let rec = resolve_target(&st, id).await?;
        raw["target"] = serde_json::to_value(&rec.target)?;
        pricing_default = rec.pricing;
    }
    let mut cfg: RunConfig =
        serde_json::from_value(raw).map_err(|e| ApiError::bad_request(format!("invalid run config: {e}")))?;
    if cfg.pricing.is_none() {
        cfg.pricing = pricing_default;
    }
    // Validate early so the UI gets a 400 instead of a failed run.
    cfg.target.resolve().map_err(|e| ApiError::bad_request(format!("{e:#}")))?;
    cfg.load.compile().map_err(|e| ApiError::bad_request(format!("{e:#}")))?;

    let id = uuid::Uuid::new_v4().to_string();
    let (tx, _) = broadcast::channel(1024);
    let live = Arc::new(LiveRun { cancel: CancellationToken::new(), tx, history: Mutex::new(Vec::new()) });
    {
        // Check-and-reserve under one lock so two requests cannot both start.
        let mut map = st.live.lock().expect("live");
        if !b.force && !map.is_empty() {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "another benchmark is already running; concurrent runs share CPU and network and skew each other's latency. Cancel it, or start with force".into(),
            ));
        }
        map.insert(id.clone(), live.clone());
    }
    let config_json = serde_json::to_value(cfg.redacted())?;
    if let Err(e) = st.store.insert_run(&id, cfg.name.as_deref(), b.target_id.as_deref(), &config_json).await {
        st.live.lock().expect("live").remove(&id);
        return Err(e.into());
    }

    let st2 = st.clone();
    let run_id = id.clone();
    tokio::spawn(async move {
        let (etx, mut erx) = mpsc::unbounded_channel::<RunEvent>();
        let fwd = {
            let live = live.clone();
            tokio::spawn(async move {
                while let Some(ev) = erx.recv().await {
                    if let Ok(s) = serde_json::to_string(&ev) {
                        live.publish(s);
                    }
                }
            })
        };
        // Run in its own task: a panic inside the engine becomes a JoinError here
        // instead of leaving the run stuck in "running" forever.
        let result = match tokio::spawn(photon_engine::run(cfg, Some(etx), live.cancel.clone())).await {
            Ok(r) => r,
            Err(e) => Err(anyhow::anyhow!("benchmark task crashed: {e}")),
        };
        let _ = fwd.await;

        let (status, error) = match result {
            Ok(out) => {
                let status = if out.report.cancelled { RunStatus::Cancelled } else { RunStatus::Completed };
                let report = serde_json::to_value(&out.report).unwrap_or(Value::Null);
                let mut err = None;
                if let Err(e) = st2.store.insert_samples(&run_id, &out.samples).await {
                    err = Some(format!("saving samples: {e:#}"));
                }
                if let Err(e) = st2.store.finish_run(&run_id, status, Some(&report), err.as_deref()).await {
                    tracing::error!("saving run {run_id}: {e:#}");
                }
                (status, err)
            }
            Err(e) => {
                let msg = format!("{e:#}");
                let _ = st2.store.finish_run(&run_id, RunStatus::Failed, None, Some(&msg)).await;
                (RunStatus::Failed, Some(msg))
            }
        };
        live.publish(json!({"type": "closed", "status": status, "error": error}).to_string());
        st2.live.lock().expect("live").remove(&run_id);
    });

    Ok(Json(json!({"id": id})))
}

pub async fn cancel_run(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let live = st.live.lock().expect("live").get(&id).cloned();
    match live {
        Some(l) => {
            l.cancel.cancel();
            Ok(Json(json!({"cancelled": true})))
        }
        None => Err(ApiError::bad_request("run is not active")),
    }
}

pub async fn live_ws(State(st): State<AppState>, Path(id): Path<String>, ws: WebSocketUpgrade) -> Response {
    let live = st.live.lock().expect("live").get(&id).cloned();
    ws.on_upgrade(move |socket| stream_events(socket, live))
}

async fn stream_events(mut socket: WebSocket, live: Option<Arc<LiveRun>>) {
    let Some(live) = live else {
        let _ = socket.send(WsMessage::Text(json!({"type": "closed", "status": "unknown"}).to_string().into())).await;
        return;
    };
    // Subscribe before snapshotting so nothing is missed (a duplicate is harmless).
    let mut rx = live.tx.subscribe();
    let backlog: Vec<Arc<str>> = live.history.lock().expect("history").clone();
    for m in backlog {
        if socket.send(WsMessage::Text(m.to_string().into())).await.is_err() {
            return;
        }
    }
    loop {
        match rx.recv().await {
            Ok(m) => {
                let closed = m.contains("\"type\":\"closed\"");
                if socket.send(WsMessage::Text(m.to_string().into())).await.is_err() || closed {
                    break;
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
    let _ = socket.send(WsMessage::Close(None)).await;
}
