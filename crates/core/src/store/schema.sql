-- The journal. A record is one JSON document, in the shape clients receive it: a list leaves the database as it
-- was stored, and a new field needs no migration. What a query filters on is read out of the document by a
-- generated column, so nothing is written twice.

CREATE TABLE projects (
  id   TEXT PRIMARY KEY,
  data TEXT NOT NULL
);

CREATE TABLE accounts (
  id       TEXT PRIMARY KEY,
  data     TEXT NOT NULL,
  provider TEXT AS (data ->> 'providerId')
);

CREATE TABLE threads (
  id       TEXT PRIMARY KEY,
  data     TEXT NOT NULL,
  project  TEXT    AS (data ->> 'projectId'),
  parent   TEXT    AS (data ->> 'parentThreadId'),
  archived INTEGER AS (data ->> 'archived'),
  updated  INTEGER AS (data ->> 'updatedAt'),
  done     INTEGER AS (data ->> 'doneAt'),
  watching INTEGER AS (json_array_length(data, '$.pullRequestWatches'))
);
CREATE INDEX threads_shown ON threads (updated) WHERE NOT archived;
CREATE INDEX threads_done ON threads (done) WHERE done > 0;
CREATE INDEX threads_watching ON threads (watching) WHERE watching > 0;
-- What the row of a project counts.
CREATE INDEX threads_archived ON threads (project) WHERE archived;
CREATE INDEX threads_parent ON threads (parent) WHERE parent IS NOT NULL;

-- The last change of each conversation. A client that was away asks for what came after the one it saw, removed
-- conversations included.
CREATE TABLE changes (
  seq    INTEGER PRIMARY KEY AUTOINCREMENT,
  thread TEXT NOT NULL UNIQUE
);
CREATE TRIGGER threads_added AFTER INSERT ON threads BEGIN
  DELETE FROM changes WHERE thread = new.id;
  INSERT INTO changes (thread) VALUES (new.id);
END;
CREATE TRIGGER threads_changed AFTER UPDATE ON threads BEGIN
  DELETE FROM changes WHERE thread = new.id;
  INSERT INTO changes (thread) VALUES (new.id);
END;
CREATE TRIGGER threads_removed AFTER DELETE ON threads BEGIN
  DELETE FROM changes WHERE thread = old.id;
  INSERT INTO changes (thread) VALUES (old.id);
END;

-- Deleted conversations, until it is too late to bring them back. What was said in them stays in its tables.
-- `root` is the one a person deleted, which took the others with it.
CREATE TABLE trash (
  id   TEXT PRIMARY KEY,
  data TEXT NOT NULL,
  root TEXT NOT NULL,
  at   INTEGER NOT NULL
);

-- The conversations of a project that was taken off the list, with those deleted from it: they have a `root`.
CREATE TABLE shelved (
  id    TEXT PRIMARY KEY,
  data  TEXT NOT NULL,
  project TEXT AS (data ->> 'projectId'),
  root  TEXT,
  at    INTEGER
);

CREATE TABLE turns (
  id     TEXT PRIMARY KEY,
  data   TEXT NOT NULL,
  thread TEXT    AS (data ->> 'threadId'),
  status TEXT    AS (data ->> 'status'),
  queued INTEGER AS (data ->> 'queuedAt'),
  finished INTEGER AS (data ->> 'finishedAt'),
  provider TEXT  AS (data ->> '$.execution.providerId'),
  -- The one it ran, which may not be the one it was asked for.
  model  TEXT    AS (coalesce(data ->> '$.execution.effectiveModel', data ->> '$.execution.model')),
  input  INTEGER AS (data ->> '$.usage.inputTokens'),
  output INTEGER AS (data ->> '$.usage.outputTokens'),
  cached INTEGER AS (data ->> '$.usage.cacheReadTokens'),
  wrote  INTEGER AS (data ->> '$.usage.cacheWriteTokens'),
  kept   INTEGER AS (data ->> '$.usage.cacheWriteHourTokens'),
  cost   REAL    AS (data ->> '$.usage.costUsdEquivalent'),
  -- Whether they were counted as they are read now. Those of an older Boite may be guesses.
  sure   INTEGER AS (data ->> '$.usage.buckets')
);
CREATE INDEX turns_thread ON turns (thread, queued);
CREATE INDEX turns_active ON turns (queued) WHERE status = 'queued' OR status = 'running';
-- All that `usage.rs` asks of a turn, so that a year of them is read without opening one.
CREATE INDEX turns_spent ON turns (finished, thread, provider, model, input, output, cached, wrote, kept, cost, sure)
  WHERE finished IS NOT NULL;

-- Messages are the bulk of a journal. `data` is all of a message but its parts, `seq` its place.
CREATE TABLE messages (
  seq    INTEGER PRIMARY KEY,
  data   TEXT NOT NULL,
  id     TEXT AS (data ->> 'id'),
  thread TEXT AS (data ->> 'threadId'),
  turn   TEXT AS (data ->> 'turnId')
);
CREATE UNIQUE INDEX messages_id ON messages (id);
CREATE INDEX messages_thread ON messages (thread, seq);
CREATE INDEX messages_turn ON messages (turn);

-- `head` is the part as a page shows it. When that leaves something out, `body` is the whole part, compressed.
CREATE TABLE parts (
  seq     INTEGER PRIMARY KEY,
  message INTEGER NOT NULL REFERENCES messages (seq) ON DELETE CASCADE,
  idx     INTEGER NOT NULL,
  head    TEXT NOT NULL,
  body    BLOB,
  UNIQUE (message, idx)
);
-- The calls that gave work to an agent inside the agent, for `team/native.rs`: a few of all the parts there are.
CREATE INDEX parts_native ON parts (message)
  WHERE head ->> 'type' = 'tool'
    AND (lower(head ->> 'name') IN ('agent', 'task', 'subagent') OR head ->> 'nativeAgents' IS NOT NULL);

-- What was attached, once however often: the file is `files/<id>/<name>`, and its id comes from its bytes. One that
-- nobody holds is kept `until` then, for the prompt it was sent for.
CREATE TABLE files (
  id      TEXT PRIMARY KEY,
  name    TEXT NOT NULL,
  outline TEXT NOT NULL,
  until   INTEGER
);
CREATE INDEX files_new ON files (until) WHERE until IS NOT NULL;

-- What a person wrote and has not sent, by `inputs/<conversation>` or `drafts/<id>`: `drafts.rs`.
CREATE TABLE drafts (
  id   TEXT PRIMARY KEY,
  data TEXT NOT NULL
);

-- Which part of a message holds which file, or what else does: the draft of this name, or the document.
CREATE TABLE holds (
  file    TEXT NOT NULL REFERENCES files (id),
  message INTEGER REFERENCES messages (seq) ON DELETE CASCADE,
  idx     INTEGER,
  name    TEXT,
  UNIQUE (message, idx),
  UNIQUE (name, file)
);
CREATE INDEX holds_file ON holds (file);

-- The pages that agents keep in the panel, and go with their conversation.
CREATE TABLE panel_apps (
  id      TEXT PRIMARY KEY,
  thread  TEXT NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
  data    TEXT NOT NULL,
  state   TEXT NOT NULL,
  sources TEXT NOT NULL DEFAULT '[]'
);
CREATE INDEX panel_apps_thread ON panel_apps (thread);

-- What each version of one was.
CREATE TABLE panel_pages (
  app     TEXT NOT NULL REFERENCES panel_apps (id) ON DELETE CASCADE,
  version INTEGER NOT NULL,
  html    TEXT NOT NULL,
  PRIMARY KEY (app, version)
);

-- The parts each word was said in, for `search.rs`: by people and agents, never by a tool. The names of what was sent or
-- shown are searched like it: that of a file, or of a picture. It has the `seq` of the parts rather than their text, and
-- those follow one another, which is what makes it small.
CREATE VIRTUAL TABLE words USING fts5 (
  text, content = '', contentless_delete = 1, detail = none, tokenize = 'unicode61 remove_diacritics 2'
);
-- What is searched of each part: its words, or the name after the last slash.
CREATE VIEW parts_words (part, text) AS
SELECT seq, CASE head ->> 'type' WHEN 'text' THEN name ELSE replace(name, rtrim(name, replace(name, '/', '')), '') END
FROM (
  SELECT seq, head, CASE head ->> 'type'
    WHEN 'text' THEN coalesce(head ->> 'displayText', head ->> 'text')
    WHEN 'image' THEN replace(head ->> 'alt', char(92), '/')
    ELSE replace(head ->> 'name', char(92), '/')
  END AS name
  FROM parts
  WHERE head LIKE '{"type":"text"%' OR head LIKE '{"type":"file"%' OR head LIKE '{"type":"artifact"%'
    OR head LIKE '{"type":"image"%'
);
CREATE TRIGGER parts_said AFTER INSERT ON parts BEGIN
  INSERT INTO words (rowid, text) SELECT part, text FROM parts_words WHERE part = new.seq;
END;
CREATE TRIGGER parts_said_anew AFTER UPDATE OF head ON parts BEGIN
  INSERT OR REPLACE INTO words (rowid, text) SELECT part, text FROM parts_words WHERE part = new.seq;
END;
CREATE TRIGGER parts_unsaid AFTER DELETE ON parts
WHEN old.head LIKE '{"type":"text"%' OR old.head LIKE '{"type":"file"%' OR old.head LIKE '{"type":"artifact"%'
  OR old.head LIKE '{"type":"image"%'
BEGIN
  DELETE FROM words WHERE rowid = old.seq;
END;
-- Every word of the index, for what is looked for inside one.
CREATE VIRTUAL TABLE vocabulary USING fts5vocab (words, row);

-- An agent process that is running, by conversation, and all the next core needs to go on with it.
CREATE TABLE runs (
  id   TEXT PRIMARY KEY,
  data TEXT NOT NULL
);
-- What lets the agent of a conversation in, by the hash of its token: `agent/door.rs`.
CREATE TABLE doors (
  thread TEXT PRIMARY KEY,
  key    TEXT NOT NULL UNIQUE,
  since  INTEGER NOT NULL
);

-- The shells that run, and what the next core needs to take them back.
CREATE TABLE terminals (
  id     TEXT PRIMARY KEY,
  data   TEXT NOT NULL,
  thread TEXT AS (data ->> 'threadId')
);
CREATE INDEX terminals_thread ON terminals (thread);

-- The devices that were let in: `devices.rs`.
CREATE TABLE sessions (
  id   TEXT PRIMARY KEY,
  data TEXT NOT NULL,
  key  TEXT AS (data ->> 'key')
);
CREATE UNIQUE INDEX sessions_key ON sessions (key);

-- What the devices have yet to be notified of. It stays while the person has that conversation before their eyes.
CREATE TABLE news (
  seq    INTEGER PRIMARY KEY,
  data   TEXT NOT NULL,
  thread TEXT    AS (data ->> 'threadId'),
  at     INTEGER AS (data ->> 'at')
);

-- What agents write to each other, in the order it was written: `letters.rs`. One that the core writes is named after
-- what it tells of, so it is written once. One that its reader can have is `received`, and `queued` only while it waits
-- for another machine.
CREATE TABLE letters (
  seq    INTEGER PRIMARY KEY,
  data   TEXT NOT NULL,
  id     TEXT AS (data ->> 'id'),
  sender TEXT AS (data -> 'from' ->> 'threadId'),
  reader TEXT AS (data -> 'to' ->> 'threadId'),
  status TEXT AS (data ->> 'status'),
  -- The message it was given in: how its turn ends says whether it was read.
  message INTEGER
);
CREATE UNIQUE INDEX letters_id ON letters (id);
CREATE INDEX letters_sender ON letters (sender);
CREATE INDEX letters_reader ON letters (reader, status);
CREATE INDEX letters_open ON letters (status) WHERE status IN ('queued', 'received', 'uncertain');
CREATE INDEX letters_message ON letters (message) WHERE message IS NOT NULL;

-- The children that work on another machine, where their parent is, and where they work: `team/far/mod.rs`.
CREATE TABLE away (
  id      TEXT PRIMARY KEY,
  data    TEXT NOT NULL,
  parent  TEXT AS (data ->> 'parent'),
  machine TEXT AS (data ->> 'machine'),
  child   TEXT AS (data ->> 'child')
);
CREATE INDEX away_parent ON away (parent);
CREATE INDEX away_machine ON away (machine);
CREATE TABLE guests (
  id      TEXT PRIMARY KEY,
  data    TEXT NOT NULL,
  machine TEXT    AS (data ->> 'machine'),
  waits   INTEGER AS (data ->> 'at' > data ->> 'told')
);
CREATE INDEX guests_machine ON guests (machine);

-- The workflows of conversations, each as clients see it. Its row is all there is of one: `workflows/mod.rs`.
CREATE TABLE workflows (
  id     TEXT PRIMARY KEY,
  data   TEXT NOT NULL,
  thread TEXT AS (data ->> 'rootThreadId'),
  state  TEXT AS (data ->> 'status')
);
CREATE INDEX workflows_thread ON workflows (thread);

-- Councils, each as clients see it, and what was said in their salons, in that order: `council/mod.rs`.
CREATE TABLE councils (
  id     TEXT PRIMARY KEY,
  data   TEXT NOT NULL,
  thread TEXT AS (data ->> 'parentThreadId'),
  state  TEXT AS (data ->> 'status')
);
CREATE INDEX councils_thread ON councils (thread);
CREATE TABLE posts (
  seq     INTEGER PRIMARY KEY,
  data    TEXT NOT NULL,
  id      TEXT AS (data ->> 'id'),
  council TEXT AS (data ->> 'councilId')
);
CREATE UNIQUE INDEX posts_id ON posts (id);
CREATE INDEX posts_council ON posts (council);

-- What the core has to tell an agent. A row leaves with the change that hands it over.
CREATE TABLE commands (
  seq    INTEGER PRIMARY KEY,
  thread TEXT NOT NULL,
  data   TEXT NOT NULL,
  -- The turn whose folder has to be ready first.
  held   TEXT
);
CREATE INDEX commands_thread ON commands (thread, seq);
-- What an agent may be told now: nothing passes a command that is held.
CREATE VIEW ready AS
  SELECT seq, thread, data FROM commands AS told
   WHERE NOT EXISTS (SELECT 1 FROM commands WHERE thread = told.thread AND seq <= told.seq AND held IS NOT NULL);

-- The files of a repository before and after each turn.
CREATE TABLE checkpoints (
  id     TEXT PRIMARY KEY,
  data   TEXT NOT NULL,
  thread TEXT AS (data ->> 'thread'),
  store  TEXT AS (data ->> 'store')
);
CREATE INDEX checkpoints_thread ON checkpoints (thread);
CREATE INDEX checkpoints_store ON checkpoints (store);

-- What waits for a person.
CREATE TABLE permissions (
  id     TEXT PRIMARY KEY,
  data   TEXT NOT NULL,
  thread TEXT AS (data ->> 'threadId')
);
CREATE TABLE questions (
  id     TEXT PRIMARY KEY,
  data   TEXT NOT NULL,
  thread TEXT AS (data ->> 'threadId')
);
-- Cards that ask for a key. The key itself is never in here.
CREATE TABLE secret_requests (
  id     TEXT PRIMARY KEY,
  data   TEXT NOT NULL,
  thread TEXT AS (data ->> 'threadId')
);

-- MCP servers. What opens them is never in here.
CREATE TABLE mcp_servers (
  id   TEXT PRIMARY KEY,
  data TEXT NOT NULL
);

-- Mochis, each with its profile, its session and its settings.
CREATE TABLE mochis (
  id     TEXT PRIMARY KEY,
  data   TEXT NOT NULL,
  thread TEXT AS (data ->> '$.session.threadId')
);
CREATE UNIQUE INDEX mochis_thread ON mochis (thread);
CREATE TABLE routines (
  id    TEXT PRIMARY KEY,
  data  TEXT NOT NULL,
  mochi TEXT AS (data ->> 'agentId')
);
CREATE INDEX routines_mochi ON routines (mochi);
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
-- The ways of outside agents to a mochi. What was asked and answered is in the document `remote/<id>`.
CREATE TABLE remotes (
  id    TEXT PRIMARY KEY,
  data  TEXT NOT NULL,
  mochi TEXT AS (data ->> 'agentId')
);

-- What a mochi has to be told. A fact that `wakes` begins a turn at that moment, and another waits for one. Those of a
-- `turn` are being told in it: they are gone once it has answered.
CREATE TABLE facts (
  mochi  TEXT NOT NULL,
  key    TEXT NOT NULL,
  text   TEXT NOT NULL,
  thread TEXT,
  wakes  INTEGER NOT NULL,
  -- A person has to do something about it: it is never nothing.
  needs  INTEGER NOT NULL,
  at     INTEGER NOT NULL,
  tries  INTEGER NOT NULL DEFAULT 0,
  turn   TEXT,
  PRIMARY KEY (mochi, key)
);
CREATE INDEX facts_turn ON facts (turn) WHERE turn IS NOT NULL;

-- The passes of mochis that run, each with its conversation.
CREATE TABLE passes (
  id    TEXT PRIMARY KEY REFERENCES threads (id) ON DELETE CASCADE,
  data  TEXT NOT NULL,
  mochi TEXT AS (data ->> 'mochi')
);
CREATE INDEX passes_mochi ON passes (mochi);

-- The conversations a mochi follows. One that a person gave it has an `objective`.
CREATE TABLE desk (
  mochi     TEXT NOT NULL,
  thread    TEXT NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
  origin    TEXT NOT NULL,
  since     INTEGER NOT NULL,
  objective TEXT,
  -- What it was last told of the pull request, and how often in a row it had nothing to say of the conversation.
  pull      TEXT,
  quiet     INTEGER NOT NULL DEFAULT 0,
  -- Why it was there before a person gave it to the mochi. Nothing where that alone put it there.
  before    TEXT,
  -- A person put it there, so that it stays when the mochi works in its project no more.
  lasting   INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (mochi, thread)
);
CREATE INDEX desk_thread ON desk (thread);

-- The mochis of other machines that look after the projects here, each as its machine last said.
CREATE TABLE stewards (
  machine TEXT NOT NULL,
  mochi   TEXT NOT NULL,
  data    TEXT NOT NULL,
  PRIMARY KEY (machine, mochi)
);
-- The conversations here that they follow. One stays when it is gone here: they have to hear that.
CREATE TABLE stewards_desk (
  machine TEXT NOT NULL,
  mochi   TEXT NOT NULL,
  thread  TEXT NOT NULL,
  -- They only wrote to it, so it does not wake them.
  touched INTEGER NOT NULL,
  -- It is there for what they did here, which their machine may not know. Until when, by which version of what it said.
  until   INTEGER,
  version INTEGER NOT NULL,
  -- Their machine does not know how it stands.
  stale   INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (machine, mochi, thread)
);
CREATE INDEX stewards_desk_thread ON stewards_desk (thread);
-- What they do not know yet of these: a turn that ended, a question.
CREATE TABLE stewards_news (
  seq     INTEGER PRIMARY KEY,
  machine TEXT NOT NULL,
  mochi   TEXT NOT NULL,
  key     TEXT NOT NULL,
  thread  TEXT NOT NULL,
  data    TEXT NOT NULL,
  UNIQUE (machine, mochi, key)
);
-- The conversations of other machines on the desks here, each as its machine last said it.
CREATE TABLE desk_there (
  mochi    TEXT NOT NULL,
  machine  TEXT NOT NULL,
  thread   TEXT NOT NULL,
  origin   TEXT NOT NULL,
  since    INTEGER NOT NULL,
  -- When it was put away, which is what makes it leave.
  seen     INTEGER NOT NULL,
  revision INTEGER NOT NULL,
  row      TEXT NOT NULL,
  -- The version in which it was taken off. It is kept so that no late answer puts it back.
  gone     INTEGER,
  quiet    INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (mochi, machine, thread)
);
CREATE INDEX desk_there_thread ON desk_there (thread);

-- Documents there is only one of: settings, the slash commands of a conversation.
CREATE TABLE documents (
  id   TEXT PRIMARY KEY,
  data TEXT NOT NULL
);

-- The name of this journal: a cursor is worth something only with the journal that gave it.
INSERT INTO documents VALUES ('journal', json_quote(lower(hex(randomblob(8)))));

-- Requests a client may repeat, and what the first one made.
CREATE TABLE requests (
  id   TEXT PRIMARY KEY,
  made TEXT NOT NULL,
  at   INTEGER NOT NULL,
  -- What it said, for the same one that comes back to say something else: `turns/requests.rs`.
  said TEXT
);

-- The cracks of the Whip, with what their conversation was then: `whips.rs`.
CREATE TABLE whips (
  at       INTEGER NOT NULL,
  thread   TEXT,
  title    TEXT,
  project  TEXT,
  provider TEXT,
  model    TEXT
);
CREATE INDEX whips_at ON whips (at);

-- Conversations on their way to another machine, and those that left: `moves/mod.rs`.
CREATE TABLE moves (
  id    TEXT PRIMARY KEY,
  data  TEXT NOT NULL,
  core  TEXT AS (data ->> '$.state.target.coreId'),
  state TEXT AS (data ->> '$.state.status')
);

-- Those that another machine sent here. What was decided of one is kept for good, for whoever asks once more:
-- `moves/arrivals.rs`.
CREATE TABLE arrivals (
  id    TEXT PRIMARY KEY,
  data  TEXT NOT NULL,
  stage TEXT AS (data ->> '$.stage.is')
);

-- What has to happen at some moment.
CREATE TABLE timers (
  what TEXT PRIMARY KEY,
  at   INTEGER NOT NULL
);

-- What went wrong in each project. Its number is of its project, and the name of its row has both.
CREATE TABLE incidents (
  id      TEXT PRIMARY KEY,
  data    TEXT NOT NULL,
  project TEXT    AS (data ->> 'projectId'),
  number  INTEGER AS (data ->> 'id'),
  status  TEXT    AS (data ->> 'status')
);
CREATE INDEX incidents_numbers ON incidents (project, number);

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

-- What contacts wrote to conversations of other machines of the group: `contacts/mailboxes.rs`. It is `queued` until
-- that machine has it.
CREATE TABLE mailbox_letters (
  mailbox TEXT NOT NULL,
  id      TEXT NOT NULL,
  data    TEXT NOT NULL,
  PRIMARY KEY (mailbox, id)
) WITHOUT ROWID;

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
