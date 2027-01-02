import type { RpcParams, ThreadId, ThreadSummary } from '@boite/contracts';
import { afterEach, expect, test, vi } from 'vitest';
import { confirm } from './confirm.svelte';
import { stopEveryAgent } from './stop-agents';
import type { Store } from './store.svelte';
import { workspace } from './workspace.svelte';

interface Queued { threadId: string; turnId: string; queueHold?: object }

afterEach(() => { workspace.machines = []; });

/** Some machines whose calls end up in one list, in the order they were made. */
function machines(...of: { rows: Record<string, Partial<ThreadSummary>>; running?: Queued[]; queued?: Queued[] }[]): { shown: Store; stops: string[] } {
  const stops: string[] = [];
  const stores = of.map(({ rows, running = [], queued = [] }) => {
    const threads = Object.entries(rows).map(([id, row]) => ({ id: id as ThreadId, ...row }) as ThreadSummary);
    const call = async (method: string, params: object) => {
      if (method === 'scheduler.get') return { running, queued };
      const { threadId, expectedTurnId } = params as RpcParams<'turns.stop'>;
      stops.push(expectedTurnId ? `${threadId} ${expectedTurnId}` : threadId);
      return { stopped: true };
    };
    return { connection: 'ready', client: { call }, threads, rowOf: (id: string) => threads.find(row => row.id === id), reportError: vi.fn() } as unknown as Store;
  });
  workspace.machines = stores.map((store, at) => ({ id: `m${at}`, label: `m${at}`, store }));
  return { shown: stores[0]!, stops };
}

async function stopAll(shown: Store): Promise<string> {
  const done = stopEveryAgent(shown);
  await vi.waitFor(() => expect(confirm.current).not.toBeNull());
  const said = confirm.current!.body!;
  confirm.answer(true);
  await done;
  return said;
}

test('the turns that wait in a conversation are stopped before the one that runs', async () => {
  const { shown, stops } = machines({
    rows: { a: {} },
    running: [{ threadId: 'a', turnId: 'runs' }],
    queued: [{ threadId: 'a', turnId: 'next' }, { threadId: 'a', turnId: 'last' }]
  });
  expect(await stopAll(shown)).toContain('1 conversation is');
  expect(stops).toEqual(['a last', 'a next', 'a runs']);
});

test('what would go on by itself later is stopped too, and a prompt held for the user stays', async () => {
  const { shown, stops } = machines({
    rows: {
      limited: { retry: { kind: 'usage-limit' } as ThreadSummary['retry'] },
      asleep: { wake: {} as ThreadSummary['wake'] },
      behind: { backgroundWork: { kinds: ['shell'], since: 0 as never } },
      loops: { activityControls: { loop: 'active' } },
      paused: { activityControls: { goal: 'paused' } },
      watches: { remoteSubagents: { count: 1, watching: 1, since: null, asking: 0 } },
      held: {},
      rests: {}
    },
    queued: [{ threadId: 'held', turnId: 'kept', queueHold: { reason: 'core-restarted', since: 0 } }]
  });
  expect(await stopAll(shown)).toContain('4 conversations are');
  expect(stops.toSorted()).toEqual(['asleep', 'behind', 'limited', 'loops']);
});

test('a parent is stopped before its subagent on another machine', async () => {
  const { shown, stops } = machines(
    { rows: { child: {} }, running: [{ threadId: 'child', turnId: 'works' }] },
    { rows: { top: {}, parent: { parentThreadId: 'top' as ThreadId, remoteSubagents: { count: 1, since: null, asking: 0 } } } }
  );
  // The one at the top only waits for them.
  expect(await stopAll(shown)).toContain('2 conversations are');
  expect(stops).toEqual(['top', 'parent', 'child works']);
});
