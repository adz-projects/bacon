-- Imported sources take tags too, without being converted to notes. Same
-- shape as note_tags; a tag is kept while any note or source carries it.
CREATE TABLE source_tags (
    source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    tag_id    TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    added_by  TEXT NOT NULL DEFAULT 'user',
    PRIMARY KEY (source_id, tag_id)
);

CREATE INDEX idx_source_tags_tag ON source_tags(tag_id);
