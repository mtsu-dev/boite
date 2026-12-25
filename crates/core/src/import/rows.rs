//! The rows of the old journal, in the shape they have here.

use super::Mode;

pub const ACCOUNTS: &str = "
    SELECT json_object('id', id, 'providerId', provider_id, 'label', label, 'isolationDir', isolation_dir,
      'status', status, 'identity', identity, 'createdAt', created_at)
    FROM accounts ORDER BY rowid";

/// The groups that a person put their projects in, in their order.
pub const CATEGORIES: &str = "SELECT one.value FROM settings, json_each(settings.value, '$.categories') AS one
    WHERE settings.key = 'project-categories'";

macro_rules! projects {
    ($start:literal, $end:literal) => {
        concat!(
            "SELECT ",
            $start,
            "json_object('id', id, 'name', name, 'path', path, 'createdAt', created_at,
              'archived', json(iif(archived, 'true', 'null')),
              'worktreeDefault', json(CASE worktree_default WHEN 1 THEN 'true' WHEN 0 THEN 'false' END),
              'autoRemoveWorktrees',
                json((SELECT value FROM settings WHERE key = 'project-auto-remove-worktrees:' || projects.id)),
              'autoArchiveMergedPr',
                json((SELECT value FROM settings WHERE key = 'project-auto-archive-merged-pr:' || projects.id)),
              'category', (SELECT value ->> ('$.placed.' || projects.id) FROM settings
                WHERE key = 'project-categories'))",
            $end,
            " ORDER BY rowid"
        )
    };
}

pub const PROJECTS: &str = projects!("", " FROM projects WHERE removed_at IS NULL");

pub const GONE: &str = projects!(
    "json_array(",
    ", removed_at, json((SELECT json_group_array(threads.id) FROM threads WHERE project_id = projects.id
        AND (NOT threads.archived OR threads.id IN (SELECT one.value FROM settings, json_each(settings.value) AS one
          WHERE settings.key = 'removed-project-open:' || projects.id))
        AND threads.id NOT IN (SELECT thread_id FROM thread_deletions))))
      FROM projects WHERE removed_at IS NOT NULL"
);

/// Why one stays that nobody is to know of: not even what it used is told.
pub const PRIVATE: &str = "what is incognito ends with its Boite";

/// Every conversation of that journal, and why it stays there if it does, in the order in which they are likely to be
/// wanted. What was put away for good stays on a trial.
pub fn threads(mode: Mode) -> String {
    let (is_away, is_trial) = (
        "(removed_at IS NOT NULL OR threads.id IN (SELECT thread_id FROM thread_deletions))",
        if mode == Mode::Trial { "1" } else { "0" },
    );
    let stays = if mode == Mode::Next { "0" } else { is_away };
    format!(
        "SELECT threads.id AS id, CASE
           WHEN coalesce(incognito, 0) OR parent_thread_id IN (SELECT id FROM threads WHERE incognito = 1)
             THEN '{PRIVATE}'
           WHEN team_id IS NOT NULL THEN 'the teams of mochis ended long ago, and no Boite shows what they said since'
           WHEN project_id IS NOT NULL AND projects.id IS NULL THEN 'that journal does not say what their project was'
           WHEN {stays} THEN 'they were put away there, and that Boite still has them'
           WHEN {is_trial} AND agent_session_id IN (
               SELECT sessions.id FROM agent_entities AS sessions JOIN agent_entities AS profiles
                 ON profiles.kind = 'profile' AND profiles.id = sessions.data ->> 'agentId'
               WHERE sessions.kind = 'session' AND profiles.data ->> 'builtin' IS NOT NULL)
             THEN 'the contacts stay with that Boite, and so does the mochi that speaks with them'
           END AS why
         FROM threads LEFT JOIN projects ON projects.id = project_id
         ORDER BY {is_away}, agent_session_id IS NULL, updated_at DESC"
    )
}

/// Those in the trash there, each with the one it was deleted with.
pub const TRASH: &str = "SELECT json_array(thread_id, root_id, deleted_at, json(iif(archived, 'true', 'false')))
    FROM thread_deletions";

/// The turns that it stopped itself as it left for the next one, unless one that is no older than `?1` took them up
/// already. A subagent is named apart, and goes on if nothing else happened to it and its team may work.
pub const CUT: &str = "
    SELECT json_array(cut.thread, turns.id, cut.was, turns.finished_at) FROM (
        SELECT one.value ->> 'threadId' AS thread, one.value ->> 'turnId' AS turn, one.value ->> 'was' AS was
        FROM settings, json_each(settings.value, '$.turns') AS one
        WHERE settings.key = 'restart-handoff' AND settings.value ->> 'at' > ?1
          AND one.value ->> 'admittedTurnId' IS NULL AND one.value ->> 'composerOnly' IS NULL
          AND one.value ->> 'queuedInput' IS NULL
      UNION SELECT child.id, one.value ->> 'turnId', 'running'
        FROM settings, json_each(settings.value) AS one JOIN threads AS child ON child.id = one.value ->> 'childId'
        LEFT JOIN threads AS root ON root.id = child.parent_thread_id
        LEFT JOIN settings AS config ON config.key = 'delegation:' || root.id
        WHERE settings.key = 'delegation-restart-cut' AND NOT child.archived
          AND (child.parent_thread_id IS NULL OR NOT root.archived
            AND coalesce(config.value ->> 'enabled', 1) AND NOT coalesce(config.value ->> 'paused', 0))
          AND one.value ->> 'turnId' = (SELECT id FROM turns WHERE thread_id = child.id ORDER BY rowid DESC LIMIT 1)
          AND (SELECT status FROM turns WHERE id = one.value ->> 'turnId') = 'stopped'
    ) AS cut JOIN turns ON turns.id = cut.turn
    WHERE NOT stop_requested AND json_type(execution, '$.queuedInputSession') IS NULL
      AND NOT coalesce(execution ->> 'queuedInputInterrupted', 0)";

/// The conversations with something under way, which go on as soon as they are here. A mochi may begin a turn any time.
pub const UNDER_WAY: &str = "
    SELECT json_quote(thread_id) FROM turns WHERE status IN ('queued', 'running')
    UNION SELECT json_quote(one.value ->> 'threadId') FROM settings, json_each(settings.value, '$.turns') AS one
      WHERE settings.key = 'restart-handoff'
    UNION SELECT json_quote(one.value ->> 'childId') FROM settings, json_each(settings.value) AS one
      WHERE settings.key = 'delegation-restart-cut'
    UNION SELECT json_quote(id) FROM threads WHERE agent_session_id IS NOT NULL
    UNION SELECT json_quote(substr(key, 10)) FROM settings
      WHERE key GLOB 'activity:thr*' AND value LIKE '%\"active\"%'
    UNION SELECT json_quote(one.key) FROM settings, json_each(settings.value) AS one
      WHERE settings.key IN ('resumes', 'scheduled-wakes', 'thread-snoozes')
    UNION SELECT json_quote(substr(key, 12)) FROM settings WHERE key GLOB 'pr-watches:*'
    UNION SELECT json_quote(id) FROM composer_records
      WHERE section = 'inputs' AND json_array_length(value, '$.input.queued') > 0
    UNION SELECT json_quote(root_id) FROM workflow_runs WHERE status = 'running'
    UNION SELECT json_quote(parent_thread_id) FROM debates WHERE data ->> 'status' = 'running'
    UNION SELECT json_quote(recipient_id) FROM delegation_messages WHERE status IN ('queued', 'received')
    UNION SELECT json_quote(thread_id) FROM coordination_letters WHERE direction = 'in' AND status = 'received'";

/// Who works for a conversation whose workflow or council is under way: it looks at them when it goes on.
pub const HELPERS: &str = "
    SELECT json_quote(id) FROM threads WHERE parent_thread_id = ?1 AND EXISTS (
      SELECT 1 FROM workflow_runs WHERE root_id = ?1 AND status = 'running'
      UNION ALL SELECT 1 FROM debates WHERE parent_thread_id = ?1 AND data ->> 'status' = 'running')";

/// Who ever worked for a conversation.
pub const CHILDREN: &str = "SELECT json_quote(id) FROM threads WHERE parent_thread_id = ?1";

/// The conversations that are a pass of a mochi: over its notes, for a routine or to sort a mail.
pub const PASSES: &str = "
    SELECT json_quote(substr(key, 18)) FROM settings WHERE key GLOB 'agents:apart-run:*'
    UNION SELECT json_quote(substr(key, 17)) FROM settings WHERE key GLOB 'agents:tidy-run:*'
    UNION SELECT json_quote(substr(key, 15)) FROM settings WHERE key GLOB 'agents:keeper:*'
    UNION SELECT json_quote(thread_id) FROM delegated_agents WHERE profile_id = 'mail-sort'";

/// The salon of a council is a child here, of the conversation that started it, which may be a mochi's. A model of Claude
/// once had the name of its provider in front, which nobody lists any more.
pub const THREAD: &str = "
    SELECT json_object('id', id, 'projectId', project_id, 'councilId', debate_id, 'parentThreadId',
      coalesce(parent_thread_id, (SELECT parent_thread_id FROM debates WHERE debates.id = debate_id)),
      'parentIsBot', json(iif(EXISTS (SELECT 1 FROM threads AS parent
        WHERE parent.id = coalesce(threads.parent_thread_id,
          (SELECT parent_thread_id FROM debates WHERE debates.id = threads.debate_id))
        AND parent.agent_session_id IS NOT NULL), 'true', 'false')),
      'forkOrigin', json(fork_origin), 'title', title, 'titleSource', title_source, 'titleState', json(title_state),
      'agentSessionId', agent_session_id, 'providerId', provider_id,
      'accountId', account_id,
      'model', iif(provider_id = 'claude' AND model GLOB 'claude/claude-*', substr(model, 8), model),
      'effort', effort, 'speed', speed, 'permissionMode', permission_mode,
      'cwd', cwd, 'branch', branch, 'worktreeStart', json(worktree_start),
      'worktreeRemoved', json((SELECT value FROM settings WHERE key = 'worktree-removed:' || id)),
      'createdBy', json((SELECT value FROM settings WHERE key = 'created-by:' || id)),
      'folderGone', json((SELECT value FROM settings WHERE key = 'folder-gone:' || id)),
      'selectionVersion', selection_version, 'sessionId', session_id, 'sessionGeneration', session_generation,
      'sessionResumeAt', session_resume_at, 'status', iif(status = 'error', 'error', 'idle'),
      'context', json(context), 'contextMode', json(context_mode), 'promptCache', json(prompt_cache),
      'unread', json(iif(unread, 'true', 'false')), 'firstUnreadMessageId', iif(unread, first_unread_message_id, NULL),
      'interruptionReadAt', interruption_read_at,
      'archived', json(iif(archived, 'true', 'false')), 'pinned', json(iif(pinned, 'true', 'false')),
      'doneAt', done_at, 'agentDoneAt', agent_done_at, 'archivedAt', archived_at, 'createdAt', created_at, 'updatedAt', updated_at)
    FROM threads WHERE id = ?1";

/// The turns of a conversation. Unless it `goes_on` here, what was waiting or under way there was stopped. One of a time
/// that did not say what it ran on has `?2`.
pub fn turns(goes_on: bool) -> String {
    let usage = used("execution ->> 'providerId'");
    let is_over = if goes_on { "stop_requested" } else { "1" };
    format!(
        "SELECT json_object('id', id, 'threadId', thread_id, 'status', iif(is_cut, 'stopped', status),
           'queuedAt', queued_at, 'startedAt', started_at, 'finishedAt',
           iif(status IN ('queued', 'running') AND NOT is_cut, NULL, coalesce(finished_at, started_at, queued_at)),
           'usage', {usage}, 'error', error, 'execution', json(coalesce(execution, ?2)),
           'checkpoint', json(checkpoint), 'queueHold', json(queue_hold), 'switched', json(switched),
           'quiet', json(iif(quiet, 'true', 'null')), 'waited', waited)
         FROM (SELECT rowid AS place, *, status IN ('queued', 'running') AND {is_over} AS is_cut FROM turns)
         WHERE thread_id = ?1 ORDER BY place"
    )
}

/// Since when a turn stands on a person: that Boite had no time to close it.
pub const WAITS: &str = "SELECT json_quote(waiting_since) FROM turns WHERE id = ?1 AND waiting_since IS NOT NULL";

/// When the person last said something. An index of the old journal has it.
pub const LAST_SAID: &str = "SELECT max(created_at) FROM messages WHERE thread_id = ?1 AND role = 'user'";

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

/// Where the messages of a conversation are, or those since `?2`. Each is read by itself: one that is damaged takes no
/// other with it.
pub const PLACES: &str =
    "SELECT rowid FROM messages WHERE thread_id = ?1 AND (?2 IS NULL OR created_at > ?2) ORDER BY rowid";

pub const MESSAGE: &str = "
    SELECT rowid, parts, json_object('id', id, 'threadId', thread_id, 'turnId', turn_id, 'role', role,
      'state', iif(state = 'streaming', 'complete', state), 'createdAt', created_at), state = 'streaming'
    FROM messages WHERE rowid = ?1";

/// What an agent was still saying is newer here than in its message.
pub const STREAMING: &str = "SELECT part_index, json FROM streaming_parts WHERE message_id = ?1 ORDER BY part_index";
