import { afterEach, expect, onTestFinished, test, vi } from 'vitest';
import type { Endpoint } from '../endpoint';
import { FakeClient } from '../fake-client';
import { Store } from '../store.svelte';
import { MemorySnapshotDb, ThreadSnapshots, setThreadSnapshots, transcriptKey } from '../thread-snapshots';
import { summaryOf } from '../thread-rows';

// The desktop shell whose own core does not start: it still knows the address that core last had.
const shell = vi.hoisted(() => ({ recorded: null as Endpoint | null, asked: 0 }));
vi.mock('../shell-platform', async (original) => ({ ...(await original<typeof import('../shell-platform')>()), desktopShell: () => true }));
vi.mock('../endpoint', async (original) => ({
  ...(await original<typeof import('../endpoint')>()),
  resolveEndpoint: async (_preferLocal: boolean, _approve: unknown, local: () => Promise<Endpoint | null>) => local(),
  recordedShellEndpoint: async () => shell.recorded,
  // A start that gives up at once, before the saved copy is even decrypted.
  fromTauri: async () => { shell.asked += 1; return null; },
  shellEndpointError: () => 'the core exited'
}));

const stores: Store[] = [];
afterEach(() => {
  for (const store of stores.splice(0)) store.detach();
  setThreadSnapshots(undefined);
  localStorage.clear();
});

async function tokenScope(url: string, token: string): Promise<string> {
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(JSON.stringify([url, token])));
  return 'token:' + Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
}

test('the desktop app whose own core does not start keeps the saved copy read-only, says why, and asks the shell again on Reconnect', async () => {
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const machine = 'core-local', endpoint: Endpoint = { url: 'http://127.0.0.1:4100', token: 'local-key', local: true };
  shell.recorded = endpoint;
  const scope = await tokenScope('local', endpoint.token);
  const source = new FakeClient({ delayMs: 0, coreId: machine });
  await source.connect();
  const projects = await source.call('projects.list', {});
  const thread = await source.call('threads.get', { threadId: 't-trace' });
  source.close();
  const list = { principal: 'owner' as const, projects, threads: [summaryOf(thread)], collapsed: [], open: null };
  expect(await snapshots.writeList(machine, scope, snapshots.markList(machine, scope, 'local'), list, () => true)).toBe(true);
  const key = transcriptKey(thread.id, scope);
  const page = new TextEncoder().encode(JSON.stringify({ thread, after: null }));
  expect(await snapshots.writePrepared(machine, key, snapshots.mark(machine, key, 'local'), page, () => true)).toBe(true);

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
