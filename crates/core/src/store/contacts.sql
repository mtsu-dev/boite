-- What two owners write to each other, numbered as it came here. `chat` says that their mochis may read it: without
-- it, a message is between the two alone.
CREATE TABLE contact_messages (
  seq       INTEGER PRIMARY KEY AUTOINCREMENT,
  peer      TEXT    NOT NULL,
  id        TEXT    NOT NULL,
  direction TEXT    NOT NULL,
  text      TEXT    NOT NULL,
  at        INTEGER NOT NULL,
  status    TEXT    NOT NULL,
  unread    INTEGER NOT NULL,
  chat      TEXT,
  UNIQUE (peer, direction, id)
);
CREATE INDEX contact_messages_of ON contact_messages (peer, seq);
CREATE INDEX contact_messages_unread ON contact_messages (peer) WHERE unread;
CREATE INDEX contact_messages_waiting ON contact_messages (peer, seq) WHERE status IN ('pending', 'sending');
