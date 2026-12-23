-- What lets the agent of a conversation in, by the hash of its token: `agent/door.rs`.
CREATE TABLE doors (
  thread TEXT PRIMARY KEY,
  key    TEXT NOT NULL UNIQUE,
  since  INTEGER NOT NULL
);
ALTER TABLE runs DROP COLUMN token;
