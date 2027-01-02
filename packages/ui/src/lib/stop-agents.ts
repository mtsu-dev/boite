import type { ThreadId, ThreadSummary, TurnId } from '@boite/contracts';
import { confirm } from './confirm.svelte';
import { count as formatCount } from './format';
import type { Store } from './store.svelte';
import { fill, strings } from './strings';
import { workspace } from './workspace.svelte';

/**
 * What goes on in each conversation of a machine: its turns in the order to stop them, none for one that is at rest and
 * goes on by itself.
 */
interface Work { store: Store; turns: Map<ThreadId, TurnId[]>; /** How many are at work or go on by themselves. */ count: number }

/** The conversations that started this one, the nearest first. */
function above(store: Store, threadId: ThreadId): ThreadId[] {
  const parents: ThreadId[] = [];
  for (let id = store.rowOf(threadId)?.parentThreadId; id && !parents.includes(id); id = store.rowOf(id)?.parentThreadId) parents.push(id);
  return parents;
}

/** Whether subagents of this one work, or wait for an answer, on another machine. One that only watches a pull request rests. */
const isAway = ({ remoteSubagents: away }: ThreadSummary): boolean => !!away && away.count - (away.watching ?? 0) + away.asking > 0;

/** Whether a conversation at rest goes on without the user. */
const goesOn = (row: ThreadSummary): boolean => !!row.retry || !!row.wake || !!row.backgroundWork || isAway(row)
  || Object.values(row.activityControls ?? {}).includes('active');

/** What goes on or is to on each connected machine. Its core has the turns: a list leaves some out. */
async function underWay(stores: readonly Store[]): Promise<Work[]> {
  const found = await Promise.all(stores.map(async store => {
    const client = store.connection === 'ready' ? store.client : null;
    if (!client) return null;
    try {
      const { running, queued } = await client.call('scheduler.get', {});
      const turns: Work['turns'] = new Map();
      // The ones that wait first, or the end of the one that runs would start them. One held for the user does not start.
      for (const { threadId, turnId } of [...queued.filter(turn => !turn.queueHold).toReversed(), ...running]) {
        turns.set(threadId, [...turns.get(threadId) ?? [], turnId]);
      }
      for (const row of store.threads) {
        if (!turns.has(row.id) && goesOn(row)) turns.set(row.id, []);
      }
      const count = turns.size;
      // A parent at rest waits for its subagents.
      for (const id of [...turns.keys()].flatMap(id => above(store, id))) if (!turns.has(id)) turns.set(id, []);
      return { store, turns, count };
    } catch (error) {
      if (store.client === client) store.reportError(error);
      return null;
    }
  }));
  return found.filter(work => work !== null);
}

/**
 * Stops some conversations of a machine. A parent goes before its subagents: told that they were stopped one by one, it
 * would begin a turn to go on without them.
 */
async function stop({ store, turns }: Work, threads: Iterable<ThreadId>): Promise<void> {
  const client = store.client;
  if (!client) return;
  const levels: Set<ThreadId>[] = [];
  for (const threadId of threads) {
    const line = [threadId, ...above(store, threadId)];
    line.forEach((id, at) => { (levels[line.length - 1 - at] ??= new Set()).add(id); });
  }
  for (const level of levels) {
    await Promise.all([...level].map(async threadId => {
      const own = turns.get(threadId);
      // Stopped already.
      if (!own) return;
      turns.delete(threadId);
      try {
        for (const expectedTurnId of own) await client.call('turns.stop', { threadId, expectedTurnId });
        if (own.length === 0) await client.call('turns.stop', { threadId });
      } catch (error) { if (store.client === client) store.reportError(error); }
    }));
  }
}

/** Stops what every agent does now, on every connected machine, once the user has seen how much that is. */
export async function stopEveryAgent(shown: Store): Promise<void> {
  const stores = workspace.machinesOr(shown).map(machine => machine.store);
  const count = (await underWay(stores)).reduce((sum, work) => sum + work.count, 0);
  const words = strings.palette.stopEvery;
  if (count === 0) {
    shown.deviceNotice(() => strings.palette.stopEvery.none, 'minor');
    return;
  }
  const agreed = await confirm.ask({
    title: words.title,
    body: `${count === 1 ? words.one : fill(words.many, { count: formatCount(count) })}\n\n${words.stays}`,
    confirmLabel: words.confirm,
    cancelLabel: strings.common.cancel,
    danger: true
  });
  if (!agreed) return;
  // Turns began and ended while the question waited: what is stopped is what runs now.
  const work = await underWay(stores);
  // A subagent may work on another machine than its parent, which has to go first there too.
  await Promise.all(work.map(one => stop(one, one.store.threads.filter(isAway).map(row => row.id))));
  await Promise.all(work.map(one => stop(one, [...one.turns.keys()])));
}
