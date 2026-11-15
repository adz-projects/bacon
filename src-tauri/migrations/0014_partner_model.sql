-- Partner mode: the model (provider card) and reasoning effort chosen for
-- this note's partner chat. NULL = the app's default. A new chat deletes the
-- row, so the choice reverts to the default with every new chat.
ALTER TABLE note_partners ADD COLUMN provider_id TEXT;
ALTER TABLE note_partners ADD COLUMN effort TEXT;
