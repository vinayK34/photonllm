// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Full API flow: create target -> test it -> start a run -> watch it finish -> export.

use std::time::Duration;

use photon_server::{router, AppState};
use photon_store::Store;
use serde_json::{json, Value};

async fn start() -> (String, String) {
    let mock = photon_mock::spawn(
        photon_mock::MockConfig { ttft_ms: 30.0, itl_ms: 3.0, ..Default::default() },
        "127.0.0.1:0".parse().unwrap(),
    )
    .await
    .unwrap();
    let store = Store::in_memory().await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router(AppState::new(store))).await.unwrap() });
    (format!("http://{addr}"), format!("http://{mock}/v1"))
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_lifecycle() {
    let (api, mock_url) = start().await;
    let c = client();
    let target = json!({"protocol": "openai", "url": mock_url, "model": "mock"});

    let t: Value = c
        .post(format!("{api}/api/targets/test"))
        .json(&json!({"target": target}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(t["ok"], true, "{t}");
    assert!(t["ttft_ms"].as_f64().unwrap() >= 25.0);

    // Saved target without a key (keyring is not touched in this test).
    let rec: Value = c
        .post(format!("{api}/api/targets"))
        .json(&json!({"name": "mock", "target": target, "pricing": {"input_per_mtok": 1.0, "output_per_mtok": 2.0}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let target_id = rec["id"].as_str().unwrap().to_string();

    let config = json!({
        "name": "api-test",
        "target": {"protocol": "openai", "url": "", "model": ""},
        "workload": {"input_tokens": 32, "output_tokens": 8},
        "load": {"mode": "sweep", "levels": [1, 2], "requests": 4}
    });
    let r: Value = c
        .post(format!("{api}/api/runs"))
        .json(&json!({"target_id": target_id, "config": config}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let run_id = r["id"].as_str().expect("run id").to_string();

    let mut status = String::new();
    for _ in 0..100 {
        let run: Value = c.get(format!("{api}/api/runs/{run_id}")).send().await.unwrap().json().await.unwrap();
        status = run["status"].as_str().unwrap().to_string();
        if status != "running" {
            assert_eq!(run["report"]["stages"].as_array().unwrap().len(), 2);
            assert!(run["report"]["overall"]["cost"]["total_usd"].as_f64().unwrap() > 0.0, "target pricing applied");
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(status, "completed");

    let samples: Vec<Value> =
        c.get(format!("{api}/api/runs/{run_id}/samples")).send().await.unwrap().json().await.unwrap();
    assert_eq!(samples.len(), 8);

    let list: Vec<Value> = c.get(format!("{api}/api/runs")).send().await.unwrap().json().await.unwrap();
    assert!(list[0]["headline"]["ttft_p50_ms"].as_f64().is_some());

    let csv = c.get(format!("{api}/api/runs/{run_id}/export?format=csv")).send().await.unwrap().text().await.unwrap();
    assert_eq!(csv.lines().count(), 9);
    let md = c.get(format!("{api}/api/runs/{run_id}/export?format=md")).send().await.unwrap().text().await.unwrap();
    assert!(md.contains("## Sweep"));

    let index = c.get(format!("{api}/some/client/route")).send().await.unwrap();
    assert!(index.status().is_success(), "SPA fallback serves index.html");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_config_is_400() {
    let (api, mock_url) = start().await;
    let r = client()
        .post(format!("{api}/api/runs"))
        .json(&json!({"config": {"target": {"protocol": "openai", "url": mock_url, "model": "m"}, "load": {"mode": "rate"}}}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejects_foreign_host_and_origin() {
    let (api, _) = start().await;
    let c = client();
    let get = |host: Option<&str>, origin: Option<&str>| {
        let mut r = c.get(format!("{api}/api/targets"));
        if let Some(h) = host {
            r = r.header("host", h);
        }
        if let Some(o) = origin {
            r = r.header("origin", o);
        }
        r.send()
    };
    // DNS rebinding: attacker domain resolving to 127.0.0.1.
    assert_eq!(get(Some("evil.example:7878"), None).await.unwrap().status(), 403);
    // Cross-site request from a page on another origin.
    assert_eq!(get(None, Some("https://evil.example")).await.unwrap().status(), 403);
    assert_eq!(get(None, Some("null")).await.unwrap().status(), 403);
    // The UI itself and the Vite dev server are fine.
    assert_eq!(get(Some("localhost:7878"), Some("http://localhost:5173")).await.unwrap().status(), 200);
    assert_eq!(get(None, None).await.unwrap().status(), 200);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_run_at_a_time_unless_forced() {
    let (api, mock_url) = start().await;
    let c = client();
    let cfg = json!({
        "target": {"protocol": "openai", "url": mock_url, "model": "mock"},
        "workload": {"input_tokens": 16, "output_tokens": 200},
        "load": {"mode": "concurrency", "concurrency": 1, "duration_s": 30}
    });
    let post = |force: bool| c.post(format!("{api}/api/runs")).json(&json!({"config": cfg, "force": force})).send();

    let first: Value = post(false).await.unwrap().json().await.unwrap();
    let second = post(false).await.unwrap();
    assert_eq!(second.status(), 409);
    assert!(second.text().await.unwrap().contains("already running"));
    let forced: Value = post(true).await.unwrap().json().await.unwrap();

    for id in [&first["id"], &forced["id"]] {
        let id = id.as_str().unwrap();
        c.post(format!("{api}/api/runs/{id}/cancel")).send().await.unwrap();
    }
    // After cancellation the slot frees up again.
    let mut status = 0;
    for _ in 0..50 {
        let r = post(false).await.unwrap();
        status = r.status().as_u16();
        if status == 200 {
            let id = r.json::<Value>().await.unwrap()["id"].as_str().unwrap().to_string();
            c.post(format!("{api}/api/runs/{id}/cancel")).send().await.unwrap();
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(status, 200);
}
