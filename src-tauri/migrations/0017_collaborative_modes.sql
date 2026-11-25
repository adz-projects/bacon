-- Personal margin notes saved without asking the model; shown as the
-- opening user card on the thread and visible to the writing partner.
ALTER TABLE comment_threads ADD COLUMN user_note TEXT;
-- Passages a critique marked under "What's strong (protect these)", kept as
-- JSON so revisions guard them without cluttering the comment margin.
ALTER TABLE note_partners ADD COLUMN protected_json TEXT;
