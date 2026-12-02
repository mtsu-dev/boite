import { afterEach, expect, onTestFinished, test, vi } from 'vitest';
import type { Endpoint } from '../endpoint';
import type { SocketLike } from '../client';
import { FakeClient } from '../fake-client';
import type { RpcMethodName, RpcParams } from '@boite/contracts';
import { Store } from '../store.svelte';
import { MemorySnapshotDb, ThreadSnapshots, setThreadSnapshots, transcriptKey } from '../thread-snapshots';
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
async function seedCopy(ids: string[]) {
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const machine = 'core-local', endpoint: Endpoint = { url: 'http://127.0.0.1:4100', token: 'local-key', local: true };
  shell.recorded = endpoint;
  const scope = await tokenScope('local', endpoint.token);
  const source = new FakeClient({ delayMs: 0, coreId: machine });
  await source.connect();
  const projects = await source.call('projects.list', {});
  const threads = await Promise.all(ids.map(threadId => source.call('threads.get', { threadId })));
  source.close();
  const list = { principal: 'owner' as const, projects, threads: threads.map(summaryOf), collapsed: [], open: null };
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

test('the shell core back on another port reopens the conversation read from its copy, not the most recent one', async () => {
  const { machine, threads } = await seedCopy(['t-trace', 't-scheduler']);
  const older = [...threads].sort((a, b) => a.updatedAt - b.updatedAt)[0]!;
  const store = new Store();
  stores.push(store);
  store.visible = true;
  await store.boot();
  await store.open(older.id);
  await vi.waitFor(() => expect(store.openThread?.messages.map(m => m.id)).toEqual(older.messages.map(m => m.id)));
  // The shell starts the core again on another port, and this socket reaches it.
  const core = new FakeClient({ delayMs: 0, coreId: machine });
  await core.connect();
  shell.next = { url: 'http://127.0.0.1:4200', token: 'local-key', local: true };
  vi.stubGlobal('WebSocket', class implements SocketLike {
    onopen: SocketLike['onopen'] = null;
    onmessage: SocketLike['onmessage'] = null;
    onclose: SocketLike['onclose'] = null;
    onerror: SocketLike['onerror'] = null;
    constructor() { void Promise.resolve().then(() => this.onopen?.()); }
    send(raw: string) {
      const frame = JSON.parse(raw) as { id: number; method: RpcMethodName; params: RpcParams<RpcMethodName> };
      const answer = (body: object) => this.onmessage?.({ data: JSON.stringify({ id: frame.id, ...body }) });
      void core.call(frame.method, frame.params).then(result => answer({ result }), (error: { code: number; message: string }) => answer({ error: { code: error.code, message: error.message } }));
    }
    close() {}
  });
  onTestFinished(() => { vi.unstubAllGlobals(); core.close(); });
  await store.connect();
  expect(store.endpointUrl).toBe('http://127.0.0.1:4200');
  expect(store.connection).toBe('ready');
  expect(store.offlineCopy).toBe(false);
  expect(store.openThread?.id).toBe(older.id);
});
