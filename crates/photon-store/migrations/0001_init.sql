CREATE TABLE targets (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    config_json TEXT NOT NULL,      -- TargetConfig without secrets
    pricing_json TEXT,
    has_secret  INTEGER NOT NULL DEFAULT 0,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE runs (
    id          TEXT PRIMARY KEY,
    name        TEXT,
    target_id   TEXT,
    status      TEXT NOT NULL,      -- running | completed | failed | cancelled
    config_json TEXT NOT NULL,      -- RunConfig, redacted
    report_json TEXT,
    error       TEXT,
    created_at  TEXT NOT NULL,
    finished_at TEXT
);
CREATE INDEX runs_created ON runs(created_at DESC);

CREATE TABLE samples (
    run_id  TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    seq     INTEGER NOT NULL,
    data    TEXT NOT NULL,          -- RequestSample JSON
    PRIMARY KEY (run_id, seq)
);
