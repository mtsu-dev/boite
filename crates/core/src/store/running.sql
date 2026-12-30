-- The workflows that a core goes on with as it starts. Each has all that its steps said, and nearly all are over.
CREATE INDEX workflows_running ON workflows (id) WHERE state = 'running';
