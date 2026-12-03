-- Unified sorting & upkeep log (7-day / latest-entry undo), opt-in folder
-- rules, saveable smart views, sorting metrics, and rejected-merge memory.
-- Numbered, append-only: never edit a shipped migration.

CREATE TABLE sorting_log (
    id           TEXT PRIMARY KEY,
    batch_id     TEXT,
    kind         TEXT NOT NULL,                      -- 'sort' | 'resort' | 'merge_subject' | 'split_subject' | 'migration' | 'folder_gather' | 'folder_rule'
    item_kind    TEXT,
    item_id      TEXT,
    summary      TEXT NOT NULL,
    undo_payload TEXT NOT NULL,
    created_at   TEXT NOT NULL,
    undone_at    TEXT
);
CREATE INDEX idx_sorting_log_created ON sorting_log(created_at DESC);
CREATE INDEX idx_sorting_log_batch ON sorting_log(batch_id);

CREATE TABLE folder_rules (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    folder_id   TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    filter_json TEXT NOT NULL,
    enabled     INTEGER NOT NULL DEFAULT 1,
    created_at  TEXT NOT NULL
);

CREATE TABLE smart_views (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    filter_json TEXT NOT NULL,
    created_at  TEXT NOT NULL
);

CREATE TABLE sorting_metrics (
    id         TEXT PRIMARY KEY,
    event_kind TEXT NOT NULL,
    item_id    TEXT,
    detail     TEXT NOT NULL DEFAULT '{}',
    at         TEXT NOT NULL
);
CREATE INDEX idx_sorting_metrics_at ON sorting_metrics(at DESC);

CREATE TABLE rejected_merges (
    subject_a TEXT NOT NULL,
    subject_b TEXT NOT NULL,
    at        TEXT NOT NULL,
    PRIMARY KEY (subject_a, subject_b)
);
