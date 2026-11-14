-- One-time maintenance jobs that run in the background after an upgrade
-- (e.g. re-extracting imported sources when an extractor improves). A row
-- means the job is done.
CREATE TABLE maintenance (
    key     TEXT PRIMARY KEY,
    done_at TEXT NOT NULL
);
