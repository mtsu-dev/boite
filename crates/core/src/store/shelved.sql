-- The conversations of a project that was taken off the list, with those deleted from it: they have a `root`.
CREATE TABLE shelved (
    id      TEXT PRIMARY KEY,
    data    TEXT NOT NULL,
    project TEXT AS (data ->> 'projectId'),
    root    TEXT,
    at      INTEGER
);
INSERT INTO shelved (id, data) SELECT id, data FROM threads WHERE project NOT IN (SELECT id FROM projects);
DELETE FROM threads WHERE project NOT IN (SELECT id FROM projects);
