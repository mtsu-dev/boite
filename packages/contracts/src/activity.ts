import type { ThreadId } from './ids';
import { pullRequestWatchWaits } from './pull-requests';
import { threadBusy } from './questions';
import { threadSnoozed } from './thread-snooze';
import type { ThreadSummary } from './threads';

/*
 * Activity's derivation, shared by the app (lib/activity-feed.ts, the rail,
 * every badge) and the core's `boite state inbox`, so the two cannot list
 * different threads: a thread's state, the status order and which threads
 * Activity lists.
 */

/**
 * What a thread row says in place of its time: the agent works, needs the
 * user, failed, finished something not read yet, waits for a slot, ended its
 * turn waiting on the agents it delegated to, or ended it with work still
 * running in the background (a monitor, a shell), or watching a pull request
 * not merged yet. A delegated agent whose
 * background work ended without waking it is `interrupted`. Null for a thread
 * at rest the user has seen, which shows when it was last used.
 */
export type ThreadState = 'working' | 'waiting' | 'error' | 'interrupted' | 'done' | 'queued' | 'delegating' | 'monitoring' | 'background' | 'watching';

export type ThreadStateFields = Pick<ThreadSummary, 'status' | 'unread' | 'backgroundWork' | 'openQuestions'> & Partial<Pick<ThreadSummary, 'backgroundWait' | 'pullRequestWatches'>>;

/**
 * The thread waits on the user: a card that stopped its turn, or a question
 * the agent asked without stopping (`boite ask`), which leaves the status at
 * `running` or `idle`.
 */
export function needsUser(thread: Pick<ThreadSummary, 'status' | 'openQuestions'>): boolean {
  return thread.status === 'waiting' || (thread.openQuestions ?? 0) > 0;
}

/** What a parent's delegated agents add to its state: how many are at work, and how many wait on the user. */
export type Delegated = number | Pick<WorkingChildren, 'count' | 'asking' | 'watching'> | null;

/**
 * `delegated`: how many of the thread's delegated agents still have a turn
 * under way, or that count with how many of them ask the user. A sub-agent's
 * question is the user's turn on its parent too, which the sidebar shows when
 * the child has no row of its own; only the parent's own failure outranks it.
 */
export function threadState(thread: ThreadStateFields, delegated: Delegated = 0): ThreadState | null {
  const working = typeof delegated === 'number' ? delegated : delegated?.count ?? 0;
  const asking = typeof delegated === 'number' ? 0 : delegated?.asking ?? 0;
  if (needsUser(thread)) return 'waiting';
  if (asking > 0 && thread.status !== 'error') return 'waiting';
  switch (thread.status) {
    case 'running':
      return 'working';
    case 'waiting':
      return 'waiting';
    case 'error':
      return 'error';
    case 'queued':
      return 'queued';
    case 'idle': {
      // The parent's turn ended, its work did not: its result comes back with the sub-agents'.
      if (working > 0) return 'delegating';
      const wait = thread.backgroundWait;
      if (wait?.state === 'interrupted') return 'interrupted';
      const kinds = thread.backgroundWork?.kinds ?? [];
      // Not finished while the agent still watches or runs something, read or not.
      if (kinds.length > 0) return kinds.every(kind => kind === 'monitor') ? 'monitoring' : 'background';
      // The work ended a moment ago and its wake turn has not started yet.
      if (wait?.state === 'waiting') return 'background';
      // A watched pull request not merged yet will wake it (checks, a review, the merge): the agent still waits on it,
      // read or not. The watch ends when it merges or closes, so only then can the thread read as done.
      if ((thread.pullRequestWatches?.length ?? 0) > 0) return 'watching';
      return thread.unread ? 'done' : null;
    }
  }
}

/** A PR watch can keep a subagent visible between turns even after it delivered its result. */
export function subagentWorking(thread: ThreadSummary): boolean {
  return threadBusy(thread) || (thread.status === 'idle' && !thread.archived && thread.backgroundWait?.state !== 'interrupted'
    && !!thread.pullRequestWatches?.some(pullRequestWatchWaits));
}

/**
 * A parent's delegated agents still at work, a turn under way or a wait on
 * background work or PR checks, and when the first of them started (null before
 * any has); `asking`, those waiting on the user, busy or not; `blocked`, those
 * of `count` waiting on a user card; `watching`, those counted only for a PR
 * wait. Both let the screen sleep. Older cores can omit these counts.
 * `timed` of them have a known start and `startSum` adds those starts, so
 * `timed * now - startSum` is the time they have worked together; both are
 * missing from older cores.
 */
export type WorkingChildren = { count: number; since: number | null; asking: number; blocked?: number; watching?: number; timed?: number; startSum?: number };

/** The time the timed children have worked together at `now`, null when none has a known start. */
export function childrenWorked(children: WorkingChildren | null, now: number): number | null {
  if (!children?.timed || children.startSum === undefined) return null;
  return Math.max(0, children.timed * now - children.startSum);
}

export function mergeWorkingChildren(local: WorkingChildren | null, remote: WorkingChildren | null): WorkingChildren | null {
  if (local === null) return remote;
  if (remote === null) return local;
  const { since } = local;
  const watching = (local.watching ?? 0) + (remote.watching ?? 0);
  return {
    count: local.count + remote.count,
    asking: local.asking + remote.asking,
    blocked: (local.blocked ?? 0) + (remote.blocked ?? 0),
    ...(watching ? { watching } : {}),
    since: since === null ? remote.since : remote.since === null ? since : Math.min(since, remote.since),
    // An older core's children have no sum: the total would leave their time out.
    ...local.timed === undefined || remote.timed === undefined ? {} : { timed: local.timed + remote.timed, startSum: (local.startSum ?? 0) + (remote.startSum ?? 0) },
  };
}

/** Each parent with a working or asking child in the given rows. */
export function workingChildren(threads: readonly ThreadSummary[]): Map<ThreadId, WorkingChildren> {
  const parents = new Map<ThreadId, WorkingChildren>();
  for (const thread of threads) {
    const parent = thread.parentThreadId;
    if (!parent || thread.archived) continue;
    const busy = subagentWorking(thread), asks = needsUser(thread);
    if (!busy && !asks) continue;
    const held = parents.get(parent) ?? { count: 0, since: null, asking: 0, blocked: 0, timed: 0, startSum: 0 };
    const watching = (held.watching ?? 0) + (busy && !threadBusy(thread) ? 1 : 0);
    const wait = thread.backgroundWait;
    const waitingSince = wait?.state === 'waiting' ? wait.since : thread.status === 'idle' ? thread.requestSince : null;
    const started = busy ? thread.runningSince ?? waitingSince ?? null : null;
    parents.set(parent, {
      count: held.count + (busy ? 1 : 0),
      since: started === null ? held.since : held.since === null ? started : Math.min(held.since, started),
      asking: held.asking + (asks ? 1 : 0),
      blocked: (held.blocked ?? 0) + (thread.status === 'waiting' ? 1 : 0),
      ...(watching ? { watching } : {}),
      timed: (held.timed ?? 0) + (started === null ? 0 : 1),
      startSum: (held.startSum ?? 0) + (started ?? 0)
    });
  }
  return parents;
}

/**
 * The one status order of every list, count and badge: the user's turn, then
 * a failure, then work (running before queued), then the rest. A thread whose
 * agent asks without stopping (`openQuestions`) or whose helper asks ranks as
 * the user's turn, never as work.
 */
export function statusRank(state: ThreadState | null): number {
  switch (state) {
    case 'waiting': return 0;
    case 'error': return 1;
    case 'working': case 'delegating': case 'monitoring': case 'background': case 'watching': return 2;
    case 'queued': return 3;
    default: return 4;
  }
}

/** The last rank "Needs you" holds. */
export const NEEDS_RANK = 1;

type Asks = readonly { threadId?: ThreadId | null }[];
/** What a row reads from its machine besides the summary: its delegated agents and the requests held for it. */
export type RowSource<D> = {
  subagents(threadId: ThreadId): D;
  pendingQuestions?: Asks;
  pendingPermissions?: Asks;
  hasRequest?(kind: 'question' | 'permission', threadId: ThreadId): boolean;
};

function held(store: RowSource<Delegated>, kind: 'question' | 'permission', threadId: ThreadId): boolean {
  if (store.hasRequest) return store.hasRequest(kind, threadId);
  const asks = kind === 'question' ? store.pendingQuestions : store.pendingPermissions;
  return asks?.some(request => request.threadId === threadId) ?? false;
}

function hasOwnAsk(store: RowSource<Delegated>, threadId: ThreadId): boolean {
  return held(store, 'question', threadId) || held(store, 'permission', threadId);
}

/**
 * A row's delegated agents, plus one asking when the machine holds a question
 * or a permission for the thread itself. The summary may not count that ask
 * yet (a question that came mid-run keeps `running`), and an ask outranks work.
 */
export function rowAsks(store: RowSource<WorkingChildren | null>, threadId: ThreadId): WorkingChildren | null;
export function rowAsks(store: RowSource<Delegated>, threadId: ThreadId): Delegated;
export function rowAsks(store: RowSource<Delegated | WorkingChildren>, threadId: ThreadId): Delegated | WorkingChildren {
  const children = store.subagents(threadId);
  if (!hasOwnAsk(store, threadId)) return children;
  if (typeof children === 'number') return { count: children, asking: 1 };
  if (children && typeof children === 'object' && 'since' in children) return { ...children, asking: children.asking + 1 };
  return { count: children?.count ?? 0, since: null, asking: (children?.asking ?? 0) + 1 };
}

/**
 * The states Activity lists: the user's turn and failures (its Needs you), then
 * the threads their agent put in Done before the user read them. Their order is
 * `statusRank`'s. A finished turn alone is not news: the thread's row says it.
 */
const LISTED: ReadonlySet<ThreadState> = new Set(['waiting', 'error', 'done']);

/** The states of work still going: the parent of a failed sub-agent that is in one of them deals with it. */
const LIVE: ReadonlySet<ThreadState | null> = new Set(['working', 'delegating', 'monitoring', 'background', 'watching', 'queued']);

/**
 * What Activity reads: every live thread but team chats and council salons, which have no turn of their own to answer,
 * and the threads put off until later: those come back on their own once they ask something.
 */
export function feedThread(thread: ThreadSummary): boolean {
  return !thread.archived && !thread.incognito && !thread.teamId && !thread.councilId && !threadSnoozed(thread);
}

/** A thread Activity may list, with the machine that holds it. */
export type ActivitySource<M> = { machine: M; thread: ThreadSummary };
/** One Activity row: the thread that leads it and the threads whose event it shares, with its rank. */
export type ActivityEvent<E> = { lead: E; helpers: E[]; rank: number };

/** The stop shown in Activity, using message unread state only for older cores. */
export function unreadInterruptionAt(thread: ThreadSummary): number | undefined {
  const wait = thread.backgroundWait;
  if (wait?.state !== 'interrupted') return undefined;
  const read = thread.interruptionReadAt === undefined ? !thread.unread : thread.interruptionReadAt === wait.at;
  return read ? undefined : wait.at;
}

/** Acknowledging an interruption leaves any unread reply in Activity. */
export function activityThreadState(thread: ThreadSummary, delegated: Delegated): ThreadState | null {
  // A remote child's request is actionable on its own machine. The parent still counts as busy.
  const remoteAsks = thread.remoteSubagents?.asking ?? 0;
  // A passive PR wait must not hide an unread result or a sibling's failure.
  if (delegated && typeof delegated !== 'number' && (remoteAsks > 0 || delegated.watching)) {
    delegated = { count: delegated.count - (delegated.watching ?? 0), asking: Math.max(0, delegated.asking - remoteAsks) };
  }
  const kind = threadState(thread, delegated);
  return kind === 'interrupted' && unreadInterruptionAt(thread) === undefined
    ? threadState({ ...thread, backgroundWait: null }, delegated) : kind;
}

/**
 * The state Activity lists a thread under, or null when it is in Activity only
 * for its sub-agents' event: a failure until it is read, a finished turn only
 * when its agent put it toward Done (`agentDoneAt`). A row's kind, and what
 * "Mark all as read" clears, come from this, never from the raw state.
 */
export function activityListedState(thread: ThreadSummary, delegated: Delegated): ThreadState | null {
  const kind = activityThreadState(thread, delegated);
  if (kind === null || !LISTED.has(kind)) return null;
  if (kind === 'error') return thread.unread ? kind : null;
  return kind === 'done' && thread.agentDoneAt == null ? null : kind;
}

/**
 * Activity's rows in its order, each one event: the one derivation behind the page, its sections, the rail's badge,
 * the phone's tab, a project's "Needs you" count and `boite state inbox`, so none of them can disagree. It keeps only
 * the threads `feedThread` keeps, whatever `all` holds. A mochi's own conversation (`agentSessionId`) comes in only while it
 * asks the user (a question, a permission, a change to approve): its picture says the rest of how it stands. Activity
 * lists what the user decides (a question, a permission), a failure until it is read, and a thread its agent put in
 * Done before the user read it (`agentDoneAt`). A finished turn alone, or a helper's stop, is not listed. A sub-agent's
 * failure belongs to its parent: under it while the parent rests, out of Activity while the parent works or once the
 * parent left the list (put in Done, deleted). A sub-agent hangs under its parent's row only when it asks for the same
 * thing (a permission beside a permission, a question beside a question); any other event of it is a row of its
 * own, so a permission never shares a row with a failed helper.
 */
export function activityEvents<E extends ActivitySource<{ id: string; store: RowSource<Delegated> }>>(all: readonly E[]): ActivityEvent<E>[] {
  const stateOf = (entry: E) => activityThreadState(entry.thread, rowAsks(entry.machine.store, entry.thread.id));
  // A mochi comes in for its own request only: one its sub-agent holds is that sub-agent's row.
  const entries = all.filter(entry => feedThread(entry.thread) && (!entry.thread.agentSessionId || hasOwnAsk(entry.machine.store, entry.thread.id)));
  const key = (entry: E, id = entry.thread.id) => `${entry.machine.id}\n${id}`;
  const byKey = new Map(entries.map(entry => [key(entry), entry]));
  // A parent Activity cannot list (in Done, say) counts as gone, whether or not the caller filtered it out.
  const live = new Set(all.filter(entry => feedThread(entry.thread)).map(entry => key(entry)));
  const parentOf = (entry: E) => entry.thread.parentThreadId ? byKey.get(key(entry, entry.thread.parentThreadId)) : undefined;
  const listedKind = (entry: E) => activityListedState(entry.thread, rowAsks(entry.machine.store, entry.thread.id));
  const children = new Map<string, E[]>();
  const tops = new Map<string, E>();
  for (const entry of entries) {
    const kind = listedKind(entry);
    if (kind === null) continue;
    const parent = parentOf(entry);
    const orphan = !parent && !!entry.thread.parentThreadId && !live.has(key(entry, entry.thread.parentThreadId));
    // A sub-agent whose parent is put away or gone: its failure went with the parent's work.
    if (orphan && kind === 'error') continue;
    if (!parent) { tops.set(key(entry), entry); continue; }
    // A sub-agent's failure is the parent's to handle while it still works.
    if (kind === 'error' && LIVE.has(stateOf(parent))) continue;
    const parentKey = key(parent);
    const group = children.get(parentKey);
    if (group) group.push(entry);
    else children.set(parentKey, [entry]);
    if (!tops.has(parentKey)) tops.set(parentKey, parent);
  }
  const events: ActivityEvent<E>[] = [];
  for (const top of tops.values()) {
    const own = listedKind(top);
    const helpers = children.get(key(top)) ?? [];
    // The parent's own event first, then its sub-agents', one row per kind of event.
    const byKind = new Map<ActivityKind, E[]>();
    for (const entry of own ? [top, ...helpers] : helpers) {
      const kind = activityKind(entry.machine.store, entry.thread.id, listedKind(entry))!;
      const group = byKind.get(kind);
      if (group) group.push(entry);
      else byKind.set(kind, [entry]);
    }
    [...byKind.values()].forEach((members, index) => {
      const rank = statusRank(listedKind(members[0]!));
      // The parent leads its own event, or the first of its sub-agents' when it is only listed for them (at work,
      // say); any other event is led by its first sub-agent, its own title and mark.
      if (members[0] === top || (index === 0 && !own)) events.push({ lead: top, helpers: members.filter(entry => entry !== top), rank });
      else events.push({ lead: members[0]!, helpers: members.slice(1), rank });
    });
  }
  return events.sort((a, b) => a.rank - b.rank || b.lead.thread.updatedAt - a.lead.thread.updatedAt);
}

/** What a row's first line names it: a permission or a question to decide, a failure, a stop, news. */
export type ActivityKind = 'permission' | 'question' | 'failed' | 'stopped' | 'done';

/** A row's kind from its state and the requests held for it: a permission alone is allowed, any question answered. */
export function activityKind(store: RowSource<Delegated>, threadId: ThreadId, state: ThreadState | null): ActivityKind | null {
  if (state === 'waiting') {
    return held(store, 'permission', threadId) && !held(store, 'question', threadId) ? 'permission' : 'question';
  }
  return state === 'error' ? 'failed' : state === 'interrupted' ? 'stopped' : state === 'done' ? 'done' : null;
}
