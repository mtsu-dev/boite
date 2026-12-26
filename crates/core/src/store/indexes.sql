-- What was put away long ago is found by when that was, what was deleted together by what took it along, and what is
-- remembered of a conversation by its id: what follows the last slash of `<name>/<id>`. The first has all that `usage.rs`
-- asks of a deleted one.
CREATE INDEX trash_at ON trash (at, id, data ->> 'projectId', data ->> 'incognitoParent');
CREATE INDEX trash_root ON trash (root);
CREATE INDEX documents_of ON documents (replace(id, rtrim(id, replace(id, '/', '')), ''));

-- What finds, counts and sorts the conversations of a project, so that only those that are shown are opened: `beside` is
-- one that an agent started next to another, `moved` when somebody last wrote in it, `private` one that nobody else sees.
ALTER TABLE threads ADD COLUMN beside INTEGER AS (parent IS NOT NULL AND NOT coalesce(data ->> 'parentIsBot', 0));
ALTER TABLE threads ADD COLUMN moved INTEGER AS (coalesce(data ->> 'lastUserMessageAt', data ->> 'createdAt'));
ALTER TABLE threads ADD COLUMN private INTEGER AS (coalesce(data ->> 'incognito' OR data ->> 'incognitoParent', 0));
DROP INDEX threads_archived;
CREATE INDEX threads_placed ON threads (project, archived, beside, parent, done, moved, updated, private, id);

-- The turns that a conversation did only because its subagents were through, for `team/view.rs`: a few of all it had.
CREATE INDEX turns_delegated ON turns (thread) WHERE data -> 'execution' ->> 'operation' = 'delegation';
-- And those that an agent had received when it was stopped for the next prompt, for whoever takes over from it.
CREATE INDEX turns_received ON turns (thread, queued) WHERE data ->> '$.execution.queuedInputSession' IS NOT NULL;
-- What each turn cost in an agent's own conversation, for the next agent that goes on with it.
CREATE INDEX turns_charged ON turns (thread, data ->> '$.execution.sessionGeneration', cost) WHERE cost IS NOT NULL;

-- What is being written in a conversation: nearly always nothing, of thousands of messages.
CREATE INDEX messages_open ON messages (thread) WHERE data ->> 'state' = 'streaming';

-- The conversations that the core goes on with by itself: those that leave when it does, that go to another machine, that
-- have yet to be named, whose goal or loop goes on, or that wait for a limit to end. Each question has one of these
-- conditions, word for word.
CREATE INDEX threads_unsettled ON threads (id) WHERE data ->> 'incognito' OR data ->> 'pendingMove' IS NOT NULL
  OR data ->> '$.titleState.needsRefinement' OR instr(data ->> 'activityControls', '"active"')
  OR data ->> '$.retry.kind' = 'usage-limit';
