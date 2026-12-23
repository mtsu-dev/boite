-- What a person wants no trace of: tables of the one connection that writes, which stay in memory and end with it.
PRAGMA temp_store = MEMORY;
-- What is written, as `drafts` has the rest, and the connection of a client it is for.
CREATE TEMP TABLE private (id TEXT PRIMARY KEY, client INTEGER NOT NULL, data TEXT NOT NULL);
-- Its files, whole. Each waits until some moment for a box to name it.
CREATE TEMP TABLE private_files (
    id TEXT PRIMARY KEY, client INTEGER NOT NULL, data TEXT NOT NULL, bytes INTEGER NOT NULL, until INTEGER
);
