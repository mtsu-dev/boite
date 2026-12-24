/** The sockets the group links open to learn who answers, how often they ask, and the routes they hold (`group-links.svelte.ts`). */
import { parseGroupRelayUrl, RPC_PATH, type Group, type GroupCore } from '@boite/contracts';
import { WsClient, type SocketFactory, type SocketLike } from './client';
import { deviceKey } from './device-key';
import { relayKeyFor, signsFor, type Endpoint, type StoredEnvironment } from './endpoint';
import { usableAddresses } from './group-addresses';
import type { Machine, Workspace } from './workspace.svelte';

/** A machine that answered and then failed is asked again no sooner than this; each failure in a row doubles it, up to `RETRY_MAX_MS`. */
export const RETRY_MS = 60_000;
export const RETRY_MAX_MS = 15 * 60_000;
/** The fastest probe pace: a fresh offline streak, and a direct route looked for beside a relay that carries the member. */
export const FAST_PROBE_MS = 30_000;
/** Time between probe rounds, based on how long no route has answered. */
export function offlineProbeDelay(offlineFor: number): number {
  const minute = 60_000;
  if (offlineFor < 10 * minute) return FAST_PROBE_MS;
  if (offlineFor < 6 * 60 * minute) return 2 * minute;
  if (offlineFor < 8 * 60 * minute) return 5 * minute;
  return 10 * minute;
}

/** A member of the group this client means to reach, the machine that told it so, and the routes it may take. */
export interface Wanted {
  core: GroupCore;
  via: Machine;
  /** The group it was read in: `via` may leave it while the pass awaits. */
  groupId: string;
  /** Its own addresses this client may send a key to. */
  addresses: string[];
  /** Relay routes through hand-paired members that list it, tried all at once. */
  relays: string[];
}

export interface MemberRetry {
  coreId: string;
  reconnect?: Machine['store'];
}

/**
 * What an offline wake does to a probe still waiting for an answer: `follow` probes again as soon as it
 * answers nothing (the network, the routes or the window changed under it); `coalesce` lets it stand for
 * the request (opening the member, a sign of life), only restarting the fast pace if it answers nothing.
 */
export type Pending = 'follow' | 'coalesce';

/**
 * What the group gave to reach a machine that one paired by hand reaches too, now that this one answers: the group can
 * give it again at any time. The window's own entry stays, and so does the one on screen.
 */
export function spares(held: readonly Machine[], { primary, active }: Workspace): Machine[] {
  const isGiven = (machine: Machine) => machine.coreId !== undefined || signsFor(machine.id) !== undefined;
  if (!held.some((machine) => machine.store.connection === 'ready' && !isGiven(machine))) return [];
  return held.filter((machine) => isGiven(machine) && machine.store !== primary && machine.store !== active);
}

/** The routes of a member in any order: a roster that only reorders them changes nothing. */
export function routeKey({ core, addresses, relays }: Wanted): string {
  const sorted = (list: readonly string[]) => [...list].sort();
  return JSON.stringify([core.epoch, sorted(core.addresses), sorted(addresses), sorted(relays)]);
}

type Routes = [epoch: number, advertised: string[], direct: string[], relays: string[]];

/** Whether the member has another admission or a new route that the client or a relay can try. */
export function gainsRoute(before: string, after: string): boolean {
  const [oldEpoch, oldAdvertised, oldDirect, oldRelays] = JSON.parse(before) as Routes;
  const [epoch, advertised, direct, relays] = JSON.parse(after) as Routes;
  const adds = (previous: string[], current: string[]) => current.some((route) => !previous.includes(route));
  return epoch !== oldEpoch || adds(oldDirect, direct) || adds(oldRelays, relays)
    || (relays.length > 0 && adds(usableAddresses(oldAdvertised, false), usableAddresses(advertised, false)));
}

/**
 * Whether the machines answering for the group, at least one, all list the member at a later admission than `epoch`
 * (`GroupCore.epoch`): that one ended, its mark heard here or not. One still listing it, or none answering, says nothing.
 */
export function readmitted(witnesses: readonly Machine[], coreId: string, epoch: number): boolean {
  return witnesses.length > 0 && witnesses.every((machine) => machine.store.group?.cores.some((listed) => listed.coreId === coreId && listed.epoch > epoch) === true);
}

/** A key the group brought for a plain HTTP address: at start it waits for a hand-paired machine to have its say. */
export function holdsBack(entry: StoredEnvironment): boolean {
  return entry.coreId !== undefined && entry.url.startsWith('http://');
}

/** How long one address is given to open a socket. */
const PROBE_MS = 4000;
/**
 * A member's own addresses are tried alone this long before the members that carry it join the race, so a
 * direct route that answers in time spends nothing on a relay. A direct socket opens in tens of milliseconds
 * on a LAN or a tailnet (76 ms at most over HTTPS, 2026-12-01); 1.2 s also covers the four round trips of a
 * TLS socket on a 300 ms mobile link, and comes well before `PROBE_MS` gives up on a blackholed address.
 */
export const RELAY_HEAD_START_MS = 1200;
/**
 * A machine paired by hand whose socket opened is on: its answer is waited for this long from the
 * question, a slow start included, before a held key is used as it was left.
 */
const ANSWER_WAIT_MS = 15_000;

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
export function askGroup(endpoint: Endpoint, patience: number, socket: SocketFactory): Promise<Group | null | undefined> {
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

/**
 * Resolves with `url` once a WebSocket opens on it. No hello is sent: the socket only proves the address answers.
 * Through a member, it opens nothing past that member, which dials the machine only on a hello. `signal` calls it
 * off: the socket closes and it rejects.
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

export async function firstReachable(addresses: string[], signal?: AbortSignal): Promise<string | null> {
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
    if (signal.aborted) return resolve();
    const timer = setTimeout(done, ms);
    signal.addEventListener('abort', done, { once: true });
  });
}

/** The way a member answered: one of its own addresses, or a relay route through a member that lists it. */
export interface Route {
  url: string;
  relayed: boolean;
  /**
   * With a relay route, the probe of the member's own addresses, still running: a member that accepts the
   * probe may still fail to reach the machine once the hello comes, and these addresses then get their turn.
   */
  direct?: Promise<string | null>;
}

/**
 * The first route to a member that answers. Its own addresses are tried first; the members that carry it
 * join `RELAY_HEAD_START_MS` later, or at once when those addresses all failed sooner or there are none.
 * The relay probes still running once a route answered are called off, and so are its other own addresses once one
 * answered; the probe of its own addresses runs on behind a relay route that won (`Route.direct`) until `held` is aborted,
 * which calls off the whole race. A probe spends nothing:
 * the ticket or the device key goes only to the route taken, after the rosters are checked again.
 * `reach` is `firstReachable`, or what a test puts in its place.
 */
export async function firstRoute(reach: (urls: string[], signal: AbortSignal) => Promise<string | null>, addresses: string[], relays: string[], held: AbortSignal): Promise<Route | null> {
  if (addresses.length === 0 && relays.length === 0) return null;
  const relayOff = new AbortController();
  // The probe of its own addresses: called off with `held`, or as soon as one of them answered, which leaves the others nothing to do.
  const directOff = new AbortController();
  const stop = (): void => directOff.abort();
  // `held` calls the whole race off: no relay probe starts after it, the head start over or not.
  const off = (): void => { stop(); relayOff.abort(); };
  held.addEventListener('abort', off, { once: true });
  if (held.aborted) off();
  const probe = async (urls: string[], signal: AbortSignal): Promise<string> => {
    const url = await reach(urls, signal);
    if (url === null) throw new Error('unreachable');
    return url;
  };
  const direct = addresses.length === 0 ? null : probe(addresses, directOff.signal);
  // One of its own addresses answered, whether it won or runs on behind a relay: the others have nothing left to do.
  void direct?.then(stop, () => undefined);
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
