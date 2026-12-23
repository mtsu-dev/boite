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
