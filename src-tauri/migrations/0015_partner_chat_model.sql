-- Providers hold many models now: a partner chat's own choice is a provider
-- AND a model. NULL model (with a NULL provider) = the Writing partner model
-- from Settings → AI models.
ALTER TABLE note_partners ADD COLUMN model TEXT;
