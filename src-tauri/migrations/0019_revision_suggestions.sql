-- Partner Revise as suggestions: each change a Revise proposes becomes a
-- comment thread on its passage with the change as a pending suggestion,
-- reviewed one by one or all at once. The threads of one Revise share its
-- revision_id; NULL for every other thread.
ALTER TABLE comment_threads ADD COLUMN revision_id TEXT;
CREATE INDEX idx_comment_threads_revision ON comment_threads(note_id, revision_id)
    WHERE revision_id IS NOT NULL;
