import { afterEach, expect, test, vi } from 'vitest';
import { RpcErrorCode } from '@boite/contracts';
import { RpcFailure } from '../client';
import { FakeClient } from '../fake-client';
import { Store } from '../store.svelte';
import { SnapshotRead } from './snapshot-reads';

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

test('a press read before the link dropped on a machine out of sight is not what a click after the reconnect shows: the thread is read again', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  await vi.waitFor(() => expect(store.caughtUp).toBe(true));
  const call = client.call.bind(client);
  const reads: string[] = [];
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: { threadId?: string }) => {
    if (method === 'threads.get' && params?.threadId) reads.push(params.threadId);
    return call(method as never, params as never);
  }) as typeof client.call);
  // Another machine is in front: a press on this one's row reads a conversation ahead, the link drops, the turn may end meanwhile.
  store.visible = false;
  store.preload('t-descriptors');
  await vi.waitFor(() => expect(reads).toContain('t-descriptors'));
  await new Promise(resolve => setTimeout(resolve, 20));
  client.drop();
  await client.restore();
  await vi.waitFor(() => expect(store.connection).toBe('ready'));
  await new Promise(resolve => setTimeout(resolve, 20));
  const before = reads.filter(id => id === 't-descriptors').length;
  // The click lands after the reconnect: it must not show the press's answer from before the gap.
  store.visible = true;
  await store.open('t-descriptors');
  expect(reads.filter(id => id === 't-descriptors').length).toBe(before + 1);
  expect(store.openThread?.id).toBe('t-descriptors');
});

test('a press given up during a reconnect list read does not leave its row from before the gap: the list is read again before the store is caught up', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  await vi.waitFor(() => expect(store.caughtUp).toBe(true));
  const call = client.call.bind(client);
  let answerList: (() => void) | null = null;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    const answer = call(method as never, params as never);
    if ((method === 'threads.list' || method === 'threads.listChanges') && answerList === null) {
      return new Promise(resolve => { answerList = () => resolve(answer); });
    }
    return answer;
  }) as typeof client.call);
  client.drop();
  // The row changes while this socket is down: only the reconnect's list can say so.
  await client.elsewhere('threads.pin', { threadId: 't-descriptors', pinned: true });
  await client.restore();
  await vi.waitFor(() => expect(answerList).not.toBeNull());
  // A press on that row while the list is read owns the row, then is given up before any click.
  const giveUp = store.preload('t-descriptors');
  await new Promise(resolve => setTimeout(resolve, 10));
  answerList!();
  await new Promise(resolve => setTimeout(resolve, 10));
  giveUp();
  await vi.waitFor(() => expect(store.caughtUp).toBe(true));
  expect(store.threads.find(t => t.id === 't-descriptors')?.pinned).toBe(true);
});

test('a conversation read that lands after the link dropped does not vouch for the reconnect: a failed reopen keeps the store behind', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  await vi.waitFor(() => expect(store.caughtUp).toBe(true));
  const call = client.call.bind(client);
  let answerOpen: (() => void) | null = null;
  let asked = false;
  let reopenFails = false;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: { threadId?: string }) => {
    if (method === 'threads.get' && params?.threadId === 't-descriptors') {
      if (reopenFails) { reopenFails = false; return Promise.reject(new RpcFailure({ code: RpcErrorCode.Internal, message: 'threads.get: the core is busy' })); }
      if (!asked) {
        asked = true;
        // The core answered before the drop; the answer reaches the app after it.
        return call(method as never, params as never).then(answer => new Promise(resolve => { answerOpen = () => resolve(answer); }));
      }
    }
    return call(method as never, params as never);
  }) as typeof client.call);
  // The conversation is read before the link drops; its answer only lands after.
  const opening = store.open('t-descriptors');
  await vi.waitFor(() => expect(answerOpen).not.toBeNull());
  client.drop();
  answerOpen!();
  await opening;
  reopenFails = true;
  await client.restore();
  await vi.waitFor(() => expect(reopenFails).toBe(false));
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(store.connection).toBe('ready');
  expect(store.openThread?.id).toBe('t-descriptors');
  expect(store.caughtUp).toBe(false);
});

test('a turn that stops while a reopened conversation repairs its history stays stopped once the open lands', async () => {
  client = new FakeClient({ delayMs: 12, long: true });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-long');
  for (let i = 0; i < 3; i++) await store.loadOlder();
  await store.open('t-bench');
  await client.call('turns.start', { threadId: 't-long', prompt: '[tools] Keep reading', clientRequestId: 'repair_stop' });
  await vi.waitFor(() => expect(store.threads.find(t => t.id === 't-long')?.status).toBe('running'));
  const call = client.call.bind(client);
  let answerPage: (() => void) | null = null;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: { threadId?: string }) => {
    const answer = call(method as never, params as never);
    if (method === 'messages.list' && params?.threadId === 't-long' && answerPage === null) {
      return answer.then(page => new Promise(resolve => { answerPage = () => resolve(page); }));
    }
    return answer;
  }) as typeof client.call);
  // The reopen paints the held copy and repairs its history from a page the core answers now.
  const opening = store.open('t-long');
  await vi.waitFor(() => expect(answerPage).not.toBeNull());
  // Meanwhile another device stops the turn: the conversation on screen hears it.
  await client.elsewhere('turns.stop', { threadId: 't-long' });
  await vi.waitFor(() => expect(store.openThread?.status).toBe('idle'));
  answerPage!();
  await opening;
  expect(store.openThread?.id).toBe('t-long');
  expect(store.openThread?.status).toBe('idle');
});

test('leaving Settings opened during a reconnect reads the conversation its reread gave up', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  await vi.waitFor(() => expect(store.caughtUp).toBe(true));
  const call = client.call.bind(client);
  let answerReread: (() => void) | null = null;
  let asked = false;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: { threadId?: string }) => {
    if (method === 'threads.get' && params?.threadId === 't-trace' && !asked) {
      asked = true;
      return call(method as never, params as never).then(answer => new Promise(resolve => { answerReread = () => resolve(answer); }));
    }
    return call(method as never, params as never);
  }) as typeof client.call);
  client.drop();
  await client.restore();
  await vi.waitFor(() => expect(answerReread).not.toBeNull());
  // Settings open while the conversation is read again: that read is no longer the one to show.
  store.showSettings();
  answerReread!();
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(store.connection).toBe('ready');
  expect(store.caughtUp).toBe(false);
  store.showChat();
  await vi.waitFor(() => expect(store.caughtUp).toBe(true));
  expect(store.openThread?.id).toBe('t-trace');
});

test('a press given up as the reconnect list lands still has the list read again', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  await vi.waitFor(() => expect(store.caughtUp).toBe(true));
  client.drop();
  await client.elsewhere('threads.pin', { threadId: 't-descriptors', pinned: true });
  let giveUp: (() => void) | null = null;
  let answerList: (() => void) | null = null;
  const lists: string[] = [];
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    const answer = call(method as never, params as never);
    if (method === 'threads.list' || method === 'threads.listChanges') {
      lists.push(method);
      if (lists.length === 1) return new Promise(resolve => { answerList = () => resolve(answer); });
    }
    return answer;
  }) as typeof client.call);
  // The press is given up right as the list lands, before that read has ended.
  const apply = SnapshotRead.prototype.apply;
  vi.spyOn(SnapshotRead.prototype, 'apply').mockImplementation(function (this: SnapshotRead<{ id: string }>, fresh, held) {
    const rows = apply.call(this, fresh, held);
    if (this.scope === 'all' && giveUp && fresh.some(row => row.id === 't-descriptors')) { const release = giveUp; giveUp = null; release(); }
    return rows;
  });
  await client.restore();
  await vi.waitFor(() => expect(answerList).not.toBeNull());
  // A press on the row starts before the list answers.
  giveUp = store.preload('t-descriptors');
  await new Promise(resolve => setTimeout(resolve, 10));
  answerList!();
  await vi.waitFor(() => expect(store.caughtUp).toBe(true));
  expect(lists.length).toBe(2);
  expect(store.threads.find(t => t.id === 't-descriptors')?.pinned).toBe(true);
});
