-- Version milestones (version rule 8): any version can carry a name and a
-- pin. Pinned versions are never thinned; a milestone is both at once.
ALTER TABLE note_versions ADD COLUMN label TEXT;
ALTER TABLE note_versions ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;