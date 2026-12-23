-- What wakes a mochi from outside. What waits to be told of one is in the document `trigger/<id>`.
CREATE TABLE triggers (
  id    TEXT PRIMARY KEY,
  data  TEXT NOT NULL,
  mochi TEXT AS (data ->> 'agentId')
);
CREATE INDEX triggers_mochi ON triggers (mochi);
-- The mail a mochi reads. What was seen of it is in the document `mailbox/<id>`.
CREATE TABLE mailboxes (
  id    TEXT PRIMARY KEY,
  data  TEXT NOT NULL,
  mochi TEXT AS (data ->> 'agentId')
);
CREATE INDEX mailboxes_mochi ON mailboxes (mochi);
