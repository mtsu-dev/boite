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
-- What an outside agent sent goes by another name: this one is for the news of the machines of the group.
UPDATE facts SET key = 'outside:' || substr(key, 8) WHERE substr(key, 1, 7) = 'remote:';
