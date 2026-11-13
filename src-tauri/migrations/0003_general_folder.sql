-- A starting "General" folder beside the system "To Be Filed" inbox, so a
-- new library has somewhere ordinary to put notes from the first run.
-- Idempotent: a stable id means re-running never duplicates it.
INSERT OR IGNORE INTO folders (id, parent_id, name, is_system)
VALUES ('general', NULL, 'General', 0);
