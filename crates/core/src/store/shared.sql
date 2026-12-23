-- Projects of two people that belong together, as this side knows it.
CREATE TABLE shared_projects (
  id      TEXT PRIMARY KEY,
  data    TEXT NOT NULL,
  contact TEXT AS (data ->> 'contact'),
  project TEXT AS (data ->> 'project')
);
CREATE INDEX shared_projects_contact ON shared_projects (contact);
CREATE INDEX shared_projects_project ON shared_projects (project);
-- What the other side is still to hear of one, in order.
CREATE TABLE shared_queue (
  seq     INTEGER PRIMARY KEY AUTOINCREMENT,
  contact TEXT NOT NULL,
  data    TEXT NOT NULL
);
CREATE INDEX shared_queue_contact ON shared_queue (contact, seq);
-- What was asked under a name already, by whom, and what came of it: asked again, it is not done again.
CREATE TABLE shared_receipts (
  actor   TEXT NOT NULL,
  request TEXT NOT NULL,
  hash    BLOB NOT NULL,
  answer  TEXT NOT NULL,
  PRIMARY KEY (actor, request)
) WITHOUT ROWID;
-- Work that one side has done on the machine of the other, as this side knows it.
CREATE TABLE shared_jobs (
  id     TEXT PRIMARY KEY,
  data   TEXT NOT NULL,
  shared TEXT AS (data ->> 'sharedProjectId'),
  root   TEXT AS (data ->> '$.root.thread'),
  worker TEXT AS (data ->> '$.worker.threadId'),
  status TEXT AS (data ->> 'status')
);
CREATE INDEX shared_jobs_shared ON shared_jobs (shared);
CREATE INDEX shared_jobs_root ON shared_jobs (root) WHERE root IS NOT NULL;
CREATE INDEX shared_jobs_worker ON shared_jobs (worker) WHERE worker IS NOT NULL;
-- What the agents of the other side did here, or tried to. One that is still to be looked at says under which decisions
-- of the owner it was done.
CREATE TABLE shared_deeds (
  seq     INTEGER PRIMARY KEY AUTOINCREMENT,
  id      TEXT NOT NULL UNIQUE,
  shared  TEXT NOT NULL,
  data    TEXT NOT NULL,
  waits   TEXT,
  verdict TEXT
);
CREATE INDEX shared_deeds_shared ON shared_deeds (shared, seq);
CREATE INDEX shared_deeds_waits ON shared_deeds (seq) WHERE waits IS NOT NULL;
CREATE TABLE shared_verdicts (
  seq    INTEGER PRIMARY KEY AUTOINCREMENT,
  id     TEXT NOT NULL UNIQUE,
  shared TEXT NOT NULL,
  data   TEXT NOT NULL
);
CREATE INDEX shared_verdicts_shared ON shared_verdicts (shared, seq);
-- Files that look like secrets, and that the owner lends all the same.
CREATE TABLE shared_lent (
  id     TEXT PRIMARY KEY,
  data   TEXT NOT NULL,
  shared TEXT AS (data ->> 'sharedProjectId')
);
CREATE INDEX shared_lent_shared ON shared_lent (shared);
