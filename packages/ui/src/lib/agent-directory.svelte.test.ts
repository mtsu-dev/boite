import { expect, test, vi } from 'vitest';
import { flushSync } from 'svelte';
import type { AgentsSnapshot } from '@boite/contracts';
import { agentDirectory, followAgentDirectories } from './agent-directory.svelte';
import type { Store } from './store.svelte';

test("a directory first made inside a derived still wakes it when its snapshot lands: the rail's mochis on a cold load", () => {
  const store = { client: null, threads: [] } as unknown as Store;
  let seen: (AgentsSnapshot | null)[] = [];
  const stop = $effect.root(() => {
    const snapshot = $derived(agentDirectory(store).snapshot);
    $effect(() => { seen = [...seen, snapshot]; });
  });
  flushSync();
  expect(seen).toEqual([null]);
  const loaded = { profiles: [], statuses: [] } as unknown as AgentsSnapshot;
  agentDirectory(store).snapshot = loaded;
  flushSync();
  expect(seen).toEqual([null, loaded]);
  stop();
});

test('the mochis are asked for once a connection: nobody told this page what changed during a cut', async () => {
  let connection = $state('connecting');
  const call = vi.fn(() => connection === 'ready' ? Promise.resolve({ profiles: [], sessions: [] }) : Promise.reject(new Error('not connected')));
  const store = { client: { call, on: () => () => {} }, threads: [], get connection() { return connection; } } as unknown as Store;
  const answered = async (now: string) => { connection = now; call.mockClear(); flushSync(); await new Promise(resolve => setTimeout(resolve)); return call.mock.calls.length; };
  const stop = $effect.root(() => { followAgentDirectories(() => [store], () => true); });
  try {
    flushSync();
    await new Promise(resolve => setTimeout(resolve));
    expect(await answered('ready')).toBe(1);
    expect(agentDirectory(store).snapshot).not.toBeNull();
    expect(await answered('reconnecting')).toBe(0);
    expect(await answered('ready')).toBe(1);
    expect(await answered('ready')).toBe(0);
  } finally {
    stop();
  }
});
