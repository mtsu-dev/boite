import { afterEach, expect, test, vi } from 'vitest';
import { RpcErrorCode } from '@boite/contracts';
import { RpcFailure } from '../client';
import { FakeClient } from '../fake-client';
import { Store } from '../store.svelte';

let client: FakeClient;
let store: Store;
afterEach(() => { vi.restoreAllMocks(); store?.detach(); client?.close(); localStorage.clear(); });

test('a reconnect whose reopen of the conversation in sight fails is not caught up until that conversation is read again', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  await vi.waitFor(() => expect(store.caughtUp).toBe(true));
  const call = client.call.bind(client);
  let failing = true;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'threads.get' && failing) {
      failing = false;
      return Promise.reject(new RpcFailure({ code: RpcErrorCode.Internal, message: 'threads.get: the core is busy' }));
    }
    return call(method as never, params as never);
  }) as typeof client.call);
  client.drop();
  expect(store.caughtUp).toBe(false);
  await client.restore();
  // The reopen failed: the conversation on screen still carries what was heard before the gap.
  await vi.waitFor(() => expect(store.error).not.toBeNull());
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(failing).toBe(false);
  expect(store.connection).toBe('ready');
  expect(store.caughtUp).toBe(false);
  await store.open('t-trace');
  expect(store.caughtUp).toBe(true);
});

test('a reconnect whose thread list read fails is not caught up: the delegated agents it counts may have ended in the gap', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  await vi.waitFor(() => expect(store.caughtUp).toBe(true));
  const call = client.call.bind(client);
  let failing = true;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if ((method === 'threads.list' || method === 'threads.listChanges') && failing) {
      return Promise.reject(new RpcFailure({ code: RpcErrorCode.Internal, message: `${method}: the core is busy` }));
    }
    return call(method as never, params as never);
  }) as typeof client.call);
  client.drop();
  await client.restore();
  await vi.waitFor(() => expect(store.threadListIssue).toBe('failed'));
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(store.connection).toBe('ready');
  // The conversation itself was read again, its children's rows were not.
  expect(store.openThread?.id).toBe('t-trace');
  expect(store.caughtUp).toBe(false);
  failing = false;
  await store.retryThreadList();
  expect(store.threadListIssue).toBeNull();
  expect(store.caughtUp).toBe(true);
});

test('a machine out of sight that reconnects is not caught up until its conversation is read again on its return', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  await vi.waitFor(() => expect(store.caughtUp).toBe(true));
  // Another machine is in front: this one's reload reads its lists but not the conversation it had open.
  store.visible = false;
  client.drop();
  await client.restore();
  await vi.waitFor(() => expect(store.connection).toBe('ready'));
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(store.openThread?.id).toBe('t-trace');
  expect(store.caughtUp).toBe(false);
  store.visible = true;
  await store.open('t-trace');
  expect(store.caughtUp).toBe(true);
});

test('a search hit in the conversation still shown on a machine out of sight that reconnected reads it again', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  await vi.waitFor(() => expect(store.caughtUp).toBe(true));
  const hit = store.openThread!.messages.at(-1)!;
  store.visible = false;
  client.drop();
  await client.restore();
  await vi.waitFor(() => expect(store.connection).toBe('ready'));
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(store.caughtUp).toBe(false);
  // Back through search, on a message the held copy already has: what is shown predates the gap.
  store.visible = true;
  await store.open('t-trace', true, { match: { messageId: hit.id, query: 'trace' } });
  expect(store.caughtUp).toBe(true);
});
