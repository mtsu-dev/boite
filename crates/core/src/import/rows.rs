//! The rows of the old journal, in the shape they have here.

pub const ACCOUNTS: &str = "
    SELECT json_object('id', id, 'providerId', provider_id, 'label', label, 'isolationDir', isolation_dir,
      'status', status, 'identity', identity, 'createdAt', created_at)
    FROM accounts ORDER BY rowid";

pub const PROJECTS: &str = "
    SELECT json_object('id', id, 'name', name, 'path', path, 'createdAt', created_at,
      'archived', json(iif(archived, 'true', 'null')),
      'worktreeDefault', json(CASE worktree_default WHEN 1 THEN 'true' WHEN 0 THEN 'false' END),
      'category', (SELECT value ->> ('$.placed.' || projects.id) FROM settings WHERE key = 'project-categories'))
    FROM projects WHERE removed_at IS NULL ORDER BY rowid";

pub const THREAD_IDS: &str = "
    SELECT threads.id FROM threads LEFT JOIN projects ON projects.id = project_id
    WHERE removed_at IS NULL AND threads.id NOT IN (SELECT thread_id FROM thread_deletions)
      AND team_id IS NULL AND NOT coalesce(incognito, 0)
      AND (agent_session_id IS NULL OR agent_session_id IN (
        SELECT sessions.id FROM agent_entities AS sessions JOIN agent_entities AS profiles
          ON profiles.kind = 'profile' AND profiles.id = sessions.data ->> 'agentId'
        WHERE sessions.kind = 'session' AND profiles.data ->> 'builtin' IS NULL))
    ORDER BY agent_session_id IS NULL, updated_at DESC";

/// The salon of a council is a child here, of the conversation that started it.
pub const THREAD: &str = "
    SELECT json_object('id', id, 'projectId', project_id, 'councilId', debate_id, 'parentThreadId',
      coalesce(parent_thread_id, (SELECT parent_thread_id FROM debates WHERE debates.id = debate_id)),
      'forkOrigin', json(fork_origin), 'title', title, 'titleSource', title_source,
      'agentSessionId', agent_session_id, 'providerId', provider_id,
      'accountId', account_id, 'model', model, 'effort', effort, 'speed', speed, 'permissionMode', permission_mode,
      'cwd', cwd, 'branch', branch, 'worktreeStart', json(worktree_start),
      'worktreeRemoved', json((SELECT value FROM settings WHERE key = 'worktree-removed:' || id)),
      'createdBy', json((SELECT value FROM settings WHERE key = 'created-by:' || id)),
      'folderGone', json((SELECT value FROM settings WHERE key = 'folder-gone:' || id)),
      'selectionVersion', selection_version, 'sessionId', session_id, 'sessionGeneration', session_generation,
      'sessionResumeAt', session_resume_at, 'status', iif(status = 'error', 'error', 'idle'),
      'context', json(context), 'contextMode', json(context_mode), 'unread', json(iif(unread, 'true', 'false')),
      'archived', json(iif(archived, 'true', 'false')), 'pinned', json(iif(pinned, 'true', 'false')),
      'doneAt', done_at, 'archivedAt', archived_at, 'createdAt', created_at, 'updatedAt', updated_at)
    FROM threads WHERE id = ?1";

/// Nothing goes on here by itself: what was waiting or under way there was stopped. A turn of a time that did not say
/// what it ran on has `?2`.
pub fn turns() -> String {
    let usage = used("execution ->> 'providerId'");
    format!(
        "SELECT json_object('id', id, 'threadId', thread_id,
           'status', iif(status IN ('queued', 'running'), 'stopped', status), 'queuedAt', queued_at,
           'startedAt', started_at, 'finishedAt', coalesce(finished_at, started_at, queued_at), 'usage', {usage},
           'error', error, 'execution', json(coalesce(execution, ?2)), 'checkpoint', json(checkpoint))
         FROM turns WHERE thread_id = ?1 ORDER BY rowid"
    )
}

/// What a turn of this provider used. Before `buckets`, Codex counted what its cache gave back twice, and Claude Code
/// did not say that it kept what it wrote for an hour.
pub fn used(provider: &str) -> String {
    format!(
        "CASE coalesce(usage ->> 'buckets', {provider})
           WHEN 'codex' THEN json_set(usage, '$.inputTokens', max(0,
             (usage ->> 'inputTokens') - (usage ->> 'cacheReadTokens') - (usage ->> 'cacheWriteTokens')))
           WHEN 'claude' THEN json_set(usage, '$.cacheWriteHourTokens', usage ->> 'cacheWriteTokens')
           ELSE json(usage) END"
    )
}

pub const MESSAGES: &str = "
    SELECT rowid, parts, json_object('id', id, 'threadId', thread_id, 'turnId', turn_id, 'role', role,
      'state', iif(state = 'streaming', 'complete', state), 'createdAt', created_at)
    FROM messages WHERE thread_id = ?1 ORDER BY rowid";
