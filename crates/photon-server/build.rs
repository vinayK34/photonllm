// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

// Ensure the embedded UI folder exists so the crate builds before `npm run build`.
fn main() {
    let dist = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist");
    if !dist.join("index.html").exists() {
        std::fs::create_dir_all(&dist).expect("create web/dist");
        std::fs::write(
            dist.join("index.html"),
            "<!doctype html><title>photonllm</title><body style=\"font-family:sans-serif;padding:2rem\">\
             <h1>photonllm</h1><p>The web UI has not been built. Run <code>npm ci &amp;&amp; npm run build</code> \
             in <code>web/</code>, then rebuild. The API is available under <code>/api</code>.</p></body>",
        )
        .expect("write placeholder index.html");
    }
    println!("cargo:rerun-if-changed=../../web/dist");
}
