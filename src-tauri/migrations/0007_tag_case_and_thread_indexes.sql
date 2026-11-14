-- Tag names are one tag regardless of case (the code always treated them so;
-- the schema's UNIQUE was case-sensitive, so a race or a rename could make two).
-- Merge any existing case-duplicates into the oldest row, then enforce it.
CREATE TEMP TABLE tag_merge AS
SELECT t.id AS dup_id,
       (SELECT k.id FROM tags k
         WHERE k.name = t.name COLLATE NOCASE
         ORDER BY k.rowid LIMIT 1) AS keep_id
FROM tags t;
DELETE FROM tag_merge WHERE dup_id = keep_id;

INSERT OR IGNORE INTO note_tags (note_id, tag_id, added_by)
SELECT nt.note_id, m.keep_id, nt.added_by
FROM note_tags nt JOIN tag_merge m ON m.dup_id = nt.tag_id;

DELETE FROM tags WHERE id IN (SELECT dup_id FROM tag_merge);
DROP TABLE tag_merge;

CREATE UNIQUE INDEX idx_tags_name_nocase ON tags(name COLLATE NOCASE);

-- Hot lookups that were full scans: a note's comment threads (every save,
-- restore and accept) and a thread's suggestions.
CREATE INDEX idx_threads_note ON comment_threads(note_id);
CREATE INDEX idx_suggestions_thread ON suggestions(thread_id);
