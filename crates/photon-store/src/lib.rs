// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! photon-store: SQLite persistence and OS keyring secrets.
//!
//! Reports are stored as opaque JSON so this crate does not depend on the
//! engine; list views extract headline numbers with JSON pointers.

pub mod secrets;

use std::path::Path;
use std::str::FromStr;

use anyhow::Context;
use photon_core::{Pricing, RequestSample};
use photon_providers::TargetConfig;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetRecord {
    pub id: String,
    pub name: String,
    /// Never contains a literal api_key; secrets live in the OS keyring.
    pub target: TargetConfig,
    #[serde(default)]
    pub pricing: Option<Pricing>,
    #[serde(default)]
    pub has_secret: bool,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Completed,
    Failed,
    Cancelled,
}

impl RunStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            RunStatus::Running => "running",
            RunStatus::Completed => "completed",
            RunStatus::Failed => "failed",
            RunStatus::Cancelled => "cancelled",
        }
    }
    fn parse(s: &str) -> RunStatus {
        match s {
            "running" => RunStatus::Running,
            "completed" => RunStatus::Completed,
            "cancelled" => RunStatus::Cancelled,
            _ => RunStatus::Failed,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRecord {
    pub id: String,
    pub name: Option<String>,
    pub target_id: Option<String>,
    pub status: RunStatus,
    pub config: Value,
    pub report: Option<Value>,
    pub error: Option<String>,
    pub created_at: String,
    pub finished_at: Option<String>,
}

/// Compact row for run lists and comparisons.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunHeadline {
    pub requests: Option<u64>,
    pub error_rate: Option<f64>,
    pub ttft_p50_ms: Option<f64>,
    pub ttft_p99_ms: Option<f64>,
    pub tpot_p50_ms: Option<f64>,
    pub itl_p99_ms: Option<f64>,
    pub e2e_p50_ms: Option<f64>,
    pub output_tps: Option<f64>,
    pub rps: Option<f64>,
    pub cost_usd: Option<f64>,
    pub stages: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunSummary {
    pub id: String,
    pub name: Option<String>,
    pub target_id: Option<String>,
    pub status: RunStatus,
    pub protocol: Option<String>,
    pub model: Option<String>,
    pub mode: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub finished_at: Option<String>,
    pub headline: RunHeadline,
}

fn headline(report: &Value) -> RunHeadline {
    let f = |p: &str| report.pointer(p).and_then(|v| v.as_f64());
    let u = |p: &str| report.pointer(p).and_then(|v| v.as_u64());
    RunHeadline {
        requests: u("/overall/throughput/requests"),
        error_rate: f("/overall/errors/error_rate"),
        ttft_p50_ms: f("/overall/latency/ttft_ms/p50"),
        ttft_p99_ms: f("/overall/latency/ttft_ms/p99"),
        tpot_p50_ms: f("/overall/latency/tpot_ms/p50"),
        itl_p99_ms: f("/overall/latency/itl_ms/p99"),
        e2e_p50_ms: f("/overall/latency/e2e_ms/p50"),
        output_tps: f("/overall/throughput/output_tps"),
        rps: f("/overall/throughput/rps"),
        cost_usd: f("/overall/cost/total_usd"),
        stages: report.pointer("/stages").and_then(|s| s.as_array()).map(|a| a.len() as u64),
    }
}

pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
}

impl Store {
    pub async fn open(path: &Path) -> anyhow::Result<Store> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let opts = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true);
        Self::connect(opts).await
    }

    pub async fn in_memory() -> anyhow::Result<Store> {
        Self::connect(SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true)).await
    }

    async fn connect(opts: SqliteConnectOptions) -> anyhow::Result<Store> {
        // A single connection keeps in-memory databases shared and writes serialized.
        let pool = SqlitePoolOptions::new().max_connections(1).connect_with(opts).await?;
        sqlx::migrate!("./migrations").run(&pool).await?;
        let store = Store { pool };
        store.mark_interrupted().await?;
        Ok(store)
    }

    /// Runs left `running` by a previous process can never finish.
    async fn mark_interrupted(&self) -> anyhow::Result<()> {
        sqlx::query("UPDATE runs SET status = 'failed', error = 'interrupted (server restarted)', finished_at = ? WHERE status = 'running'")
            .bind(now())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ---- targets -------------------------------------------------------

    fn target_from_row(row: &sqlx::sqlite::SqliteRow) -> anyhow::Result<TargetRecord> {
        let pricing: Option<String> = row.try_get("pricing_json")?;
        Ok(TargetRecord {
            id: row.try_get("id")?,
            name: row.try_get("name")?,
            target: serde_json::from_str(row.try_get::<&str, _>("config_json")?)?,
            pricing: pricing.map(|p| serde_json::from_str(&p)).transpose()?,
            has_secret: row.try_get::<i64, _>("has_secret")? != 0,
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        })
    }

    pub async fn list_targets(&self) -> anyhow::Result<Vec<TargetRecord>> {
        let rows = sqlx::query("SELECT * FROM targets ORDER BY name").fetch_all(&self.pool).await?;
        rows.iter().map(Self::target_from_row).collect()
    }

    pub async fn get_target(&self, id: &str) -> anyhow::Result<Option<TargetRecord>> {
        let row = sqlx::query("SELECT * FROM targets WHERE id = ?").bind(id).fetch_optional(&self.pool).await?;
        row.as_ref().map(Self::target_from_row).transpose()
    }

    pub async fn upsert_target(&self, t: &TargetRecord) -> anyhow::Result<()> {
        let mut cfg = t.target.clone();
        cfg.api_key = None;
        sqlx::query(
            "INSERT INTO targets (id, name, config_json, pricing_json, has_secret, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, config_json = excluded.config_json,
               pricing_json = excluded.pricing_json, has_secret = excluded.has_secret, updated_at = excluded.updated_at",
        )
        .bind(&t.id)
        .bind(&t.name)
        .bind(serde_json::to_string(&cfg)?)
        .bind(t.pricing.as_ref().map(serde_json::to_string).transpose()?)
        .bind(t.has_secret as i64)
        .bind(if t.created_at.is_empty() { now() } else { t.created_at.clone() })
        .bind(now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_target(&self, id: &str) -> anyhow::Result<bool> {
        let r = sqlx::query("DELETE FROM targets WHERE id = ?").bind(id).execute(&self.pool).await?;
        Ok(r.rows_affected() > 0)
    }

    // ---- runs ----------------------------------------------------------

    pub async fn insert_run(
        &self,
        id: &str,
        name: Option<&str>,
        target_id: Option<&str>,
        config: &Value,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO runs (id, name, target_id, status, config_json, created_at) VALUES (?, ?, ?, 'running', ?, ?)",
        )
        .bind(id)
        .bind(name)
        .bind(target_id)
        .bind(serde_json::to_string(config)?)
        .bind(now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn finish_run(
        &self,
        id: &str,
        status: RunStatus,
        report: Option<&Value>,
        error: Option<&str>,
    ) -> anyhow::Result<()> {
        sqlx::query("UPDATE runs SET status = ?, report_json = ?, error = ?, finished_at = ? WHERE id = ?")
            .bind(status.as_str())
            .bind(report.map(serde_json::to_string).transpose()?)
            .bind(error)
            .bind(now())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn list_runs(&self, limit: i64) -> anyhow::Result<Vec<RunSummary>> {
        let rows = sqlx::query(
            "SELECT id, name, target_id, status, config_json, report_json, error, created_at, finished_at
             FROM runs ORDER BY created_at DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let config: Value = serde_json::from_str(row.try_get::<&str, _>("config_json")?).unwrap_or(Value::Null);
            let report: Option<Value> =
                row.try_get::<Option<String>, _>("report_json")?.and_then(|r| serde_json::from_str(&r).ok());
            let s = |p: &str| config.pointer(p).and_then(|v| v.as_str()).map(String::from);
            out.push(RunSummary {
                id: row.try_get("id")?,
                name: row.try_get("name")?,
                target_id: row.try_get("target_id")?,
                status: RunStatus::parse(row.try_get("status")?),
                protocol: s("/target/protocol"),
                model: s("/target/model"),
                mode: s("/load/mode"),
                error: row.try_get("error")?,
                created_at: row.try_get("created_at")?,
                finished_at: row.try_get("finished_at")?,
                headline: report.as_ref().map(headline).unwrap_or_default(),
            });
        }
        Ok(out)
    }

    pub async fn get_run(&self, id: &str) -> anyhow::Result<Option<RunRecord>> {
        let Some(row) = sqlx::query("SELECT * FROM runs WHERE id = ?").bind(id).fetch_optional(&self.pool).await?
        else {
            return Ok(None);
        };
        Ok(Some(RunRecord {
            id: row.try_get("id")?,
            name: row.try_get("name")?,
            target_id: row.try_get("target_id")?,
            status: RunStatus::parse(row.try_get("status")?),
            config: serde_json::from_str(row.try_get::<&str, _>("config_json")?)?,
            report: row.try_get::<Option<String>, _>("report_json")?.map(|r| serde_json::from_str(&r)).transpose()?,
            error: row.try_get("error")?,
            created_at: row.try_get("created_at")?,
            finished_at: row.try_get("finished_at")?,
        }))
    }

    pub async fn delete_run(&self, id: &str) -> anyhow::Result<bool> {
        let r = sqlx::query("DELETE FROM runs WHERE id = ?").bind(id).execute(&self.pool).await?;
        Ok(r.rows_affected() > 0)
    }

    pub async fn insert_samples(&self, run_id: &str, samples: &[RequestSample]) -> anyhow::Result<()> {
        let mut tx = self.pool.begin().await?;
        for s in samples {
            sqlx::query("INSERT OR REPLACE INTO samples (run_id, seq, data) VALUES (?, ?, ?)")
                .bind(run_id)
                .bind(s.seq as i64)
                .bind(serde_json::to_string(s)?)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn samples(&self, run_id: &str) -> anyhow::Result<Vec<RequestSample>> {
        let rows = sqlx::query("SELECT data FROM samples WHERE run_id = ? ORDER BY seq")
            .bind(run_id)
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(|r| Ok(serde_json::from_str(r.try_get::<&str, _>("data")?)?)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photon_providers::ProtocolKind;

    fn target() -> TargetConfig {
        serde_json::from_value(serde_json::json!({
            "protocol": "openai", "url": "http://x/v1", "model": "m", "api_key": "secret"
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn roundtrip() {
        let st = Store::in_memory().await.unwrap();
        let rec = TargetRecord {
            id: "t1".into(),
            name: "local".into(),
            target: target(),
            pricing: None,
            has_secret: true,
            created_at: String::new(),
            updated_at: String::new(),
        };
        st.upsert_target(&rec).await.unwrap();
        let got = st.get_target("t1").await.unwrap().unwrap();
        assert_eq!(got.target.protocol, ProtocolKind::Openai);
        assert!(got.target.api_key.is_none(), "secrets must not be stored in SQLite");

        let cfg = serde_json::json!({"target": {"protocol": "openai", "model": "m"}, "load": {"mode": "sweep"}});
        st.insert_run("r1", Some("run"), Some("t1"), &cfg).await.unwrap();
        let samples = vec![
            RequestSample { seq: 0, e2e_ms: 5.0, ..Default::default() },
            RequestSample { seq: 1, ..Default::default() },
        ];
        st.insert_samples("r1", &samples).await.unwrap();
        let report = serde_json::json!({"overall": {"latency": {"ttft_ms": {"p50": 12.5}}, "throughput": {"requests": 2}}, "stages": [{}, {}]});
        st.finish_run("r1", RunStatus::Completed, Some(&report), None).await.unwrap();

        let list = st.list_runs(10).await.unwrap();
        assert_eq!(list[0].headline.ttft_p50_ms, Some(12.5));
        assert_eq!(list[0].headline.stages, Some(2));
        assert_eq!(list[0].mode.as_deref(), Some("sweep"));
        assert_eq!(st.samples("r1").await.unwrap().len(), 2);
        assert!(st.delete_run("r1").await.unwrap());
        assert!(st.samples("r1").await.unwrap().is_empty(), "samples cascade");
    }
}
