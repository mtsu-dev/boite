/** The sockets the group links open to learn who answers (`group-links.svelte.ts`). */
import { parseGroupRelayUrl, RPC_PATH, type Group } from '@boite/contracts';
import { WsClient, type SocketFactory, type SocketLike } from './client';
import { deviceKey } from './device-key';
import { relayKeyFor, type Endpoint } from './endpoint';

/** How long one address is given to open a socket. */
const PROBE_MS = 4000;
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

/** Resolves with `url` once a WebSocket opens on it. No hello is sent: the socket only proves the address answers. */
function opens(url: string): Promise<string> {
  return new Promise((resolve, reject) => {
    let socket: WebSocket;
    try {
      socket = new WebSocket(url.replace(/^http/, 'ws') + RPC_PATH);
    } catch (error) {
      reject(error instanceof Error ? error : new Error(String(error)));
      return;
    }
    const settle = (ok: boolean): void => {
      clearTimeout(timer);
      socket.onopen = socket.onerror = socket.onclose = null;
      try { socket.close(); } catch { /* never opened */ }
      if (ok) resolve(url);
      else reject(new Error('unreachable'));
    };
    const timer = setTimeout(() => settle(false), PROBE_MS);
    socket.onopen = () => settle(true);
    socket.onerror = () => settle(false);
    socket.onclose = () => settle(false);
  });
}

export async function firstReachable(addresses: string[]): Promise<string | null> {
  try {
    return await Promise.any(addresses.map(opens));
  } catch {
    return null;
  }
}
