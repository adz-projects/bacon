-- Genre & Subject taxonomy, Style calibration flag, and removal of To Be Filed.
-- Numbered, append-only: never edit a shipped migration.

-- 1. Move any existing To Be Filed items into General, then remove To Be Filed.
INSERT OR IGNORE INTO folders (id, parent_id, name, is_system)
VALUES ('general', NULL, 'General', 0);

UPDATE notes SET folder_id = 'general' WHERE folder_id = 'to-be-filed';
UPDATE sources SET folder_id = 'general' WHERE folder_id = 'to-be-filed';
UPDATE folders SET parent_id = NULL WHERE parent_id = 'to-be-filed';
UPDATE conversations SET scope_folder_id = 'general' WHERE scope_folder_id = 'to-be-filed';
DELETE FROM folders WHERE id = 'to-be-filed';

-- 2. Decouple Style Calibration from subjects/tags.
ALTER TABLE notes ADD COLUMN is_style_sample INTEGER NOT NULL DEFAULT 0;

-- 3. Store extracted metadata hints on imported sources (JSON-LD / OpenGraph / DOI / file kind).
ALTER TABLE sources ADD COLUMN imported_meta_json TEXT;

-- 4. Subjects vocabulary, aliases, and description embeddings.
CREATE TABLE subjects (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    status      TEXT NOT NULL DEFAULT 'provisional', -- 'provisional' | 'established'
    created_by  TEXT NOT NULL DEFAULT 'model',       -- 'user' | 'model' | 'migration'
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);
CREATE UNIQUE INDEX idx_subjects_name_nocase ON subjects(name COLLATE NOCASE);

CREATE TABLE subject_aliases (
    alias      TEXT NOT NULL,
    subject_id TEXT NOT NULL REFERENCES subjects(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    PRIMARY KEY (alias COLLATE NOCASE)
);
CREATE INDEX idx_subject_aliases_subject ON subject_aliases(subject_id);

CREATE TABLE subject_vectors (
    subject_id TEXT NOT NULL REFERENCES subjects(id) ON DELETE CASCADE,
    model      TEXT NOT NULL,
    dims       INTEGER NOT NULL,
    vector     BLOB NOT NULL,
    PRIMARY KEY (subject_id, model)
);

-- 5. Per-note and per-source Genre + Schema Type + Main Entity Type.
CREATE TABLE item_classifications (
    item_kind          TEXT NOT NULL,                -- 'note' | 'source'
    item_id            TEXT NOT NULL,
    genre_id           TEXT NOT NULL,
    schema_type        TEXT NOT NULL,
    main_entity_type   TEXT,
    set_by             TEXT NOT NULL,                -- 'user' | 'import' | 'model:<id>' | 'migration'
    confidence         REAL NOT NULL DEFAULT 1.0,
    reason             TEXT NOT NULL DEFAULT '',
    confirmed_at       TEXT,
    needs_look         INTEGER NOT NULL DEFAULT 0,
    needs_look_reason  TEXT,                         -- 'unsure_genre' | 'no_subject' | 'both'
    sorted_word_count  INTEGER NOT NULL DEFAULT 0,
    sorted_fingerprint TEXT NOT NULL DEFAULT '',
    updated_at         TEXT NOT NULL,
    PRIMARY KEY (item_kind, item_id)
);
CREATE INDEX idx_item_class_genre ON item_classifications(genre_id);
CREATE INDEX idx_item_class_schema ON item_classifications(schema_type);
CREATE INDEX idx_item_class_needs_look ON item_classifications(needs_look) WHERE needs_look = 1;

-- 6. Per-note and per-source Subject assignments (cap of 4, 1 starred primary).
CREATE TABLE item_subjects (
    item_kind    TEXT NOT NULL,                      -- 'note' | 'source'
    item_id      TEXT NOT NULL,
    subject_id   TEXT NOT NULL REFERENCES subjects(id) ON DELETE CASCADE,
    is_primary   INTEGER NOT NULL DEFAULT 0,
    set_by       TEXT NOT NULL,                      -- 'user' | 'model:<id>' | 'migration'
    confidence   REAL NOT NULL DEFAULT 1.0,
    reason       TEXT NOT NULL DEFAULT '',
    confirmed_at TEXT,
    assigned_at  TEXT NOT NULL,
    PRIMARY KEY (item_kind, item_id, subject_id)
);
CREATE INDEX idx_item_subjects_subject ON item_subjects(subject_id);
