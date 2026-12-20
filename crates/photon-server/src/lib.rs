// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! photon-server: REST API + live WebSocket + embedded web UI.

pub mod about;
mod api;
mod assets;
mod error;
mod export;
pub mod guard;
mod runs;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::middleware;
use axum::routing::{get, post};
use axum::Router;
use photon_store::Store;

pub use runs::LiveRun;

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub live: Arc<Mutex<HashMap<String, Arc<LiveRun>>>>,
    /// Host names (no port) the server answers to; loopback by default.
    pub allowed_hosts: Arc<Vec<String>>,
}

impl AppState {
    pub fn new(store: Store) -> Self {
        Self::with_hosts(store, &[])
    }

    /// Loopback names plus `extra` (e.g. a LAN host name when binding 0.0.0.0).
    pub fn with_hosts(store: Store, extra: &[String]) -> Self {
        let mut hosts: Vec<String> = guard::LOOPBACK_HOSTS.iter().map(|h| h.to_string()).collect();
        hosts.extend(extra.iter().map(|h| guard::host_of(h)));
        AppState { store, live: Default::default(), allowed_hosts: Arc::new(hosts) }
    }
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(api::health))
        .route("/about", get(about::about))
        .route("/targets", get(api::list_targets).post(api::create_target))
        .route("/targets/test", post(api::test_target))
        .route("/targets/{id}", get(api::get_target).put(api::update_target).delete(api::delete_target))
        .route("/runs", get(api::list_runs).post(runs::create_run))
        .route("/runs/{id}", get(api::get_run).delete(api::delete_run))
        .route("/runs/{id}/samples", get(api::run_samples))
        .route("/runs/{id}/cancel", post(runs::cancel_run))
        .route("/runs/{id}/live", get(runs::live_ws))
        .route("/runs/{id}/export", get(export::export_run))
        .route("/yaml", post(api::to_yaml))
        .route("/yaml/parse", post(api::from_yaml));
    Router::new()
        .nest("/api", api)
        .fallback(assets::static_handler)
        .layer(middleware::from_fn_with_state(state.clone(), guard::host_guard))
        .with_state(state)
}

pub async fn serve(store: Store, addr: SocketAddr, extra_hosts: &[String]) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, router(AppState::with_hosts(store, extra_hosts))).await?;
    Ok(())
}
