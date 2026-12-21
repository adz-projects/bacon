-- Saved "Always allow" read rules created from HITL approval cards.
-- Each rule grants read-only access inside `root_path` (generalized for
-- expansive read approval, e.g. Zotero's `storage` folder). Bacon's own
-- database and settings stay off-limits regardless of rules.
CREATE TABLE approval_rules (
    id         TEXT PRIMARY KEY,
    root_key   TEXT NOT NULL UNIQUE,
    root_path  TEXT NOT NULL,
    label      TEXT NOT NULL,
    created_at TEXT NOT NULL
);
