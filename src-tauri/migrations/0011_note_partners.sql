-- Partner mode: one writing-partner conversation per note. The transcript
-- lives in the engine; Bacon keeps only the session id (source of truth 2).
CREATE TABLE note_partners (
    note_id    TEXT PRIMARY KEY REFERENCES notes(id) ON DELETE CASCADE,
    session_id TEXT,
    created_at TEXT NOT NULL
);
