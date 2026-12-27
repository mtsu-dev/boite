import { afterEach, expect, onTestFinished, test, vi } from 'vitest';
import { proxyRevision } from './proxy-revision';
import { RpcErrorCode, type Account, type ModelInfo, type Thread, type ThreadSummary } from '@boite/contracts';
import { FakeClient } from '../fake-client';
import { Store } from '../store.svelte';
import { Workspace } from '../workspace.svelte';
import { deviceScope, IndexedSnapshotDb, MemorySnapshotDb, SNAPSHOT_READ_WAIT_MS, SNAPSHOT_WRITE_DELAY_MS, ThreadSnapshots, setThreadSnapshots, transcriptKey } from '../thread-snapshots';
import { deviceKey, dropDeviceKey } from '../device-key';
import { readEnvironments, removeEnvironment, upsertEnvironment } from '../endpoint-env';
import { storeEndpoint } from '../endpoint-storage';
import type { StoreContext } from './context';
import { DeviceSnapshots } from './device-snapshots';
import { categorize } from '../project-categories.svelte';
import { projectThreadView } from '../project-thread-view.svelte';
import { WORK_STORAGE_KEY, work } from '../work-prefs.svelte';
import { StartupListState } from './startup-list.svelte';
import { summaryOf } from '../thread-rows';
import { unreachableFailure } from '../rpc-error';
import { experimentOn } from '../experiments.svelte';
import { chipChoice } from '../composer-choice';
import { FAVORITES_CACHE_KEY, modelFavorites } from '../model-favorites.svelte';
import { FAVORITES_KEY } from '../model-order';
import { setExperiment } from '../experiments';

type Params = { threadId?: string; after?: string };

let stores: Store[] = [];
let clients: FakeClient[] = [];
afterEach(() => {
  const connections = new Set([...stores.map(store => store.client), ...clients]);
  for (const store of stores) store.detach();
  for (const client of connections) client?.close();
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
  // Navigation stays pending, but the network loader must not flash over a device read.
  expect(second.store.loadingThreadId).toBe('t-descriptors');
  expect(second.store.showThreadLoading).toBe(false);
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

test('a device miss reveals the loader while the machine is still answering', async () => {
  let release!: () => void;
  const { store } = await load(new Promise<void>(resolve => { release = resolve; }));
  vi.spyOn(DeviceSnapshots.prototype, 'mayHold').mockReturnValue(true);
  vi.spyOn(DeviceSnapshots.prototype, 'read').mockResolvedValue(undefined);
  const opening = store.open('t-descriptors');
  try {
    expect(store.showThreadLoading).toBe(false);
    await until(() => store.showThreadLoading);
    expect(store.loadingThreadId).toBe('t-descriptors');
  } finally {
    release();
    await opening;
  }
  expect(store.showThreadLoading).toBe(false);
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
  removeEnvironment(url);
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
  const ctx = { store: { core: { coreId: 'core-a' }, principal: 'owner' }, connection: { endpointUrl: null, startup: { hasProvisionalPage: () => false } } } as unknown as StoreContext;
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
  const ctx = { store: { core: { coreId: 'core-a' }, principal: 'owner' }, connection: { endpointUrl: null, startup: { hasProvisionalPage: () => false } } } as unknown as StoreContext;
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
    get connection() { return client.state; },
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

test('a launch that holds the page longer than it waits for its copy still asks from it', async () => {
  let release!: () => void, started!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  const reading = new Promise<void>(resolve => { started = resolve; });
  class Held extends MemorySnapshotDb {
    hold = false;
    override async metas() { if (this.hold) { started(); await gate; } return super.metas(); }
  }
  const db = new Held(), snapshots = new ThreadSnapshots({ db, subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const endpoint = { url: 'https://a.example', token: 'key-a' }, scope = await tokenScope(endpoint.url, endpoint.token);
  const since = { cursor: { run: 'journal', seq: 7 }, version: '1.0.0', whole: 1 };
  const list = { principal: 'owner' as const, projects: [], threads: [], collapsed: [], open: null, since };
  expect(await snapshots.writeList('core-a', scope, snapshots.markList('core-a', scope, endpoint.url), list, () => true)).toBe(true);
  db.hold = true;
  const { client, store, startup } = startupHarness('core-a');
  startup.attach(endpoint, client as never, true, null);
  await reading;
  client.state = 'ready';
  store.core = { coreId: 'core-a', version: '1.0.0' } as never;
  const kept = startup.keptList();
  // The first picture is built meanwhile, and the read, which waited behind it, ends right after.
  for (const until = performance.now() + SNAPSHOT_READ_WAIT_MS + 50; performance.now() < until;);
  setTimeout(release, 20);
  expect((await kept)?.since).toEqual(since);
  startup.stop();
});

test('purging a startup copy after key handover removes the rows painted under the old token', async () => {
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const core = 'a'.repeat(64), url = 'https://phone.example';
  const endpoint = { url, token: 'old-token', paired: true };
  const byToken = await tokenScope(url, endpoint.token);
  const key = await deviceKey();
  const byDevice = deviceScope(url, core, key.id);
  const projects = [{ id: 'p', name: 'Cached project' }, { id: 'confirmed', name: 'Project answered by the core' }];
  const groups = projects.map(project => JSON.stringify([url, project.id]));
  const list = { principal: 'owner' as const, projects, threads: [], collapsed: [], open: null,
    layout: { groups: { working: groups, done: [], archived: [], quiet: [] } } };
  for (const scope of [byToken, byDevice]) {
    expect(await snapshots.writeList(core, scope, snapshots.markList(core, scope, url), list as never, () => true)).toBe(true);
  }
  const { client, store, startup, hello } = startupHarness(core);
  try {
    startup.attach(endpoint, client as never, true, null);
    await vi.waitFor(() => expect(store.projects).toEqual(projects));
    hello();
    startup.verify(client as never);
    startup.heard('projects', 'confirmed');
    startup.credential({ url, token: '', paired: true, signs: core }, client as never);
    await vi.waitFor(() => expect(startup.scope).toBe(byDevice));

    await snapshots.purgeScope(byToken);

    expect(store.projects).toEqual([projects[1]]);
    expect(projectThreadView.working.filter(group => groups.includes(group))).toEqual([groups[1]]);
    expect(startup.scope).toBe(byDevice);
    expect(await snapshots.readList(byDevice, core)).toBeDefined();
  } finally {
    projectThreadView.restore(new Set(groups));
    startup.stop();
  }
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
  // Saved before the Mochis category and Hidden until later existed: the restore leaves those folds as they start.
  expect({ folds: { ...projectThreadView.folds }, recent: { ...projectThreadView.recent } }).toEqual(user === 'untouched' ? { folds: { ...folds, mochis: true }, recent: { ...layout.recent, snoozed: false } } : now);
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

test.each([false, true])('a thread a link names is never opened as the copy\'s own: gone, it says so, and read after hello it is the boot\'s (ready=%s)', async (ready) => {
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
    // Read after hello, the copy leaves the link to the boot, which opens it on its page and says if it is gone.
    await startup.finishRestore();
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(store.open).not.toHaveBeenCalled();
    expect(threads.restoreStartup).not.toHaveBeenCalled();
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
  const at = Date.now() - 60_000;
  const list = { principal: 'session' as const, at, projects, threads: [opened!, other!].map(summaryOf), collapsed: [], open: opened!.id };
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
  expect(store.copyAsOf(other!.id)).toBe(at);

  // Unlinking the machine purges its address: what it showed goes with its snapshots.
  await snapshots.purgeUrl(endpoint.url);
  expect(store.offlineCopy).toBe(false);
  expect(store.openThread).toBeNull();
  expect(store.threads).toEqual([]);
  expect(await snapshots.read(machine, other!.id, scope)).toBeUndefined();
  expect(store.errorSeverity).toBe('major');
});

/** The page's socket, answered by `backend`; a frame waits while `held` says so. Answers the methods answered; `asked` gets each frame sent. */
function stubSocket(backend: FakeClient, held: (method: string, params: Record<string, unknown>) => boolean, asked: { method: string; params: Record<string, unknown> }[] = [],
  pushed: { event?: (method: string, params: unknown) => void; core?: unknown; drop?: () => void } = {}, principal: 'owner' | 'session' = 'owner'): string[] {
  const answered: string[] = [];
  class BootSocket {
    onopen: (() => void) | null = null;
    onmessage: ((event: { data: string }) => void) | null = null;
    onclose: ((event: { code: number }) => void) | null = null;
    onerror: (() => void) | null = null;
    /** A closed or dropped socket stops retrying the frames it held, as a real one stops answering. */
    #closed = false;
    constructor() {
      queueMicrotask(() => this.onopen?.());
      pushed.event = (method, params) => this.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', method, params }) });
      pushed.drop = () => { this.#closed = true; this.onclose?.({ code: 1006 }); };
    }
    send(raw: string) {
      const frame = JSON.parse(raw) as { id: number; method: string; params: Record<string, unknown> };
      asked.push(frame);
      const reply = () => void backend.call(frame.method as never, frame.params as never).then((result) => {
        answered.push(frame.method);
        const answer = frame.method === 'hello' ? { core: pushed.core ?? backend.core, principal } : result;
        this.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', id: frame.id, result: answer }) });
      }, (error: { code?: number; message?: string }) => {
        this.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', id: frame.id, error: { code: error.code ?? RpcErrorCode.Internal, message: String(error.message) } }) });
      });
      const go = () => this.#closed ? undefined : held(frame.method, frame.params ?? {}) ? setTimeout(go, 5) : reply();
      go();
    }
    close() { this.#closed = true; this.onclose?.({ code: 1000 }); }
  }
  vi.stubGlobal('WebSocket', BootSocket);
  return answered;
}

/** A machine this device reached at `url`, its startup list written as the last visit left it. */
async function returning(options: ConstructorParameters<typeof FakeClient>[0] = {}, url = 'https://boot.example') {
  const db = new MemorySnapshotDb();
  const snapshots = new ThreadSnapshots({ db, subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const backend = new FakeClient({ delayMs: 0, coreId: 'core-fixture', ...options });
  await backend.connect();
  clients.push(backend);
  const endpoint = { url, token: 'boot-key', paired: true };
  const scope = await tokenScope(endpoint.url, endpoint.token);
  const projects = await backend.call('projects.list', {});
  const listed = await backend.call('threads.list', {});
  const threads = Array.isArray(listed) ? listed : (listed as { threads: ThreadSummary[] }).threads;
  const { coreId, hostname, dataDir, channel } = backend.core!;
  const write = async (list: Record<string, unknown>) => {
    const full = { principal: 'owner', projectIdentity: { hostname, dataDir, channel }, projects, threads, collapsed: [], open: null, ...list };
    expect(await snapshots.writeList(coreId!, scope, snapshots.markList(coreId!, scope, endpoint.url), full as never, () => true)).toBe(true);
  };
  storeEndpoint(endpoint);
  const store = new Store();
  stores.push(store);
  return { db, snapshots, backend, endpoint, scope, projects, threads, write, store };
}

/** Page-side of the sidebar: the project ids each category of these machines draws, those in none under ''. */
function drawn(...listed: Store[]): Record<string, string[]> {
  const { categories, loose } = categorize(listed.flatMap(store => store.projects.map(project => ({ machine: { id: store.endpointUrl ?? '', label: '', store }, project }))), listed);
  return Object.fromEntries([...categories.map(group => [group.name, group.entries] as const), ['', loose] as const].map(([name, entries]) => [name, entries.map(entry => entry.project.id)]));
}

test('a machine off at launch keeps its projects in their categories, until a purge takes both', async () => {
  const { store, backend, endpoint, scope, snapshots } = await returning();
  const { id: focus } = await backend.call('projects.addCategory', { name: 'Focus' });
  await backend.call('projects.addCategory', { name: 'Later' });
  await backend.call('projects.setCategory', { projectId: 'p-boite', categoryId: focus });
  const pushed: Parameters<typeof stubSocket>[3] = {};
  // The categories answer after the lists the copy waits for: the copy is written again with them.
  let hold = true;
  stubSocket(backend, method => method === 'projects.categories' && hold, [], pushed);
  await store.boot();
  const kept = async () => (await snapshots.readList(scope, backend.core!.coreId!))?.list;
  await vi.waitFor(async () => expect(await kept()).toBeDefined(), { timeout: 3000 });
  hold = false;
  const placed = { Focus: ['p-boite'], Later: [], '': ['p-notes'] };
  await vi.waitFor(() => expect(drawn(store)).toEqual(placed));
  await vi.waitFor(async () => expect((await kept())?.categories?.map(each => each.name)).toEqual(['Focus', 'Later']), { timeout: 3000 });
  store.client!.close();
  store.detach();

  // The next launch finds the machine off.
  const off = new Store();
  stores.push(off);
  expect(await off.previewEndpoint(endpoint)).toBe(true);
  expect(off.client).toBeNull();
  expect(drawn(off)).toEqual(placed);

  await snapshots.purgeScope(scope);
  expect([off.projects, off.projectCategories]).toEqual([[], []]);
});

test('a category renamed or deleted while the app was closed leaves with the machine\'s own answer, not before', async () => {
  const { store, backend, write, projects } = await returning();
  const { id: focus } = await backend.call('projects.addCategory', { name: 'Focus' });
  await write({ projects: projects.map(project => project.id === 'p-boite' ? { ...project, category: focus } : project), categories: [{ id: focus, name: 'Old focus' }, { id: 'cat_gone', name: 'Gone' }] });
  await backend.call('projects.setCategory', { projectId: 'p-boite', categoryId: focus });
  let hold = true;
  stubSocket(backend, method => method === 'hello' ? !store.startupListPainted : method === 'projects.categories' && hold);
  await store.boot();
  expect(drawn(store)).toEqual({ 'Old focus': ['p-boite'], Gone: [], '': ['p-notes'] });
  hold = false;
  await vi.waitFor(() => expect(drawn(store)).toEqual({ Focus: ['p-boite'], '': ['p-notes'] }));
});

test('rows agents keep changing are written seldom, at once when what the copy opens on changes or the page is hidden', async () => {
  const { snapshots, store, scope, backend, threads } = await returning();
  const pushed: Parameters<typeof stubSocket>[3] = {};
  stubSocket(backend, () => false, [], pushed);
  const writes = vi.spyOn(snapshots, 'writeList');
  await store.boot();
  await vi.waitFor(() => expect(writes).toHaveBeenCalled(), { timeout: 3000 });
  // What the start still says of itself has been written too.
  let count = 0;
  await vi.waitFor(async () => { count = writes.mock.calls.length; await new Promise(resolve => setTimeout(resolve, 600)); expect(writes).toHaveBeenCalledTimes(count); }, { timeout: 5000 });
  const kept = async () => (await snapshots.readList(scope, backend.core!.coreId!))?.list;
  const [open, other] = threads.filter(row => !row.archived && !row.parentThreadId);
  const rename = (title: string) => pushed.event!('thread.updated', { ...other!, title });
  for (let at = 0; at < 20; at++) { rename(`Step ${at}`); await new Promise(resolve => setTimeout(resolve, 40)); }
  expect(writes).toHaveBeenCalledTimes(count);
  // Another conversation is what the next launch opens on: written now, with those rows.
  await store.open(open!.id);
  await vi.waitFor(async () => expect((await kept())?.open).toBe(open!.id), { timeout: 3000 });
  expect((await kept())!.threads.find(row => row.id === other!.id)?.title).toBe('Step 19');
  await vi.waitFor(async () => { count = writes.mock.calls.length; await new Promise(resolve => setTimeout(resolve, 600)); expect(writes).toHaveBeenCalledTimes(count); }, { timeout: 5000 });
  rename('Before the phone is put away');
  await vi.waitFor(() => expect(store.rowOf(other!.id)?.title).toBe('Before the phone is put away'));
  // Its machine was lost an hour ago: the copy is as of what it said last.
  const heard = Date.now(), clock = vi.spyOn(Date, 'now').mockReturnValue(heard + 3_600_000), lost = vi.spyOn(store, 'connection', 'get').mockReturnValue('connecting');
  onTestFinished(() => { clock.mockRestore(); lost.mockRestore(); });
  const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
  onTestFinished(() => hidden.mockRestore());
  document.dispatchEvent(new Event('visibilitychange'));
  await vi.waitFor(async () => expect((await kept())!.threads.find(row => row.id === other!.id)?.title).toBe('Before the phone is put away'));
  expect((await kept())!.at).toBeLessThanOrEqual(heard);
});

test.each(['early', 'late'] as const)('a launch whose copy held the whole list asks only what changed since (%s cache)', async (cache) => {
  const { threads, write, store, backend, snapshots } = await returning();
  const { cursor } = await backend.call('threads.listChanges', {});
  const [pinned, gone] = threads.filter(row => !row.archived && !row.parentThreadId && !row.pinned);
  const archived = { ...threads[0]!, id: 't-archived', archived: true };
  await write({ since: { cursor, version: backend.core!.version, whole: Date.now() }, threads: [...threads, archived] });
  await backend.call('threads.pin', { threadId: pinned!.id, pinned: true });
  await backend.call('threads.archive', { threadId: gone!.id, archived: true });
  const asked: { method: string; params: Record<string, unknown> }[] = [];
  let answered = false;
  if (cache === 'late') {
    const read = snapshots.readList.bind(snapshots);
    vi.spyOn(snapshots, 'readList').mockImplementation(async (...args) => {
      await vi.waitFor(() => expect(answered).toBe(true));
      return read(...args);
    });
  }
  const said = stubSocket(backend, method => method === 'hello' && cache === 'early' && !store.startupListPainted, asked);
  void vi.waitFor(() => expect(said).toContain('hello')).then(() => { answered = true; });
  await store.boot();
  expect(store.startupListPainted).toBe(cache === 'early');
  expect(asked.filter(({ method }) => method.startsWith('threads.list')).map(({ params }) => params.since)).toEqual([cursor]);
  expect(store.threads.map(row => row.id).sort()).toEqual((await backend.call('threads.list', {})).map(row => row.id).sort());
  expect(store.rowOf(pinned!.id)?.pinned).toBe(true);
});

test.each(['of another version', 'purged meanwhile'] as const)('a launch whose copy is %s reads the whole list', async (why) => {
  const { threads, write, store, backend, snapshots, scope } = await returning();
  const { cursor } = await backend.call('threads.listChanges', {});
  await write({ since: { cursor, version: why === 'of another version' ? 'older' : backend.core!.version, whole: Date.now() } });
  const asked: { method: string; params: Record<string, unknown> }[] = [];
  let purged = false;
  const said = stubSocket(backend, method => method === 'hello' ? !store.startupListPainted : method === 'threads.listChanges' && why === 'purged meanwhile' && !purged, asked);
  const booting = store.boot();
  if (why === 'purged meanwhile') {
    await vi.waitFor(() => expect(asked.some(({ method }) => method === 'threads.listChanges')).toBe(true));
    await snapshots.purgeScope(scope);
    purged = true;
  }
  await booting;
  await vi.waitFor(() => expect(said).toContain('threads.listChanges'));
  await vi.waitFor(() => expect(store.threads).toHaveLength(threads.length));
  expect(asked.filter(({ method }) => method === 'threads.listChanges').at(-1)!.params.since).toBeUndefined();
});

test('a copy last read whole two days ago launches on its changes, then is read whole: a row gone wrong is put right', async () => {
  const { threads, write, store, backend, scope, snapshots } = await returning();
  const { cursor } = await backend.call('threads.listChanges', {});
  const wrong = threads.find(row => !row.archived && !row.parentThreadId)!, whole = Date.now() - 2 * 24 * 60 * 60 * 1000;
  await write({ since: { cursor, version: backend.core!.version, whole }, threads: threads.map(row => row === wrong ? { ...row, title: 'Not its title' } : row) });
  const asked: { method: string; params: Record<string, unknown> }[] = [];
  stubSocket(backend, method => method === 'hello' && !store.startupListPainted, asked);
  await store.boot();
  expect(store.rowOf(wrong.id)?.title).toBe('Not its title');
  const reads = () => asked.filter(({ method }) => method.startsWith('threads.list')).map(({ params }) => params.since);
  await vi.waitFor(() => expect(store.rowOf(wrong.id)?.title).toBe(wrong.title), 8000);
  expect(reads()).toEqual([cursor, undefined]);
  // The copy written after it says when, so the next launch does not read it whole again.
  await vi.waitFor(async () => expect((await snapshots.readList(scope, backend.core!.coreId!))!.list.since!.whole).toBeGreaterThan(whole), 8000);
});

test('a refused archive saves the copy again, with the conversation back in it', async () => {
  const { snapshots, store, scope, backend, threads } = await returning();
  let answer!: () => void;
  const link = new Promise<void>(resolve => { answer = resolve; });
  const call = backend.call.bind(backend);
  vi.spyOn(backend, 'call').mockImplementation((async (method: string, params: never) => {
    if (method !== 'threads.archive') return call(method as never, params);
    await link;
    throw new Error('Archive refused');
  }) as typeof backend.call);
  stubSocket(backend, () => false);
  await store.boot();
  const kept = async () => (await snapshots.readList(scope, backend.core!.coreId!))?.list.threads.map(row => row.id);
  const { id } = threads.find(row => !row.archived && !row.parentThreadId && !row.pinned && row.id !== store.openThread?.id)!;
  const archiving = store.archive(id);
  store.rememberStartupList();
  await vi.waitFor(async () => expect(await kept()).not.toContain(id), 5000);
  answer();
  await archiving;
  await vi.waitFor(async () => expect(await kept()).toContain(id), 5000);
});

test('a project folded while hello is held stays folded across it', async () => {
  const { projects, write, store, backend } = await returning();
  await write({});
  let hello = false;
  stubSocket(backend, method => method === 'hello' && !hello);
  const booting = store.boot();
  await vi.waitFor(() => expect(store.startupListPainted).toBe(true));
  const project = projects.find(row => row.kind !== 'drafts')!;
  expect(store.isCollapsed(project.id)).toBe(false);
  store.toggleProject(project.id);
  hello = true;
  await booting;
  expect(store.connection).toBe('ready');
  expect(store.isCollapsed(project.id)).toBe(true);
});

test.each(['active', 'archived'] as const)('selecting a cached %s row before hello reads its saved transcript', async (kind) => {
  const { snapshots, backend, endpoint, scope, threads, write, store } = await returning();
  const threadId = 't-descriptors';
  const machine = backend.core!.coreId!;
  if (kind === 'archived') await backend.call('threads.archive', { threadId, archived: true });
  const thread = await backend.call('threads.get', { threadId });
  const key = transcriptKey(threadId, scope);
  expect(await snapshots.writePrepared(machine, key, snapshots.mark(machine, key, endpoint.url),
    new TextEncoder().encode(JSON.stringify({ thread, after: null })), () => true)).toBe(true);
  await write(kind === 'active' ? {} : {
    threads: threads.filter(row => row.id !== threadId),
    history: [{ ...threads.find(row => row.id === threadId)!, archived: true }],
  });

  let hello = false;
  stubSocket(backend, method => method === 'hello' && !hello);
  const boot = store.boot();
  try {
    await vi.waitFor(() => expect(store.startupListPainted).toBe(true));
    await store.open(threadId);
    await vi.waitFor(() => expect(store.openThread?.messages.map(message => message.id)).toEqual(thread.messages.map(message => message.id)));
    expect(store.openThread?.archived).toBe(kind === 'archived');
  } finally {
    hello = true;
    await boot;
  }
});

test.each(['said hello', 'before hello', 'transcript only', 'also open as another machine'] as const)('removing the shell machine after its port changed deletes every copy of its core and its key, no other machine\'s (%s)', async (moment) => {
  const { db, snapshots, endpoint, store, backend } = await returning({}, 'http://127.0.0.1:4101');
  const old = 'http://127.0.0.1:4100', core = 'core-fixture';
  const list = { principal: 'owner' as const, projects: [], threads: [], collapsed: [], open: null };
  // The copies written at the old port: under this token, and under an older one of the same core.
  const scope = await tokenScope('local', endpoint.token), older = await tokenScope('local', 'older-key');
  const other = await tokenScope('https://other.example', 'other-key');
  const lan = 'https://lan.example', lanScope = await tokenScope(lan, 'lan-key');
  const sharedCore = moment === 'also open as another machine';
  for (const [machine, at, url] of [[core, scope, old], [core, older, old], ['core-other', other, 'https://other.example']] as const) {
    if (moment === 'transcript only' && at === scope) continue;
    expect(await snapshots.writeList(machine, at, snapshots.markList(machine, at, url), list, () => true)).toBe(true);
  }
  const threadId = 't-descriptors';
  const key = transcriptKey(threadId, scope);
  const thread = await backend.call('threads.get', { threadId });
  expect(await snapshots.writePrepared(core, key, snapshots.mark(core, key, old),
    new TextEncoder().encode(JSON.stringify({ thread, after: null })), () => true)).toBe(true);
  expect((await db.machine(core))?.urls).toEqual([old]);
  if (sharedCore) {
    expect(await snapshots.writeList(core, scope, snapshots.markList(core, scope, endpoint.url), list, () => true)).toBe(true);
    expect(await snapshots.writeList(core, lanScope, snapshots.markList(core, lanScope, lan), list, () => true)).toBe(true);
    expect((await db.machine(core))?.urls).toEqual([old, endpoint.url, lan]);
  }
  let hello = moment !== 'before hello' && moment !== 'transcript only';
  stubSocket(backend, method => method === 'hello' && !hello);
  const connecting = store.connectEndpoint({ ...endpoint, local: true });
  try {
    if (hello) await connecting;
    expect(store.core?.coreId).toBe(hello ? core : undefined);
    const workspace = new Workspace();
    const shared = { id: lan, label: 'Same computer', store: { core: { coreId: core } } as unknown as Store };
    workspace.machines = [{ id: endpoint.url, label: 'This computer', store }, ...(sharedCore ? [shared] : [])];
    upsertEnvironment(endpoint);
    await workspace.remove(endpoint.url);
    expect(workspace.machines).toEqual(sharedCore ? [shared] : []);
    expect(readEnvironments().some(saved => saved.url === endpoint.url)).toBe(false);
    await vi.waitFor(async () => expect(await snapshots.readList(scope)).toBeUndefined());
    await vi.waitFor(async () => expect(await snapshots.read(core, threadId, scope)).toBeUndefined());
    if (sharedCore) {
      // Another connection still opens that core: only this credential's copy goes.
      await snapshots.purgeMachine('none');
      expect(await snapshots.readList(lanScope, core)).toBeDefined();
      expect(await snapshots.readList(older, core)).toBeDefined();
    } else {
      await vi.waitFor(async () => expect(await db.machine(core)).toBeUndefined());
      expect(await snapshots.readList(older)).toBeUndefined();
    }
    expect(await snapshots.readList(other, 'core-other')).toBeDefined();
  } finally {
    hello = true;
    store.client?.close();
    await connecting.catch(() => undefined);
  }
});

test.each(['navigation', 'handover'] as const)('a revoked transcript painted during %s cannot survive or be written under a new key', async mode => {
  const coreId = 'c'.repeat(64), principal = mode === 'handover' ? 'session' : 'owner';
  const { write, store, backend, snapshots, endpoint, scope } = await returning({ coreId });
  const threadId = 't-descriptors';
  const thread = await backend.call('threads.get', { threadId, sync: true });
  const cached = { ...thread, messages: thread.messages.map(message => ({ ...message, parts: [{ type: 'text', text: 'Cached transcript' }] })) };
  const key = transcriptKey(threadId, scope);
  await snapshots.writePrepared(coreId, key, snapshots.mark(coreId, key, endpoint.url),
    new TextEncoder().encode(JSON.stringify({ thread: cached, after: thread.messagesSync!.from })), () => true);
  await write({ principal, open: mode === 'handover' ? threadId : null });
  let release = false;
  let hello = mode !== 'handover';
  const asked: { method: string; params: Record<string, unknown> }[] = [];
  if (mode === 'handover') {
    upsertEnvironment(endpoint);
    const call = backend.call.bind(backend) as FakeClient['call'];
    vi.spyOn(backend, 'call').mockImplementation((method, params) => method === 'group.enrollDevice' ? Promise.resolve({}) as never : call(method, params as never));
  }
  stubSocket(backend, (method, params) => method === 'hello' ? !hello : !release && method === 'threads.get' && params.threadId === threadId, asked, {}, principal);
  const boot = store.boot();
  let opening: Promise<void> | undefined;
  const byDevice = mode === 'handover' ? deviceScope(endpoint.url, coreId, (await deviceKey()).id) : undefined;
  const provisional = () => JSON.stringify(store.openThread?.messages ?? []).includes('Cached transcript');
  try {
    if (mode === 'navigation') {
      await boot;
      opening = store.open(threadId);
    }
    await vi.waitFor(() => expect(provisional()).toBe(true));
    hello = true;
    if (byDevice) {
      await vi.waitFor(() => expect(store.environments.find(env => env.url === endpoint.url)?.signs).toBe(coreId));
      await new Promise(resolve => setTimeout(resolve, SNAPSHOT_WRITE_DELAY_MS + 300));
      expect(await snapshots.read(coreId, threadId, byDevice)).toBeUndefined();
    }
    await snapshots.purgeScope(scope);
    expect(provisional()).toBe(false);
    await vi.waitFor(() => {
      const gets = asked.filter(frame => frame.method === 'threads.get' && frame.params.threadId === threadId);
      expect(gets).toHaveLength(2);
      expect(gets[1]!.params.after).toBeUndefined();
    });
    release = true;
    await boot;
    await opening;
    await vi.waitFor(() => expect(store.openThread?.messages.length).toBe(thread.messages.length));
    expect(provisional()).toBe(false);
    if (byDevice) await vi.waitFor(async () => expect(await snapshots.read(coreId, threadId, byDevice)).toBeDefined(), { timeout: 3500 });
  } finally {
    hello = true;
    release = true;
    await boot;
    await opening;
  }
}, 10_000);

test.each(['archived', 'gone', 'gone before purge'] as const)('revoking the page left on screen after opening a thread with no row (%s)', async (next) => {
  const coreId = 'c'.repeat(64);
  const { write, store, backend, snapshots, endpoint, scope } = await returning({ coreId });
  // Neither has a row to paint: an archived thread, or one the machine no longer has.
  const threadId = 't-descriptors', archived = next === 'archived' ? 't-parser' : 't-gone';
  const thread = await backend.call('threads.get', { threadId, sync: true });
  const cached = { ...thread, messages: thread.messages.map(message => ({ ...message, parts: [{ type: 'text', text: 'Cached transcript' }] })) };
  const key = transcriptKey(threadId, scope);
  await snapshots.writePrepared(coreId, key, snapshots.mark(coreId, key, endpoint.url),
    new TextEncoder().encode(JSON.stringify({ thread: cached, after: thread.messagesSync!.from })), () => true);
  await write({});
  const gates = { cached: false, archived: false };
  const asked: { method: string; params: Record<string, unknown> }[] = [];
  stubSocket(backend, (method, params) => method === 'threads.get' && (params.threadId === threadId ? !gates.cached : params.threadId === archived && !gates.archived), asked);
  const gets = (id: string) => asked.filter(frame => frame.method === 'threads.get' && frame.params.threadId === id);
  const provisional = () => JSON.stringify(store.openThread?.messages ?? []).includes('Cached transcript');
  await store.boot();
  const opening = store.open(threadId);
  let archiving: Promise<void> | undefined;
  try {
    await vi.waitFor(() => expect(provisional()).toBe(true));
    // The copy's transcript stays on screen while the next thread is read.
    expect(store.threads.some(row => row.id === archived)).toBe(false);
    archiving = store.open(archived);
    await vi.waitFor(() => expect(gets(archived)).toHaveLength(1));
    expect(store.openThread?.id).toBe(threadId);
    if (next === 'gone before purge') {
      gates.archived = true;
      await archiving;
      expect(provisional()).toBe(true);
      await snapshots.purgeScope(scope);
      expect(provisional()).toBe(false);
      await vi.waitFor(() => expect(gets(threadId)).toHaveLength(2));
      expect(gets(threadId)[1]!.params.after).toBeUndefined();
      gates.cached = true;
      await vi.waitFor(() => expect(store.openThread?.messages.length).toBe(thread.messages.length));
      expect(provisional()).toBe(false);
      return;
    }
    await snapshots.purgeScope(scope);
    expect(provisional()).toBe(false);
    expect(store.openThread).toBeNull();
    gates.archived = true;
    await archiving;
    // Gone, it cannot fall back on the revoked page it left.
    const landed = next === 'archived' ? archived : undefined;
    expect(store.openThread?.id).toBe(landed);
    await new Promise(resolve => setTimeout(resolve, 100));
    expect(gets(threadId)).toHaveLength(1);
    expect(store.openThread?.id).toBe(landed);
    expect(provisional()).toBe(false);
    if (next === 'archived') expect(store.error).toBeNull();
  } finally {
    gates.cached = gates.archived = true;
    await opening;
    await archiving;
  }
});

test.each(['early', 'late'] as const)('a link to a mochi\'s thread opens it on its page, whenever the copy is read (%s cache)', async (cache) => {
  setExperiment('resident-agents', true);
  expect(experimentOn('resident-agents')).toBe(true);
  const { threads, write, store, backend, snapshots } = await returning({ agentsDemo: true }, window.location.origin);
  const bot = threads.find(row => row.agentSessionId && !row.archived)!;
  expect(bot).toBeDefined();
  await write({});
  let answered = false;
  if (cache === 'late') {
    const read = snapshots.readList.bind(snapshots);
    vi.spyOn(snapshots, 'readList').mockImplementation(async (...args) => {
      await vi.waitFor(() => expect(answered).toBe(true));
      return read(...args);
    });
  }
  const said = stubSocket(backend, method => method === 'hello' && cache === 'early' && !store.startupListPainted);
  void vi.waitFor(() => expect(said).toContain('hello')).then(() => { answered = true; });
  try {
    await store.boot(false, bot.id);
    expect(store.connection).toBe('ready');
    expect(store.openThread?.id).toBe(bot.id);
    expect(store.page).toBe('agents');
    expect(store.error).toBeNull();
  } finally {
    setExperiment('resident-agents', false);
  }
});

test('letting the machine go while the copy\'s thread is still on its way asks nothing more of it', async () => {
  const { threads, write, store, backend, snapshots, endpoint, scope } = await returning();
  const open = threads.find(row => row.id === 't-descriptors')!;
  const page = await backend.call('threads.get', { threadId: open.id, sync: true });
  await write({ open: open.id });
  const key = transcriptKey(open.id, scope);
  await snapshots.writePrepared('core-fixture', key, snapshots.mark('core-fixture', key, endpoint.url),
    new TextEncoder().encode(JSON.stringify({ thread: page, after: page.messagesSync!.from })), () => true);
  const asked: { method: string; params: Record<string, unknown> }[] = [];
  let hello = false, hold = true;
  stubSocket(backend, (method, params) => method === 'hello' ? !hello : hold && (method.startsWith('threads.list') || (method === 'threads.get' && params.threadId === open.id)), asked);
  const pages = () => asked.filter(frame => frame.method === 'threads.get' && frame.params.threadId === open.id);
  const booting = store.boot();
  let client: Store['client'] = null;
  try {
    await vi.waitFor(() => expect(store.openThread?.messages.length).toBe(page.messages.length));
    client = store.client;
    hello = true;
    await vi.waitFor(() => expect(pages().length).toBe(1));
    store.detach();
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(pages().length).toBe(1);
  } finally {
    hello = true;
    hold = false;
    (client ?? store.client)?.close();
    await booting;
  }
});

test('a purge from another window after hello takes off only what the copy still shows: live projects stay, cached rows and transcript go, and late answers bring none back', async () => {
  const { projects, threads, write, store, backend, snapshots, endpoint, scope } = await returning();
  const open = threads.find(row => row.id === 't-descriptors')!;
  const page = await backend.call('threads.get', { threadId: open.id, sync: true });
  // The device's copy: rows and a transcript the machine no longer words that way.
  const cachedPage = { ...page, messages: page.messages.map(message => ({ ...message, parts: [{ type: 'text', text: 'Words from the copy' }] })) };
  await write({ threads: threads.map(row => ({ ...row, title: 'Cached ' + row.title })), open: open.id });
  const key = transcriptKey(open.id, scope);
  await snapshots.writePrepared('core-fixture', key, snapshots.mark('core-fixture', key, endpoint.url),
    new TextEncoder().encode(JSON.stringify({ thread: cachedPage, after: page.messagesSync!.from })), () => true);
  const gates = { hello: false, lists: false, page: false };
  const asked: { method: string; params: Record<string, unknown> }[] = [];
  const pushed: { event?: (method: string, params: unknown) => void } = {};
  const said = stubSocket(backend, (method, params) => method === 'hello' ? !gates.hello
    : method.startsWith('threads.list') ? !gates.lists : method === 'threads.get' && params.threadId === open.id ? !gates.page : false, asked, pushed);
  const pages = () => asked.filter(frame => frame.method === 'threads.get' && frame.params.threadId === open.id).map(frame => frame.params);
  const copied = () => JSON.stringify(store.openThread?.messages ?? []).includes('Words from the copy');
  const booting = store.boot();
  await vi.waitFor(() => expect(copied()).toBe(true));
  expect(store.threads.every(row => row.title.startsWith('Cached '))).toBe(true);
  const painted = store.projects;
  gates.hello = true;
  await vi.waitFor(() => expect(said).toContain('projects.list'));
  await vi.waitFor(() => expect(store.projects).not.toBe(painted));
  expect(store.connection).toBe('ready');
  const live = store.projects;
  expect(live.length).toBe(projects.length);
  // The thread list and the open thread's page are still on their way, that page asked after the copy's cursor.
  expect(copied()).toBe(true);
  await vi.waitFor(() => expect(pages().map(params => params.after)).toEqual([page.messagesSync!.from]));
  // Heard live before the list: a thread made since and one renamed since are the machine's, not the copy's.
  const other = threads.find(row => row.id !== open.id)!;
  const created = { ...other, id: 't-heard', title: 'Made since hello' };
  pushed.event!('thread.created', created);
  pushed.event!('thread.updated', { ...other, title: 'Renamed since hello' });
  await vi.waitFor(() => expect(store.threads.map(row => row.title)).toContain('Renamed since hello'));
  await snapshots.purgeScope(scope);
  expect(store.projects).toBe(live);
  expect(store.threads.map(row => [row.id, row.title])).toEqual([[other.id, 'Renamed since hello'], [created.id, 'Made since hello']]);
  expect(copied()).toBe(false);
  // Asked again from the machine alone: the answer to the copy's cursor, whose base is gone, is not the one shown.
  await vi.waitFor(() => expect(pages().length).toBe(2));
  expect(pages()[1]!.after).toBeUndefined();
  gates.lists = true;
  gates.page = true;
  await booting;
  await vi.waitFor(() => expect(store.threads.length).toBe(threads.length + 1));
  expect(store.threads.find(row => row.id === other.id)?.title).toBe('Renamed since hello');
  await vi.waitFor(() => expect(store.openThread?.messages.length).toBe(page.messages.length));
  await new Promise(resolve => setTimeout(resolve, SNAPSHOT_READ_WAIT_MS + 100));
  expect(store.projects).toBe(live);
  expect(store.threads.some(row => row.title.startsWith('Cached '))).toBe(false);
  expect(store.openThread?.id).toBe(open.id);
  expect(copied()).toBe(false);
  expect(store.error).toBeNull();
});

test('purging a partially refreshed startup list removes only the rows held for a newer read', async () => {
  const { threads, write, store, backend, snapshots, scope } = await returning();
  const held = threads.find(row => row.id === 't-descriptors')!;
  const live = threads.find(row => row.id !== held.id)!;
  await write({ threads: threads.map(row => ({ ...row, title: 'Cached ' + row.title })) });
  const gates = { hello: false, list: false, page: false };
  const asked: { method: string; params: Record<string, unknown> }[] = [];
  stubSocket(backend, (method, params) => method === 'hello' ? !gates.hello
    : method.startsWith('threads.list') ? !gates.list : !gates.page && (method === 'projects.list' || (method === 'threads.get' && params.threadId === held.id)), asked);
  const booting = store.boot();
  const titleOf = (id: string) => store.threads.find(row => row.id === id)?.title;
  let giveUp = () => {};
  try {
    await vi.waitFor(() => expect(titleOf(held.id)).toBe('Cached ' + held.title));
    gates.hello = true;
    await vi.waitFor(() => expect(asked.some(({ method }) => method.startsWith('threads.list'))).toBe(true));
    giveUp = store.preload(held.id);
    await vi.waitFor(() => expect(asked.some(({ method, params }) => method === 'threads.get' && params.threadId === held.id)).toBe(true));
    gates.list = true;
    await vi.waitFor(() => expect(titleOf(live.id)).toBe(live.title));
    expect(titleOf(held.id)).toBe('Cached ' + held.title);
    await snapshots.purgeScope(scope);
    expect(titleOf(held.id)).toBeUndefined();
    expect(titleOf(live.id)).toBe(live.title);
  } finally {
    gates.hello = gates.list = gates.page = true;
    giveUp();
    await booting;
  }
});

test('revoking the new credential leaves a copy page read under the old one read-only when a failed open falls back on it', async () => {
  const coreId = 'c'.repeat(64), principal = 'session';
  const { write, store, backend, snapshots, endpoint, scope } = await returning({ coreId });
  const threadId = 't-descriptors', missing = 't-gone';
  const thread = await backend.call('threads.get', { threadId });
  const cached = { ...thread, messages: thread.messages.map(message => ({ ...message, parts: [{ type: 'text', text: 'Cached transcript' }] })) };
  const key = transcriptKey(threadId, scope);
  expect(await snapshots.writePrepared(coreId, key, snapshots.mark(coreId, key, endpoint.url),
    new TextEncoder().encode(JSON.stringify({ thread: cached, after: null })), () => true)).toBe(true);
  await write({ principal, open: threadId });
  let hello = false, releaseCached = false, releaseMissing = false;
  const asked: { method: string; params: Record<string, unknown> }[] = [];
  upsertEnvironment(endpoint);
  const call = backend.call.bind(backend) as FakeClient['call'];
  vi.spyOn(backend, 'call').mockImplementation((method, params) => method === 'group.enrollDevice' ? Promise.resolve({}) as never : call(method, params as never));
  stubSocket(backend, (method, params) => method === 'hello' ? !hello
    : method === 'threads.get' && (params.threadId === threadId ? !releaseCached : params.threadId === missing && !releaseMissing), asked, {}, principal);
  const booting = store.boot();
  const byDevice = deviceScope(endpoint.url, coreId, (await deviceKey()).id);
  const provisional = () => JSON.stringify(store.openThread?.messages ?? []).includes('Cached transcript');
  let opening: Promise<void> | undefined;
  try {
    await vi.waitFor(() => expect(provisional()).toBe(true));
    hello = true;
    await vi.waitFor(() => expect(store.environments.find(env => env.url === endpoint.url)?.signs).toBe(coreId));
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(store.fromCopy(threadId)).toBe(true);
    opening = store.open(missing);
    await vi.waitFor(() => expect(asked.some(frame => frame.method === 'threads.get' && frame.params.threadId === missing)).toBe(true));
    await snapshots.purgeScope(byDevice);
    releaseMissing = true;
    await opening;
    const queued = store.queuePrompt(threadId, { text: 'From discarded copy', attachments: [] });
    // The copy page the failed open falls back on stays read-only: nothing queues against it.
    if (provisional()) expect(store.fromCopy(threadId)).toBe(true);
    expect(queued).toBe(false);
  } finally {
    hello = releaseCached = releaseMissing = true;
    await opening;
    await booting;
  }
});

test('a tap on a cached row before hello reads its page once, so an older read cannot replace a newer one', async () => {
  const { write, store, backend, snapshots, endpoint, scope } = await returning();
  const threadId = 't-descriptors', coreId = backend.core!.coreId!;
  const thread = await backend.call('threads.get', { threadId });
  const cached = { ...thread, messages: thread.messages.map(message => ({ ...message, parts: [{ type: 'text', text: 'Cached transcript' }] })) };
  const key = transcriptKey(threadId, scope);
  expect(await snapshots.writePrepared(coreId, key, snapshots.mark(coreId, key, endpoint.url),
    new TextEncoder().encode(JSON.stringify({ thread: cached, after: null })), () => true)).toBe(true);
  await write({});
  let hello = false;
  stubSocket(backend, method => method === 'hello' && !hello);
  const booting = store.boot();
  try {
    await vi.waitFor(() => expect(store.startupListPainted).toBe(true));
    const reads = vi.spyOn(snapshots, 'read');
    await store.open(threadId);
    await vi.waitFor(() => expect(JSON.stringify(store.openThread?.messages ?? [])).toContain('Cached transcript'));
    await new Promise(resolve => setTimeout(resolve, 20));
    // Two reads of one tap could land in either order: the later one would paint over whatever the first showed.
    expect(reads).toHaveBeenCalledTimes(1);
  } finally {
    hello = true;
    await booting;
  }
});

test('tapping the startup thread while its automatic transcript read is pending keeps it loading', async () => {
  const { write, store, backend, snapshots, endpoint, scope } = await returning();
  const threadId = 't-descriptors', coreId = backend.core!.coreId!;
  const thread = await backend.call('threads.get', { threadId });
  const key = transcriptKey(threadId, scope);
  expect(await snapshots.writePrepared(coreId, key, snapshots.mark(coreId, key, endpoint.url),
    new TextEncoder().encode(JSON.stringify({ thread, after: null })), () => true)).toBe(true);
  await write({ open: threadId });
  let releaseRead = () => {}, wasDecrypted = () => {};
  const release = { promise: new Promise<void>(resolve => { releaseRead = resolve; }), resolve: () => releaseRead() };
  const decrypted = { promise: new Promise<void>(resolve => { wasDecrypted = resolve; }), resolve: () => wasDecrypted() };
  const read = snapshots.read.bind(snapshots);
  vi.spyOn(snapshots, 'read').mockImplementationOnce(async (...params) => {
    const page = await read(...params);
    expect(page?.thread.messages.length).toBeGreaterThan(0);
    decrypted.resolve();
    await release.promise;
    return page;
  });
  let hello = false;
  stubSocket(backend, method => method === 'hello' && !hello);
  const booting = store.boot();
  try {
    await decrypted.promise;
    expect(store.openThread?.id).toBe(threadId);
    expect(store.openThread?.messages).toEqual([]);
    await store.open(threadId);
    release.resolve();
    // The tap took the launch read's navigation: its own read paints the page.
    await vi.waitFor(() => expect(store.openThread?.messages.length).toBe(thread.messages.length), { timeout: 350 });
  } finally {
    hello = true;
    release.resolve();
    await booting;
  }
});

test('revoking the old credential keeps a saved page of the new one', async () => {
  const coreId = 'c'.repeat(64), principal = 'session';
  const { write, store, backend, snapshots, endpoint, scope } = await returning({ coreId });
  const threadId = 't-descriptors';
  const thread = await backend.call('threads.get', { threadId });
  const writePage = async (credential: string, version: string) => {
    const cached = { ...thread, messages: thread.messages.map(message => ({ ...message, parts: [{ type: 'text', text: version }] })) };
    const key = transcriptKey(threadId, credential);
    expect(await snapshots.writePrepared(coreId, key, snapshots.mark(coreId, key, endpoint.url),
      new TextEncoder().encode(JSON.stringify({ thread: cached, after: null })), () => true)).toBe(true);
  };
  await writePage(scope, 'Old credential');
  await write({ principal, open: threadId });
  let hello = false, releasePage = false;
  upsertEnvironment(endpoint);
  const call = backend.call.bind(backend) as FakeClient['call'];
  vi.spyOn(backend, 'call').mockImplementation((method, params) => method === 'group.enrollDevice' ? Promise.resolve({}) as never : call(method, params as never));
  stubSocket(backend, (method, params) => method === 'hello' ? !hello
    : method === 'threads.get' && params.threadId === threadId && !releasePage, [], {}, principal);
  const booting = store.boot();
  const byDevice = deviceScope(endpoint.url, coreId, (await deviceKey()).id);
  const from = (messages: unknown, version: string) => JSON.stringify(messages).includes(version);
  try {
    await vi.waitFor(() => expect(from(store.openThread?.messages ?? [], 'Old credential')).toBe(true));
    hello = true;
    await vi.waitFor(() => expect(store.environments.find(env => env.url === endpoint.url)?.signs).toBe(coreId));
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(store.fromCopy(threadId)).toBe(true);
    await writePage(byDevice, 'New credential');
    expect(from((await snapshots.read(coreId, threadId, byDevice))?.thread.messages ?? [], 'New credential')).toBe(true);
    const drops = vi.spyOn(snapshots, 'drop');
    await snapshots.purgeScope(scope);
    await Promise.all(drops.mock.results.map(result => result.value));
    // The old credential's purge takes this screen's mark, not the new credential's page on disk.
    const preserved = from((await snapshots.read(coreId, threadId, byDevice))?.thread.messages ?? [], 'New credential');
    expect(preserved).toBe(true);
  } finally {
    hello = releasePage = true;
    await booting;
  }
});

/** A copy whose agents only it names: no live list or probe of another test can supply them. */
async function keptAgents(accountsOf: (accounts: Account[]) => Account[] = accounts => accounts) {
  const harness = await returning();
  const row = harness.threads.find(thread => thread.id === 't-descriptors')!;
  // The conversation's own model, with a scale no live list gives it.
  const model = { id: row.model ?? 'kept-model', name: 'Kept model', effort: { levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }], default: 'high' } };
  const providers = (await harness.backend.call('providers.list', {})).loaded.map(provider =>
    // The descriptor names no model: the scale comes from the copy's probed list alone, as for an agent that lists its models only when asked.
    provider.id === row.providerId ? { ...provider, name: 'Kept agent', models: [] } : provider);
  const accounts = accountsOf(await harness.backend.call('accounts.list', {}));
  const key = `${row.providerId}::${row.accountId}`;
  // The copy as a launch that drew these agents left it.
  const rewrite = () => harness.write({ open: row.id, agents: { providers, accounts, models: { key, list: [model] } } });
  await rewrite();
  return { ...harness, row, model, key, rewrite };
}

test('a launch from the copy draws the open conversation\'s chips before the machine answers, so the row under the field does not change when it does', async () => {
  const { store, backend, row, model } = await keptAgents();
  let hello = false;
  stubSocket(backend, method => method === 'hello' && !hello);
  const boot = store.boot();
  try {
    await vi.waitFor(() => expect(store.openThread?.id).toBe(row.id));
    expect(store.connection).not.toBe('ready');
    const choice = chipChoice(store, store.openThread)!;
    expect(store.providerOf(choice.providerId)?.name).toBe('Kept agent');
    expect(store.accountOf(choice.accountId)?.id).toBe(row.accountId);
    expect(store.modelOf(choice)?.effort?.levels.map(level => level.id)).toEqual(model.effort.levels.map(level => level.id));
  } finally {
    hello = true;
    await boot;
  }
  // The machine's own lists take over.
  expect(store.providerOf(row.providerId)?.name).not.toBe('Kept agent');
});

test('the copy\'s agents go with the rest of it when the machine answers as someone else', async () => {
  const { store, backend, row } = await keptAgents();
  let hello = false, held = true;
  onTestFinished(() => { held = false; });
  stubSocket(backend, method => (method === 'hello' && !hello) || (held && hello && method !== 'hello'), [], {}, 'session');
  const boot = store.boot();
  await vi.waitFor(() => expect(store.providerOf(row.providerId)?.name).toBe('Kept agent'));
  hello = true;
  await vi.waitFor(() => expect(store.startupListPainted).toBe(false));
  expect(store.providers).toEqual([]);
  expect(store.accounts).toEqual([]);
  expect(store.modelsOf(row.providerId, row.accountId)).toEqual([]);
  held = false;
  await boot.catch(() => undefined);
});

test('the copy\'s models leave with a purge that comes after the machine listed its agents but not that account\'s models', async () => {
  const { store, backend, key, model, snapshots, scope } = await keptAgents();
  let hello = false;
  stubSocket(backend, method => method === 'hello' && !hello);
  const boot = store.boot();
  try {
    await vi.waitFor(() => expect(store.probedModels[key]?.[0]?.name).toBe(model.name));
  } finally {
    hello = true;
    await boot;
  }
  expect(store.connection).toBe('ready');
  expect(store.providers.some(provider => provider.name === 'Kept agent')).toBe(false);
  // The machine has not answered that account's list yet: the copy's stays on screen until it does.
  expect(store.probedModels[key]?.[0]?.name).toBe(model.name);
  await snapshots.purgeScope(scope);
  expect(store.probedModels[key]).toBeUndefined();
});

const listing = (models: unknown) => ({ providers: [], accounts: [], models: { key: 'echo::test', list: models } });
test.each([
  ['a kept model list holding something other than a model', listing([null])],
  ['a scale that is not a list', listing([{ id: 'm', name: 'M', effort: { levels: {}, default: 'high' } }])],
  ['a scale holding something other than a level', listing([{ id: 'm', name: 'M', effort: { levels: [null] } }])],
  ['an alias that is not one', listing([{ id: 'm', name: 'M', aliases: [null] }])],
  ['an account whose label is not text', { providers: [], accounts: [{ id: 'a', providerId: 'echo', label: 42, identity: null }], models: null }],
  ['an account whose identity is neither text nor null', { providers: [], accounts: [{ id: 'a', providerId: 'echo', label: 'A', identity: {} }], models: null }],
  ['a speed that is not one', listing([{ id: 'm', name: 'M', speeds: [null, { id: 'fast', label: 'Fast' }] }])],
  ['an agent without its capabilities', { providers: [{ id: 'echo', name: 'Echo', shortName: 'Echo', protocol: 'echo', models: [] }], accounts: [], models: null }],
  ['an agent whose name is not text', { providers: [{ id: 'echo', name: 42, shortName: 'Echo', protocol: 'echo', capabilities: { approvals: true }, models: [] }], accounts: [], models: null }],
  ['an agent whose own models are not models', { providers: [{ id: 'echo', name: 'Echo', shortName: 'Echo', protocol: 'echo', capabilities: { approvals: true }, models: [{ id: 'm', name: 'M', effort: { levels: [{ label: 'High' }] } }] }], accounts: [], models: null }],
])('a copy with %s is read without its agents', async (_case, agents) => {
  const { snapshots, scope, write, backend, threads } = await returning();
  await write({ agents });
  const list = (await snapshots.readList(scope, backend.core!.coreId!))?.list;
  expect(list?.threads.map(row => row.id)).toEqual(threads.map(row => row.id));
  expect(list?.agents).toBeUndefined();
});

test('the copy\'s models leave once the machine lists its accounts without that one: no list of its own will replace them', async () => {
  const { store, backend, row, key, model } = await keptAgents();
  const call = backend.call.bind(backend);
  vi.spyOn(backend, 'call').mockImplementation((async (method: string, params: never) => {
    const answer = await call(method as never, params);
    return method === 'accounts.list' ? (answer as { id: string }[]).filter(account => account.id !== row.accountId) : answer;
  }) as never);
  let hello = false, probes = true;
  onTestFinished(() => { probes = false; });
  // Nothing the machine could say of that account comes: only its account list tells.
  stubSocket(backend, method => (method === 'hello' && !hello) || (method === 'providers.probe' && probes));
  const boot = store.boot();
  try {
    await vi.waitFor(() => expect(store.probedModels[key]?.[0]?.name).toBe(model.name));
  } finally {
    hello = true;
    await boot;
  }
  expect(store.connection).toBe('ready');
  expect(store.probedModels[key]).toBeUndefined();
});

test('an agent whose descriptor changed while the app was closed loses the copy\'s model list at the first load, its model read still pending', async () => {
  const { store, backend, row, key, model } = await keptAgents();
  const call = backend.call.bind(backend);
  vi.spyOn(backend, 'call').mockImplementation((async (method: string, params: never) => {
    const answer = await call(method as never, params);
    if (method !== 'providers.list') return answer;
    // Its launch changed: nothing else of the row shows it.
    const list = answer as { loaded: { id: string }[] };
    return { ...list, loaded: list.loaded.map(provider => provider.id === row.providerId ? { ...provider, descriptorRevision: 'changed' } : provider) };
  }) as never);
  let hello = false, probes = true;
  onTestFinished(() => { probes = false; });
  stubSocket(backend, method => (method === 'hello' && !hello) || (method === 'providers.probe' && probes));
  const boot = store.boot();
  try {
    await vi.waitFor(() => expect(store.probedModels[key]?.[0]?.name).toBe(model.name));
  } finally {
    hello = true;
    await boot;
  }
  expect(store.connection).toBe('ready');
  expect(store.probedModels[key]).toBeUndefined();
});

test('a subscription proxy changed while the app was closed takes the copy\'s model list off at the first load, its model read still pending', async () => {
  const { store, backend, key, model } = await keptAgents();
  const call = backend.call.bind(backend);
  vi.spyOn(backend, 'call').mockImplementation((async (method: string, params: never) => {
    const answer = await call(method as never, params);
    // Every agent and account row stays as the copy holds it: the settings alone say the core now answers through a gateway.
    return method === 'settings.get' ? { ...(answer as object), subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: 'http://127.0.0.1:9', dashboardUrl: 'http://127.0.0.1:9' } } : answer;
  }) as never);
  let hello = false, probes = true;
  onTestFinished(() => { probes = false; });
  stubSocket(backend, method => (method === 'hello' && !hello) || (method === 'providers.probe' && probes));
  const boot = store.boot();
  try {
    await vi.waitFor(() => expect(store.probedModels[key]?.[0]?.name).toBe(model.name));
  } finally {
    hello = true;
    await boot;
  }
  expect(store.connection).toBe('ready');
  await vi.waitFor(() => expect(store.settings?.subscriptionProxy).toBeTruthy());
  expect(store.probedModels[key]).toBeUndefined();
});

test('a copy written under a subscription proxy names it by an opaque name beside the open conversation\'s model list', async () => {
  const proxy = { enabled: true, kind: 'douane' as const, baseUrl: 'http://127.0.0.1:9', dashboardUrl: 'http://127.0.0.1:9' };
  const { snapshots, store, scope, backend } = await returning();
  const call = backend.call.bind(backend);
  vi.spyOn(backend, 'call').mockImplementation((async (method: string, params: never) => {
    const answer = await call(method as never, params);
    return method === 'settings.get' ? { ...(answer as object), subscriptionProxy: proxy } : answer;
  }) as never);
  stubSocket(backend, () => false);
  await store.boot();
  await store.open('t-descriptors');
  await vi.waitFor(() => expect(store.settings?.subscriptionProxy).toEqual(proxy));
  const choice = chipChoice(store, store.openThread)!;
  const key = `${choice.providerId}::${choice.accountId}`;
  store.probedModels = { ...store.probedModels, [key]: [{ id: 'listed', name: 'Listed' }] };
  store.rememberStartupList();
  let written: { agents?: { proxy?: unknown; models?: unknown } } | undefined;
  await vi.waitFor(async () => {
    written = (await snapshots.readList(scope, backend.core!.coreId!))?.list as typeof written;
    expect(written?.agents?.models).toEqual({ key, list: [{ id: 'listed', name: 'Listed' }] });
  }, { timeout: 4000 });
  // An opaque name: not the gateway's address.
  expect(written!.agents!.proxy).toEqual(expect.any(String));
  expect(JSON.stringify(written)).not.toContain('127.0.0.1:9');
});

test('a catalog that comes after a reconnect, before that load\'s settings, is written into the copy only under the proxy those settings name', async () => {
  const proxyA = { enabled: true, kind: 'douane' as const, baseUrl: 'http://127.0.0.1:9', dashboardUrl: 'http://127.0.0.1:9' };
  const proxyB = { ...proxyA, baseUrl: 'http://127.0.0.1:10', dashboardUrl: 'http://127.0.0.1:10' };
  const { snapshots, store, scope, backend } = await returning();
  let current: unknown = proxyA, holdSettings = false;
  const call = backend.call.bind(backend);
  vi.spyOn(backend, 'call').mockImplementation((async (method: string, params: never) => {
    const answer = await call(method as never, params);
    return method === 'settings.get' ? { ...(answer as object), subscriptionProxy: current } : answer;
  }) as never);
  const pushed: Parameters<typeof stubSocket>[3] = {};
  const answered = stubSocket(backend, method => holdSettings && method === 'settings.get', [], pushed);
  onTestFinished(() => { holdSettings = false; });
  await store.boot();
  await store.open('t-descriptors');
  await vi.waitFor(() => expect(store.settings?.subscriptionProxy).toEqual(proxyA));
  const choice = chipChoice(store, store.openThread)!;
  const key = `${choice.providerId}::${choice.accountId}`;
  // The gateway changes while the link is down; the new load's settings answer is late.
  current = proxyB;
  holdSettings = true;
  const lists = answered.filter(method => method === 'accounts.list').length;
  pushed.drop!();
  await vi.waitFor(() => expect(answered.filter(method => method === 'accounts.list').length).toBeGreaterThan(lists), { timeout: 5000 });
  await vi.waitFor(() => expect(store.connection).toBe('ready'));
  // A catalog answered through gateway B reaches the client before the settings that name B.
  pushed.event!('providers.probed', { providerId: choice.providerId, accountId: choice.accountId, models: [{ id: 'through-b', name: 'Through B' }] });
  await vi.waitFor(() => expect(store.probedModels[key]?.[0]?.id).toBe('through-b'));
  const read = async () => (await snapshots.readList(scope, backend.core!.coreId!))?.list as { agents?: { proxy?: string; models?: { list: { id: string }[] } | null } } | undefined;
  store.rememberStartupList();
  await new Promise(resolve => setTimeout(resolve, 1500));
  const early = await read();
  expect(early?.agents?.models?.list[0]?.id === 'through-b' && early.agents.proxy === proxyRevision({ subscriptionProxy: proxyA })).toBe(false);
  // Once they come, the copy names B beside that list.
  holdSettings = false;
  await vi.waitFor(() => expect(store.settings?.subscriptionProxy).toEqual(proxyB), { timeout: 5000 });
  await vi.waitFor(async () => {
    const written = await read();
    expect(written?.agents?.models?.list[0]?.id).toBe('through-b');
    expect(written?.agents?.proxy).toBe(proxyRevision({ subscriptionProxy: proxyB }));
  }, { timeout: 4000 });
});

test('a catalog answered under gateway B after a reconnect goes when the first settings of that load name gateway A again', async () => {
  const proxyA = { enabled: true, kind: 'douane' as const, baseUrl: 'http://127.0.0.1:9', dashboardUrl: 'http://127.0.0.1:9' };
  const { store, backend } = await returning();
  let current: unknown = proxyA, holdSettings = false;
  const call = backend.call.bind(backend);
  vi.spyOn(backend, 'call').mockImplementation((async (method: string, params: never) => {
    const answer = await call(method as never, params);
    return method === 'settings.get' ? { ...(answer as object), subscriptionProxy: current } : answer;
  }) as never);
  const pushed: Parameters<typeof stubSocket>[3] = {};
  const answered = stubSocket(backend, method => holdSettings && method === 'settings.get', [], pushed);
  onTestFinished(() => { holdSettings = false; });
  await store.boot();
  await store.open('t-descriptors');
  await vi.waitFor(() => expect(store.settings?.subscriptionProxy).toEqual(proxyA));
  const choice = chipChoice(store, store.openThread)!;
  const key = `${choice.providerId}::${choice.accountId}`;
  // The link drops under A; the new load's settings answer is late.
  holdSettings = true;
  const lists = answered.filter(method => method === 'accounts.list').length;
  pushed.drop!();
  await vi.waitFor(() => expect(answered.filter(method => method === 'accounts.list').length).toBeGreaterThan(lists), { timeout: 5000 });
  await vi.waitFor(() => expect(store.connection).toBe('ready'));
  // The core runs under B: a catalog answered through it comes first, then the gateway goes back to A.
  pushed.event!('providers.probed', { providerId: choice.providerId, accountId: choice.accountId, models: [{ id: 'through-b', name: 'Through B' }] });
  await vi.waitFor(() => expect(store.probedModels[key]?.[0]?.id).toBe('through-b'));
  pushed.event!('settings.updated', { ...store.settings!, subscriptionProxy: proxyA });
  // Settings this load never read cannot tell which gateway that list came through: it goes, and the next look asks again.
  await vi.waitFor(() => expect(store.probedModels[key]?.[0]?.id).not.toBe('through-b'));
  holdSettings = false;
});

test('the copy\'s models leave when the account list says the account is gone, even if the agents never list', async () => {
  const { store, backend, row, key, model } = await keptAgents();
  const call = backend.call.bind(backend);
  vi.spyOn(backend, 'call').mockImplementation((async (method: string, params: never) => {
    if (method === 'providers.list') throw Object.assign(new Error('the agents could not be listed'), { code: RpcErrorCode.Internal });
    const answer = await call(method as never, params);
    return method === 'accounts.list' ? (answer as { id: string }[]).filter(account => account.id !== row.accountId) : answer;
  }) as never);
  let hello = false, probes = true;
  onTestFinished(() => { probes = false; });
  stubSocket(backend, method => (method === 'hello' && !hello) || (method === 'providers.probe' && probes));
  const boot = store.boot();
  try {
    await vi.waitFor(() => expect(store.probedModels[key]?.[0]?.name).toBe(model.name));
  } finally {
    hello = true;
    await boot.catch(() => undefined);
  }
  await vi.waitFor(() => expect(store.accounts.some(account => account.id === row.accountId)).toBe(false));
  expect(store.probedModels[key]).toBeUndefined();
});

test('a model list answered while the agents are still the copy\'s stays out of the plain models cache until the machine lists its own', async () => {
  const { store, backend, row } = await keptAgents();
  let hello = false, lists = true;
  onTestFinished(() => { lists = false; });
  stubSocket(backend, method => (method === 'hello' && !hello) || ((method === 'providers.list' || method === 'accounts.list') && lists));
  const boot = store.boot();
  await vi.waitFor(() => expect(store.providerOf(row.providerId)?.name).toBe('Kept agent'));
  hello = true;
  await vi.waitFor(() => expect(store.connection).toBe('ready'));
  await store.probeModels(row.providerId, row.accountId, true);
  window.dispatchEvent(new Event('pagehide'));
  const cached = () => Object.keys(localStorage).filter(name => name.startsWith('boite.models.v1')).map(name => localStorage.getItem(name) ?? '');
  expect(cached().some(entry => entry.includes('Kept agent'))).toBe(false);
  lists = false;
  await boot;
  await vi.waitFor(() => expect(store.providerOf(row.providerId)?.name).not.toBe('Kept agent'));
  window.dispatchEvent(new Event('pagehide'));
  expect(cached().some(entry => entry.includes(`"${row.accountId}"`))).toBe(true);
});

test('an account the machine sent alone before its account list leaves the copy\'s other accounts the copy\'s, which a purge takes off', async () => {
  const { store, backend, row, snapshots, scope } = await keptAgents();
  const pushed: { event?: (method: string, params: unknown) => void } = {};
  let hello = false, accounts = true;
  onTestFinished(() => { accounts = false; });
  stubSocket(backend, method => (method === 'hello' && !hello) || (method === 'accounts.list' && accounts), [], pushed);
  const boot = store.boot();
  await vi.waitFor(() => expect(store.providerOf(row.providerId)?.name).toBe('Kept agent'));
  expect(store.accounts.some(account => account.id !== row.accountId)).toBe(true);
  hello = true;
  await vi.waitFor(() => expect(store.providerOf(row.providerId)?.name).not.toBe('Kept agent'));
  const live = (await backend.call('accounts.list', {})).find(account => account.id === row.accountId)!;
  pushed.event!('accounts.updated', live);
  await vi.waitFor(() => expect(store.accountOf(row.accountId)).toEqual(live));
  await snapshots.purgeScope(scope);
  expect(store.accounts.map(account => account.id)).toEqual([row.accountId]);
  accounts = false;
  await boot;
});

test('an old favorite takes its account\'s label from the machine\'s account list, not from the copy\'s', async () => {
  const { store, backend, row, model, snapshots, scope } = await keptAgents(accounts => accounts.map(account => ({ ...account, label: 'Copy label' })));
  localStorage.setItem(FAVORITES_KEY, JSON.stringify([{ providerId: row.providerId, accountId: row.accountId, model: { id: model.id, name: model.name } }]));
  modelFavorites.load();
  onTestFinished(() => { localStorage.clear(); modelFavorites.load(); });
  let hello = false, accounts = true;
  onTestFinished(() => { accounts = false; });
  stubSocket(backend, method => (method === 'hello' && !hello) || (method === 'accounts.list' && accounts));
  const boot = store.boot();
  await vi.waitFor(() => expect(store.accountOf(row.accountId)?.label).toBe('Copy label'));
  hello = true;
  await vi.waitFor(() => expect(store.settings).not.toBeNull());
  const shared = () => localStorage.getItem(FAVORITES_CACHE_KEY) ?? '';
  expect(shared()).not.toContain('Copy label');
  await snapshots.purgeScope(scope);
  expect(shared()).not.toContain('Copy label');
  accounts = false;
  await boot;
  await vi.waitFor(() => expect(modelFavorites.current.items.map(item => item.model.id)).toContain(model.id));
  expect(shared()).not.toContain('Copy label');
});

/**
 * A launch from the copy on an ACP agent (OpenCode): its general list names no scale, and the model's own read waits
 * while `targeted` holds. `pushed.event` delivers a core event, as the core sends `providers.probed` beside its answer.
 */
async function lentScale() {
  const harness = await keptAgents();
  const { store, backend, row, key, model } = harness;
  const call = backend.call.bind(backend);
  const hold = { targeted: true, reads: 0 };
  onTestFinished(() => { hold.targeted = false; });
  const general = [{ id: model.id, name: model.name }];
  vi.spyOn(backend, 'call').mockImplementation((async (method: string, params: never) => {
    if (method === 'providers.probe') {
      if ((params as { model?: string }).model) {
        hold.reads++;
        while (hold.targeted) await new Promise(resolve => setTimeout(resolve, 5));
      }
      return { models: general, probedAt: Date.now() };
    }
    const answer = await call(method as never, params);
    return method === 'providers.list'
      ? { ...(answer as { loaded: { id: string }[] }), loaded: (answer as { loaded: { id: string }[] }).loaded.map(provider => provider.id === row.providerId ? { ...provider, protocol: 'acp' } : provider) }
      : answer;
  }) as never);
  let hello = false;
  const pushed: { event?: (method: string, params: unknown) => void } = {};
  stubSocket(backend, method => method === 'hello' && !hello, [], pushed);
  const boot = store.boot();
  await vi.waitFor(() => expect(store.probedModels[key]?.[0]?.name).toBe(model.name));
  hello = true;
  await boot;
  // The composer's first look asks for the general list.
  await store.probeModels(row.providerId, row.accountId);
  expect(store.probedModels[key]?.[0]?.effort).toBeUndefined();
  const shown = () => store.modelsOf(row.providerId, row.accountId).find(listed => listed.id === model.id)?.effort;
  // The core sends the list it answered as an event too.
  const redeliver = () => pushed.event!('providers.probed', { providerId: row.providerId, accountId: row.accountId, models: general });
  const push = (method: string, params: unknown) => pushed.event!(method, params);
  return { ...harness, hold, shown, redeliver, push };
}

test('a scale the copy lent an ACP agent\'s list is drawn over it, joins no cache, and goes with a purge', async () => {
  const { store, row, key, model, snapshots, scope, shown } = await lentScale();
  void store.probeModelEffort(row.providerId, row.accountId, model.id);
  expect(shown()).toEqual(model.effort);
  window.dispatchEvent(new Event('pagehide'));
  const cached = Object.keys(localStorage).filter(name => name.startsWith('boite.models.v1'))
    .map(name => (JSON.parse(localStorage.getItem(name) ?? '{}') as { models?: Record<string, { name: string; effort?: unknown }[]> }).models?.[key]);
  expect(cached).toContainEqual([{ id: model.id, name: model.name }]);
  await snapshots.purgeScope(scope);
  expect(shown()).toBeUndefined();
  expect(store.probedModels[key]?.[0]?.name).toBe(model.name);
});

test('the same general list delivered twice, as event and answer, keeps the lent scale until the model\'s own read answers', async () => {
  const { model, shown, redeliver } = await lentScale();
  expect(shown()).toEqual(model.effort);
  redeliver();
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(shown()).toEqual(model.effort);
});

test('a copy rewritten while a scale is lent keeps that scale for the next launch', async () => {
  const { snapshots, scope, backend, key, model, redeliver } = await lentScale();
  const writes = vi.spyOn(snapshots, 'writeList');
  redeliver();
  await vi.waitFor(() => expect(writes).toHaveBeenCalled(), { timeout: 3000 });
  await writes.mock.results.at(-1)!.value;
  const kept = (await snapshots.readList(scope, backend.core!.coreId!))?.list.agents?.models;
  expect(kept?.key).toBe(key);
  expect(kept?.list.find(listed => listed.id === model.id)?.effort).toEqual(model.effort);
});

test.each([
  ['its account changed', 'accounts.updated'],
  ['its agent dropped its catalog', 'providers.catalogsDropped'],
])('a scale the copy lent goes when %s: the next general list does not bring it back', async (_case, event) => {
  const { store, backend, row, key, model, shown, push } = await lentScale();
  expect(shown()).toEqual(model.effort);
  if (event === 'accounts.updated') push(event, (await backend.call('accounts.list', {})).find(account => account.id === row.accountId));
  else push(event, { providerIds: [row.providerId] });
  await vi.waitFor(() => expect(store.probedModels[key]).toBeUndefined());
  await store.probeModels(row.providerId, row.accountId);
  expect(store.probedModels[key]?.[0]?.name).toBe(model.name);
  expect(shown()).toBeUndefined();
});

test('a scale the machine named, still drawn over its forced reread, is written into both caches and drawn by the next launch', async () => {
  const { store, backend, threads, snapshots, scope, write } = await returning();
  const row = threads.find(thread => thread.id === 't-descriptors')!;
  const key = `${row.providerId}::${row.accountId}`;
  await write({ open: row.id });
  const model = { id: row.model ?? 'live-model', name: 'Live model' };
  const effort = { levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }], default: 'high' };
  const call = backend.call.bind(backend);
  const hold = { targeted: false };
  onTestFinished(() => { hold.targeted = false; });
  // An ACP agent (OpenCode): only the model's own read names its scale.
  vi.spyOn(backend, 'call').mockImplementation((async (method: string, params: never) => {
    if (method === 'providers.probe') {
      if (!(params as { model?: string }).model) return { models: [model], probedAt: Date.now() };
      while (hold.targeted) await new Promise(resolve => setTimeout(resolve, 5));
      return { models: [{ ...model, effort }], probedAt: Date.now() };
    }
    const answer = await call(method as never, params);
    return method === 'providers.list'
      ? { ...(answer as { loaded: { id: string }[] }), loaded: (answer as { loaded: { id: string }[] }).loaded.map(provider => provider.id === row.providerId ? { ...provider, protocol: 'acp' } : provider) }
      : answer;
  }) as never);
  stubSocket(backend, () => false);
  await store.boot();
  const shown = (on: Store) => on.modelsOf(row.providerId, row.accountId).find(listed => listed.id === model.id)?.effort;
  await store.probeModels(row.providerId, row.accountId);
  await store.probeModelEffort(row.providerId, row.accountId, model.id);
  expect(shown(store)).toEqual(effort);
  // A forced reread: the restarted agent's general list names no scale, the chip keeps the one it showed.
  await store.probeModels(row.providerId, row.accountId, true);
  expect(store.probedModels[key]?.[0]?.effort).toBeUndefined();
  expect(shown(store)).toEqual(effort);
  const writes = vi.spyOn(snapshots, 'writeList');
  window.dispatchEvent(new Event('pagehide'));
  await vi.waitFor(() => expect(writes).toHaveBeenCalled(), { timeout: 3000 });
  await writes.mock.results.at(-1)!.value;
  const cached = Object.keys(localStorage).filter(name => name.startsWith('boite.models.v1'))
    .map(name => (JSON.parse(localStorage.getItem(name) ?? '{}') as { models?: Record<string, ModelInfo[]> }).models?.[key]?.[0]?.effort);
  expect(cached).toEqual([effort]);
  const kept = (await snapshots.readList(scope, backend.core!.coreId!))?.list.agents?.models;
  expect(kept?.key).toBe(key);
  expect(kept?.list.find(listed => listed.id === model.id)?.effort).toEqual(effort);
  // The next launches, the model's own read held: the chip draws the scale before and after the general list.
  hold.targeted = true;
  const relaunch = async (fromCopy: boolean) => {
    const next = new Store();
    stores.push(next);
    let hello = !fromCopy;
    stubSocket(backend, method => method === 'hello' && !hello);
    const boot = next.boot();
    // Drawn from the copy before hello, as on a slow link.
    if (fromCopy) await vi.waitFor(() => expect(shown(next)).toEqual(effort));
    hello = true;
    await boot;
    await next.probeModels(row.providerId, row.accountId);
    expect(next.probedModels[key]?.[0]?.effort).toBeUndefined();
    expect(shown(next)).toEqual(effort);
    return next;
  };
  await relaunch(true);
  const rewritten = vi.spyOn(snapshots, 'writeList');
  window.dispatchEvent(new Event('pagehide'));
  await vi.waitFor(() => expect(rewritten).toHaveBeenCalled(), { timeout: 3000 });
  await rewritten.mock.results.at(-1)!.value;
  // A third launch the copy no longer serves: the plain cache alone still names the scale the machine named.
  await snapshots.purgeScope(scope);
  await relaunch(false);
});

test('agents the machine sends as an event before its answer let the models cache write go out, keeping the other accounts\' lists', async () => {
  const { store: first, backend, row, key, snapshots, rewrite } = await keptAgents();
  // A first launch read another account's list into the plain cache.
  const other = (await backend.call('accounts.list', {})).find(account => account.id === 'a-opencode')!;
  const otherKey = `${other.providerId}::${other.id}`;
  stubSocket(backend, () => false);
  await first.boot();
  await first.probeModels(other.providerId, other.id, true);
  const otherList = first.probedModels[otherKey];
  expect(otherList?.length).toBeGreaterThan(0);
  const writes = vi.spyOn(snapshots, 'writeList');
  window.dispatchEvent(new Event('pagehide'));
  await vi.waitFor(() => expect(writes).toHaveBeenCalled(), { timeout: 3000 });
  await writes.mock.results.at(-1)!.value;
  await rewrite();
  const store = new Store();
  stores.push(store);
  let hello = false, release = false;
  const pushed: { event?: (method: string, params: unknown) => void } = {};
  const answered = stubSocket(backend, method => (method === 'hello' && !hello) || (method === 'providers.list' && !release), [], pushed);
  const boot = store.boot();
  await vi.waitFor(() => expect(store.providerOf(row.providerId)?.name).toBe('Kept agent'));
  hello = true;
  await vi.waitFor(() => expect(answered).toContain('accounts.list'));
  // A list answered while the agents are still the copy's waits for the machine's.
  await store.probeModels(row.providerId, row.accountId, true);
  expect(store.providerOf(row.providerId)?.name).toBe('Kept agent');
  expect(store.probedModels[key]?.length).toBeGreaterThan(0);
  pushed.event!('providers.updated', await backend.call('providers.list', {}));
  // The page leaves while the outdated answer to its own list is still on its way.
  window.dispatchEvent(new Event('pagehide'));
  const cached = Object.keys(localStorage).filter(name => name.startsWith('boite.models.v1'))
    .map(name => (JSON.parse(localStorage.getItem(name) ?? '{}') as { models?: Record<string, ModelInfo[]> }).models?.[key]);
  expect(cached).toEqual([store.probedModels[key]]);
  const kept = Object.keys(localStorage).filter(name => name.startsWith('boite.models.v1'))
    .map(name => (JSON.parse(localStorage.getItem(name) ?? '{}') as { models?: Record<string, ModelInfo[]> }).models?.[otherKey]);
  expect(kept).toEqual([otherList]);
  release = true;
  await boot;
});

test('a send on a lent scale still asks the model\'s own read before it trusts the level', async () => {
  const { store, row, model, hold } = await lentScale();
  void store.prepareDraftChoice({ providerId: row.providerId, accountId: row.accountId, permissionMode: 'default', model: model.id, effort: 'high' }, { background: true });
  await vi.waitFor(() => expect(hold.reads).toBe(1));
});

test('the plain models cache comes back when the machine answers its accounts before its agents', async () => {
  const { store, backend, threads } = await returning();
  const row = threads.find(thread => thread.id === 't-descriptors')!;
  const key = `${row.providerId}::${row.accountId}`;
  stubSocket(backend, () => false);
  await store.boot();
  await store.probeModels(row.providerId, row.accountId, true);
  const list = store.probedModels[key];
  expect(list?.length).toBeGreaterThan(0);
  window.dispatchEvent(new Event('pagehide'));
  // The next launch, no copy of the agents kept: the agents' list lands after the accounts'.
  const next = new Store();
  stores.push(next);
  const answered = stubSocket(backend, method => method === 'providers.list' && !answered.includes('accounts.list'));
  await next.boot();
  expect(next.probedModels[key]).toEqual(list);
});

test('the plain models cache waits for the machine\'s own accounts: one renamed since is not matched against the copy\'s', async () => {
  const { store, backend, threads, write } = await returning();
  const row = threads.find(thread => thread.id === 't-descriptors')!;
  const key = `${row.providerId}::${row.accountId}`;
  stubSocket(backend, () => false);
  await store.boot();
  await store.probeModels(row.providerId, row.accountId, true);
  expect(store.probedModels[key]?.length).toBeGreaterThan(0);
  window.dispatchEvent(new Event('pagehide'));
  // The copy keeps the same agents, but no model list.
  await write({ agents: { providers: store.providers, accounts: store.accounts, models: null } });
  const label = store.accountOf(row.accountId)!.label;
  await backend.call('accounts.rename', { accountId: row.accountId, label: 'Renamed since' });
  const next = new Store();
  stores.push(next);
  let hello = false;
  const answered = stubSocket(backend, method => (method === 'hello' && !hello) || (method === 'accounts.list' && !answered.includes('providers.list')));
  const boot = next.boot();
  await vi.waitFor(() => expect(next.accountOf(row.accountId)?.label).toBe(label));
  hello = true;
  await boot;
  expect(next.accountOf(row.accountId)?.label).toBe('Renamed since');
  expect(next.probedModels[key]).toBeUndefined();
});

test('a model starred on an account still the copy\'s, its account list having failed, shares no label of the copy', async () => {
  const { store, backend, row, model } = await keptAgents(accounts => accounts.map(account => ({ ...account, label: 'Copy label' })));
  const call = backend.call.bind(backend);
  vi.spyOn(backend, 'call').mockImplementation((async (method: string, params: never) => {
    if (method === 'accounts.list') throw Object.assign(new Error('the accounts could not be listed'), { code: RpcErrorCode.Internal });
    return call(method as never, params);
  }) as never);
  onTestFinished(() => { localStorage.clear(); modelFavorites.load(); });
  let hello = false;
  stubSocket(backend, method => method === 'hello' && !hello);
  const boot = store.boot();
  await vi.waitFor(() => expect(store.accountOf(row.accountId)?.label).toBe('Copy label'));
  hello = true;
  await boot.catch(() => undefined);
  expect(store.accountOf(row.accountId)?.label).toBe('Copy label');
  store.toggleFavorite(row.providerId, row.accountId, model);
  expect(modelFavorites.current.items.map(item => item.model.id)).toContain(model.id);
  expect(localStorage.getItem(FAVORITES_CACHE_KEY) ?? '').not.toContain('Copy label');
});

test('the first look at the copy\'s model list asks the machine for its own without dropping the agent\'s catalog', async () => {
  const { store, backend, row, key, model } = await keptAgents();
  const asked: { method: string; params: Record<string, unknown> }[] = [];
  let hello = false;
  stubSocket(backend, method => method === 'hello' && !hello, asked);
  const boot = store.boot();
  await vi.waitFor(() => expect(store.probedModels[key]?.[0]?.name).toBe(model.name));
  hello = true;
  await boot;
  await store.probeModels(row.providerId, row.accountId);
  const probe = asked.find(frame => frame.method === 'providers.probe' && frame.params.accountId === row.accountId);
  expect(probe?.params).not.toHaveProperty('refresh');
});

test('the copy keeps the agents and the models of the open conversation\'s account', async () => {
  const { snapshots, store, scope, backend } = await returning();
  stubSocket(backend, () => false);
  await store.boot();
  await store.open('t-descriptors');
  const choice = chipChoice(store, store.openThread)!;
  const key = `${choice.providerId}::${choice.accountId}`;
  store.probedModels = { ...store.probedModels, [key]: [{ id: 'listed', name: 'Listed' }] };
  store.rememberStartupList();
  await vi.waitFor(async () => expect((await snapshots.readList(scope, backend.core!.coreId!))?.list).toMatchObject({
    at: expect.any(Number), open: 't-descriptors',
    agents: { providers: JSON.parse(JSON.stringify(store.providers)), accounts: JSON.parse(JSON.stringify(store.accounts)), models: { key, list: [{ id: 'listed', name: 'Listed' }] } }
  }), { timeout: 4000 });
});

test('a machine paired again at its address writes into its copy no agents the last connection listed', async () => {
  const { snapshots, store, backend, endpoint } = await returning();
  let holdAgents = false;
  stubSocket(backend, method => holdAgents && (method === 'providers.list' || method === 'accounts.list'));
  await store.boot();
  expect(store.providers.length).toBeGreaterThan(0);
  // Paired again with a new key, as the add form does: its projects and conversations come, its agents not yet.
  holdAgents = true;
  store.client?.close();
  store.detach();
  const repaired = { url: endpoint.url, token: 'new-key', paired: true };
  const scope = await tokenScope(repaired.url, repaired.token);
  void store.connectEndpoint(repaired);
  await vi.waitFor(() => expect(store.threads.length).toBeGreaterThan(0));
  store.rememberStartupList();
  const machine = backend.core!.coreId!;
  await vi.waitFor(async () => expect((await snapshots.readList(scope, machine))?.list.threads.length).toBeGreaterThan(0), { timeout: 4000 });
  expect((await snapshots.readList(scope, machine))?.list.agents).toBeUndefined();
  // Its own lists come: the copy keeps them.
  holdAgents = false;
  store.rememberStartupList();
  await vi.waitFor(async () => expect((await snapshots.readList(scope, machine))?.list.agents?.providers).toEqual(JSON.parse(JSON.stringify(store.providers))), { timeout: 4000 });
  expect(store.providers.length).toBeGreaterThan(0);
});

test('a core that sent one list and a catalog, then the client reaches another core, leaves neither behind', async () => {
  const { store, backend } = await returning();
  let holdAccounts = true, holdProviders = false;
  const pushed: Parameters<typeof stubSocket>[3] = {};
  stubSocket(backend, method => (holdAccounts && method === 'accounts.list') || (holdProviders && method === 'providers.list'), [], pushed);
  void store.boot().catch(() => undefined);
  await vi.waitFor(() => expect(store.providers.length).toBeGreaterThan(0), { timeout: 5000 });
  // The first core answered a catalog while its accounts were still on their way.
  store.probedModels = { ...store.probedModels, 'echo::from-first': [{ id: 'first-model', name: 'First model' }] };
  const client = store.client;
  holdProviders = true;
  pushed.core = { ...backend.core!, coreId: 'core-other' };
  pushed.drop!();
  await vi.waitFor(() => expect(store.core?.coreId).toBe('core-other'), { timeout: 5000 });
  expect(store.client).toBe(client);
  expect(store.providers).toEqual([]);
  expect(store.probedModels['echo::from-first']).toBeUndefined();
  holdAccounts = holdProviders = false;
});

test('a core that replaced the copy\'s providers but not its accounts leaves no provider behind on the next core', async () => {
  const { store, backend } = await keptAgents();
  let hello = false, holdAccounts = true, holdProviders = false;
  onTestFinished(() => { holdAccounts = holdProviders = false; });
  const pushed: Parameters<typeof stubSocket>[3] = {};
  stubSocket(backend, method => method === 'hello' ? !hello : (holdAccounts && method === 'accounts.list') || (holdProviders && method === 'providers.list'), [], pushed);
  const boot = store.boot().catch(() => undefined);
  await vi.waitFor(() => expect(store.providers.some(provider => provider.name === 'Kept agent')).toBe(true));
  hello = true;
  // The first core listed its providers; the accounts on screen are still the copy's.
  await vi.waitFor(() => {
    expect(store.providers.length).toBeGreaterThan(0);
    expect(store.providers.some(provider => provider.name === 'Kept agent')).toBe(false);
  }, { timeout: 5000 });
  expect(store.accounts.length).toBeGreaterThan(0);
  holdProviders = true;
  pushed.core = { ...backend.core!, coreId: 'core-other' };
  pushed.drop!();
  await vi.waitFor(() => expect(store.core?.coreId).toBe('core-other'), { timeout: 5000 });
  expect(store.providers).toEqual([]);
  expect(store.installStates).toEqual({});
  holdAccounts = holdProviders = false;
  await boot;
});

test('an account renamed while the link was down loses its model list, on screen and in the cache the next launch reads', async () => {
  const { store, backend } = await returning();
  const pushed: Parameters<typeof stubSocket>[3] = {};
  stubSocket(backend, () => false, [], pushed);
  await store.boot();
  const key = 'opencode::a-opencode';
  const cacheKey = 'boite.models.v1:' + JSON.stringify([store.endpointUrl, store.core?.dataDir]);
  const cached = () => JSON.parse(localStorage.getItem(cacheKey) ?? 'null') as { accounts: { id: string; label: string }[]; models: Record<string, unknown> } | null;
  await store.probeModels('opencode', 'a-opencode');
  const before = store.probedModels[key];
  expect(before?.length).toBeGreaterThan(0);
  await vi.waitFor(() => expect(cached()?.models[key]).toBeDefined(), { timeout: 4000 });
  // The client hears nothing of it: the core drops that account's list, and the next accounts.list names it anew.
  await backend.call('accounts.rename', { accountId: 'a-opencode', label: 'Renamed elsewhere' });
  pushed.drop!();
  await vi.waitFor(() => expect(store.accountOf('a-opencode')?.label).toBe('Renamed elsewhere'), { timeout: 5000 });
  expect(store.probedModels[key]).not.toBe(before);
  await vi.waitFor(() => expect(cached()?.accounts.find(account => account.id === 'a-opencode')?.label).toBe('Renamed elsewhere'), { timeout: 4000 });
  expect(cached()?.models[key]).toBeUndefined();
});

test('a socket that comes back on another core at the address drops the agents the last one listed, shown and kept', async () => {
  const { snapshots, store, backend, scope } = await returning();
  let holdAgents = false;
  const pushed: Parameters<typeof stubSocket>[3] = {};
  stubSocket(backend, method => holdAgents && (method === 'providers.list' || method === 'accounts.list'), [], pushed);
  await store.boot();
  const client = store.client;
  expect(store.providers.length).toBeGreaterThan(0);
  // The same client reaches another core that takes its key: its conversations come, its agents not yet.
  holdAgents = true;
  const other = 'core-other';
  pushed.core = { ...backend.core!, coreId: other };
  pushed.drop!();
  await vi.waitFor(() => expect(store.core?.coreId).toBe(other), { timeout: 5000 });
  expect(store.client).toBe(client);
  expect(store.providers).toEqual([]);
  expect(store.accounts).toEqual([]);
  store.rememberStartupList();
  await vi.waitFor(async () => expect((await snapshots.readList(scope, other))?.list.threads.length).toBeGreaterThan(0), { timeout: 4000 });
  expect((await snapshots.readList(scope, other))?.list.agents).toBeUndefined();
  holdAgents = false;
});

test('the copy\'s models leave no name behind when the machine answers as someone else', async () => {
  const { store, backend, row, key, model } = await keptAgents();
  let hello = false;
  let holdLists = true;
  stubSocket(backend, method => method === 'hello' ? !hello : holdLists, [], {}, 'session');
  const boot = store.boot();
  // Another account of the same agent, whose own list was never read: it names a model from what other lists said.
  const elsewhere = { providerId: row.providerId, accountId: 'another-test-account', model: model.id, effort: null, permissionMode: null };
  await vi.waitFor(() => expect(store.probedModels[key]?.[0]?.name).toBe(model.name));
  hello = true;
  await vi.waitFor(() => expect(store.startupListPainted).toBe(false));
  const held = store.probedModels[key];
  const named = store.modelOf(elsewhere as never)?.name;
  holdLists = false;
  await boot;
  expect(held).toBeUndefined();
  expect(named).not.toBe(model.name);
});

test('a model list that comes after the copy was written is written into it', async () => {
  const { snapshots, store, scope, backend } = await returning();
  const target = 't-descriptors';
  const machine = backend.core!.coreId!;
  stubSocket(backend, () => false);
  await store.boot();
  await store.open(target);
  await vi.waitFor(async () => expect((await snapshots.readList(scope, machine))?.list.open).toBe(target), { timeout: 4000 });
  const first = (await snapshots.readList(scope, machine))?.list.agents?.models;
  const thread = store.openThread!;
  await store.probeModels(thread.providerId, thread.accountId, true);
  expect(store.probedModels[`${thread.providerId}::${thread.accountId}`]?.length).toBeGreaterThan(0);
  await vi.waitFor(async () => expect((await snapshots.readList(scope, machine))?.list.agents?.models).not.toEqual(first), { timeout: 3000 });
});

test('a journal whose rows would fill the copy leaves room for the open conversation\'s agents', async () => {
  const { snapshots, store, scope, backend } = await returning();
  const target = 't-descriptors';
  const machine = backend.core!.coreId!;
  stubSocket(backend, () => false);
  await store.boot();
  await store.open(target);
  await vi.waitFor(async () => expect((await snapshots.readList(scope, machine))?.list.open).toBe(target), { timeout: 4000 });
  const writeList = vi.spyOn(snapshots, 'writeList');
  const thread = store.openThread!;
  const key = `${thread.providerId}::${thread.accountId}`;
  store.probedModels = { ...store.probedModels, [key]: [{ id: 'test-model', name: 'Test model' }] };
  // About 20 MB of rows, newer than the open conversation: more than the whole copy may hold.
  const template = store.threads.find(row => row.id === target)!;
  const rows = Array.from({ length: 400 }, (_, index) => ({ ...template, id: `t-filler-${index}`, title: index + 'a'.repeat(50_000), pinned: false, parentThreadId: null, updatedAt: template.updatedAt + 1 + index }));
  store.threads = [...store.threads, ...rows];
  store.rememberStartupList();
  await vi.waitFor(() => expect(writeList).toHaveBeenCalled(), { timeout: 4000 });
  expect(await writeList.mock.results.at(-1)?.value).not.toBe(false);
  const list = (await snapshots.readList(scope, machine))?.list;
  expect(list?.open).toBe(target);
  expect(list!.threads.length).toBeLessThan(rows.length);
  expect(list?.agents?.models?.key).toBe(key);
});

test('a model list too large for the copy leaves the copy its conversations', async () => {
  const { snapshots, store, scope, backend } = await returning();
  const target = 't-descriptors';
  const machine = backend.core!.coreId!;
  stubSocket(backend, () => false);
  await store.boot();
  await store.open(target);
  await vi.waitFor(async () => expect((await snapshots.readList(scope, machine))?.list.open).toBe(target), { timeout: 4000 });
  const writeList = vi.spyOn(snapshots, 'writeList');
  const thread = store.openThread!;
  const key = `${thread.providerId}::${thread.accountId}`;
  // About 20 MB of JSON: more than the whole copy may hold.
  const catalog = Array.from({ length: 400 }, (_, index) => ({ id: `test-model-${index}`, name: 'a'.repeat(50_000) }));
  store.probedModels = { ...store.probedModels, [key]: catalog };
  store.rememberStartupList();
  await vi.waitFor(() => expect(writeList).toHaveBeenCalled(), { timeout: 4000 });
  expect(await writeList.mock.results.at(-1)?.value).not.toBe(false);
  const list = (await snapshots.readList(scope, machine))?.list;
  expect(list?.open).toBe(target);
  expect(list?.agents).toBeUndefined();
});
