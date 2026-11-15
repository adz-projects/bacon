-- Small persisted UI state (e.g. the last note the user was working on, so a
-- window opened with none open can pick up there).
CREATE TABLE app_state (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
