// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Append-only measurement history: `<data>/history/<entry-id>.jsonl`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use anyhow::Context;

use crate::fleet::LbResult;

pub fn append(data_dir: &Path, r: &LbResult) -> anyhow::Result<()> {
    let dir = data_dir.join("history");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.jsonl", r.id));
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    writeln!(f, "{}", serde_json::to_string(r)?)?;
    Ok(())
}

/// All history, oldest first per entry. Malformed lines are skipped with a warning.
pub fn load(data_dir: &Path) -> anyhow::Result<BTreeMap<String, Vec<LbResult>>> {
    let mut out = BTreeMap::new();
    let dir = data_dir.join("history");
    if !dir.exists() {
        return Ok(out);
    }
    for entry in std::fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let text = std::fs::read_to_string(&path)?;
        let mut rows: Vec<LbResult> = Vec::new();
        for (i, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            match serde_json::from_str::<LbResult>(line) {
                Ok(r) => rows.push(r),
                Err(e) => tracing::warn!("{}:{}: skipping bad line: {e}", path.display(), i + 1),
            }
        }
        rows.sort_by_key(|r| r.ts);
        if let Some(id) = path.file_stem().and_then(|s| s.to_str()) {
            out.insert(id.to_string(), rows);
        }
    }
    Ok(out)
}
