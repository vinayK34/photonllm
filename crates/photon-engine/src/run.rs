// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Run orchestration: stages, workers, open-loop scheduling and reporting.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context;
use photon_core::{build_stage_report, ErrorKind, ReportOptions, RequestSample, StageMeta, StageReport};
use photon_providers::{tokens, ChatRequest, Executor, Measured, Message};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, Semaphore};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::config::RunConfig;
use crate::live::{self, LiveTick};
use crate::plan::{ArrivalGen, Driver, Stage};
use crate::platform::TimerResolution;
use crate::workload::{Job, JobOverride, PromptFactory};

/// Progress notifications for UIs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RunEvent {
    Started { stages: Vec<StageMeta> },
    StageStarted { index: u32, label: String },
    Tick(LiveTick),
    StageFinished { report: Box<StageReport> },
    Finished,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SweepSummary {
    /// Stage with the highest output token throughput.
    pub max_throughput_stage: u32,
    /// Stage with the highest SLO goodput (if SLOs were set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_goodput_stage: Option<u32>,
    /// First stage where adding load raised throughput by < 10% while p50 E2E rose > 25%.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturation_stage: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunReport {
    pub photon_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub started_at: chrono::DateTime<chrono::Utc>,
    pub finished_at: chrono::DateTime<chrono::Utc>,
    pub cancelled: bool,
    /// The configuration with secrets redacted.
    pub config: RunConfig,
    pub overall: StageReport,
    pub stages: Vec<StageReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sweep: Option<SweepSummary>,
}

pub struct RunOutput {
    pub report: RunReport,
    pub samples: Vec<RequestSample>,
}

/// Messages to the collector. `Flush` is answered after all earlier samples are stored.
enum Msg {
    Sample(Box<RequestSample>),
    Flush(oneshot::Sender<()>),
}

struct Ctx {
    exec: Executor,
    factory: PromptFactory,
    /// Only the seed stream is locked; prompts are generated outside the lock.
    rng: Mutex<StdRng>,
    cfg: RunConfig,
    t0: Instant,
    seq: AtomicU64,
    conversation: AtomicU64,
    in_flight: Arc<AtomicU64>,
    stage: Arc<AtomicU32>,
    tx: mpsc::UnboundedSender<Msg>,
    cancel: CancellationToken,
}

impl Ctx {
    fn ms(&self, at: Instant) -> f64 {
        at.saturating_duration_since(self.t0).as_secs_f64() * 1000.0
    }

    fn next_job(&self, ov: Option<&JobOverride>) -> (u64, Job) {
        let conv = self.conversation.fetch_add(1, Ordering::Relaxed);
        let seed: u64 = self.rng.lock().unwrap_or_else(|p| p.into_inner()).gen();
        let mut local = StdRng::seed_from_u64(seed);
        (conv, self.factory.next_job(conv, ov, &mut local))
    }
}

/// Counts a request as in flight for its lifetime, even if the task panics or is cancelled.
struct InFlight<'a>(&'a AtomicU64);

impl<'a> InFlight<'a> {
    fn enter(c: &'a AtomicU64) -> Self {
        c.fetch_add(1, Ordering::Relaxed);
        InFlight(c)
    }
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Wait for every task; a panicked worker means lost samples, so make it loud.
async fn join_all(set: &mut JoinSet<()>) {
    while let Some(r) = set.join_next().await {
        if let Err(e) = r {
            tracing::error!("load worker failed: {e}");
        }
    }
}

/// Execute one conversation (one or more turns), emitting a sample per turn.
async fn run_job(ctx: &Ctx, stage: u32, warmup: bool, scheduled: Instant, conv: u64, job: Job) {
    let mut messages = job.messages;
    for turn in 0..=job.follow_ups.len() {
        let req = ChatRequest {
            system: job.system.clone(),
            messages: messages.clone(),
            max_tokens: job.max_tokens,
            temperature: ctx.cfg.workload.temperature,
        };
        let sent = Instant::now();
        let intended = if turn == 0 { scheduled } else { sent };
        let m = {
            let _guard = InFlight::enter(&ctx.in_flight);
            tokio::select! {
                m = ctx.exec.execute(&req) => Some(m),
                _ = ctx.cancel.cancelled() => None,
            }
        };
        let Some(m) = m else { return };

        let seq = ctx.seq.fetch_add(1, Ordering::Relaxed);
        let answer = m.answer.clone();
        let sample = to_sample(ctx, &req, m, seq, stage, conv, turn as u32, warmup, ctx.ms(intended), ctx.ms(sent));
        let failed = !sample.ok();
        let _ = ctx.tx.send(Msg::Sample(Box::new(sample)));
        if failed || turn == job.follow_ups.len() {
            break;
        }
        messages.push(Message::assistant(answer));
        messages.push(Message::user(job.follow_ups[turn].clone()));
    }
}

#[allow(clippy::too_many_arguments)]
fn to_sample(
    ctx: &Ctx,
    req: &ChatRequest,
    m: Measured,
    seq: u64,
    stage: u32,
    conversation: u64,
    turn: u32,
    warmup: bool,
    scheduled_ms: f64,
    sent_ms: f64,
) -> RequestSample {
    let mut estimated = false;
    let input_tokens = m.usage.input_tokens.unwrap_or_else(|| {
        estimated = true;
        tokens::count(&req.prompt_text())
    });
    let output_tokens = m.usage.output_tokens.unwrap_or_else(|| {
        estimated = true;
        tokens::count(&m.answer) + tokens::count(&m.other_generated)
    });
    let (mut error, mut error_message) = match m.error {
        Some((k, msg)) => (Some(k), Some(msg)),
        None => (None, None),
    };
    if error.is_none() {
        if let Some(a) = &ctx.cfg.assertion {
            if let Err(msg) = a.check(&m.answer, output_tokens) {
                error = Some(ErrorKind::AssertionFailed);
                error_message = Some(msg);
            }
        }
    }
    RequestSample {
        seq,
        stage,
        conversation,
        turn,
        warmup,
        scheduled_ms,
        sent_ms,
        ttfb_ms: m.ttfb_ms,
        ttft_ms: m.ttft_ms,
        first_answer_ms: m.first_answer_ms,
        first_reasoning_ms: m.first_reasoning_ms,
        e2e_ms: m.e2e_ms,
        chunk_ms: m.chunk_ms,
        input_tokens,
        output_tokens,
        cached_input_tokens: m.usage.cached_input_tokens.unwrap_or(0),
        cache_write_tokens: m.usage.cache_write_tokens.unwrap_or(0),
        reasoning_tokens: m.usage.reasoning_tokens.unwrap_or(0),
        tokens_estimated: estimated,
        tool_calls: m.tool_calls,
        output_chars: m.answer.chars().count() as u64,
        status: m.status,
        http: m.http,
        error,
        error_message,
    }
}

async fn run_closed(ctx: Arc<Ctx>, stage: &Stage, concurrency: u32) {
    let start = Instant::now();
    let deadline = stage.duration.map(|d| start + d);
    let issued = Arc::new(AtomicU64::new(0));
    let mut set = JoinSet::new();
    for _ in 0..concurrency {
        let ctx = ctx.clone();
        let issued = issued.clone();
        let (idx, warmup, max) = (stage.meta.index, stage.warmup, stage.max_requests);
        set.spawn(async move {
            loop {
                if ctx.cancel.is_cancelled() || deadline.is_some_and(|d| Instant::now() >= d) {
                    break;
                }
                if max.is_some_and(|m| issued.fetch_add(1, Ordering::Relaxed) >= m) {
                    break;
                }
                let (conv, job) = ctx.next_job(None);
                run_job(&ctx, idx, warmup, Instant::now(), conv, job).await;
            }
        });
    }
    join_all(&mut set).await;
}

async fn run_open(ctx: Arc<Ctx>, stage: &Stage, arrivals: crate::plan::Arrivals, max_in_flight: u32) {
    let start = tokio::time::Instant::now();
    let sem = Arc::new(Semaphore::new(max_in_flight.max(1) as usize));
    let mut gen = ArrivalGen::new(arrivals);
    let mut rng = StdRng::seed_from_u64(ctx.cfg.seed.unwrap_or(0) ^ (0x9E37_79B9 + stage.meta.index as u64));
    let mut set = JoinSet::new();
    let mut issued = 0u64;
    loop {
        if stage.max_requests.is_some_and(|m| issued >= m) {
            break;
        }
        let Some((offset_s, ov)) = gen.next(&mut rng) else { break };
        if stage.duration.is_some_and(|d| offset_s >= d.as_secs_f64()) {
            break;
        }
        // Build the prompt *before* the arrival time so generation never shows up as lag.
        let (conv, job) = ctx.next_job(ov.as_ref());
        let at = start + Duration::from_secs_f64(offset_s);
        tokio::select! {
            _ = tokio::time::sleep_until(at) => {}
            _ = ctx.cancel.cancelled() => break,
        }
        // Backpressure: if the cap is reached, waiting here shows up as scheduling lag.
        let permit = tokio::select! {
            p = sem.clone().acquire_owned() => p.expect("semaphore open"),
            _ = ctx.cancel.cancelled() => break,
        };
        let ctx2 = ctx.clone();
        let (idx, warmup) = (stage.meta.index, stage.warmup);
        let intended = at.into_std();
        set.spawn(async move {
            let _permit = permit;
            run_job(&ctx2, idx, warmup, intended, conv, job).await;
        });
        issued += 1;
        while let Some(r) = set.try_join_next() {
            if let Err(e) = r {
                tracing::error!("load worker failed: {e}");
            }
        }
    }
    join_all(&mut set).await;
}

fn sweep_summary(stages: &[StageReport]) -> Option<SweepSummary> {
    if stages.len() < 2 {
        return None;
    }
    let argmax = |f: &dyn Fn(&StageReport) -> f64| {
        stages.iter().max_by(|a, b| f(a).total_cmp(&f(b))).map(|s| s.meta.index).unwrap_or(0)
    };
    let max_goodput_stage = stages
        .iter()
        .any(|s| s.goodput.is_some())
        .then(|| argmax(&|s| s.goodput.as_ref().map(|g| g.goodput_rps).unwrap_or(0.0)));
    let e2e = |s: &StageReport| s.latency.e2e_ms.as_ref().map(|x| x.p50).unwrap_or(f64::NAN);
    let saturation_stage = stages.windows(2).find_map(|w| {
        let (a, b) = (&w[0], &w[1]);
        let tput_gain = (b.throughput.output_tps - a.throughput.output_tps) / a.throughput.output_tps.max(1e-9);
        let lat_gain = (e2e(b) - e2e(a)) / e2e(a).max(1e-9);
        (tput_gain < 0.10 && lat_gain > 0.25).then_some(b.meta.index)
    });
    Some(SweepSummary {
        max_throughput_stage: argmax(&|s| s.throughput.output_tps),
        max_goodput_stage,
        saturation_stage,
    })
}

/// Run a benchmark to completion (or until `cancel` fires).
pub async fn run(
    cfg: RunConfig,
    events: Option<mpsc::UnboundedSender<RunEvent>>,
    cancel: CancellationToken,
) -> anyhow::Result<RunOutput> {
    let emit = |e: RunEvent| {
        if let Some(tx) = &events {
            let _ = tx.send(e);
        }
    };
    let target = cfg.target.resolve()?;
    let stages = cfg.load.compile()?;
    let factory = PromptFactory::new(&cfg.workload)?;
    let max_conn = stages
        .iter()
        .map(|s| match &s.driver {
            Driver::Closed { concurrency } => *concurrency as usize,
            Driver::Open { max_in_flight, .. } => (*max_in_flight as usize).min(1024),
        })
        .max()
        .unwrap_or(1);
    let exec = Executor::new(target, Duration::from_secs_f64(cfg.timeout_s.max(0.1)), max_conn)
        .context("creating HTTP client")?;

    let _timer = TimerResolution::high();
    let seed = cfg.seed.unwrap_or_else(|| rand::thread_rng().gen());
    let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();
    let in_flight = Arc::new(AtomicU64::new(0));
    let current_stage = Arc::new(AtomicU32::new(0));
    let t0 = Instant::now();
    let ctx = Arc::new(Ctx {
        exec,
        factory,
        rng: Mutex::new(StdRng::seed_from_u64(seed)),
        cfg: cfg.clone(),
        t0,
        seq: AtomicU64::new(0),
        conversation: AtomicU64::new(0),
        in_flight: in_flight.clone(),
        stage: current_stage.clone(),
        tx,
        cancel: cancel.clone(),
    });
    let started_at = chrono::Utc::now();
    emit(RunEvent::Started { stages: stages.iter().map(|s| s.meta.clone()).collect() });

    // Collector + 1 Hz live ticks.
    let samples = Arc::new(Mutex::new(Vec::<RequestSample>::new()));
    let collector = {
        // Must not hold `ctx` (it owns the sender), or the channel would never close.
        let samples = samples.clone();
        let events = events.clone();
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(Duration::from_secs(1));
            iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    s = rx.recv() => match s {
                        Some(Msg::Sample(s)) => samples.lock().expect("samples").push(*s),
                        Some(Msg::Flush(done)) => { let _ = done.send(()); }
                        None => break,
                    },
                    _ = iv.tick() => {
                        if let Some(tx) = &events {
                            let t = {
                                let v = samples.lock().expect("samples");
                                let now_ms = t0.elapsed().as_secs_f64() * 1000.0;
                                live::tick(&v, now_ms, current_stage.load(Ordering::Relaxed), in_flight.load(Ordering::Relaxed))
                            };
                            let _ = tx.send(RunEvent::Tick(t));
                        }
                    }
                }
            }
        })
    };

    let opts = ReportOptions {
        pricing: cfg.pricing.clone(),
        slo: cfg.slo.clone(),
        stall_threshold_ms: cfg.stall_threshold_ms,
    };

    // Warmup: closed loop, results discarded from reports.
    if cfg.warmup_requests > 0 && !cancel.is_cancelled() {
        let c = match stages.first().map(|s| &s.driver) {
            Some(Driver::Closed { concurrency }) => *concurrency,
            _ => 1,
        }
        .min(cfg.warmup_requests)
        .max(1);
        let warm = Stage {
            meta: StageMeta { index: 0, label: "warmup".into(), concurrency: Some(c), target_rps: None },
            driver: Driver::Closed { concurrency: c },
            duration: None,
            max_requests: Some(cfg.warmup_requests as u64),
            warmup: true,
        };
        run_closed(ctx.clone(), &warm, c).await;
    }

    let mut stage_reports = Vec::new();
    for stage in &stages {
        if cancel.is_cancelled() {
            break;
        }
        ctx.stage.store(stage.meta.index, Ordering::Relaxed);
        emit(RunEvent::StageStarted { index: stage.meta.index, label: stage.meta.label.clone() });
        match &stage.driver {
            Driver::Closed { concurrency } => run_closed(ctx.clone(), stage, *concurrency).await,
            Driver::Open { arrivals, max_in_flight } => {
                run_open(ctx.clone(), stage, arrivals.clone(), *max_in_flight).await
            }
        }
        let (done_tx, done_rx) = oneshot::channel();
        let _ = ctx.tx.send(Msg::Flush(done_tx));
        let _ = done_rx.await;
        let report = {
            let v = samples.lock().expect("samples");
            let mine: Vec<&RequestSample> = v.iter().filter(|s| !s.warmup && s.stage == stage.meta.index).collect();
            build_stage_report(stage.meta.clone(), &mine, &opts)
        };
        emit(RunEvent::StageFinished { report: Box::new(report.clone()) });
        stage_reports.push(report);
    }

    // Close the channel and wait for the collector to drain.
    let ctx_cfg = ctx.cfg.redacted();
    drop(ctx);
    collector.await.ok();
    let samples = Arc::try_unwrap(samples).map(|m| m.into_inner().expect("samples")).unwrap_or_default();

    let measured: Vec<&RequestSample> = samples.iter().filter(|s| !s.warmup).collect();
    let overall = build_stage_report(
        StageMeta { index: u32::MAX, label: "overall".into(), concurrency: None, target_rps: None },
        &measured,
        &opts,
    );
    emit(RunEvent::Finished);
    Ok(RunOutput {
        report: RunReport {
            photon_version: env!("CARGO_PKG_VERSION").into(),
            name: cfg.name.clone(),
            started_at,
            finished_at: chrono::Utc::now(),
            cancelled: cancel.is_cancelled(),
            config: ctx_cfg,
            sweep: sweep_summary(&stage_reports),
            overall,
            stages: stage_reports,
        },
        samples,
    })
}
