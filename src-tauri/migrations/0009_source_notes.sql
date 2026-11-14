-- The user's own notes on passages of an imported source, which itself stays
-- read-only. Anchored like comment threads (UTF-8 byte offset into the
-- source's text + the quoted text, re-found by quote). Never sent to a model.
CREATE TABLE source_notes (
    id           TEXT PRIMARY KEY,
    source_id    TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    anchor_start INTEGER NOT NULL,
    anchor_end   INTEGER NOT NULL,
    anchor_quote TEXT NOT NULL,
    body         TEXT NOT NULL DEFAULT '',
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL
);
CREATE INDEX idx_source_notes_source ON source_notes(source_id);
