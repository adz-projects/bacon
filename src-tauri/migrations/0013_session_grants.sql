-- Files and folders the user named in a chat turn: the model may read inside
-- them (read-only) in that conversation. Keyed by engine session id, since
-- that is what an approval pause names.
CREATE TABLE session_grants (
    session_id TEXT NOT NULL,
    path       TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (session_id, path)
);
