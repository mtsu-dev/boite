-- What the chat between two people that their mochis read has to do here: a message that asks for the mochi of this side
-- and that it has yet to be told of, and what became of the work that one asked for.
CREATE TABLE contact_chat_wakes (
  seq INTEGER PRIMARY KEY REFERENCES contact_messages (seq) ON DELETE CASCADE
);
CREATE TABLE contact_chat_work (
  seq     INTEGER PRIMARY KEY REFERENCES contact_messages (seq) ON DELETE CASCADE,
  outcome TEXT NOT NULL,
  project TEXT,
  brief   TEXT,
  thread  TEXT
);
