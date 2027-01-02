import type { ThreadId, TurnId } from '@boite/contracts';
import { confirm } from './confirm.svelte';
import { count as formatCount } from './format';
import type { Store } from './store.svelte';
import { fill, strings } from './strings';
import { workspace } from './workspace.svelte';

interface Work { store: Store; turns: { threadId: ThreadId; turnId: TurnId }[] }

/** The turns that run or wait to start on each connected machine, as its core has them: a list leaves some out. */
async function underWay(stores: readonly Store[]): Promise<Work[]> {
  const found = await Promise.all(stores.map(async store => {
    const client = store.connection === 'ready' ? store.client : null;
    if (!client) return null;
    try {
      const { running, queued } = await client.call('scheduler.get', {});
      return { store, turns: [...running, ...queued] };
    } catch (error) {
      if (store.client === client) store.reportError(error);
      return null;
    }
  }));
  return found.filter(work => work !== null);
}

/** The conversations that started this one, the nearest first. */
function above(store: Store, threadId: ThreadId): ThreadId[] {
  const parents: ThreadId[] = [];
  for (let id = store.rowOf(threadId)?.parentThreadId; id && !parents.includes(id); id = store.rowOf(id)?.parentThreadId) parents.push(id);
  return parents;
}

/**
 * Stops the turns of one machine. A parent goes before its subagents, even one at rest that only waits for them: told
 * that they were stopped one by one, it would begin a turn to go on without them.
 */
async function stopTurns({ store, turns }: Work): Promise<void> {
  const client = store.client;
  if (!client) return;
  const levels: Map<ThreadId, TurnId | undefined>[] = [];
  const own = new Map(turns.map(turn => [turn.threadId, turn.turnId]));
  for (const { threadId } of turns) {
    const line = [threadId, ...above(store, threadId)];
    line.forEach((id, at) => { (levels[line.length - 1 - at] ??= new Map()).set(id, own.get(id)); });
  }
  for (const level of levels) {
    await Promise.all([...level].map(async ([threadId, expectedTurnId]) => {
      try { await client.call('turns.stop', { threadId, ...(expectedTurnId ? { expectedTurnId } : {}) }); }
      catch (error) { if (store.client === client) store.reportError(error); }
    }));
  }
}

/** Stops what every agent does now, on every connected machine, once the user has seen how much that is. */
export async function stopEveryAgent(shown: Store): Promise<void> {
  const stores = workspace.machinesOr(shown).map(machine => machine.store);
  const count = (await underWay(stores)).reduce((sum, { turns }) => sum + turns.length, 0);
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
  // Turns began and ended while the question waited: what is stopped is what runs now.
  if (agreed) await Promise.all((await underWay(stores)).map(stopTurns));
}
