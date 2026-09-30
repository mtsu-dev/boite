import { afterEach, expect, test, vi } from 'vitest';
import { FakeClient } from '../fake-client';
import { Store } from '../store.svelte';
import { writeExperiments } from '../experiments';

afterEach(() => { writeExperiments([]); });

test.each(['response', 'error'])('a stale import list %s cannot replace or close a reopened dialog', async kind => {
  writeExperiments(['session-import']);
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  const call = client.call.bind(client);
  let release!: () => void;
  let captured = false;
  const gate = new Promise<void>(resolve => { release = resolve; });
  let pending: Promise<void> | undefined;
  try {
    await store.connect();
    client.call = (async (method, params) => {
      const result = await call(method, params);
      if (method === 'imports.list' && !captured) {
        captured = true;
        await gate;
        if (kind === 'error') throw new Error('Old listing failed');
        return [];
      }
      return result;
    }) as typeof client.call;
    pending = store.openImports('p-boite');
    await vi.waitFor(() => expect(captured).toBe(true));
    store.closeImports();
    await store.openImports('p-boite');
    expect(store.imports?.sessions).toHaveLength(2);
    release(); await pending;
    expect(store.imports?.sessions).toHaveLength(2);
    expect(store.error).toBeNull();
  } finally {
    release(); await pending;
    store.detach(); client.close();
  }
});
