import { afterEach, expect, onTestFinished, test, vi } from 'vitest';
import { listedName, machineHealth, machineName, PRIMARY_PATIENCE_MS, SETTLE_WAIT_MS, Workspace, workspace as app } from './workspace.svelte';
import { isolated } from './bidi';
import { dictations } from './dictations.svelte';
import { reveal } from './reveal';
import { FOLLOW_AFTER_MS, followMachine } from './machine-routes';
import { primaryMachine } from './workspace-boot';
import { Store, store as primary } from './store.svelte';
import { FakeClient } from './fake-client';
import { WsClient, type SocketLike } from './client';
import { upsertEnvironment } from './endpoint';
import * as endpoints from './endpoint';
import * as shellPlatform from './shell-platform';
import * as draftJournal from './draft-journal';
import { PROTOCOL_VERSION, RpcErrorCode, type RpcMethodName, type Thread } from '@boite/contracts';
import { MemorySnapshotDb, setThreadSnapshots, ThreadSnapshots } from './thread-snapshots';
import { GroupLinks } from './group-links.svelte';
import { setLocaleSetting } from './i18n.svelte';

let workspace: Workspace | undefined;
afterEach(() => {
  delete window.__TAURI_INTERNALS__;
  vi.useRealTimers();
  window.history.replaceState(null, '', '/');
  vi.restoreAllMocks();
  workspace?.close();
  localStorage.clear();
});

test('old local labels become This computer while custom names stay intact', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  a.endpointUrl = 'http://127.0.0.1:41000';
  const machine = { id: a.endpointUrl, label: 'My computer', store: a };
  w.restoreProfile(machine);
  expect(machine.label).toBe('This computer');
  machine.label = 'Studio';
  w.restoreProfile(machine);
  expect(machine.label).toBe('Studio');
});

test('this computer\'s default name follows a language picked while the app runs', async () => {
  const { a, b } = await setup();
  a.localCore = false;
  a.endpointUrl = 'http://127.0.0.1:41000';
  b.endpointUrl = 'https://studio.tail.test';
  const before = app.machines, labels = () => app.machines.map((machine) => machine.label);
  app.machines = [{ id: a.endpointUrl, label: 'This computer', store: a }, { id: b.endpointUrl, label: 'Studio', store: b }];
  try {
    await setLocaleSetting('fr');
    expect(labels()).toEqual(['Cet ordinateur', 'Studio']);
    await setLocaleSetting('en');
    expect(labels()).toEqual(['This computer', 'Studio']);
    // Another machine already under the default name: this one speaks the language too, its address beside the name, and comes back after.
    app.machines = [app.machines[0]!, { id: b.endpointUrl, label: 'Cet ordinateur', store: b }];
    await setLocaleSetting('fr');
    expect(labels()).toEqual(['Cet ordinateur (127.0.0.1:41000)', 'Cet ordinateur']);
    await setLocaleSetting('en');
    expect(labels()).toEqual(['This computer', 'Cet ordinateur']);
    // A machine added again at that address keeps the name it came with: what the app knew of the one before went with it.
    app.machines = [{ id: a.endpointUrl, label: 'Replacement', store: a }];
    await setLocaleSetting('fr');
    expect(labels()).toEqual(['Replacement']);
    await setLocaleSetting('en');
    // A default name the owner typed is theirs.
    upsertEnvironment({ url: a.endpointUrl, token: 'fake', paired: true, label: 'This computer', named: true });
    app.machines = [{ id: a.endpointUrl, label: 'This computer', store: a }];
    await setLocaleSetting('fr');
    expect(labels()).toEqual(['This computer']);
    // Also when the browser keeps no storage: the name typed this session stays.
    localStorage.clear();
    await setLocaleSetting('en');
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('quota'); });
    app.customize(a.endpointUrl, 'Cet ordinateur');
    vi.restoreAllMocks();
    await setLocaleSetting('fr');
    await setLocaleSetting('en');
    expect(labels()).toEqual(['Cet ordinateur']);
  } finally {
    await setLocaleSetting('en');
    app.machines = before;
  }
});

test('"This computer" is never what a device that reaches another machine calls it: the machine says its own name', () => {
  const remote = { connection: 'ready', localCore: false, endpointUrl: 'https://studio.tail.test', core: { hostname: 'studio' } } as unknown as Store;
  // A phone or a browser holds the computer's default name: it is not that computer.
  expect(machineName({ id: 'https://studio.tail.test', label: 'This computer', store: remote })).toBe('studio');
  expect(listedName({ id: 'https://studio.tail.test', label: 'This computer', store: remote })).toBe('studio');
  // A name the user gave stays, and a core that says nothing keeps the label it has.
  expect(machineName({ id: 'https://studio.tail.test', label: 'Desk', store: remote })).toBe('Desk');
  // A phone that paired through the address lists the machine under it until named: the machine's name is shown.
  const paired = { ...remote, endpointUrl: 'http://127.0.0.1:7337' } as unknown as Store;
  expect(machineName({ id: 'http://127.0.0.1:7337', label: '127.0.0.1:7337', store: paired })).toBe('studio');
  expect(machineName({ id: 'http://127.0.0.1:7337', label: 'studio (127.0.0.1:7337)', store: paired })).toBe('studio (127.0.0.1:7337)');
  const silent = { ...remote, core: null } as unknown as Store;
  expect(machineName({ id: 'local', label: 'This computer', store: silent })).toBe('This computer');
  // Out of reach at launch, the phone still names it as it last answered, from the copy it kept.
  const away = { ...paired, connection: 'connecting', core: null, startupProjectIdentity: { hostname: 'studio', dataDir: '/d', channel: 'stable' } } as unknown as Store;
  expect(machineName({ id: 'http://127.0.0.1:7337', label: '127.0.0.1:7337', store: away })).toBe('studio');
});

test('a default name with no name of its own to give reads in the app\'s language', async () => {
  const silent = { connection: 'ready', localCore: false, endpointUrl: 'http://10.0.0.2:41000', core: null } as unknown as Store;
  await setLocaleSetting('fr');
  try {
    expect(machineName({ id: 'http://10.0.0.2:41000', label: 'This computer', store: silent })).toBe('Cet ordinateur');
    expect(machineName({ id: 'http://10.0.0.2:41000', label: 'Desk', store: silent })).toBe('Desk');
  } finally {
    await setLocaleSetting('en');
  }
});

test('restoring a remote selection also connects the shell local core', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  a.endpointUrl = 'http://remote.test';
  Object.defineProperty(window, '__TAURI_INTERNALS__', { value: {}, configurable: true });
  vi.spyOn(a, 'boot').mockResolvedValue();
  vi.spyOn(endpoints, 'fromTauri').mockResolvedValue({ url: 'http://127.0.0.1:41000', token: 'test', local: true });
  const add = vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  expect(add).toHaveBeenCalledWith({ url: 'http://127.0.0.1:41000', token: 'test', local: true }, 'This computer');
});

test('a remote selection beside a shell core that did not start keeps this computer\'s saved copy, read-only', async () => {
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const { w, a, b } = await setup();
  const rows = JSON.parse(JSON.stringify(b.threads.slice(0, 2))) as typeof b.threads;
  a.localCore = false;
  a.endpointUrl = 'http://remote.test';
  Object.defineProperty(window, '__TAURI_INTERNALS__', { value: {}, configurable: true });
  vi.spyOn(a, 'boot').mockResolvedValue();
  const local = { url: 'http://127.0.0.1:41000', token: 'local-key', local: true };
  const fromTauri = vi.spyOn(endpoints, 'fromTauri').mockResolvedValue(null);
  vi.spyOn(endpoints, 'recordedShellEndpoint').mockResolvedValue(local);
  vi.spyOn(endpoints, 'shellEndpointError').mockReturnValue('the core exited');
  // Every socket opened, by address: the copy's own machine is never dialled at its old one.
  const dialled: string[] = [];
  const Socket = globalThis.WebSocket;
  vi.stubGlobal('WebSocket', class extends Socket { constructor(url: string | URL, protocols?: string | string[]) { super(url, protocols); dialled.push(String(url)); } });
  onTestFinished(() => { vi.unstubAllGlobals(); });
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(JSON.stringify(['local', local.token])));
  const scope = 'token:' + Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, '0')).join('');
  const list = { principal: 'owner' as const, projects: [], threads: rows, collapsed: [], open: null };
  await snapshots.writeList('core-local', scope, snapshots.markList('core-local', scope, 'local'), list, () => true);
  try {
    await w.boot();
    const kept = w.machines.find((m) => m.id === local.url);
    expect(kept?.label).toBe('This computer');
    expect(kept?.store.offlineCopy).toBe(true);
    expect(kept?.store.localCore).toBe(true);
    expect(kept?.store.error).toContain('the core exited');
    expect(kept?.store.threads.map((t) => t.id)).toEqual(rows.map((t) => t.id));
    // Its Reconnect asks the app for its core again, and still dials nothing while there is none.
    const asked = fromTauri.mock.calls.length;
    await kept!.store.connect().catch(() => undefined);
    expect(fromTauri.mock.calls.length).toBe(asked + 1);
    expect(dialled.filter((url) => url.includes('41000'))).toEqual([]);
    expect(kept?.store.offlineCopy).toBe(true);
  } finally {
    setThreadSnapshots(undefined);
  }
});

test('closing while the shell endpoint loads does not add a machine afterward', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  a.endpointUrl = 'http://remote.test';
  Object.defineProperty(window, '__TAURI_INTERNALS__', { value: {}, configurable: true });
  vi.spyOn(a, 'boot').mockResolvedValue();
  let resolveLocal!: (endpoint: endpoints.Endpoint) => void;
  const local = new Promise<endpoints.Endpoint>((resolve) => { resolveLocal = resolve; });
  const fromTauri = vi.spyOn(endpoints, 'fromTauri').mockReturnValue(local);
  const add = vi.spyOn(w, 'add');
  const boot = w.boot();
  await waitFor(() => fromTauri.mock.calls.length === 1);
  w.close();
  resolveLocal({ url: 'http://127.0.0.1:41000', token: 'test', local: true });
  await boot;
  expect(add).not.toHaveBeenCalled();
  expect(w.machines).toEqual([]);
});

test('an old endpoint connection cannot update a newer workspace lifecycle', async () => {
  const { w } = await setup();
  let release!: () => void;
  const connected = new Promise<void>((resolve) => { release = resolve; });
  vi.spyOn(Store.prototype, 'connectEndpoint').mockImplementation(async function (this: Store) {
    await connected;
    this.connection = 'ready';
  });
  const endpoint = { url: 'http://late.test', token: 'test', paired: true };
  const adding = w.add(endpoint, 'Old name');
  await waitFor(() => w.machines.some((machine) => machine.id === endpoint.url));
  const late = w.machines.find((machine) => machine.id === endpoint.url)!;
  w.close();
  const current = { ...late, label: 'New name' };
  w.machines = [current];
  release();
  expect(await adding).toBe(false);
  expect(w.machines[0]?.label).toBe('New name');
  expect(endpoints.readEnvironments().some((saved) => saved.url === endpoint.url)).toBe(false);
});

test('a pairing link replaces the key of a machine that never stopped connecting', async () => {
  const { w, a } = await setup();
  const url = 'https://core.test';
  a.endpointUrl = url;
  w.machines = [{ id: url, label: 'This PC', store: a }];
  const connect = vi.spyOn(Store.prototype, 'connectEndpoint').mockImplementation(async function (this: Store) {
    this.connection = 'ready';
  });
  // Answering: the link is refused and the working connection is left alone.
  expect(await w.pair(`${url}/?grant=g1`, '')).toBe(false);
  expect(w.error).toBe('This machine is already connected.');
  expect(connect).not.toHaveBeenCalled();
  // Retrying a refused key forever, as a phone whose session is gone does.
  a.connection = 'connecting';
  expect(await w.pair(`${url}/?grant=g2`, '')).toBe(true);
  expect(connect).toHaveBeenCalledWith({ url, grant: 'g2', token: '' }, true);
  expect(w.error).toBeNull();
  expect(w.machines).toHaveLength(1);
});

test.each(['primary', 'secondary'] as const)('a %s pairing persists its reload endpoint before draft hydration finishes', async (kind) => {
  const { w, a, b } = await setup();
  b.client?.close(); b.detach();
  const primaryUrl = 'https://primary.test';
  const pairedUrl = kind === 'primary' ? primaryUrl : 'https://secondary.test';
  const coreId = 'f'.repeat(64);
  a.endpointUrl = primaryUrl;
  a.localCore = false;
  w.machines = [{ id: primaryUrl, label: 'Primary', store: a }];
  const previous = { url: primaryUrl, token: 'fixture-primary', paired: true };
  if (kind === 'primary') {
    a.connection = 'closed';
    endpoints.clearStoredEndpoint();
  } else endpoints.storeEndpoint(previous);
  let release!: () => void;
  const gate = new Promise<null>(resolve => { release = () => resolve(null); });
  const read = vi.spyOn(draftJournal, 'readDraftJournal').mockReturnValue(gate);
  const backend = new FakeClient({ delayMs: 0, coreName: 'Paired machine' });
  await backend.connect();
  class PairingSocket {
    onopen: (() => void) | null = null;
    onmessage: ((event: { data: string }) => void) | null = null;
    onclose: ((event: { code: number }) => void) | null = null;
    onerror: (() => void) | null = null;
    constructor() { queueMicrotask(() => this.onopen?.()); }
    send(raw: string) {
      const frame = JSON.parse(raw) as { id: number; method: RpcMethodName; params: never };
      void backend.call(frame.method, frame.params).then(result => {
        const answer = frame.method === 'hello'
          ? { core: { ...backend.core, coreId }, principal: 'session', device: 'fixture-device' } : result;
        this.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', id: frame.id, result: answer }) });
      }, error => this.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', id: frame.id,
        error: { code: RpcErrorCode.Internal, message: String(error) } }) }));
    }
    close() { this.onclose?.({ code: 1000 }); }
  }
  vi.stubGlobal('WebSocket', PairingSocket);
  let settled = false;
  const pairing = w.pair(`${pairedUrl}/?grant=fixture-grant`, '').then(ok => { settled = true; return ok; });
  try {
    await waitFor(() => read.mock.calls.length === 1);
    expect(w.machines.find(machine => machine.id === pairedUrl)?.store.connection).toBe('ready');
    expect(settled).toBe(false);
    expect(endpoints.readEnvironments().find(entry => entry.url === pairedUrl)).toMatchObject({ token: '', signs: coreId });
    const expected = kind === 'primary' ? { url: pairedUrl, token: '', paired: true, signs: coreId } : previous;
    expect(endpoints.readStoredEndpoint()).toEqual(expected);
    expect(await endpoints.resolveEndpoint()).toEqual(expected);
    release();
    expect(await pairing).toBe(true);
    expect(endpoints.readStoredEndpoint()).toEqual(expected);
  } finally {
    release(); await pairing;
    w.close(); backend.close();
    vi.unstubAllGlobals();
  }
});

test.each(['stands', 'stands, over the entry of the admission before', 'stands, over the entry of the admission before, its first hello unanswered', 'ends before the hello', 'ends as the hello answers'] as const)('a machine reached by a ticket keeps the key its hello hands only while what it was issued for stands: %s', async (when) => {
  const { w } = await setup();
  const stands = when.startsWith('stands'), over = when.includes('admission before');
  // The first socket closes before its hello answers: add says so, and the client's next hello, with the same ticket, takes the key.
  let unanswered = when.endsWith('unanswered');
  const member = { coreId: 'b'.repeat(64), groupId: 'grp' };
  const tickets: unknown[] = [];
  const url = 'https://member.test';
  const backend = new FakeClient({ delayMs: 0, coreName: 'Member' });
  await backend.connect();
  class TicketSocket {
    onopen: (() => void) | null = null;
    onmessage: ((event: { data: string }) => void) | null = null;
    onclose: ((event: { code: number }) => void) | null = null;
    onerror: (() => void) | null = null;
    constructor() { queueMicrotask(() => this.onopen?.()); }
    send(raw: string) {
      const frame = JSON.parse(raw) as { id: number; method: RpcMethodName; params: never };
      if (frame.method === 'hello') tickets.push((frame.params as { ticket?: string }).ticket);
      if (frame.method === 'hello' && unanswered) { unanswered = false; queueMicrotask(() => this.onclose?.({ code: 1006 })); return; }
      void backend.call(frame.method, frame.params).then(result => {
        const answer = frame.method === 'hello'
          ? { core: { ...backend.core, coreId: 'b'.repeat(64) }, principal: 'session', session: { id: 'fixture-session', token: 'fixture-key' } } : result;
        this.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', id: frame.id, result: answer }) });
      }, () => undefined);
    }
    close() { this.onclose?.({ code: 1000 }); }
  }
  vi.stubGlobal('WebSocket', TicketSocket);
  // The machine was saved here under the admission before; the next one's key reaches the same entry.
  const entry = { id: url, label: 'Member', store: new Store(), ...member, epoch: 1 };
  if (over) w.machines = [...w.machines, entry];
  // Asked before the hello, then as it answers, after the ticket was spent: the admission or the route may have ended at either.
  const check = vi.fn(() => stands || when === 'ends as the hello answers' && check.mock.calls.length === 1);
  try {
    const added = await w.add({ url, token: '', ticket: 'fixture-ticket', ...member, epoch: over ? 2 : 1 }, 'Member', true, check);
    // Refused, the key is written nowhere: neither the remembered machines nor the one the page opens on.
    if (!stands) expect(JSON.stringify({ ...localStorage })).not.toContain('fixture-key');
    expect(added).toBe(stands && !when.endsWith('unanswered'));
    expect(w.machines.some(machine => machine.id === url)).toBe(stands);
    if (when.endsWith('unanswered')) {
      expect(w.machines.find((machine) => machine.id === url)!.epoch).toBe(1);
      await vi.waitFor(() => expect(entry.store.connection).toBe('ready'), { timeout: 3_000 });
    }
    expect(check).toHaveBeenCalled();
    // Ended before the hello, the ticket goes nowhere.
    expect(tickets).toEqual(when === 'ends before the hello' ? [] : when.endsWith('unanswered') ? ['fixture-ticket', 'fixture-ticket'] : ['fixture-ticket']);
    // The entry says the admission its key is now of, as the group reads it.
    if (over) expect(w.machines.find((machine) => machine.id === url)).toMatchObject({ ...member, epoch: 2 });
  } finally {
    w.close(); backend.close();
    vi.unstubAllGlobals();
  }
});

test('in the Android app the first machine added is the page\'s, even after a first add that failed left it detached', async () => {
  const { w, a } = await setup();
  vi.spyOn(shellPlatform, 'mobileApp').mockReturnValue(true);
  a.endpointUrl = null;
  a.localCore = false;
  w.machines = [{ id: 'local', label: 'Local', store: a }];
  const attempts: Store[] = [];
  vi.spyOn(Store.prototype, 'connectEndpoint').mockImplementation(async function (this: Store, endpoint: endpoints.Endpoint) {
    attempts.push(this);
    this.endpointUrl = endpoint.url;
    // The first, a ticket, opens nothing; the second answers.
    this.connection = attempts.length === 1 ? 'closed' : 'ready';
  });
  expect(await w.add({ url: 'https://first.test', token: '', ticket: 't' }, 'First', true)).toBe(false);
  // The page's store was tried and left out of the list, its address still set.
  expect(attempts[0]).toBe(a);
  expect(w.machines.some((machine) => machine.store === a)).toBe(false);
  expect(await w.add({ url: 'https://second.test', token: '', signs: 'f'.repeat(64) }, 'Second', true)).toBe(true);
  expect(attempts[1]).toBe(a);
  expect(w.machines.find((machine) => machine.store === a)?.id).toBe('https://second.test');
});

test('a second machine never takes a name already listed, and a link says which machine it reaches', async () => {
  const { w } = await setup();
  vi.spyOn(Store.prototype, 'connectEndpoint').mockImplementation(async function (this: Store) {
    this.connection = 'ready';
  });
  // Typed after a machine already listed: the address tells them apart.
  expect(await w.pair('https://other.test/?grant=g1', 'Local')).toBe(true);
  expect(w.machines.map((machine) => machine.label)).toEqual(['Local', 'Remote', 'Local (other.test)']);
  expect(endpoints.readEnvironments().find((saved) => saved.url === 'https://other.test')).toBeUndefined();
  // Renamed onto another machine's name: same rule, and the first holder keeps its own.
  w.customize('remote', 'local');
  expect(w.machines.map((machine) => machine.label)).toEqual(['Local', 'local (remote)', 'Local (other.test)']);
  expect(w.linkTarget('https://other.test/?grant=g2')).toMatchObject({ host: 'other.test', machine: { label: 'Local (other.test)' } });
  expect(w.linkTarget('https://new.test:8443/?grant=g3')).toEqual({ host: 'new.test:8443', machine: null });
  expect(w.linkTarget('not a link')).toBeNull();
});

async function waitFor(check: () => boolean): Promise<void> {
  for (let attempt = 0; attempt < 200; attempt++) {
    if (check()) return;
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  throw new Error('workspace did not reach the expected state');
}

test('an empty local core yields to the remembered journal on the same computer', async () => {
  const { w, a, b } = await setup();
  a.localCore = true;
  a.threads = [];
  a.core = { ...a.core!, hostname: 'desktop', dataDir: '/fresh-dev' };
  b.core = { ...b.core!, hostname: 'desktop', dataDir: '/existing' };
  a.endpointUrl = 'http://local.test';
  upsertEnvironment({ url: 'http://saved.test', token: 'fake', paired: true, label: 'Studio' });
  const boot = vi.spyOn(a, 'boot').mockResolvedValue();
  vi.spyOn(w, 'add').mockImplementation(async () => {
    w.machines = [...w.machines, {id: 'http://saved.test', label: 'Studio', store: b}];
    return true;
  });
  const restore = vi.spyOn(a, 'switchEnvironment').mockImplementation(async () => {
    a.core = b.core;
    a.threads = b.threads;
    a.localCore = false;
  });
  await w.boot();
  expect(boot).toHaveBeenCalledWith();
  expect(restore).toHaveBeenCalledWith('http://saved.test');
  expect(w.machines).toHaveLength(1);
  expect(w.machines[0]?.label).toBe('Studio');
  expect(a.threads.length).toBeGreaterThan(0);
});
test('a machine the group brought never becomes the page core by claiming this computer\'s name, and its key over plain HTTP waits to be vetted', async () => {
  const { w, a, b } = await setup();
  a.localCore = true;
  a.threads = [];
  a.core = { ...a.core!, hostname: 'desktop', dataDir: '/fresh-dev' };
  b.core = { ...b.core!, hostname: 'desktop', dataDir: '/elsewhere' };
  a.endpointUrl = 'http://local.test';
  upsertEnvironment({ url: 'http://local.test', token: 'fake', paired: true, label: 'Local', coreId: 'a', groupId: 'grp' });
  upsertEnvironment({ url: 'http://10.0.0.7:1', token: 'fake', paired: true, label: 'Studio', coreId: 'b', groupId: 'grp' });
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'fake', paired: true, label: 'Retired', coreId: 'c', groupId: 'grp' });
  const vet = vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => held.filter((env) => env.coreId !== 'c'));
  // The page opened on a pairing link for its own machine: the exchange takes the group's mark off the saved entry.
  vi.spyOn(a, 'boot').mockImplementation(async () => { endpoints.rememberSession({ url: 'http://local.test', token: '', grant: 'g' }, 'by-hand'); });
  const add = vi.spyOn(w, 'add').mockImplementation(async (endpoint) => {
    w.machines = [...w.machines, { id: endpoint.url, label: 'Studio', store: b, coreId: 'b', groupId: 'grp' }];
    return true;
  });
  const restore = vi.spyOn(a, 'switchEnvironment').mockResolvedValue();
  await w.boot();
  expect(vet.mock.calls[0]![0].map((env) => env.coreId)).toEqual(['a', 'b', 'c']);
  // The key that was refused is never sent; the one that stands is.
  expect(add.mock.calls.map(([endpoint]) => endpoint.url)).toEqual(['http://10.0.0.7:1']);
  expect(restore).not.toHaveBeenCalled();
  expect(w.machines.map((machine) => [machine.id, machine.coreId])).toEqual([['http://local.test', undefined], ['http://10.0.0.7:1', 'b']]);
});

test('the shell\'s own core sheds a group mark an earlier Machines page saved on it, and asks a member\'s ticket again', async () => {
  const { w, a } = await setup();
  const LOCAL = 'http://127.0.0.1:41000', A = 'https://pve.test:18443';
  a.localCore = true;
  a.endpointUrl = LOCAL;
  // What the Machines page saved on it before: a machine the group brought, in the list and as the stored core.
  const mark = { coreId: 'skoll', groupId: 'grp', epoch: 1 };
  upsertEnvironment({ url: LOCAL, token: 'local-key', paired: false, label: 'This computer', ...mark });
  endpoints.storeEndpoint({ url: LOCAL, token: 'local-key', ...mark });
  vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => held);
  // The shell's core connects as it does at every start: its entry at that address goes (`rememberShellLocal`).
  vi.spyOn(a, 'boot').mockImplementation(async () => { endpoints.refreshLocalEnvironment({ url: LOCAL, token: 'local-key', local: true }); });
  const add = vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  // Its group lists boite, whose key died: the shell's own core vouches for it, and a ticket is asked of it.
  a.group = { id: 'grp', name: 'Home', self: 'skoll', devices: [], cores: [{ coreId: 'skoll', name: 'skoll', addresses: [LOCAL], epoch: 1 }, { coreId: 'boite', name: 'boite', addresses: [A], epoch: 1 }] };
  a.groupKnown = true;
  const client = a.client!, call = client.call.bind(client);
  const ticket = vi.spyOn(client, 'call').mockImplementation(async (method, params) => (method === 'group.ticket' ? { ticket: 'fresh' } : call(method, params)) as never);
  await new GroupLinks(w, { reach: async (addresses) => addresses[0] ?? null, secure: () => false }).reconcile();
  await vi.waitFor(() => expect(ticket).toHaveBeenCalledWith('group.ticket', { coreId: 'boite', url: A }));
  await vi.waitFor(() => expect(add).toHaveBeenCalledWith({ url: A, token: '', ticket: 'fresh', coreId: 'boite', groupId: 'grp', epoch: 1 }, 'boite', true, expect.any(Function)));
  // Gone where it was saved too, the keys kept: the next start reads no mark.
  expect(endpoints.readStoredEndpoint()).toEqual({ url: LOCAL, token: 'local-key' });
  expect(endpoints.readEnvironments().filter((env) => env.url === LOCAL && env.coreId !== undefined)).toEqual([]);
});

test('the window opens on a machine paired by hand when the key of the one it would open on is refused at start', async () => {
  const { w, a } = await setup();
  endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'old', paired: true });
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'old', paired: true, label: 'Retired', coreId: 'c', groupId: 'grp' });
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  const vet = vi.spyOn(w.groups, 'vet').mockImplementation(async (held, anchors) => {
    expect(anchors).toEqual([{ url: 'https://anchor.test', token: 'hand', paired: true }]);
    for (const env of held) endpoints.removeEnvironment(env.url);
    return [];
  });
  // By the time the page core connects, the refused key is no longer the one it would send.
  const boot = vi.spyOn(a, 'boot').mockImplementation(async () => {
    expect(endpoints.readStoredEndpoint()).toMatchObject({ url: 'https://anchor.test', token: 'hand' });
  });
  vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  expect(vet).toHaveBeenCalledTimes(1);
  expect(boot).toHaveBeenCalledTimes(1);
});

test('a refused key is sent nowhere: not through a link that reopens its core, not read back once it was the last entry', async () => {
  const { w, a } = await setup();
  // The answer takes a moment, as a question over the network does: nothing may be sent meanwhile.
  const refuse = () => vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => {
    await new Promise((resolve) => setTimeout(resolve, 10));
    for (const env of held) endpoints.removeEnvironment(env.url);
    return [];
  });
  vi.spyOn(w, 'add').mockResolvedValue(true);
  // A page sends the owner to `?core=` of a machine the group brought: the link waits for the answer like the stored core does.
  endpoints.storeEndpoint({ url: 'https://anchor.test', token: 'hand', paired: true });
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'old', paired: true, label: 'Retired', coreId: 'c', groupId: 'grp' });
  window.history.replaceState(null, '', '/?core=http%3A%2F%2F10.0.0.8%3A1');
  let vet = refuse();
  const boot = vi.spyOn(a, 'boot').mockImplementation(async () => {
    expect(endpoints.readEnvironments().map((env) => env.url)).toEqual(['https://anchor.test']);
  });
  await w.boot();
  expect(vet).toHaveBeenCalledTimes(1);
  expect(boot).toHaveBeenCalledTimes(1);
  window.history.replaceState(null, '', '/');

  // In the shell, the only saved machine is one the group brought and the window was left on it.
  localStorage.clear();
  Object.defineProperty(window, '__TAURI_INTERNALS__', { value: {}, configurable: true });
  vi.spyOn(endpoints, 'fromTauri').mockResolvedValue({ url: 'http://127.0.0.1:41000', token: 'test', local: true });
  endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'old', paired: true });
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'old', paired: true, label: 'Retired', coreId: 'c', groupId: 'grp' });
  vet.mockRestore();
  vet = refuse();
  boot.mockImplementation(async () => {
    // Its key is gone from both places, and the emptied list did not seed it back as a machine paired by hand.
    expect(endpoints.readStoredEndpoint()).toBeNull();
    expect(endpoints.readEnvironments()).toEqual([]);
  });
  await w.boot();
  expect(vet.mock.calls[0]![1]).toEqual([{ url: 'http://127.0.0.1:41000', token: 'test', local: true }]);
  expect(boot).toHaveBeenCalledTimes(2);

  // A link to a core nobody knows, which the owner may decline: the stored core it would fall back on is asked about all the same.
  delete window.__TAURI_INTERNALS__;
  localStorage.clear();
  endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'old', paired: true });
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'old', paired: true, label: 'Retired', coreId: 'c', groupId: 'grp' });
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  window.history.replaceState(null, '', '/?core=https%3A%2F%2Funknown.example');
  vet.mockRestore();
  vet = refuse();
  boot.mockImplementation(async () => {
    expect(endpoints.readStoredEndpoint()).toMatchObject({ url: 'https://anchor.test', token: 'hand' });
  });
  await w.boot();
  window.history.replaceState(null, '', '/');
  expect(vet).toHaveBeenCalledTimes(1);
  expect(boot).toHaveBeenCalledTimes(3);
});

test('a machine the group brought stays the group\'s to drop when its key is refused as the window opens on it', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  a.endpointUrl = 'https://b.example';
  upsertEnvironment({ url: 'https://b.example', token: 'old', paired: true, label: 'B', coreId: 'b', groupId: 'grp' });
  // The hello is refused: the dead key and its saved entry go during the boot.
  vi.spyOn(a, 'boot').mockImplementation(async () => { endpoints.removeEnvironment('https://b.example', 'old'); });
  vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  expect(w.machines[0]).toMatchObject({ id: 'https://b.example', coreId: 'b', groupId: 'grp' });

  // The entry goes during the boot and the window connects all the same, on a key a link brought:
  // written again, the entry is still one the group brought.
  upsertEnvironment({ url: 'https://b.example', token: 'old', paired: true, label: 'B', coreId: 'b', groupId: 'grp' });
  vi.spyOn(a, 'boot').mockImplementation(async () => {
    endpoints.removeEnvironment('https://b.example', 'old');
    endpoints.storeEndpoint({ url: 'https://b.example', token: 'from-a-link', paired: true });
  });
  await w.boot();
  expect(endpoints.readEnvironments().find((env) => env.url === 'https://b.example')).toMatchObject({ token: 'from-a-link', coreId: 'b', groupId: 'grp' });
  expect(w.machines[0]).toMatchObject({ coreId: 'b', groupId: 'grp' });

  // A pairing link the owner said yes to, opened during the boot: the entry it wrote is the owner's, and stays so.
  vi.spyOn(a, 'boot').mockImplementation(async () => {
    endpoints.rememberSession({ url: 'https://b.example', token: '', grant: 'g' }, 'by-hand');
    endpoints.storeEndpoint({ url: 'https://b.example', token: 'by-hand', paired: true });
  });
  await w.boot();
  const entry = endpoints.readEnvironments().find((env) => env.url === 'https://b.example')!;
  expect([entry.token, entry.coreId, w.machines[0]!.coreId]).toEqual(['by-hand', undefined, undefined]);
});

test('a stored core the group brought is still one when the list has no entry left for it', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  a.endpointUrl = 'http://10.0.0.8:1';
  // Another window dropped the saved entry; this key, from an earlier ticket, stayed as the core the window opens on.
  // The list is written first: a list never written would be seeded from that core, admission and all.
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'earlier', paired: true, coreId: 'c', groupId: 'grp', epoch: 2 });
  const vet = vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => held);
  vi.spyOn(a, 'boot').mockResolvedValue();
  vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  // Asked about before its key is sent, and listed as the group's, so the group can drop it.
  // With the admission it was given for: a mark of that admission holds it back, one of an earlier admission does not.
  expect(vet.mock.calls[0]![0].map((env) => [env.url, env.coreId, env.epoch])).toEqual([['http://10.0.0.8:1', 'c', 2]]);
  expect(w.machines[0]).toMatchObject({ id: 'http://10.0.0.8:1', coreId: 'c', groupId: 'grp', epoch: 2 });
  expect(endpoints.readEnvironments().find((env) => env.url === 'http://10.0.0.8:1')).toMatchObject({ coreId: 'c', groupId: 'grp', epoch: 2 });
});

test('the stored core is vetted with the key the window opens on, not a later one another window saved at its address', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  // Another window saved the key of the machine's second admission where this window opens on the first's.
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'later', paired: true, label: 'PC', coreId: 'c', groupId: 'grp', epoch: 2 });
  endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'earlier', paired: true, coreId: 'c', groupId: 'grp', epoch: 1 });
  // The group dropped the first admission: its key stands no more, the second's does.
  const vet = vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => held.filter((env) => env.epoch !== 1));
  const opened: (string | undefined)[] = [];
  vi.spyOn(a, 'boot').mockImplementation(async () => {
    const endpoint = endpoints.readStoredEndpoint();
    opened.push(endpoint?.token);
    a.endpointUrl = endpoint?.url ?? null;
  });
  const added = vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  expect(vet.mock.calls[0]![0].map((env) => [env.url, env.token, env.epoch])).toContainEqual(['http://10.0.0.8:1', 'earlier', 1]);
  expect(opened).toEqual(['hand']);
  // The later key still stands, and goes where it was saved.
  expect(added.mock.calls.map(([endpoint]) => endpoint.token)).toContain('later');
});

test('the window opens on no key another window stored while the one it read was being vetted, unless that key is vetted too', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'kept', paired: true, coreId: 'c', groupId: 'grp', epoch: 2 });
  // While the key it read is vetted, another window stores the key of an admission the group dropped.
  const vet = vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => {
    if (vet.mock.calls.length === 1) endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'dropped', paired: true, coreId: 'c', groupId: 'grp', epoch: 1 });
    return held.filter((env) => env.epoch !== 1);
  });
  const opened: (string | undefined)[] = [];
  vi.spyOn(a, 'boot').mockImplementation(async () => {
    const endpoint = endpoints.readStoredEndpoint();
    opened.push(endpoint?.token);
    a.endpointUrl = endpoint?.url ?? null;
  });
  vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  expect(opened).toEqual(['hand']);
});

test('a link opens its machine and still connects the stored core another window renewed while the start vetted it', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'kept', paired: true, coreId: 'c', groupId: 'grp', epoch: 1 });
  window.history.replaceState(null, '', '/?core=https%3A%2F%2Fanchor.test');
  try {
    // While the stored core is vetted, another window renews its key and selects it; the second look vets that one too.
    const vet = vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => {
      if (vet.mock.calls.length === 1) {
        const renewed = { url: 'http://10.0.0.8:1', token: 'renewed', paired: true, coreId: 'c', groupId: 'grp', epoch: 2 };
        upsertEnvironment({ ...renewed, label: 'PC' });
        endpoints.storeEndpoint(renewed);
      }
      return held;
    });
    vi.spyOn(a, 'boot').mockImplementation(async () => {
      a.endpointUrl = 'https://anchor.test';
    });
    const added = vi.spyOn(w, 'add').mockResolvedValue(true);
    await w.boot();
    expect(added.mock.calls.map(([endpoint]) => endpoint.token)).toContain('renewed');
  } finally {
    window.history.replaceState(null, '', '/');
  }
});

test('a machine whose key another window renewed during the start is connected once that key is vetted too', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  endpoints.storeEndpoint({ url: 'https://anchor.test', token: 'hand', paired: true });
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'old', paired: true, label: 'PC', coreId: 'c', groupId: 'grp', epoch: 1 });
  const vet = vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => {
    if (vet.mock.calls.length === 1) upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'new', paired: true, label: 'PC', coreId: 'c', groupId: 'grp', epoch: 2 });
    return held;
  });
  vi.spyOn(a, 'boot').mockImplementation(async () => {
    a.endpointUrl = 'https://anchor.test';
  });
  const added = vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  expect([added.mock.calls.map(([endpoint]) => endpoint.token), vet.mock.calls.at(-1)![0].map((env) => env.token)]).toEqual([['new'], ['new']]);
});

test('a window opened on an earlier key than the one saved at its address keeps both where they are, each under its own admission', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'later', paired: true, label: 'PC', coreId: 'c', groupId: 'grp', epoch: 2 });
  endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'earlier', paired: true, coreId: 'c', groupId: 'grp', epoch: 1 });
  // No machine paired by hand answers: every key stands.
  vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => held);
  vi.spyOn(a, 'boot').mockImplementation(async () => {
    a.endpointUrl = endpoints.readStoredEndpoint()?.url ?? null;
  });
  vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  const saved = endpoints.readEnvironments().find((env) => env.url === 'http://10.0.0.8:1');
  expect([w.machines[0]?.epoch, saved?.token, saved?.epoch]).toEqual([1, 'later', 2]);
});

test('a key refused at start leaves the one another window selected at that address meanwhile, vetted in turn', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'one', paired: true, coreId: 'c', groupId: 'grp', epoch: 1 });
  // While admission 1's key is vetted, another window saves and selects admission 2's at that address.
  const vet = vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => {
    if (vet.mock.calls.length === 1) {
      upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'two', paired: true, label: 'PC', coreId: 'c', groupId: 'grp', epoch: 2 });
      endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'two', paired: true, coreId: 'c', groupId: 'grp', epoch: 2 });
    }
    return held.filter((env) => env.epoch !== 1);
  });
  const opened: (string | undefined)[] = [];
  vi.spyOn(a, 'boot').mockImplementation(async () => {
    const endpoint = endpoints.readStoredEndpoint();
    opened.push(endpoint?.token);
    a.endpointUrl = endpoint?.url ?? null;
  });
  vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  expect(opened).toEqual(['two']);
});

test('a link opens on no key another window saved at its address while the one it named was being vetted, unless that key is vetted too', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  endpoints.storeEndpoint({ url: 'https://anchor.test', token: 'hand', paired: true });
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'one', paired: true, label: 'PC', coreId: 'c', groupId: 'grp', epoch: 1 });
  window.history.replaceState(null, '', '/?core=http%3A%2F%2F10.0.0.8%3A1');
  try {
    // The roster answers without the member; meanwhile another window saves admission 2's key at that address.
    const vet = vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => {
      if (vet.mock.calls.length === 1) upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'two', paired: true, label: 'PC', coreId: 'c', groupId: 'grp', epoch: 2 });
      for (const env of held) endpoints.removeBrought(env.url, { coreId: env.coreId!, groupId: 'grp', ...(env.epoch === undefined ? {} : { epoch: env.epoch }) }, env.epoch);
      return [];
    });
    const linked: (string | undefined)[] = [];
    vi.spyOn(a, 'boot').mockImplementation(async () => {
      linked.push(endpoints.readEnvironments().find((env) => env.url === 'http://10.0.0.8:1')?.token);
    });
    vi.spyOn(w, 'add').mockResolvedValue(true);
    await w.boot();
    expect(linked).toEqual([undefined]);
  } finally {
    window.history.replaceState(null, '', '/');
  }
});

test('a window counts itself under the key its boot attached, though another window stores a later one at that address during the hello', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  const first = { url: 'http://10.0.0.8:1', token: 'one', paired: true, coreId: 'c', groupId: 'grp', epoch: 1 };
  upsertEnvironment({ ...first, label: 'PC' });
  endpoints.storeEndpoint(first);
  vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => held);
  let attached = null as endpoints.Endpoint | null;
  vi.spyOn(a, 'attached', 'get').mockImplementation(() => attached);
  vi.spyOn(a, 'boot').mockImplementation(async () => {
    attached = endpoints.readStoredEndpoint();
    a.endpointUrl = attached?.url ?? null;
    // While its hello on key one is out, another window saves and selects admission 2's key there.
    upsertEnvironment({ ...first, token: 'two', epoch: 2, label: 'PC' });
    endpoints.storeEndpoint({ ...first, token: 'two', epoch: 2 });
  });
  vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  expect([attached?.token, w.machines[0]?.epoch]).toEqual(['one', 1]);
});

test('a window that pairs by hand at start with the group machine it was stored on counts that machine as paired by hand', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'group', paired: true, label: 'PC', coreId: 'c', groupId: 'grp', epoch: 1 });
  endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'group', paired: true, coreId: 'c', groupId: 'grp', epoch: 1 });
  vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => held);
  // The start follows a link with a grant for that address, which the owner accepts.
  vi.spyOn(a, 'attached', 'get').mockReturnValue({ url: 'http://10.0.0.8:1', token: '', grant: 'g' });
  vi.spyOn(a, 'boot').mockImplementation(async () => {
    endpoints.rememberSession({ url: 'http://10.0.0.8:1', token: '', grant: 'g' }, 'by-hand');
    endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'by-hand', paired: true });
    a.endpointUrl = 'http://10.0.0.8:1';
  });
  vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  expect([w.machines[0]?.coreId, w.machines[0]?.epoch]).toEqual([undefined, undefined]);
});

test('the stored core paired by hand stays when the group\'s key another window saved at its address passes the vetting', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  // A ticket another window asked for saved the group's key there, after the owner opened that machine with a key of their own.
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'group', paired: true, label: 'PC', coreId: 'c', groupId: 'grp', epoch: 1 });
  endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'own', paired: true });
  vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => held);
  const opened: (string | undefined)[] = [];
  vi.spyOn(a, 'boot').mockImplementation(async () => {
    const endpoint = endpoints.readStoredEndpoint();
    opened.push(endpoint?.token);
    a.endpointUrl = endpoint?.url ?? null;
  });
  vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  // Only the key the window opens on, refused, sends it elsewhere: that one was not the group's to vet.
  expect(opened).toEqual(['own']);
});

test('an entry that went during the start comes back under the admission of the key the window opened on', async () => {
  const { w, a } = await setup();
  a.localCore = false;
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  // The list has the key of the machine's second admission where this window opens on the first's.
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'later', paired: true, label: 'PC', coreId: 'c', groupId: 'grp', epoch: 2 });
  endpoints.storeEndpoint({ url: 'http://10.0.0.8:1', token: 'earlier', paired: true, coreId: 'c', groupId: 'grp', epoch: 1 });
  vi.spyOn(w.groups, 'vet').mockImplementation(async (held) => held);
  vi.spyOn(a, 'boot').mockImplementation(async () => {
    a.endpointUrl = endpoints.readStoredEndpoint()?.url ?? null;
    // Another window let go of the entry meanwhile.
    endpoints.removeEnvironment('http://10.0.0.8:1');
  });
  vi.spyOn(w, 'add').mockResolvedValue(true);
  await w.boot();
  expect(endpoints.readEnvironments().find((env) => env.url === 'http://10.0.0.8:1')).toMatchObject({ token: 'earlier', epoch: 1 });
});

test('a machine the group brings again under a later admission is held under that admission', async () => {
  const { w } = await setup();
  const pc = 'f'.repeat(64);
  const url = `http://10.0.0.1:1/group/relay/${pc}`;
  // Still listed from its first admission, its connection lost: the group's new ticket reaches it at the same route.
  const held = new Store();
  held.connection = 'closed';
  w.machines = [...w.machines, { id: url, label: 'PC', store: held, coreId: pc, groupId: 'grp', epoch: 1 }];
  // Read while it connects: a mark of the first admission heard then must let the new socket be too.
  const during: (number | undefined)[] = [];
  let answers = true;
  let spends = false;
  vi.spyOn(Store.prototype, 'connectEndpoint').mockImplementation(async function (this: Store, _endpoint, _primary, accept?: (spent: boolean) => boolean) {
    during.push(w.machines.find((machine) => machine.id === url)?.epoch);
    if (spends) accept?.(true);
    this.connection = answers ? 'ready' : 'closed';
  });
  expect(await w.add({ url, token: '', ticket: 't', coreId: pc, groupId: 'grp', epoch: 2 }, 'PC', true)).toBe(true);
  // A mark of the first admission then lets it be.
  expect(w.machines.find((machine) => machine.id === url)).toMatchObject({ coreId: pc, groupId: 'grp', epoch: 2 });
  // A ticket of a third that does not get in leaves the entry under the admission of the key it still holds.
  held.connection = 'closed';
  answers = false;
  expect(await w.add({ url, token: '', ticket: 't3', coreId: pc, groupId: 'grp', epoch: 3 }, 'PC', true)).toBe(false);
  expect([during, w.machines.find((machine) => machine.id === url)?.epoch]).toEqual([[2, 3], 2]);
  // A fourth whose hello took the key, its socket closing before it is ready, stays under the admission of the key it now holds.
  spends = true;
  expect(await w.add({ url, token: '', ticket: 't4', coreId: pc, groupId: 'grp', epoch: 4 }, 'PC', true)).toBe(false);
  expect(w.machines.find((machine) => machine.id === url)?.epoch).toBe(4);
});

test('a window whose machine the group dropped falls back on a machine paired by hand, never on the address it dropped', async () => {
  const { w, a } = await setup();
  a.endpointUrl = 'http://10.0.0.8:1';
  w.machines = [{ id: 'http://10.0.0.8:1', label: 'Retired', store: a, coreId: 'c', groupId: 'grp' }];
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'old', paired: true, label: 'Retired', coreId: 'c', groupId: 'grp' });
  upsertEnvironment({ url: 'https://anchor.test', token: 'hand', paired: true, label: 'Anchor' });
  const order: string[] = [];
  vi.spyOn(a, 'switchEnvironment').mockImplementation(async (url) => { order.push(`switch ${url}`); a.endpointUrl = url; });
  vi.spyOn(a, 'forgetEnvironment').mockImplementation(async (url) => { order.push(`forget ${url}`); endpoints.removeEnvironment(url); });
  await w.dropPrimary('http://10.0.0.8:1');
  expect(order).toEqual(['switch https://anchor.test', 'forget http://10.0.0.8:1']);
  expect(w.machines.map((machine) => [machine.id, machine.coreId])).toEqual([['https://anchor.test', undefined]]);
});

test('a window served by the machine the group dropped stays closed rather than reach it again with no key', async () => {
  const { w, a, b } = await setup();
  const origin = window.location.origin;
  a.endpointUrl = origin;
  w.machines = [{ id: origin, label: 'Dropped', store: a, coreId: 'c', groupId: 'grp' }, { id: 'https://anchor.test', label: 'Anchor', store: b }];
  // Its saved entry is the only one: the pairing of the other machine was forgotten in another window.
  upsertEnvironment({ url: origin, token: 'old', paired: true, label: 'Dropped', coreId: 'c', groupId: 'grp' });
  const select = vi.spyOn(w, 'select').mockResolvedValue();
  await w.dropPrimary(origin);
  expect(a.connection).toBe('closed');
  expect(a.client).toBeNull();
  expect(endpoints.readEnvironments()).toEqual([]);
  // The window shows the machine paired by hand that is still connected.
  expect(select).toHaveBeenCalledWith(b);
});

test('a machine the group drops goes from this window, and its saved entry only while it is still the group\'s', async () => {
  const { w, b } = await setup();
  const url = 'http://10.0.0.7:1';
  w.machines = [...w.machines.filter((machine) => machine.store !== b), { id: url, label: 'Studio', store: b, coreId: 'b', groupId: 'grp' }];
  // Another window paired it by hand meanwhile: the entry is the owner's, with a key of its own.
  upsertEnvironment({ url, token: 'by-hand', paired: true, label: 'Studio' });
  await w.remove(url);
  expect(w.machines.some((machine) => machine.id === url)).toBe(false);
  expect(endpoints.readEnvironments().find((env) => env.url === url)).toMatchObject({ token: 'by-hand' });
  // Still the entry the group brought: it goes.
  upsertEnvironment({ url: 'http://10.0.0.8:1', token: 'from-group', paired: true, label: 'Other', coreId: 'c', groupId: 'grp' });
  w.machines = [...w.machines, { id: 'http://10.0.0.8:1', label: 'Other', store: new Store(), coreId: 'c', groupId: 'grp' }];
  await w.remove('http://10.0.0.8:1');
  expect(endpoints.readEnvironments().some((env) => env.url === 'http://10.0.0.8:1')).toBe(false);
});

test('a machine the group brought is written back as one when its entry went while it connected', async () => {
  const { w } = await setup();
  vi.spyOn(Store.prototype, 'connectEndpoint').mockImplementation(async function (this: Store) {
    // Another window dropped the entry while this one was saying hello.
    endpoints.removeEnvironment('http://10.0.0.7:1');
    this.connection = 'ready';
  });
  upsertEnvironment({ url: 'http://10.0.0.7:1', token: 'from-group', paired: true, label: 'Studio', coreId: 'b', groupId: 'grp' });
  expect(await w.add({ url: 'http://10.0.0.7:1', token: 'from-group', paired: true, coreId: 'b', groupId: 'grp' }, 'Studio', true)).toBe(true);
  expect(endpoints.readEnvironments().find((env) => env.url === 'http://10.0.0.7:1')).toMatchObject({ coreId: 'b', groupId: 'grp' });
});

test('a key refused late does not take away the pairing another window made meanwhile', () => {
  const url = 'http://10.0.0.5:9000';
  upsertEnvironment({ url, token: 'new-by-hand', paired: true });
  expect(endpoints.removeEnvironment(url, 'old-from-group')).toHaveLength(1);
  expect(endpoints.removeEnvironment(url, 'new-by-hand')).toEqual([]);
});

test('a notification link reaches the page core before a remembered machine answers', async () => {
  const { w, a } = await setup();
  a.endpointUrl = window.location.origin;
  upsertEnvironment({ url: 'http://offline.test', token: 'fake', paired: true, label: 'Offline' });
  const boot = vi.spyOn(a, 'boot').mockResolvedValue();
  // A remote that never answers, as an offline LAN host hangs.
  vi.spyOn(w, 'add').mockReturnValue(new Promise<boolean>(() => {}));
  void w.boot('t-scheduler');
  await waitFor(() => boot.mock.calls.length === 1);
  expect(boot).toHaveBeenCalledWith(false, 't-scheduler');
});

test('a notification link from another remembered machine opens there once it connects', async () => {
  const { w, a, b } = await setup();
  a.endpointUrl = 'http://remote.test';
  b.endpointUrl = window.location.origin;
  const id = b.threads[0]!.id;
  upsertEnvironment({ url: window.location.origin, token: 'fake', paired: true, label: 'Page' });
  vi.spyOn(a, 'boot').mockResolvedValue();
  vi.spyOn(w, 'add').mockImplementation(async () => {
    w.machines = [...w.machines, { id: window.location.origin, label: 'Page', store: b }];
    return true;
  });
  await w.boot(id);
  expect(w.active).toBe(b);
  expect(b.openThread?.id).toBe(id);
});

/** A phone paired with a laptop, which also holds a key for a server of the same group. */
async function phoneOfTwo() {
  const { w, a, b } = await setup();
  a.localCore = false;
  a.endpointUrl = 'https://laptop.test';
  b.endpointUrl = 'https://server.test';
  // Named by the owner: the fake core reports its own name, which would take an untyped one's place.
  upsertEnvironment({ url: 'https://laptop.test', token: 'laptop-key', paired: true, label: 'Laptop', named: true });
  upsertEnvironment({ url: 'https://server.test', token: 'server-key', paired: true, label: 'Server' });
  endpoints.storeEndpoint({ url: 'https://laptop.test', token: 'laptop-key', paired: true });
  let answer!: (connected: boolean) => void;
  const add = vi.spyOn(w, 'add').mockImplementation(() => new Promise<boolean>((resolve) => {
    answer = (connected) => {
      if (connected) w.machines = [...w.machines, { id: 'https://server.test', label: 'Server', store: b }];
      resolve(connected);
    };
  }));
  return { w, a, b, add, server: (connected = true) => answer(connected) };
}

test('a remembered machine with a copy here is listed with the window\'s before any hello, keeps a pick made there, and still connects after', async () => {
  const snapshots = new ThreadSnapshots({ db: new MemorySnapshotDb(), subtle: crypto.subtle });
  setThreadSnapshots(snapshots);
  const { w, a, b } = await setup();
  const rows = JSON.parse(JSON.stringify(b.threads.slice(0, 2))) as typeof b.threads;
  b.client?.close(); b.detach();
  w.machines = [];
  a.localCore = false;
  a.endpointUrl = 'https://laptop.test';
  upsertEnvironment({ url: 'https://laptop.test', token: 'laptop-key', paired: true, label: 'Laptop', named: true });
  upsertEnvironment({ url: 'https://server.test', token: 'server-key', paired: true, label: 'Server', named: true });
  endpoints.storeEndpoint({ url: 'https://laptop.test', token: 'laptop-key', paired: true });
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(JSON.stringify(['https://server.test', 'server-key'])));
  const scope = 'token:' + Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, '0')).join('');
  const list = { principal: 'owner' as const, projects: [], threads: rows, collapsed: [], open: null };
  await snapshots.writeList('core-server', scope, snapshots.markList('core-server', scope, 'https://server.test'), list, () => true);
  // Another computer: its own name, so it is not taken for an alias of the laptop.
  const backend = new FakeClient({ delayMs: 0, coreName: 'Server' });
  await backend.connect();
  // What the server's list holds when its socket opens: the copy stays on screen through the handshake.
  let drawn: Store | undefined;
  const opened: { url: string; rows: number }[] = [];
  class ServerSocket {
    onopen: (() => void) | null = null;
    onmessage: ((event: { data: string }) => void) | null = null;
    onclose: ((event: { code: number }) => void) | null = null;
    onerror: (() => void) | null = null;
    constructor(url: string) {
      opened.push({ url, rows: drawn?.threads.length ?? 0 });
      queueMicrotask(() => this.onopen?.());
    }
    send(raw: string) {
      const frame = JSON.parse(raw) as { id: number; method: RpcMethodName; params: never };
      void backend.call(frame.method, frame.params).then((result) => {
        const answer = frame.method === 'hello' ? { core: { ...backend.core, coreId: 'core-server' }, principal: 'owner' } : result;
        this.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', id: frame.id, result: answer }) });
      }, (error) => this.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', id: frame.id,
        error: { code: RpcErrorCode.Internal, message: String(error) } }) }));
    }
    close() { this.onclose?.({ code: 1000 }); }
  }
  vi.stubGlobal('WebSocket', ServerSocket);
  let answer!: () => void;
  vi.spyOn(a, 'boot').mockReturnValue(new Promise<void>((resolve) => { answer = resolve; }));
  try {
    const booting = w.boot();
    await waitFor(() => w.previews.length === 1);
    drawn = w.previews[0]!.store;
    // Both machines are listed while the laptop has not answered, the server from its copy, with no socket.
    expect(w.machinesOr(a).map((machine) => machine.id)).toEqual(['https://laptop.test', 'https://server.test']);
    expect(drawn.threads.map((row) => row.id)).toEqual(rows.map((row) => row.id));
    expect(drawn.client).toBeNull();
    await w.select(drawn, rows[0]!.id);
    expect(opened).toEqual([]);
    // Picked there, the server is what the window shows: the list still has the laptop, and the server under its own name.
    expect(w.active).toBe(drawn);
    expect(w.machinesOr(drawn).map((machine) => [machine.id, machine.store])).toEqual([['https://laptop.test', a], ['https://server.test', drawn]]);
    expect(w.machinesOr(drawn)[1]!.label).toBe('Server');
    answer();
    await booting;
    expect(opened).toEqual([expect.objectContaining({ rows: rows.length })]);
    expect(opened[0]!.url).toContain('server.test');
    // The store drawn from the copy is the one connected, and the window stays on the thread picked there.
    expect(w.machines.map((machine) => machine.store)).toEqual([a, drawn]);
    expect(w.previews).toEqual([]);
    expect(drawn.connection).toBe('ready');
    expect(w.active).toBe(drawn);
    expect(drawn.openThread?.id).toBe(rows[0]!.id);
  } finally {
    w.close(); backend.close();
    setThreadSnapshots(undefined);
    vi.unstubAllGlobals();
  }
});

test('a remembered machine that never finishes connecting does not keep the group links from looking for good', async () => {
  vi.useFakeTimers();
  const { w, a } = await phoneOfTwo();
  vi.spyOn(a, 'boot').mockResolvedValue(undefined);
  void w.boot();
  await vi.advanceTimersByTimeAsync(SETTLE_WAIT_MS - 1);
  expect(w.settled).toBe(false);
  await vi.advanceTimersByTimeAsync(1);
  expect(w.settled).toBe(true);
});

test('a machine the group named that opens nothing with the device key is not left in the list', async () => {
  const { w } = await setup();
  vi.spyOn(Store.prototype, 'connectEndpoint').mockImplementation(async function (this: Store) {
    this.connection = 'closed';
  });
  expect(await w.add({ url: 'https://member.test', token: '', signs: 'f'.repeat(64) }, 'Member', true)).toBe(false);
  expect(w.machines.some((machine) => machine.id === 'https://member.test')).toBe(false);
});

test('a laptop switched off does not keep the phone waiting: the server is connected without it and the window opens there', async () => {
  vi.useFakeTimers();
  const { w, a, b, add, server } = await phoneOfTwo();
  // No answer and no refusal either, as a machine that is off leaves a socket.
  a.connection = 'connecting';
  a.booted = false;
  vi.spyOn(a, 'boot').mockReturnValue(new Promise<void>(() => {}));
  void w.boot();
  await vi.advanceTimersByTimeAsync(PRIMARY_PATIENCE_MS - 1);
  expect(add).not.toHaveBeenCalled();
  expect(w.waiting).toBe(true);
  await vi.advanceTimersByTimeAsync(1);
  expect(add).toHaveBeenCalledWith(expect.objectContaining({ url: 'https://server.test' }), 'Server');
  expect(w.active).toBe(a);
  server();
  await vi.advanceTimersByTimeAsync(0);
  expect(w.active).toBe(b);
  expect(w.waiting).toBe(false);
  // On the draft a start lands on, and where the next start opens.
  expect(b.visible && b.draft !== null && a.visible === false).toBe(true);
  expect(endpoints.readStoredEndpoint()?.url).toBe('https://server.test');
  expect(w.machines.map((machine) => machine.label)).toEqual(['Laptop', 'Server']);
});

test('a machine that refuses at once gives way too, and nothing of it is drawn while the other may answer', async () => {
  const { w, a, b, add, server } = await phoneOfTwo();
  a.connection = 'connecting';
  a.error = 'socket error';
  vi.spyOn(a, 'boot').mockResolvedValue();
  const booting = w.boot();
  await waitFor(() => add.mock.calls.length === 1);
  expect(w.waiting).toBe(true);
  expect(w.active).toBe(a);
  server();
  await booting;
  expect(w.active).toBe(b);
  expect(w.waiting).toBe(false);
});

test('the window stays where it is when its machine answers, when the user went somewhere, on the shell\'s own core and when nothing else answers', async () => {
  // Answered in time: the others come second, as they always did.
  let phone = await phoneOfTwo();
  vi.spyOn(phone.a, 'boot').mockResolvedValue();
  let booting = phone.w.boot();
  await waitFor(() => phone.add.mock.calls.length === 1);
  expect(phone.w.waiting).toBe(false);
  phone.server();
  await booting;
  expect(phone.w.active).toBe(phone.a);

  // The user opened something while the server was still connecting.
  phone.w.close();
  phone = await phoneOfTwo();
  phone.a.connection = 'connecting';
  vi.spyOn(phone.a, 'boot').mockResolvedValue();
  booting = phone.w.boot();
  await waitFor(() => phone.add.mock.calls.length === 1);
  await phone.w.select(phone.a);
  phone.server();
  await booting;
  expect(phone.w.active).toBe(phone.a);

  // The shell brings its own core back itself.
  phone.w.close();
  phone = await phoneOfTwo();
  phone.a.connection = 'connecting';
  phone.a.localCore = true;
  vi.spyOn(phone.a, 'boot').mockResolvedValue();
  booting = phone.w.boot();
  await waitFor(() => phone.add.mock.calls.length === 1);
  expect(phone.w.waiting).toBe(false);
  phone.server();
  await booting;
  expect(phone.w.active).toBe(phone.a);

  // Nobody else answers: the machine is shown as it is, with its error.
  phone.w.close();
  phone = await phoneOfTwo();
  phone.a.connection = 'connecting';
  vi.spyOn(phone.a, 'boot').mockResolvedValue();
  booting = phone.w.boot();
  await waitFor(() => phone.add.mock.calls.length === 1);
  phone.server(false);
  await booting;
  expect(phone.w.active).toBe(phone.a);
  expect(phone.w.waiting).toBe(false);
});

test('a link in the address bar is waited on however long its machine takes, and a machine that answers late keeps the window', async () => {
  vi.useFakeTimers();
  let phone = await phoneOfTwo();
  phone.a.connection = 'connecting';
  window.history.replaceState(null, '', '/?grant=one-time');
  vi.spyOn(phone.a, 'boot').mockReturnValue(new Promise<void>(() => {}));
  void phone.w.boot();
  await vi.advanceTimersByTimeAsync(PRIMARY_PATIENCE_MS * 10);
  expect(phone.add).not.toHaveBeenCalled();
  expect(phone.w.waiting).toBe(false);

  phone.w.close();
  window.history.replaceState(null, '', '/');
  phone = await phoneOfTwo();
  const { w, a, add, server } = phone;
  a.connection = 'connecting';
  let hello!: () => void;
  vi.spyOn(a, 'boot').mockReturnValue(new Promise<void>((resolve) => { hello = resolve; }));
  const booting = w.boot();
  await vi.advanceTimersByTimeAsync(PRIMARY_PATIENCE_MS);
  expect(add).toHaveBeenCalledTimes(1);
  a.connection = 'ready';
  hello();
  await vi.advanceTimersByTimeAsync(0);
  expect(w.waiting).toBe(false);
  server();
  await booting;
  expect(w.active).toBe(a);
});

test('the machine the owner chose is where every start opens, whichever was shown last, and stays chosen while another stands in for it', async () => {
  vi.useFakeTimers();
  const { w, a, b, server } = await phoneOfTwo();
  w.setMain({ id: 'https://laptop.test', label: 'Laptop', store: a });
  expect(endpoints.readMainMachine()).toEqual({ url: 'https://laptop.test' });
  // The server was shown last: with no choice made, that is where the next start would open.
  endpoints.storeEndpoint({ url: 'https://server.test', token: 'server-key', paired: true });
  a.connection = 'connecting';
  a.booted = false;
  // What a start opens on is the core stored when the first machine boots.
  const opened: (string | undefined)[] = [];
  vi.spyOn(a, 'boot').mockImplementation(() => {
    opened.push(endpoints.readStoredEndpoint()?.url);
    return new Promise<void>(() => {});
  });
  void w.boot();
  await vi.advanceTimersByTimeAsync(PRIMARY_PATIENCE_MS);
  server();
  await vi.advanceTimersByTimeAsync(0);
  // The laptop is off: the server stands in for it, and is the machine shown last once more.
  expect(w.active).toBe(b);
  expect(endpoints.readStoredEndpoint()?.url).toBe('https://server.test');
  expect(w.machines.map((machine) => w.isMain(machine))).toEqual([true, false]);
  void w.boot();
  await vi.advanceTimersByTimeAsync(0);
  expect(opened).toEqual(['https://laptop.test', 'https://laptop.test']);
});

test('the choice names the app\'s own core without its address, and a machine the group brought whatever address it has now', async () => {
  const { w, a, b } = await phoneOfTwo();
  a.localCore = true;
  a.endpointUrl = 'http://127.0.0.1:41000';
  const local = { id: 'http://127.0.0.1:41000', label: 'This PC', store: a };
  w.setMain(local);
  expect(endpoints.readMainMachine()).toEqual({ local: true });
  // The shell's core takes another port at every start.
  expect(w.isMain({ ...local, id: 'http://127.0.0.1:41001' })).toBe(true);
  // In a browser the app's own core is the one that serves the page, whatever store reaches it.
  expect(w.isMain({ id: window.location.origin, label: 'Laptop', store: b })).toBe(true);

  const brought = { id: 'https://server.test', label: 'Server', store: b, coreId: 'server', groupId: 'home' };
  w.setMain(brought);
  expect(endpoints.readMainMachine()).toEqual({ url: 'https://server.test', coreId: 'server', groupId: 'home' });
  expect(w.isMain({ ...brought, id: 'https://server.example' })).toBe(true);
  expect(w.isMain({ ...brought, id: 'https://server.example', coreId: 'other' })).toBe(false);
  expect(w.isMain(local)).toBe(false);
  w.setMain(null);
  expect(w.machines.some((machine) => w.isMain(machine))).toBe(false);
});

test('a remote machine switched off is offline, and lost only while the user depends on it', async () => {
  const { a, b } = await setup();
  const remote = { id: 'http://laptop.test', label: 'Laptop', store: b };
  b.localCore = false;
  b.endpointUrl = remote.id;
  b.booted = true;
  b.connection = 'closed';
  b.threads = b.threads.map(t => ({ ...t, status: 'idle' as const }));
  expect(machineHealth(remote, a)).toBe('offline');
  // A key the machine refused needs the user to pair again.
  const refused = vi.spyOn(b, 'pairingRequired', 'get').mockReturnValue(true);
  expect(machineHealth(remote, a)).toBe('lost');
  refused.mockRestore();
  // A turn that was running when it went away is work cut off, which is worth a warning.
  b.threads = [{ ...b.threads[0]!, status: 'running' }, ...b.threads.slice(1)];
  expect(machineHealth(remote, a)).toBe('lost');
  // The machine this window runs on is always needed.
  a.booted = true;
  a.connection = 'closed';
  expect(machineHealth({ id: 'local', label: 'Local', store: a }, a)).toBe('lost');
  a.connection = 'ready';
  expect(machineHealth({ id: 'local', label: 'Local', store: a }, a)).toBe('ready');
});

async function setup() {
  workspace = new Workspace();
  const a = primary,
    b = new Store();
  a.openThread = null;
  a.draft = null;
  a.visible = true;
  const ca = new FakeClient({ delayMs: 0 }),
    cb = new FakeClient({ delayMs: 0 });
  a.attach(ca);
  b.attach(cb);
  b.machineId = 'remote';
  b.visible = false;
  await Promise.all([a.connect(), b.connect()]);
  workspace.machines = [
    { id: 'local', label: 'Local', store: a },
    { id: 'remote', label: 'Remote', store: b }
  ];
  workspace.active = a;
  return { w: workspace, a, b, ca, cb };
}

test('a draft moved to a project on another machine takes its words and files there', async () => {
  const { w, a, b } = await setup();
  const project = b.projects.find((entry) => entry.kind !== 'drafts')!;
  await w.select(a, undefined, a.projects[0]!.id);
  const file = { kind: 'file' as const, mimeType: 'text/plain', name: 'notes.txt', data: 'aGk=' };
  a.editComposerText('draft', 'Half a prompt');
  a.composerStates.draft!.attachments = [file];
  await w.moveDraft(a, b, project.id);
  expect(w.active).toBe(b);
  expect(b.draft?.projectId).toBe(project.id);
  expect(b.composerStates.draft).toMatchObject({ text: 'Half a prompt', attachments: [file] });
  expect(a.composerStates.draft?.text).toBe('');
  expect(a.draftEntries.some((entry) => entry.text)).toBe(false);
  // Nothing typed, the pick is a plain visit: the project's own draft opens.
  await w.select(a, undefined, a.projects[0]!.id);
  await w.moveDraft(a, b, project.id);
  expect(b.composerStates.draft?.text).toBe('Half a prompt');
  // A file whose bytes are still on its core cannot leave it: the draft stays whole there.
  await w.select(a, undefined, a.projects[0]!.id);
  a.editComposerText('draft', 'Synced file');
  a.composerStates.draft!.attachments = [{ ...file, data: '', pendingDraftAsset: 'on-the-core' } as typeof file];
  await w.moveDraft(a, b, project.id);
  expect(b.composerStates.draft?.text).not.toBe('Synced file');
  expect(a.draftEntries.find((entry) => entry.text === 'Synced file')).toBeDefined();
});

test('identical ids on two hosts route rename, pin, permission and notifications to their owner', async () => {
  const { w, a, b } = await setup();
  const id = a.threads[0]!.id;
  expect(b.threads.some((t) => t.id === id)).toBe(true);
  await w.select(b, id);
  await b.rename(id, 'Remote only');
  await b.pin(id, true);
  expect(b.openThread?.title).toBe('Remote only');
  expect(a.threads.find((t) => t.id === id)?.title).not.toBe('Remote only');
  expect(a.threads.find((t) => t.id === id)?.pinned).toBe(false);
  const permission = b.pendingPermissions[0]!;
  expect(a.pendingPermissions.some((p) => p.id === permission.id)).toBe(true);
  await b.answer(permission.id, 'allow');
  expect(b.pendingPermissions.some((p) => p.id === permission.id)).toBe(false);
  expect(a.pendingPermissions.some((p) => p.id === permission.id)).toBe(true);
  await w.select(a, id);
  await w.openNotification(b.threadKey(id));
  expect(w.active).toBe(b);
  expect(w.active.openThread?.title).toBe('Remote only');
  expect(a.threadKey(id)).not.toBe(b.threadKey(id));
});

test('only the visible host keeps a thread subscription, and switching back resumes it', async () => {
  const { w, a, b, ca, cb } = await setup();
  const left = vi.spyOn(ca, 'call'),
    right = vi.spyOn(cb, 'call');
  const id = a.threads[0]!.id;
  await w.select(a, id);
  await w.select(b, id);
  expect(left).toHaveBeenCalledWith('threads.unsubscribe', { threadId: id });
  expect(a.visible).toBe(false);
  await w.select(a);
  expect(right).toHaveBeenCalledWith('threads.unsubscribe', { threadId: id });
  expect(a.visible).toBe(true);
  expect(ca.coreSubscribers).toEqual([id]);
  expect(cb.coreSubscribers).toEqual([]);
});

test('disconnecting the active remote keeps primary data and the view preference', async () => {
  const { w, a, b } = await setup();
  await w.select(b, b.threads[0]!.id);
  w.setView('recent');
  const cancel = vi.fn();
  dictations.all = [{ store: a, cancel: () => { throw new Error('that of another machine'); } }, { store: b, cancel }] as never;
  await w.remove('remote');
  dictations.all = [];
  expect(cancel).toHaveBeenCalledOnce();
  expect(w.active).toBe(a);
  expect(a.connection).toBe('ready');
  expect(w.machines).toHaveLength(1);
  expect(localStorage.getItem('boite.thread-view')).toBe('recent');
  expect(b.client).toBeNull();
});

test('machine names and icons persist independently and survive an endpoint change', async () => {
  const { w, a, b } = await setup();
  a.core = { ...a.core!, hostname: 'desktop', dataDir: '/local' };
  b.core = { ...b.core!, hostname: 'server', dataDir: '/remote' };
  w.customize('local', 'Studio', 'desktop');
  w.customize('remote', 'Build server', 'rack');
  const restored = { id: 'new-address', label: 'server', store: b };
  w.restoreProfile(restored);
  expect(restored).toMatchObject({ label: 'Build server', icon: 'rack' });
  expect(w.machines[0]).toMatchObject({ label: 'Studio', icon: 'desktop' });
  w.customize('local', '  ', 'cloud');
  expect(w.machines[0]?.label).toBe('Studio');
});

test('a remembered machine goes by the name it reports now unless the owner typed one', async () => {
  const { w, a } = await setup();
  const hosts: Record<string, string> = { 'http://10.0.0.9:1': 'boite-m1', 'http://10.0.0.8:1': 'old-host', 'http://10.0.0.6:1': 'atelier-pc', 'http://10.0.0.5:1': 'nas-2', 'http://10.0.0.4:1': 'boite', 'http://10.0.0.3:1': 'host-a', 'http://10.0.0.2:1': 'atelier-x', 'http://10.0.0.1:1': 'atelier-x' };
  vi.spyOn(Store.prototype, 'connectEndpoint').mockImplementation(async function (this: Store) {
    this.core = { ...a.core!, hostname: hosts[this.machineId]!, dataDir: '/srv/boite', channel: 'stable' };
    this.connection = 'ready';
  });
  const saved = (url: string) => endpoints.readEnvironments().find((env) => env.url === url);
  const reconnect = async (url: string) => {
    w.machines = w.machines.filter((machine) => machine.id !== url);
    expect(await w.add(saved(url)!, saved(url)!.label, true)).toBe(true);
    return w.machines.find((machine) => machine.id === url)!.label;
  };
  // An older version saved the host name the machine had when it first connected; it moved hosts since.
  upsertEnvironment({ url: 'http://10.0.0.9:1', token: 'k', paired: true, label: 'boite' });
  expect(await reconnect('http://10.0.0.9:1')).toBe('boite-m1');
  expect(saved('http://10.0.0.9:1')).toMatchObject({ label: 'boite-m1' });
  expect(saved('http://10.0.0.9:1')?.named).toBeUndefined();
  // The owner's rename survives the next host name.
  expect(await w.add({ url: 'http://10.0.0.8:1', token: 'k', paired: true })).toBe(true);
  expect(w.machines.find((machine) => machine.id === 'http://10.0.0.8:1')?.label).toBe('old-host');
  w.customize('http://10.0.0.8:1', 'Serveur');
  hosts['http://10.0.0.8:1'] = 'new-host';
  expect(await reconnect('http://10.0.0.8:1')).toBe('Serveur');
  expect(saved('http://10.0.0.8:1')).toMatchObject({ label: 'Serveur', named: true });
  // Picking an icon names nothing.
  w.customize('http://10.0.0.9:1', 'boite-m1', 'server');
  hosts['http://10.0.0.9:1'] = 'boite-m2';
  expect(await reconnect('http://10.0.0.9:1')).toBe('boite-m2');
  // A rename by an older version: its profile holds the name under the host name of then.
  // A profile an icon pick wrote holds that host name itself, and names nothing.
  localStorage.setItem('boite.machine-profiles', JSON.stringify({
    [JSON.stringify(['atelier-old', '/srv/boite', 'stable'])]: { label: 'Atelier' },
    [JSON.stringify(['nas', '/srv/boite', 'stable'])]: { label: 'nas', icon: 'nas' },
    // An older icon pick before the machine said its name is keyed by its address.
    'http://10.0.0.5:1': { label: 'nas', icon: 'nas' }
  }));
  upsertEnvironment({ url: 'http://10.0.0.6:1', token: 'k', paired: true, label: 'Atelier' });
  upsertEnvironment({ url: 'http://10.0.0.5:1', token: 'k', paired: true, label: 'nas' });
  expect([await reconnect('http://10.0.0.6:1'), await reconnect('http://10.0.0.5:1')]).toEqual(['Atelier', 'nas-2']);
  expect(saved('http://10.0.0.6:1')?.named).toBe(true);
  // An icon picked while the machine is away is saved under its address and still names nothing.
  expect(await w.add({ url: 'http://10.0.0.4:1', token: 'k', paired: true })).toBe(true);
  w.machines.find((machine) => machine.id === 'http://10.0.0.4:1')!.store.core = null;
  w.customize('http://10.0.0.4:1', 'boite', 'server');
  hosts['http://10.0.0.4:1'] = 'boite-m1';
  expect(await reconnect('http://10.0.0.4:1')).toBe('boite-m1');
  // The name typed last wins over the profile of a host name the machine goes back to.
  expect(await w.add({ url: 'http://10.0.0.3:1', token: 'k', paired: true })).toBe(true);
  w.customize('http://10.0.0.3:1', 'Premier');
  hosts['http://10.0.0.3:1'] = 'host-b';
  expect(await reconnect('http://10.0.0.3:1')).toBe('Premier');
  w.customize('http://10.0.0.3:1', 'Actuel');
  hosts['http://10.0.0.3:1'] = 'host-a';
  expect(await reconnect('http://10.0.0.3:1')).toBe('Actuel');
  // A typed name the profile brings to a new address stays typed there through the next host name.
  expect(await w.add({ url: 'http://10.0.0.2:1', token: 'k', paired: true })).toBe(true);
  w.customize('http://10.0.0.2:1', 'Atelier X');
  w.machines = w.machines.filter((machine) => machine.id !== 'http://10.0.0.2:1');
  expect(await w.add({ url: 'http://10.0.0.1:1', token: 'k', paired: true })).toBe(true);
  hosts['http://10.0.0.1:1'] = 'host-c';
  expect(await reconnect('http://10.0.0.1:1')).toBe('Atelier X');
  // A name handed in with a new machine is listed, not the host name.
  hosts['http://10.0.0.7:1'] = 'srv-07';
  expect(await w.add({ url: 'http://10.0.0.7:1', token: 'k', paired: true }, 'Server')).toBe(true);
  expect(w.machines.find((machine) => machine.id === 'http://10.0.0.7:1')?.label).toBe('Server');
  // The machine the window opens on follows the same rule.
  a.localCore = false;
  a.endpointUrl = 'http://10.0.0.9:1';
  a.core = { ...a.core!, hostname: 'boite-m1' };
  const opened = (label: string, named?: true) => primaryMachine(w, { url: a.endpointUrl!, token: 'k' }, [{ url: a.endpointUrl!, token: 'k', paired: true, label, ...(named ? { named } : {}) }]).label;
  expect([opened('boite'), opened('Serveur', true)]).toEqual(['boite-m1', 'Serveur']);
});


test('the machine the window opens on carries a typed profile name to a new address', async () => {
  const { w, a } = await setup();
  const first = 'http://10.0.0.9:1';
  const next = 'http://10.0.0.8:1';
  const core = (hostname: string) => ({ ...a.core!, hostname, dataDir: '/srv/boite', channel: 'stable' as const });
  vi.spyOn(Store.prototype, 'connectEndpoint').mockImplementation(async function (this: Store) {
    this.core = core('host-a');
    this.connection = 'ready';
  });
  expect(await w.add({ url: first, token: 'k', paired: true })).toBe(true);
  w.customize(first, 'Atelier');
  endpoints.removeEnvironment(first);
  a.localCore = false;
  a.endpointUrl = next;
  a.core = core('host-a');
  endpoints.storeEndpoint({ url: next, token: 'k', paired: true });
  vi.spyOn(a, 'boot').mockResolvedValue();
  await w.boot();
  expect(w.machines[0]!.label).toBe('Atelier');
  expect(endpoints.readEnvironments().find((e) => e.url === next)?.named).toBe(true);
  a.core = core('host-b');
  await w.boot();
  expect(w.machines[0]!.label).toBe('Atelier');
});

test('agent links resolve core identity despite identical thread ids and open both directions', async () => {
  const { w, a, b } = await setup();
  const id = a.threads[0]!.id;
  const local = { coreId: (await a.coordinationIdentity()).coreId, threadId: id };
  const remote = { coreId: (await b.coordinationIdentity()).coreId, threadId: id };
  await b.rename(id, 'Remote sender');
  await w.select(a, id);
  await w.openAgentThread(a, local, remote);
  expect(w.active).toBe(b);
  expect(b.openThread?.title).toBe('Remote sender');
  await w.openAgentThread(b, remote, local);
  expect(w.active).toBe(a);
  expect(a.openThread?.title).not.toBe('Remote sender');
  await w.openAgentThread(a, { coreId: 'local', threadId: id }, { coreId: 'local', threadId: a.threads[1]!.id });
  expect(w.active).toBe(a);
  expect(a.openThread?.id).toBe(a.threads[1]!.id);
});

test('ui.reveal naming a machine opens its thread on that machine\'s Store, despite a coincident id here', async () => {
  const { w, a, b } = await setup();
  const id = a.threads[0]!.id;
  await b.rename(id, 'Remote thread');
  await w.select(a, id);
  await reveal(w, a, { kind: 'thread', threadId: id, coreId: b.core!.coreId! }, async () => undefined);
  expect(w.active).toBe(b);
  expect(b.openThread?.title).toBe('Remote thread');
  expect(a.openThread?.title).not.toBe('Remote thread');

  // Found by its hello's id, or by the id the group brought it under before any hello; an unknown one is null.
  expect(w.machineOf(b.core!.coreId!)?.store).toBe(b);
  const twin = { id: 'twin', label: 'Remote', store: new Store(), coreId: 'brought-core' };
  w.machines = [...w.machines, twin];
  expect(w.machineOf('brought-core')?.store).toBe(twin.store);
  expect(w.machineOf('nowhere')).toBeNull();
});

test('thread links prefer their owner and preserve explicit machine identity', async () => {
  const { w, a, b } = await setup();
  const id = a.threads[0]!.id;
  const other = a.threads[1]!.id;
  await w.select(a, id);
  // Both machines list the id: no machine named keeps the reader's, a named one wins.
  await w.openThreadLink(a, id, null, other);
  expect(w.active).toBe(a);
  expect(a.openThread?.id).toBe(other);
  await w.openThreadLink(a, other, 'remote', id);
  expect(w.active).toBe(b);
  expect(b.openThread?.id).toBe(id);
  // An unknown explicit name cannot substitute the only machine listing a coincident id.
  a.threads = a.threads.filter(thread => thread.id !== other);
  await w.openThreadLink(a, id, 'm2', other);
  expect(w.active).toBe(b);
  expect(b.openThread?.id).toBe(id);
  expect(a.error).toBe('No connected machine has this conversation.');
  a.error = null;
  await w.select(a, id);
  await w.openThreadLink(a, id, null, 'thr_nowhere0000000000');
  expect(w.active).toBe(a);
  expect(a.error).toBe('No connected machine has this conversation.');
  // `here` is the reader's machine only, even when another one lists the id.
  await w.openThreadLink(a, id, 'here', other);
  expect(w.active).toBe(a);
  // The address names a machine that lists nothing: the reader's contacts say where it is, even
  // when a connected machine holds a thread of that id, and the one under that name opens.
  const self = { coreId: (await a.coordinationIdentity()).coreId, threadId: id };
  const contact = { coreId: 'far-core', threadId: 'thr_faraway000000000000', machine: 'Far PC' };
  a.threads = [...a.threads, { ...a.threads[0]!, id: contact.threadId }];
  const call = a.client!.call.bind(a.client!);
  vi.spyOn(a.client!, 'call').mockImplementation(async (method, params) => method === 'collaboration.get' ? { self } as never
    : method === 'collaboration.directory' ? { agents: [contact, { ...contact, machine: 'Other', coreId: 'other-core' }], unavailable: [] } as never
    : call(method, params as never));
  const opened = vi.spyOn(w, 'openAgentThread').mockResolvedValue();
  await w.openThreadLink(a, id, 'far-pc', contact.threadId);
  expect(opened).toHaveBeenCalledWith(a, self, contact, undefined);
});

test.each([
  ['the same member', true],
  ['another member', false],
] as const)('a coordinated thread link that resolves to %s wakes each member once, the probe done before the directory answered', async (_name, same) => {
  const { w, a } = await setup();
  const id = a.threads[0]!.id;
  await w.select(a, id);
  const far = 'f'.repeat(64), other = 'e'.repeat(64);
  w.machines = [...w.machines, { id: 'far', label: 'Far PC', store: new Store(), coreId: far }];
  const self = { coreId: (await a.coordinationIdentity()).coreId, threadId: id };
  const contact = { coreId: same ? far : other, threadId: 'thr_faraway000000000000', machine: 'Far PC' };
  const retry = vi.spyOn(w.groups, 'retry').mockImplementation(() => undefined);
  const call = a.client!.call.bind(a.client!);
  vi.spyOn(a.client!, 'call').mockImplementation(async (method, params) => {
    // The targeted probe has already answered nothing by the time the directory does.
    if (method === 'collaboration.directory') expect(retry).toHaveBeenCalledTimes(1);
    return method === 'collaboration.get' ? { self } as never
      : method === 'collaboration.directory' ? { agents: [contact], unavailable: [] } as never
      : call(method, params as never);
  });
  await w.openThreadLink(a, id, 'far-pc', contact.threadId);
  expect(retry.mock.calls).toEqual(same ? [[far]] : [[far], [other]]);
  expect(a.error).toBe('Connect to this machine in Settings to open its conversation.');
});

test.each([
  ['disconnects', false], ['reconnects with another client', false], ['reconnects on the same client', false], ['leaves the list', false],
  ['disconnects', true], ['reconnects with another client', true], ['reconnects on the same client', true], ['leaves the list', true],
] as const)('an agent link whose machine %s while another machine is still asked opens nothing there; the click woke that member already: %s', async (change, woke) => {
  const { w, a, b, cb } = await setup();
  const id = a.threads[0]!.id;
  await w.select(a, id);
  const slow = new Store();
  slow.attach(new FakeClient({ delayMs: 0, coreId: 'slow-core' }));
  await slow.connect();
  w.machines = [...w.machines, { id: 'slow', label: 'Slow', store: slow }];
  const self = { coreId: (await a.coordinationIdentity()).coreId, threadId: id };
  const remote = { coreId: (await b.coordinationIdentity()).coreId, threadId: id };
  let release!: () => void, asked = false, answered = false;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  const slowCall = slow.client!.call.bind(slow.client!);
  vi.spyOn(slow.client!, 'call').mockImplementation(async (method, params) => {
    if (method === 'collaboration.get') { asked = true; await gate; }
    return slowCall(method, params as never);
  });
  const bCall = b.client!.call.bind(b.client!);
  vi.spyOn(b.client!, 'call').mockImplementation(async (method, params) => {
    const result = await bCall(method, params as never);
    if (method === 'collaboration.get') answered = true;
    return result;
  });
  const retry = vi.spyOn(w.groups, 'retry').mockImplementation(() => undefined);
  const select = vi.spyOn(w, 'select');
  // A coordinated link passes the member its click already woke: that one is not woken twice.
  const opening = w.openAgentThread(a, self, remote, woke ? remote.coreId : undefined);
  try {
    await waitFor(() => asked && answered);
    if (change === 'disconnects') b.connection = 'closed';
    else if (change === 'leaves the list') w.machines = w.machines.filter((machine) => machine.store !== b);
    else if (change === 'reconnects on the same client') {
      // The same client, its socket lost and back: what answered before may be another core now.
      cb.drop();
      await cb.restore();
      expect([b.client, b.connection, b.returns]).toEqual([cb, 'ready', 1]);
    } else {
      b.detach();
      b.attach(new FakeClient({ delayMs: 0 }));
      await b.connect();
    }
    release();
    await opening;
  } finally { release(); await opening; }
  expect(select).not.toHaveBeenCalled();
  expect(w.active).toBe(a);
  expect(retry.mock.calls).toEqual(woke ? [] : [[remote.coreId]]);
  expect(a.error).toBe('Connect to this machine in Settings to open its conversation.');
});

test('an unconnected core never opens a coincident local thread id', async () => {
  const { w, a } = await setup();
  const id = a.threads[0]!.id;
  await w.select(a, id);
  const open = vi.spyOn(a, 'open');
  await w.openAgentThread(a, { coreId: (await a.coordinationIdentity()).coreId, threadId: id }, { coreId: 'not-connected', threadId: id });
  expect(open).not.toHaveBeenCalled();
  expect(w.active).toBe(a);
  expect(a.error).toBe('Connect to this machine in Settings to open its conversation.');
});

test.each(['draft', 'thread'] as const)('a delayed agent link cannot replace a later %s opened directly on the Store', async (next) => {
  const { w, a, b } = await setup();
  await w.select(a, 't-trace');
  const self = { coreId: (await a.coordinationIdentity()).coreId, threadId: 't-trace' };
  const remote = { coreId: (await b.coordinationIdentity()).coreId, threadId: 't-descriptors' };
  const call = b.client!.call.bind(b.client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  vi.spyOn(b.client!, 'call').mockImplementation(async (method, params) => {
    const result = await call(method, params);
    if (method === 'collaboration.get') await gate;
    return result;
  });
  const opening = w.openAgentThread(a, self, remote);
  try {
    if (next === 'draft') a.startDraft('p-boite');
    else await a.open('t-scheduler');
    release();
    await opening;
    expect(w.active).toBe(a);
    expect(a.openThread?.id ?? null).toBe(next === 'draft' ? null : 't-scheduler');
    expect(a.draft?.projectId ?? null).toBe(next === 'draft' ? 'p-boite' : null);
  } finally { release(); await opening; }
});


test('a paired phone can follow an agent link without owner-only identity RPC access', async () => {
  const { w, a, b } = await setup();
  const id = a.threads[0]!.id;
  b.client?.close();
  b.detach();
  const device = new FakeClient({ delayMs: 0, principal: 'session', coreId: 'remote-phone' });
  b.attach(device);
  await b.connect();
  await expect(b.coordinationIdentity()).rejects.toThrow('owner');
  await w.select(a, id);
  await w.openAgentThread(a, { coreId: (await a.coordinationIdentity()).coreId, threadId: id }, { coreId: 'remote-phone', threadId: id });
  expect(w.active).toBe(b);
  expect(b.openThread?.id).toBe(id);
  expect(b.owner).toBe(false);
});

test('a notification another machine sent opens its thread there once connected, unless a newer tap or the user moved on', async () => {
  const { w, a, b } = await setup();
  const remote = w.machines.find((machine) => machine.store === b)!;
  const pc = 'c'.repeat(64);
  await w.select(a, 't-scheduler');
  const memberSeen = vi.spyOn(w.groups, 'memberSeen');
  const retry = vi.spyOn(w.groups, 'retry');
  expect(w.workerMessage({ type: 'boite.member-seen', core: pc })).toBe(false);
  expect(memberSeen).toHaveBeenCalledWith(pc);
  expect(w.active).toBe(a);
  retry.mockClear();
  // The machine is not connected as that member yet: the tap waits for it.
  const waiting = w.openMemberThread(pc, 't-descriptors', 3000);
  expect(retry).toHaveBeenCalledWith(pc);
  await new Promise((resolve) => setTimeout(resolve, 300));
  remote.coreId = pc;
  expect(await waiting).toBe(true);
  expect(w.active).toBe(b);
  expect(b.openThread?.id).toBe('t-descriptors');

  // The user opens another conversation meanwhile: the tap no longer takes them anywhere.
  await w.select(a, 't-scheduler');
  remote.coreId = undefined;
  const stale = w.openMemberThread(pc, 't-descriptors', 3000);
  await a.open(a.threads.find((thread) => thread.id !== 't-scheduler')!.id);
  remote.coreId = pc;
  expect(await stale).toBe(false);
  expect(w.active).toBe(a);

  // A newer tap takes over from an older one still waiting for the same machine: only the newer opens it.
  remote.coreId = undefined;
  const older = w.openMemberThread(pc, 't-descriptors', 3000);
  const newer = w.openMemberThread(pc, 't-descriptors', 3000);
  remote.coreId = pc;
  expect(await older).toBe(false);
  expect(await newer).toBe(true);
  expect(w.active).toBe(b);
});

test('a notification tapped at launch outlasts the landing the boot picks, and gives way to Settings opened meanwhile', async () => {
  const { w, a } = await setup();
  const pc = 'e'.repeat(64);
  const member = vi.spyOn(w, 'openMemberThread').mockResolvedValue(true);
  window.history.replaceState(null, '', '/?fake=1');
  const boot = vi.spyOn(w, 'boot').mockImplementation(() => a.boot());
  await w.bootAt({ thread: 't-descriptors', member: pc });
  // The boot landed on a draft by itself: the tap still opens.
  expect(a.draft).not.toBeNull();
  expect(member).toHaveBeenCalledExactlyOnceWith(pc, 't-descriptors');
  member.mockClear();
  let booted!: () => void;
  boot.mockReturnValue(new Promise<void>((resolve) => { booted = resolve; }));
  const tapped = w.bootAt({ thread: 't-descriptors', member: pc });
  a.showSettings('machines');
  booted();
  await tapped;
  expect(member).not.toHaveBeenCalled();
  expect(a.page).toBe('settings');
});

test('a tapped limit alert opens Limits on the machine it names, unless the user moved on while it connects', async () => {
  const { w, a, b } = await setup();
  const remote = w.machines.find((machine) => machine.store === b)!;
  const pc = 'd'.repeat(64);
  await w.select(a, 't-scheduler');
  const waiting = w.openLimits(pc);
  await new Promise((resolve) => setTimeout(resolve, 300));
  remote.coreId = pc;
  await waiting;
  expect([w.active === b, b.page, b.settingsTab]).toEqual([true, 'settings', 'limits']);

  // The user opens a conversation while the machine is still connecting: the tap leaves them there.
  await w.select(a, 't-scheduler');
  remote.coreId = undefined;
  const stale = w.openLimits(pc);
  await a.open(a.threads.find((thread) => thread.id !== 't-scheduler')!.id);
  remote.coreId = pc;
  await stale;
  expect([w.active === a, a.page]).toEqual([true, 'chat']);
});

test('a network change one machine reports tries every machine that is not connected at once, and the group too', async () => {
  const { w, a, ca } = await setup();
  // A machine out of reach: each socket fails, and the client would wait a minute before the next.
  const opened: string[] = [];
  const failing = (url: string): SocketLike => {
    opened.push(url);
    const socket: SocketLike = { onopen: null, onmessage: null, onclose: null, onerror: null, send: () => undefined, close: () => socket.onclose?.({ code: 1006 }) };
    setTimeout(() => { socket.onerror?.(); socket.onclose?.({ code: 1006 }); }, 0);
    return socket;
  };
  const far = new Store();
  far.attach(new WsClient({ url: 'http://100.64.0.9:1', token: 'key', socketFactory: failing, backoff: () => 60_000 }));
  await far.connect();
  w.machines = [...w.machines, { id: 'http://100.64.0.9:1', label: 'Far', store: far }];
  expect(opened).toHaveLength(1);
  expect(far.connection).toBe('connecting');
  const reconcile = vi.spyOn(w.groups, 'reconcile');
  const stop = w.groups.start();
  try {
    await waitFor(() => reconcile.mock.calls.length > 0);
    reconcile.mockClear();
    // Tailscale came up on the machine that answers: its core says so.
    ca.changeNetwork(['100.64.0.15', '192.168.1.20']);
    await waitFor(() => opened.length === 2);
    expect(reconcile).toHaveBeenCalled();
    expect(a.connection).toBe('ready');
  } finally {
    stop();
    far.client?.close();
    far.detach();
  }
});

test.each([
  { back: undefined, connection: 'connecting' },
  { back: { away: 60_000, remoteOnly: false }, connection: 'connecting' },
  { back: { away: 60_000, remoteOnly: false }, connection: 'ready' },
])('resuming saved machines (%o) skips group keys for refused routes or admissions', ({ back, connection }) => {
  const w = new Workspace();
  const opened = (url: string) => {
    const client = new WsClient({ url, token: 'key' });
    return { client, wake: vi.spyOn(client, 'wake').mockResolvedValue(), resume: vi.spyOn(client, 'resume').mockResolvedValue() };
  };
  const store = (url: string, rest: Record<string, unknown> = {}) => ({ connection, groupKnown: false, group: null, endpointUrl: url, ...rest }) as unknown as Store;
  // B moved, C has a drop mark, and F was readmitted at the same address.
  const roster = { id: 'grp', name: 'Home', self: 'a', devices: [], cores: [['a', 'http://10.0.0.1:1'], ['b', 'http://100.64.0.3:1'], ['c', 'http://100.64.0.4:1'], ['f', 'http://100.64.0.7:1']].map(([coreId, address]) => ({ coreId: coreId!, name: coreId!, addresses: [address!], epoch: coreId === 'f' ? 2 : 1 })) };
  const a = store('http://10.0.0.1:1', { connection: 'ready', groupKnown: true, group: roster, client: new FakeClient() });
  const moved = opened('http://100.64.0.2:1'), dropped = opened('http://100.64.0.4:1'), byHand = opened('http://100.64.0.5:1'), unwitnessed = opened('http://100.64.0.6:1'), readmitted = opened('http://100.64.0.7:1');
  endpoints.setDropped('http://100.64.0.4:1', 1);
  w.machines = [
    { id: 'http://10.0.0.1:1', label: 'A', store: a },
    { id: 'http://100.64.0.2:1', label: 'B', store: store('http://100.64.0.2:1', { client: moved.client }), coreId: 'b', groupId: 'grp', epoch: 1 },
    { id: 'http://100.64.0.4:1', label: 'C', store: store('http://100.64.0.4:1', { client: dropped.client }), coreId: 'c', groupId: 'grp', epoch: 1 },
    { id: 'http://100.64.0.5:1', label: 'D', store: store('http://100.64.0.5:1', { client: byHand.client }) },
    { id: 'http://100.64.0.6:1', label: 'E', store: store('http://100.64.0.6:1', { client: unwitnessed.client }), coreId: 'e', groupId: 'far', epoch: 1 },
    { id: 'http://100.64.0.7:1', label: 'F', store: store('http://100.64.0.7:1', { client: readmitted.client }), coreId: 'f', groupId: 'grp', epoch: 1 }
  ];
  w.resumeMachines(back);
  const woken = (spies: ReturnType<typeof opened>) => (back === undefined ? spies.wake : spies.resume).mock.calls.length;
  expect([moved, dropped, byHand, unwitnessed, readmitted].map(woken)).toEqual([0, 0, 1, 1, 0]);
  // Away: a live socket is checked as after that long gone (`WsClient.resume`), no plain wake.
  if (back !== undefined) expect(byHand.resume).toHaveBeenCalledWith(60_000, expect.any(Function));
  // Asked again as the socket it opens says hello, which may be late: a mark written meanwhile refuses it then.
  const admit = (back === undefined ? unwitnessed.wake : unwitnessed.resume).mock.calls[0]?.find((arg) => typeof arg === 'function') as (() => boolean) | undefined;
  expect(admit?.()).toBe(true);
  endpoints.setDropped('http://100.64.0.6:1', 1);
  expect(admit?.()).toBe(false);
  for (const { client } of [moved, dropped, byHand, unwitnessed, readmitted]) client.close();
});

test('network signals every 2.5 seconds leave a handshake that takes 3 seconds to finish, on its one socket', async () => {
  vi.useFakeTimers();
  const w = new Workspace();
  const sockets: SocketLike[] = [];
  // Its socket opens at once and its hello is answered three seconds later, as on a slow link.
  const slow = (): SocketLike => {
    const socket: SocketLike = {
      onopen: null, onmessage: null, onclose: null, onerror: null,
      send: (raw) => {
        const frame = JSON.parse(raw) as { id: number; method: string };
        const body = frame.method === 'hello'
          ? { result: { core: { protocolVersion: PROTOCOL_VERSION }, principal: 'owner' } }
          : { error: { code: RpcErrorCode.NotFound, message: `${frame.method} is not in this fixture` } };
        setTimeout(() => socket.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', id: frame.id, ...body }) }), frame.method === 'hello' ? 3000 : 10_000);
      },
      close: () => socket.onclose?.({ code: 1000 })
    };
    sockets.push(socket);
    setTimeout(() => socket.onopen?.(), 10);
    return socket;
  };
  const client = new WsClient({ url: 'http://100.64.0.9:1', token: 'key', socketFactory: slow });
  try {
    w.machines = [{ id: 'http://100.64.0.9:1', label: 'Far', store: { client } as unknown as Store }];
    const connecting = client.connect().catch(() => undefined);
    // Another core's interfaces keep changing: each change reaches this window as a network signal.
    for (let signal = 0; signal < 4; signal++) {
      w.resumeMachines();
      await vi.advanceTimersByTimeAsync(2500);
    }
    await connecting;
    expect(sockets).toHaveLength(1);
    expect(client.state).toBe('ready');
  } finally {
    client.close();
    vi.useRealTimers();
  }
});

test('a core held at two addresses is in the lists once: as it is on screen, else where it answers, else as it came first', () => {
  const w = new Workspace();
  const held = (id: string, coreId = 'b', names = {}) => {
    const store = new Store();
    store.connection = 'ready';
    store.core = { hostname: 'studio', dataDir: '/d', channel: 'stable', coreId, ...names } as unknown as Store['core'];
    return { id, label: id, store };
  };
  const [first, second] = [held('http://192.168.1.20:1'), held('http://100.64.0.2:1')];
  const listed = () => w.machinesOr(w.active).map((machine) => machine.id);
  w.machines = [first, second];
  expect(listed()).toEqual([first.id]);
  first.store.connection = 'connecting';
  expect(listed()).toEqual([second.id]);
  w.active = first.store;
  expect(listed()).toEqual([first.id]);
  // Two machines of one name and one folder are two, and so are two folders of one machine.
  w.machines = [first, held('http://10.0.0.3:1', 'c'), held('http://10.0.0.4:1', 'b', { dataDir: '/trial' }), held('http://10.0.0.5:1', undefined, { coreId: undefined })];
  expect(listed()).toHaveLength(4);
});

test('a machine out of reach at its own address, known from its copy here, gives way in the lists to where it answers', () => {
  const w = new Workspace();
  const names = { hostname: 'studio', dataDir: '/d', channel: 'stable' };
  const away = { connection: 'connecting', core: null, startupProjectIdentity: names, startupCoreId: 'b' } as unknown as Store;
  const answers = { connection: 'ready', core: { ...names, coreId: 'b' } } as unknown as Store;
  w.machines = [{ id: 'http://192.168.1.20:1', label: 'Studio', store: away }, { id: 'http://100.64.0.2:1', label: 'Studio', store: answers }];
  expect(w.machinesOr(w.active).map((machine) => machine.id)).toEqual(['http://100.64.0.2:1']);
});

test('the window follows a machine out of reach at its own address to where it answers, once nothing given there waits', () => {
  vi.useFakeTimers();
  const w = new Workspace();
  const entry = (id: string, connection: Store['connection'], coreId?: string) => {
    const store = new Store();
    Object.assign(store, { connection, core: { hostname: 'studio', dataDir: '/d', channel: 'stable', coreId: 'b' } });
    return { id, label: 'Studio', store, ...(coreId === undefined ? {} : { coreId, groupId: 'grp', epoch: 1 }) };
  };
  const byHand = entry('http://192.168.1.20:1', 'connecting'), given = entry('http://100.64.0.2:1', 'ready', 'b');
  // Another machine of the group that says it is this one.
  const liar = entry('http://100.64.0.3:1', 'ready', 'c');
  const select = vi.spyOn(w, 'select').mockResolvedValue();
  const follow = () => { const back = followMachine(w); vi.advanceTimersByTime(FOLLOW_AFTER_MS); back?.(); };
  w.settled = true;
  w.active = byHand.store;
  // Its agent works there: what it writes shows where the window goes.
  byHand.store.openThread = { id: 't-trace', status: 'running' } as Thread;
  w.machines = [byHand, liar];
  follow();
  w.machines = [byHand, liar, given];
  byHand.store.composerStates = { 't-other': { text: 'Written on the train', attachments: [], queued: [] } } as unknown as Store['composerStates'];
  follow();
  // A prompt that left its box and that no core has yet.
  byHand.store.composerStates = { 't-other': { text: '', attachments: [], queued: [], sending: true } } as unknown as Store['composerStates'];
  follow();
  byHand.store.composerStates = {};
  byHand.store.page = 'settings';
  follow();
  byHand.store.page = 'chat';
  // A socket that only closed answers again before the window goes.
  const back = followMachine(w);
  vi.advanceTimersByTime(FOLLOW_AFTER_MS - 1);
  back?.();
  vi.runAllTimers();
  expect(select).not.toHaveBeenCalled();
  follow();
  expect(select.mock.calls).toEqual([[given.store, 't-trace']]);
  // Where it answers, the window stays.
  byHand.store.connection = 'ready';
  follow();
  expect(select).toHaveBeenCalledTimes(1);
});

test('a right-to-left machine name is isolated, so the tag after it stays after it; a Latin one is left as it is', () => {
  expect(isolated('תחנה')).toBe('⁨תחנה⁩');
  expect(isolated('studio')).toBe('studio');
});
