import { untrack } from 'svelte';
import { groupRelayUrl, parseGroupRelayUrl, RPC_PATH, withoutTrailingSlashes, type Group, type GroupCore } from '@boite/contracts';
import { WsClient, type SocketFactory, type SocketLike } from './client';
import { browserSocket } from './ws-client-utils';
import { deviceKey } from './device-key';
import { clearMemberDropped, DROPPED_HOLD_MS, DROPPED_STORAGE_KEY, droppedAt, isDropped, isMemberDropped, keepDropped, memberDroppedAt, readEnvironments, relayKeyFor, rememberGroupAddresses, removeBrought, setDropped, signsFor, type Endpoint, type StoredEnvironment } from './endpoint';
import { usableAddresses } from './group-addresses';
import { onNetworkChange } from './network-change';
import type { Machine, Workspace } from './workspace.svelte';

/** A machine that answered and then failed is asked again no sooner than this; each failure in a row doubles it, up to `RETRY_MAX_MS`. */
const RETRY_MS = 60_000;
const RETRY_MAX_MS = 15 * 60_000;
/**
 * A machine none of whose routes answered, Tailscale off or another Wi-Fi, is probed again this soon, every time:
 * the probe spends no ticket and opens one socket per address, and the machine is back the moment the network is.
 */
const UNREACHED_MS = 30_000;
/** Network signals come in bursts (every core, the browser): one retry at once, at most one more when the burst ends. */
const NETWORK_SETTLE_MS = 1000;
const PROBE_MS = 4000;
/**
 * A member's own addresses are tried alone this long before the members that carry it join the race, so a
 * direct route that answers in time spends nothing on a relay. A direct socket opens in tens of milliseconds
 * on a LAN or a tailnet (76 ms at most over HTTPS, 2026-12-01); 1.2 s also covers the four round trips of a
 * TLS socket on a 300 ms mobile link, and comes well before `PROBE_MS` gives up on a blackholed address.
 */
const RELAY_HEAD_START_MS = 1200;
/** At start, how long a machine paired by hand is given to open a socket before a held key is used as it was left. */
const VOUCH_WAIT_MS = 3000;
/**
 * A machine paired by hand whose socket opened is on: its answer is waited for this long from the
 * question, a slow start included, before a held key is used as it was left.
 */
const ANSWER_WAIT_MS = 15_000;

/** Why a machine of the group is not connected from this client. */
export type GroupLinkState =
  | 'connecting'
  /** None of its addresses answered: it is off, asleep or on another network. */
  | 'unreachable'
  /** It gives no address this client may send a key to: see `usableAddresses`. */
  | 'insecure';

export interface GroupLinkOptions {
  /**
   * The first address that accepts a socket, or null. `signal` calls the probe off once another route won:
   * its sockets close and it answers null. Replaced in tests, which have no network.
   */
  reach?: (addresses: string[], signal?: AbortSignal) => Promise<string | null>;
  /** Whether this page may only open secure sockets. */
  secure?: () => boolean;
  now?: () => number;
  /** What a machine says its group is, undefined when it gave no answer in time. Replaced in tests, which have no network. */
  ask?: (endpoint: Endpoint, patience: number) => Promise<Group | null | undefined>;
  /** Replaces `VOUCH_WAIT_MS` in tests. */
  patience?: number;
  /** The sockets `ask` opens by default. Replaced in tests, which have no network. */
  socket?: SocketFactory;
}

/** `socket` as it is, with `opened` told each time it opens, before the client sends its hello. */
function watched(socket: SocketLike, opened: () => void): SocketLike {
  return {
    send: (data) => socket.send(data),
    close: () => socket.close(),
    get onopen() { return socket.onopen; },
    set onopen(handler) { socket.onopen = handler === null ? null : () => { opened(); handler(); }; },
    get onmessage() { return socket.onmessage; },
    set onmessage(handler) { socket.onmessage = handler; },
    get onclose() { return socket.onclose; },
    set onclose(handler) { socket.onclose = handler; },
    get onerror() { return socket.onerror; },
    set onerror(handler) { socket.onerror = handler; }
  };
}

/**
 * One question to a machine paired by hand, on a socket made for it and closed with the answer.
 * Only a machine that opens no socket within `patience` is taken for off. One that opened is on,
 * and its answer is waited for up to `ANSWER_WAIT_MS`: giving up on it sooner would send a held key
 * to an address that machine may say is no longer its member's.
 */
function askGroup(endpoint: Endpoint, patience: number, socket: SocketFactory): Promise<Group | null | undefined> {
  let opened = false;
  const wait = Math.max(patience, ANSWER_WAIT_MS);
  const client = new WsClient({
    url: endpoint.url, token: endpoint.token, paired: endpoint.paired === true || endpoint.signs !== undefined, reconnect: false,
    socketFactory: (url) => watched(socket(url), () => { opened = true; }),
    // A slow hello is that slow answer too: the client's own 10 s must not give up on it first.
    openDeadline: () => wait,
    // A machine this device's key opens answers a signed hello.
    ...(endpoint.signs === undefined ? {} : { signer: { key: deviceKey, coreId: endpoint.signs } }),
    // Reached through a member, which refuses a client that does not open the way on it.
    ...(parseGroupRelayUrl(endpoint.url) === null ? {} : { relay: () => relayKeyFor(endpoint.url) })
  });
  const timers: ReturnType<typeof setTimeout>[] = [];
  return new Promise<Group | null | undefined>((resolve) => {
    timers.push(setTimeout(() => { if (!opened) resolve(undefined); }, patience));
    timers.push(setTimeout(() => resolve(undefined), wait));
    void client.connect().then(() => client.call('group.get', {})).then(resolve, () => resolve(undefined));
  }).finally(() => {
    for (const timer of timers) clearTimeout(timer);
    client.close();
  });
}

export { usableAddresses };

/** A member of the group this client means to reach, the machine that told it so, and the routes it may take. */
interface Wanted {
  core: GroupCore;
  via: Machine;
  /** Its own addresses this client may send a key to. */
  addresses: string[];
  /** Relay routes through hand-paired members that list it, tried all at once. */
  relays: string[];
}

/** A key the group brought for a plain HTTP address: at start it waits for a hand-paired machine to have its say. */
export function holdsBack(entry: StoredEnvironment): boolean {
  return entry.coreId !== undefined && entry.url.startsWith('http://');
}

/**
 * Resolves with `url` once a WebSocket opens on it. No hello is sent: the socket only proves the address answers.
 * Through a member, it opens nothing past that member, which dials the machine only on a hello.
 */
function opens(url: string, signal?: AbortSignal): Promise<string> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted === true) {
      reject(new Error('called off'));
      return;
    }
    let socket: WebSocket;
    try {
      socket = new WebSocket(url.replace(/^http/, 'ws') + RPC_PATH);
    } catch (error) {
      reject(error instanceof Error ? error : new Error(String(error)));
      return;
    }
    const settle = (ok: boolean): void => {
      clearTimeout(timer);
      signal?.removeEventListener('abort', off);
      socket.onopen = socket.onerror = socket.onclose = null;
      try { socket.close(); } catch { /* never opened */ }
      if (ok) resolve(url);
      else reject(new Error('unreachable'));
    };
    const timer = setTimeout(() => settle(false), PROBE_MS);
    const off = (): void => settle(false);
    signal?.addEventListener('abort', off, { once: true });
    socket.onopen = () => settle(true);
    socket.onerror = () => settle(false);
    socket.onclose = () => settle(false);
  });
}

async function firstReachable(addresses: string[], signal?: AbortSignal): Promise<string | null> {
  try {
    return await Promise.any(addresses.map((address) => opens(address, signal)));
  } catch {
    return null;
  }
}

/** Resolves after `ms`, or at once when `signal` is aborted. */
function headStart(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const done = (): void => {
      clearTimeout(timer);
      signal.removeEventListener('abort', done);
      resolve();
    };
    const timer = setTimeout(done, ms);
    signal.addEventListener('abort', done, { once: true });
  });
}

/** The way a member answered: one of its own addresses, or a relay route through a member that lists it. */
interface Route {
  url: string;
  relayed: boolean;
  /**
   * With a relay route, the probe of the member's own addresses, still running: a member that accepts the
   * probe may still fail to reach the machine once the hello comes, and these addresses then get their turn.
   */
  direct?: Promise<string | null>;
}

/**
 * The machines of a group, connected without a pairing link each.
 *
 * A machine this client holds a key for says which group it is in. For every
 * other member, that machine is asked for a ticket, the member exchanges it for
 * a key of its own, and the key is kept like any pairing's: the member is then
 * reached directly, whether or not the machine that vouched is on.
 *
 * Who is in a group is read off the machines this client was paired with by
 * hand, the one it opened on included: they are what it trusts to begin with.
 * A machine the group brought vouches for nothing and lists nothing here, or a
 * removed one, still connected and still listing itself and its friends, would
 * keep them all in place. Such a machine goes when one of those hand-paired
 * machines, in the same group, no longer lists it. A machine paired by hand is
 * never touched.
 */
export class GroupLinks {
  /** Per core id, for the machines of the group this client is not connected to. */
  states = $state<Record<string, GroupLinkState>>({});
  #attempts = new Map<string, number>();
  /** Per core id, attempts in a row that reached the member and then failed: they space the next one out (`#due`). */
  #failures = new Map<string, number>();
  /** Cores whose last attempt found none of their routes answering: tried again `UNREACHED_MS` after it. */
  #unreached = new Set<string>();
  /** Per core id, the pass that tries an unreached member again, while `start` runs. */
  #wakes = new Map<string, ReturnType<typeof setTimeout>>();
  #started = 0;
  /** Per core id, the routes the last pass saw it at: a change brings the wait back to a minute. */
  #routes = new Map<string, string>();
  #movedAt = new Map<string, number>();
  #running = new Set<string>();
  /** Cores whose attempt was under way when the page came back or the network did: a failure tries again at once. */
  #again = new Set<string>();
  #reach: (addresses: string[], signal?: AbortSignal) => Promise<string | null>;
  #secure: () => boolean;
  #now: () => number;
  #patience: number;
  #ask: (endpoint: Endpoint, patience: number) => Promise<Group | null | undefined>;

  constructor(private readonly workspace: Workspace, options: GroupLinkOptions = {}) {
    this.#reach = options.reach ?? firstReachable;
    this.#secure = options.secure ?? (() => window.location.protocol === 'https:');
    this.#now = options.now ?? Date.now;
    this.#patience = options.patience ?? VOUCH_WAIT_MS;
    const socket = options.socket ?? browserSocket;
    this.#ask = options.ask ?? ((endpoint, patience) => askGroup(endpoint, patience, socket));
  }

  /**
   * At start, before a key the group brought over plain HTTP is sent anywhere:
   * the machines paired by hand are asked, each on a socket made for the
   * question, what their group lists. A key for an address its machine no
   * longer gives, or for a machine the group dropped, is forgotten unsent, and
   * `reconcile` reaches that machine anew. With nobody of that group
   * answering, the machine that vouched being off, the key is used as it was left.
   */
  async vet(held: StoredEnvironment[], anchors: Endpoint[]): Promise<StoredEnvironment[]> {
    if (held.length === 0) return [];
    const answers = await Promise.all(anchors.map((anchor) => this.#ask(anchor, this.#patience).catch(() => undefined)));
    return held.filter((entry) => {
      const voices = answers.filter((answer): answer is Group => answer != null && answer.id === entry.groupId);
      if (voices.length === 0) return true;
      // A machine reached through a member stands while the group lists it: the member, not the address, is what the key went through.
      const relayed = parseGroupRelayUrl(entry.url) !== null;
      // Through a member, the admission the key was for must not be marked at an address of its own: the member may dial that one.
      // A key saved with no admission may be for any: every mark holds it back.
      const stands = voices.every((voice) => {
        const core = voice.cores.find((listed) => listed.coreId === entry.coreId);
        return core !== undefined && (relayed
          ? core.addresses.every((address) => this.#open(address, entry.epoch ?? 0))
          : usableAddresses(core.addresses, this.#secure()).includes(entry.url));
      });
      // Forgotten only while it is still the group's entry: the owner may have paired that machine by hand meanwhile.
      // No longer listed, the machine was dropped and its address is marked; listed elsewhere, it only moved.
      const delisted = voices.some((voice) => !voice.cores.some((listed) => listed.coreId === entry.coreId));
      if (!stands && entry.coreId !== undefined) {
        removeBrought(entry.url, {
          coreId: entry.coreId,
          ...(entry.groupId === undefined ? {} : { groupId: entry.groupId }),
          ...(entry.epoch === undefined ? {} : { epoch: entry.epoch })
        }, delisted ? entry.epoch ?? Number.MAX_SAFE_INTEGER : undefined);
      }
      return stands;
    });
  }

  /**
   * Out of reach until now, every member is tried at once: the page came back, the network did, or a
   * machine of this window reconnected by itself. An attempt under way tries again as soon as it ends.
   */
  retry(): void {
    this.#failures.clear();
    this.#unreached.clear();
    this.#attempts.clear();
    for (const coreId of this.#running) this.#again.add(coreId);
    void this.reconcile();
  }

  /**
   * Runs for the whole window: every roster change and every reconnect is looked at again. The minute's
   * pass sleeps while the page is hidden; showing it again, or the network changing, retries at once.
   */
  start(): () => void {
    this.#started++;
    const timer = setInterval(() => { if (!document.hidden) void this.reconcile(); }, RETRY_MS);
    const shown = (): void => {
      if (!document.hidden) this.retry();
    };
    // The network changed: whatever was out of reach is tried now, without the wait. `resume`: every
    // machine of this window not connected tries again too. The browser's own 'online' already does
    // that in App.svelte, so that one only retries the group.
    let settling: ReturnType<typeof setTimeout> | null = null;
    let queued: boolean | null = null;
    const changed = (resume: boolean): void => {
      if (settling !== null) {
        queued = (queued ?? false) || resume;
        return;
      }
      if (resume) this.workspace.resumeMachines();
      this.retry();
      settling = setTimeout(() => {
        settling = null;
        const again = queued;
        queued = null;
        if (again !== null) changed(again);
      }, NETWORK_SETTLE_MS);
    };
    const online = (): void => changed(false);
    const moved = (): void => changed(true);
    const connection = (navigator as Navigator & { connection?: EventTarget }).connection;
    const stopNetwork = onNetworkChange(moved);
    // Each machine's count of returns as last seen. One ready again after it lost its link says the network
    // is back: every other machine waiting out its backoff tries now (`WsClient.wake`), not at its next turn.
    const seen = new WeakMap<object, number>();
    const stop = $effect.root(() => {
      $effect(() => {
        let back = false;
        // Read so the effect follows them: the list, each connection, each roster, a machine's word that it has none.
        for (const machine of this.workspace.machines) {
          void machine.store.connection;
          const returns = machine.store.returns;
          const last = seen.get(machine.store);
          if (last !== undefined && returns > last) back = true;
          seen.set(machine.store, returns);
          void machine.store.group;
          void machine.store.groupKnown;
          void machine.store.ungrouped;
        }
        void this.workspace.settled;
        untrack(() => {
          if (back) this.workspace.resumeMachines();
          void this.reconcile();
        });
      });
    });
    // Another window dropped a machine: this one lets it go too, without waiting for its own machines to say so.
    // And what this window knew was dropped stays so, should that write have started from an older record.
    const heard = (event: StorageEvent): void => {
      if (event.key !== DROPPED_STORAGE_KEY) return;
      keepDropped();
      void this.reconcile();
    };
    keepDropped();
    window.addEventListener('storage', heard);
    window.addEventListener('online', online);
    connection?.addEventListener('change', moved);
    document.addEventListener('visibilitychange', shown);
    return () => {
      clearInterval(timer);
      if (settling !== null) clearTimeout(settling);
      window.removeEventListener('storage', heard);
      window.removeEventListener('online', online);
      connection?.removeEventListener('change', moved);
      document.removeEventListener('visibilitychange', shown);
      stopNetwork();
      stop();
      if (--this.#started === 0) {
        for (const wake of this.#wakes.values()) clearTimeout(wake);
        this.#wakes.clear();
      }
    };
  }

  /** The machine of this window that carries `machine` to its member, when it is reached through one (`groupRelayUrl`). */
  static carrier(machine: Machine, machines: readonly Machine[]): Machine | undefined {
    const relay = parseGroupRelayUrl(machine.id);
    return relay === null ? undefined : machines.find((candidate) => candidate.store.endpointUrl === relay.member);
  }

  /** The member of the group this machine is: what it says itself, or what the group said when it brought it. */
  static coreOf(machine: Machine): string | undefined {
    // A machine this device's key opens says which it is before it answered: the id its hellos are signed for.
    return machine.store.group?.self ?? machine.coreId ?? signsFor(machine.id);
  }

  /** Use the newest observation already available from this group's cores. */
  lastSeen(groupId: string, member: GroupCore): number | undefined {
    let lastSeen = member.lastSeenAt;
    for (const { store } of this.workspace.machines) {
      if (store.group?.id !== groupId) continue;
      const at = store.group.cores.find(core => core.coreId === member.coreId)?.lastSeenAt;
      if (at !== undefined && (lastSeen === undefined || at > lastSeen)) lastSeen = at;
    }
    return lastSeen;
  }

  async reconcile(): Promise<void> {
    // Told by another window that the group dropped a machine: it goes at once, whoever answers here and whatever this window still loads.
    // By its address or by what it is: the machine may be held here under another address than the one that was marked.
    for (const machine of [...this.workspace.machines]) {
      if (machine.coreId === undefined) continue;
      if (!isDropped(machine.id, machine.epoch) && !isMemberDropped(machine.groupId, machine.coreId, machine.epoch)) continue;
      // Under a mark that outlived its hold it goes all the same, but marks no address anew: that would hide the machine, should the group list it, for one more hold.
      await this.#drop(machine, machine.groupId === undefined || !this.#outlived(memberDroppedAt(machine.groupId, machine.coreId)));
    }
    // Remembered machines are still being added: one of them may be the member that looks missing.
    if (!this.workspace.settled) return;
    // Only a machine that has answered about its group speaks here; one still loading neither vouches nor denies.
    const informed = this.workspace.machines.filter((machine) => machine.store.connection === 'ready' && machine.store.client !== null && machine.store.groupKnown);
    if (informed.length === 0) return;

    // What the group brought vouches for nothing: only what was paired by hand says who is in a group.
    // A machine this device's key opens is one of those: every member of its group lets the same key in.
    const anchors = informed.filter((machine) => machine.coreId === undefined);
    await this.#prune(informed, anchors);
    await this.#pruneSigned(anchors);
    await this.#pruneRoutes(informed);
    // A link to one of these later asks nothing: they are this device's own group.
    // Only addresses a key could go to, and that every machine this device's key opens in that group lists:
    // one of them holding an older or a forged roster vouches for nothing on its own.
    const signedAnchors = anchors.filter((machine) => signsFor(machine.id) !== undefined && machine.store.group != null);
    const listed = signedAnchors.flatMap((machine) => machine.store.group!.cores.flatMap((core) => usableAddresses(core.addresses, this.#secure())
      .filter((address) => signedAnchors.every((other) => other.store.group!.id !== machine.store.group!.id
        || other.store.group!.cores.some((listedCore) => listedCore.coreId === core.coreId && usableAddresses(listedCore.addresses, this.#secure()).includes(address))))));
    // Written even empty: a device out of every group follows no link on the word of an old roster.
    rememberGroupAddresses(listed);

    const wanted = new Map<string, Wanted>();
    for (const via of anchors) {
      const group = via.store.group;
      // The fake core has no address to dial and stands for itself.
      if (group === null || via.store.endpointUrl === null) continue;
      for (const core of group.cores) {
        if (core.coreId === group.self || wanted.has(core.coreId)) continue;
        // Two hand-paired machines of one group that disagree: the one that no longer lists it wins.
        if (anchors.some((other) => other.store.group?.id === group.id && !other.store.group.cores.some((listed) => listed.coreId === core.coreId))) continue;
        // The group dropped this admission of the machine: a member still listing it has not caught up.
        // All of them still do once the mark outlived its hold: the machine came back, whatever admission was written.
        if (isMemberDropped(group.id, core.coreId, core.epoch)) {
          if (!this.#outlived(memberDroppedAt(group.id, core.coreId))) continue;
          clearMemberDropped(group.id, core.coreId);
        }
        // An address the group dropped that machine at is not dialled on the word of a member still listing
        // the admission that was dropped: a later admission, the machine having come back, opens it again, as does that hold.
        const addresses = this.#agreed(core.coreId, group.id, anchors).filter((address) => this.#open(address, core.epoch));
        // Held through a member, or anywhere else but an address still open, for an admission dropped at one of its
        // addresses: it goes, its key was for that admission. One a later admission let in stays.
        for (const held of [...this.workspace.machines]) {
          if (held.coreId !== core.coreId || held.groupId !== group.id || addresses.includes(held.id)) continue;
          if (this.#marked(core, held.epoch ?? 0)) await this.#drop(held, false);
        }
        // A member whose roster lists an admission dropped at one of its addresses carries nothing new: the address it
        // dials may be that very one. A route where an entry still sits stands, its admission having passed the line above.
        const listing = anchors.filter((machine) => machine.store.group?.id === group.id);
        const relays = this.#relays(core.coreId, group.id, anchors).filter((url) => {
          const carrier = listing.find((machine) => groupRelayUrl(machine.store.endpointUrl ?? '', core.coreId) === url);
          return (carrier !== undefined && !this.#stale(carrier, core.coreId))
            || this.workspace.machines.some((held) => held.id === url && held.coreId === core.coreId);
        });
        // Nothing left to try for an admission dropped that way: it is let go as a dropped machine is, with nothing shown.
        if (addresses.length === 0 && relays.length === 0 && listing.some((machine) => this.#stale(machine, core.coreId))) continue;
        wanted.set(core.coreId, { core, via, addresses, relays });
      }
    }

    const starting: (Wanted & { upgrade?: Machine })[] = [];
    for (const coreId of Object.keys(this.states)) if (!wanted.has(coreId) && !this.#running.has(coreId)) delete this.states[coreId];
    for (const coreId of this.#routes.keys()) if (!wanted.has(coreId)) this.#routes.delete(coreId);
    for (const [coreId, want] of wanted) {
      const { addresses, relays } = want;
      // A member back with other addresses, or another route to it, is tried within the minute again, not after the longer wait.
      const routes = JSON.stringify([want.core.epoch, want.core.addresses, addresses, relays]);
      if (this.#routes.has(coreId) && this.#routes.get(coreId) !== routes) this.#failures.delete(coreId);
      this.#routes.set(coreId, routes);
      const held = this.workspace.machines.filter((machine) => GroupLinks.coreOf(machine) === coreId);
      let existing = held.find((machine) => machine.store.connection === 'ready') ?? held[0];
      const open = [...addresses, ...relays];
      // Already reached one way: a second entry that strayed has nothing left to find.
      if (existing?.store.connection === 'ready') {
        for (const other of held) if (other !== existing && this.#strayed(other, coreId, open)) await this.#drop(other, false);
      }
      // A key the group handed out for an address the machine no longer gives, or no longer
      // allows now that it has HTTPS, is not sent there again: the machine is reached anew.
      // Through a member, the route stands while that member is one this client was paired with and lists the machine.
      if (existing?.coreId !== undefined && !addresses.includes(existing.id) && !relays.includes(existing.id)) {
        await this.#drop(existing, false);
        existing = undefined;
      }
      // Lost, or still trying a way nobody gives any more: looked for where the roster says, and let go only once found.
      if (existing !== undefined && this.#strayed(existing, coreId, open)) {
        if (!this.#running.has(coreId) && this.#due(coreId)) {
          starting.push({ ...want, upgrade: existing });
        }
        continue;
      }
      if (existing !== undefined && (existing.store.connection !== 'closed' || this.#holdsKey(existing))) {
        if (!this.#running.has(coreId)) delete this.states[coreId];
        // Reached on its own, by a key it kept: should it need a ticket again, it starts from a minute's wait.
        if (existing.store.connection === 'ready' && !relays.includes(existing.id)) this.#failures.delete(coreId);
        // Carried by a member while the machine gives an address this client may use: tried directly
        // a minute after the last try, longer after each that failed, and the member's route given up the moment one answers.
        if (relays.includes(existing.id) && addresses.length > 0 && !this.#running.has(coreId) && this.#due(coreId)) {
          starting.push({ ...want, relays: [], upgrade: existing });
        }
        continue;
      }
      if (this.#running.has(coreId) || !this.#due(coreId)) continue;
      starting.push(want);
    }
    for (const want of starting) {
      // Reconciliation can yield while it drops other routes. Another pass may have tried this member since.
      if (!this.#running.has(want.core.coreId) && this.#due(want.core.coreId)) void this.#connect(want);
    }
  }

  /** Whether a mark made `at` has stood its hold. */
  #outlived(at: number | undefined): boolean {
    return at !== undefined && this.#now() - at >= DROPPED_HOLD_MS;
  }

  /** Whether this address may be dialled for that admission: unmarked, or its mark ended now for having stood its hold. */
  #open(address: string, epoch: number): boolean {
    if (!isDropped(address, epoch)) return true;
    if (!this.#outlived(droppedAt(address))) return false;
    setDropped(address, null);
    return true;
  }

  /**
   * Whether an entry this device's key opens, saved for a member the group lists, leads nowhere. At an address the
   * roster no longer gives, or none this page may open, or a route through a machine long gone, its client retries
   * that one way for good, and nothing else looks for the machine. At one still given, once closed: its client tries
   * no more (no key left for the machine that carried it, say), and the way may have opened since. A machine that
   * refused this device is `#pruneSigned`'s. One that answers and the window's own stay; a machine the group brought
   * is dropped above when it moves, and a machine paired by hand is not touched.
   */
  #strayed(existing: Machine, coreId: string, routes: readonly string[]): boolean {
    const { connection, pairingRequired } = existing.store;
    if (existing.store === this.workspace.primary || connection === 'ready' || signsFor(existing.id) !== coreId) return false;
    return !routes.includes(existing.id) || (connection === 'closed' && !pairingRequired);
  }

  /**
   * Whether a member may be tried now: `UNREACHED_MS` after an attempt that reached nothing; else a minute
   * after its last attempt, doubled by each failure in a row, 15 minutes at most.
   */
  #due(coreId: string): boolean {
    const at = this.#attempts.get(coreId);
    if (at === undefined) return true;
    if (this.#unreached.has(coreId)) return this.#now() - at >= UNREACHED_MS;
    const failures = this.#failures.get(coreId) ?? 0;
    return this.#now() - at >= Math.min(RETRY_MS * 2 ** Math.max(0, failures - 1), RETRY_MAX_MS);
  }

  /**
   * Where a member that gives no address this client may use, or none that
   * answers, is reached instead: through a machine this client was paired
   * with by hand that lists it. They are tried all at once and the first that
   * answers carries it. None once one of those machines no longer lists it.
   */
  #relays(coreId: string, groupId: string, anchors: readonly Machine[]): string[] {
    const listing = anchors.filter((machine) => machine.store.group?.id === groupId);
    // One that no longer lists it has the last word, as for a direct ticket (`#allowed`): the member may have just been removed.
    if (listing.some((machine) => !machine.store.group!.cores.some((listed) => listed.coreId === coreId))) return [];
    // The member dials the addresses its own roster gives, with this client's key. Two that disagree on them:
    // one holds an older roster and may dial an address the machine gave up, so nobody carries the key until they agree.
    // Compared on what a member dials for a client (HTTPS, else numbers; never a name), which is all a carrier may use, in any order.
    const views = new Set(listing.map((machine) => usableAddresses(machine.store.group!.cores.find((listed) => listed.coreId === coreId)!.addresses, false).sort().join(' ')));
    // A member that gives none of those is out of a carrier's reach too: nobody is asked to try.
    if (views.size !== 1 || views.has('')) return [];
    const through = listing.filter((machine) => machine.store.endpointUrl !== null && parseGroupRelayUrl(machine.store.endpointUrl) === null);
    return through.map((machine) => groupRelayUrl(machine.store.endpointUrl!, coreId));
  }

  /**
   * Whether another window recorded the group dropping admission `epoch` of the member listed as `listed`, at one of
   * the addresses listed with it or at a route to it through a hand-paired machine. Each mark ends past its hold, as `#open` reads it.
   */
  #marked(listed: GroupCore, epoch = listed.epoch): boolean {
    const routes = this.workspace.machines.flatMap((machine) => (machine.coreId === undefined && machine.store.endpointUrl !== null
      ? [groupRelayUrl(machine.store.endpointUrl, listed.coreId)] : []));
    return [...new Set([...listed.addresses, ...routes])].some((address) => !this.#open(address, epoch));
  }

  /** Whether this machine lists the member at an admission dropped at one of its addresses: a carrier that has not caught up. */
  #stale(machine: Machine, coreId: string): boolean {
    const listed = machine.store.group?.cores.find((core) => core.coreId === coreId);
    return listed !== undefined && this.#marked(listed);
  }

  /**
   * Where a key for this member may be sent: the addresses every hand-paired
   * machine of that group that lists it allows. One of them holding an older
   * roster must not have a ticket sent to an address the member gave up; until
   * they agree, the member waits. The member itself is the last word: a ticket
   * names its address, and a machine refuses one made for an address it no
   * longer gives.
   */
  #agreed(coreId: string, groupId: string, anchors: readonly Machine[]): string[] {
    const lists = anchors.flatMap((machine) => {
      const group = machine.store.group;
      const core = group?.id === groupId ? group.cores.find((listed) => listed.coreId === coreId) : undefined;
      return core === undefined ? [] : [usableAddresses(core.addresses, this.#secure())];
    });
    return (lists[0] ?? []).filter((address) => lists.every((list) => list.includes(address)));
  }

  /**
   * Drops what the group brought and no longer lists. The voice that counts is
   * a hand-paired machine of the group that brought it, and one is enough: the
   * machine's own roster still lists it after its removal, another machine the
   * group brought may be its accomplice, and a machine of another group knows
   * nothing of this one.
   */
  async #prune(informed: readonly Machine[], anchors: readonly Machine[]): Promise<void> {
    for (const machine of [...this.workspace.machines]) {
      if (machine.coreId === undefined || machine.groupId === undefined) continue;
      const witnesses = anchors.filter((other) => other !== machine && other.store.group?.id === machine.groupId);
      const delisted = witnesses.some((other) => !other.store.group!.cores.some((core) => core.coreId === machine.coreId));
      // Its key was taken away and nobody it could be vouched by is in that group any more: nothing left to reconnect with.
      const orphaned = machine.store.connection === 'closed' && !this.#holdsKey(machine)
        && !informed.some((other) => other !== machine && other.coreId === undefined && other.store.group?.id === machine.groupId);
      if (!delisted && !orphaned) continue;
      await this.#drop(machine, delisted);
    }
  }

  /**
   * A machine this device's key opens that its group no longer lists: another
   * machine the key opens, in that group, has the last word, as for a machine
   * the group brought. Nothing is marked: the key itself opens nothing there
   * once that machine heard of its own removal, and a machine let back in is
   * listed again.
   */
  async #pruneSigned(anchors: readonly Machine[]): Promise<void> {
    const signed = anchors.filter((other) => signsFor(other.id) !== undefined && other.store.group != null);
    for (const machine of [...this.workspace.machines]) {
      const signs = signsFor(machine.id);
      if (signs === undefined) continue;
      const groupId = machine.store.group?.id;
      const listedBy = (other: Machine): boolean => other.store.group!.cores.some((core) => core.coreId === signs);
      // Its own group, as another machine of it says; or, refused there or out of every group by its own word, none of the device's groups lists it.
      // Removed, a machine says it is in no group, to `group.get` or by refusing this device's hello, maybe before the others drop it from their roster.
      // That word is of itself only: a machine that says nothing, offline or not answered yet, is no word of anything.
      const delisted = groupId !== undefined
        ? signed.some((other) => other !== machine && other.store.group!.id === groupId && !listedBy(other))
        : (machine.store.pairingRequired || machine.store.ungrouped) && signed.length > 0 && !signed.some((other) => other !== machine && listedBy(other));
      if (delisted) await this.#drop(machine, false);
    }
  }

  /**
   * A route through a member to a machine that member no longer lists: it refuses or keeps failing for good, and
   * the client behind it retries with no end. A machine that answers on it keeps it, and the window's own stays.
   * With that member away, the route only goes once no key opens the way on it and nobody here lists the machine:
   * listed, `#strayed` replaces it once the machine is found. Nothing is marked: a machine let back in is listed again.
   */
  async #pruneRoutes(informed: readonly Machine[]): Promise<void> {
    for (const machine of [...this.workspace.machines]) {
      if (machine.store.connection === 'ready' || machine.store === this.workspace.primary) continue;
      const relay = parseGroupRelayUrl(machine.id);
      if (relay === null) continue;
      const lists = (other: Machine): boolean => other.store.group?.cores.some((core) => core.coreId === relay.coreId) === true;
      const carrier = informed.find((other) => other.store.endpointUrl === relay.member);
      if (carrier !== undefined ? !lists(carrier) : relayKeyFor(machine.id) === null && !informed.some(lists)) await this.#drop(machine, false);
    }
  }

  /** The machine this window opened on cannot leave the list: its key goes and the window falls back to its own core. */
  /** `gone`: the group dropped it, and its address is marked for every window. Otherwise it only moved, or its key died. */
  async #drop(machine: Machine, gone: boolean): Promise<void> {
    if (machine.store === this.workspace.primary) await this.workspace.dropPrimary(machine.id, gone);
    else await this.workspace.remove(machine.id, gone);
  }

  /** A remembered key reconnects by itself; a machine without one needs a ticket again. */
  #holdsKey(machine: Machine): boolean {
    return readEnvironments().some((env) => env.url === machine.id && (env.token !== '' || env.signs !== undefined));
  }

  /** The hand-paired machines of a group that are connected and have said what their group lists. */
  #anchors(groupId: string): Machine[] {
    return this.workspace.machines.filter((machine) => machine.coreId === undefined && machine.store.connection === 'ready'
      && machine.store.client !== null && machine.store.groupKnown && machine.store.group?.id === groupId);
  }

  /** The agreed addresses of a member as the rosters stand now: none once a hand-paired machine of that group no longer lists it. */
  #allowed(coreId: string, groupId: string): string[] {
    const anchors = this.#anchors(groupId);
    if (anchors.some((machine) => !machine.store.group!.cores.some((listed) => listed.coreId === coreId))) return [];
    return this.#agreed(coreId, groupId, anchors);
  }

  /** The pass that tries an unreached member again `UNREACHED_MS` after its attempt began, without waiting for the minute's. */
  #wake(coreId: string): void {
    if (this.#started === 0) return;
    clearTimeout(this.#wakes.get(coreId));
    const at = this.#attempts.get(coreId) ?? this.#now();
    this.#wakes.set(coreId, setTimeout(() => {
      this.#wakes.delete(coreId);
      if (!document.hidden) void this.reconcile();
    }, Math.max(0, at + UNREACHED_MS - this.#now())));
  }

  /**
   * The first route to a member that answers. Its own addresses are tried first; the members that carry it
   * join `RELAY_HEAD_START_MS` later, or at once when those addresses all failed sooner or there are none.
   * The relay probes still running once a route answered are called off; the probe of its own addresses
   * runs on behind a relay route that won (`Route.direct`) until `held` is aborted. A probe spends nothing:
   * the ticket or the device key goes only to the route taken, after the rosters are checked again.
   */
  async #route(addresses: string[], relays: string[], held: AbortSignal): Promise<Route | null> {
    if (addresses.length === 0 && relays.length === 0) return null;
    const relayOff = new AbortController();
    const probe = async (urls: string[], signal: AbortSignal): Promise<string> => {
      const url = await this.#reach(urls, signal);
      if (url === null) throw new Error('unreachable');
      return url;
    };
    const direct = addresses.length === 0 ? null : probe(addresses, held);
    const tries: Promise<Route>[] = [];
    if (direct !== null) tries.push(direct.then((url) => ({ url, relayed: false })));
    if (relays.length > 0) {
      tries.push((async (): Promise<Route> => {
        if (direct !== null) {
          // Waits out the head start, unless every own address failed before it: then there is nothing to wait for.
          const failed = direct.then(() => new Promise<never>(() => {}), () => undefined);
          await Promise.race([headStart(RELAY_HEAD_START_MS, relayOff.signal), failed]);
        }
        if (relayOff.signal.aborted) throw new Error('called off');
        return { url: await probe(relays, relayOff.signal), relayed: true };
      })());
    }
    try {
      const route = await Promise.any(tries);
      return route.relayed && direct !== null ? { ...route, direct: direct.catch(() => null) } : route;
    } catch {
      return null;
    } finally {
      relayOff.abort();
    }
  }

  async #connect({ core, via: anchor, addresses, relays, upgrade }: Wanted & { upgrade?: Machine }): Promise<void> {
    const coreId = core.coreId;
    this.#running.add(coreId);
    this.#attempts.set(coreId, this.#now());
    // A machine a member carries is reached, whatever a better route does. One that strayed is not.
    const carried = upgrade?.store.connection === 'ready';
    if (!carried) this.states[coreId] = 'connecting';
    let state: GroupLinkState | null = carried ? null : 'unreachable';
    let moved = false;
    // No route answered: nothing was spent, and the member is probed again soon rather than after a longer wait each time.
    let unreached = false;
    // Whether the member is now reached, or is another machine's to reach: the next attempt then waits only the minute.
    let settled = false;
    // Called off once the attempt ends: the probe of its own addresses that kept running behind a relay route.
    const held = new AbortController();
    /**
     * Takes the member at `url`, through the member at `relay` when that is set. False when this route failed and
     * another one may not: the member that carried the probe could not reach the machine, say, or the key or the ticket was refused.
     */
    const take = async (url: string, relay: string | null): Promise<boolean> => {
      try {
        // The ticket comes from the member that carries the client, which is one of the anchors.
        const via = relay === null ? anchor : this.workspace.machines.find((machine) => groupRelayUrl(machine.store.endpointUrl ?? '', coreId) === relay) ?? anchor;
        const client = via.store.client;
        const groupId = via.store.group?.id;
        if (client === null || groupId === undefined) return false;
        // The rosters may have changed while the address was tried: it must still be one every hand-paired machine allows.
        // Another window may also have heard the group drop the member, or this address of it, as `reconcile` reads it.
        // Through a member, the admission is the one that member lists: its ticket is for that one, and the entry keeps it.
        const listed = (): number | undefined => (relay === null ? core.epoch : via.store.group?.cores.find((entry) => entry.coreId === coreId)?.epoch);
        const epoch = listed() ?? core.epoch;
        const gone = (): boolean => (relay === null
          ? !this.#allowed(coreId, groupId).includes(url)
          : !this.#relays(coreId, groupId, this.#anchors(groupId)).includes(url) || this.#stale(via, coreId) || listed() !== epoch)
          || (isMemberDropped(groupId, coreId, epoch) && !this.#outlived(memberDroppedAt(groupId, coreId)))
          || (relay === null && !this.#open(url, core.epoch));
        if (gone()) {
          moved = true;
          return true;
        }
        const sitting = this.workspace.machines.find((machine) => machine.id === withoutTrailingSlashes(url));
        // Once the machine is in at `url`, the way it was held by goes, unless that was this very address.
        const letGo = async (): Promise<void> => {
          if (upgrade !== undefined && upgrade.id !== withoutTrailingSlashes(url) && this.workspace.machines.includes(upgrade)) await this.#drop(upgrade, false);
        };
        const signedVia = signsFor(via.id) !== undefined;
        // A device of the group signs its own way in: no ticket, nothing a member hands over. The machine
        // already at that address is taken over when it holds no key of its own there, the page's own core
        // waiting to be paired included; one this device holds a key for stays as it is.
        // So does a device that saved this very machine under its key at a route that led nowhere, whatever opened the machine that vouches.
        if (signedVia || (upgrade !== undefined && signsFor(upgrade.id) === coreId)) {
          if (sitting !== undefined && sitting.coreId !== coreId && this.#holdsKey(sitting) && signsFor(sitting.id) !== coreId) {
            state = null;
            settled = true;
            return true;
          }
          // Written where the key is read back: an older admission's mark on that address would hide it.
          setDropped(url, null);
          if (await this.workspace.add({ url, token: '', signs: coreId }, core.name, true)) {
            state = null;
            settled = true;
            await letGo();
            return true;
          }
          // Its key no longer opens the machine and the one that vouches was paired another way: that one can still ask for a ticket.
          if (signedVia) return false;
        }
        // A machine paired by hand already sits at that address: it is that machine's to reach, with the key it has.
        if (sitting !== undefined && sitting.coreId !== coreId) {
          state = null;
          settled = true;
          return true;
        }
        // Asked for last: a ticket is good for a minute and for one socket.
        // The ticket names this address: the member refuses one made for an address it no longer gives.
        // Through a member, the ticket names an address of the machine that member reaches it at, which it chooses.
        const { ticket } = await client.call('group.ticket', relay === null ? { coreId, url } : { coreId });
        // Asked again now that the ticket is here: the next line sends it.
        if (gone()) {
          moved = true;
          return true;
        }
        if (await this.workspace.add({ url, token: '', ticket, coreId, groupId, epoch }, core.name, true)) {
          state = null;
          settled = true;
          // A direct route found for a machine a member carried: the carried one goes once the direct one is in, never before.
          await letGo();
          return true;
        }
        return false;
      } catch {
        // The machine that vouches went away, or the member refused: the next pass asks again.
        return false;
      }
    };
    try {
      // Directly when an address answers in time, else through the first member that does, whichever answers first.
      const route = await this.#route(addresses, relays, held.signal);
      if (route === null) {
        if (addresses.length === 0 && relays.length === 0) {
          if (!carried) state = 'insecure';
        } else unreached = true;
        return;
      }
      if (await take(route.url, route.relayed ? route.url : null)) return;
      // The member that carried the probe could not take the client there: its own addresses, should one answer, get their turn.
      const direct = route.direct === undefined ? null : await route.direct;
      if (direct !== null) await take(direct, null);
    } finally {
      held.abort();
      this.#running.delete(coreId);
      if (unreached) this.#unreached.add(coreId);
      else this.#unreached.delete(coreId);
      if (settled) this.#failures.delete(coreId);
      else if (!moved && !unreached) this.#failures.set(coreId, Math.min((this.#failures.get(coreId) ?? 0) + 1, 16));
      if (unreached) this.#wake(coreId);
      // A member left with no route while this ran, a mark another window wrote say, is shown as nothing, as a dropped one is.
      if (state === null || !this.#routes.has(coreId)) delete this.states[coreId];
      else this.states[coreId] = state;
      // The addresses changed under the attempt: the member is reached where they stand now, without
      // the minute's wait. Once a minute at most, or rosters made to flip would have tickets asked for without end.
      const again = this.#again.delete(coreId) && !settled;
      if (moved && this.#now() - (this.#movedAt.get(coreId) ?? -RETRY_MS) >= RETRY_MS) {
        this.#movedAt.set(coreId, this.#now());
        this.#attempts.delete(coreId);
        void this.reconcile();
      } else if (again) {
        // The page came back or the network did while this ran: the reconcile then passed this machine by.
        this.#failures.delete(coreId);
        this.#attempts.delete(coreId);
        void this.reconcile();
      }
    }
  }
}
