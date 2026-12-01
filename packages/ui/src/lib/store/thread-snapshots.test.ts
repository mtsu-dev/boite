import { afterEach, expect, test, vi } from 'vitest';
import type { Thread } from '@boite/contracts';
import { FakeClient } from '../fake-client';
import { Store } from '../store.svelte';
import { deviceScope, IndexedSnapshotDb, MemorySnapshotDb, SNAPSHOT_WRITE_DELAY_MS, ThreadSnapshots, setThreadSnapshots } from '../thread-snapshots';
import { deviceKey, dropDeviceKey } from '../device-key';
import { removeEnvironment, upsertEnvironment } from '../endpoint-env';
import type { StoreContext } from './context';
import { DeviceSnapshots } from './device-snapshots';
import { StartupListState } from './startup-list.svelte';

type Params = { threadId?: string; after?: string };

let stores: Store[] = [];
let clients: FakeClient[] = [];
afterEach(() => {
  for (const store of stores) store.detach();
  for (const client of clients) client.close();
  stores = []; clients = [];
  setThreadSnapshots(undefined);
  localStorage.clear();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** A page load: a fresh fake core with the same id and seed, and a store attached to it. */
async function load(hold: Promise<void> = Promise.resolve()): Promise<{ store: Store; client: FakeClient; gets: Params[] }> {
  const client = new FakeClient({ delayMs: 0, coreId: 'core-fixture' });
  await client.connect();
  const real = client.call.bind(client);
  const gets: Params[] = [];
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: Params, options?: unknown) => {
    if (method === 'threads.get') { gets.push(params); await hold; }
    return real(method as never, params as never, options as never);
  }) as never);
  const store = new Store();
  store.attach(client);
  await store.connect();
  stores.push(store); clients.push(client);
  return { store, client, gets };
}

async function until(check: () => boolean | Promise<boolean>, ms = 4000): Promise<void> {
  const end = Date.now() + ms;
  while (!(await check())) {
    if (Date.now() > end) throw new Error('timed out');
    await new Promise(resolve => setTimeout(resolve, 20));
  }
}

test('a thread opened before a reload paints a summary and starts the network before its snapshot is ready', async () => {
  const db = new MemorySnapshotDb();
  setThreadSnapshots(new ThreadSnapshots({ db, subtle: crypto.subtle }));
  const first = await load();
  await first.store.open('t-descriptors');
  const shown = first.store.openThread!.messages.map(message => message.id);
  // Written once the page settled, not before.
  expect(db.records.size).toBe(0);
  await until(() => db.records.size === 1, SNAPSHOT_WRITE_DELAY_MS + 3000);

  // The machine holds every page back: what shows meanwhile came from the device.
  let release!: () => void;
  const second = await load(new Promise<void>(resolve => { release = resolve; }));
  const opening = second.store.open('t-descriptors');
  expect(second.gets.some(params => params.threadId === 't-descriptors')).toBe(true);
  expect(second.store.loadingThreadId).toBeNull();
  await until(() => (second.store.openThread?.messages.length ?? 0) > 0);
  expect(second.store.openThread?.id).toBe('t-descriptors');
  expect(second.store.loadingThreadId).toBeNull();
  expect(second.store.openThread!.messages.map(message => message.id)).toEqual(shown);
  release();
  await opening;
  const ask = second.gets.find(params => params.threadId === 't-descriptors')!;
  expect(ask.after).toBeUndefined();
  expect(second.store.openThread!.messages.map(message => message.id)).toEqual(shown);
});

test('a device snapshot can still fill the summary after a network failure', async () => {
  const { store, client } = await load();
  const threadId = 't-descriptors';
  const cached = await client.call('threads.get', { threadId });
  let resolveSnapshot!: (thread: Thread) => void;
  vi.spyOn(DeviceSnapshots.prototype, 'mayHold').mockReturnValue(true);
  vi.spyOn(DeviceSnapshots.prototype, 'read').mockImplementation(() => new Promise(resolve => { resolveSnapshot = resolve; }));
  const call = FakeClient.prototype.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: Params, options?: unknown) => {
    if (method === 'threads.get' && params.threadId === threadId) return Promise.reject(new Error('Request timed out'));
    return call(method as never, params as never, options as never);
  }) as typeof client.call);

  await store.open(threadId);
  expect(store.openThread?.messages).toHaveLength(0);
  resolveSnapshot(cached);
  await until(() => !!store.openThread?.messages.length);
  expect(store.openThread?.messages).toEqual(cached.messages);
});

test('a snapshot whose cursor the core does not know is dropped, and the thread shows only what the core sent', async () => {
  const db = new MemorySnapshotDb();
  const snapshots = new ThreadSnapshots({ db, subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const previous = await load();
  await previous.client.call('turns.start', { threadId: 't-descriptors', prompt: 'This turn will be rewound' });
  const stale = await previous.client.call('threads.get', { threadId: 't-descriptors', sync: true });
  const cursor = stale.messagesSync!.from;
  await snapshots.write('core-fixture', null, stale, cursor);

  // The new fake core has the same identity and the history before the extra turn.
  const { store, client, gets } = await load();
  const page = await client.call('threads.get', { threadId: 't-descriptors' });
  expect(page.messages.map(message => message.id)).not.toContain(cursor);
  gets.length = 0;
  store.preload('t-descriptors');
  await store.open('t-descriptors');
  expect(gets.find(params => params.threadId === 't-descriptors')?.after).toBeUndefined();
  expect(store.openThread!.messages.map(message => message.id)).toEqual(page.messages.map(message => message.id));
  await snapshots.purgeMachine('none');
  expect(await db.data('core-fixture', 't-descriptors')).toBeUndefined();
});

test('a write still waiting for its page to settle is dropped when the machine is removed or the store lets it go', async () => {
  const db = new MemorySnapshotDb();
  const snapshots = new ThreadSnapshots({ db, subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const url = 'https://a.example';
  upsertEnvironment({ url, token: 'key-a', paired: true });
  const first = await load();
  first.store.endpointUrl = url;
  await first.store.open('t-descriptors');
  await until(() => db.records.size === 1, SNAPSHOT_WRITE_DELAY_MS + 3000);
  // Leaving schedules the left page and the new one; the device then loses its key there.
  await first.store.open('t-trace');
  removeEnvironment(url, 'key-a');
  await snapshots.purgeMachine('none');
  expect([db.keys.size, db.records.size]).toEqual([0, 0]);
  await new Promise(resolve => setTimeout(resolve, SNAPSHOT_WRITE_DELAY_MS + 1500));
  expect([db.keys.size, db.records.size]).toEqual([0, 0]);

  // A store that lets its machine go writes nothing it had waiting.
  const second = await load();
  await second.store.open('t-descriptors');
  second.store.detach();
  await new Promise(resolve => setTimeout(resolve, SNAPSHOT_WRITE_DELAY_MS + 1500));
  await snapshots.purgeMachine('none');
  expect([db.keys.size, db.records.size]).toEqual([0, 0]);
});

test('a page left before a drop in another window is not written once this window\'s memory let it go', async () => {
  const db = new MemorySnapshotDb();
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  let started!: () => void;
  const encrypting = new Promise<void>(resolve => { started = resolve; });
  const subtle = {
    generateKey: (...args: Parameters<SubtleCrypto['generateKey']>) => crypto.subtle.generateKey(...args),
    encrypt: async (...args: Parameters<SubtleCrypto['encrypt']>) => { started(); await gate; return crypto.subtle.encrypt(...args); },
    decrypt: (...args: Parameters<SubtleCrypto['decrypt']>) => crypto.subtle.decrypt(...args),
  } as unknown as SubtleCrypto;
  const one = new ThreadSnapshots({ db, subtle, channel: null });
  const two = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  setThreadSnapshots(one);
  const page = (id: string, ids: string[]) => ({ id, projectId: 'p', title: id, status: 'idle', createdAt: 1, messages: ids.map(mid => ({ id: mid, threadId: id, turnId: `turn-${mid}`, role: 'assistant', createdAt: 1, parts: [{ type: 'text', text: mid }] })), turns: [], commands: [], messagesBefore: null }) as unknown as Thread;
  const left = page('t1', ['m1', 'removed-message']);
  const memory = new Map<string, Thread>([['t1', left]]);
  const ctx = { store: { core: { coreId: 'core-a' }, principal: 'owner' }, connection: { endpointUrl: null, startup: {} } } as unknown as StoreContext;
  const device = new DeviceSnapshots(ctx, { openThread: null, readingThreads: { get: id => memory.get(id) }, readingPositions: new Map() }, new Set());
  // Another write holds this window's queue: the leave's generations are read behind it.
  const clog = one.write('core-a', null, page('t0', ['a']), null);
  await encrypting;
  // The leave, with the page it held then (an argument the store no longer passes).
  device.schedule('t1', ...([left] as unknown as []));
  // Window two drops t1 (a rewind there), and the memory here lets the page go.
  await two.drop('core-a', 't1');
  memory.delete('t1');
  release();
  await clog;
  await new Promise(resolve => setTimeout(resolve, SNAPSHOT_WRITE_DELAY_MS + 1500));
  await one.purgeMachine('none');
  expect(await db.data('core-a', 't1')).toBeUndefined();
  device.stop();
});

test('a snapshot read that fails, the database blocked, opens the thread from the machine as if there were none', async () => {
  const db = new MemorySnapshotDb();
  const snapshots = new ThreadSnapshots({ db, subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  vi.spyOn(snapshots, 'mayHold').mockReturnValue(true);
  vi.spyOn(snapshots, 'read').mockRejectedValue(new DOMException('The database is blocked by another tab.', 'AbortError'));
  const { store } = await load();
  await store.open('t-descriptors');
  expect(store.openThread?.id).toBe('t-descriptors');
  expect(store.openThread!.messages.length).toBeGreaterThan(0);
  expect(store.loadingThreadId).toBeNull();
});

test('a slow snapshot mark cannot start history projection outside a new idle turn', async () => {
  vi.useFakeTimers();
  const idle = new Map<number, IdleRequestCallback>();
  let next = 0;
  vi.stubGlobal('requestIdleCallback', (callback: IdleRequestCallback) => { idle.set(++next, callback); return next; });
  vi.stubGlobal('cancelIdleCallback', (id: number) => { idle.delete(id); });
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle, channel: null });
  const marked = await snapshots.mark('core-a', 't1');
  let release!: (mark: typeof marked) => void;
  const gate = new Promise<typeof marked>(resolve => { release = resolve; });
  vi.spyOn(snapshots, 'mark').mockReturnValue(gate);
  setThreadSnapshots(snapshots);
  const read = new Set<number>();
  const messages = Array.from({ length: 33 }, (_, index) => ({
    id: `m${index}`, state: 'complete',
    get parts() { read.add(index); return [{ type: 'text', text: 'History' }]; },
  }));
  const page = { id: 't1', messages, turns: [] } as unknown as Thread;
  const ctx = { store: { core: { coreId: 'core-a' }, principal: 'owner' }, connection: { endpointUrl: null, startup: {} } } as unknown as StoreContext;
  const device = new DeviceSnapshots(ctx, { openThread: page, readingThreads: new Map(), readingPositions: new Map() }, new Set());
  const runIdle = () => {
    for (const [id, callback] of [...idle]) {
      idle.delete(id);
      callback({ didTimeout: false, timeRemaining: () => 50 });
    }
  };
  try {
    device.schedule('t1');
    await vi.advanceTimersByTimeAsync(SNAPSHOT_WRITE_DELAY_MS);
    runIdle();
    release(marked);
    await vi.advanceTimersByTimeAsync(0);
    expect(read.size).toBe(0);
    expect(idle.size).toBeGreaterThan(0);
    runIdle();
    await vi.advanceTimersByTimeAsync(0);
    expect(read.size).toBe(16);
    expect(idle.size).toBeGreaterThan(0);
    runIdle();
    await vi.advanceTimersByTimeAsync(0);
    expect(read.size).toBe(32);
  } finally {
    device.stop();
    vi.useRealTimers();
  }
});

test('a thread left away from its end, out of memory, reopens around the reader\'s message, not from its snapshot', async () => {
  const db = new MemorySnapshotDb();
  setThreadSnapshots(new ThreadSnapshots({ db, subtle: crypto.subtle }));
  const first = await load();
  await first.store.open('t-descriptors');
  await until(() => db.records.size === 1, SNAPSHOT_WRITE_DELAY_MS + 3000);
  const anchor = first.store.openThread!.messages[0]!.id;

  // Many visits later in the same page: the reading cache let it go, the place read is kept.
  const { store, gets } = await load();
  store.readingPositions.set('t-descriptors', { top: 0, pinned: false, heights: new Map(), anchor: { id: anchor, offset: 0 } });
  await store.open('t-descriptors');
  const ask = gets.find(params => params.threadId === 't-descriptors') as Params & { around?: string };
  expect([ask.around, ask.after]).toEqual([anchor, undefined]);
  expect(store.openThread!.messages.map(message => message.id)).toContain(anchor);
});

test('a database that never opens leaves thread opening as without snapshots: the row paints at once', async () => {
  vi.stubGlobal('indexedDB', { open: () => ({}) });
  setThreadSnapshots(new ThreadSnapshots({ db: new IndexedSnapshotDb(), subtle: crypto.subtle }));
  const { store } = await load();
  const opening = store.open('t-descriptors');
  // No await before the row is shown, as when this device keeps no snapshot.
  expect(store.openThread?.id).toBe('t-descriptors');
  await opening;
  expect(store.openThread!.messages.length).toBeGreaterThan(0);
  expect(store.loadingThreadId).toBeNull();
});

test('a cached open thread deleted since lands the boot as usual after hello, and a click in between keeps its place', async () => {
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const endpoint = { url: 'https://a.example', token: 'key-a' };
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(JSON.stringify([endpoint.url, endpoint.token])));
  const scope = 'token:' + Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
  const list = { principal: 'owner' as const, projects: [], threads: [], collapsed: [], open: 'gone' };
  expect(await snapshots.writeList('core-a', scope, endpoint.url, snapshots.markList('core-a', scope, endpoint.url), list, () => true)).toBe(true);
  for (const click of [false, true]) {
    const threads = { openGeneration: 0, clearStartup() {} };
    const client = { state: 'ready', core: { coreId: 'core-a' } };
    const store = {
      visible: true, page: 'chat', openThread: null, draft: null, principal: 'owner', core: { coreId: 'core-a' }, projects: [], threads: [],
      // The core answers NotFound: nothing opens. A click meanwhile is a newer open.
      open: vi.fn(async () => { threads.openGeneration++; await Promise.resolve(); if (click) threads.openGeneration++; }),
      openLanding: vi.fn(async () => undefined), automatic: <T>(move: () => T) => move()
    };
    const ctx = { clientGeneration: 1, client, store, threads, currentClient: (held: unknown) => held === client } as unknown as StoreContext;
    const startup = new StartupListState(ctx);
    startup.attach(endpoint, client as never, true, null);
    await startup.finishRestore();
    await vi.waitFor(() => expect(store.open).toHaveBeenCalledWith('gone', false));
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(store.openLanding).toHaveBeenCalledTimes(click ? 0 : 1);
    startup.stop();
  }
});

test('a machine drawn from its copy before any client loses it to a revocation, and keeps it into the connection only under the same key', async () => {
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const core = 'a'.repeat(64), url = 'https://member.example';
  const endpoint = { url, token: '', signs: core };
  const list = { principal: 'owner' as const, projects: [], threads: [], collapsed: [], open: null };
  const write = async (scope: string) => {
    expect(await snapshots.writeList(core, scope, url, snapshots.markList(core, scope, url), list, () => true)).toBe(true);
  };
  const drawn = async () => {
    const ctx = {
      clientGeneration: 1, client: null as unknown, threads: { openGeneration: 0, clearStartup() {} },
      store: { visible: false, page: 'chat', core: null, projects: [], threads: [], collapsedProjects: [] },
      currentClient: (held: unknown) => held === ctx.client
    };
    const startup = new StartupListState(ctx as unknown as StoreContext);
    expect(await startup.preview(endpoint)).toBe(true);
    // The connection comes with the same address and credential, so the store keeps these rows (`keepsPreview`).
    const connect = async () => {
      const client = { state: 'connecting' };
      ctx.client = client;
      startup.attach(endpoint, client as never, true, null);
      client.state = 'ready';
      await startup.finishRestore();
    };
    return { startup, connect };
  };
  const key = await deviceKey();
  const scope = deviceScope(url, core, key.id);
  await write(scope);

  // Another window revokes the key while the copy is drawn: it goes off screen.
  const revoked = await drawn();
  await snapshots.purgeScope(scope);
  expect(revoked.startup.painted).toBe(false);

  await write(scope);
  const same = await drawn();
  expect(same.startup.keepsPreview(endpoint)).toBe(true);
  await same.connect();
  expect([same.startup.scope, same.startup.painted]).toEqual([scope, true]);

  // A new key made before the connection: the rows read under the old one are not shown under it.
  const replaced = await drawn();
  dropDeviceKey(key.id);
  const next = await deviceKey();
  await replaced.connect();
  expect([replaced.startup.scope, replaced.startup.painted]).toEqual([deviceScope(url, core, next.id), false]);
  for (const each of [revoked, same, replaced]) each.startup.stop();
});
