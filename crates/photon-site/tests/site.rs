// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! End to end: benchmark mock "providers", then render the site and check it.

use photon_site::fleet::{run_entry, Fleet, Outcome};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("photon-site-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fleet_to_site() {
    let addr = photon_mock::spawn(Default::default(), "127.0.0.1:0".parse().unwrap()).await.unwrap();
    let yaml = format!(
        r#"
region: test runner
site: {{ base_url: "https://photonllm.ai", cname: photonllm.ai }}
profile: {{ input_tokens: 32, output_tokens: 12, requests: 2, warmup_requests: 0, timeout_s: 10 }}
entries:
  - {{ id: fast-one, name: "Fast <b>Model</b>", provider: Quick Co, protocol: openai, url: "http://{addr}/v1", model: m-ttft30-itl2, pricing: {{ input_per_mtok: 1, output_per_mtok: 2 }} }}
  - {{ id: slow-one, name: Slow Model, provider: Lazy Inc, protocol: openai, url: "http://{addr}/v1", model: m-ttft150-itl10 }}
  - {{ id: needs-key, name: Keyed, provider: Lazy Inc, protocol: openai, url: "http://{addr}/v1", model: m, api_key_env: PHOTON_TEST_SURELY_UNSET }}
  - {{ id: off, name: Off, provider: Lazy Inc, protocol: openai, url: "http://{addr}/v1", model: m, enabled: false }}
"#
    );
    let fleet: Fleet = serde_yaml::from_str(&yaml).unwrap();
    fleet.validate().unwrap();
    let data = temp_dir("data");
    let out = temp_dir("out");

    let mut measured = 0;
    for _ in 0..2 {
        for e in &fleet.entries {
            match run_entry(&fleet, e).await.unwrap() {
                Outcome::Measured(r) => {
                    assert!(r.ok(), "{} failed: {:?}", e.id, r.error);
                    photon_site::data::append(&data, &r).unwrap();
                    measured += 1;
                }
                Outcome::Skipped(why) => assert!(e.id == "needs-key" || e.id == "off", "{} skipped: {why}", e.id),
            }
        }
    }
    assert_eq!(measured, 4);

    let pages = photon_site::write_site(&fleet, &data, &out).unwrap();
    assert!(pages >= 10, "only {pages} pages");
    let read = |p: &str| std::fs::read_to_string(out.join(p)).unwrap_or_else(|_| panic!("missing {p}"));

    let index = read("index.html");
    // Faster endpoint ranks first on output speed.
    assert!(index.find("/m/fast-one/").unwrap() < index.find("/m/slow-one/").unwrap());
    // Config strings are escaped, never injected.
    assert!(index.contains("Fast &lt;b&gt;Model&lt;/b&gt;"));
    assert!(!index.contains("<b>Model</b>"));
    // Disabled entries are not published; keyless entries show as "no data".
    assert!(!index.contains("/m/off/"));
    assert!(index.contains("/m/needs-key/") && index.contains("no data"));
    assert!(index.contains(r#"<link rel="canonical" href="https://photonllm.ai/">"#));

    read("ttft/index.html");
    read("price/index.html");
    let entry = read("m/fast-one/index.html");
    assert!(entry.contains("Reproduce this benchmark") && entry.contains("m-ttft30-itl2"));
    let cmp = read("compare/fast-one-vs-slow-one/index.html");
    assert!(cmp.contains("★"));
    read("models/slow-model/index.html");
    read("providers/lazy-inc/index.html");
    read("methodology/index.html");
    read("download/index.html");
    assert_eq!(read("CNAME").trim(), "photonllm.ai");
    assert!(out.join(".nojekyll").exists());
    let sitemap = read("sitemap.xml");
    assert!(sitemap.contains("https://photonllm.ai/m/slow-one/"));
    let open: serde_json::Value = serde_json::from_str(&read("data/latest.json")).unwrap();
    assert_eq!(open["entries"].as_array().unwrap().len(), 3);

    let hist = photon_site::data::load(&data).unwrap();
    assert_eq!(hist["fast-one"].len(), 2);
}

/// An endpoint that sends the whole answer in one burst must not get a (fake) speed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn buffered_answers_get_no_speed() {
    let burst = photon_mock::spawn(
        photon_mock::MockConfig { ttft_ms: 40.0, itl_ms: 1.0, tokens_per_chunk: 1000, ..Default::default() },
        "127.0.0.1:0".parse().unwrap(),
    )
    .await
    .unwrap();
    let yaml = format!(
        r#"
region: test
profile: {{ input_tokens: 16, output_tokens: 40, requests: 2, warmup_requests: 0, timeout_s: 10 }}
entries:
  - {{ id: bursty, name: Bursty, provider: P, protocol: openai, url: "http://{burst}/v1", model: m }}
"#
    );
    let fleet: Fleet = serde_yaml::from_str(&yaml).unwrap();
    let data = temp_dir("burst-data");
    let out = temp_dir("burst-out");
    let Outcome::Measured(r) = run_entry(&fleet, &fleet.entries[0]).await.unwrap() else { panic!("skipped") };
    assert!(r.ok());
    assert!(r.output_tps_p50.unwrap() > 10_000.0, "raw formula explodes on a burst: {:?}", r.output_tps_p50);
    assert_eq!(r.measured_tps(), None);
    photon_site::data::append(&data, &r).unwrap();
    photon_site::write_site(&fleet, &data, &out).unwrap();
    let index = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(index.contains(">buffered<"), "buffered badge shown");
    assert!(!index.contains("000 tok/s"), "no absurd speed printed");
    let open: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("data/latest.json")).unwrap()).unwrap();
    assert!(open["entries"][0]["output_tps"].is_null());
}
