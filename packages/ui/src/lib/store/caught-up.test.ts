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
