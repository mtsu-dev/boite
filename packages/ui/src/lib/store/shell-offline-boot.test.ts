import { afterEach, expect, onTestFinished, test, vi } from 'vitest';
import type { Endpoint } from '../endpoint';
import type { SocketLike } from '../client';
import { FakeClient } from '../fake-client';
import type { RpcMethodName, RpcParams, Thread } from '@boite/contracts';
import { Store } from '../store.svelte';
import { MemorySnapshotDb, ThreadSnapshots, setThreadSnapshots, threadSnapshots, transcriptKey, type StartupList } from '../thread-snapshots';
import { chipChoice } from '../composer-choice';
import { summaryOf } from '../thread-rows';

// The desktop shell whose own core does not start: it still knows the address that core last had.
const shell = vi.hoisted(() => ({ recorded: null as Endpoint | null, next: null as Endpoint | null, asked: 0 }));
vi.mock('../shell-platform', async (original) => ({ ...(await original<typeof import('../shell-platform')>()), desktopShell: () => true }));
vi.mock('../endpoint', async (original) => ({
  ...(await original<typeof import('../endpoint')>()),
  resolveEndpoint: async (_preferLocal: boolean, _approve: unknown, local: () => Promise<Endpoint | null>) => local(),
  recordedShellEndpoint: async () => shell.recorded,
  // A start that gives up at once, before the saved copy is even decrypted.
  fromTauri: async () => { shell.asked += 1; return shell.next; },
  shellEndpointError: () => 'the core exited'
}));

const stores: Store[] = [];
afterEach(() => {
  shell.next = null;
  for (const store of stores.splice(0)) store.detach();
  setThreadSnapshots(undefined);
  localStorage.clear();
});

async function tokenScope(url: string, token: string): Promise<string> {
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(JSON.stringify([url, token])));
  return 'token:' + Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
}

/** This device's copy of the shell core's machine: its list, and the page of each conversation in `ids`. */
async function seedCopy(ids: string[], kept?: (source: FakeClient, threads: Thread[]) => Promise<Partial<StartupList>>) {
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const machine = 'core-local', endpoint: Endpoint = { url: 'http://127.0.0.1:4100', token: 'local-key', local: true };
  shell.recorded = endpoint;
  const scope = await tokenScope('local', endpoint.token);
  const source = new FakeClient({ delayMs: 0, coreId: machine });
  await source.connect();
  const projects = await source.call('projects.list', {});
  const threads = await Promise.all(ids.map(threadId => source.call('threads.get', { threadId })));
  const extra = kept ? await kept(source, threads) : {};
  source.close();
  const list = { principal: 'owner' as const, projects, threads: threads.map(summaryOf), collapsed: [], open: null, ...extra };
  expect(await snapshots.writeList(machine, scope, snapshots.markList(machine, scope, 'local'), list, () => true)).toBe(true);
  for (const thread of threads) {
    const key = transcriptKey(thread.id, scope);
    const page = new TextEncoder().encode(JSON.stringify({ thread, after: null }));
    expect(await snapshots.writePrepared(machine, key, snapshots.mark(machine, key, 'local'), page, () => true)).toBe(true);
  }
  return { machine, threads };
}

test('the desktop app whose own core does not start keeps the saved copy read-only, says why, and asks the shell again on Reconnect', async () => {
  const thread = (await seedCopy(['t-trace'])).threads[0]!;
  const store = new Store();
  stores.push(store);
  store.visible = true;
  await store.boot();
  // The core's failure is said, and the copy it drew stays: its rows, and the conversation from this device.
  expect(store.error).toContain('the core exited');
  expect(store.offlineCopy).toBe(true);
  expect(store.threads.map(t => t.id)).toEqual([thread.id]);
  await store.open(thread.id);
  await vi.waitFor(() => expect(store.openThread?.messages.map(m => m.id)).toEqual(thread.messages.map(m => m.id)));
  // Nothing written against the copy waits to go out, whoever puts it to the queue.
  expect(store.queuePrompt(thread.id, { text: 'Not against a stale page', attachments: [] }, { choice: null })).toBe(false);
  expect(store.composerStates[thread.id]?.queued ?? []).toEqual([]);
  expect(store.error).toContain('saved copy');
  // Reconnect has a client to work on, and asks the shell for its core before any socket to the old address.
  expect(store.client).not.toBeNull();
  const asked = shell.asked, sockets: number[] = [];
  const Socket = globalThis.WebSocket;
  vi.stubGlobal('WebSocket', class extends Socket {
    constructor(url: string | URL, protocols?: string | string[]) { super(url, protocols); sockets.push(shell.asked - asked); }
  });
  onTestFinished(() => { vi.unstubAllGlobals(); });
  await store.connect().catch(() => undefined);
  expect(shell.asked).toBe(asked + 1);
  expect(sockets).toEqual([]);
  expect(store.offlineCopy).toBe(true);
});

test('the copy the desktop app draws before its core answers keeps the open conversation\'s models when the client attaches', async () => {
  // A scale only the copy's model list gives: the agent's own descriptor names no model.
  const model = { id: 'kept-model', name: 'Kept model', effort: { levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }], default: 'high' } };
  const { threads } = await seedCopy(['t-trace'], async (source, [thread]) => {
    const providers = (await source.call('providers.list', {})).loaded.map(provider => provider.id === thread!.providerId ? { ...provider, models: [] } : provider);
    const accounts = await source.call('accounts.list', {});
    return { open: thread!.id, agents: { providers, accounts, models: { key: `${thread!.providerId}::${thread!.accountId}`, list: [model] } } };
  });
  const thread = threads[0]!;
  const store = new Store();
  stores.push(store);
  store.visible = true;
  await store.boot();
  expect(store.offlineCopy).toBe(true);
  await vi.waitFor(() => expect(store.openThread?.id).toBe(thread.id));
  const choice = chipChoice(store, store.openThread)!;
  expect(store.modelOf({ ...choice, model: model.id })?.effort?.levels.map(level => level.id)).toEqual(['low', 'high']);
});

/** The shell starts the core again, on port 4200 unless `url` says, and a socket reaches it; its hello waits for `opened`, a conversation's page (`slowId`'s alone if named) for `pages`. */
async function coreOnNewPort(machine: string, opened: Promise<void> = Promise.resolve(), { url = 'http://127.0.0.1:4200', pages = Promise.resolve(), slowId = '' } = {}) {
  const core = new FakeClient({ delayMs: 0, coreId: machine });
  await core.connect();
  shell.next = { url, token: 'local-key', local: true };
  const sockets = { count: 0 };
  vi.stubGlobal('WebSocket', class implements SocketLike {
    onopen: SocketLike['onopen'] = null;
    onmessage: SocketLike['onmessage'] = null;
    onclose: SocketLike['onclose'] = null;
    onerror: SocketLike['onerror'] = null;
    constructor() { sockets.count += 1; void opened.then(() => this.onopen?.()); }
    send(raw: string) {
      const frame = JSON.parse(raw) as { id: number; method: RpcMethodName; params: RpcParams<RpcMethodName> };
      const answer = (body: object) => this.onmessage?.({ data: JSON.stringify({ id: frame.id, ...body }) });
      const slow = frame.method === 'threads.get' && (!slowId || (frame.params as { threadId?: string }).threadId === slowId);
      void (slow ? pages : Promise.resolve()).then(() => core.call(frame.method, frame.params)).then(result => answer({ result }), (error: { code: number; message: string }) => answer({ error: { code: error.code, message: error.message } }));
    }
    close() {}
  });
  onTestFinished(() => { vi.unstubAllGlobals(); core.close(); });
  return { core, sockets };
}

/** Boots on the copy and reads its older conversation from this device. */
async function readOlderFromCopy() {
  const { machine, threads } = await seedCopy(['t-trace', 't-scheduler']);
  const older = [...threads].sort((a, b) => a.updatedAt - b.updatedAt)[0]!;
  const store = new Store();
  stores.push(store);
  store.visible = true;
  await store.boot();
  await store.open(older.id);
  await vi.waitFor(() => expect(store.openThread?.messages.map(m => m.id)).toEqual(older.messages.map(m => m.id)));
  return { machine, older, store };
}

test('the shell core back on another port reopens the conversation read from its copy, archived there meanwhile, not the most recent one', async () => {
  const { machine, older, store } = await readOlderFromCopy();
  const { core } = await coreOnNewPort(machine);
  // Archived on the machine while it was away: no longer among the listed conversations.
  await core.call('threads.archive', { threadId: older.id, archived: true });
  await store.connect();
  expect(store.endpointUrl).toBe('http://127.0.0.1:4200');
  expect(store.connection).toBe('ready');
  expect(store.offlineCopy).toBe(false);
  expect(store.openThread?.id).toBe(older.id);
});

test('the shell core back on another port leaves a page the user opened during its hello', async () => {
  const { machine, store } = await readOlderFromCopy();
  let hello!: () => void;
  const { sockets } = await coreOnNewPort(machine, new Promise<void>(resolve => { hello = resolve; }));
  const connecting = store.connect();
  await vi.waitFor(() => expect(sockets.count).toBe(1));
  store.showSettings();
  hello();
  await connecting;
  expect(store.connection).toBe('ready');
  expect(store.page).toBe('settings');
});

test('every page read from the copy stays read-only after its machine answers, until the machine\'s own replaces it', async () => {
  const { machine, older, store } = await readOlderFromCopy();
  // A second conversation read from the copy: on screen when the machine answers, the older one back after.
  const other = store.threads.find(thread => thread.id !== older.id)!;
  await store.open(other.id);
  await vi.waitFor(() => expect(store.openThread?.messages.length).toBeGreaterThan(0));
  let release!: () => void;
  // The same port: the client reconnects where it was, and the conversations' pages are slow to come.
  await coreOnNewPort(machine, undefined, { url: 'http://127.0.0.1:4100', pages: new Promise<void>(resolve => { release = resolve; }) });
  const connecting = store.connect();
  await vi.waitFor(() => expect(store.connection).toBe('ready'));
  expect(store.offlineCopy).toBe(false);
  expect(store.queuePrompt(other.id, { text: 'Not against a stale page', attachments: [] }, { choice: null })).toBe(false);
  expect(store.error).toContain('saved copy');
  const back = store.open(older.id);
  await vi.waitFor(() => expect(store.openThread?.messages.map(m => m.id)).toEqual(older.messages.map(m => m.id)));
  expect(store.queuePrompt(older.id, { text: 'Not against a stale page', attachments: [] }, { choice: null })).toBe(false);
  release();
  await Promise.all([connecting, back]);
  await vi.waitFor(() => expect(store.fromCopy(older.id)).toBe(false));
  expect(store.openThread?.id).toBe(older.id);
});

test('a purge while the machine\'s page is on its way takes the copy\'s page off screen', async () => {
  const { machine, older, store } = await readOlderFromCopy();
  let release!: () => void;
  await coreOnNewPort(machine, undefined, { url: 'http://127.0.0.1:4100', pages: new Promise<void>(resolve => { release = resolve; }) });
  const connecting = store.connect();
  await vi.waitFor(() => expect(store.connection).toBe('ready'));
  expect(store.fromCopy(older.id)).toBe(true);
  await threadSnapshots()!.purgeMachine(machine);
  expect(store.openThread?.messages ?? []).toEqual([]);
  expect(store.fromCopy(older.id)).toBe(false);
  release();
  await connecting;
});

test('a purge while another conversation is on screen takes the copy\'s kept pages too', async () => {
  const { machine, older, store } = await readOlderFromCopy();
  const live = store.threads.find(thread => thread.id !== older.id)!;
  let release!: () => void;
  await coreOnNewPort(machine, undefined, { url: 'http://127.0.0.1:4100', slowId: older.id, pages: new Promise<void>(resolve => { release = resolve; }) });
  const connecting = store.connect();
  await vi.waitFor(() => expect(store.connection).toBe('ready'));
  await store.open(live.id);
  expect(store.fromCopy(older.id)).toBe(true);
  await threadSnapshots()!.purgeMachine(machine);
  // Opened again before the machine's page: nothing of the purged copy shows.
  const reopening = store.open(older.id);
  expect(store.openThread?.messages ?? []).toEqual([]);
  release();
  await Promise.all([connecting, reopening]);
});

test('a copy read still decrypting when the machine\'s page lands leaves that page sendable', async () => {
  const { machine, threads } = await seedCopy(['t-trace', 't-scheduler']);
  const older = [...threads].sort((a, b) => a.updatedAt - b.updatedAt)[0]!;
  const store = new Store();
  stores.push(store);
  store.visible = true;
  await store.boot();
  const snapshots = threadSnapshots()!, read = snapshots.read.bind(snapshots);
  let release!: () => void, decrypted = false;
  const gate = new Promise<void>(resolve => { release = resolve; });
  vi.spyOn(snapshots, 'read').mockImplementationOnce(async (...args) => { const page = await read(...args); decrypted = page !== undefined; await gate; return page; });
  await store.open(older.id);
  await vi.waitFor(() => expect(decrypted).toBe(true));
  await coreOnNewPort(machine, undefined, { url: 'http://127.0.0.1:4100' });
  await store.connect();
  await vi.waitFor(() => expect(store.openThread?.messages.length).toBeGreaterThan(0));
  release();
  await new Promise(resolve => setTimeout(resolve, 10));
  expect(store.fromCopy(older.id)).toBe(false);
});
