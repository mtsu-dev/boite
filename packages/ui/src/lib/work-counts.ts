import { threadBusy, type ThreadSummary } from '@boite/contracts';
import type { Store } from './store.svelte';
import { agentDirectory } from './agent-directory.svelte';
import { threadState } from './thread-state';
import { workingThread } from './recent.svelte';
import { rowAsks } from './status-order';
import { fill, strings } from './strings';

/** How many bots are at work, for the phone's Bots tab, and whether one of them waits on the user. */
export interface WorkCount {
  count: number;
  waiting: boolean;
}

/**
 * The agents at work: every persistent agent with a turn under way, a
 * question for the user or work left running, and every entrusted thread
 * mid-turn, one thread counted once. The agents snapshot only loads with the
 * Agents experiment on; without it nothing counts here.
 */
export function agentsAtWork(stores: readonly Store[]): WorkCount {
  let count = 0;
  let waiting = false;
  for (const store of stores) {
    for (const each of agentsWorkingIn(store)) {
      count++;
      waiting ||= each.waiting;
    }
  }
  return { count, waiting };
}

/** The threads `agentsAtWork` counts on one machine, each once, and whether it waits on the user. */
export function agentsWorkingIn(store: Store): { thread: ThreadSummary; waiting: boolean }[] {
  const found = new Map<string, { thread: ThreadSummary; waiting: boolean }>();
  const add = (thread: ThreadSummary, asks: boolean) => {
    if (!found.has(thread.id)) found.set(thread.id, { thread, waiting: asks });
  };
  const directory = agentDirectory(store);
  // The user's turn as the rows read it: a question or permission the machine holds counts before the summary does.
  const asking = (thread: ThreadSummary) => threadState(thread, rowAsks(store, thread.id)) === 'waiting';
  for (const { thread, waiting: asks } of directory.atWork) add(thread, asks || asking(thread));
  const busy = (thread: ThreadSummary) => asking(thread) || workingThread(store, thread);
  // An agent's own thread at rest can still ask the user (`boite ask`) or keep work in the background.
  for (const thread of store.threads) {
    if (!thread.archived && thread.agentSessionId && busy(thread) && directory.ownerOf(thread)) add(thread, asking(thread));
  }
  for (const { thread } of directory.entrusted) if (busy(thread)) add(thread, asking(thread));
  return [...found.values()];
}

/**
 * The conversations at work on every machine, as the projects' Working counts read them (lib/recent.svelte.ts
 * workingThread): each listed thread of a project still shown, bots' own threads and helpers left to their own marks.
 * The rail's Threads button and the phone's Threads tab carry it.
 */
export function threadsAtWork(stores: readonly Pick<Store, 'projects' | 'threadsOf' | 'subagents' | 'pendingQuestions' | 'pendingPermissions'>[]): number {
  return stores.reduce((count, store) => count + threadsWorkingIn(store).length, 0);
}

/** The threads `threadsAtWork` counts on one machine. */
export function threadsWorkingIn(store: Pick<Store, 'projects' | 'threadsOf' | 'subagents' | 'pendingQuestions' | 'pendingPermissions'>): ThreadSummary[] {
  const working: ThreadSummary[] = [];
  for (const project of store.projects) {
    if (project.archived) continue;
    for (const thread of store.threadsOf(project.id)) if (workingThread(store, thread)) working.push(thread);
  }
  return working;
}

/**
 * The conversations at work on one machine (`threadsWorkingIn`) and, with Mochis on, each mochi at work that is not
 * one of them already (`agentsWorkingIn`): a thread entrusted to a mochi is one conversation, and a mochi waiting on
 * the user is not at work, as a conversation asking is not. The sidebar's foot and the presence count these.
 */
export function threadsAndMochisWorkingIn(store: Store, mochis: boolean): ThreadSummary[] {
  const found = new Map(threadsWorkingIn(store).map(thread => [thread.id, thread]));
  if (mochis) for (const { thread, waiting } of agentsWorkingIn(store)) if (!waiting && !found.has(thread.id)) found.set(thread.id, thread);
  return [...found.values()];
}

/** `threadsAndMochisWorkingIn` on every machine. */
export function threadsAndMochisAtWork(stores: readonly Store[], mochis: boolean): number {
  return stores.reduce((count, store) => count + threadsAndMochisWorkingIn(store, mochis).length, 0);
}

/**
 * The subagents at work on every machine: each delegated thread mid-turn or waiting on its own background work, as its
 * parent's row counts it (contracts workingChildren). Left out: a mochi's helper (its desk or the Threads count show
 * it), anything under an incognito conversation (it stays on its own screen), and an archived project's helpers.
 * The rail's Threads button and the phone's Threads tab show it beside threadsAtWork.
 */
export function subagentsAtWork(stores: readonly Pick<Store, 'projects' | 'threads'>[]): number {
  return stores.reduce((count, store) => count + subagentsWorkingIn(store).length, 0);
}

/** The subagents `subagentsAtWork` counts on one machine. */
export function subagentsWorkingIn(store: Pick<Store, 'projects' | 'threads'>): ThreadSummary[] {
  const working: ThreadSummary[] = [];
  const archived = new Set(store.projects.filter(project => project.archived).map(project => project.id));
  const byId = new Map(store.threads.map(thread => [thread.id, thread]));
  // Up the parents to the root conversation: a bot or an incognito one anywhere above keeps the helper off the count.
  const hidden = (thread: ThreadSummary) => {
    const seen = new Set<string>();
    for (let at: ThreadSummary | undefined = thread; at && !seen.has(at.id); at = at.parentThreadId ? byId.get(at.parentThreadId) : undefined) {
      seen.add(at.id);
      if (at.incognito || at.parentIsBot || (at !== thread && at.agentSessionId)) return true;
    }
    return false;
  };
  for (const thread of store.threads) {
    if (!thread.parentThreadId || thread.archived || !threadBusy(thread)) continue;
    if (thread.projectId && archived.has(thread.projectId)) continue;
    if (!hidden(thread)) working.push(thread);
  }
  return working;
}

/**
 * The work count in words. `named` says what the first number counts, as the sidebar's foot does; without it, the
 * phone's Threads tab, the tab already says.
 */
export function workCountLabel(threads: number, helpers: number, named?: 'threads' | 'mochis'): string | null {
  const t = strings.app.rail;
  const [one, many] = named === 'threads' ? [t.threadsWorkingOne, t.threadsWorkingMany]
    : named === 'mochis' ? [t.mochisWorkingOne, t.mochisWorkingMany] : [t.workingOne, t.workingMany];
  return [
    threads ? threads === 1 ? one : fill(many, { count: String(threads) }) : null,
    helpers ? helpers === 1 ? t.subagentsOne : fill(t.subagentsMany, { count: String(helpers) }) : null
  ].filter(Boolean).join(', ') || null;
}
