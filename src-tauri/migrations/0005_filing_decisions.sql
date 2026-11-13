-- Auto-filing no longer asks: it decides, and records the decision so the user
-- can see it and change a wrong one. One row per decision (a note is decided
-- once; "try again" replaces the row).
--
-- folder_id is the folder the note was filed into, or NULL when no folder was
-- confident enough and the note stayed in To Be Filed. alternatives holds the
-- runners-up as JSON [{folder_id, score}]. corrected_to is set when the user
-- moved the note somewhere else afterwards.
CREATE TABLE filing_decisions (
    id           TEXT PRIMARY KEY,
    note_id      TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    folder_id    TEXT,
    confidence   REAL NOT NULL,
    source       TEXT NOT NULL,             -- 'decision_model' | 'provider'
    alternatives TEXT NOT NULL DEFAULT '[]',
    log_entry_id TEXT,
    corrected_to TEXT,
    at           TEXT NOT NULL
);
CREATE INDEX idx_filing_decisions_note ON filing_decisions(note_id);
CREATE INDEX idx_filing_decisions_at ON filing_decisions(at);
