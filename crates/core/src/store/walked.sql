-- What `walks.rs` found to be read from end to end: the conversations of a project that leaves the list or comes back,
-- those that a deleted one had started, who else is on a branch or in a folder, who has the session of an agent, and
-- what is old enough to be forgotten.
CREATE INDEX shelved_project ON shelved (project, id);
CREATE INDEX shelved_parent ON shelved (data ->> 'parentThreadId') WHERE root IS NULL;
CREATE INDEX trash_project ON trash (data ->> 'projectId');
CREATE INDEX trash_parent ON trash (data ->> 'parentThreadId');
CREATE INDEX threads_branch ON threads (project, data ->> 'branch', id) WHERE parent IS NULL AND NOT archived;
CREATE INDEX threads_folder ON threads (data ->> 'cwd', archived, updated, id);
CREATE INDEX threads_session ON threads (data ->> 'sessionId', id);
CREATE INDEX trash_folder ON trash (data ->> 'cwd');
CREATE INDEX trash_session ON trash (data ->> 'sessionId', id);
CREATE INDEX letters_old ON letters (data ->> 'createdAt', data ->> 'expiresAt');
CREATE INDEX requests_at ON requests (at);
CREATE INDEX incidents_open ON incidents (status) WHERE status <> 'resolved';
