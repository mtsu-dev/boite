import { archiveState } from '../merged-pr-archive-state.ts';
import { worktreeRemovalOf } from '../worktree-cleanup-state.ts';
import { folderGoneOf } from './folder-gone-state.ts';
import { backgroundWait, projectToolDiffs, pullRequestWatchWaits, threadActive, workingChildren } from '@boite/contracts';
import type { BackgroundTask, BackgroundWait, MessageId, MessagePart, MoveNotice, PluginActor, RpcParams, ThreadId, ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { notFound } from '../errors.ts';
import { runningWaited } from '../journal/turn-rows.ts';

/** The journalled tool call a client names by message and tool id, in a thread it can read. */
function journalledTool(core: Core, params: { threadId: ThreadId; messageId: MessageId; toolId: string }): Extract<MessagePart, { type: 'tool' }> {
  core.threads.require(params.threadId);
  // Only this tool's output is read, not every screenshot of its message.
  const found = core.journal.messagePart(params.messageId, part => part.type === 'tool' && part.toolId === params.toolId);
  if (!found || found.message.threadId !== params.threadId) throw notFound(`message ${params.messageId} is not a message of thread ${params.threadId}`, params);
  const part = found.part;
  if (!part || part.type !== 'tool') throw notFound(`tool ${params.toolId} is not a tool of message ${params.messageId}`, params);
  return part;
}

export function readToolOutput(core: Core, params: RpcParams<'messages.toolOutput'>): { output: string | null } {
  return { output: journalledTool(core, params).output };
}

/** The whole call, for a card whose page deferred its output, input or documents. */
export function readToolPart(core: Core, params: RpcParams<'messages.toolPart'>): { part: Extract<MessagePart, { type: 'tool' }> } {
  const part = journalledTool(core, params);
  return { part: params.diffsOnly === true ? projectToolDiffs(part) : part };
}

/** The whole text of a reasoning step a page sent as its preview (`compactThinking`). */
export function readThinking(core: Core, params: RpcParams<'messages.thinking'>): { text: string } {
  core.threads.require(params.threadId);
  const found = core.journal.messagePart(params.messageId, params.partIndex);
  if (!found || found.message.threadId !== params.threadId) throw notFound(`message ${params.messageId} is not a message of thread ${params.threadId}`, params);
  const part = found.part;
  if (!part || part.type !== 'thinking') throw notFound(`part ${params.partIndex} of message ${params.messageId} is not reasoning`, params);
  return { text: part.text };
}

// The thread row as every part of the store writes it: one event, the row, and the clients told.
// Its status has one writer, `threads/lifecycle.ts`.

export function saveThread(core: Core, thread: ThreadSummary, eventType: string): ThreadSummary {
  const next: ThreadSummary = { ...thread, updatedAt: Date.now() };
  core.journal.append({ type: eventType, threadId: next.id, version: 1, payload: next }, () => {
    core.journal.putThread(next);
  });
  const summary = withLoad(core, next);
  core.bus.emit('thread.updated', summary);
  return summary;
}

/** The journal setting naming the plugin that created a thread (`plugins/actor.ts`). */
export const CREATED_BY_PREFIX = 'created-by:';

/** The journal setting holding the note a thread's next message carries to its agent (`threads/move.ts`). */
export const MOVE_NOTE_PREFIX = 'move-note:';

/** The note waiting for a thread's next message, or null. */
export function pendingMoveNote(core: Core, threadId: ThreadId): MoveNotice | null {
  const value = core.journal.getSetting(`${MOVE_NOTE_PREFIX}${threadId}`) as MoveNotice | undefined;
  return value ?? null;
}

/** The row as a client sees it: the stored summary plus what only lives in memory. */
export function withLoad(core: Core, thread: ThreadSummary, options?: { delegationChanged: true }): ThreadSummary {
  const busy = thread.status === 'running' || thread.status === 'waiting';
  const archiveReason = thread.archived ? archiveState(core.journal, thread.id).reason : undefined;
  // Archive summaries are built before commit; what an archive puts away on
  // commit (`putAway`: background work, held answers, open cards) stays in memory
  // until then so a rollback keeps it, but a row put away has none. A merged PR's
  // Done only hides the row: its prompt still finishes and shows what it runs.
  const putAway = thread.archived && archiveReason?.type !== 'pr-merged';
  const tasks = putAway ? [] : core.threads?.agentState.background.get(thread.id) ?? [];
  const watches = core.pullRequestWatches?.of(thread.id) ?? [];
  const remoteParent = core.delegation?.remote.parentOf(thread.id) !== undefined;
  const wait = thread.parentThreadId || remoteParent ? backgroundWaitOf(core, thread, tasks) : null;
  const remoteSubagents = core.delegation?.remote.has(thread.id)
    ? thread.archived ? null : workingChildren(core.delegation.remote.members(thread.id).map(agent => agent.thread)).get(thread.id) ?? null
    : undefined;
  return {
    ...thread,
    archiveReason,
    createdBy: (core.journal.getSetting(`${CREATED_BY_PREFIX}${thread.id}`) as PluginActor | undefined) ?? undefined,
    // Null, not absent, once the notice goes: a client patching its row keeps a field the update omits.
    worktreeRemoved: thread.branch === null ? null : worktreeRemovalOf(core.journal, thread) ?? null,
    folderGone: folderGoneOf(core.journal, thread),
    load: core.procs.loadOf(thread.id),
    runningSince: busy ? core.journal.runningSince(thread.id) : null,
    // A watch still waiting on checks carries the request on, like a monitor.
    requestSince: busy || tasks.length > 0 || watches.some(pullRequestWatchWaits) ? core.journal.requestSince(thread.id) : null,
    waited: busy ? runningWaited(core.journal.db, thread.id) : null,
    progress: busy ? core.threads?.progress?.get(thread.id) ?? null : null,
    backgroundWork: tasks.length === 0 ? null : { kinds: tasks.map(task => task.kind), since: Math.min(...tasks.map(task => task.startedAt)) },
    backgroundWait: wait,
    // Null, not absent, once cleared, as above.
    agentDoneAt: thread.archived ? null : thread.agentDoneAt ?? null,
    ...(wait?.state === 'interrupted' ? { interruptionReadAt: thread.interruptionReadAt ?? null } : {}),
    // An archived row, put away or done, has no move to apply.
    pendingMove: thread.archived ? null : core.threads?.moves?.pendingOf(thread.id) ?? null,
    machineMove: core.threads?.machineMoves?.state(thread.id) ?? null,
    moveNote: thread.agentSessionId ? null : pendingMoveNote(core, thread.id),
    pendingAnswers: putAway ? [] : [...(core.threads?.deferred?.deferredAnswers.get(thread.id) ?? [])],
    openQuestions: putAway ? 0 : core.threads?.cards?.openAsyncCount(thread.id) ?? 0,
    subagentQuestions: putAway ? [] : core.delegation?.questions(thread.id) ?? [],
    // The last remote child can disappear before the change is published.
    remoteSubagents: remoteSubagents === undefined && options?.delegationChanged ? null : remoteSubagents,
    retry: core.threads?.runner?.retryOf(thread.id) ?? core.threads?.resumes?.retryOf(thread.id) ?? null,
    recovery: core.threads?.resumes?.recoveryOf(thread) ?? null,
    activityControls: thread.archived ? null : core.activity?.controls(thread.id) ?? null,
    pullRequestWatches: watches,
    wake: core.wakes?.of(thread.id) ?? null,
    // Null, not absent, once it comes back, as above.
    snoozedUntil: thread.archived ? null : core.snoozes?.of(thread.id) ?? null,
  };
}

/** The thread's delegated agents with a turn still under way, or at rest waiting on their own background work. */
export function activeChildren(core: Core, threadId: ThreadId): number {
  const rows = core.journal.db
    .query('SELECT id, status FROM threads WHERE parent_thread_id = ?')
    .all(threadId) as { id: string; status: string }[];
  return rows.filter(row => {
    // A persistent agent's memory pass is Boite's own housekeeping: the answer it follows is already the news.
    // A routine's pass run apart is the mochi's routine, not work its conversation waits on.
    if (core.workforce?.memory.owns(row.id) || core.workforce?.apart.owns(row.id)) return false;
    if (row.status === 'queued' || row.status === 'running' || row.status === 'waiting') return true;
    return waitsOnBackground(core, row.id);
  }).length;
}

/** Whether the thread's own background work still runs, or just ended with its wake on the way. */
function waitsOnBackground(core: Core, threadId: ThreadId): boolean {
  const live = core.threads.agentState.background.get(threadId) ?? [];
  if (live.length > 0) return true;
  const thread = core.journal.getThread(threadId);
  return thread !== null && backgroundWaitOf(core, thread, live)?.state === 'waiting';
}

/**
 * Whether nothing of the thread's last request still goes on: no turn under way,
 * no background work, no pull request whose checks it waits on, no delegated
 * agent at work here or on another machine, no workflow running. Another agent's
 * message that finds it so starts a request of its own (`opensRequest`).
 */
export function threadAtRest(core: Core, thread: ThreadSummary): boolean {
  return !threadActive(thread.status)
    && !waitsOnBackground(core, thread.id)
    && !core.pullRequestWatches.of(thread.id).some(pullRequestWatchWaits)
    && activeChildren(core, thread.id) === 0
    && !core.delegation.remote.busy(thread.id)
    && !core.workflows.active(thread.id);
}

/**
 * A delegated agent at rest that its own background work will wake, or that
 * this work left behind (`backgroundWait`). Two indexed reads per idle child.
 */
export function backgroundWaitOf(core: Core, thread: ThreadSummary, live: BackgroundTask[]): BackgroundWait | null {
  if (thread.status === 'queued' || !core.threads) return null;
  const row = core.journal.db.query("SELECT id FROM turns WHERE thread_id = ? AND COALESCE(json_extract(execution, '$.operation'), '') NOT IN ('compact', 'keepalive') ORDER BY rowid DESC LIMIT 1").get(thread.id) as { id: string } | null;
  const lastTurn = row ? core.journal.getTurn(row.id) : null;
  if (lastTurn?.status !== 'done' || lastTurn.finishedAt === null) return null;
  const history = live.length > 0 ? [] : core.threads.agentState.backgroundHistory.afterCheckpoint(thread.id, lastTurn);
  // The last turn is the truth: `turn.finished` is heard before the row's status turns idle.
  return backgroundWait({ status: 'idle', lastTurn, live, history, now: Date.now() });
}
