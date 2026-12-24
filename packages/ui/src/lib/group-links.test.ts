import { beforeEach, describe, expect, it, vi } from 'vitest';
import { groupRelayUrl, PROTOCOL_VERSION, RpcErrorCode, type Group, type GroupCore } from '@boite/contracts';
import type { SocketLike } from './client';
import { deviceKey } from './device-key';
import { WsClient } from './ws-client';
import { machineKey } from '../test/machine-key';
import { ENVIRONMENTS_STORAGE_KEY } from './endpoint-env';
import { DROPPED_STORAGE_KEY, isDropped, isMemberDropped, keepDropped, readEnvironments, rememberSession, removeBrought, setDropped, type Endpoint } from './endpoint';
import { GroupLinks, usableAddresses } from './group-links.svelte';
import { ConnectionGroup } from './connection-group.svelte';
import { Workspace, type Machine } from './workspace.svelte';
import { FakeClient } from './fake-client';
import { Store } from './store.svelte';
import { networkChanged } from './network-change';

const shellFocusListeners = vi.hoisted(() => new Map<string, (event: { payload: boolean }) => void>());
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (name: string, handler: (event: { payload: boolean }) => void) => {
    shellFocusListeners.set(name, handler);
    return () => shellFocusListeners.delete(name);
  },
}));

const core = (coreId: string, addresses: string[], epoch = 1): GroupCore => ({ coreId, name: coreId.toUpperCase(), addresses, epoch });
const group = (self: string, cores: GroupCore[], id = 'grp'): Group => ({ id, name: 'Home', self, cores, devices: [] });

interface FakeStore {
  connection: 'ready' | 'closed' | 'connecting';
  client: { call: ReturnType<typeof vi.fn> } | null;
  group: Group | null;
  groupKnown: boolean;
  ungrouped?: boolean;
  core?: { coreId: string } | null;
  endpointUrl: string | null;
  loadGroup: ReturnType<typeof vi.fn>;
  owner?: boolean;
  localCore?: boolean;
}

function machine(id: string, store: Partial<FakeStore>, brought?: { coreId: string; groupId?: string }): Machine {
  const full: FakeStore = {
    connection: 'ready', client: { call: vi.fn(async () => ({ ticket: `ticket-for-${id}` })) }, group: null, groupKnown: true, endpointUrl: id,
    loadGroup: vi.fn(async () => undefined), ...store
  };
  return { id, label: id, store: full as unknown as Machine['store'], ...(brought === undefined ? {} : { coreId: brought.coreId, groupId: brought.groupId ?? 'grp', epoch: 1 }) };
}
const storeOf = (entry: Machine) => entry.store as unknown as FakeStore;

/** A workspace reduced to what the links read and call. */
function workspace(machines: Machine[]) {
  const added: { endpoint: Endpoint; label: string | undefined; quiet: boolean }[] = [];
  const removed: string[] = [];
  const stub = {
    settled: true,
    machines,
    primary: machines[0]!.store,
    active: machines[0]!.store,
    add: vi.fn(async (endpoint: Endpoint, label?: string, quiet = false) => {
      added.push({ endpoint, label, quiet });
      return true;
    }),
    remove: vi.fn(async (id: string, _dropped?: boolean) => {
      removed.push(id);
      stub.machines = stub.machines.filter((entry) => entry.id !== id);
    }),
    dropPrimary: vi.fn(async (_id: string, _dropped?: boolean) => undefined),
    resumeMachines: vi.fn(),
    // What the Machines page's migration writes on a connection it counts as a member.
    markGrouped: vi.fn((entry: Machine, groupId: string, member: GroupCore) => {
      Object.assign(entry, { coreId: member.coreId, groupId, epoch: member.epoch });
    })
  };
  return { stub, added, removed, workspace: stub as unknown as Workspace };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
const members = [core('a', ['http://10.0.0.1:1']), core('b', ['http://b.tail:1', 'http://100.64.0.2:1', 'http://192.168.1.20:1'])];

function deferred<T = void>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(done => { resolve = done; });
  return { promise, resolve };
}

/** A hand-paired machine's socket: it opens after `opensIn` ms, answers the hello after `helloIn` and `group.get` after `answersIn` ms, null for never. */
class AnchorSocket implements SocketLike {
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: SocketLike['onclose'] = null;
  onerror: (() => void) | null = null;
  closed = false;

  constructor(private readonly roster: Group, opensIn: number | null, private readonly answersIn: number | null, private readonly helloIn = 0) {
    if (opensIn !== null) setTimeout(() => { if (!this.closed) this.onopen?.(); }, opensIn);
  }

  send(data: string): void {
    const { id, method } = JSON.parse(data) as { id: number; method: string };
    const reply = (result: unknown) => { if (!this.closed) this.onmessage?.({ data: JSON.stringify({ id, result }) }); };
    if (method === 'hello') setTimeout(() => reply({ core: { protocolVersion: PROTOCOL_VERSION }, principal: 'owner' }), this.helloIn);
    else if (method === 'group.get' && this.answersIn !== null) setTimeout(() => reply(this.roster), this.answersIn);
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.onclose?.({});
  }
}

const take = <T>(list: T[], item: T): T => {
  list.push(item);
  return item;
};

/** What `promise` resolved with so far, undefined while it is pending. */
function settled<T>(promise: Promise<T>): { value: T | undefined } {
  const state: { value: T | undefined } = { value: undefined };
  void promise.then((value) => { state.value = value; });
  return state;
}

beforeEach(() => localStorage.clear());

/** A hand-paired machine of the group stops answering for a pass while one of another group still does, then answers with `roster`. */
async function quietThenBack(links: GroupLinks, a: Machine, roster: Group): Promise<void> {
  storeOf(a).connection = 'connecting';
  await links.reconcile();
  storeOf(a).connection = 'ready';
  storeOf(a).group = roster;
  await links.reconcile();
}
const elsewhere = () => machine('http://10.9.9.9:1', { group: group('x', [core('x', ['http://10.9.9.9:1'])], 'other') });

describe('group links', () => {
  it('connects a member this client holds no key for, on the address that answers, with a ticket from a member it reaches', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws, added } = workspace([a]);
    const reach = vi.fn(async (addresses: string[]) => addresses[1] ?? null);
    const links = new GroupLinks(ws, { reach, secure: () => false });
    await links.reconcile();
    expect(links.states).toEqual({ b: 'connecting' });
    await settle();
    // The name is not tried over plain HTTP: only the addresses written as numbers.
    expect(reach).toHaveBeenCalledWith(['http://100.64.0.2:1', 'http://192.168.1.20:1'], expect.any(AbortSignal));
    // It answered at once: no member was asked to carry it.
    expect(reach).toHaveBeenCalledTimes(1);
    // The ticket is asked for the address that answered, and is good nowhere else.
    expect(storeOf(a).client!.call).toHaveBeenCalledWith('group.ticket', { coreId: 'b', url: 'http://192.168.1.20:1' });
    expect(added).toEqual([{ endpoint: { url: 'http://192.168.1.20:1', token: '', ticket: 'ticket-for-http://10.0.0.1:1', coreId: 'b', groupId: 'grp', epoch: 1 }, label: 'B', quiet: true }]);
    expect(links.states).toEqual({});
  });

  it('asks for no ticket when no address answers, and tries again 30 seconds later', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws, added } = workspace([a]);
    let now = 1_000_000;
    const reach = vi.fn(async (_addresses: string[]) => null);
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => now });
    await links.reconcile();
    await settle();
    expect(links.states).toEqual({ b: 'unreachable' });
    expect(storeOf(a).client!.call).not.toHaveBeenCalled();
    // Its own addresses first, then through the machine this client was paired with.
    expect(reach.mock.calls.map(([addresses]) => addresses)).toEqual([['http://100.64.0.2:1', 'http://192.168.1.20:1'], ['http://10.0.0.1:1/group/relay/b']]);
    await links.reconcile();
    await settle();
    expect(reach).toHaveBeenCalledTimes(2);
    now += 29_999;
    await links.reconcile();
    await settle();
    expect(reach).toHaveBeenCalledTimes(2);
    now += 1;
    await links.reconcile();
    await settle();
    expect(reach).toHaveBeenCalledTimes(4);
    expect(added).toEqual([]);
  });

  it('keeps a failed member offline if reconciliation was waiting to drop another route', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { stub, workspace: ws } = workspace([a]);
    const probe = deferred<null>();
    const links = new GroupLinks(ws, {
      reach: async addresses => addresses.includes('http://100.64.0.2:1') ? probe.promise : null,
      secure: () => false,
    });
    await links.reconcile();
    expect(links.states.b).toBe('connecting');
    const c = core('c', ['https://c.test']);
    const otherRoute = machine('https://previous-c.test', {}, { coreId: c.coreId });
    stub.machines.push(otherRoute);
    storeOf(a).group = group('a', [...members, c]);
    const dropping = deferred();
    const started = deferred();
    stub.remove.mockImplementationOnce(async () => {
      started.resolve();
      await dropping.promise;
      stub.machines = stub.machines.filter(entry => entry !== otherRoute);
    });
    const reconcile = links.reconcile();
    await started.promise;
    probe.resolve(null);
    await settle();
    expect(links.states.b).toBe('unreachable');
    dropping.resolve();
    await reconcile;
    expect(links.states.b).toBe('unreachable');
  });

  it('waits longer after each attempt that reached the member and failed, up to 15 minutes, and a minute again once the member moves', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    // The member answers, and the machine that vouches for it refuses each ticket: something was spent every time.
    storeOf(a).client!.call = vi.fn(async () => { throw new Error('refused'); });
    const { workspace: ws } = workspace([a]);
    let now = 1_000_000;
    const reach = vi.fn(async (addresses: string[]) => addresses[0] ?? null);
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => now });
    const tried: number[] = [];
    const pass = async (minute: number) => {
      now = 1_000_000 + minute * 60_000;
      const before = reach.mock.calls.length;
      await links.reconcile();
      await settle();
      if (reach.mock.calls.length > before) tried.push(minute);
    };
    for (let minute = 0; minute <= 45; minute++) await pass(minute);
    expect(tried).toEqual([0, 1, 3, 7, 15, 30, 45]);
    expect(links.states).toEqual({ b: 'unreachable' });
    storeOf(a).group = group('a', [members[0]!, { ...members[1]!, lastSeenAt: now }]);
    links.memberSeen('b');
    await pass(46);
    expect(tried.at(-1)).toBe(45);
    // Back with another address: tried a minute after the last attempt, not fifteen.
    storeOf(a).group = group('a', [members[0]!, core('b', ['http://100.64.0.9:1'])]);
    await pass(46);
    expect(tried.at(-1)).toBe(46);
    expect(reach).toHaveBeenLastCalledWith(['http://100.64.0.9:1'], expect.any(AbortSignal));
  });

  it('sleeps while the page is hidden, and tries again at once when it is shown or the network comes back', async () => {
    vi.useFakeTimers();
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
    const hasFocus = vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws } = workspace([a]);
    const reach = vi.fn(async (_addresses: string[]): Promise<string | null> => null);
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    const attempts = () => reach.mock.calls.filter(([addresses]) => addresses[0] === 'http://100.64.0.2:1').length;
    const stop = links.start();
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toBe(1);
      hidden.mockReturnValue(true);
      await vi.advanceTimersByTimeAsync(60 * 60_000);
      expect(attempts()).toBe(1);
      hidden.mockReturnValue(false);
      document.dispatchEvent(new Event('visibilitychange'));
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toBe(2);
      await vi.advanceTimersByTimeAsync(10_000);
      window.dispatchEvent(new Event('online'));
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toBe(3);
      // Shown again within the minute after a try: the next comes at once too.
      hidden.mockReturnValue(true);
      await vi.advanceTimersByTimeAsync(10_000);
      hidden.mockReturnValue(false);
      document.dispatchEvent(new Event('visibilitychange'));
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toBe(4);

      // A window can return to the foreground without a visibility change, once it lost the focus to another app.
      await vi.advanceTimersByTimeAsync(8 * 60 * 60_000 + 1);
      const beforeFocus = attempts();
      hasFocus.mockReturnValue(false);
      window.dispatchEvent(new Event('blur'));
      await vi.advanceTimersByTimeAsync(0);
      hasFocus.mockReturnValue(true);
      window.dispatchEvent(new Event('focus'));
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toBe(beforeFocus + 1);
      await vi.advanceTimersByTimeAsync(30_000);
      expect(attempts()).toBe(beforeFocus + 2);
    } finally {
      stop();
      vi.useRealTimers();
      hidden.mockRestore();
      hasFocus.mockRestore();
    }
  });

  it('tries a member that answered nothing again within 30 seconds, with no online or visibility event, and connects it once it answers', async () => {
    vi.useFakeTimers();
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws, added } = workspace([a]);
    // Tailscale is off for the first five attempts: none of the member's addresses answers. Then one does.
    let up = false;
    const reach = vi.fn(async (addresses: string[]): Promise<string | null> => (up ? addresses[0] ?? null : null));
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    const attempts = () => reach.mock.calls.filter(([addresses]) => addresses[0] === 'http://100.64.0.2:1').length;
    const stop = links.start();
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toBe(1);
      for (let attempt = 2; attempt <= 5; attempt++) {
        await vi.advanceTimersByTimeAsync(30_000);
        expect(attempts()).toBe(attempt);
      }
      expect(links.states).toEqual({ b: 'unreachable' });
      expect(storeOf(a).client!.call).not.toHaveBeenCalled();
      up = true;
      await vi.advanceTimersByTimeAsync(30_000);
      expect(added.map((entry) => entry.endpoint.url)).toEqual(['http://100.64.0.2:1']);
      expect(links.states).toEqual({});
    } finally {
      stop();
      vi.useRealTimers();
      hidden.mockRestore();
    }
  });

  it('retries once when the desktop shell comes forward despite unchanged webview focus', async () => {
    vi.useFakeTimers();
    vi.stubGlobal('__TAURI_INTERNALS__', {});
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws } = workspace([a]);
    const reach = vi.fn(async (_addresses: string[]) => null);
    const rounds = () => reach.mock.calls.filter(([addresses]) => addresses[0] === 'http://100.64.0.2:1').length;
    const links = new GroupLinks(ws, { reach, secure: () => false });
    const stop = links.start();
    try {
      await vi.dynamicImportSettled();
      await vi.advanceTimersByTimeAsync(8 * 60 * 60_000 + 1);
      const before = rounds();
      const focus = shellFocusListeners.get('window://focus')!;
      focus({ payload: false });
      await vi.advanceTimersByTimeAsync(0);
      expect(rounds()).toBe(before);
      focus({ payload: true });
      await vi.advanceTimersByTimeAsync(0);
      expect(rounds()).toBe(before + 1);
      document.dispatchEvent(new Event('visibilitychange'));
      await vi.advanceTimersByTimeAsync(0);
      expect(rounds()).toBe(before + 1);
      await vi.advanceTimersByTimeAsync(30_000);
      expect(rounds()).toBe(before + 2);
    } finally {
      stop();
      hidden.mockRestore();
      vi.unstubAllGlobals();
      vi.useRealTimers();
    }
    expect(shellFocusListeners.size).toBe(0);
  });

  it('probes an offline member less often over 24 hours', async () => {
    vi.useFakeTimers();
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws } = workspace([a]);
    const start = Date.now();
    const rounds: number[] = [];
    const links = new GroupLinks(ws, {
      secure: () => false,
      reach: async (addresses) => {
        if (addresses[0] === 'http://100.64.0.2:1') rounds.push((Date.now() - start) / 60_000);
        return null;
      }
    });
    const stop = links.start();
    try {
      await vi.advanceTimersByTimeAsync(24 * 60 * 60_000 - 1);
      expect(links.states.b).toBe('unreachable');
      expect(storeOf(a).client!.call).not.toHaveBeenCalled();
      expect(rounds.length).toBe(315);
      expect(rounds.slice(19, 22)).toEqual([9.5, 10, 12]);
      expect(rounds.slice(194, 197)).toEqual([358, 360, 365]);
      expect(rounds.slice(218, 221)).toEqual([475, 480, 490]);
    } finally {
      stop();
      hidden.mockRestore();
      vi.useRealTimers();
    }
  });

  it('restarts fast probes for the requested or newly heard member only', async () => {
    vi.useFakeTimers();
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
    const c = core('c', ['http://10.0.0.3:1']);
    const all = [...members, c];
    const a = machine('http://10.0.0.1:1', { group: group('a', all) });
    const { workspace: ws } = workspace([a]);
    const reach = vi.fn(async (_addresses: string[]) => null);
    const rounds = () => ['http://100.64.0.2:1', c.addresses[0]].map(address =>
      reach.mock.calls.filter(([addresses]) => addresses[0] === address).length);
    const links = new GroupLinks(ws, { secure: () => false, reach });
    const stop = links.start();
    try {
      await vi.advanceTimersByTimeAsync(8 * 60 * 60_000 + 1);
      const [bBefore, cBefore] = rounds() as [number, number];
      links.retry('c');
      await vi.advanceTimersByTimeAsync(0);
      expect(rounds()).toEqual([bBefore, cBefore + 1]);
      await vi.advanceTimersByTimeAsync(30_000);
      expect(rounds()).toEqual([bBefore, cBefore + 2]);

      storeOf(a).group = group('a', [members[0]!, { ...members[1]!, lastSeenAt: Date.now() }, c]);
      await links.reconcile();
      await vi.advanceTimersByTimeAsync(0);
      expect(rounds()).toEqual([bBefore + 1, cBefore + 2]);
      await links.reconcile();
      await vi.advanceTimersByTimeAsync(0);
      expect(rounds()).toEqual([bBefore + 1, cBefore + 2]);
      await vi.advanceTimersByTimeAsync(30_000);
      expect(rounds()).toEqual([bBefore + 2, cBefore + 3]);

      // The same store now speaks for a different witness, with its own clock.
      const d = core('d', ['https://d.test']);
      storeOf(a).group = group('d', [d, { ...members[1]!, lastSeenAt: 1 }, c]);
      await links.reconcile();
      expect(rounds()).toEqual([bBefore + 2, cBefore + 3]);
      storeOf(a).group = group('d', [d, { ...members[1]!, lastSeenAt: 2 }, c]);
      await links.reconcile();
      expect(rounds()).toEqual([bBefore + 3, cBefore + 3]);
    } finally {
      stop();
      hidden.mockRestore();
      vi.useRealTimers();
    }
  });

  it.each(['the network comes back', 'the roster changes'])('a pending attempt retries as soon as it fails when %s', async (signal) => {
    vi.useFakeTimers();
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws } = workspace([a]);
    let release = (): void => {};
    const first = new Promise<string | null>((resolve) => { release = () => resolve(null); });
    const reach = vi.fn(async (_addresses: string[]): Promise<string | null> => (reach.mock.calls.length === 1 ? first : null));
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    const oldAddress = 'http://100.64.0.2:1';
    const newAddress = 'https://b.example';
    const attempts = () => reach.mock.calls.map(([addresses]) => addresses[0]).filter(address => address === oldAddress || address === newAddress);
    const stop = links.start();
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toEqual([oldAddress]);
      if (signal === 'the network comes back') window.dispatchEvent(new Event('online'));
      else {
        storeOf(a).group = group('a', [members[0]!, core('b', [newAddress])]);
        await links.reconcile();
      }
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toEqual([oldAddress]);
      // It fails: the machine is tried again now, not at the minute's pass.
      release();
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toEqual([oldAddress, signal === 'the network comes back' ? oldAddress : newAddress]);
    } finally {
      stop();
      vi.useRealTimers();
      hidden.mockRestore();
    }
  });

  it('sends a key only where the transport says who answers', async () => {
    const all = ['https://b.example', 'http://b.tail:1', 'http://100.64.0.2:1', 'http://[fd7a:115c:a1e0::2]:1'];
    // A machine with an HTTPS address is reached there and nowhere else, even from a page that could open HTTP.
    expect(usableAddresses(all, true)).toEqual(['https://b.example']);
    expect(usableAddresses(all, false)).toEqual(['https://b.example']);
    // Without one: numbers only, never a name a resolver could point elsewhere, and nothing from an HTTPS page.
    expect(usableAddresses(all.slice(1), false)).toEqual(['http://100.64.0.2:1', 'http://[fd7a:115c:a1e0::2]:1']);
    expect(usableAddresses(all.slice(1), true)).toEqual([]);
    expect(usableAddresses(['http://b.tail:1', 'http://100.64.0.2.evil.example:1', 'http://user@100.64.0.2:1'], false)).toEqual([]);

    // A machine that gives none of those is not dialled, nor carried: the member that would carry it dials the same ones.
    const named = [members[0]!, core('c', ['http://c.tail:1'])];
    const a = machine('http://10.0.0.1:1', { group: group('a', named) });
    const { workspace: ws } = workspace([a]);
    const reach = vi.fn(async () => null);
    const links = new GroupLinks(ws, { reach, secure: () => false });
    await links.reconcile();
    await settle();
    expect(reach).not.toHaveBeenCalled();
    expect(links.states).toEqual({ c: 'insecure' });
    expect(storeOf(a).client!.call).not.toHaveBeenCalled();
  });

  it('leaves alone a member already connected, and one that is offline with a key it remembers', async () => {
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([{ url: 'http://100.64.0.2:1', label: 'B', token: 'key', paired: true, coreId: 'b', groupId: 'grp' }]));
    const all = [...members, core('c', ['http://10.0.0.3:1'])];
    const a = machine('http://10.0.0.1:1', { group: group('a', all) });
    const b = machine('http://100.64.0.2:1', { connection: 'closed', client: null }, { coreId: 'b' });
    const c = machine('http://10.0.0.3:1', { group: group('c', all) });
    const { workspace: ws, added, removed } = workspace([a, b, c]);
    const reach = vi.fn(async (addresses: string[]) => addresses[0] ?? null);
    const links = new GroupLinks(ws, { reach, secure: () => false });
    await links.reconcile();
    await settle();
    expect(reach).not.toHaveBeenCalled();
    expect(added).toEqual([]);
    expect(removed).toEqual([]);
    // Its key was revoked there: the remembered entry is gone, so a ticket is asked for again.
    localStorage.clear();
    await links.reconcile();
    await settle();
    expect(added.map((entry) => entry.endpoint.coreId)).toEqual(['b']);
  });

  it('never claims a machine paired by hand that sits at a member\'s address', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const byHand = machine('http://100.64.0.2:1', { connection: 'connecting', group: null });
    const { workspace: ws, added, removed } = workspace([a, byHand]);
    const links = new GroupLinks(ws, { reach: async () => 'http://100.64.0.2:1', secure: () => false });
    await links.reconcile();
    await settle();
    expect(added).toEqual([]);
    expect(removed).toEqual([]);
    expect(byHand.coreId).toBeUndefined();
    expect(storeOf(a).client!.call).not.toHaveBeenCalled();
  });

  it('wakes a saved route on request only while the current roster allows it', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const b = machine('http://100.64.0.2:1', { connection: 'connecting' }, { coreId: 'b' });
    const client = new WsClient({ url: b.id, token: '' });
    const wake = vi.spyOn(client, 'wake').mockResolvedValue();
    Object.assign(b.store, { client });
    const { workspace: ws, removed } = workspace([a, b]);
    const reach = vi.fn(async (_addresses: string[]) => null);
    const links = new GroupLinks(ws, { reach, secure: () => false });
    links.retry('b');
    await settle();
    expect(wake).toHaveBeenCalledTimes(1);
    expect(reach).not.toHaveBeenCalled();

    storeOf(a).group = group('a', [members[0]!, core('b', ['https://b.example'])]);
    links.retry('b');
    await settle();
    expect(wake).toHaveBeenCalledTimes(1);
    expect(removed).toEqual([b.id]);
    expect(reach).toHaveBeenNthCalledWith(1, ['https://b.example'], expect.any(AbortSignal));
  });

  it.each((['waking it', 'reconnecting it, closed'] as const).flatMap((how) => ([
    ['a drop mark of its admission', false], ['a roster giving it another address', false],
    // The machine that vouches for it out of reach a while: the route its group last gave still holds, and the marks still count.
    ['its witness going quiet', true], ['its witness going quiet, then a drop mark of its admission', false],
  ] as const).map(([change, stands]) => [how, change, stands] as const)))('asks again just before the hello of a saved route it resumes, %s: with %s while the socket opened, the route stands: %s', async (how, change, stands) => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const b = machine('http://100.64.0.2:1', { connection: how === 'waking it' ? 'connecting' : 'closed' }, { coreId: 'b' });
    // Closed, it still holds its key: Reconnect opens it again.
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([{ url: b.id, label: 'B', token: 'key', paired: true, coreId: 'b', groupId: 'grp' }]));
    const client = new WsClient({ url: b.id, token: '' });
    const wake = vi.spyOn(client, 'wake').mockResolvedValue();
    const connect = vi.fn(async (_admit?: () => boolean) => undefined);
    Object.assign(b.store, { client, connect });
    const { workspace: ws } = workspace([a, b]);
    const links = new GroupLinks(ws, { reach: async () => null, secure: () => false });
    if (how === 'waking it') links.retry('b');
    else await links.reconcile({ coreId: 'b', reconnect: b.store });
    await settle();
    const opened = how === 'waking it' ? wake : connect;
    expect([wake.mock.calls.length, connect.mock.calls.length]).toEqual(how === 'waking it' ? [1, 0] : [0, 1]);
    const admit = opened.mock.calls[0]![0]!;
    expect(admit()).toBe(true);
    if (change.startsWith('its witness')) storeOf(a).connection = 'closed';
    if (change.endsWith('a drop mark of its admission')) setDropped(b.id, 1);
    if (change.startsWith('a roster')) storeOf(a).group = group('a', [members[0]!, core('b', ['https://b.example'])]);
    expect(admit()).toBe(stands);
  });

  it.each([
    ['on request', 'paired by hand', false], ['on a newer last-seen', 'paired by hand', false],
    ['on request', 'paired by hand, its hellos signed for the member', true], ['on a newer last-seen', 'paired by hand, its hellos signed for the member', true],
  ] as const)('wakes a saved route %s, %s, and hands its socket the group check: %s', async (signal, form, carried) => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    // It answered once as that member: the list holds it as the member's route, but its key is its own, not the group's.
    const b = machine('http://100.64.0.2:1', { connection: 'connecting', group: group('b', members) });
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([{ url: b.id, label: 'B', token: 'key', paired: true, ...(carried ? { signs: 'b' } : {}) }]));
    const client = new WsClient({ url: b.id, token: '' });
    const wake = vi.spyOn(client, 'wake').mockResolvedValue();
    Object.assign(b.store, { client });
    const { workspace: ws } = workspace([a, b]);
    const links = new GroupLinks(ws, { reach: async () => null, secure: () => false });
    const woken = async (lastSeenAt: number): Promise<void> => {
      if (signal === 'on request') links.retry('b');
      else {
        storeOf(a).group = group('a', [members[0]!, { ...members[1]!, lastSeenAt }]);
        await links.reconcile();
      }
      await settle();
    };
    await links.reconcile();
    await woken(5);
    expect(wake).toHaveBeenCalledTimes(1);
    const admit = wake.mock.calls[0]![0];
    expect(admit !== undefined).toBe(carried);
    // A roster giving it another address while its socket waits to retry: the client keeps it, the next pass reaches the member anew.
    storeOf(a).group = group('a', [members[0]!, core('b', ['https://b.example'])]);
    if (admit !== undefined) expect(admit()).toBe(false);
    // Still checked before it is woken at all: a drop mark of the member's admission keeps it asleep.
    storeOf(a).group = group('a', members);
    setDropped(b.id, 1);
    await woken(6);
    expect(wake).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['its address', 'admission 1'], ['the member', 'admission 1'],
    ['its address', 'no admission written'], ['the member', 'no admission written'],
  ] as const)('wakes no saved route whose own admission another window drops, %s, during the pass, saved with %s, and reaches the member at its newer one', async (dropped, saved) => {
    const bAddress = 'http://100.64.0.2:1';
    // The member was let in again (admission 2): the key saved for it is of admission 1, or of one an older version did not write.
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [bAddress], 2)]) });
    const b = machine(bAddress, { connection: 'connecting' }, { coreId: 'b' });
    if (saved === 'no admission written') delete b.epoch;
    const client = new WsClient({ url: b.id, token: '' });
    const wake = vi.spyOn(client, 'wake').mockResolvedValue();
    Object.assign(b.store, { client });
    const { stub, workspace: ws, added, removed } = workspace([a, b]);
    // Another window writes the mark of admission 1 once this pass looked at the saved machines.
    let written = false;
    Object.defineProperty(stub, 'settled', { get: () => {
      if (!written) {
        written = true;
        if (dropped === 'its address') setDropped(bAddress, 1);
        else removeBrought(bAddress, { coreId: 'b', groupId: 'grp' }, 1);
      }
      return true;
    } });
    const links = new GroupLinks(ws, { reach: async (addresses) => addresses[0] ?? null, secure: () => false });
    links.retry('b');
    await settle();
    expect(wake).not.toHaveBeenCalled();
    // The next pass lets that key go and asks for a ticket of admission 2.
    links.retry('b');
    await settle();
    expect(wake).not.toHaveBeenCalled();
    expect(removed).toEqual([b.id]);
    expect(added.map((entry) => [entry.endpoint.url, entry.endpoint.epoch])).toEqual([[bAddress, 2]]);
  });

  it('reconnects through a valid saved relay after the direct upgrade failed', async () => {
    const member = { ...members[1]!, coreId: 'b'.repeat(64) };
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, member]) });
    const b = machine(groupRelayUrl(a.id, member.coreId), {}, { coreId: member.coreId });
    const client = new WsClient({ url: b.id, token: '' });
    const wake = vi.spyOn(client, 'wake').mockResolvedValue();
    Object.assign(b.store, { client });
    const { workspace: ws } = workspace([a, b]);
    let now = 1_000_000;
    const links = new GroupLinks(ws, { reach: async () => null, secure: () => false, now: () => now });
    await links.reconcile();
    await settle();
    expect(wake).not.toHaveBeenCalled();

    // The direct look missed while the relay carried the member: the member is not being looked for, Reconnect is the client's.
    storeOf(b).connection = 'connecting';
    expect(links.reconnectProbing(b.store)).toBe(false);
    // Once the relay is down too and the direct look misses again, discovery reconnects it.
    now += 30_000;
    await links.reconcile();
    await settle();
    expect(links.reconnectProbing(b.store)).toBe(true);
    await settle();
    expect(wake).toHaveBeenCalledTimes(1);
  });

  it('drops a machine the group brought once a hand-paired member no longer lists it, whatever it and its friends say', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!]) });
    // Removed, still connected, still listing itself: its own word does not keep it.
    const defiant = machine('http://100.64.0.2:1', { group: group('b', [...members, core('y', ['http://100.64.0.9:1'])]) }, { coreId: 'b' });
    // A second removed machine that vouches for the first, and is vouched for by it: neither counts.
    const accomplice = machine('http://100.64.0.9:1', { group: group('y', [...members, core('y', ['http://100.64.0.9:1'])]) }, { coreId: 'y' });
    // Paired by hand: never the group's to drop. From another group: this group has no say on it.
    const byHand = machine('http://server:1', { group: null });
    const elsewhere = machine('http://10.9.9.9:1', { connection: 'closed', client: null }, { coreId: 'z', groupId: 'other' });
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([{ url: 'http://10.9.9.9:1', label: 'Z', token: 'key', paired: true, coreId: 'z', groupId: 'other' }]));
    const { workspace: ws, removed, added } = workspace([a, defiant, accomplice, byHand, elsewhere]);
    const links = new GroupLinks(ws, { reach: async () => 'http://100.64.0.9:1', secure: () => false });
    await links.reconcile();
    await settle();
    expect(removed).toEqual(['http://100.64.0.2:1', 'http://100.64.0.9:1']);
    // And what the removed machine's roster lists is not connected to on its word.
    expect(added).toEqual([]);
  });

  it('forgets the key of the machine this window opens on when the group that brought it dropped it', async () => {
    const opened = machine('http://100.64.0.2:1', { group: group('b', members) }, { coreId: 'b' });
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!]) });
    const { stub, workspace: ws, removed } = workspace([opened, a]);
    const links = new GroupLinks(ws, { reach: async () => null, secure: () => false });
    await links.reconcile();
    // Dropped by the group, not moved: its address is marked for every window.
    expect(stub.dropPrimary).toHaveBeenCalledWith('http://100.64.0.2:1', true);
    expect(removed).toEqual([]);
  });

  it('drops a machine whose key was revoked when nobody of its group is left to vouch for it', async () => {
    const a = machine('http://10.0.0.1:1', { group: null });
    const orphan = machine('http://100.64.0.2:1', { connection: 'closed', client: null }, { coreId: 'b' });
    const { workspace: ws, removed } = workspace([a, orphan]);
    const links = new GroupLinks(ws, { reach: async () => null, secure: () => false });
    await links.reconcile();
    expect(removed).toEqual(['http://100.64.0.2:1']);
  });

  it('keeps the shell\'s own core a voice of its group once Machines merged the connections: a member whose key died asks a ticket again, after a reload too', async () => {
    const OPENED = 'https://mn56.test:11443', LOCAL = 'http://127.0.0.1:51032', A = 'https://pve.test:18443';
    const cores = [core('mn56', [OPENED]), core('skoll', ['https://skoll.test']), core('boite', [A])];
    // The window opened on a machine the group brought, and the shell's own core sits beside it, paired by nothing but this computer.
    const open = (...held: Machine[]) => {
      const local = machine(LOCAL, { group: group('skoll', cores), owner: true, localCore: true });
      const view = workspace([machine(OPENED, { group: group('mn56', cores), owner: true }, { coreId: 'mn56' }), local, ...held]);
      return { ...view, local, links: new GroupLinks(view.workspace, { reach: async (addresses) => addresses[0] ?? null, secure: () => false }), machines: new ConnectionGroup(view.workspace) };
    };
    // Its key died when it gave another address; it gives A again. Machines is open.
    const live = open(machine(A, { connection: 'closed', client: null }, { coreId: 'boite' }));
    await live.machines.merge();
    await live.links.reconcile();
    await settle();
    expect(storeOf(live.local).client!.call).toHaveBeenCalledWith('group.ticket', { coreId: 'boite', url: A });
    expect(live.added.map(({ endpoint }) => endpoint)).toEqual([{ url: A, token: '', ticket: `ticket-for-${LOCAL}`, coreId: 'boite', groupId: 'grp', epoch: 1 }]);
    // Reloaded on Machines: the page merges again before the links have looked.
    const reloaded = open();
    await reloaded.machines.merge();
    await reloaded.links.reconcile();
    await settle();
    expect(reloaded.added.map(({ endpoint }) => endpoint)).toEqual([{ url: A, token: '', ticket: `ticket-for-${LOCAL}`, coreId: 'boite', groupId: 'grp', epoch: 1 }]);
  });

  it('does not reach a second time a machine paired by hand that said who it is, before it said what its group is', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const byHand = machine('http://203.0.113.9:1', { core: { coreId: 'b' }, groupKnown: false });
    const { workspace: ws, added, removed } = workspace([a, byHand]);
    const reach = vi.fn(async (addresses: string[]) => addresses[0] ?? null);
    const links = new GroupLinks(ws, { reach, secure: () => false });
    await links.reconcile();
    await settle();
    expect(reach).not.toHaveBeenCalled();
    expect([added, removed]).toEqual([[], []]);
    expect(links.states).toEqual({});
  });

  it('lets go of what the group brought once the same machine, paired by hand, answers too, but never under the window', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const brought = machine('http://192.168.1.20:1', { group: group('b', members) }, { coreId: 'b' });
    const byHand = machine('http://203.0.113.9:1', { connection: 'connecting', groupKnown: false });
    const { stub, workspace: ws, added, removed } = workspace([a, brought, byHand]);
    const links = new GroupLinks(ws, { reach: async (addresses) => addresses[0] ?? null, secure: () => false });
    // It has not answered yet: only the group reaches the machine.
    stub.active = brought.store;
    await links.reconcile();
    expect(removed).toEqual([]);
    Object.assign(storeOf(byHand), { connection: 'ready', core: { coreId: 'b' } });
    await links.reconcile();
    expect(removed).toEqual([]);
    stub.active = a.store;
    await links.reconcile();
    await links.reconcile();
    await settle();
    expect(removed).toEqual([brought.id]);
    expect(added).toEqual([]);
    expect(links.states).toEqual({});
  });

  it('waits for the remembered machines to be added before it looks for a missing member', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { stub, workspace: ws, added } = workspace([a]);
    stub.settled = false;
    const links = new GroupLinks(ws, { reach: async (addresses) => addresses[0] ?? null, secure: () => false });
    await links.reconcile();
    await settle();
    expect(added).toEqual([]);
    stub.settled = true;
    await links.reconcile();
    await settle();
    expect(added.map((entry) => entry.endpoint.coreId)).toEqual(['b']);
  });

  it('lets a machine that has not answered about its group neither vouch nor block the others', async () => {
    const silent = machine('http://10.0.0.9:1', { group: null, groupKnown: false });
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!]) });
    const gone = machine('http://100.64.0.2:1', { connection: 'closed', client: null }, { coreId: 'b' });
    const { workspace: ws, removed } = workspace([silent, a, gone]);
    const links = new GroupLinks(ws, { reach: async () => null, secure: () => false });
    await links.reconcile();
    expect(removed).toEqual(['http://100.64.0.2:1']);
    // Alone, it decides nothing.
    const { workspace: quiet, removed: untouched, added } = workspace([silent, machine('http://100.64.0.2:1', { connection: 'closed', client: null }, { coreId: 'b' })]);
    await new GroupLinks(quiet, { reach: async () => 'http://100.64.0.2:1', secure: () => false }).reconcile();
    await settle();
    expect(untouched).toEqual([]);
    expect(added).toEqual([]);
  });

  it('reaches a machine anew when it starts giving HTTPS, instead of sending the old key over HTTP again', async () => {
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([{ url: 'http://100.64.0.2:1', label: 'B', token: 'key', paired: true, coreId: 'b', groupId: 'grp' }]));
    const upgraded = [members[0]!, core('b', ['https://b.example', 'http://100.64.0.2:1'])];
    const a = machine('http://10.0.0.1:1', { group: group('a', upgraded) });
    const b = machine('http://100.64.0.2:1', { group: group('b', upgraded) }, { coreId: 'b' });
    const { workspace: ws, removed, added } = workspace([a, b]);
    const links = new GroupLinks(ws, { reach: async (addresses) => addresses[0] ?? null, secure: () => false });
    await links.reconcile();
    await settle();
    expect(removed).toEqual(['http://100.64.0.2:1']);
    expect(added.map((entry) => entry.endpoint.url)).toEqual(['https://b.example']);
  });

  it('stops sending the old key over HTTP when the machine this window opened on starts giving HTTPS', async () => {
    const upgraded = [members[0]!, core('b', ['https://b.example', 'http://100.64.0.2:1'])];
    const opened = machine('http://100.64.0.2:1', { group: group('b', upgraded) }, { coreId: 'b' });
    const a = machine('http://10.0.0.1:1', { group: group('a', upgraded) });
    const { stub, workspace: ws, removed, added } = workspace([opened, a]);
    const links = new GroupLinks(ws, { reach: async (addresses) => addresses[0] ?? null, secure: () => false });
    await links.reconcile();
    await settle();
    // It only moved: nothing is marked, and it is reached where it is now.
    expect(stub.dropPrimary).toHaveBeenCalledWith('http://100.64.0.2:1', false);
    expect(removed).toEqual([]);
    expect(added.map((entry) => entry.endpoint.url)).toEqual(['https://b.example']);
  });

  it('sends a key the group brought over plain HTTP, at start, only where a hand-paired machine says it still stands', async () => {
    const entry = (url: string, coreId: string, groupId = 'grp') => ({ url, label: coreId, token: 'key', paired: true, coreId, groupId });
    const held = [entry('http://100.64.0.2:1', 'b'), entry('http://10.0.0.3:1', 'c'), entry('http://10.0.0.4:1', 'd'), entry('http://10.9.9.9:1', 'z', 'other')];
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify(held));
    const { workspace: ws } = workspace([machine('http://10.0.0.1:1', {})]);
    const roster = group('a', [...members, core('c', ['https://c.example', 'http://10.0.0.3:1'])]);
    // One machine paired by hand answers, another is off, a third is in no group.
    const ask = vi.fn(async (endpoint: Endpoint) => (endpoint.url === 'http://10.0.0.1:1' ? roster : endpoint.url === 'https://alone.example' ? null : undefined));
    const anchors = [{ url: 'http://10.0.0.1:1', token: 'hand' }, { url: 'http://10.0.0.5:1', token: 'hand' }, { url: 'https://alone.example', token: 'hand' }];
    const cleared = await new GroupLinks(ws, { secure: () => false, ask }).vet(held, anchors);
    expect(ask).toHaveBeenCalledTimes(3);
    // b still gives that address. c gives HTTPS now and d left the group: their keys are forgotten unsent.
    // Nobody here speaks for the other group, so its key is used as it was left.
    expect(cleared.map((env) => env.coreId)).toEqual(['b', 'z']);
    expect(readEnvironments().map((env) => env.coreId)).toEqual(['b', 'z']);
    // The machine that vouched is off: the key is used as it was left.
    expect(await new GroupLinks(ws, { secure: () => false, ask: async () => undefined }).vet([held[0]!], anchors)).toEqual([held[0]]);
    // Paired by hand in another window while the question was out: that pairing is not the one refused, and it stays.
    const repaired = { url: 'http://10.0.0.4:1', label: 'd', token: 'by-hand', paired: true };
    const late = vi.fn(async () => {
      rememberSession({ url: repaired.url, token: '', grant: 'g' }, repaired.token);
      return roster;
    });
    expect(await new GroupLinks(ws, { secure: () => false, ask: late }).vet([held[2]!], [anchors[0]!])).toEqual([]);
    expect(readEnvironments().find((env) => env.url === repaired.url)).toMatchObject({ token: 'by-hand', paired: true });
    expect(readEnvironments().find((env) => env.url === repaired.url)?.coreId).toBeUndefined();
  });

  it('waits past three seconds, and past the client\'s own ten for a hello, for a hand-paired machine whose socket opened, and forgets a key for an address it no longer gives', async () => {
    vi.useFakeTimers();
    try {
      // The group brought b at an address b gave up since: someone else may listen there now.
      const retired = { url: 'http://100.64.0.9:1', label: 'b', token: 'key', paired: true, coreId: 'b', groupId: 'grp' };
      localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([retired]));
      const { workspace: ws } = workspace([machine('http://10.0.0.1:1', {})]);
      const sockets: AnchorSocket[] = [];
      // Its socket opens at once and its hello is answered; the roster comes four seconds later.
      const links = new GroupLinks(ws, { secure: () => false, socket: () => take(sockets, new AnchorSocket(group('a', members), 0, 4000)) });
      const cleared = settled(links.vet([retired], [{ url: 'http://10.0.0.1:1', token: 'hand' }]));
      await vi.advanceTimersByTimeAsync(3500);
      expect(cleared.value).toBeUndefined();
      await vi.advanceTimersByTimeAsync(1000);
      expect(cleared.value).toEqual([]);
      expect(readEnvironments()).toEqual([]);
      expect(sockets.map((socket) => socket.closed)).toEqual([true]);

      // Its hello is answered only at twelve seconds: the question still stands, and the roster has the last word.
      localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([retired]));
      const slow = new GroupLinks(ws, { secure: () => false, socket: () => take(sockets, new AnchorSocket(group('a', members), 0, 0, 12_000)) });
      const late = settled(slow.vet([retired], [{ url: 'http://10.0.0.1:1', token: 'hand' }]));
      await vi.advanceTimersByTimeAsync(11_999);
      expect(late.value).toBeUndefined();
      await vi.advanceTimersByTimeAsync(2);
      expect(late.value).toEqual([]);
      expect(readEnvironments()).toEqual([]);
      expect(sockets.map((socket) => socket.closed)).toEqual([true, true]);
    } finally { vi.useRealTimers(); }
  });

  it('uses a held key as it was left after three seconds when no hand-paired machine opens a socket, and after fifteen when one opened and stays silent', async () => {
    vi.useFakeTimers();
    try {
      const held = { url: 'http://100.64.0.9:1', label: 'b', token: 'key', paired: true, coreId: 'b', groupId: 'grp' };
      localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([held]));
      const { workspace: ws } = workspace([machine('http://10.0.0.1:1', {})]);
      const anchor = [{ url: 'http://10.0.0.1:1', token: 'hand' }];
      const off = settled(new GroupLinks(ws, { secure: () => false, socket: () => new AnchorSocket(group('a', members), null, null) }).vet([held], anchor));
      await vi.advanceTimersByTimeAsync(2999);
      expect(off.value).toBeUndefined();
      await vi.advanceTimersByTimeAsync(1);
      expect(off.value).toEqual([held]);

      const silent = settled(new GroupLinks(ws, { secure: () => false, socket: () => new AnchorSocket(group('a', members), 0, null) }).vet([held], anchor));
      await vi.advanceTimersByTimeAsync(14_999);
      expect(silent.value).toBeUndefined();
      await vi.advanceTimersByTimeAsync(1);
      expect(silent.value).toEqual([held]);
      expect(readEnvironments()).toEqual([held]);
    } finally { vi.useRealTimers(); }
  });

  it('sends no ticket to an address one hand-paired machine still lists and another no longer does', async () => {
    // One roster is older: it still gives b the address b left, where somebody else may listen.
    const stale = machine('http://10.0.0.1:1', { group: group('a', members) });
    const current = machine('http://10.0.0.7:1', { group: group('c', [members[0]!, core('b', ['https://b.example']), core('c', ['http://10.0.0.7:1'])]) });
    const { workspace: ws, added } = workspace([stale, current]);
    const reach = vi.fn(async (addresses: string[]) => addresses[0] ?? null);
    const links = new GroupLinks(ws, { reach, secure: () => false });
    await links.reconcile();
    await settle();
    expect(reach).not.toHaveBeenCalled();
    expect(added).toEqual([]);
    expect(links.states['b']).toBe('insecure');
    // Once the two agree, the address they both give is used.
    storeOf(stale).group = group('a', [members[0]!, core('b', ['https://b.example']), core('c', ['http://10.0.0.7:1'])]);
    await new GroupLinks(ws, { reach, secure: () => false }).reconcile();
    await settle();
    expect(added.map((entry) => entry.endpoint.url)).toEqual(['https://b.example']);
  });

  it('sends no ticket where an attempt was heading once the rosters changed under it', async () => {
    const moved = [members[0]!, core('b', ['http://10.0.0.6:1'])];
    // While the old address is being tried, the roster says b gave it up.
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws, added } = workspace([a]);
    let tried = 0;
    const reach = vi.fn(async (addresses: string[]) => {
      tried += 1;
      if (tried === 1) storeOf(a).group = group('a', moved);
      return addresses[0] ?? null;
    });
    await new GroupLinks(ws, { reach, secure: () => false }).reconcile();
    await settle();
    await settle();
    // No ticket went to the address it left: the member was reached anew where the roster now puts it.
    expect(reach.mock.calls.map(([addresses]) => addresses)).toEqual([['http://100.64.0.2:1', 'http://192.168.1.20:1'], ['http://10.0.0.6:1']]);
    expect(added.map((entry) => entry.endpoint.url)).toEqual(['http://10.0.0.6:1']);

    // The same while the ticket is being asked for: it is not sent.
    const late = machine('http://10.0.0.1:1', { group: group('a', members) });
    storeOf(late).client!.call = vi.fn(async () => {
      storeOf(late).group = group('a', [members[0]!]);
      return { ticket: 'ticket-too-late' };
    });
    const { workspace: other, added: none } = workspace([late]);
    await new GroupLinks(other, { reach: async (addresses) => addresses[0] ?? null, secure: () => false }).reconcile();
    await settle();
    await settle();
    expect(storeOf(late).client!.call).toHaveBeenCalledTimes(1);
    expect(none).toEqual([]);
  });

  it.each([
    ['its address', 'probe'],
    ['the member', 'probe'],
    ['its address', 'ticket'],
    ['the member', 'ticket'],
  ] as const)('neither asks for nor uses a ticket at an address once another window drops %s while the %s is out', async (what, phase) => {
    const url = 'http://100.64.0.2:1';
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    // Another window heard the group drop that admission of b: the mark is all this one sees.
    const drop = () => (what === 'its address' ? setDropped(url, 1) : removeBrought(url, { coreId: 'b', groupId: 'grp' }, 1));
    const call = vi.fn(async (_method: string, _params: unknown) => {
      if (phase === 'ticket') drop();
      return { ticket: 'ticket' };
    });
    storeOf(a).client!.call = call;
    const { workspace: ws, added } = workspace([a]);
    const reach = vi.fn(async (addresses: string[]) => {
      if (phase === 'probe' && reach.mock.calls.length === 1) drop();
      return addresses[0] ?? null;
    });
    await new GroupLinks(ws, { reach, secure: () => false }).reconcile();
    for (let round = 0; round < 4; round++) await settle();
    if (phase === 'probe') expect(call).not.toHaveBeenCalledWith('group.ticket', { coreId: 'b', url });
    expect(added.map((entry) => entry.endpoint.url)).not.toContain(url);
    // Only that address went: the member, admitted still, is reached at another one it gives.
    expect(added.map((entry) => entry.endpoint.url)).toEqual(what === 'its address' ? ['http://192.168.1.20:1'] : []);
  });

  it('uses a ticket at an address whose older admission another window dropped meanwhile', async () => {
    const url = 'http://100.64.0.2:1';
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, { ...members[1]!, epoch: 2 }]) });
    storeOf(a).client!.call = vi.fn(async () => {
      removeBrought(url, { coreId: 'b', groupId: 'grp' }, 1);
      setDropped(url, 1);
      return { ticket: 'ticket' };
    });
    const { workspace: ws, added } = workspace([a]);
    await new GroupLinks(ws, { reach: async (addresses) => addresses[0] ?? null, secure: () => false }).reconcile();
    await settle();
    expect(added.map((entry) => [entry.endpoint.url, entry.endpoint.epoch])).toEqual([[url, 2]]);
  });

  it.each(['while it answers', 'once it answers again after a while'] as const)('tries at once a member let in again after it left the roster %s, whatever wait its old admission had', async (seen) => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const tickets = vi.fn(async () => { throw new Error('refused'); });
    storeOf(a).client!.call = tickets;
    const { workspace: ws } = workspace([a, elsewhere()]);
    const links = new GroupLinks(ws, { reach: async (addresses) => addresses[0] ?? null, secure: () => false });
    await links.reconcile();
    await settle();
    expect(tickets).toHaveBeenCalledTimes(1);
    if (seen === 'while it answers') {
      storeOf(a).group = group('a', [members[0]!]);
      await links.reconcile();
    } else await quietThenBack(links, a, group('a', [members[0]!]));
    storeOf(a).group = group('a', [members[0]!, { ...members[1]!, epoch: 2 }]);
    await links.reconcile();
    await settle();
    expect(tickets).toHaveBeenCalledTimes(2);
  });

  it.each(['while it answers', 'once it answers again after a while'] as const)('tries at once a member whose admission the group dropped, let in again before a member stopped listing the old one %s', async (seen) => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const tickets = vi.fn(async () => { throw new Error('refused'); });
    storeOf(a).client!.call = tickets;
    const { workspace: ws } = workspace([a, elsewhere()]);
    const links = new GroupLinks(ws, { reach: async (addresses) => addresses[0] ?? null, secure: () => false });
    await links.reconcile();
    await settle();
    expect(tickets).toHaveBeenCalledTimes(1);
    // The drop of that admission is heard; the member answering lists the next one at once.
    removeBrought('http://100.64.0.2:1', { coreId: 'b', groupId: 'grp' }, 1);
    const again = group('a', [members[0]!, { ...members[1]!, epoch: 2 }]);
    if (seen === 'while it answers') storeOf(a).group = again;
    else await quietThenBack(links, a, again);
    await links.reconcile();
    await settle();
    expect(tickets).toHaveBeenCalledTimes(2);
  });

  it.each(['a refusal already in', 'a probe out', 'a ticket out'] as const)('takes a member let in again at the same addresses, no drop heard here, with %s for the admission before, as the new one', async (when) => {
    const url = 'http://100.64.0.2:1';
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [url])]) });
    const probe = deferred<string | null>();
    let answer: ((value: { ticket: string }) => void) | undefined;
    const tickets = vi.fn(async () => {
      if (tickets.mock.calls.length > 1) return { ticket: 'ticket' };
      if (when === 'a refusal already in') throw new Error('refused');
      return when === 'a ticket out' ? new Promise<{ ticket: string }>((done) => { answer = done; }) : { ticket: 'ticket' };
    });
    storeOf(a).client!.call = tickets;
    const { workspace: ws, added } = workspace([a]);
    const reach = vi.fn(async (addresses: string[]): Promise<string | null> => (when === 'a probe out' && reach.mock.calls.length === 1 ? probe.promise : addresses.includes(url) ? url : null));
    const links = new GroupLinks(ws, { reach, secure: () => false });
    void links.reconcile();
    await settle();
    // The member answering lists the next admission, at the same addresses; nothing passes before what was out comes back.
    storeOf(a).group = group('a', [members[0]!, core('b', [url], 2)]);
    if (when === 'a probe out') probe.resolve(url);
    else if (when === 'a ticket out') answer!({ ticket: 'old' });
    else await links.reconcile();
    await settle();
    await settle();
    expect(added.map((entry) => entry.endpoint.epoch)).toEqual([2]);
  });

  const url2 = 'http://100.64.0.2:1';
  it.each((['before the hello', 'as its key comes back'] as const).flatMap((when) => ([
    ['every member answering lists the next admission', [[url2, 2]]],
    ['the next admission was heard, then every member went quiet', []],
    ['the member gave that address up for another', [['http://100.64.0.3:1', 1]]],
    // What a pass heard last still holds once nobody answers: the key sent for the route given up stays refused.
    ['the member gave that address up for another, heard, then every member went quiet', []],
    ['the group dropped it', []],
    // Nothing said against it: before the hello the ticket waits for a witness; once it was sent, the key it brought stands.
    ['every member went quiet, nothing heard', when === 'before the hello' ? [] : [[url2, 1]]]
  ] as const).map(([change, expected]) => [change, when, expected] as const)))('once %s %s, takes the key of a ticket only as the group then stands, and reaches the member as it stands now', async (change, when, expected) => {
    const url = url2;
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [url])]) });
    const { stub, workspace: ws, added } = workspace([a]);
    const links = new GroupLinks(ws, { reach: async (addresses) => addresses[0] ?? null, secure: () => false });
    let changed = false;
    const happen = async (): Promise<void> => {
      changed = true;
      if (change === 'the group dropped it') { removeBrought(url, { coreId: 'b', groupId: 'grp' }, 1); return; }
      if (change !== 'every member went quiet, nothing heard') storeOf(a).group = group('a', [members[0]!, change.includes('another') ? core('b', ['http://100.64.0.3:1']) : core('b', [url], 2)]);
      if (change.includes('heard')) await links.reconcile();
      if (change.includes('quiet')) storeOf(a).connection = 'closed';
    };
    // The ticket is here; the change comes before its hello is sent, or before its answer is taken, and nothing passes in between.
    stub.add.mockImplementation(async (endpoint: Endpoint, label?: string, quiet = false, accept?: (spent: boolean) => boolean) => {
      const first = !changed && endpoint.url === url && endpoint.epoch === 1;
      if (first && when === 'before the hello') await happen();
      if (accept?.(false) === false) return false;
      if (first && when === 'as its key comes back') await happen();
      if (accept?.(true) === false) return false;
      added.push({ endpoint, label, quiet });
      return true;
    });
    void links.reconcile();
    for (let turn = 0; turn < 4; turn++) await settle();
    expect(added.map(({ endpoint }) => [endpoint.url, endpoint.epoch])).toEqual(expected);
  });

  const hows = ['direct', 'relayed', 'relayed, another member still listing the admission before'] as const;
  // How the owner or the page asks: the member opened (`retry`), Reconnect as MachineReconnect.svelte runs it, the network back (`resumeMachines`, then `retry`).
  it.each(hows.flatMap((how) => (['retry', 'Reconnect', 'resumeMachines'] as const).map((by) => [how, by] as const)))('lets a %s key of the admission before go, unmarked, instead of waking it on %s once every member answering lists the next', async (how, by) => {
    // Relayed, this page is secure: none of the member's own addresses may be dialled, and the member answering carries it.
    const listed = { ...members[1]!, coreId: 'b'.repeat(64) };
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, listed]) });
    const url = how === 'direct' ? 'http://100.64.0.2:1' : groupRelayUrl(a.id, listed.coreId);
    const saved = url;
    const b = machine(saved, { connection: 'connecting' }, { coreId: listed.coreId });
    const client = new WsClient({ url: saved, token: '' });
    const wake = vi.spyOn(client, 'wake').mockResolvedValue();
    const connect = vi.fn(async () => undefined);
    Object.assign(b.store, { client, connect });
    const diverging = how === 'relayed, another member still listing the admission before';
    const c = machine('http://10.0.0.3:1', { group: group('c', [members[0]!, listed, core('c', ['http://10.0.0.3:1'])]) });
    const { stub, workspace: ws, added, removed } = workspace(diverging ? [a, b, c] : [a, b]);
    const links = new GroupLinks(ws, { reach: async (addresses) => (addresses.includes(url) ? url : null), secure: () => how !== 'direct' });
    storeOf(a).group = group('a', [members[0]!, { ...listed, epoch: 2 }]);
    if (by === 'retry') links.retry(listed.coreId);
    else if (by === 'Reconnect') { if (!links.reconnectProbing(b.store)) await client.wake(); }
    else {
      Workspace.prototype.resumeMachines.call(Object.assign(stub, { groups: links }) as unknown as Workspace);
      links.retry();
    }
    await settle();
    await settle();
    if (diverging) {
      // One member still at the admission the key is of: the key stands, and is woken as before.
      expect(removed).toEqual([]);
      expect(wake).toHaveBeenCalled();
      return;
    }
    expect([wake.mock.calls.length, connect.mock.calls.length]).toEqual([0, 0]);
    expect(removed).toEqual([saved]);
    expect([isDropped(saved), isMemberDropped('grp', listed.coreId)]).toEqual([false, false]);
    expect(added.map((entry) => entry.endpoint.epoch)).toEqual([2]);
  });

  it('wakes no saved key of the admission before for Reconnect when the next one is listed while the pass awaited', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const b = machine('http://100.64.0.2:1', { connection: 'connecting' }, { coreId: 'b' });
    const client = new WsClient({ url: b.id, token: '' });
    const wake = vi.spyOn(client, 'wake').mockResolvedValue();
    const connect = vi.fn(async () => undefined);
    Object.assign(b.store, { client, connect });
    // A machine nobody lists any more is let go first: the next admission of the member is listed during that wait.
    const left = machine('http://10.0.0.9:1', { connection: 'closed' }, { coreId: 'z' });
    const { stub, workspace: ws } = workspace([a, b, left]);
    const remove = stub.remove.getMockImplementation()!;
    stub.remove.mockImplementation(async (id: string, dropped?: boolean) => {
      storeOf(a).group = group('a', [members[0]!, { ...members[1]!, epoch: 2 }]);
      await remove(id, dropped);
    });
    const links = new GroupLinks(ws, { reach: async () => null, secure: () => false });
    await links.reconcile({ coreId: 'b', reconnect: b.store });
    await settle();
    expect(stub.remove).toHaveBeenCalledWith(left.id, true);
    expect([wake.mock.calls.length, connect.mock.calls.length]).toEqual([0, 0]);
  });

  it('keeps the wait of a refused ticket while one member lists the next admission and another still the one refused', async () => {
    const url = 'http://100.64.0.2:1';
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [url])]) });
    const c = machine('http://10.0.0.3:1', { group: group('c', [members[0]!, core('b', [url]), core('c', ['http://10.0.0.3:1'])]) });
    const tickets = vi.fn(async () => { throw new Error('refused'); });
    storeOf(a).client!.call = tickets;
    storeOf(c).client!.call = tickets;
    const { workspace: ws } = workspace([a, c]);
    const links = new GroupLinks(ws, { reach: async (addresses) => (addresses.includes(url) ? url : null), secure: () => false });
    await links.reconcile();
    await settle();
    expect(tickets).toHaveBeenCalledTimes(1);
    storeOf(a).group = group('a', [members[0]!, core('b', [url], 2)]);
    await links.reconcile();
    await settle();
    expect(tickets).toHaveBeenCalledTimes(1);
  });

  it('tries the admission let in since at once when the one a ticket out was for is dropped and the ticket refused', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    let refuse!: (error: Error) => void;
    const tickets = vi.fn(() => (tickets.mock.calls.length === 1 ? new Promise((_, no) => { refuse = no; }) : Promise.reject(new Error('refused'))));
    storeOf(a).client!.call = tickets;
    const { workspace: ws } = workspace([a]);
    const links = new GroupLinks(ws, { reach: async (addresses) => addresses[0] ?? null, secure: () => false });
    void links.reconcile();
    await settle();
    expect(tickets).toHaveBeenCalledTimes(1);
    // The next admission is listed while the ticket is out, then the drop of the one it is for is heard, then the member refuses.
    storeOf(a).group = group('a', [members[0]!, { ...members[1]!, epoch: 2 }]);
    await links.reconcile();
    removeBrought('http://100.64.0.2:1', { coreId: 'b', groupId: 'grp' }, 1);
    refuse(new Error('refused'));
    await settle();
    await settle();
    expect(tickets).toHaveBeenCalledTimes(2);
  });

  it('starts a member over at 30 seconds once a drop heard while nobody of its group answered ran out, the same roster back', async () => {
    let now = Date.now();
    const clock = vi.spyOn(Date, 'now').mockImplementation(() => now);
    try {
      const a = machine('http://10.0.0.1:1', { group: group('a', members) });
      const { workspace: ws } = workspace([a]);
      const reach = vi.fn(async (_addresses: string[]): Promise<string | null> => null);
      const attempts = () => reach.mock.calls.filter(([addresses]) => addresses.includes('http://100.64.0.2:1')).length;
      const links = new GroupLinks(ws, { reach, secure: () => false, now: () => now });
      await links.reconcile();
      await settle();
      // Nothing answered for nine hours: on the ten minute pace by now.
      now += 9 * 3_600_000;
      await links.reconcile();
      await settle();
      expect(attempts()).toBe(2);
      storeOf(a).connection = 'connecting';
      removeBrought('http://100.64.0.2:1', { coreId: 'b', groupId: 'grp' }, 1);
      await links.reconcile();
      now += 10 * 60_000 + 1;
      storeOf(a).connection = 'ready';
      await links.reconcile();
      await settle();
      expect(attempts()).toBe(3);
      now += 30_000;
      await links.reconcile();
      await settle();
      expect(attempts()).toBe(4);
    } finally {
      clock.mockRestore();
    }
  });

  it.each([
    ['a refused ticket', 1, 1], ['a probe nothing answered', 2, 1],
    // A mark of an earlier admission speaks for that one only: the one let in since keeps its offline age.
    ['a probe nothing answered, its admission before this one dropped', 2, 2],
  ] as const)('keeps the wait after %s of a member whose group nobody answering speaks for a while', async (miss, tries, epoch) => {
    let now = 1_000_000;
    const roster = [members[0]!, { ...members[1]!, epoch }];
    if (epoch === 2) removeBrought('http://100.64.0.2:1', { coreId: 'b', groupId: 'grp' }, 1);
    const a = machine('http://10.0.0.1:1', { group: group('a', roster) });
    const tickets = vi.fn(async () => { throw new Error('refused'); });
    storeOf(a).client!.call = tickets;
    const { workspace: ws } = workspace([a, elsewhere()]);
    const reach = vi.fn(async (addresses: string[]) => (miss === 'a refused ticket' ? addresses[0] ?? null : null));
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => now });
    await links.reconcile();
    await settle();
    const attempts = () => (miss === 'a refused ticket' ? tickets.mock.calls.length : reach.mock.calls.filter(([addresses]) => addresses.includes('http://100.64.0.2:1')).length);
    expect(attempts()).toBe(1);
    // 30 seconds on, with the same roster again: a probe that missed is due, a refused ticket waits its minute.
    await quietThenBack(links, a, group('a', roster));
    now += 30_000;
    await links.reconcile();
    await settle();
    expect(attempts()).toBe(tries);
  });

  it.each([
    ['while it answers', 'answers'], ['while it answers', 'answers nothing'],
    ['once it answers again after a while', 'answers'], ['once it answers again after a while', 'answers nothing'],
    // Dropped by the group, though the member that answers lists the next admission before it stopped listing that one.
    ['by its drop', 'answers'], ['by its drop', 'answers nothing'],
  ] as const)('a probe of an admission that left the roster %s, which then %s once the member is let in again, keeps nothing of it and tries the new one at once', async (seen, answer) => {
    const url = 'http://100.64.0.2:1';
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [url])]) });
    const { workspace: ws, added } = workspace([a, elsewhere()]);
    const probe = deferred<string | null>();
    const reach = vi.fn(async (addresses: string[]): Promise<string | null> => (reach.mock.calls.length === 1 ? probe.promise : answer === 'answers' && addresses.includes(url) ? url : null));
    const links = new GroupLinks(ws, { reach, secure: () => false });
    void links.reconcile();
    await settle();
    if (seen === 'by its drop') removeBrought(url, { coreId: 'b', groupId: 'grp' }, 1);
    else if (seen === 'while it answers') {
      storeOf(a).group = group('a', [members[0]!]);
      await links.reconcile();
    } else await quietThenBack(links, a, group('a', [members[0]!]));
    storeOf(a).group = group('a', [members[0]!, core('b', [url], 2)]);
    await links.reconcile();
    probe.resolve(answer === 'answers' ? url : null);
    await settle();
    await settle();
    expect(added.map((entry) => [entry.endpoint.url, entry.endpoint.epoch])).toEqual(answer === 'answers' ? [[url, 2]] : []);
    // Its own address asked again for the new admission, past the relay the old attempt fell back on.
    expect(reach.mock.calls.filter(([addresses]) => addresses.includes(url))).toHaveLength(2);
  });

  it('retries at once a member whose addresses moved under an attempt, and only once a minute', async () => {
    let now = 1_000_000;
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws, added } = workspace([a]);
    // Every attempt finds the roster changed under it: the address it was heading to is no longer the newest.
    let rev = 1;
    const reach = vi.fn(async (addresses: string[]) => {
      rev += 1;
      storeOf(a).group = group('a', [members[0]!, core('b', [`http://10.0.${rev}.6:1`])]);
      return addresses[0] ?? null;
    });
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => now });
    await links.reconcile();
    await settle();
    await settle();
    // The first attempt and one immediate retry: then the minute's wait applies again.
    expect(reach).toHaveBeenCalledTimes(2);
    expect(added).toEqual([]);
    now += 61_000;
    await links.reconcile();
    await settle();
    await settle();
    expect(reach).toHaveBeenCalledTimes(4);
  });

  it('lets go of a machine another window was told the group dropped, whoever answers here, and does not go back to it on a stale listing', async () => {
    const url = 'http://100.64.0.2:1';
    rememberSession({ url, token: '', ticket: 't', coreId: 'b', groupId: 'grp', epoch: 1 }, 'key');
    // Another window, sharing this one's storage, was told the group dropped b.
    removeBrought(url, { coreId: 'b', groupId: 'grp' }, 1);
    // Here the hand-paired machine has not caught up and still lists b, and b itself never says which group it is in.
    const stale = group('a', [members[0]!, core('b', [url], 1)]);
    const a = machine('http://10.0.0.1:1', { group: stale, groupKnown: false });
    const b = machine(url, { group: null, groupKnown: false }, { coreId: 'b' });
    const { stub, workspace: ws, removed, added } = workspace([a, b]);
    const reach = vi.fn(async (addresses: string[]) => addresses[0] ?? null);
    await new GroupLinks(ws, { reach, secure: () => false }).reconcile();
    // Nobody here has answered about its group, and b goes all the same.
    expect(removed).toEqual([url]);
    expect(stub.remove).toHaveBeenCalledWith(url, true);
    // The stale listing, the admission that was dropped, gets no ticket asked for that address.
    storeOf(a).groupKnown = true;
    await new GroupLinks(ws, { reach, secure: () => false }).reconcile();
    await settle();
    expect(reach).not.toHaveBeenCalled();
    expect(added).toEqual([]);
    // Admitted again, the machine is listed under a later admission: it is reached, and the key it hands back ends the mark.
    storeOf(a).group = group('a', [members[0]!, core('b', [url], 2)]);
    await new GroupLinks(ws, { reach, secure: () => false }).reconcile();
    await settle();
    expect(added.map((entry) => [entry.endpoint.url, entry.endpoint.epoch])).toEqual([[url, 2]]);
  });

  it('lets go of a dropped machine under whichever of its addresses this window holds it', async () => {
    const other = 'http://192.168.1.20:1';
    // The window that was told had the machine at one address; this one holds it at another.
    rememberSession({ url: 'http://100.64.0.2:1', token: '', ticket: 't', coreId: 'b', groupId: 'grp', epoch: 1 }, 'key');
    removeBrought('http://100.64.0.2:1', { coreId: 'b', groupId: 'grp' }, 1);
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const b = machine(other, { group: group('b', members) }, { coreId: 'b' });
    const { stub, workspace: ws, removed, added } = workspace([a, b]);
    const reach = vi.fn(async (addresses: string[]) => addresses[0] ?? null);
    await new GroupLinks(ws, { reach, secure: () => false }).reconcile();
    await settle();
    expect(removed).toEqual([other]);
    expect(stub.remove).toHaveBeenCalledWith(other, true);
    // The member that has not caught up lists both addresses: neither gets a ticket for the admission that was dropped.
    expect(reach).not.toHaveBeenCalled();
    expect(added).toEqual([]);
  });

  it('takes the word of the hand-paired machine that no longer lists a member over the one that still does', async () => {
    const stale = machine('http://10.0.0.1:1', { group: group('a', members) });
    const current = machine('http://10.0.0.7:1', { group: group('c', [members[0]!, core('c', ['http://10.0.0.7:1'])]) });
    const { workspace: ws, added } = workspace([stale, current]);
    const links = new GroupLinks(ws, { reach: async (addresses) => addresses[0] ?? null, secure: () => false });
    await links.reconcile();
    await settle();
    // b is listed by one and dropped by the other: no ticket is asked for it.
    expect(added.map((entry) => entry.endpoint.coreId)).toEqual([]);
  });

  it('reaches a member a secure page cannot dial through the hand-paired machine that answers, with a ticket that machine picks the address of', async () => {
    // The phone's page came from this machine over HTTPS; the desktop gives tailnet and LAN addresses over plain HTTP only,
    // which the two rosters list in a different order: the same addresses all the same.
    const page = window.location.origin;
    const lan = ['http://100.64.0.19:49466', 'http://192.168.1.3:49466'];
    const other = machine('https://other.example', { group: group('o', [core('o', ['https://other.example']), core('pc', [...lan].reverse())]) });
    const served = machine(page, { group: group('m2', [core('m2', [page]), core('pc', lan)]) });
    const { workspace: ws, added } = workspace([other, served]);
    // Both are tried at once; the page's machine answers first.
    const reach = vi.fn(async (addresses: string[]) => addresses.find((address) => address.startsWith(page)) ?? null);
    const links = new GroupLinks(ws, { reach, secure: () => true });
    await links.reconcile();
    await settle();
    // Nothing of its own is dialled from a secure page; every hand-paired machine that lists it may carry it.
    expect(reach.mock.calls.map(([addresses]) => addresses)).toEqual([['https://other.example/group/relay/pc', `${page}/group/relay/pc`]]);
    expect(storeOf(served).client!.call).toHaveBeenCalledWith('group.ticket', { coreId: 'pc' });
    expect(storeOf(other).client!.call).not.toHaveBeenCalled();
    expect(added).toEqual([{ endpoint: { url: `${page}/group/relay/pc`, token: '', ticket: `ticket-for-${page}`, coreId: 'pc', groupId: 'grp', epoch: 1 }, label: 'PC', quiet: true }]);
    expect(links.states).toEqual({});
  });

  it('asks no ticket to carry a member that a hand-paired machine stops listing while its route is tried', async () => {
    const page = window.location.origin;
    const desktop = core('pc', ['http://100.64.0.19:49466']);
    const other = machine('https://other.example', { group: group('o', [core('o', ['https://other.example']), desktop]) });
    const served = machine(page, { group: group('m2', [core('m2', [page]), desktop]) });
    const { workspace: ws, added } = workspace([other, served]);
    const links = new GroupLinks(ws, {
      secure: () => true,
      reach: async (addresses) => {
        // The other machine removes it from the group meanwhile; the page's machine has not heard yet.
        storeOf(other).group = group('o', [core('o', ['https://other.example'])]);
        return addresses.find((address) => address.startsWith(page)) ?? null;
      },
    });
    await links.reconcile();
    await settle();
    expect(storeOf(served).client!.call).not.toHaveBeenCalledWith('group.ticket', expect.anything());
    expect(added).toEqual([]);
  });

  it('keeps a member carried by another while that one lists it, and moves it to its own address once one answers', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const relayUrl = 'http://10.0.0.1:1/group/relay/b';
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([{ url: relayUrl, label: 'B', token: 'key', paired: true, coreId: 'b', groupId: 'grp' }]));
    const carried = machine(relayUrl, { group: group('b', members) }, { coreId: 'b' });
    const { stub, workspace: ws, added, removed } = workspace([a, carried]);
    let now = 1_000_000;
    let direct: string | null = null;
    const reach = vi.fn(async (addresses: string[]) => (addresses[0]?.includes('/group/relay/') ? addresses[0] : direct));
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => now });
    await links.reconcile();
    await settle();
    // Its own addresses are tried, none answers: the carried machine stays as it is.
    expect(reach.mock.calls.map(([addresses]) => addresses)).toEqual([['http://100.64.0.2:1', 'http://192.168.1.20:1']]);
    expect(removed).toEqual([]);
    expect(added).toEqual([]);
    // Not again within the minute.
    await links.reconcile();
    await settle();
    expect(reach).toHaveBeenCalledTimes(1);
    // A minute on, one answers: the carried route goes and the machine is reached there.
    now += 60_000;
    direct = 'http://100.64.0.2:1';
    await links.reconcile();
    await settle();
    expect(storeOf(a).client!.call).toHaveBeenCalledWith('group.ticket', { coreId: 'b', url: 'http://100.64.0.2:1' });
    // It moved: the member and the route stay usable should it need carrying again.
    expect(stub.remove).toHaveBeenCalledExactlyOnceWith(relayUrl, false);
    expect(added.map((entry) => entry.endpoint.url)).toEqual(['http://100.64.0.2:1']);
  });

  it('keeps the carried route when the direct one it found does not take', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const relayUrl = 'http://10.0.0.1:1/group/relay/b';
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([{ url: relayUrl, label: 'B', token: 'key', paired: true, coreId: 'b', groupId: 'grp' }]));
    const carried = machine(relayUrl, { group: group('b', members) }, { coreId: 'b' });
    const { stub, workspace: ws, removed } = workspace([a, carried]);
    stub.add.mockResolvedValue(false);
    const links = new GroupLinks(ws, { reach: async (addresses) => (addresses[0]?.includes('/group/relay/') ? addresses[0] : 'http://100.64.0.2:1'), secure: () => false });
    await links.reconcile();
    await settle();
    expect(stub.add).toHaveBeenCalledTimes(1);
    expect(removed).toEqual([]);
    expect(stub.machines).toContain(carried);
  });

  it('at start, keeps the key of a member reached through another while the group still lists it', async () => {
    // A real core id: a relay address names the machine by its 64-character fingerprint.
    const pc = 'f'.repeat(64);
    const anchor: Endpoint = { url: 'http://10.0.0.1:1', token: 'a-key' };
    const relayed = { url: `http://10.0.0.1:1/group/relay/${pc}`, label: 'PC', token: 'key', paired: true, coreId: pc, groupId: 'grp' };
    const { workspace: ws } = workspace([machine('http://10.0.0.1:1', {})]);
    const listing = new GroupLinks(ws, { secure: () => false, ask: async () => group('a', [members[0]!, core(pc, ['http://pc.tail:1'])]) });
    expect(await listing.vet([relayed], [anchor])).toEqual([relayed]);
    const dropped = new GroupLinks(ws, { secure: () => false, ask: async () => group('a', [members[0]!]) });
    expect(await dropped.vet([relayed], [anchor])).toEqual([]);
  });

  it('at start, holds back a key reached through a member, saved with no group, once its admission is marked at the member\'s own address', async () => {
    const pc = 'f'.repeat(64);
    const anchor: Endpoint = { url: 'http://10.0.0.1:1', token: 'a-key' };
    // Saved before entries kept their group: the member that carries it says which group it is of.
    const legacy = { url: groupRelayUrl('http://10.0.0.1:1', pc), label: 'PC', token: 'legacy', paired: true, coreId: pc, epoch: 1 };
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ 'http://pc.tail:1': { at: Date.now(), epoch: 1 } }));
    const { workspace: ws } = workspace([machine('http://10.0.0.1:1', {})]);
    const links = new GroupLinks(ws, { secure: () => false, ask: async () => group('a', [members[0]!, core(pc, ['http://pc.tail:1'])]) });
    expect(await links.vet([legacy], [anchor])).toEqual([]);
  });

  it('at start, holds back a key reached through a member for an admission marked for that member, though no roster answers', async () => {
    const pc = 'f'.repeat(64);
    const old = { url: groupRelayUrl('http://10.0.0.1:1', pc), label: 'PC', token: 'old', paired: true, coreId: pc, groupId: 'grp', epoch: 1 };
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [`member grp ${pc}`]: { at: Date.now(), epoch: 1 } }));
    const { workspace: ws } = workspace([machine('http://10.0.0.1:1', {})]);
    const links = new GroupLinks(ws, { secure: () => false, ask: async () => undefined });
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([old]));
    expect(await links.vet([old], [{ url: 'http://10.0.0.1:1', token: 'a-key' }])).toEqual([]);
    // Refused, it is let go: a link naming that address does not read it again.
    expect(readEnvironments().filter((env) => env.url === old.url)).toEqual([]);
  });

  it('at start, holds back a key reached through a member for an admission another window marked for that member', async () => {
    const pc = 'f'.repeat(64);
    const anchor: Endpoint = { url: 'http://10.0.0.1:1', token: 'a-key' };
    const old = { url: groupRelayUrl('http://10.0.0.1:1', pc), label: 'PC', token: 'old', paired: true, coreId: pc, groupId: 'grp', epoch: 1 };
    // Marked from another route; the carrier still lists that admission.
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [`member grp ${pc}`]: { at: Date.now(), epoch: 1 } }));
    const { workspace: ws } = workspace([machine('http://10.0.0.1:1', {})]);
    const links = new GroupLinks(ws, { secure: () => false, ask: async () => group('a', [members[0]!, core(pc, ['http://pc.tail:1'])]) });
    expect(await links.vet([old], [anchor])).toEqual([]);
  });
});

type Probe = readonly [ms: number | null, answer: string | null];

/**
 * A `reach` whose member's own addresses and relay routes answer `answer` after `ms` (never for null), each unless
 * it is called off first. `plan` may be changed between attempts.
 */
function racing(plan: { direct: Probe; relay: Probe }) {
  const kindOf = (addresses: string[]) => (addresses[0]!.includes('/group/relay/') ? 'relay' : 'direct');
  const calledOff: string[] = [];
  const reach = vi.fn((addresses: string[], signal?: AbortSignal) => new Promise<string | null>((resolve) => {
    const kind = kindOf(addresses);
    const [ms, answer] = plan[kind];
    const off = (): void => {
      clearTimeout(timer);
      calledOff.push(kind);
      resolve(null);
    };
    const timer = ms === null ? undefined : setTimeout(() => {
      signal?.removeEventListener('abort', off);
      // An address it was not given does not answer: a probe reaches only what it dials.
      resolve(answer !== null && addresses.includes(answer) ? answer : null);
    }, ms);
    signal?.addEventListener('abort', off, { once: true });
  }));
  return { reach, calledOff, started: () => reach.mock.calls.map(([addresses]) => kindOf(addresses)) };
}

/** A member whose own addresses do not answer at once, raced against the members that carry it. */
describe('a member whose own addresses are slow to answer', () => {
  const RELAY = 'http://10.0.0.1:1/group/relay/b';
  const DIRECT = 'http://100.64.0.2:1';

  async function race<T>(body: () => Promise<T>): Promise<T> {
    vi.useFakeTimers();
    try {
      return await body();
    } finally {
      vi.useRealTimers();
    }
  }

  it('is tried through the members that carry it 1.2 s after its own addresses, and the first route that answers takes it', () => race(async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws, added } = workspace([a]);
    // Its own addresses are blackholed: no answer, no refusal, until the 4 s probe gives up.
    const { reach, started, calledOff } = racing({ direct: [4000, null], relay: [50, RELAY] });
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(1199);
    expect(started()).toEqual(['direct']);
    expect(links.states).toEqual({ b: 'connecting' });
    await vi.advanceTimersByTimeAsync(1);
    expect(started()).toEqual(['direct', 'relay']);
    // Carried 1.25 s in, not after the 4 s its own addresses take to give up; their probe is called off.
    await vi.advanceTimersByTimeAsync(50);
    expect(calledOff).toEqual(['direct']);
    expect(storeOf(a).client!.call).toHaveBeenCalledExactlyOnceWith('group.ticket', { coreId: 'b' });
    expect(added.map((entry) => entry.endpoint.url)).toEqual([RELAY]);
    expect(links.states).toEqual({});
  }));

  it('carried after that race, it still moves to its own address once one answers', () => race(async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { stub, workspace: ws, added, removed } = workspace([a]);
    const plan = { direct: [null, null] as Probe, relay: [50, RELAY] as Probe };
    const { reach, started } = racing(plan);
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(1250);
    expect(added.map((entry) => entry.endpoint.url)).toEqual([RELAY]);
    // The key the ticket became is kept, and the machine it opens is in, carried.
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([{ url: RELAY, label: 'B', token: 'key', paired: true, coreId: 'b', groupId: 'grp' }]));
    stub.machines.push(machine(RELAY, { group: group('b', members) }, { coreId: 'b' }));
    // Its own address comes back: within the minute nothing is tried, then that address alone, with no relay probe.
    plan.direct = [20, DIRECT];
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(0);
    expect(started()).toEqual(['direct', 'relay']);
    await vi.advanceTimersByTimeAsync(58_750);
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(20);
    expect(started()).toEqual(['direct', 'relay', 'direct']);
    expect(storeOf(a).client!.call).toHaveBeenLastCalledWith('group.ticket', { coreId: 'b', url: DIRECT });
    expect(added.map((entry) => entry.endpoint.url)).toEqual([RELAY, DIRECT]);
    expect(removed).toEqual([RELAY]);
  }));

  it('takes its own address when that answers late, while the carrying members are still tried, and spends nothing on them', () => race(async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws, added } = workspace([a]);
    const { reach, started, calledOff } = racing({ direct: [1500, DIRECT], relay: [1000, RELAY] });
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(1200);
    expect(started()).toEqual(['direct', 'relay']);
    await vi.advanceTimersByTimeAsync(300);
    expect(calledOff).toEqual(['relay']);
    expect(storeOf(a).client!.call).toHaveBeenCalledExactlyOnceWith('group.ticket', { coreId: 'b', url: DIRECT });
    // The carrying member would have answered at 2.2 s: it was called off, and nothing more is spent.
    await vi.advanceTimersByTimeAsync(5000);
    expect(storeOf(a).client!.call).toHaveBeenCalledTimes(1);
    expect(added.map((entry) => entry.endpoint.url)).toEqual([DIRECT]);
  }));

  it('goes to its own address when the member that answered the probe cannot take the client there', () => race(async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { stub, workspace: ws, added } = workspace([a]);
    // The carrier accepts the probe's socket, then answers the hello Unavailable: it cannot reach the member.
    stub.add.mockImplementation(async (endpoint: Endpoint) => {
      added.push({ endpoint, label: 'B', quiet: true });
      return endpoint.url !== RELAY;
    });
    const { reach, calledOff } = racing({ direct: [1500, DIRECT], relay: [50, RELAY] });
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(1250);
    expect(added.map((entry) => entry.endpoint.url)).toEqual([RELAY]);
    // Its own addresses kept their probe: the one that answers is taken, with a ticket of its own.
    await vi.advanceTimersByTimeAsync(250);
    expect(storeOf(a).client!.call.mock.calls).toEqual([['group.ticket', { coreId: 'b' }], ['group.ticket', { coreId: 'b', url: DIRECT }]]);
    expect(added.map((entry) => entry.endpoint.url)).toEqual([RELAY, DIRECT]);
    expect(links.states).toEqual({});
    expect(calledOff).toEqual([]);

    // With none of its own answering either, the attempt ends once their probe gives up, having spent the relay's ticket alone.
    const c = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { stub: none, workspace: other } = workspace([c]);
    none.add.mockResolvedValue(false);
    const quiet = racing({ direct: [4000, null], relay: [50, RELAY] });
    const failing = new GroupLinks(other, { reach: quiet.reach, secure: () => false, now: () => Date.now() });
    await failing.reconcile();
    await vi.advanceTimersByTimeAsync(3999);
    expect(failing.states).toEqual({ b: 'connecting' });
    await vi.advanceTimersByTimeAsync(1);
    expect(failing.states).toEqual({ b: 'unreachable' });
    expect(storeOf(c).client!.call).toHaveBeenCalledExactlyOnceWith('group.ticket', { coreId: 'b' });
    expect(none.add).toHaveBeenCalledTimes(1);
  }));

  it.each([
    ['the member', 'member grp b'],
    ['the address its own probe found', DIRECT]
  ])('asks no ticket for its own address once another window heard the group drop %s during the relayed hello', (_name, target) => race(async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { stub, workspace: ws, added } = workspace([a]);
    // While the carrier fails to reach the member, another window writes the group's drop.
    stub.add.mockImplementation(async (endpoint: Endpoint) => {
      added.push({ endpoint, label: 'B', quiet: true });
      if (endpoint.url === RELAY) localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [target]: { at: Date.now(), epoch: 1 } }));
      return endpoint.url !== RELAY;
    });
    const { reach } = racing({ direct: [1500, DIRECT], relay: [50, RELAY] });
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(1500);
    expect(storeOf(a).client!.call).toHaveBeenCalledExactlyOnceWith('group.ticket', { coreId: 'b' });
    expect(added.map((entry) => entry.endpoint.url)).toEqual([RELAY]);
    // Nor does a later attempt ask a member to carry it: the drop is of that admission, whatever address the carrier dials.
    await vi.advanceTimersByTimeAsync(60_000);
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(5000);
    expect(storeOf(a).client!.call).toHaveBeenCalledOnce();
    expect(added.map((entry) => entry.endpoint.url)).toEqual([RELAY]);
  }));

  it('is carried by no member while another window holds its admission dropped at its own address, and shows nothing, until the group admits it again', () => race(async () => {
    // That window held the machine at its own address alone, with no group saved beside it: the address is all it marked.
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1 } }));
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [DIRECT])]) });
    // A member was carrying it here: that link goes too.
    const carried = machine(RELAY, { group: group('b', members) }, { coreId: 'b' });
    const { stub, workspace: ws, added } = workspace([a, carried]);
    const { reach, started } = racing({ direct: [null, null], relay: [50, RELAY] });
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(5000);
    expect(stub.remove.mock.calls).toEqual([[RELAY, false]]);
    expect(started()).toEqual([]);
    expect(storeOf(a).client!.call).not.toHaveBeenCalled();
    expect(added).toEqual([]);
    expect(links.states).toEqual({});
    // Admitted again, the old mark holds nothing back: its own address, then the member that carries it.
    storeOf(a).group = group('a', [members[0]!, core('b', [DIRECT], 2)]);
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(1250);
    expect(started()).toEqual(['direct', 'relay']);
    expect(storeOf(a).client!.call).toHaveBeenCalledExactlyOnceWith('group.ticket', { coreId: 'b' });
    expect(added.map((entry) => entry.endpoint)).toEqual([{ url: RELAY, token: '', ticket: 'ticket-for-http://10.0.0.1:1', coreId: 'b', groupId: 'grp', epoch: 2 }]);
  }));

  it('shows nothing once a mark another window wrote at its own address leaves it no route while its probes run', () => race(async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [DIRECT])]) });
    const { workspace: ws, added } = workspace([a]);
    const { reach, started } = racing({ direct: [300, null], relay: [1500, null] });
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(100);
    expect(links.states).toEqual({ b: 'connecting' });
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1 } }));
    await links.reconcile();
    // Shown as nothing at once, not as connecting until its probes give up.
    expect(links.states).toEqual({});
    await vi.advanceTimersByTimeAsync(3000);
    // The probes under way ran out, spending nothing, and the machine is not shown as one out of reach.
    expect(started()).toEqual(['direct', 'relay']);
    expect(storeOf(a).client!.call).not.toHaveBeenCalled();
    expect(added).toEqual([]);
    expect(links.states).toEqual({});
  }));

  it.each([
    ['its own address answers at 1.5 s', 1500, null, 'http://100.64.0.2:1', 1500],
    ['the carrying member answers at 1.25 s', null, 50, RELAY, 1250]
  ])('with its real probes, closes every socket it no longer needs once %s, having sent nothing on any', (_name, directIn, relayIn, taken, at) => race(async () => {
    const sockets: { url: string; sent: number; closed: boolean }[] = [];
    vi.stubGlobal('WebSocket', class {
      onopen: (() => void) | null = null;
      onerror: (() => void) | null = null;
      onclose: (() => void) | null = null;
      readonly probe: { url: string; sent: number; closed: boolean };
      constructor(url: string) {
        this.probe = { url, sent: 0, closed: false };
        sockets.push(this.probe);
        const opensIn = url.includes('/group/relay/') ? relayIn : url.includes('100.64.0.2') ? directIn : null;
        if (opensIn !== null) setTimeout(() => { if (!this.probe.closed) this.onopen?.(); }, opensIn);
      }
      send(): void { this.probe.sent++; }
      close(): void { this.probe.closed = true; }
    });
    try {
      const a = machine('http://10.0.0.1:1', { group: group('a', members) });
      const { workspace: ws, added } = workspace([a]);
      const links = new GroupLinks(ws, { secure: () => false, now: () => Date.now() });
      await links.reconcile();
      await vi.advanceTimersByTimeAsync(at);
      expect(added.map((entry) => entry.endpoint.url)).toEqual([taken]);
      expect(sockets.some((socket) => socket.url.startsWith('ws://10.0.0.1:1/group/relay/b'))).toBe(true);
      // Taken well before the 4 s probe ends: the probes that lost, or ran behind the one taken, are closed now.
      expect(sockets.filter((socket) => !socket.closed || socket.sent > 0)).toEqual([]);
    } finally {
      vi.unstubAllGlobals();
    }
  }));

  it('keeps waiting on its own addresses when the carrying members fail, and is unreachable only once every route did', () => race(async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws, added } = workspace([a]);
    const plan = { direct: [3000, DIRECT] as Probe, relay: [100, null] as Probe };
    const { reach, started } = racing(plan);
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(1300);
    expect(started()).toEqual(['direct', 'relay']);
    expect(links.states).toEqual({ b: 'connecting' });
    expect(storeOf(a).client!.call).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1700);
    expect(added.map((entry) => entry.endpoint.url)).toEqual([DIRECT]);

    // Nothing answers at all: no ticket, and the member is unreachable once the last route gave up.
    const c = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: other, added: none } = workspace([c]);
    plan.direct = [4000, null];
    const quiet = new GroupLinks(other, { reach, secure: () => false, now: () => Date.now() });
    await quiet.reconcile();
    await vi.advanceTimersByTimeAsync(3999);
    expect(quiet.states).toEqual({ b: 'connecting' });
    await vi.advanceTimersByTimeAsync(1);
    expect(quiet.states).toEqual({ b: 'unreachable' });
    expect(storeOf(c).client!.call).not.toHaveBeenCalled();
    expect(none).toEqual([]);
  }));

  it('is tried through the carrying members at once when its own addresses fail before the head start', () => race(async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws, added } = workspace([a]);
    const { reach, started } = racing({ direct: [100, null], relay: [50, RELAY] });
    await new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(100);
    expect(started()).toEqual(['direct', 'relay']);
    await vi.advanceTimersByTimeAsync(50);
    expect(added.map((entry) => entry.endpoint.url)).toEqual([RELAY]);
  }));

  it('keeps a route a later admission opened, while a roster lagging behind it holds the older one dropped at its own address', async () => {
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1 } }));
    const own = [DIRECT, 'http://192.168.1.20:1'];
    // a has not heard of the return; c lists the admission the carried route was made for.
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', own, 1)]) });
    const c = machine('http://10.0.0.7:1', { group: group('c', [members[0]!, core('b', own, 2), core('c', ['http://10.0.0.7:1'])]) });
    const carried = { ...machine(RELAY, { group: group('b', members) }, { coreId: 'b' }), epoch: 2 };
    const { stub, workspace: ws } = workspace([a, c, carried]);
    await new GroupLinks(ws, { reach: async () => null, secure: () => false }).reconcile();
    await settle();
    expect(stub.remove).not.toHaveBeenCalled();
    expect(stub.machines).toContain(carried);
  });

  it('lets go of a key a member carried for an admission dropped at an address only that member lists, whichever roster comes first', async () => {
    // Another window held the machine at its name and heard the group drop this admission there.
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ 'http://b.tail:1': { at: Date.now(), epoch: 1 } }));
    const through = 'http://10.0.0.7:1/group/relay/b';
    // a comes first and lists the machine without that name; c, which carries it, with it. A member never dials a name, so both
    // agree on where it would carry the key, and a's roster names no address that was marked.
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', ['http://100.64.0.9:1'], 1)]) });
    const c = machine('http://10.0.0.7:1', { group: group('c', [members[0]!, core('b', ['http://b.tail:1', 'http://100.64.0.9:1'], 1), core('c', ['http://10.0.0.7:1'])]) });
    const carried = machine(through, { group: group('b', members) }, { coreId: 'b' });
    const { workspace: ws, removed } = workspace([a, c, carried]);
    await new GroupLinks(ws, { reach: async () => null, secure: () => false }).reconcile();
    await settle();
    expect(removed).toEqual([through]);
  });

  it('dials no member whose roster lists an admission already marked for that member', () => race(async () => {
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ 'member grp b': { at: Date.now(), epoch: 1 } }));
    // a has not caught up and lists the admission the group dropped; c lists the one let in since.
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [DIRECT], 1)]) });
    const c = machine('http://10.0.0.7:1', { group: group('c', [members[0]!, core('b', [DIRECT], 2), core('c', ['http://10.0.0.7:1'])]) });
    const { reach } = racing({ direct: [null, null], relay: [null, null] });
    await new GroupLinks(workspace([a, c]).workspace, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1300);
    expect(reach.mock.calls.flatMap(([addresses]) => addresses).filter((url) => url.includes('/group/relay/'))).toEqual(['http://10.0.0.7:1/group/relay/b']);
  }));

  it('carries on when the member whose roster it reads leaves the group while a key it carried is let go', async () => {
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1 } }));
    const pc = 'f'.repeat(64), through = groupRelayUrl('http://10.0.0.1:1', pc);
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core(pc, [DIRECT], 1)]) });
    const carried = machine(through, { group: group(pc, members) }, { coreId: pc });
    const { stub, workspace: ws, removed } = workspace([a, carried]);
    stub.remove.mockImplementation(async (id: string) => {
      removed.push(id);
      stub.machines = stub.machines.filter((entry) => entry.id !== id);
      storeOf(a).group = null;
    });
    await expect(new GroupLinks(ws, { reach: async () => null, secure: () => false }).reconcile()).resolves.toBeUndefined();
    expect(removed).toEqual([through]);
  });

  it('wakes no route through a member for an admission dropped at the member\'s own address', () => {
    // A real core id: a relay address names the machine by its 64-character fingerprint.
    const pc = 'f'.repeat(64), through = groupRelayUrl('http://10.0.0.1:1', pc);
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core(pc, [DIRECT], 1)]) });
    const carried = machine(through, { group: group(pc, members) }, { coreId: pc });
    const links = new GroupLinks(workspace([a, carried]).workspace, { reach: async () => null, secure: () => false });
    expect(links.mayWake(carried)).toBe(true);
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1 } }));
    expect(links.mayWake(carried)).toBe(false);
  });

  it('lets go of a key carried with no group saved, once its admission is marked at the member\'s own address', async () => {
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1 } }));
    const pc = 'f'.repeat(64), through = groupRelayUrl('http://10.0.0.1:1', pc);
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core(pc, [DIRECT], 1)]) });
    // Saved before entries kept their group: its carrier says which group it is of.
    const { groupId: _none, ...carried } = machine(through, { group: group(pc, members) }, { coreId: pc });
    const { workspace: ws, removed } = workspace([a, carried]);
    await new GroupLinks(ws, { reach: async () => null, secure: () => false }).reconcile();
    await settle();
    expect(removed).toEqual([through]);
  });

  it('takes no carried key for an admission marked at the member\'s own address once the carrier\'s roster is gone', () => race(async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [DIRECT], 1)]) });
    const { stub, workspace: ws } = workspace([a]);
    const taken: boolean[] = [];
    stub.add.mockImplementation(async (_endpoint: Endpoint, _label?: string, _quiet = false, accept?: (spent: boolean) => boolean) => {
      expect(accept?.(false)).toBe(true);
      // The hello goes; the carrier loses its roster, and another window marks the admission at the member's address.
      storeOf(a).connection = 'closed';
      storeOf(a).group = null;
      localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1 } }));
      taken.push(accept?.(true) ?? true);
      return taken.at(-1)!;
    });
    const { reach } = racing({ direct: [null, null], relay: [50, RELAY] });
    await new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1300);
    expect(taken).toEqual([false]);
  }));

  it('uses a carrier\'s ticket for the admission it lists, though another roster catches up to it meanwhile', () => race(async () => {
    const through = 'http://10.0.0.7:1/group/relay/b';
    // a comes first and lists admission 1; c, the only member that answers, lists 2.
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [DIRECT], 1)]) });
    const c = machine('http://10.0.0.7:1', { group: group('c', [members[0]!, core('b', [DIRECT], 2), core('c', ['http://10.0.0.7:1'])]) });
    const { workspace: ws, added } = workspace([a, c]);
    let deliver!: (answer: { ticket: string }) => void;
    storeOf(c).client!.call.mockImplementationOnce(() => new Promise((resolve) => { deliver = resolve; }));
    const { reach } = racing({ direct: [null, null], relay: [50, through] });
    await new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1250);
    storeOf(a).group = group('a', [members[0]!, core('b', [DIRECT], 2)]);
    deliver({ ticket: 'for-admission-2' });
    await vi.advanceTimersByTimeAsync(0);
    expect(added.map((entry) => [entry.endpoint.url, entry.endpoint.ticket, entry.endpoint.epoch])).toEqual([[through, 'for-admission-2', 2]]);
  }));

  it('takes its own address after a failed relay under the admission its issuer lists then', () => race(async () => {
    const through = 'http://10.0.0.7:1/group/relay/b';
    // a issues the tickets for b's own addresses; c carries it. Both list admission 1.
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [DIRECT], 1)]) });
    const c = machine('http://10.0.0.7:1', { group: group('c', [members[0]!, core('b', [DIRECT], 1), core('c', ['http://10.0.0.7:1'])]) });
    const { stub, workspace: ws, added } = workspace([a, c]);
    stub.add.mockImplementation(async (endpoint: Endpoint) => {
      added.push({ endpoint, label: undefined, quiet: true });
      return endpoint.url !== through;
    });
    const { reach } = racing({ direct: [1500, DIRECT], relay: [50, through] });
    await new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    // The relay won and failed its hello; a lists the second admission before b's own address answers.
    await vi.advanceTimersByTimeAsync(1300);
    storeOf(a).group = group('a', [members[0]!, core('b', [DIRECT], 2)]);
    await vi.advanceTimersByTimeAsync(300);
    expect(added.filter((entry) => entry.endpoint.url === DIRECT).map((entry) => entry.endpoint.epoch)).toEqual([2]);
  }));

  it('takes its own address that answers after a relay refused for a mark written during the race', () => race(async () => {
    const other = 'http://192.168.1.20:1';
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [DIRECT, other], 1)]) });
    const { workspace: ws, added } = workspace([a]);
    const { reach } = racing({ direct: [1500, DIRECT], relay: [50, RELAY] });
    await new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    // Another window hears the group drop this admission at the other address: the member that carries it lists that one.
    await vi.advanceTimersByTimeAsync(1220);
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [other]: { at: Date.now(), epoch: 1 } }));
    await vi.advanceTimersByTimeAsync(300);
    expect(added.map((entry) => entry.endpoint.url)).toEqual([DIRECT]);
  }));

  it('waits for its own address after a refused relay, though a member offline last listed the group without it', () => race(async () => {
    const other = 'http://192.168.1.20:1';
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [DIRECT, other], 1)]) });
    // c went offline before b joined: its last roster says nothing about b, and it answers for nothing now.
    const c = machine('http://10.0.0.7:1', { group: group('c', [members[0]!, core('c', ['http://10.0.0.7:1'])]) });
    storeOf(c).connection = 'closed';
    const { workspace: ws, added } = workspace([a, c]);
    const { reach } = racing({ direct: [1500, DIRECT], relay: [50, RELAY] });
    await new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1220);
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [other]: { at: Date.now(), epoch: 1 } }));
    await vi.advanceTimersByTimeAsync(300);
    expect(added.map((entry) => entry.endpoint.url)).toEqual([DIRECT]);
  }));

  it('dials a member of its new group though a route through a machine of the group it left is marked', () => race(async () => {
    // b was reached through a, then dropped there; it joined c's group since, at its first admission there.
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [RELAY]: { at: Date.now(), epoch: 1 } }));
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!], 'old') });
    const c = machine('http://10.0.0.7:1', { group: group('c', [core('c', ['http://10.0.0.7:1']), core('b', [DIRECT], 1)]) });
    const { reach } = racing({ direct: [null, null], relay: [null, null] });
    await new GroupLinks(workspace([a, c]).workspace, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1300);
    expect(reach.mock.calls.flatMap(([addresses]) => addresses).filter((url) => url.includes('/group/relay/'))).toEqual(['http://10.0.0.7:1/group/relay/b']);
  }));

  it('dials a member of its new group though a machine of the group it left, still listing it, holds a marked route to it', () => race(async () => {
    // b left the old group: z heard it, a still lists it, and another window marked the route through a. b joined c's group since.
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [RELAY]: { at: Date.now(), epoch: 1 } }));
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [DIRECT], 1)], 'old') });
    const z = machine('http://10.0.0.9:1', { group: group('z', [core('z', ['http://10.0.0.9:1'])], 'old') });
    const c = machine('http://10.0.0.7:1', { group: group('c', [core('c', ['http://10.0.0.7:1']), core('b', [DIRECT], 1)]) });
    const { reach } = racing({ direct: [null, null], relay: [null, null] });
    await new GroupLinks(workspace([a, z, c]).workspace, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1300);
    expect(reach.mock.calls.flatMap(([addresses]) => addresses).filter((url) => url.includes('/group/relay/'))).toEqual(['http://10.0.0.7:1/group/relay/b']);
  }));

  it('asks a member of the group that still answers for the ticket of its own address once the relay failed', () => race(async () => {
    const through = 'http://10.0.0.7:1/group/relay/b';
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const c = machine('http://10.0.0.7:1', { group: group('c', [...members, core('c', ['http://10.0.0.7:1'])]) });
    const { stub, workspace: ws } = workspace([a, c]);
    let fail!: (ok: boolean) => void;
    stub.add.mockImplementation((endpoint: Endpoint) => (endpoint.url === through ? new Promise<boolean>((resolve) => { fail = resolve; }) : Promise.resolve(true)));
    const { reach } = racing({ direct: [1500, DIRECT], relay: [50, through] });
    await new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    // c carries the probe and its hello waits; b's own address answers, then a, which vouched for b, goes away.
    await vi.advanceTimersByTimeAsync(1520);
    storeOf(a).connection = 'closed';
    storeOf(a).client = null;
    fail(false);
    await vi.advanceTimersByTimeAsync(0);
    expect(storeOf(c).client!.call).toHaveBeenCalledWith('group.ticket', { coreId: 'b', url: DIRECT });
  }));

  it('dials a member through another machine of its group though a machine that moved there with it holds a marked route to it', () => race(async () => {
    // b was dropped from the old group while reached through a; a and b joined c's group since, at b's first admission there.
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [RELAY]: { at: Date.now(), epoch: 1 } }));
    const a = machine('http://10.0.0.1:1', { group: group('a', [core('a', ['http://10.0.0.1:1']), core('b', [DIRECT], 1)]) });
    const c = machine('http://10.0.0.7:1', { group: group('c', [core('a', ['http://10.0.0.1:1']), core('c', ['http://10.0.0.7:1']), core('b', [DIRECT], 1)]) });
    const { reach } = racing({ direct: [null, null], relay: [null, null] });
    await new GroupLinks(workspace([a, c]).workspace, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1300);
    expect(reach.mock.calls.flatMap(([addresses]) => addresses)).toContain('http://10.0.0.7:1/group/relay/b');
  }));

  it('dials a member of its new group through its relays though the group it left marked its own address', () => race(async () => {
    // b, reached at its own address, was dropped from the old group; it joined c's group since, at the same address and its first admission there.
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1, group: 'old' }, 'member old b': { at: Date.now(), epoch: 1 } }));
    const c = machine('http://10.0.0.7:1', { group: group('c', [core('c', ['http://10.0.0.7:1']), core('b', [DIRECT], 1)]) });
    const { reach } = racing({ direct: [null, null], relay: [null, null] });
    await new GroupLinks(workspace([c]).workspace, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1300);
    expect(reach.mock.calls.flatMap(([addresses]) => addresses)).toContain('http://10.0.0.7:1/group/relay/b');
  }));

  it('at start, keeps the key of a member reached through a member of its new group though the group it left marked its own address', async () => {
    const pc = 'f'.repeat(64);
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1, group: 'old' }, [`member old ${pc}`]: { at: Date.now(), epoch: 1 } }));
    const anchor: Endpoint = { url: 'http://10.0.0.1:1', token: 'a-key' };
    const relayed = { url: groupRelayUrl(anchor.url, pc), label: 'PC', token: 'key', paired: true, coreId: pc, groupId: 'grp', epoch: 1 };
    const { workspace: ws } = workspace([machine('http://10.0.0.1:1', {})]);
    const links = new GroupLinks(ws, { secure: () => false, ask: async () => group('a', [members[0]!, core(pc, [DIRECT], 1)]) });
    expect(await links.vet([relayed], [anchor])).toEqual([relayed]);
  });

  it('dials a member its group let in again through its relays though the group it left marked its own address at a later admission', () => race(async () => {
    // b was dropped from the old group at its third admission there, reached at its own address; its new group dropped its first and let in its second.
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 3, group: 'old' }, 'member old b': { at: Date.now(), epoch: 3 }, 'member grp b': { at: Date.now(), epoch: 1 } }));
    const c = machine('http://10.0.0.7:1', { group: group('c', [core('c', ['http://10.0.0.7:1']), core('b', [DIRECT], 2)]) });
    const { reach } = racing({ direct: [null, null], relay: [null, null] });
    await new GroupLinks(workspace([c]).workspace, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1300);
    expect(reach.mock.calls.flatMap(([addresses]) => addresses)).toContain('http://10.0.0.7:1/group/relay/b');
  }));

  it('takes the own address of a member its new group lists there though the group it left marked it', () => race(async () => {
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 3, group: 'old' }, 'member old b': { at: Date.now(), epoch: 3 } }));
    const c = machine('http://10.0.0.7:1', { group: group('c', [core('c', ['http://10.0.0.7:1']), core('b', [DIRECT], 1)]) });
    const { workspace: ws, added } = workspace([c]);
    const { reach } = racing({ direct: [50, DIRECT], relay: [null, null] });
    await new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(100);
    expect(added.map((entry) => entry.endpoint.url)).toEqual([DIRECT]);
  }));

  it('falls back on its own address the group it left marked once a relay of its new group failed', () => race(async () => {
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 3, group: 'old' }, 'member old b': { at: Date.now(), epoch: 3 } }));
    const through = 'http://10.0.0.7:1/group/relay/b';
    const c = machine('http://10.0.0.7:1', { group: group('c', [core('c', ['http://10.0.0.7:1']), core('b', [DIRECT], 1)]) });
    const { stub, workspace: ws } = workspace([c]);
    let fail!: (ok: boolean) => void;
    stub.add.mockImplementation((endpoint: Endpoint) => (endpoint.url === through ? new Promise<boolean>((resolve) => { fail = resolve; }) : Promise.resolve(true)));
    const { reach } = racing({ direct: [1500, DIRECT], relay: [50, through] });
    await new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1520);
    fail(false);
    await vi.advanceTimersByTimeAsync(0);
    expect(storeOf(c).client!.call).toHaveBeenCalledWith('group.ticket', { coreId: 'b', url: DIRECT });
  }));

  it('asks the ticket of its own address of another member once the one that vouched left the group, still connected', () => race(async () => {
    const through = 'http://10.0.0.7:1/group/relay/b';
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const c = machine('http://10.0.0.7:1', { group: group('c', [...members, core('c', ['http://10.0.0.7:1'])]) });
    const { stub, workspace: ws } = workspace([a, c]);
    let fail!: (ok: boolean) => void;
    stub.add.mockImplementation((endpoint: Endpoint) => (endpoint.url === through ? new Promise<boolean>((resolve) => { fail = resolve; }) : Promise.resolve(true)));
    const { reach } = racing({ direct: [1500, DIRECT], relay: [50, through] });
    await new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1520);
    storeOf(a).group = null;
    fail(false);
    await vi.advanceTimersByTimeAsync(0);
    expect(storeOf(c).client!.call).toHaveBeenCalledWith('group.ticket', { coreId: 'b', url: DIRECT });
  }));

  it('closes its other own addresses once one answered behind a relay that failed', () => race(async () => {
    const sockets: { url: string; closed: boolean }[] = [];
    vi.stubGlobal('WebSocket', class {
      onopen: (() => void) | null = null;
      onerror: (() => void) | null = null;
      onclose: (() => void) | null = null;
      readonly probe: { url: string; closed: boolean };
      constructor(url: string) {
        this.probe = { url, closed: false };
        sockets.push(this.probe);
        const after = url.includes('/group/relay/') ? 50 : url.includes('100.64.0.2') ? 1500 : null;
        if (after !== null) setTimeout(() => { if (!this.probe.closed) this.onopen?.(); }, after);
      }
      send(): void {}
      close(): void { this.probe.closed = true; }
    });
    try {
      const a = machine('http://10.0.0.1:1', { group: group('a', members) });
      const { stub, workspace: ws } = workspace([a]);
      // The relay fails its hello; the ticket for b's own address never comes back.
      stub.add.mockResolvedValue(false);
      // Through a member, the ticket is asked with no address: the member chooses where it reaches the machine.
      storeOf(a).client!.call.mockImplementation(async (_method: string, params: { url?: string }) => (params.url === undefined ? { ticket: 't' } : new Promise(() => {})));
      await new GroupLinks(ws, { secure: () => false, now: () => Date.now() }).reconcile();
      await vi.advanceTimersByTimeAsync(1600);
      expect(stub.add.mock.calls.map(([endpoint]) => endpoint.url)).toContain(RELAY);
      expect(storeOf(a).client!.call).toHaveBeenCalledWith('group.ticket', { coreId: 'b', url: DIRECT });
      expect(sockets.filter((socket) => !socket.closed)).toEqual([]);
    } finally {
      vi.unstubAllGlobals();
    }
  }));

  it('starts no probe through a member once the last watcher stopped during the head start', () => race(async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { reach, started } = racing({ direct: [null, null], relay: [50, RELAY] });
    const links = new GroupLinks(workspace([a]).workspace, { reach, secure: () => false, now: () => Date.now() });
    const stop = links.start();
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(500);
    stop();
    await vi.advanceTimersByTimeAsync(2000);
    expect(started()).toEqual(['direct']);
  }));

  it('closes its other probes once one of its own addresses answered, while the ticket is asked for', () => race(async () => {
    const sockets: { url: string; closed: boolean }[] = [];
    vi.stubGlobal('WebSocket', class {
      onopen: (() => void) | null = null;
      onerror: (() => void) | null = null;
      onclose: (() => void) | null = null;
      readonly probe: { url: string; closed: boolean };
      constructor(url: string) {
        this.probe = { url, closed: false };
        sockets.push(this.probe);
        if (url.includes('100.64.0.2')) setTimeout(() => { if (!this.probe.closed) this.onopen?.(); }, 50);
      }
      send(): void {}
      close(): void { this.probe.closed = true; }
    });
    try {
      const a = machine('http://10.0.0.1:1', { group: group('a', members) });
      storeOf(a).client!.call.mockImplementation(() => new Promise(() => {}));
      const links = new GroupLinks(workspace([a]).workspace, { secure: () => false, now: () => Date.now() });
      await links.reconcile();
      await vi.advanceTimersByTimeAsync(100);
      expect(storeOf(a).client!.call).toHaveBeenCalledWith('group.ticket', { coreId: 'b', url: DIRECT });
      expect(sockets.length).toBeGreaterThan(1);
      expect(sockets.filter((socket) => !socket.closed)).toEqual([]);
    } finally {
      vi.unstubAllGlobals();
    }
  }));

  it('asks no ticket of a member whose roster still lists the admission dropped at its own address, whichever roster comes first', () => race(async () => {
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1 } }));
    // c lists the machine's return; a, the one that carries the race here, has not heard of it.
    const c = machine('http://10.0.0.7:1', { group: group('c', [members[0]!, core('b', [DIRECT], 2), core('c', ['http://10.0.0.7:1'])]) });
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [DIRECT], 1)]) });
    const { workspace: ws, added } = workspace([c, a]);
    const { reach } = racing({ direct: [null, null], relay: [50, RELAY] });
    await new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(5000);
    expect(reach.mock.calls.map(([addresses]) => addresses)).toEqual([[DIRECT], ['http://10.0.0.7:1/group/relay/b']]);
    expect(storeOf(a).client!.call).not.toHaveBeenCalled();
    expect(added).toEqual([]);
  }));

  it('keeps with a carried key the admission its carrier lists, and sends no ticket asked under one that changed before it came', () => race(async () => {
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1 } }));
    const through = 'http://10.0.0.7:1/group/relay/b';
    // a lists the admission dropped and comes first; c, the only member that answers, lists the return.
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [DIRECT], 1)]) });
    const c = machine('http://10.0.0.7:1', { group: group('c', [members[0]!, core('b', [DIRECT], 2), core('c', ['http://10.0.0.7:1'])]) });
    const { workspace: ws, added } = workspace([a, c]);
    const fresh = racing({ direct: [null, null], relay: [50, through] });
    await new GroupLinks(ws, { reach: fresh.reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1250);
    expect(added.map((entry) => [entry.endpoint.url, entry.endpoint.epoch])).toEqual([[through, 2]]);

    // Asked under admission 1, that admission is dropped and the carrier lists 2 before the ticket comes back: it is not sent.
    localStorage.clear();
    const d = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, core('b', [DIRECT], 1)]) });
    const { workspace: other, added: none } = workspace([d]);
    let deliver!: (answer: { ticket: string }) => void;
    storeOf(d).client!.call.mockImplementationOnce(() => new Promise((resolve) => { deliver = resolve; }));
    const pending = racing({ direct: [null, null], relay: [50, RELAY] });
    await new GroupLinks(other, { reach: pending.reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(1250);
    expect(storeOf(d).client!.call).toHaveBeenCalledExactlyOnceWith('group.ticket', { coreId: 'b' });
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1 } }));
    storeOf(d).group = group('a', [members[0]!, core('b', [DIRECT], 2)]);
    deliver({ ticket: 'for-admission-1' });
    await vi.advanceTimersByTimeAsync(0);
    expect(none).toEqual([]);
  }));

  it('at start, forgets a key a member carried for an admission dropped at one of its own addresses', async () => {
    localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify({ [DIRECT]: { at: Date.now(), epoch: 1 } }));
    // A real core id: a relay address names the machine by its 64-character fingerprint.
    const pc = 'f'.repeat(64);
    const anchor: Endpoint = { url: 'http://10.0.0.1:1', token: 'a-key' };
    const { workspace: ws } = workspace([machine('http://10.0.0.1:1', {})]);
    const entry = (epoch: number) => ({ url: groupRelayUrl(anchor.url, pc), label: 'PC', token: 'key', paired: true, coreId: pc, groupId: 'grp', epoch });
    const links = new GroupLinks(ws, { secure: () => false, ask: async () => group('a', [members[0]!, core(pc, [DIRECT], 2)]) });
    expect(await links.vet([entry(1)], [anchor])).toEqual([]);
    // A key saved with no admission, the core a window opens on as older versions kept it, is held back by any mark.
    const { epoch: _unknown, ...bare } = entry(1);
    expect(await links.vet([bare], [anchor])).toEqual([]);
    // One the later admission let in stands.
    expect(await links.vet([entry(2)], [anchor])).toEqual([entry(2)]);
    // Another window saved that later key at the same route meanwhile: letting go of the older one leaves it.
    rememberSession({ url: entry(2).url, token: '', ticket: 't', coreId: pc, groupId: 'grp', epoch: 2 }, 'key-2');
    expect(await links.vet([entry(1)], [anchor])).toEqual([]);
    expect(readEnvironments().find((saved) => saved.url === entry(2).url)).toMatchObject({ token: 'key-2', epoch: 2 });
  });

  it('spends the device key only on the route that won', () => race(async () => {
    const [selfA, selfB] = ['a'.repeat(64), 'b'.repeat(64)];
    const anchor = 'http://10.0.0.1:1';
    const relayed = groupRelayUrl(anchor, selfB);
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([{ url: anchor, label: 'A', token: '', paired: true, signs: selfA }]));
    const a = machine(anchor, { group: group(selfA, [core(selfA, [anchor]), core(selfB, [DIRECT])]) });
    const { workspace: ws, added } = workspace([a]);
    const { reach } = racing({ direct: [null, null], relay: [50, relayed] });
    await new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() }).reconcile();
    await vi.advanceTimersByTimeAsync(5000);
    expect(added.map((entry) => entry.endpoint)).toEqual([{ url: relayed, token: '', signs: selfB }]);
    expect(storeOf(a).client!.call).not.toHaveBeenCalled();
  }));

  it('spends nothing on a route that won once a hand-paired machine stopped listing the member during the race', () => race(async () => {
    // Two hand-paired machines list b and either may carry it; one removes it while its own addresses hang.
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const c = machine('http://10.0.0.7:1', { group: group('c', [...members, core('c', ['http://10.0.0.7:1'])]) });
    const { workspace: ws, added } = workspace([a, c]);
    const { reach, started, calledOff } = racing({ direct: [null, null], relay: [50, RELAY] });
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await links.reconcile();
    await vi.advanceTimersByTimeAsync(1220);
    expect(started()).toEqual(['direct', 'relay']);
    storeOf(c).group = group('c', [members[0]!, core('c', ['http://10.0.0.7:1'])]);
    await vi.advanceTimersByTimeAsync(30);
    expect(calledOff).toEqual(['direct']);
    expect(storeOf(a).client!.call).not.toHaveBeenCalled();
    expect(storeOf(c).client!.call).not.toHaveBeenCalled();
    expect(added).toEqual([]);
    // Gone from the group: nothing is shown for it, and nothing is tried again.
    await vi.advanceTimersByTimeAsync(60_000);
    await links.reconcile();
    expect(links.states).toEqual({});
    expect(started()).toEqual(['direct', 'relay']);
  }));
});

describe('a machine the device key opens', () => {
  it('is known as its member before it answers, so the group does not reach it a second time through another', () => {
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([{ url: 'http://a.test', label: 'A', token: '', paired: true, signs: 'a'.repeat(64) }]));
    const asleep = { id: 'http://a.test', label: 'A', store: { group: null } } as unknown as Machine;
    expect(GroupLinks.coreOf(asleep)).toBe('a'.repeat(64));
    localStorage.clear();
  });

  it('leaves once it said it is in no group and the device\'s group stopped listing it, even if it said so first', async () => {
    const [selfA, selfB, selfC] = ['a'.repeat(64), 'b'.repeat(64), 'c'.repeat(64)];
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([
      { url: 'http://a.test', label: 'A', token: '', paired: true, signs: selfA },
      { url: 'http://b.test', label: 'B', token: '', paired: true, signs: selfB },
      { url: 'http://c.test', label: 'C', token: '', paired: true, signs: selfC }
    ]));
    const both = [core(selfA, ['http://a.test']), core(selfB, ['http://b.test'])];
    const a = machine('http://a.test', { group: group(selfA, both) });
    const b = machine('http://b.test', { group: group(selfB, both) });
    // A machine of another group, not reached yet since the page opened: it has said nothing.
    const c = machine('http://c.test', { connection: 'connecting', groupKnown: false });
    const { workspace: ws, removed } = workspace([a, b, c]);
    const links = new GroupLinks(ws, { reach: vi.fn(async () => null), secure: () => false });
    // Removed, B says it is in no group before A's roster says it left; then it closes the socket, and its
    // hellos are told to come back, as it has no roster to find the device in.
    Object.assign(storeOf(b), { group: null, ungrouped: true });
    await links.reconcile();
    expect(removed).toEqual([]);
    Object.assign(storeOf(b), { connection: 'connecting', groupKnown: false });
    await links.reconcile();
    storeOf(a).group = group(selfA, [both[0]!]);
    await links.reconcile();
    expect(removed).toEqual(['http://b.test']);
    localStorage.clear();
  });
});

/**
 * The rows of the rule in docs/internals/groups.md, and of PR #672: what a removed machine
 * the device key opens says of itself decides, and only for itself.
 */
describe('a removed machine the device key opens', () => {
  const ids = { a: 'a'.repeat(64), b: 'b'.repeat(64), c: 'c'.repeat(64), d: 'd'.repeat(64) };
  type Name = keyof typeof ids;
  const url = (name: Name) => `http://${name}.test`;
  /** What `self` answers to `group.get`: group `id`, listing `names` (at `epochs`, 1 by default). */
  const says = (self: Name, names: Name[], id = 'grp', epochs: Partial<Record<Name, number>> = {}): Partial<FakeStore> =>
    ({ group: group(ids[self], names.map((name) => core(ids[name], [url(name)], epochs[name] ?? 1)), id) });
  /** Not heard since the page opened: offline, or its `group.get` not answered yet. */
  const silent: Partial<FakeStore> = { connection: 'connecting', groupKnown: false };
  /** It refused this device's hello saying it is in no group: removed, and told so. */
  const out: Partial<FakeStore> = { connection: 'connecting', groupKnown: false, ungrouped: true };

  /** Reconciles twice with these machines, the device key opening each but those in `unsigned`, and gives what left. */
  async function left(machines: Partial<Record<Name, Partial<FakeStore>>>, extra: { unsigned?: Name[]; brought?: Machine[] } = {}): Promise<string[]> {
    const names = Object.keys(machines) as Name[];
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify(names.map((name) => (extra.unsigned?.includes(name)
      ? { url: url(name), label: name, token: `key-${name}`, paired: true }
      : { url: url(name), label: name, token: '', paired: true, signs: ids[name] }))));
    const { workspace: ws, removed } = workspace([...names.map((name) => machine(url(name), machines[name]!)), ...(extra.brought ?? [])]);
    const links = new GroupLinks(ws, { reach: vi.fn(async () => null), secure: () => false });
    await links.reconcile();
    await links.reconcile();
    return removed.filter((id) => !extra.brought?.some((entry) => entry.id === id)).sort();
  }

  it('1. #672: reloaded, it refuses the hello in no group and its group no longer lists it: it leaves', async () => {
    expect(await left({ a: says('a', ['a']), b: out })).toEqual([url('b')]);
  });

  it('2. it refuses the hello in no group while a roster still lists it (Sol delta): it stays until that one hears', async () => {
    expect(await left({ a: says('a', ['a', 'c']), b: out, c: says('c', ['a', 'b', 'c']) })).toEqual([]);
  });

  it('3. it refuses the device key (Sol r1) and no roster lists it: it leaves', async () => {
    expect(await left({ a: says('a', ['a', 'c'], 'other'), b: { connection: 'closed', groupKnown: false, pairingRequired: true } as Partial<FakeStore>, c: says('c', ['a', 'c'], 'other') })).toEqual([url('b')]);
  });

  it.each([
    ['4. moved to another group that lists it (Sol r1)', { a: says('a', ['a']), b: silent, c: says('c', ['b', 'c'], 'other') }],
    ['5. one roster never heard of its admission, another lists it (Sol r3)', { a: says('a', ['a', 'c']), b: silent, c: says('c', ['a', 'b', 'c']) }],
    ['5b. the same with a readmission at 2 (Sol r3)', { a: says('a', ['a', 'c']), b: silent, c: says('c', ['a', 'b', 'c'], 'grp', { b: 2 }) }],
    ['6. removed while it was off, and not heard since (Sol r1)', { a: says('a', ['a']), b: silent }]
  ] as const)('%s: silent, it stays', async (_name, machines) => {
    expect(await left(machines)).toEqual([]);
  });

  it('7. only a machine paired by hand with a token omits it (Sol r1): it stays', async () => {
    expect(await left({ a: says('a', ['a']), b: says('b', ['a', 'b']) }, { unsigned: ['a'] })).toEqual([]);
  });

  it('8. removed at 1, it answers its group with an admission 2 of its own (Sol r4): its group omits it, it leaves', async () => {
    expect(await left({ a: says('a', ['a']), b: says('b', ['a', 'b'], 'grp', { b: 2 }) })).toEqual([url('b')]);
  });

  it('9. a machine the group brought lists it at 2 (Sol r4): it vouches for nothing, it leaves', async () => {
    const brought = machine(url('d'), says('d', ['a', 'b', 'd'], 'grp', { b: 2 }), { coreId: ids.d });
    expect(await left({ a: says('a', ['a']), b: says('b', ['a', 'b']) }, { brought: [brought] })).toEqual([url('b')]);
  });

  it.each([
    ['10. two removed machines list each other (Sol r5)', {}],
    ['11. a chain of readmissions they made up, 2 and 3 (Sol r5)', { b: 3, c: 2 }]
  ] as const)('%s: both leave', async (_name, epochs) => {
    expect(await left({ a: says('a', ['a']), b: says('b', ['a', 'b', 'c'], 'grp', epochs), c: says('c', ['a', 'b', 'c'], 'grp', epochs) })).toEqual([url('b'), url('c')]);
  });

  it('12. removed, it answers a roster without the machine that removed it (Sol r5): it leaves', async () => {
    expect(await left({ a: says('a', ['a']), b: says('b', ['b']) })).toContain(url('b'));
  });
});

/**
 * What a client saved never hides a member the group lists: the phone that lost sight of a machine after it
 * left, came back and moved, with nothing of it reaching that machine any more, not even a probe.
 */
describe('a member the group lists, saved at a dead end', () => {
  const ids = { page: 'a'.repeat(64), desk: 'b'.repeat(64), member: 'f'.repeat(64), away: 'e'.repeat(64), ghost: '1'.repeat(64) };
  const PAGE = 'https://home.test:18443';
  const DESK = 'https://desk.test';
  const MEMBER = 'https://member.test:11443';
  /** A route through a machine that no longer stands between this client and the member. */
  const stale = groupRelayUrl('http://10.0.0.7:7337', ids.member);
  const memberMark = `member grp ${ids.member}`;
  const hoursAgo = () => Date.now() - 3 * 3_600_000;

  const roster = (epoch = 2): GroupCore[] => [core(ids.page, [PAGE]), core(ids.member, [MEMBER, 'http://100.64.0.9:7337'], epoch)];
  const page = (cores = roster()) => machine(PAGE, { group: group(ids.page, cores) });
  const silent: Partial<FakeStore> = { connection: 'connecting', groupKnown: false };
  const keep = (...entries: object[]) => localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify(entries));
  const byHand = (url: string) => ({ url, label: url, token: `key-${url}`, paired: true });
  const signed = (url: string, signs: string) => ({ url, label: url, token: '', paired: true, signs });
  const marks = (entries: Record<string, { at: number; epoch: number }>) => localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify(entries));
  const firstAddress = async (addresses: string[]) => addresses[0] ?? null;
  const signedIn = { url: MEMBER, token: '', signs: ids.member };
  const ticketed = { url: MEMBER, token: '', ticket: `ticket-for-${PAGE}`, coreId: ids.member, groupId: 'grp', epoch: 2 };

  it.each([
    ['closed at a route through a machine long gone', 'closed', stale],
    ['retrying that route', 'connecting', stale],
    ['retrying an address this page may not open, which sends nothing at all', 'connecting', 'http://100.64.0.9:7337']
  ] as const)('%s, a machine the device key opens is looked for where the roster says, and the old way goes only once that answers', async (_name, connection, route) => {
    keep(byHand(PAGE), signed(route, ids.member));
    const saved = machine(route, { connection, groupKnown: false });
    const { workspace: ws, added, removed, stub } = workspace([page(), saved]);
    let now = 1_000_000;
    let answers = false;
    const reach = vi.fn(async (addresses: string[]) => (answers ? addresses[0]! : null));
    const links = new GroupLinks(ws, { reach, secure: () => true, now: () => now });
    await links.reconcile();
    await settle();
    // Tried, and said so: no machine left on Connecting with no attempt behind it.
    expect(reach).toHaveBeenCalledWith([MEMBER], expect.any(AbortSignal));
    expect(links.states).toEqual({ [ids.member]: 'unreachable' });
    expect(removed).toEqual([]);
    answers = true;
    now += 1_000;
    expect(links.reconnectProbing(saved.store)).toBe(true);
    await settle();
    expect(added.map((entry) => entry.endpoint)).toEqual([signedIn]);
    expect(removed).toEqual([route]);
    expect(stub.resumeMachines).not.toHaveBeenCalled();
    expect(links.states).toEqual({});
  });

  it('closed at an address the roster still gives, it is opened again there, and stays', async () => {
    keep(byHand(PAGE), signed(MEMBER, ids.member));
    const { workspace: ws, added, removed } = workspace([page(), machine(MEMBER, { connection: 'closed', groupKnown: false })]);
    await new GroupLinks(ws, { reach: firstAddress, secure: () => true }).reconcile();
    await settle();
    expect(added.map((entry) => entry.endpoint)).toEqual([signedIn]);
    expect(removed).toEqual([]);
  });

  it('its key opening nothing at the new address, the machine that vouches asks for a ticket', async () => {
    keep(byHand(PAGE), signed(stale, ids.member));
    const { workspace: ws, added, removed, stub } = workspace([page(), machine(stale, silent)]);
    stub.add.mockImplementationOnce(async () => false);
    await new GroupLinks(ws, { reach: firstAddress, secure: () => true }).reconcile();
    await settle();
    expect(added.map((entry) => entry.endpoint)).toEqual([ticketed]);
    expect(removed).toEqual([stale]);
  });

  it.each(['its roster drops the member', 'another window drops it'] as const)('its key opening nothing while %s, the machine that vouches asks for no ticket', async (change) => {
    keep(byHand(PAGE), signed(stale, ids.member));
    const vouching = page();
    const { workspace: ws, added, stub } = workspace([vouching, machine(stale, silent)]);
    stub.add.mockImplementationOnce(async () => {
      if (change === 'its roster drops the member') storeOf(vouching).group = group(ids.page, [core(ids.page, [PAGE])]);
      else removeBrought(MEMBER, { coreId: ids.member, groupId: 'grp' }, 2);
      return false;
    });
    await new GroupLinks(ws, { reach: firstAddress, secure: () => true }).reconcile();
    await settle();
    expect(storeOf(vouching).client!.call).not.toHaveBeenCalledWith('group.ticket', expect.anything());
    expect(added).toEqual([]);
  });

  it.each([
    ['listed after', () => [page(), machine(MEMBER, {}), machine(stale, silent)]],
    ['listed before', () => [page(), machine(stale, silent), machine(MEMBER, {})]]
  ])('reached already with such an entry %s, that entry goes and nothing is tried', async (_name, machines) => {
    keep(byHand(PAGE), signed(stale, ids.member), signed(MEMBER, ids.member));
    const { workspace: ws, added, removed } = workspace(machines());
    const reach = vi.fn(firstAddress);
    await new GroupLinks(ws, { reach, secure: () => true }).reconcile();
    await settle();
    expect(reach).not.toHaveBeenCalled();
    expect([added, removed]).toEqual([[], [stale]]);
  });

  it.each([
    ['answering at a route no roster gives', () => [page(), machine(stale, { group: group(ids.member, roster()) })]],
    ['retrying by itself at an address the roster gives', () => [page(), machine(MEMBER, silent)]],
    ['the machine the window opened on', () => [machine(stale, silent), page()]]
  ])('%s, it is left alone', async (_name, machines) => {
    keep(byHand(PAGE), signed(stale, ids.member), signed(MEMBER, ids.member));
    const { workspace: ws, added, removed, stub } = workspace(machines());
    const reach = vi.fn(firstAddress);
    await new GroupLinks(ws, { reach, secure: () => true }).reconcile();
    await settle();
    expect(reach).not.toHaveBeenCalled();
    expect([added, removed, stub.dropPrimary.mock.calls]).toEqual([[], [], []]);
  });

  it.each([
    ['the highest admission, an entry saved without one having written it', Number.MAX_SAFE_INTEGER],
    ['the admission it is listed at, a roster lagging behind its return having dropped it', 2]
  ])('a mark of hours ago at %s ends once every machine speaking for the group lists it', async (_name, epoch) => {
    keep(byHand(PAGE));
    marks({ [memberMark]: { at: hoursAgo(), epoch }, [MEMBER]: { at: hoursAgo(), epoch } });
    const { workspace: ws, added } = workspace([page()]);
    await new GroupLinks(ws, { reach: firstAddress, secure: () => true }).reconcile();
    await settle();
    expect(added.map((entry) => entry.endpoint)).toEqual([ticketed]);
    expect([isMemberDropped('grp', ids.member, 2), isDropped(MEMBER, 2)]).toEqual([false, false]);
  });

  it('that mark stays while one of them no longer lists it', async () => {
    keep(byHand(PAGE), byHand(DESK));
    marks({ [memberMark]: { at: hoursAgo(), epoch: Number.MAX_SAFE_INTEGER } });
    const desk = machine(DESK, { group: group(ids.desk, [core(ids.page, [PAGE]), core(ids.desk, [DESK])]) });
    const { workspace: ws, added } = workspace([page(), desk]);
    const reach = vi.fn(firstAddress);
    await new GroupLinks(ws, { reach, secure: () => true }).reconcile();
    await settle();
    expect(reach).not.toHaveBeenCalled();
    expect(added).toEqual([]);
    expect(isMemberDropped('grp', ids.member, 2)).toBe(true);
  });

  it('a window that hears such a mark go does not put it back, or two windows would rewrite it without end', () => {
    marks({ [memberMark]: { at: hoursAgo(), epoch: 1 } });
    keepDropped();
    marks({});
    keepDropped();
    expect(isMemberDropped('grp', ids.member, 1)).toBe(false);
  });

  it('a route through a machine whose roster no longer lists the one at the end goes, unmarked, and the others are still looked for', async () => {
    const ghost = groupRelayUrl(PAGE, ids.ghost);
    keep(byHand(PAGE), signed(ghost, ids.ghost));
    const { workspace: ws, added, removed } = workspace([page(), machine(ghost, silent)]);
    await new GroupLinks(ws, { reach: firstAddress, secure: () => true }).reconcile();
    await settle();
    expect(removed).toEqual([ghost]);
    expect(added.map((entry) => entry.endpoint)).toEqual([ticketed]);
    expect(localStorage.getItem(DROPPED_STORAGE_KEY)).toBeNull();
  });

  it('a route through a machine not in this window goes when nothing opens the way there, and waits when a key does', async () => {
    const carried = groupRelayUrl(DESK, ids.ghost);
    const links = async (...entries: object[]) => {
      keep(byHand(PAGE), signed(carried, ids.ghost), ...entries);
      const { workspace: ws, removed } = workspace([page([core(ids.page, [PAGE])]), machine(carried, silent)]);
      await new GroupLinks(ws, { reach: firstAddress, secure: () => true }).reconcile();
      return removed;
    };
    expect(await links()).toEqual([carried]);
    expect(await links(byHand(DESK))).toEqual([]);
  });

  it('a machine reached through a member is asked what its group lists with the key that opens the way on that member', async () => {
    keep(byHand(PAGE));
    const hellos: { relay?: unknown }[] = [];
    const socket = () => {
      const opened = new AnchorSocket(group(ids.member, roster()), 0, 0);
      const send = opened.send.bind(opened);
      opened.send = (data) => {
        const frame = JSON.parse(data) as { method: string; params: { relay?: unknown } };
        if (frame.method === 'hello') hellos.push(frame.params);
        send(data);
      };
      return opened;
    };
    const links = new GroupLinks(workspace([page()]).workspace, { socket, patience: 1000, secure: () => true });
    // Refused by that member without it: the machine behind it would never have had its say.
    const kept = await links.vet([{ url: 'http://10.0.0.9:1', label: 'gone', token: 'k', paired: true, coreId: ids.away, groupId: 'grp' }], [{ url: groupRelayUrl(PAGE, ids.member), token: 'its-key', paired: true }]);
    expect(hellos.map((hello) => hello.relay)).toEqual([`key-${PAGE}`]);
    expect(kept).toEqual([]);
  });

  /** As the phone was left: paired by hand with two members, a route to one long gone, one to a machine that is off, the dropped member's mark of hours ago. */
  function phone(member: object, mark: { at: number; epoch: number }) {
    const ghost = groupRelayUrl(PAGE, ids.ghost);
    const away = groupRelayUrl(PAGE, ids.away);
    localStorage.setItem('boite.core', JSON.stringify({ url: PAGE, token: `key-${PAGE}`, paired: true }));
    keep(byHand(PAGE), byHand(DESK), signed(ghost, ids.ghost), signed(away, ids.away), member);
    marks({ [memberMark]: mark });
    const cores = [core(ids.page, [PAGE]), core(ids.desk, [DESK]), core(ids.member, [MEMBER, 'http://100.64.0.9:7337'], 2), core(ids.away, ['http://100.64.0.3:7337'])];
    const answers: Record<string, Partial<FakeStore>> = { [PAGE]: { group: group(ids.page, cores) }, [DESK]: { group: group(ids.desk, cores) } };
    const held = workspace(readEnvironments().map((entry) => machine(entry.url, answers[entry.url] ?? silent, entry.coreId === undefined ? undefined : { coreId: entry.coreId, ...(entry.groupId === undefined ? {} : { groupId: entry.groupId }) })));
    return { ...held, ghost, reach: vi.fn(async (addresses: string[]) => addresses.find((address) => address === MEMBER) ?? null) };
  }

  it('that phone finds the member at its first pass, with the device key it saved there, and the dead routes go', async () => {
    const { workspace: ws, added, removed, ghost, reach } = phone(signed(stale, ids.member), { at: hoursAgo(), epoch: Number.MAX_SAFE_INTEGER });
    await new GroupLinks(ws, { reach, secure: () => true }).reconcile();
    await settle();
    expect(added.map((entry) => entry.endpoint)).toEqual([signedIn]);
    expect(removed.sort()).toEqual([ghost, stale].sort());
  });

  it('that phone finds it too with the key a ticket left there, whose drop does not make the old mark look new', async () => {
    const saved = { ...byHand(stale), coreId: ids.member, groupId: 'grp', epoch: 1 };
    const { workspace: ws, added, removed, ghost, reach, stub } = phone(saved, { at: hoursAgo(), epoch: Number.MAX_SAFE_INTEGER });
    stub.remove.mockImplementation(async (id: string, dropped?: boolean) => {
      removed.push(id);
      stub.machines = stub.machines.filter((entry) => entry.id !== id);
      if (id === stale) removeBrought(id, { coreId: ids.member, groupId: 'grp' }, dropped === true ? 1 : undefined);
    });
    await new GroupLinks(ws, { reach, secure: () => true }).reconcile();
    await settle();
    expect(added.map((entry) => entry.endpoint)).toEqual([ticketed]);
    expect(removed.sort()).toEqual([ghost, stale].sort());
  });
});

describe('a machine at the address of one the device key opens says it is in no group', () => {
  /**
   * The page's real client says hello to b's address, signed for b, and hears `refusal` for that hello's nonce; then
   * the links reconcile with a, whose group no longer lists b. What left.
   */
  async function left(refusal: (nonce: string, b: ReturnType<typeof machineKey>) => object): Promise<string[]> {
    const b = machineKey();
    localStorage.setItem(ENVIRONMENTS_STORAGE_KEY, JSON.stringify([
      { url: 'http://a.test', label: 'a', token: '', paired: true, signs: 'a'.repeat(64) },
      { url: 'http://b.test', label: 'b', token: '', paired: true, signs: b.coreId }
    ]));
    const machines = [machine('http://a.test', { group: group('a'.repeat(64), [core('a'.repeat(64), ['http://a.test'])]) }), machine('http://b.test', { connection: 'connecting', groupKnown: false })];
    const { workspace: ws, removed } = workspace(machines);
    const nonces: string[] = [];
    class Refusing implements SocketLike {
      onopen: (() => void) | null = null;
      onmessage: ((event: { data: unknown }) => void) | null = null;
      onclose: SocketLike['onclose'] = null;
      onerror: (() => void) | null = null;
      constructor() { setTimeout(() => this.onopen?.(), 0); }
      send(raw: string) {
        const frame = JSON.parse(raw) as { id: number; params: { device: { nonce: string } } };
        nonces.push(frame.params.device.nonce);
        setTimeout(() => this.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', id: frame.id, error: refusal(frame.params.device.nonce, b) }) }), 0);
      }
      close() { this.onclose?.({ code: 1000 }); }
    }
    const client = new WsClient({
      url: 'http://b.test', token: '', paired: true, reconnect: false, signer: { key: deviceKey, coreId: b.coreId },
      socketFactory: () => new Refusing(), onUngrouped: () => { storeOf(machines[1]!).ungrouped = true; }
    });
    try {
      await client.connect().catch(() => undefined);
      await vi.waitFor(() => expect(nonces).toHaveLength(1));
      await settle();
      await settle();
      expect(client.state).not.toBe('ready');
      const links = new GroupLinks(ws, { reach: vi.fn(async () => null), secure: () => false });
      await links.reconcile();
      await links.reconcile();
      return removed;
    } finally {
      client.close();
    }
  }

  it('1. b itself, signed with its key over this hello: it leaves', async () => {
    expect(await left((nonce, b) => b.ungrouped(nonce))).toEqual(['http://b.test']);
  });

  it.each([
    ['14. unsigned, as any server can say it (Sol r6)', () => ({ code: RpcErrorCode.Unavailable, message: 'this machine belongs to no group', data: { reason: 'ungrouped' } })],
    ['14b. signed by another machine now at that address, for b', (nonce: string, b: ReturnType<typeof machineKey>) => machineKey().ungrouped(nonce, b.coreId)],
    ['14c. signed by b over an older hello', (_nonce: string, b: ReturnType<typeof machineKey>) => b.ungrouped(crypto.randomUUID())]
  ] as const)('%s: b stays', async (_name, refusal) => {
    expect(await left(refusal)).toEqual([]);
  });
});

describe('waking a member that answered nothing', () => {
  const bAddress = 'http://100.64.0.2:1';
  const isB = (addresses: string[]) => addresses.includes(bAddress);

  /** Runs `body` on fake timers, the page shown, with `links` started; `hasFocus` says whether the document holds the focus. */
  async function started(links: GroupLinks, body: (hasFocus: ReturnType<typeof vi.spyOn>) => Promise<void>, desktop = false): Promise<void> {
    vi.useFakeTimers();
    if (desktop) vi.stubGlobal('__TAURI_INTERNALS__', {});
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
    const hasFocus = vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const stop = links.start();
    try {
      if (desktop) await vi.dynamicImportSettled();
      await body(hasFocus);
    } finally {
      stop();
      hidden.mockRestore();
      hasFocus.mockRestore();
      vi.unstubAllGlobals();
      vi.useRealTimers();
    }
  }

  /** The window loses the focus, to another app when `away`, else to an iframe of its own, and gets it back. */
  async function refocus(hasFocus: ReturnType<typeof vi.spyOn>, away: boolean, desktop = false): Promise<void> {
    if (desktop) {
      shellFocusListeners.get('window://focus')!({ payload: false });
      await vi.advanceTimersByTimeAsync(0);
      shellFocusListeners.get('window://focus')!({ payload: true });
    } else {
      // Focus moving into an iframe blurs the window while the document keeps the focus.
      hasFocus.mockReturnValue(!away);
      window.dispatchEvent(new Event('blur'));
      await vi.advanceTimersByTimeAsync(0);
      hasFocus.mockReturnValue(true);
      window.dispatchEvent(new Event('focus'));
    }
    await vi.advanceTimersByTimeAsync(0);
  }

  it('a real return to the window probes the offline member only: the one refusing tickets keeps its wait', async () => {
    const c = core('c', ['http://10.0.0.3:1']);
    const a = machine('http://10.0.0.1:1', { group: group('a', [...members, c]) });
    const tickets = vi.fn(async () => { throw new Error('refused'); });
    storeOf(a).client!.call = tickets;
    const { workspace: ws } = workspace([a]);
    const reach = vi.fn(async (addresses: string[]) => (isB(addresses) ? addresses[0]! : null));
    const rounds = () => reach.mock.calls.filter(([addresses]) => addresses[0] === c.addresses[0]).length;
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async (hasFocus) => {
      await vi.advanceTimersByTimeAsync(0);
      expect(tickets).toHaveBeenCalledTimes(1);
      expect(rounds()).toBe(1);
      await vi.advanceTimersByTimeAsync(10_000);
      await refocus(hasFocus, true);
      expect(rounds()).toBe(2);
      expect(tickets).toHaveBeenCalledTimes(1);
    });
  });

  it.each(['the member is opened', 'the member is seen', 'its route set changes'])('%s while its probe waits, then it answers and refuses the ticket: the next ticket waits the minute', async (signal) => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const tickets = vi.fn(async () => { throw new Error('refused'); });
    storeOf(a).client!.call = tickets;
    const { workspace: ws } = workspace([a]);
    const pending = deferred<string | null>();
    let probes = 0;
    const reach = vi.fn(async (addresses: string[]) => (!isB(addresses) ? null : ++probes === 1 ? null : pending.promise));
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async () => {
      await vi.advanceTimersByTimeAsync(0);
      expect(links.states.b).toBe('unreachable');
      await vi.advanceTimersByTimeAsync(30_000);
      expect(probes).toBe(2);
      if (signal === 'the member is opened') links.retry('b');
      else if (signal === 'the member is seen') links.memberSeen('b');
      else {
        storeOf(a).group = group('a', [members[0]!, core('b', [...members[1]!.addresses, 'http://100.64.0.3:1'])]);
        await links.reconcile();
      }
      await vi.advanceTimersByTimeAsync(0);
      pending.resolve(bAddress);
      await vi.advanceTimersByTimeAsync(0);
      expect(tickets).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(55_000);
      expect(tickets).toHaveBeenCalledTimes(1);
    });
  });

  it.each([
    ['focused again', 4, ['focus']],
    ['shown again', 1, ['visibilitychange']],
    ['focused, then shown again', 1, ['focus', 'visibilitychange']],
    ['shown, then focused again', 1, ['visibilitychange', 'focus']],
  ] as const)('a window %s while a probe waits repeats it once it answers nothing; the next refused ticket waits %i minutes', async (_signal, minutes, events) => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const tickets = vi.fn(async () => { throw new Error('refused'); });
    storeOf(a).client!.call = tickets;
    const { workspace: ws } = workspace([a]);
    let hold: ReturnType<typeof deferred<string | null>> | null = null;
    const reach = vi.fn(async (addresses: string[]): Promise<string | null> => (!isB(addresses) ? null : hold !== null ? hold.promise : bAddress));
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async (hasFocus) => {
      // Refused at once, then a minute later: the next ticket waits 2 minutes.
      await vi.advanceTimersByTimeAsync(0);
      expect(tickets).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(60_000);
      expect(tickets).toHaveBeenCalledTimes(2);
      // That attempt's probe waits, and the window comes back meanwhile: a focus keeps the count, the page shown starts it
      // over, even after the focus of the same return already woke that probe.
      hold = deferred<string | null>();
      await vi.advanceTimersByTimeAsync(120_000);
      hasFocus.mockReturnValue(false);
      window.dispatchEvent(new Event('blur'));
      await vi.advanceTimersByTimeAsync(0);
      hasFocus.mockReturnValue(true);
      for (const event of events) {
        if (event === 'focus') window.dispatchEvent(new Event('focus'));
        else document.dispatchEvent(new Event('visibilitychange'));
      }
      await vi.advanceTimersByTimeAsync(0);
      const probe = hold;
      hold = null;
      probe.resolve(null);
      await vi.advanceTimersByTimeAsync(0);
      // Probed again at once: it answers and refuses a third ticket.
      expect(tickets).toHaveBeenCalledTimes(3);
      await vi.advanceTimersByTimeAsync(minutes * 60_000 - 1_000);
      expect(tickets).toHaveBeenCalledTimes(3);
      await vi.advanceTimersByTimeAsync(60_000);
      expect(tickets).toHaveBeenCalledTimes(4);
    });
  });

  it.each([
    ['focused again', ['focus'], 1],
    ['shown again', ['visibilitychange'], 2],
    ['focused, then shown again', ['focus', 'visibilitychange'], 2],
  ] as const)('a window %s while the ticket of a member found again is out: once refused, it is asked again at once only for the page shown', async (_signal, events, after) => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    let ticket: ReturnType<typeof deferred> | null = null;
    const tickets = vi.fn(async () => { await ticket?.promise; throw new Error('refused'); });
    storeOf(a).client!.call = tickets;
    const { workspace: ws } = workspace([a]);
    let answers = false;
    const reach = vi.fn(async (addresses: string[]): Promise<string | null> => (isB(addresses) && answers ? bAddress : null));
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async (hasFocus) => {
      // Nothing answers at first: the member is being looked for. Thirty seconds on it answers, and its ticket is out.
      await vi.advanceTimersByTimeAsync(0);
      answers = true;
      ticket = deferred();
      await vi.advanceTimersByTimeAsync(30_000);
      expect(tickets).toHaveBeenCalledTimes(1);
      hasFocus.mockReturnValue(false);
      window.dispatchEvent(new Event('blur'));
      await vi.advanceTimersByTimeAsync(0);
      hasFocus.mockReturnValue(true);
      for (const event of events) {
        if (event === 'focus') window.dispatchEvent(new Event('focus'));
        else document.dispatchEvent(new Event('visibilitychange'));
      }
      await vi.advanceTimersByTimeAsync(0);
      const out = ticket;
      ticket = null;
      out.resolve(undefined);
      await vi.advanceTimersByTimeAsync(0);
      expect(tickets).toHaveBeenCalledTimes(after);
    });
  });

  it('a window focused while a probe waits, then shown once it answered and its ticket is out: once refused, it is asked again at once', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const ticket = deferred();
    const tickets = vi.fn(async () => { if (tickets.mock.calls.length === 1) await ticket.promise; throw new Error('refused'); });
    storeOf(a).client!.call = tickets;
    const { workspace: ws } = workspace([a]);
    const probe = deferred<string | null>();
    const reach = vi.fn(async (addresses: string[]): Promise<string | null> => (!isB(addresses) ? null : reach.mock.calls.length <= 2 ? probe.promise : bAddress));
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async (hasFocus) => {
      await vi.advanceTimersByTimeAsync(0);
      hasFocus.mockReturnValue(false);
      window.dispatchEvent(new Event('blur'));
      await vi.advanceTimersByTimeAsync(0);
      hasFocus.mockReturnValue(true);
      window.dispatchEvent(new Event('focus'));
      await vi.advanceTimersByTimeAsync(0);
      probe.resolve(bAddress);
      await vi.advanceTimersByTimeAsync(0);
      expect(tickets).toHaveBeenCalledTimes(1);
      document.dispatchEvent(new Event('visibilitychange'));
      await vi.advanceTimersByTimeAsync(0);
      ticket.resolve(undefined);
      await vi.advanceTimersByTimeAsync(0);
      expect(tickets).toHaveBeenCalledTimes(2);
    });
  });

  it('a window focused while a probe waits, the routes changing too: the probe it repeats counts for that return, and the page shown of it asks no second ticket', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const tickets = vi.fn(async () => { throw new Error('refused'); });
    storeOf(a).client!.call = tickets;
    const { workspace: ws } = workspace([a]);
    const probe = deferred<string | null>();
    const reach = vi.fn(async (addresses: string[]): Promise<string | null> => (!isB(addresses) ? null : reach.mock.calls.length <= 2 ? probe.promise : bAddress));
    const probes = () => reach.mock.calls.filter(([addresses]) => isB(addresses));
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async (hasFocus) => {
      await vi.advanceTimersByTimeAsync(0);
      hasFocus.mockReturnValue(false);
      window.dispatchEvent(new Event('blur'));
      await vi.advanceTimersByTimeAsync(0);
      hasFocus.mockReturnValue(true);
      window.dispatchEvent(new Event('focus'));
      await vi.advanceTimersByTimeAsync(0);
      // A new set of routes asks for the same repeat while the probe waits.
      storeOf(a).group = group('a', [members[0]!, core('b', [bAddress, 'http://192.168.1.20:1'])]);
      await links.reconcile();
      probe.resolve(null);
      await vi.advanceTimersByTimeAsync(0);
      expect(probes()).toHaveLength(2);
      expect(tickets).toHaveBeenCalledTimes(1);
      document.dispatchEvent(new Event('visibilitychange'));
      await vi.advanceTimersByTimeAsync(0);
      expect(probes()).toHaveLength(2);
      expect(tickets).toHaveBeenCalledTimes(1);
    });
  });

  it('takes the same routes in another order for no change, and still dials them in the order given', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws } = workspace([a]);
    const reach = vi.fn(async (_addresses: string[]): Promise<string | null> => null);
    const probes = () => reach.mock.calls.filter(([addresses]) => isB(addresses));
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async () => {
      await vi.advanceTimersByTimeAsync(0);
      expect(probes()).toHaveLength(1);
      await vi.advanceTimersByTimeAsync(5_000);
      storeOf(a).group = group('a', [members[0]!, core('b', ['http://192.168.1.20:1', bAddress, 'http://b.tail:1'])]);
      await links.reconcile();
      await vi.advanceTimersByTimeAsync(0);
      expect(probes()).toHaveLength(1);
      await vi.advanceTimersByTimeAsync(25_000);
      expect(probes()).toHaveLength(2);
      expect(probes()[1]![0]).toEqual(['http://192.168.1.20:1', bAddress]);
    });
  });

  it('a focus that stays in the page, moving into an iframe and back, wakes nothing; leaving the window does', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws } = workspace([a]);
    const reach = vi.fn(async (_addresses: string[]): Promise<string | null> => null);
    const rounds = () => reach.mock.calls.filter(([addresses]) => isB(addresses)).length;
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async (hasFocus) => {
      await vi.advanceTimersByTimeAsync(8 * 60 * 60_000 + 1);
      const before = rounds();
      await refocus(hasFocus, false);
      expect(rounds()).toBe(before);
      await vi.advanceTimersByTimeAsync(2_000);
      await refocus(hasFocus, true);
      expect(rounds()).toBe(before + 1);
    });
  });

  it.each([false, true])('a return to the window while the first probe waits (desktop %s) probes again as soon as it answers nothing', async (desktop) => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws } = workspace([a]);
    const first = deferred<string | null>();
    const reach = vi.fn(async (addresses: string[]): Promise<string | null> => (isB(addresses) && reach.mock.calls.length === 1 ? first.promise : null));
    const rounds = () => reach.mock.calls.filter(([addresses]) => isB(addresses)).length;
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async (hasFocus) => {
      await vi.advanceTimersByTimeAsync(5_000);
      expect(rounds()).toBe(1);
      await refocus(hasFocus, true, desktop);
      expect(rounds()).toBe(1);
      first.resolve(null);
      await vi.advanceTimersByTimeAsync(0);
      expect(rounds()).toBe(2);
      // Restoring the window reports visibility too: that is the same return.
      document.dispatchEvent(new Event('visibilitychange'));
      await vi.advanceTimersByTimeAsync(0);
      expect(rounds()).toBe(2);
    }, desktop);
  });

  it('two requests for a member while its probe waits make one probe, and the next comes at the fast pace', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws } = workspace([a]);
    let hold: ReturnType<typeof deferred<string | null>> | null = null;
    const reach = vi.fn(async (addresses: string[]): Promise<string | null> => (isB(addresses) && hold !== null ? hold.promise : null));
    const rounds = () => reach.mock.calls.filter(([addresses]) => isB(addresses)).length;
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async () => {
      await vi.advanceTimersByTimeAsync(8 * 60 * 60_000 + 1);
      const before = rounds();
      hold = deferred<string | null>();
      // A coordinated link asks once as a thread link and once as an agent link.
      links.retry('b');
      await vi.advanceTimersByTimeAsync(0);
      links.retry('b');
      await vi.advanceTimersByTimeAsync(0);
      expect(rounds()).toBe(before + 1);
      const probe = hold;
      hold = null;
      probe.resolve(null);
      await vi.advanceTimersByTimeAsync(0);
      expect(rounds()).toBe(before + 1);
      await vi.advanceTimersByTimeAsync(30_000);
      expect(rounds()).toBe(before + 2);
    });
  });

  it('a direct miss of a member a relay already carries keeps its 30 second cadence, and a return to the window or Reconnect leaves it be', async () => {
    const member = { ...members[1]!, coreId: 'b'.repeat(64) };
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, member]) });
    const b = machine(groupRelayUrl(a.id, member.coreId), {}, { coreId: member.coreId });
    const { workspace: ws } = workspace([a, b]);
    const reach = vi.fn(async (_addresses: string[]): Promise<string | null> => null);
    const rounds = () => reach.mock.calls.filter(([addresses]) => isB(addresses)).length;
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async (hasFocus) => {
      await vi.advanceTimersByTimeAsync(0);
      expect(rounds()).toBe(1);
      await vi.advanceTimersByTimeAsync(10_000);
      await refocus(hasFocus, true);
      expect(rounds()).toBe(1);
      await vi.advanceTimersByTimeAsync(20_000);
      expect(rounds()).toBe(2);
      expect(links.reconnectProbing(b.store)).toBe(false);
    });
  });

  it.each(['after the probe missed', 'while the probe is out'] as const)('a saved relay that comes back %s at the slowest offline pace has the member looked for 30 seconds after that probe', async (when) => {
    const member = { ...members[1]!, coreId: 'b'.repeat(64) };
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, member]) });
    const b = machine(groupRelayUrl(a.id, member.coreId), { connection: 'connecting' }, { coreId: member.coreId });
    const { workspace: ws } = workspace([a, b]);
    let hold: ReturnType<typeof deferred<string | null>> | null = null;
    const times: number[] = [];
    const reach = vi.fn(async (addresses: string[]): Promise<string | null> => {
      if (!isB(addresses)) return null;
      times.push(Date.now());
      return hold === null ? null : hold.promise;
    });
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async () => {
      // Eight hours of misses: the member is looked for every 10 minutes now.
      await vi.advanceTimersByTimeAsync(8 * 60 * 60_000 + 1);
      if (when === 'while the probe is out') hold = deferred<string | null>();
      const before = times.length;
      while (times.length === before) await vi.advanceTimersByTimeAsync(1_000);
      const probedAt = times.at(-1)!;
      await vi.advanceTimersByTimeAsync(1_000);
      storeOf(b).connection = 'ready';
      await links.reconcile();
      if (hold !== null) {
        const out = hold;
        hold = null;
        out.resolve(null);
      }
      await vi.advanceTimersByTimeAsync(probedAt + 30_000 - Date.now() - 1);
      expect(times).toHaveLength(before + 1);
      await vi.advanceTimersByTimeAsync(1);
      expect(times).toHaveLength(before + 2);
      expect(times.at(-1)).toBe(probedAt + 30_000);
    });
  });

  it('a saved relay that comes back after a refused ticket leaves the member its minute', async () => {
    const member = { ...members[1]!, coreId: 'b'.repeat(64) };
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, member]) });
    const tickets = vi.fn(async () => { throw new Error('refused'); });
    storeOf(a).client!.call = tickets;
    const b = machine(groupRelayUrl(a.id, member.coreId), { connection: 'connecting' }, { coreId: member.coreId });
    const { workspace: ws } = workspace([a, b]);
    const links = new GroupLinks(ws, { reach: async (addresses) => (isB(addresses) ? bAddress : null), secure: () => false, now: () => Date.now() });
    await started(links, async () => {
      await vi.advanceTimersByTimeAsync(0);
      expect(tickets).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(1_000);
      storeOf(b).connection = 'ready';
      await links.reconcile();
      await vi.advanceTimersByTimeAsync(58_000);
      expect(tickets).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(1_000);
      expect(tickets).toHaveBeenCalledTimes(2);
    });
  });

  it.each([
    ['stops answering', false],
    ['no longer knows its group', false],
    ['stops answering while the other lists an unusable HTTP name', true],
  ] as const)('a member offline for 7 hours keeps its pace when one of two machines that carry it %s, and is looked for at once when it is back', async (lost, unusable) => {
    const cAddress = 'http://10.0.0.3:1';
    const roster = [...members, core('c', [cAddress])];
    const a = machine('http://10.0.0.1:1', { group: group('a', roster) });
    const c = machine(cAddress, { group: group('c', roster) });
    const { workspace: ws } = workspace([a, c]);
    const times: number[] = [];
    const reach = vi.fn(async (addresses: string[]): Promise<string | null> => {
      if (isB(addresses)) times.push(Date.now());
      return null;
    });
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async () => {
      // Seven hours of misses: the member is looked for every 5 minutes now, through both carriers too.
      await vi.advanceTimersByTimeAsync(7 * 60 * 60_000 + 1);
      expect(reach.mock.calls.at(-1)![0]).toEqual([groupRelayUrl(a.id, 'b'), groupRelayUrl(c.id, 'b')]);
      const probedAt = times.at(-1)!, before = times.length;
      await vi.advanceTimersByTimeAsync(1_000);
      // A route lost, none gained: nothing new to try, the member keeps its offline pace.
      if (lost.startsWith('stops answering')) storeOf(c).connection = 'connecting';
      else storeOf(c).groupKnown = false;
      if (unusable) storeOf(a).group = group('a', [members[0]!, core('b', [...members[1]!.addresses, 'http://new-name.test:1']), roster[2]!]);
      await links.reconcile();
      await vi.advanceTimersByTimeAsync(probedAt + 5 * 60_000 - Date.now() - 1);
      expect(times).toHaveLength(before);
      await vi.advanceTimersByTimeAsync(1);
      expect(times).toHaveLength(before + 1);
      expect(reach.mock.calls.at(-1)![0]).toEqual([groupRelayUrl(a.id, 'b')]);
      await vi.advanceTimersByTimeAsync(5 * 60_000 - 1);
      expect(times).toHaveLength(before + 1);
      await vi.advanceTimersByTimeAsync(1);
      expect(times).toHaveLength(before + 2);
      // Its carrier back: a route that was not there to try, so the member is looked for now.
      await vi.advanceTimersByTimeAsync(1_000);
      storeOf(c).connection = 'ready';
      storeOf(c).groupKnown = true;
      await links.reconcile();
      await vi.advanceTimersByTimeAsync(0);
      expect(times).toHaveLength(before + 3);
      expect(reach.mock.calls.at(-1)![0]).toEqual([groupRelayUrl(a.id, 'b'), groupRelayUrl(c.id, 'b')]);
    });
  });

  it.each([
    ['gives up one of its addresses', false, ['http://b.tail:1', bAddress], 1, false],
    ['gives a new address', true, [...members[1]!.addresses, 'http://100.64.0.9:1'], 1, false],
    ['gives an HTTP address only its relay can use', true, [...members[1]!.addresses, 'http://100.64.0.9:1'], 1, true],
    ['is let in again at the same addresses', true, members[1]!.addresses, 2, false],
  ] as const)('a member offline for 7 hours that %s is looked for at once: %s', async (_change, now, addresses, epoch, secure) => {
    const aAddress = secure ? 'https://a.example' : 'http://10.0.0.1:1';
    const anchor = core('a', [aAddress]);
    const a = machine(aAddress, { group: group('a', [anchor, members[1]!]) });
    const { workspace: ws } = workspace([a]);
    const times: number[] = [];
    const probe = secure ? groupRelayUrl(aAddress, 'b') : bAddress;
    const reach = vi.fn(async (list: string[]): Promise<string | null> => {
      if (list.includes(probe)) times.push(Date.now());
      return null;
    });
    const links = new GroupLinks(ws, { reach, secure: () => secure, now: () => Date.now() });
    await started(links, async () => {
      await vi.advanceTimersByTimeAsync(7 * 60 * 60_000 + 1);
      const probedAt = times.at(-1)!, before = times.length;
      await vi.advanceTimersByTimeAsync(1_000);
      storeOf(a).group = group('a', [anchor, core('b', [...addresses], epoch)]);
      await links.reconcile();
      await vi.advanceTimersByTimeAsync(0);
      expect(times).toHaveLength(now ? before + 1 : before);
      // Looked for anew, the member starts over at 30 seconds; otherwise its 5 minute pace stands.
      await vi.advanceTimersByTimeAsync(now ? 30_000 : probedAt + 5 * 60_000 - Date.now() - 1);
      expect(times).toHaveLength(now ? before + 2 : before);
      if (!now) {
        await vi.advanceTimersByTimeAsync(1);
        expect(times).toHaveLength(before + 1);
      }
    });
  });

  it.each([
    ['comes back by itself', 'a direct look beside a relay'],
    ['answers its first hello after retrying', 'a direct look beside a relay'],
    ['comes back by itself', 'a refused ticket'],
    ['answers its first hello after retrying', 'a refused ticket'],
  ] as const)('another machine that %s wakes the saved connections and leaves the wait after %s', async (how, wait) => {
    const member = { ...members[1]!, coreId: 'b'.repeat(64) };
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, member]) });
    const relayed = wait === 'a direct look beside a relay';
    const tickets = vi.fn(async () => { throw new Error('refused'); });
    if (!relayed) storeOf(a).client!.call = tickets;
    // A machine of this window on its own client: its socket comes back after failed attempts of its own.
    const fake = new FakeClient({ delayMs: 0 });
    let recovered = false;
    Object.defineProperty(fake, 'recovered', { get: () => recovered });
    const store = new Store();
    store.attach(fake);
    const c: Machine = { id: 'http://10.0.0.3:1', label: 'C', store };
    const held = relayed ? [a, machine(groupRelayUrl(a.id, member.coreId), {}, { coreId: member.coreId }), c] : [a, c];
    const { stub, workspace: ws } = workspace(held);
    const reach = vi.fn(async (addresses: string[]): Promise<string | null> => (!relayed && isB(addresses) ? bAddress : null));
    const tries = () => (relayed ? reach.mock.calls.filter(([addresses]) => isB(addresses)).length : tickets.mock.calls.length);
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    const ready = async (pending: Promise<unknown>): Promise<void> => {
      await vi.advanceTimersByTimeAsync(100);
      await pending;
    };
    try {
      await started(links, async () => {
        if (how === 'comes back by itself') await ready(store.connect());
        await vi.advanceTimersByTimeAsync(0);
        expect(tries()).toBe(1);
        const first = Date.now();
        await vi.advanceTimersByTimeAsync(10_000);
        stub.resumeMachines.mockClear();
        recovered = true;
        if (how === 'comes back by itself') {
          fake.drop();
          await ready(fake.restore());
        } else await ready(store.connect());
        await vi.advanceTimersByTimeAsync(0);
        expect(stub.resumeMachines).toHaveBeenCalled();
        const due = first + (relayed ? 30_000 : 60_000);
        await vi.advanceTimersByTimeAsync(due - 1_000 - Date.now());
        expect(tries()).toBe(1);
        await vi.advanceTimersByTimeAsync(2_000);
        expect(tries()).toBe(2);
        // A core that says its network changed still lifts the wait, and wakes the saved connections too.
        stub.resumeMachines.mockClear();
        networkChanged();
        await vi.advanceTimersByTimeAsync(0);
        expect(stub.resumeMachines).toHaveBeenCalled();
        expect(tries()).toBe(3);
      });
    } finally {
      store.detach();
    }
  });

  it('probes again at its 30 seconds a member whose group nobody answering spoke for a while, back with the same roster before then', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws } = workspace([a, elsewhere()]);
    const reach = vi.fn(async (_addresses: string[]): Promise<string | null> => null);
    const attempts = () => reach.mock.calls.filter(([addresses]) => addresses.includes('http://100.64.0.2:1')).length;
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await started(links, async () => {
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toBe(1);
      const first = Date.now();
      await vi.advanceTimersByTimeAsync(5_000);
      await quietThenBack(links, a, group('a', members));
      await vi.advanceTimersByTimeAsync(first + 29_000 - Date.now());
      expect(attempts()).toBe(1);
      // Nothing but its own wake: the periodic pass is minutes away.
      await vi.advanceTimersByTimeAsync(2_000);
      expect(attempts()).toBe(2);
    });
  });

  /** A member saved behind a relay that is still reconnecting, whose own address answered nothing. */
  async function reconnecting() {
    const member = { ...members[1]!, coreId: 'b'.repeat(64) };
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, member]) });
    const b = machine(groupRelayUrl(a.id, member.coreId), { connection: 'connecting' }, { coreId: member.coreId });
    const client = new WsClient({ url: b.id, token: '' });
    const wake = vi.spyOn(client, 'wake').mockResolvedValue();
    const connect = vi.fn(async () => undefined);
    Object.assign(b.store, { client, connect });
    const { stub, workspace: ws } = workspace([a, b]);
    const reach = vi.fn(async (_addresses: string[]): Promise<string | null> => null);
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    await links.reconcile();
    await settle();
    expect(links.states[member.coreId]).toBe('unreachable');
    // The periodic pass clears what the list shows for a member that has a saved route.
    await links.reconcile();
    expect(links.states).toEqual({});
    expect(wake).not.toHaveBeenCalled();
    return { a, b, member, stub, links, wake, connect, reach };
  }

  it('wakes a relayed member still reconnecting on a newer last-seen or a relayed notice, but not once it is live', async () => {
    const { a, b, member, links, wake, reach } = await reconnecting();
    const probes = () => reach.mock.calls.filter(([addresses]) => isB(addresses)).length;
    storeOf(a).group = group('a', [members[0]!, { ...member, lastSeenAt: 5 }]);
    await links.reconcile();
    await settle();
    expect(wake).toHaveBeenCalledTimes(1);
    expect(probes()).toBe(2);
    links.memberSeen(member.coreId);
    await settle();
    expect(wake).toHaveBeenCalledTimes(2);
    storeOf(b).connection = 'ready';
    links.memberSeen(member.coreId);
    storeOf(a).group = group('a', [members[0]!, { ...member, lastSeenAt: 6 }]);
    await links.reconcile();
    await settle();
    expect(wake).toHaveBeenCalledTimes(2);
  });

  it.each([
    ['a newer last-seen', 'saved at its own address'],
    ['a relayed notice', 'saved at its own address'],
    ['a newer last-seen', 'saved behind a member, with no address of its own this page may use'],
    ['a relayed notice', 'saved behind a member, with no address of its own this page may use'],
  ] as const)('%s wakes a member still reconnecting, %s, that nothing looks for, but not once it is live', async (signal, form) => {
    const member = { ...members[1]!, coreId: 'b'.repeat(64) };
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, member]) });
    const relayed = form !== 'saved at its own address';
    const b = machine(relayed ? groupRelayUrl(a.id, member.coreId) : bAddress, { connection: 'connecting' }, { coreId: member.coreId });
    const client = new WsClient({ url: b.id, token: '' });
    const wake = vi.spyOn(client, 'wake').mockResolvedValue();
    Object.assign(b.store, { client });
    const { workspace: ws } = workspace([a, b]);
    const reach = vi.fn(async (_addresses: string[]): Promise<string | null> => null);
    // Over HTTPS, the member's plain address is the carrier's to dial, never this page's: nothing is probed.
    const links = new GroupLinks(ws, { reach, secure: () => relayed, now: () => Date.now() });
    await links.reconcile();
    await settle();
    expect(links.states).toEqual({});
    const signalled = async (lastSeenAt: number): Promise<void> => {
      if (signal === 'a relayed notice') links.memberSeen(member.coreId);
      else {
        storeOf(a).group = group('a', [members[0]!, { ...member, lastSeenAt }]);
        await links.reconcile();
      }
      await settle();
    };
    await signalled(5);
    expect(wake).toHaveBeenCalledTimes(1);
    storeOf(b).connection = 'ready';
    await signalled(6);
    expect(wake).toHaveBeenCalledTimes(1);
    expect(reach).not.toHaveBeenCalled();
  });

  it('leaves Reconnect to the saved client when discovery cannot run, unless a known roster or a drop mark refuses that route', async () => {
    const { a, b, member, stub, links, wake, connect } = await reconnecting();
    stub.settled = false;
    expect(links.reconnectProbing(b.store)).toBe(false);
    stub.settled = true;
    storeOf(a).connection = 'connecting';
    expect(links.reconnectProbing(b.store)).toBe(false);
    storeOf(a).connection = 'ready';
    storeOf(a).group = group('a', [members[0]!]);
    stub.settled = false;
    expect(links.reconnectProbing(b.store)).toBe(true);
    storeOf(a).group = group('a', [members[0]!, member]);
    setDropped(b.id, 1);
    expect(links.reconnectProbing(b.store)).toBe(true);
    await settle();
    expect(wake).not.toHaveBeenCalled();
    expect(connect).not.toHaveBeenCalled();
  });

  it.each(['a drop mark', 'the roster'] as const)('Reconnect on a relayed member whose direct address answered, its ticket still out, honors %s', async (refusal) => {
    const member = { ...members[1]!, coreId: 'b'.repeat(64) };
    const a = machine('http://10.0.0.1:1', { group: group('a', [members[0]!, member]) });
    const b = machine(groupRelayUrl(a.id, member.coreId), { connection: 'connecting' }, { coreId: member.coreId });
    const ticket = deferred<{ ticket: string }>();
    storeOf(a).client!.call = vi.fn(() => ticket.promise);
    const { workspace: ws } = workspace([a, b]);
    const links = new GroupLinks(ws, { reach: async (addresses) => (isB(addresses) ? bAddress : null), secure: () => false, now: () => Date.now() });
    await links.reconcile();
    await settle();
    expect(storeOf(a).client!.call).toHaveBeenCalledWith('group.ticket', { coreId: member.coreId, url: bAddress });
    // Nothing refuses the saved route yet: Reconnect is the saved client's.
    expect(links.reconnectProbing(b.store)).toBe(false);
    if (refusal === 'a drop mark') setDropped(b.id, 1);
    else storeOf(a).group = group('a', [members[0]!]);
    expect(links.reconnectProbing(b.store)).toBe(true);
    ticket.resolve({ ticket: 'late' });
  });

  it('leaves Reconnect on a machine paired by hand to its own client, whatever the rosters give', async () => {
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    // Paired by hand at a name the roster does not give, with its key saved.
    const b = machine('https://b.example:1', { connection: 'closed', group: group('b', members) });
    const { workspace: ws } = workspace([a, b]);
    rememberSession({ url: b.id, token: '' }, 'key');
    const links = new GroupLinks(ws, { reach: async () => null, secure: () => false, now: () => Date.now() });
    await links.reconcile();
    await settle();
    expect(links.reconnectProbing(b.store)).toBe(false);
  });
});
