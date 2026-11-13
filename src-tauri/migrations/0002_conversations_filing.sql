-- Phase 5-7 additions. Numbered, append-only: never edit a shipped migration.

-- One engine session per conversation (ask box, folder chat). Bacon stores
-- the session_id and re-fetches history; transcripts are never copied here.
CREATE TABLE conversations (
    id              TEXT PRIMARY KEY,
    scope_folder_id TEXT REFERENCES folders(id),
    session_id      TEXT,
    title           TEXT NOT NULL DEFAULT '',
    created_at      TEXT NOT NULL
);

-- Filing proposals the user must approve: a new folder (rule 2) or a
-- below-threshold move (rule 3). payload is JSON.
CREATE TABLE filing_suggestions (
    id         TEXT PRIMARY KEY,
    note_id    TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,              -- 'move' | 'new_folder'
    payload    TEXT NOT NULL,
    status     TEXT NOT NULL DEFAULT 'pending',  -- pending | approved | dismissed
    created_at TEXT NOT NULL
);
CREATE INDEX idx_filing_suggestions_note ON filing_suggestions(note_id);
