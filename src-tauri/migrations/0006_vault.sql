-- The vault: a system folder whose notes no model ever reads (they are never
-- indexed, retrieved, filed, tagged or commented on by one), optionally
-- encrypted with a password. `notes.encrypted` marks a note whose title and
-- body are stored sealed; `vault_meta` holds the one row of vault settings.
-- Idempotent: a stable id means re-running never duplicates the folder.
INSERT OR IGNORE INTO folders (id, parent_id, name, is_system)
VALUES ('vault', NULL, 'Vault', 1);

ALTER TABLE notes ADD COLUMN encrypted INTEGER NOT NULL DEFAULT 0;

CREATE TABLE vault_meta (
    id        INTEGER PRIMARY KEY CHECK (id = 1),
    encrypted INTEGER NOT NULL DEFAULT 0,
    -- Argon2id salt and a sealed known value, set while encryption is on: the
    -- password is checked by opening `verifier`, never stored.
    salt      BLOB,
    verifier  TEXT
);
INSERT INTO vault_meta (id, encrypted) VALUES (1, 0);
