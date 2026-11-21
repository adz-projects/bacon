-- Critique in partner mode. A comment thread the critique opened carries the
-- finding it was opened with (markdown, shown as the thread's first card and
-- quoted into its first reply); NULL for the user's own comments.
ALTER TABLE comment_threads ADD COLUMN finding TEXT;
-- A suggestion's label: a critique sketch's "Structural — …" / "Voice — …".
-- NULL = an ordinary proposed edit.
ALTER TABLE suggestions ADD COLUMN label TEXT;
-- 1 while a partner chat's critique brief waits for Run critique.
ALTER TABLE note_partners ADD COLUMN critique_brief INTEGER NOT NULL DEFAULT 0;
