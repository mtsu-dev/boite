import { delegationNeeds, pullRequestWatchWaits, threadBusy, type AgentLetter, type DelegatedAgent, type ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { VISIBLE_THREAD_ROWS } from '../journal/thread-rows.ts';
import { withLoad } from '../threads/records.ts';
import { pendingChildFollowUp, taskTurn } from './completion.ts';
import { restartCuts } from './restart-cut.ts';
import type { ChildState, RemoteChild } from './remote-wire.ts';
import { turnResult } from './results.ts';

/** Load and the derived live fields arrive in thread.updated without changing team history. */
export function teamState(thread: ThreadSummary): string {
  const { load, progress, runningSince, requestSince, waited, backgroundWork, backgroundWait, pendingMove, machineMove, moveNote, pendingAnswers, openQuestions, subagentQuestions, remoteSubagents, retry, recovery, pullRequestWatches, wake, ...stored } = thread;
  // A remote parent needs to hear when a wait starts or ends, not each check's timestamp.
  const watching = pullRequestWatches?.some(pullRequestWatchWaits) ?? false;
  // A field null on one row and absent on another (a stored row beside a summary) says the same.
  return JSON.stringify(Object.fromEntries(Object.entries({ ...stored, watching }).filter(([, value]) => value != null).sort(([left], [right]) => left.localeCompare(right))));
}

/** The status of a child here, also reported to a parent on another machine. */
export function childSnapshot(core: Core, threadId: string, results = true): Omit<ChildState, 'project'> {
  const thread = withLoad(core, core.threads.require(threadId));
  const lastTurn = taskTurn(core, threadId);
  const needsInput = delegationNeeds(core.threads.listQuestions(threadId), core.threads.listPermissions(threadId));
  const worktree = core.delegation.worktrees.get(threadId);
  const waiting = !thread.archived && lastTurn !== null && pendingChildFollowUp(core, lastTurn);
  return { thread, lastTurn, result: waiting || !results ? null : turnResult(core, lastTurn), ...(waiting ? { restarting: true as const } : {}),
    ...(needsInput.length ? { needsInput } : {}), ...(worktree ? { worktree } : {}) };
}

/** `results: false` leaves the answer out, for a reader that only asks where the child stands. */
export function localMember(core: Core, row: { thread_id: string; profile_id: string; task: string }, results = true): DelegatedAgent {
  const { thread, lastTurn, result, needsInput, worktree, restarting } = childSnapshot(core, row.thread_id, results);
  const terminal = lastTurn !== null && !['queued', 'running'].includes(lastTurn.status) && !restarting;
  const wait = thread.backgroundWait?.state;
  return { thread, profileId: row.profile_id, task: row.task, lastTurn, result,
    ...(terminal && wait !== 'waiting' ? { resultRef: { agentId: row.thread_id, turnId: lastTurn.id }, settlement: wait === 'interrupted' ? 'settled' as const : 'result_available' as const } : lastTurn === null ? { settlement: 'settled' as const } : {}),
    ...(needsInput ? { needsInput } : {}), ...(worktree ? { worktree } : {}) };
}

export function remoteMember(rootId: string, record: RemoteChild): DelegatedAgent {
  const state = record.state!, childId = record.childId!;
  const lastTurn = state.lastTurn;
  const terminal = lastTurn !== null && !['queued', 'running'].includes(lastTurn.status) && !state.restarting;
  const wait = state.thread.backgroundWait?.state;
  // An older member's last turn or a pending remote archive can leave a stale watch.
  const pullRequestWatches = state.reportsWatchChanges && !record.retired ? state.thread.pullRequestWatches : [];
  return {
    thread: { ...state.thread, parentThreadId: rootId, pullRequestWatches }, profileId: record.profileId, task: record.task, lastTurn, result: state.result,
    ...(terminal && wait !== 'waiting' ? { resultRef: { agentId: childId, turnId: lastTurn.id }, settlement: wait === 'interrupted' ? 'settled' as const : 'result_available' as const } : lastTurn === null ? { settlement: 'settled' as const } : {}),
    ...(state.needsInput?.length ? { needsInput: state.needsInput } : {}), ...(state.worktree ? { worktree: state.worktree } : {}),
    machine: { coreId: record.coreId, name: record.machine },
  };
}

/** An unanswered start may already be working. A restart cut is still at work too. */
export function remoteChildBusy(record: RemoteChild): boolean {
  const state = record.state;
  if (record.childId === null || !state) return !record.stopping;
  return state.restarting === true || (state.lastTurn !== null && ['queued', 'running'].includes(state.lastTurn.status))
    || ['queued', 'running', 'waiting'].includes(state.thread.status) || state.thread.backgroundWait?.state === 'waiting';
}

type ChildQuestions = Map<string, { threadId: string; title: string }[]>;
const questionBatches = new WeakMap<Core, ChildQuestions>();

/** Share one question lookup only while building a synchronous page of summaries. */
export function withChildQuestions<T>(core: Core, read: () => T): T {
  if (questionBatches.has(core)) return read();
  questionBatches.set(core, localChildQuestionsByParent(core));
  try { return read(); }
  finally { questionBatches.delete(core); }
}

function localChildQuestionsByParent(core: Core): ChildQuestions {
  const ids = [...new Set(core.threads.listQuestions().map(question => question.threadId))];
  const byParent: ChildQuestions = new Map();
  if (!ids.length) return byParent;
  // Keep the order of the first unanswered question in each conversation.
  const rows = core.journal.db.query(
    `SELECT child.id, child.parent_thread_id, child.title FROM json_each(?) AS question
      JOIN (SELECT id, parent_thread_id, title ${VISIBLE_THREAD_ROWS}
            AND archived = 0 AND parent_thread_id IS NOT NULL) AS child ON child.id = question.value
      ORDER BY question.key`,
  ).all(JSON.stringify(ids)) as { id: string; parent_thread_id: string; title: string }[];
  for (const row of rows) {
    const list = byParent.get(row.parent_thread_id);
    if (list) list.push({ threadId: row.id, title: row.title });
    else byParent.set(row.parent_thread_id, [{ threadId: row.id, title: row.title }]);
  }
  return byParent;
}

/** Questions in a child's own conversation that its parent needs to see. */
export function childQuestions(core: Core, rootId: string): NonNullable<ThreadSummary['subagentQuestions']> {
  const local = (questionBatches.get(core) ?? localChildQuestionsByParent(core)).get(rootId) ?? [];
  const remote = core.delegation.remote.members(rootId, true).filter(agent => !agent.thread.archived && agent.needsInput?.some(input => input.kind === 'question'))
    .map(agent => ({ threadId: agent.thread.id, title: agent.thread.title, machine: agent.machine! }));
  return [...local, ...remote];
}

/** Expire mail about questions the member has already closed. */
export function closeRemoteQuestions(core: Core, sender: string, state: ChildState, update: (letter: AgentLetter, status: 'expired', error: string) => void): void {
  const open = new Set((state.needsInput ?? []).map(need => need.id));
  const rows = core.journal.db.query("SELECT data, request_id FROM delegation_messages WHERE sender_id = ? AND request_id GLOB 'question:*' AND status = 'received'").all(sender) as { data: string; request_id: string }[];
  for (const row of rows) {
    if (!open.has(row.request_id.slice('question:'.length))) update(JSON.parse(row.data) as AgentLetter, 'expired', 'The question closed before it was delivered');
  }
}

/** An unfinished turn or a child between turns with work still pending. */
export function childBusy(core: Core, thread: ThreadSummary): boolean {
  if (threadBusy(thread) || (core.threads.agentState.background.get(thread.id)?.length ?? 0) > 0) return true;
  if (thread.archived || (!core.threads.resumes.planned(thread.id) && !core.composer.hasQueuedInput(thread.id) && !core.activity.composerFollowUp(thread.id)
    && !restartCuts(core).some(cut => cut.childId === thread.id))) return false;
  const last = taskTurn(core, thread.id);
  return last !== null && pendingChildFollowUp(core, last);
}
