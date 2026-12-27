import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { machineAway } from '../machine-away';
import { FakeClient } from '../fake-client';
import { Store } from '../store.svelte';
import { CUT_UNSAID_MS } from '../ws-client-cut';

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

async function connected() {
  const client = new FakeClient({ delayMs: 0 }), store = new Store();
  store.attach(client);
  await store.connect();
  store.booted = true;
  return { client, store, done: () => { store.detach(); client.close(); } };
}

test('a cut that ends within the second is never drawn, and what sends knows it at once', async () => {
  const { client, store, done } = await connected();
  try {
    client.drop();
    expect(store.connection).toBe('connecting');
    await vi.advanceTimersByTimeAsync(CUT_UNSAID_MS - 1);
    expect(store.connectionShown).toBe('ready');
    expect(machineAway(store)).toBe(false);
    await client.restore();
    await vi.advanceTimersByTimeAsync(CUT_UNSAID_MS * 2);
    expect(store.connectionShown).toBe('ready');
  } finally { done(); }
});

test('a longer cut is told once, and its end at once', async () => {
  const { client, store, done } = await connected();
  try {
    client.drop();
    await vi.advanceTimersByTimeAsync(CUT_UNSAID_MS);
    expect(store.connectionShown).toBe('connecting');
    expect(machineAway(store)).toBe(true);
    await client.restore();
    expect(store.connectionShown).toBe('ready');
    client.close();
    expect(store.connectionShown).toBe('closed');
  } finally { done(); }
});
