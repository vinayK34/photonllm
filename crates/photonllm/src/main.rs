// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

mod summary;

use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Context;
use clap::{Args, Parser, Subcommand};
use photon_engine::{run, LoadConfig, LoadMode, RunConfig, RunEvent, WorkloadConfig};
use photon_providers::{ProtocolKind, TargetConfig};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Parser)]
#[command(
    name = "photonllm",
    version,
    long_version = concat!(env!("CARGO_PKG_VERSION"), "\nCopyright 2026 Vinay Kumar\nLicensed under the Apache License, Version 2.0\n", env!("CARGO_PKG_REPOSITORY")),
    about = "Latency, throughput and cost benchmarking for LLM APIs and agents",
    after_help = "Copyright 2026 Vinay Kumar · Apache-2.0 · https://github.com/vinayK34/photonllm"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run a benchmark described by a YAML/JSON config file.
    Run {
        config: PathBuf,
        #[command(flatten)]
        out: OutputArgs,
    },
    /// Benchmark an endpoint straight from flags.
    Quick(QuickArgs),
    /// Start a fake LLM server with known latency (for testing and demos).
    Mock(MockArgs),
    /// Start the web UI and API server.
    Serve {
        /// Address to bind. Keep it on loopback: the server can use stored API keys.
        #[arg(long, default_value = "127.0.0.1:7878")]
        addr: SocketAddr,
        /// SQLite database file (default: ~/.photonllm/photonllm.db).
        #[arg(long, env = "PHOTONLLM_DB")]
        db: Option<PathBuf>,
        /// Extra host name the UI may be reached by (repeatable). Loopback names are always allowed.
        #[arg(long = "allow-host")]
        allow_hosts: Vec<String>,
    },
    /// Print an example config file.
    Init,
    /// Print the copyright NOTICE and the full license text.
    License,
    /// Leaderboard fleet: benchmark every endpoint in a fleet file.
    #[command(subcommand)]
    Fleet(FleetCmd),
    /// Static leaderboard site (photonllm.ai).
    #[command(subcommand)]
    Site(SiteCmd),
}

#[derive(Subcommand)]
enum FleetCmd {
    /// Benchmark each enabled entry once (sequentially) and append results to history.
    Run {
        fleet: PathBuf,
        /// Directory holding history/<id>.jsonl.
        #[arg(long, default_value = "leaderboard/data")]
        data: PathBuf,
        /// Only run entries whose id contains this text.
        #[arg(long)]
        only: Option<String>,
    },
}

#[derive(Subcommand)]
enum SiteCmd {
    /// Render the static site from the fleet file and history.
    Build {
        fleet: PathBuf,
        #[arg(long, default_value = "leaderboard/data")]
        data: PathBuf,
        #[arg(long, default_value = "site")]
        out: PathBuf,
        /// Override the canonical base URL (e.g. http://127.0.0.1:8080 for previews).
        #[arg(long)]
        base_url: Option<String>,
    },
    /// Serve a built site locally for preview.
    Serve {
        #[arg(long, default_value = "site")]
        dir: PathBuf,
        #[arg(long, default_value = "127.0.0.1:8080")]
        addr: SocketAddr,
    },
}

fn default_db() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).unwrap_or_else(|| ".".into());
    PathBuf::from(home).join(".photonllm").join("photonllm.db")
}

#[derive(Args)]
struct OutputArgs {
    /// Write the full JSON report here.
    #[arg(long, short)]
    out: Option<PathBuf>,
    /// Write every raw request sample here (JSONL).
    #[arg(long)]
    samples: Option<PathBuf>,
    /// Do not print live progress.
    #[arg(long, short)]
    quiet: bool,
}

#[derive(Args)]
struct QuickArgs {
    /// Endpoint base URL, e.g. https://api.openai.com/v1 or http://localhost:8000/v1
    #[arg(long)]
    url: String,
    #[arg(long, short)]
    model: String,
    #[arg(long, short, value_enum, default_value = "openai")]
    protocol: ProtocolArg,
    /// Environment variable that holds the API key.
    #[arg(long)]
    api_key_env: Option<String>,
    /// Concurrent virtual users (closed loop).
    #[arg(long, short, default_value_t = 1)]
    concurrency: u32,
    /// Open-loop request rate; overrides --concurrency.
    #[arg(long)]
    rps: Option<f64>,
    /// Requests to send.
    #[arg(long, short = 'n')]
    requests: Option<u64>,
    /// Stop after this many seconds.
    #[arg(long, short)]
    duration: Option<f64>,
    #[arg(long, default_value_t = 256)]
    input_tokens: u32,
    #[arg(long, default_value_t = 128)]
    output_tokens: u32,
    #[arg(long, default_value_t = 0)]
    warmup: u32,
    /// Disable streaming (TTFT then equals E2E).
    #[arg(long)]
    no_stream: bool,
    #[command(flatten)]
    out: OutputArgs,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum ProtocolArg {
    Openai,
    Anthropic,
    Gemini,
}

#[derive(Args)]
struct MockArgs {
    #[arg(long, default_value = "127.0.0.1:8089")]
    addr: SocketAddr,
    #[arg(long, default_value_t = 200.0)]
    ttft_ms: f64,
    #[arg(long, default_value_t = 20.0)]
    itl_ms: f64,
    #[arg(long, default_value_t = 0.0)]
    jitter_ms: f64,
    #[arg(long)]
    max_concurrency: Option<usize>,
    #[arg(long, default_value_t = 0.0)]
    error_rate: f64,
    #[arg(long, default_value_t = 1)]
    tokens_per_chunk: u32,
    #[arg(long, default_value_t = 0.0)]
    prefill_us_per_token: f64,
}

const EXAMPLE: &str = include_str!("../../../examples/bench.yaml");

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .with_writer(std::io::stderr)
        .init();

    match Cli::parse().cmd {
        Cmd::Serve { addr, db, allow_hosts } => {
            let db = db.unwrap_or_else(default_db);
            let store = photon_store::Store::open(&db).await.with_context(|| format!("opening {}", db.display()))?;
            if !addr.ip().is_loopback() {
                eprintln!("warning: binding {addr} exposes the API (and stored API keys) to the network; there is no authentication");
                if allow_hosts.is_empty() {
                    eprintln!("note: only loopback Host names are accepted; add --allow-host <name> to reach it by another name");
                }
            }
            let _timer = photon_engine::platform::TimerResolution::high();
            eprintln!("photonllm {} — UI on http://{addr}  (db: {})", env!("CARGO_PKG_VERSION"), db.display());
            eprintln!("{} · {}", photon_server::about::COPYRIGHT, photon_server::about::LICENSE_ID);
            photon_server::serve(store, addr, &allow_hosts).await
        }
        Cmd::Fleet(FleetCmd::Run { fleet, data, only }) => {
            let fleet = photon_site::fleet::Fleet::load(&fleet)?;
            let _timer = photon_engine::platform::TimerResolution::high();
            let (mut measured, mut skipped, mut failed) = (0, 0, 0);
            for e in fleet.entries.iter().filter(|e| only.as_deref().is_none_or(|o| e.id.contains(o))) {
                match photon_site::fleet::run_entry(&fleet, e).await {
                    Ok(photon_site::fleet::Outcome::Measured(r)) => {
                        photon_site::data::append(&data, &r)?;
                        measured += 1;
                        eprintln!(
                            "  {:<36} ttft {:>8}  speed {:>10}  errors {}/{}",
                            e.id,
                            r.ttft_p50_ms.map(|v| format!("{v:.0} ms")).unwrap_or("-".into()),
                            r.output_tps_p50.map(|v| format!("{v:.0} tok/s")).unwrap_or("-".into()),
                            r.failures,
                            r.requests
                        );
                    }
                    Ok(photon_site::fleet::Outcome::Skipped(why)) => {
                        skipped += 1;
                        eprintln!("  {:<36} skipped: {why}", e.id);
                    }
                    Err(err) => {
                        failed += 1;
                        eprintln!("  {:<36} failed: {err:#}", e.id);
                    }
                }
            }
            eprintln!("fleet: {measured} measured, {skipped} skipped, {failed} failed → {}", data.display());
            Ok(())
        }
        Cmd::Site(SiteCmd::Build { fleet, data, out, base_url }) => {
            let mut fleet = photon_site::fleet::Fleet::load(&fleet)?;
            if let Some(b) = base_url {
                fleet.site.base_url = b;
            }
            let n = photon_site::write_site(&fleet, &data, &out)?;
            eprintln!("site: {n} pages written to {}", out.display());
            Ok(())
        }
        Cmd::Site(SiteCmd::Serve { dir, addr }) => {
            let svc = tower_http::services::ServeDir::new(&dir)
                .append_index_html_on_directories(true)
                .not_found_service(tower_http::services::ServeFile::new(dir.join("404.html")));
            let app = axum::Router::new().fallback_service(svc);
            eprintln!("previewing {} on http://{addr}", dir.display());
            axum::serve(tokio::net::TcpListener::bind(addr).await?, app).await?;
            Ok(())
        }
        Cmd::License => {
            println!("{}\n\n{}", photon_server::about::NOTICE, photon_server::about::LICENSE);
            Ok(())
        }
        Cmd::Init => {
            print!("{EXAMPLE}");
            Ok(())
        }
        Cmd::Mock(a) => {
            let cfg = photon_mock::MockConfig {
                ttft_ms: a.ttft_ms,
                itl_ms: a.itl_ms,
                jitter_ms: a.jitter_ms,
                max_concurrency: a.max_concurrency,
                error_rate: a.error_rate,
                tokens_per_chunk: a.tokens_per_chunk,
                prefill_us_per_token: a.prefill_us_per_token,
                ..Default::default()
            };
            let _timer = photon_engine::platform::TimerResolution::high();
            eprintln!("photonllm mock listening on http://{}  (OpenAI: /v1/chat/completions, Anthropic: /v1/messages, Gemini: /v1beta/models/<m>:streamGenerateContent)", a.addr);
            photon_mock::serve(cfg, a.addr).await?;
            Ok(())
        }
        Cmd::Run { config, out } => {
            let text = std::fs::read_to_string(&config).with_context(|| format!("reading {}", config.display()))?;
            let cfg = RunConfig::from_yaml(&text).with_context(|| format!("parsing {}", config.display()))?;
            execute(cfg, out).await
        }
        Cmd::Quick(q) => {
            let cfg = RunConfig {
                name: Some(format!("quick {}", q.model)),
                target: TargetConfig {
                    protocol: match q.protocol {
                        ProtocolArg::Openai => ProtocolKind::Openai,
                        ProtocolArg::Anthropic => ProtocolKind::Anthropic,
                        ProtocolArg::Gemini => ProtocolKind::Gemini,
                    },
                    url: q.url,
                    model: q.model,
                    api_key: None,
                    api_key_env: q.api_key_env,
                    headers: Default::default(),
                    extra_body: None,
                    stream: !q.no_stream,
                    include_usage: true,
                    max_tokens_param: None,
                    generic: None,
                    proxy: Default::default(),
                    http_version: Default::default(),
                },
                workload: WorkloadConfig {
                    input_tokens: photon_engine::Length::Fixed(q.input_tokens),
                    output_tokens: photon_engine::Length::Fixed(q.output_tokens),
                    ..Default::default()
                },
                load: LoadConfig {
                    mode: if q.rps.is_some() { LoadMode::Rate } else { LoadMode::Concurrency },
                    concurrency: Some(q.concurrency),
                    rps: q.rps,
                    requests: q.requests.or(if q.duration.is_none() { Some(10) } else { None }),
                    duration_s: q.duration,
                    ..Default::default()
                },
                slo: Default::default(),
                pricing: None,
                timeout_s: 120.0,
                warmup_requests: q.warmup,
                stall_threshold_ms: 250.0,
                seed: None,
                assertion: None,
            };
            execute(cfg, q.out).await
        }
    }
}

async fn execute(cfg: RunConfig, out: OutputArgs) -> anyhow::Result<()> {
    let cancel = CancellationToken::new();
    {
        let cancel = cancel.clone();
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                eprintln!("\ncancelling… (in-flight requests are dropped)");
                cancel.cancel();
            }
        });
    }
    let (tx, mut rx) = mpsc::unbounded_channel();
    let quiet = out.quiet;
    let printer = tokio::spawn(async move {
        let mut label = String::new();
        while let Some(ev) = rx.recv().await {
            if quiet {
                continue;
            }
            match ev {
                RunEvent::StageStarted { label: l, .. } => {
                    label = l;
                    eprintln!("\n▶ stage {label}");
                }
                RunEvent::Tick(t) => {
                    eprint!("\r{}", summary::live_line(&label, &t));
                    let _ = std::io::stderr().flush();
                }
                RunEvent::StageFinished { report } => {
                    eprintln!();
                    eprintln!(
                        "  done: {} requests, {:.1} req/s, {:.0} output tok/s",
                        report.throughput.requests, report.throughput.rps, report.throughput.output_tps
                    );
                }
                _ => {}
            }
        }
    });

    let output = run(cfg, Some(tx), cancel).await?;
    printer.await.ok();

    println!("{}", summary::render(&output.report));
    if let Some(p) = &out.out {
        std::fs::write(p, serde_json::to_vec_pretty(&output.report)?)?;
        eprintln!("report written to {}", p.display());
    }
    if let Some(p) = &out.samples {
        let mut f = std::io::BufWriter::new(std::fs::File::create(p)?);
        for s in &output.samples {
            serde_json::to_writer(&mut f, s)?;
            f.write_all(b"\n")?;
        }
        eprintln!("samples written to {}", p.display());
    }
    Ok(())
}
