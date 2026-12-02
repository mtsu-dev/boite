import { beforeEach, describe, expect, it, vi } from 'vitest';
import { groupRelayUrl, PROTOCOL_VERSION, RpcErrorCode, type Group, type GroupCore } from '@boite/contracts';
import type { SocketLike } from './client';
import { deviceKey } from './device-key';
import { WsClient } from './ws-client';
import { machineKey } from '../test/machine-key';
import { ENVIRONMENTS_STORAGE_KEY } from './endpoint-env';
import { DROPPED_STORAGE_KEY, isDropped, isMemberDropped, keepDropped, readEnvironments, rememberSession, removeBrought, type Endpoint } from './endpoint';
import { GroupLinks, usableAddresses } from './group-links.svelte';
import type { Machine, Workspace } from './workspace.svelte';

const core = (coreId: string, addresses: string[], epoch = 1): GroupCore => ({ coreId, name: coreId.toUpperCase(), addresses, epoch });
const group = (self: string, cores: GroupCore[], id = 'grp'): Group => ({ id, name: 'Home', self, cores, devices: [] });

interface FakeStore {
  connection: 'ready' | 'closed' | 'connecting';
  client: { call: ReturnType<typeof vi.fn> } | null;
  group: Group | null;
  groupKnown: boolean;
  ungrouped?: boolean;
  endpointUrl: string | null;
  loadGroup: ReturnType<typeof vi.fn>;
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
    add: vi.fn(async (endpoint: Endpoint, label?: string, quiet = false) => {
      added.push({ endpoint, label, quiet });
      return true;
    }),
    remove: vi.fn(async (id: string, _dropped?: boolean) => {
      removed.push(id);
      stub.machines = stub.machines.filter((entry) => entry.id !== id);
    }),
    dropPrimary: vi.fn(async (_id: string, _dropped?: boolean) => undefined)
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
    // Back with another address: tried a minute after the last attempt, not fifteen.
    storeOf(a).group = group('a', [members[0]!, core('b', ['http://100.64.0.9:1'])]);
    await pass(46);
    expect(tried.at(-1)).toBe(46);
    expect(reach).toHaveBeenLastCalledWith(['http://100.64.0.9:1'], expect.any(AbortSignal));
  });

  it('sleeps while the page is hidden, and tries again at once when it is shown or the network comes back', async () => {
    vi.useFakeTimers();
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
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
    } finally {
      stop();
      vi.useRealTimers();
      hidden.mockRestore();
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

  it('an attempt still running when the network comes back is tried again as soon as it fails', async () => {
    vi.useFakeTimers();
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
    const a = machine('http://10.0.0.1:1', { group: group('a', members) });
    const { workspace: ws } = workspace([a]);
    let release = (): void => {};
    const first = new Promise<string | null>((resolve) => { release = () => resolve(null); });
    const reach = vi.fn(async (_addresses: string[]): Promise<string | null> => (reach.mock.calls.length === 1 ? first : null));
    const links = new GroupLinks(ws, { reach, secure: () => false, now: () => Date.now() });
    const attempts = () => reach.mock.calls.filter(([addresses]) => addresses[0] === 'http://100.64.0.2:1').length;
    const stop = links.start();
    try {
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toBe(1);
      // Back online while that attempt still waits: the pass leaves the running attempt alone.
      window.dispatchEvent(new Event('online'));
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toBe(1);
      // It fails: the machine is tried again now, not at the minute's pass.
      release();
      await vi.advanceTimersByTimeAsync(0);
      expect(attempts()).toBe(2);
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
    const { workspace: ws, added, removed } = workspace([page(), machine(route, { connection, groupKnown: false })]);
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
    now += 60_000;
    await links.reconcile();
    await settle();
    expect(added.map((entry) => entry.endpoint)).toEqual([signedIn]);
    expect(removed).toEqual([route]);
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
