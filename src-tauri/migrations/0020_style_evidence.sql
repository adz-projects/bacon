-- Style evidence: how the user answered the model's proposed edits (accepted
-- as proposed, edited before accepting, rejected), kept so the next style
-- sheet build can fold the patterns in. Never for a vault note: purged when
-- a note moves into the vault, and gone with the note.
CREATE TABLE style_evidence (
    id          TEXT PRIMARY KEY,
    note_id     TEXT REFERENCES notes(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL,   -- accepted | edited | rejected
    source      TEXT NOT NULL,   -- comment | critique | revision
    label       TEXT,            -- a sketch's or option's label
    original    TEXT NOT NULL,   -- the passage as it stood
    proposed    TEXT NOT NULL,   -- what the model proposed
    final       TEXT,            -- what the user kept, when they edited it
    created_at  TEXT NOT NULL
);
CREATE INDEX idx_style_evidence_created ON style_evidence(created_at);
