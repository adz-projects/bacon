-- Model work that could not run because no provider answered (offline): a
-- comment waiting for its reply, or a note waiting to be filed/tagged. A
-- background sweep retries them in order once a provider answers again.
CREATE TABLE pending_tasks (
    id         TEXT PRIMARY KEY,
    kind       TEXT NOT NULL,          -- 'comment' | 'filing'
    target_id  TEXT NOT NULL,          -- thread id | note id
    message    TEXT NOT NULL DEFAULT '',
    attempts   INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_pending_tasks_target ON pending_tasks(target_id);
