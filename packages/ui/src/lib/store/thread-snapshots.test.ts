import { afterEach, expect, test, vi } from 'vitest';
import { RpcErrorCode, type Thread, type ThreadSummary } from '@boite/contracts';
import { FakeClient } from '../fake-client';
import { Store } from '../store.svelte';
import { deviceScope, transcriptKey, IndexedSnapshotDb, MemorySnapshotDb, SNAPSHOT_READ_WAIT_MS, SNAPSHOT_WRITE_DELAY_MS, ThreadSnapshots, setThreadSnapshots } from '../thread-snapshots';
import { deviceKey, dropDeviceKey } from '../device-key';
import { removeEnvironment, upsertEnvironment } from '../endpoint-env';
import { storeEndpoint } from '../endpoint-storage';
import type { StoreContext } from './context';
import { DeviceSnapshots } from './device-snapshots';
import { projectThreadView } from '../project-thread-view.svelte';
import { WORK_STORAGE_KEY, work } from '../work-prefs.svelte';
import { StartupListState } from './startup-list.svelte';
import { summaryOf } from '../thread-rows';
import { unreachableFailure } from '../rpc-error';

type Params = { threadId?: string; after?: string };

let stores: Store[] = [];
let clients: FakeClient[] = [];
afterEach(() => {
  for (const store of stores) store.detach();
  for (const client of clients) client.close();
  stores = []; clients = [];
  setThreadSnapshots(undefined);
  localStorage.clear();
  work.load();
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
  expect(await snapshots.writeList('core-a', scope, snapshots.markList('core-a', scope, endpoint.url), list, () => true)).toBe(true);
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
    await vi.waitFor(() => expect(store.open).toHaveBeenCalledWith('gone', false, { restored: true }));
    await new Promise(resolve => setTimeout(resolve, 0));
    // Not on the copy's rows: the landing waits for the live lists.
    expect(store.openLanding).not.toHaveBeenCalled();
    startup.projectsLoaded();
    startup.threadsLoaded();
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
    expect(await snapshots.writeList(core, scope, snapshots.markList(core, scope, url), list, () => true)).toBe(true);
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
  expect(revoked.startup.identity).toBeNull();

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

async function tokenScope(url: string, token: string): Promise<string> {
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(JSON.stringify([url, token])));
  return 'token:' + Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
}

/** A Store's surface the startup list reads, with a client the test moves through its states. */
function startupHarness(core: string) {
  const client = { state: 'connecting', principal: 'owner', deviceId: null as string | null };
  const threads = { openGeneration: 0, clearStartup() {}, restoreStartup: vi.fn(() => true) };
  const store = {
    visible: true, page: 'chat', openThread: null, draft: null, principal: 'owner', core: null as { coreId: string } | null,
    projects: [] as unknown[], threads: [] as unknown[], collapsedProjects: [] as string[],
    open: vi.fn(async () => undefined), openLanding: vi.fn(async () => undefined), automatic: <T>(move: () => T) => move(),
  };
  const ctx = { clientGeneration: 1, client, store, threads, currentClient: (held: unknown) => held === client } as unknown as StoreContext;
  const hello = () => { client.state = 'ready'; store.core = { coreId: core }; };
  return { client, threads, store, startup: new StartupListState(ctx), hello };
}

test.each([false, true])('a copy read before hello that lands after live data, past the restore window, paints nothing: no rows, folds, open or history (dropped=%s)', async (dropped) => {
  let release!: () => void, started!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  const reading = new Promise<void>(resolve => { started = resolve; });
  class Held extends MemorySnapshotDb {
    hold = false;
    override async metas() { if (this.hold) { started(); await gate; } return super.metas(); }
  }
  const db = new Held();
  const snapshots = new ThreadSnapshots({ db, subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const endpoint = { url: 'https://a.example', token: 'key-a' };
  const scope = await tokenScope(endpoint.url, endpoint.token);
  const cachedRow = { id: 'cached', projectId: 'p', title: 'Cached', archived: false, updatedAt: 1 };
  const list = { principal: 'owner' as const, projects: [{ id: 'p', name: 'Cached project' }], threads: [cachedRow], history: [{ ...cachedRow, id: 'old', archived: true }], collapsed: [], open: 'cached' };
  expect(await snapshots.writeList('core-a', scope, snapshots.markList('core-a', scope, endpoint.url), list as never, () => true)).toBe(true);
  db.hold = true;
  const { client, store, threads, startup, hello } = startupHarness('core-a');
  startup.attach(endpoint, client as never, true, null);
  await reading;
  // Hello and the live lists come first, then maybe the socket drops and reconnects.
  hello();
  const live = [{ id: 'p', name: 'Live project' }];
  store.projects = live;
  startup.verify(client as never);
  startup.projectsLoaded();
  startup.threadsLoaded();
  const liveHistory = [{ ...cachedRow, id: 'live-old', archived: true }];
  startup.rememberHistory(['p'], liveHistory as never);
  if (dropped) client.state = 'connecting';
  await new Promise(resolve => setTimeout(resolve, SNAPSHOT_READ_WAIT_MS + 50));
  release();
  await new Promise(resolve => setTimeout(resolve, 50));
  expect(store.projects).toBe(live);
  expect(startup.painted).toBe(false);
  expect(startup.history).toEqual(liveHistory);
  expect(store.open).not.toHaveBeenCalled();
  expect(threads.restoreStartup).not.toHaveBeenCalled();
  startup.stop();
});

test('a refused credential purges what the live socket presented: the token a handover replaced, the key another window rotated', async () => {
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const core = 'a'.repeat(64), url = 'https://phone.example';
  const list = { principal: 'session' as const, projects: [], threads: [], collapsed: [], open: null };
  const write = async (scope: string) => {
    expect(await snapshots.writeList(core, scope, snapshots.markList(core, scope, url), list, () => true)).toBe(true);
  };
  const kept = async (scope: string) => (await snapshots.readList(scope, core)) !== undefined;

  // Handover: the device key is enrolled and the cache moves to it, while the socket still says the old token.
  const old = await deviceKey();
  const byToken = await tokenScope(url, 'old-token'), byKey = deviceScope(url, core, old.id);
  for (const scope of [byToken, byKey]) await write(scope);
  const handover = startupHarness(core);
  handover.hello();
  handover.client.deviceId = old.id;
  handover.startup.attach({ url, token: 'old-token' }, handover.client as never, false, null);
  handover.startup.credential({ url, token: '', paired: true, signs: core }, handover.client as never);
  await vi.waitFor(() => expect(handover.startup.scope).toBe(byKey));
  handover.startup.rejectCredential();
  await vi.waitFor(async () => expect(await kept(byToken)).toBe(false), { timeout: 1000 });
  expect(await kept(byKey)).toBe(true);
  handover.startup.stop();

  // Rotation: another window replaced the key this socket signed with before this window worked out its scope.
  dropDeviceKey(old.id);
  const next = await deviceKey();
  const byNext = deviceScope(url, core, next.id);
  await write(byNext);
  const rotated = startupHarness(core);
  rotated.client.deviceId = old.id;
  rotated.startup.attach({ url, token: '', signs: core }, rotated.client as never, false, null);
  await vi.waitFor(() => expect(rotated.startup.scope).toBe(byNext));
  rotated.startup.rejectCredential();
  await vi.waitFor(async () => expect(await kept(byKey)).toBe(false), { timeout: 1000 });
  expect(await kept(byNext)).toBe(true);
  rotated.startup.stop();

  // A grant still being traded presented nothing stable: its refusal purges nothing. Traded for a token, that token goes.
  const byGranted = await tokenScope(url, 'granted');
  await write(byGranted);
  const granted = startupHarness(core);
  granted.client.deviceId = next.id;
  granted.startup.attach({ url, token: '', grant: 'grant-secret' } as never, granted.client as never, false, null, core);
  granted.startup.rejectCredential();
  await new Promise(resolve => setTimeout(resolve, 50));
  expect(await kept(byNext)).toBe(true);
  granted.startup.stop();
  granted.startup.attach({ url, token: '', grant: 'grant-secret' } as never, granted.client as never, false, null);
  granted.startup.credential({ url, token: 'granted', paired: true }, granted.client as never, true);
  granted.startup.rejectCredential();
  await vi.waitFor(async () => expect(await kept(byGranted)).toBe(false), { timeout: 1000 });
  expect(await kept(byNext)).toBe(true);
  granted.startup.stop();
});

test.each(['cache', 'hello', 'lists'] as const)('a cached open thread the machine no longer has lands the boot on its usual draft, quietly, never in its gone project (%s first)', async (first) => {
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const backend = new FakeClient({ delayMs: 0, coreId: 'core-fixture' });
  await backend.connect();
  clients.push(backend);
  const [project] = await backend.call('projects.list', {});
  const listed = await backend.call('threads.list', {});
  const [row] = Array.isArray(listed) ? listed : (listed as { threads: ThreadSummary[] }).threads;
  // The copy's open thread, and its project, were deleted on the machine since.
  const gone = { ...row!, id: 'gone-thread', projectId: 'gone-project', parentThreadId: null, agentSessionId: undefined, archived: false };
  const endpoint = { url: 'https://boot.example', token: 'boot-key', paired: true };
  const scope = await tokenScope(endpoint.url, endpoint.token);
  const list = { principal: 'owner' as const, projects: [{ ...project!, id: 'gone-project' }], threads: [gone], collapsed: [], open: gone.id };
  expect(await snapshots.writeList('core-fixture', scope, snapshots.markList('core-fixture', scope, endpoint.url), list as never, () => true)).toBe(true);
  storeEndpoint(endpoint);
  // This device opens on its last project, which the copy says is the gone one.
  localStorage.setItem(WORK_STORAGE_KEY, JSON.stringify({ profile: 'developer', startIn: 'project' }));
  work.load();
  const store = new Store();
  localStorage.setItem('boite.lastProject.v1:' + JSON.stringify([endpoint.url, backend.core!.dataDir]), 'gone-project');
  stores.push(store);
  let answered = false, refused = false;
  if (first === 'hello') {
    const read = snapshots.readList.bind(snapshots);
    vi.spyOn(snapshots, 'readList').mockImplementation(async (...args) => {
      await vi.waitFor(() => expect(answered).toBe(true));
      return read(...args);
    });
  }
  class BootSocket {
    onopen: (() => void) | null = null;
    onmessage: ((event: { data: string }) => void) | null = null;
    onclose: ((event: { code: number }) => void) | null = null;
    onerror: (() => void) | null = null;
    constructor() { queueMicrotask(() => this.onopen?.()); }
    send(raw: string) {
      const frame = JSON.parse(raw) as { id: number; method: never; params: never };
      const reply = () => void backend.call(frame.method, frame.params).then((result) => {
        const answer = frame.method === 'hello' ? { core: backend.core, principal: 'owner' } : result;
        if (frame.method === 'hello') answered = true;
        this.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', id: frame.id, result: answer }) });
      }, (error: { code?: number; message?: string }) => {
        this.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', id: frame.id, error: { code: error.code ?? RpcErrorCode.Internal, message: String(error.message) } }) });
        refused ||= String(error.message).includes(gone.id);
      });
      // Cache first: the machine answers once the copy is on screen, its open thread shown from it.
      // Lists late: they answer only once the machine refused the copy's open thread, its rows still the copy's.
      const held = () => first !== 'hello' && frame.method === 'hello' && store.openThread?.id !== gone.id ||
        first === 'lists' && (frame.method === 'projects.list' || String(frame.method).startsWith('threads.list')) && !refused;
      const go = () => held() ? setTimeout(go, 5) : reply();
      go();
    }
    close() { this.onclose?.({ code: 1000 }); }
  }
  vi.stubGlobal('WebSocket', BootSocket);
  await store.boot();
  expect(store.connection).toBe('ready');
  expect(store.openThread).toBeNull();
  expect(store.error).toBeNull();
  expect(store.draft).not.toBeNull();
  expect(store.draft?.projectId).not.toBe('gone-project');
});

test.each(['untouched', 'moved'] as const)('a copy read in the window after hello brings back the groups of projects still listed, unless the layout moved meanwhile (%s)', async (user) => {
  let release!: () => void, started!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  const reading = new Promise<void>(resolve => { started = resolve; });
  class Held extends MemorySnapshotDb {
    hold = false;
    override async metas() { if (this.hold) { started(); await gate; } return super.metas(); }
  }
  const db = new Held();
  const snapshots = new ThreadSnapshots({ db, subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const endpoint = { url: 'https://a.example', token: 'key-a' };
  const scope = await tokenScope(endpoint.url, endpoint.token);
  const key = (id: string) => JSON.stringify([endpoint.url, id]);
  const folds = { working: false, paused: false, idle: true, archived: true };
  const layout = { groups: { working: [key('p'), key('gone')], done: [], archived: [], quiet: [] }, folds, recent: { working: true, archived: false } };
  const list = { principal: 'owner' as const, projects: [{ id: 'p', name: 'P' }, { id: 'gone', name: 'Gone' }], threads: [], collapsed: [], open: null, layout };
  expect(await snapshots.writeList('core-a', scope, snapshots.markList('core-a', scope, endpoint.url), list as never, () => true)).toBe(true);
  projectThreadView.restore(new Set([key('p'), key('gone')]));
  projectThreadView.resetFolds();
  db.hold = true;
  const { client, store, startup, hello } = startupHarness('core-a');
  startup.attach(endpoint, client as never, true, null);
  await reading;
  // Hello and the live projects come first: the project the copy calls gone is no longer listed.
  hello();
  store.projects = [{ id: 'p', name: 'P' }];
  startup.projectsLoaded();
  startup.verify(client as never);
  if (user === 'moved') projectThreadView.toggleFold('idle');
  const now = { folds: { ...projectThreadView.folds }, recent: { ...projectThreadView.recent } };
  release();
  await new Promise(resolve => setTimeout(resolve, 50));
  expect(projectThreadView.working).toEqual(user === 'untouched' ? [key('p')] : []);
  expect({ folds: { ...projectThreadView.folds }, recent: { ...projectThreadView.recent } }).toEqual(user === 'untouched' ? { folds, recent: layout.recent } : now);
  startup.stop();
  projectThreadView.resetFolds();
});

test('a copy painted before the client keeps its open thread through attach: the hello reopen of it goes quietly', async () => {
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const endpoint = { url: 'http://127.0.0.1:4100', token: 'local-key', local: true };
  const scope = await tokenScope('local', endpoint.token);
  const row = { id: 'cached', projectId: 'p', title: 'Cached', archived: false, updatedAt: 1 };
  const list = { principal: 'owner' as const, projects: [{ id: 'p', name: 'P' }], threads: [row], collapsed: [], open: 'cached' };
  expect(await snapshots.writeList('core-a', scope, snapshots.markList('core-a', scope, 'local'), list as never, () => true)).toBe(true);
  const { client, store, threads, startup } = startupHarness('core-a');
  startup.previewLocal(endpoint, null);
  await vi.waitFor(() => expect(threads.restoreStartup).toHaveBeenCalledWith('cached'));
  startup.attach(endpoint, client as never, true, null);
  await startup.reopen('cached');
  expect(store.open).toHaveBeenCalledWith('cached', false, { requests: false, listed: true, restored: true });
  startup.stop();
});

test.each([false, true])('a thread a link names is never opened as the copy\'s own: gone, it says so (ready=%s)', async (ready) => {
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const endpoint = { url: 'https://a.example', token: 'key-a' };
  const scope = await tokenScope(endpoint.url, endpoint.token);
  const row = { id: 'linked', projectId: 'p', title: 'Linked', archived: false, updatedAt: 1 };
  const list = { principal: 'owner' as const, projects: [{ id: 'p', name: 'P' }], threads: [row], collapsed: [], open: null };
  expect(await snapshots.writeList('core-a', scope, snapshots.markList('core-a', scope, endpoint.url), list as never, () => true)).toBe(true);
  const { client, store, threads, startup, hello } = startupHarness('core-a');
  if (ready) hello();
  startup.attach(endpoint, client as never, true, 'linked');
  if (ready) {
    await vi.waitFor(() => expect(store.open).toHaveBeenCalledWith('linked', false, { restored: false }));
  } else {
    await vi.waitFor(() => expect(threads.restoreStartup).toHaveBeenCalledWith('linked'));
    hello();
    await startup.reopen('linked');
    expect(store.open).toHaveBeenCalledWith('linked', false, { requests: false, listed: true, restored: false });
  }
  startup.stop();
});

test('a machine off at launch opens any of its recent conversations from this device under the cached identity, read-only, until a purge takes them', async () => {
  // A slow device: a decryption past the 250 ms an open that may ask the machine waits for.
  let slow = 0;
  const subtle = new Proxy(crypto.subtle, { get: (target, name) => name === 'decrypt'
    ? async (...args: Parameters<SubtleCrypto['decrypt']>) => { if (slow) await new Promise(resolve => setTimeout(resolve, slow)); return target.decrypt(...args); }
    : (Reflect.get(target, name) as (...args: unknown[]) => unknown).bind(target) });
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle });
  setThreadSnapshots(snapshots);
  const machine = 'core-off', endpoint = { url: 'https://off.example', token: 'key-off' };
  const scope = await tokenScope(endpoint.url, endpoint.token);
  // What an earlier visit left on this device: the list, which named `t-descriptors` open, and a page of another conversation.
  const source = new FakeClient({ delayMs: 0, coreId: machine, principal: 'session' });
  await source.connect();
  clients.push(source);
  const projects = await source.call('projects.list', {});
  const [opened, other] = await Promise.all(['t-descriptors', 't-trace'].map(threadId => source.call('threads.get', { threadId })));
  const list = { principal: 'session' as const, projects, threads: [opened!, other!].map(summaryOf), collapsed: [], open: opened!.id };
  expect(await snapshots.writeList(machine, scope, snapshots.markList(machine, scope, endpoint.url), list, () => true)).toBe(true);
  const key = transcriptKey(other!.id, scope);
  const page = new TextEncoder().encode(JSON.stringify({ thread: other, after: null }));
  expect(await snapshots.writePrepared(machine, key, snapshots.mark(machine, key, endpoint.url), page, () => true)).toBe(true);

  // The app starts again with the machine off: no client ever answers.
  const store = new Store();
  stores.push(store);
  store.visible = true;
  // A socket that never reached the machine is no alarm while its copy is read or shown; with no copy left, it is.
  slow = 400;
  const drawing = store.previewEndpoint(endpoint);
  store.reportError(unreachableFailure('unreachable'));
  expect(store.errorSeverity).toBe('minor');
  expect(await drawing).toBe(true);
  slow = 0;
  expect(store.errorSeverity).toBe('minor');
  // The copy's own word for who this device is there: a paired device's screens, not the owner's.
  expect(store.owner).toBe(false);
  expect(store.offlineCopy).toBe(true);
  // Read-only at once; the notice only once a machine that answers would have said hello.
  expect(store.offlineCopyNotice).toBe(false);
  slow = 400;
  await store.open(other!.id);
  // The machine list attaches its client while the page is still being read; the machine has not answered.
  const late = new FakeClient({ delayMs: 0, coreId: machine, principal: 'session' });
  clients.push(late);
  store.attach(late, true);
  await until(() => (store.openThread?.messages.length ?? 0) > 0);
  await until(() => store.offlineCopyNotice);
  expect(store.openThread!.id).toBe(other!.id);
  expect(store.openThread!.messages.map(message => message.id)).toEqual(other!.messages.map(message => message.id));

  // Unlinking the machine purges its address: what it showed goes with its snapshots.
  await snapshots.purgeUrl(endpoint.url);
  expect(store.offlineCopy).toBe(false);
  expect(store.openThread).toBeNull();
  expect(store.threads).toEqual([]);
  expect(await snapshots.read(machine, other!.id, scope)).toBeUndefined();
  expect(store.errorSeverity).toBe('major');
});
