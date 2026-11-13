-- Bacon schema v1. Numbered, append-only: never edit a shipped migration.

CREATE TABLE folders (
    id        TEXT PRIMARY KEY,
    parent_id TEXT REFERENCES folders(id),
    name      TEXT NOT NULL,
    is_system INTEGER NOT NULL DEFAULT 0
);

-- The one system folder every new note lands in unless created elsewhere.
INSERT INTO folders (id, parent_id, name, is_system)
VALUES ('to-be-filed', NULL, 'To Be Filed', 1);

CREATE TABLE notes (
    id         TEXT PRIMARY KEY,
    folder_id  TEXT NOT NULL REFERENCES folders(id),
    title      TEXT NOT NULL DEFAULT '',
    body_md    TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    placed_by  TEXT NOT NULL DEFAULT 'default',  -- 'default' | 'user' | 'model'
    created_by TEXT NOT NULL DEFAULT 'user'      -- 'user' | 'tool'
);
CREATE INDEX idx_notes_folder ON notes(folder_id);
CREATE INDEX idx_notes_updated ON notes(updated_at);

CREATE TABLE note_versions (
    id         TEXT PRIMARY KEY,
    note_id    TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    title      TEXT NOT NULL,
    body_md    TEXT NOT NULL,
    created_at TEXT NOT NULL,
    cause      TEXT NOT NULL                     -- 'edit' | 'suggestion' | 'tool' | 'restore'
);
CREATE INDEX idx_versions_note ON note_versions(note_id, created_at);

CREATE TABLE tags (
    id   TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);

CREATE TABLE note_tags (
    note_id  TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    tag_id   TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    added_by TEXT NOT NULL DEFAULT 'user',       -- 'user' | 'model'
    PRIMARY KEY (note_id, tag_id)
);

CREATE TABLE sources (
    id          TEXT PRIMARY KEY,
    folder_id   TEXT NOT NULL REFERENCES folders(id),
    kind        TEXT NOT NULL,
    title       TEXT NOT NULL,
    origin      TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    imported_at TEXT NOT NULL
);

CREATE TABLE chunks (
    id        TEXT PRIMARY KEY,
    note_id   TEXT REFERENCES notes(id) ON DELETE CASCADE,
    source_id TEXT REFERENCES sources(id) ON DELETE CASCADE,
    ordinal   INTEGER NOT NULL,
    text      TEXT NOT NULL,
    page      INTEGER,
    read_by   TEXT NOT NULL DEFAULT 'text'       -- 'text' | 'vision'
);
CREATE INDEX idx_chunks_note ON chunks(note_id);
CREATE INDEX idx_chunks_source ON chunks(source_id);

CREATE TABLE chunk_vectors (
    chunk_id TEXT NOT NULL REFERENCES chunks(id) ON DELETE CASCADE,
    model    TEXT NOT NULL,
    dims     INTEGER NOT NULL,
    vector   BLOB NOT NULL,
    PRIMARY KEY (chunk_id, model)
);

CREATE VIRTUAL TABLE chunks_fts USING fts5(text, content='chunks', content_rowid='rowid');

CREATE TRIGGER chunks_ai AFTER INSERT ON chunks BEGIN
    INSERT INTO chunks_fts(rowid, text) VALUES (new.rowid, new.text);
END;
CREATE TRIGGER chunks_ad AFTER DELETE ON chunks BEGIN
    INSERT INTO chunks_fts(chunks_fts, rowid, text) VALUES ('delete', old.rowid, old.text);
END;
CREATE TRIGGER chunks_au AFTER UPDATE ON chunks BEGIN
    INSERT INTO chunks_fts(chunks_fts, rowid, text) VALUES ('delete', old.rowid, old.text);
    INSERT INTO chunks_fts(rowid, text) VALUES (new.rowid, new.text);
END;

CREATE TABLE comment_threads (
    id           TEXT PRIMARY KEY,
    note_id      TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    anchor_start INTEGER NOT NULL,
    anchor_end   INTEGER NOT NULL,
    anchor_quote TEXT NOT NULL,
    session_id   TEXT,
    status       TEXT NOT NULL DEFAULT 'open'
);

CREATE TABLE suggestions (
    id          TEXT PRIMARY KEY,
    thread_id   TEXT NOT NULL REFERENCES comment_threads(id) ON DELETE CASCADE,
    range_start INTEGER NOT NULL,
    range_end   INTEGER NOT NULL,
    replacement TEXT NOT NULL,
    status      TEXT NOT NULL DEFAULT 'pending'
);

CREATE TABLE filing_log (
    id         TEXT PRIMARY KEY,
    note_id    TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    from_folder TEXT NOT NULL,
    to_folder  TEXT NOT NULL,
    tags_added TEXT NOT NULL DEFAULT '[]',       -- JSON array of tag ids
    at         TEXT NOT NULL,
    undone     INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_filing_note ON filing_log(note_id);
