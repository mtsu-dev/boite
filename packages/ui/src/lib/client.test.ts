import { describe, expect, test, vi } from 'vitest';
import { createHash, generateKeyPairSync, sign } from 'node:crypto';
import { PROTOCOL_VERSION, RPC_CHUNK_MARK, RPC_MAX_FRAME_BYTES, RpcCloseCode, RpcErrorCode, deviceRevokedInput, type CoreInfo } from '@boite/contracts';
import { deviceKey } from './device-key';
import { RpcFailure, WsClient, readyAgain, wasDropped, type SocketLike } from './client';
import { frameStream } from './remote-browser-stream';
import { wasClosed } from './rpc-error';
import { CUT_UNSAID_MS } from './ws-client-cut';
import { STEADY_MS, defaultBackoff, openDeadline, rpcUrl, streamUrl, watchAbsence, watchWake } from './ws-client-utils';

const CORE: CoreInfo = {
  version: '2.0.0-beta.1',
  protocolVersion: PROTOCOL_VERSION,
  os: 'windows',
  channel: 'stable',
  pid: 99,
  startedAt: 0,
  endpoint: { host: '127.0.0.1', port: 8777 },
  dataDir: 'C:\\boite2',
  trace: { os: 'windows', mode: 'events', note: 'exact' }
};

/** A core that answers a call asking for `progress` in slices, as every core since 2026-10-05 does. */
const SLICING: CoreInfo = { ...CORE, features: { chunkedAnswers: true } };

interface Frame {
  id?: number;
  method?: string;
  params?: Record<string, unknown>;
}

class FakeSocket implements SocketLike {
  sent: string[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: SocketLike['onclose'] = null;
  onerror: (() => void) | null = null;
  closed = false;

  send(data: string): void {
    this.sent.push(data);
  }

  close(code?: number, reason?: string): void {
    this.closed = true;
    this.onclose?.({ code, reason });
  }

  open(): void {
    this.onopen?.();
  }

  receive(frame: unknown): void {
    this.onmessage?.({ data: JSON.stringify(frame) });
  }

  frame(index: number): Frame {
    const raw = this.sent[index];
    if (raw === undefined) throw new Error(`no frame at ${index}`);
    return JSON.parse(raw) as Frame;
  }
}

function take(sockets: FakeSocket[], index: number): FakeSocket {
  const socket = sockets[index];
  if (!socket) throw new Error(`no socket at ${index}`);
  return socket;
}

/** A socket factory that keeps every socket it makes in `sockets`, oldest first. */
function collect(sockets: FakeSocket[]): () => FakeSocket {
  return () => {
    const socket = new FakeSocket();
    sockets.push(socket);
    return socket;
  };
}

/** A client whose sockets land in `sockets`, oldest first; `backoff` left out keeps the default. */
function withSockets(url: string, token: string, backoff?: number): { client: WsClient; sockets: FakeSocket[] } {
  const sockets: FakeSocket[] = [];
  const socketFactory = collect(sockets);
  const client = backoff === undefined
    ? new WsClient({ url, token, socketFactory })
    : new WsClient({ url, token, backoff: () => backoff, socketFactory });
  return { client, sockets };
}

/** Connects `client` through its first socket, the core answering the hello as `principal`. */
async function handshake(client: WsClient, sockets: FakeSocket[], principal: string, core = CORE): Promise<FakeSocket> {
  void client.connect();
  const first = take(sockets, 0);
  first.open();
  first.receive({ id: first.frame(0).id, result: { core, principal } });
  await client.connect();
  return first;
}

function connected(): { client: WsClient; socket: FakeSocket; urls: string[] } {
  const sockets: FakeSocket[] = [];
  const urls: string[] = [];
  const client = new WsClient({
    url: 'http://127.0.0.1:8777',
    token: 'secret',
    socketFactory: (target) => {
      urls.push(target);
      const socket = new FakeSocket();
      sockets.push(socket);
      return socket;
    },
    reconnect: false
  });
  void client.connect().catch(() => undefined);
  return { client, socket: take(sockets, 0), urls };
}

describe('reconnect timing', () => {
  test('the backoff grows from a sixth of a second to 10 s, no wait longer than what was waited before it, with 20 % jitter either way', () => {
    const waits = Array.from({ length: 12 }, (_, attempt) => defaultBackoff(attempt, () => 0.5));
    expect(waits.slice(0, 4)).toEqual([167, 250, 375, 563]);
    expect(waits.at(-1)).toBe(10_000);
    // 188 ms of `quickRetry` first: from the second try on, a machine that comes back is tried again sooner than it was away.
    waits.reduce((away, wait, attempt) => { if (attempt > 0) expect(wait).toBeLessThan(away); return away + wait; }, 188);
    expect(defaultBackoff(1, () => 0)).toBe(200);
    expect(defaultBackoff(11, () => 1)).toBe(12_000);
  });

  test('an attempt gets 10 s, then 20 s, then 30 s to answer, and a return to the page starts again at 10 s', async () => {
    expect([0, 1, 2, 5].map(openDeadline)).toEqual([10_000, 20_000, 30_000, 30_000]);
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'secret', 0);
    try {
      const first = client.connect().catch((error: Error) => error.message);
      await vi.advanceTimersByTimeAsync(10_000);
      expect(await first).toBe('connection did not answer within 10 seconds');
      await vi.advanceTimersByTimeAsync(1);
      expect(sockets).toHaveLength(2);
      await vi.advanceTimersByTimeAsync(19_000);
      expect(take(sockets, 1).closed).toBe(false);
      await vi.advanceTimersByTimeAsync(1_000);
      expect(take(sockets, 1).closed).toBe(true);
      await vi.advanceTimersByTimeAsync(1);
      expect(sockets).toHaveLength(3);

      // Back in the app while the third attempt waits out its 30 s: a fresh socket with 10 s.
      void client.resume().catch(() => undefined);
      expect(take(sockets, 2).closed).toBe(true);
      expect(sockets).toHaveLength(4);
      await vi.advanceTimersByTimeAsync(9_999);
      expect(take(sockets, 3).closed).toBe(false);
      await vi.advanceTimersByTimeAsync(1);
      expect(take(sockets, 3).closed).toBe(true);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('offline, a remote client keeps retrying on its backoff, and the online event retries at once', async () => {
    vi.useFakeTimers();
    const online = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    const { client, sockets } = withSockets('https://core.test', 'secret', 5_000);
    try {
      void client.connect().catch(() => undefined);
      take(sockets, 0).close();
      // A browser that says offline is often wrong: the next attempt is not parked.
      await vi.advanceTimersByTimeAsync(4_999);
      expect(sockets).toHaveLength(1);
      await vi.advanceTimersByTimeAsync(1);
      expect(sockets).toHaveLength(2);
      expect(client.state).toBe('connecting');

      online.mockReturnValue(true);
      void client.resume().catch(() => undefined);
      expect(sockets).toHaveLength(3);
    } finally { online.mockRestore(); client.close(); vi.useRealTimers(); }
  });

  test('a ready socket that closes is tried again within 250 ms, a failed retry waits the backoff, and a host dropping in a loop backs off', async () => {
    vi.useFakeTimers();
    const random = vi.spyOn(Math, 'random').mockReturnValue(0.5);
    const { client, sockets } = withSockets('http://127.0.0.1:8777', 'secret');
    try {
      const first = await handshake(client, sockets, 'owner');
      await vi.advanceTimersByTimeAsync(60_000);
      first.close();
      // 125 to 250 ms at random, 188 at the middle: not the backoff's first step.
      await vi.advanceTimersByTimeAsync(187);
      expect(sockets).toHaveLength(1);
      await vi.advanceTimersByTimeAsync(1);
      expect(sockets).toHaveLength(2);
      // That attempt counted: when it fails, the next waits the backoff's second step.
      take(sockets, 1).close();
      await vi.advanceTimersByTimeAsync(249);
      expect(sockets).toHaveLength(2);
      await vi.advanceTimersByTimeAsync(1);
      expect(sockets).toHaveLength(3);
      // Ready, then gone 5 s later: a host that drops in a loop waits the backoff, longer at each drop.
      const third = take(sockets, 2);
      third.open();
      third.receive({ id: third.frame(0).id, result: { core: CORE, principal: 'owner' } });
      await vi.advanceTimersByTimeAsync(5_000);
      third.close();
      await vi.advanceTimersByTimeAsync(249);
      expect(sockets).toHaveLength(3);
      await vi.advanceTimersByTimeAsync(1);
      expect(sockets).toHaveLength(4);
      const fourth = take(sockets, 3);
      fourth.open();
      fourth.receive({ id: fourth.frame(0).id, result: { core: CORE, principal: 'owner' } });
      await vi.advanceTimersByTimeAsync(0);
      fourth.close();
      await vi.advanceTimersByTimeAsync(374);
      expect(sockets).toHaveLength(4);
      await vi.advanceTimersByTimeAsync(1);
      expect(sockets).toHaveLength(5);
    } finally { random.mockRestore(); client.close(); vi.useRealTimers(); }
  });

  /** A client ready for longer than a flap, then its link gone: `back` lets its next socket in. */
  async function cutOff() {
    const { client, sockets } = withSockets('http://127.0.0.1:8777', 'secret');
    const first = await handshake(client, sockets, 'owner');
    const opening = client.call('threads.subscribe', { threadId: 'thr_open' });
    first.receive({ id: first.frame(1).id, result: {} });
    await opening;
    await vi.advanceTimersByTimeAsync(STEADY_MS);
    first.onclose?.({ code: 1006 });
    const back = async () => {
      await vi.advanceTimersByTimeAsync(250);
      const second = take(sockets, 1);
      second.open();
      second.receive({ id: second.frame(0).id, result: { core: CORE, principal: 'owner' } });
      return second;
    };
    return { client, first, sockets, back };
  }
  /** What became of a call: null while nobody answered it. */
  const settled = (call: Promise<unknown>) => {
    const seen: { answer: unknown; failure: unknown } = { answer: null, failure: null };
    call.then(answer => { seen.answer = answer; }, (failure: unknown) => { seen.failure = failure; });
    return seen;
  };

  test('what is asked during a cut nobody was told of goes out once, in its order, when the link is back', async () => {
    vi.useFakeTimers();
    try {
      const { client, first, sockets, back } = await cutOff();
      client.onState(state => { if (state === 'ready') void client.call('providers.list', {}).catch(() => undefined); });
      const done = settled(client.call('threads.archive', { threadId: 'thr_a', archived: true }));
      const opened = settled(client.call('threads.get', { threadId: 'thr_b', open: { previous: 'thr_open' } }));
      const second = await back();
      await vi.advanceTimersByTimeAsync(CUT_UNSAID_MS * 2);
      // The conversation left is followed again before the open that leaves it, and the reload reads what the click changed.
      expect(second.sent.map(raw => (JSON.parse(raw) as Frame).method)).toEqual(['hello', 'threads.subscribe', 'threads.archive', 'threads.get', 'providers.list']);
      expect([first.sent.length, sockets.length]).toEqual([2, 2]);
      expect([done, opened]).toEqual([{ answer: null, failure: null }, { answer: null, failure: null }]);
      second.receive({ id: second.frame(2).id, result: { id: 'thr_a' } });
      await vi.advanceTimersByTimeAsync(0);
      expect(done).toEqual({ answer: { id: 'thr_a' }, failure: null });
      client.close();
    } finally { vi.useRealTimers(); }
  });

  test('what is given up while it waits for the link never goes out', async () => {
    vi.useFakeTimers();
    try {
      const { client, back } = await cutOff();
      const stop = new AbortController();
      const photo = settled(client.call('attachments.upload', { attachment: { kind: 'image', name: 'a.png', mimeType: 'image/png', data: 'AAAA' } }, { signal: stop.signal }));
      stop.abort();
      const second = await back();
      await vi.advanceTimersByTimeAsync(0);
      expect(second.sent.map(raw => (JSON.parse(raw) as Frame).method)).toEqual(['hello', 'threads.subscribe']);
      expect(photo.failure).toBeInstanceOf(Error);
      client.close();
    } finally { vi.useRealTimers(); }
  });

  test('once the cut is said, what waited is refused, and what is asked after is refused at once', async () => {
    vi.useFakeTimers();
    try {
      const { client, sockets } = await cutOff();
      const waiting = settled(client.call('threads.archive', { threadId: 'thr_a', archived: true }));
      await vi.advanceTimersByTimeAsync(CUT_UNSAID_MS - 1);
      expect(waiting.failure).toBeNull();
      await vi.advanceTimersByTimeAsync(1);
      expect(wasClosed(waiting.failure)).toBe(true);
      await expect(client.call('threads.list', {})).rejects.toSatisfy(wasClosed);
      expect(sockets.slice(1).every(socket => socket.sent.length === 0)).toBe(true);
      client.close();
    } finally { vi.useRealTimers(); }
  });

  test('a client never ready, or closed on purpose, refuses at once, and closing refuses what waited', async () => {
    vi.useFakeTimers();
    try {
      const fresh = withSockets('http://127.0.0.1:8777', 'secret').client;
      await expect(fresh.call('threads.list', {})).rejects.toSatisfy(wasClosed);
      fresh.connect().catch(() => undefined);
      await expect(fresh.call('threads.list', {})).rejects.toSatisfy(wasClosed);
      const { client } = await cutOff();
      const waiting = settled(client.call('threads.list', {}));
      client.close();
      await Promise.resolve(); await Promise.resolve(); await Promise.resolve();
      expect(wasClosed(waiting.failure)).toBe(true);
      await expect(client.call('threads.list', {})).rejects.toSatisfy(wasClosed);
    } finally { vi.useRealTimers(); }
  });

  test('a reconnection keeps how each failed attempt ended: before the socket opened, at its deadline, or after it opened', async () => {
    vi.useFakeTimers();
    const random = vi.spyOn(Math, 'random').mockReturnValue(0.5);
    const { client, sockets } = withSockets('https://core.test', 'secret', 0);
    const answer = (socket: FakeSocket) => { socket.open(); socket.receive({ id: socket.frame(0).id, result: { core: CORE, principal: 'session' } }); };
    try {
      await handshake(client, sockets, 'session');
      expect(client.outage).toBeNull();
      take(sockets, 0).close();
      await vi.advanceTimersByTimeAsync(0);
      expect(sockets).toHaveLength(2);
      // A name that does not resolve: the socket fails at once, never open.
      await vi.advanceTimersByTimeAsync(30);
      take(sockets, 1).close();
      await vi.advanceTimersByTimeAsync(1);
      // A machine that lets the socket in and drops it before the hello is answered.
      take(sockets, 2).open();
      await vi.advanceTimersByTimeAsync(400);
      take(sockets, 2).close();
      await vi.advanceTimersByTimeAsync(1);
      // A path that loses every packet: nothing until the deadline.
      await vi.advanceTimersByTimeAsync(30_000);
      expect(take(sockets, 3).closed).toBe(true);
      await vi.advanceTimersByTimeAsync(1);
      answer(take(sockets, 4));
      await vi.advanceTimersByTimeAsync(0);
      expect(client.state).toBe('ready');
      expect(client.outage).toEqual({ attempts: 3, beforeOpen: 1, timedOut: 1, afterOpen: 1, fastestMs: 30, hidden: 0, offline: 0 });
      // The next drop that comes back at once has no failed attempt to tell.
      take(sockets, 4).close();
      await vi.advanceTimersByTimeAsync(250);
      answer(take(sockets, 5));
      await vi.advanceTimersByTimeAsync(0);
      expect(client.state).toBe('ready');
      expect(client.outage).toBeNull();
    } finally { random.mockRestore(); client.close(); vi.useRealTimers(); }
  });

  test('offline, a loopback client keeps retrying: its core is on this machine', async () => {
    vi.useFakeTimers();
    const online = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    const { client, sockets } = withSockets('http://127.0.0.1:8777', 'secret', 1_000);
    try {
      void client.connect().catch(() => undefined);
      take(sockets, 0).close();
      await vi.advanceTimersByTimeAsync(1_000);
      expect(sockets).toHaveLength(2);
    } finally { online.mockRestore(); client.close(); vi.useRealTimers(); }
  });
});

describe('rpcUrl', () => {
  test('points at the RPC path over ws', () => {
    expect(rpcUrl('http://127.0.0.1:8777')).toBe('ws://127.0.0.1:8777/rpc');
    expect(rpcUrl('https://box.local/')).toBe('wss://box.local/rpc');
  });
});

describe('streamUrl', () => {
  test('puts a path the core answered under the address of the core, a relay route included', () => {
    expect(streamUrl('http://127.0.0.1:8777', '/browser-stream/abc')).toBe('ws://127.0.0.1:8777/browser-stream/abc');
    expect(streamUrl('https://box.local/group-relay/core-2/', '/browser-stream/abc')).toBe('wss://box.local/group-relay/core-2/browser-stream/abc');
  });
});

test('a stream keeps the current viewer width through a slow ticket request and socket handshake', async () => {
  const sockets: FrameTransport[] = [];
  class FrameTransport extends FakeSocket {
    static OPEN = 1;
    static CONNECTING = 0;
    readyState = 0;
    binaryType = '';
    constructor(_url: string) { super(); sockets.push(this); }
    override open() { this.readyState = 1; super.open(); }
    override close() { this.readyState = 3; super.close(); }
  }
  vi.useFakeTimers(); vi.stubGlobal('WebSocket', FrameTransport);
  const client = new WsClient({ url: 'https://core.test', token: 'test' });
  let answer!: (value: { path: string }) => void, width = 1200;
  const pending = new Promise<{ path: string }>(resolve => { answer = resolve; });
  const call = vi.spyOn(client, 'call').mockReturnValue(pending);
  const stream = frameStream({ client, threadId: 'thread', maxWidth: () => width,
    page() {}, frame() {}, lost() {}, failed() {}, pull() {} });
  try {
    expect(call).toHaveBeenCalledWith('browser.remoteStream', { threadId: 'thread', maxWidth: 1200 });
    width = 400; stream.resized();
    await vi.advanceTimersByTimeAsync(200);
    answer({ path: '/browser-stream/ticket' });
    await vi.advanceTimersByTimeAsync(0);
    expect(sockets).toHaveLength(1);
    expect(sockets[0]!.sent).toEqual([]);
    width = 600; stream.resized();
    await vi.advanceTimersByTimeAsync(200);
    sockets[0]!.open();
    expect(sockets[0]!.sent.map(text => JSON.parse(text))).toEqual([
      { type: 'size', maxWidth: 400 }, { type: 'size', maxWidth: 600 },
    ]);
    stream.stop();
    expect(sockets[0]!.closed).toBe(true);
    const abandoned = client.frames('/browser-stream/abandoned');
    abandoned.send(JSON.stringify({ type: 'size', maxWidth: 800 }));
    abandoned.close(); sockets[1]!.open();
    expect(sockets[1]!.sent).toEqual([]);
  } finally {
    stream.stop(); client.close(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals();
  }
});

describe('WsClient', () => {
  test('the hello measures how far the core clock runs ahead, from the middle of its round trip', async () => {
    vi.useFakeTimers({ now: 1_000_000 });
    const { client, socket } = connected();
    try {
      socket.open();
      await vi.advanceTimersByTimeAsync(0);
      const sent = Date.now();
      await vi.advanceTimersByTimeAsync(400);
      // The core read its clock 11 s ahead, halfway through the 400 ms trip.
      socket.receive({ id: socket.frame(0).id, result: { core: { ...CORE, now: sent + 200 + 11_000 }, principal: 'owner' } });
      await client.connect();
      expect(client.clockOffset).toBe(11_000);
      // Back from sleep the device set its clock right on the same socket: the probe's hello measures again.
      const heard: number[] = [];
      client.onClockOffset((offset) => heard.push(offset));
      vi.setSystemTime(Date.now() + 11_000);
      const resumed = client.resume();
      await vi.advanceTimersByTimeAsync(0);
      socket.receive({ id: socket.frame(1).id, result: { core: { ...CORE, now: Date.now() + 300 }, principal: 'owner' } });
      await resumed;
      expect(socket.closed).toBe(false);
      expect(client.clockOffset).toBe(300);
      expect(heard).toEqual([300]);
      // A hello held behind an upload comes back 3 s later, held the whole way out: an odd trip that long cannot place the core's clock.
      const late = client.resume();
      await vi.advanceTimersByTimeAsync(0);
      const probed = Date.now();
      await vi.advanceTimersByTimeAsync(3_001);
      socket.receive({ id: socket.frame(2).id, result: { core: { ...CORE, now: probed + 3_001 + 300 }, principal: 'owner' } });
      await late;
      expect(client.clockOffset).toBe(300);
      expect(heard).toEqual([300]);
      // The same slow trip after the device's clock fell 8 s behind: a shift larger than half the trip still counts.
      vi.setSystemTime(Date.now() - 8_000);
      const behind = client.resume();
      await vi.advanceTimersByTimeAsync(0);
      const again = Date.now();
      await vi.advanceTimersByTimeAsync(3_000);
      socket.receive({ id: socket.frame(3).id, result: { core: { ...CORE, now: again + 2_900 + 8_300 }, principal: 'owner' } });
      await behind;
      expect(client.clockOffset).toBe(9_700);
      expect(heard).toEqual([300, 9_700]);
      // Another slow trip, held on the way back this time, reads 6900: both guesses are 1.5 s wide, so neither replaces the other.
      const back = client.resume();
      await vi.advanceTimersByTimeAsync(0);
      const third = Date.now();
      await vi.advanceTimersByTimeAsync(3_000);
      socket.receive({ id: socket.frame(4).id, result: { core: { ...CORE, now: third + 100 + 8_300 }, principal: 'owner' } });
      await back;
      expect(client.clockOffset).toBe(9_700);
      expect(heard).toEqual([300, 9_700]);
    } finally { client.close(); vi.useRealTimers(); }
    const old = connected();
    try {
      old.socket.open();
      old.socket.receive({ id: old.socket.frame(0).id, result: { core: CORE, principal: 'owner' } });
      await old.client.connect();
      expect(old.client.clockOffset).toBe(0);
    } finally { old.client.close(); }
  });

  test('a silent RPC expires without resending it, and a probe the core answers keeps the connection', async () => {
    vi.useFakeTimers();
    const { client, socket } = connected();
    try {
      socket.open();
      socket.receive({ id: socket.frame(0).id, result: { core: CORE, principal: 'owner' } });
      await client.connect();
      let failure: unknown;
      const pending = client.call('turns.start', { threadId: 'thread', prompt: 'once' }).catch(error => { failure = error; });
      await vi.advanceTimersByTimeAsync(120_000);
      expect(failure).toBeInstanceOf(RpcFailure);
      expect((failure as Error).message).toContain('timed out');
      // Never resent; the timeout asks the socket whether anything is still there.
      expect(socket.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'turns.start', 'hello']);
      socket.receive({ id: socket.frame(2).id, result: { core: CORE, principal: 'owner' } });
      await vi.advanceTimersByTimeAsync(20_000);
      expect(client.state).toBe('ready');
      expect(socket.closed).toBe(false);
      await pending;
      // A late response cannot settle a subsequent request with another id.
      socket.receive({ id: socket.frame(1).id, result: {} });
      const next = client.call('projects.list', {});
      socket.receive({ id: socket.frame(3).id, result: [] });
      expect(await next).toEqual([]);
      expect(vi.getTimerCount()).toBe(0);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('a call that times out on a dead socket replaces the socket', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('http://127.0.0.1:8777', 'secret', 0);
    try {
      const first = await handshake(client, sockets, 'owner');
      const pending = client.call('turns.start', { threadId: 'thread', prompt: 'once' }).catch((error: Error) => error.message);
      await vi.advanceTimersByTimeAsync(120_000 + 15_000);
      expect(await pending).toContain('timed out');
      expect(first.closed).toBe(true);
      await vi.advanceTimersByTimeAsync(1);
      expect(sockets).toHaveLength(2);
      expect(client.state).toBe('connecting');
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('a remote socket that goes silent is probed, then replaced when nothing comes back', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'session', 1_000);
    const states: string[] = [];
    client.onState((state) => states.push(state));
    try {
      const first = await handshake(client, sockets, 'session');

      await vi.advanceTimersByTimeAsync(11_999);
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello']);
      await vi.advanceTimersByTimeAsync(1);
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'hello']);
      // The core reads nothing of a probe's params: no credential goes with it.
      expect(Object.keys(first.frame(1).params ?? {}).sort()).toEqual(['client', 'protocolVersion']);
      expect(client.state).toBe('ready');
      await vi.advanceTimersByTimeAsync(10_000);
      expect(first.closed).toBe(true);
      expect(states).toEqual(['connecting', 'ready', 'connecting']);
      // The probe already waited its deadline: the new socket opens with no wait.
      await vi.advanceTimersByTimeAsync(0);
      expect(sockets).toHaveLength(2);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('a call the socket lost is marked dropped, and one the app closed is not', async () => {
    const { client, sockets } = withSockets('https://core.test', 'session', 60_000);
    const first = await handshake(client, sockets, 'session');
    const lost = client.call('threads.list', {}).catch((error: unknown) => error);
    first.close();
    expect(wasDropped(await lost)).toBe(true);
    expect(await readyAgain(client, 10)).toBe(false);

    void client.resume().catch(() => undefined);
    const second = take(sockets, 1);
    second.open();
    const back = readyAgain(client);
    second.receive({ id: second.frame(0).id, result: { core: CORE, principal: 'session' } });
    expect(await back).toBe(true);
    const closed = client.call('threads.list', {}).catch((error: unknown) => error);
    client.close();
    expect(wasDropped(await closed)).toBe(false);
    expect(await readyAgain(client)).toBe(false);
  });

  test('going offline asks a remote socket at once and stops saying connected when it stays silent', async () => {
    vi.useFakeTimers();
    const online = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
    const { client, sockets } = withSockets('https://core.test', 'session', 1_000);
    try {
      const first = await handshake(client, sockets, 'session');

      online.mockReturnValue(false);
      client.offline();
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'hello']);
      await vi.advanceTimersByTimeAsync(4_000);
      expect(first.closed).toBe(true);
      expect(client.state).toBe('connecting');
      // Offline or not, a probe that failed tries again with no wait; the backoff paces what follows.
      await vi.advanceTimersByTimeAsync(0);
      expect(sockets).toHaveLength(2);

      // A socket that answers the question keeps the connection.
      online.mockReturnValue(true);
      const second = take(sockets, 1);
      second.open();
      second.receive({ id: second.frame(0).id, result: { core: CORE, principal: 'session' } });
      await client.connect();
      client.offline();
      second.receive({ id: second.frame(1).id, result: { core: CORE, principal: 'session' } });
      await vi.advanceTimersByTimeAsync(4_000);
      expect(second.closed).toBe(false);
      expect(client.state).toBe('ready');
    } finally { online.mockRestore(); client.close(); vi.useRealTimers(); }
  });

  test('a remote call asks for its answer in slices, and slices arriving for 45 s keep the socket', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'session', 1_000);
    try {
      const socket = await handshake(client, sockets, 'session', SLICING);
      let outcome = '';
      void client.call('threads.list', {}).then(() => { outcome = 'answered'; }, (error: Error) => { outcome = error.message; });
      const request = JSON.parse(socket.sent[1]!) as { id: number; progress?: boolean };
      expect(request.progress).toBe(true);

      // A slow link: one slice every 9 s, the answer whole after 45 s.
      const body = JSON.stringify({ jsonrpc: '2.0', id: request.id, result: [] });
      const parts = [body.slice(0, 10), body.slice(10, 20), body.slice(20, 30), body.slice(30, 40), body.slice(40)];
      for (const part of parts) {
        await vi.advanceTimersByTimeAsync(9_000);
        socket.onmessage?.({ data: `${RPC_CHUNK_MARK}${JSON.stringify({ id: request.id, bytes: new TextEncoder().encode(part).length, total: new TextEncoder().encode(body).length })}\n${part}` });
      }
      await vi.advanceTimersByTimeAsync(0);
      expect(outcome).toBe('answered');
      expect(socket.closed).toBe(false);
      // The one opened beside it while nothing came is let go.
      expect(sockets.slice(1).every(other => other.closed)).toBe(true);
      // Slices are frames: the probe the call took with it, if any, was answered by them.
      expect(client.state).toBe('ready');
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('a half-open remote socket carrying a call is replaced 22 s after its last frame, not after the call times out', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'session', 1_000);
    try {
      const first = await handshake(client, sockets, 'session', SLICING);
      let failure: unknown = null;
      void client.call('threads.list', {}).catch((error: unknown) => { failure = error; });
      // An event a second later: the socket was heard after the call, which waits on.
      await vi.advanceTimersByTimeAsync(1_000);
      first.receive({ method: 'core.log', params: { level: 'info', message: 'tick', at: 1 } });

      await vi.advanceTimersByTimeAsync(11_999);
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'threads.list']);
      await vi.advanceTimersByTimeAsync(1);
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'threads.list', 'hello']);
      expect(first.closed).toBe(false);
      await vi.advanceTimersByTimeAsync(10_000);
      expect(first.closed).toBe(true);
      expect(client.state).toBe('connecting');
      // Dropped, not timed out: the store resends a prompt it carried once the machine is back.
      expect(wasDropped(failure)).toBe(true);
      await vi.advanceTimersByTimeAsync(1_000);
      expect(sockets).toHaveLength(2);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('a call sent in the millisecond of the last frame still probes a socket that then stays silent', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'session', 1_000);
    try {
      const first = await handshake(client, sockets, 'session', SLICING);
      // Same instant as the hello's answer: the clock cannot tell them apart, the frame count can.
      void client.call('threads.list', {}).catch(() => undefined);
      await vi.advanceTimersByTimeAsync(3_000);
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'threads.list', 'hello']);
      await vi.advanceTimersByTimeAsync(10_000);
      expect(first.closed).toBe(true);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('a probe waits behind a large upload at 32 KiB/s, and an answer that lands meanwhile keeps the socket', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'session', 1_000);
    try {
      const first = await handshake(client, sockets, 'session', SLICING);
      await vi.advanceTimersByTimeAsync(1_000);
      // A prompt with 2 MiB of picture on a slow uplink: the core reads its hello only after it.
      let outcome = '';
      void client.call('turns.start', { threadId: 'thr_far', prompt: 'x'.repeat(2 * 1024 * 1024) }).then(() => { outcome = 'answered'; }, (error: Error) => { outcome = error.message; });
      await vi.advanceTimersByTimeAsync(3_000);
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'turns.start', 'hello']);
      // 10 s and 64 s for the upload: still waiting at 70 s.
      await vi.advanceTimersByTimeAsync(70_000);
      expect(first.closed).toBe(false);
      first.receive({ id: first.frame(1).id, result: { id: 'trn_far' } });
      await vi.advanceTimersByTimeAsync(0);
      expect(outcome).toBe('answered');
      expect(sockets).toHaveLength(1);
      await vi.advanceTimersByTimeAsync(20_000);
      expect(first.closed).toBe(false);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('a call that hears nothing for 3 s on a remote socket probes it, so a dead link shows within 13 s', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'session', 1_000);
    try {
      const first = await handshake(client, sockets, 'session', SLICING);
      // Busy a moment ago: a call goes alone.
      const quick = client.call('threads.list', {});
      first.receive({ id: first.frame(1).id, result: [] });
      await quick;
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'threads.list']);

      // The link dies a second later, and the user opens a conversation there.
      await vi.advanceTimersByTimeAsync(1_000);
      let failure: unknown = null;
      void client.call('threads.get', { threadId: 'thr_far' }).catch((error: unknown) => { failure = error; });
      void client.call('permissions.list', {}).catch(() => undefined);
      await vi.advanceTimersByTimeAsync(2_999);
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'threads.list', 'threads.get', 'permissions.list']);
      await vi.advanceTimersByTimeAsync(1);
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'threads.list', 'threads.get', 'permissions.list', 'hello']);
      await vi.advanceTimersByTimeAsync(9_999);
      expect(first.closed).toBe(false);
      await vi.advanceTimersByTimeAsync(1);
      expect(first.closed).toBe(true);
      expect(client.state).toBe('connecting');
      expect(wasDropped(failure)).toBe(true);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('a core that answers in one frame: a call whose answer takes 45 s to arrive keeps its socket and resolves', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'session', 1_000);
    try {
      const socket = await handshake(client, sockets, 'session');
      let outcome = '';
      void client.call('threads.list', {}).then(() => { outcome = 'answered'; }, (error: Error) => { outcome = error.message; });

      // Nothing arrives for 45 s: the answer is one frame still downloading.
      await vi.advanceTimersByTimeAsync(45_000);
      expect(socket.closed).toBe(false);
      expect(client.state).toBe('ready');
      expect(socket.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'threads.list']);
      socket.receive({ id: socket.frame(1).id, result: [] });
      await vi.advanceTimersByTimeAsync(0);
      expect(outcome).toBe('answered');
      expect(sockets).toHaveLength(1);

      // Idle again, the socket is probed as before.
      await vi.advanceTimersByTimeAsync(25_000);
      expect(socket.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'threads.list', 'hello']);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('a core that answers in one frame: a half-open socket carrying a call is replaced once that call times out', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'session', 1_000);
    try {
      const first = await handshake(client, sockets, 'session');
      let failure = '';
      void client.call('threads.list', {}).catch((error: Error) => { failure = error.message; });

      await vi.advanceTimersByTimeAsync(119_999);
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'threads.list']);
      expect(first.closed).toBe(false);
      await vi.advanceTimersByTimeAsync(1);
      expect(failure).toContain('timed out');
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'threads.list', 'hello']);
      await vi.advanceTimersByTimeAsync(2_000);
      expect(sockets).toHaveLength(2);
      expect(first.closed).toBe(false);
      await vi.advanceTimersByTimeAsync(8_000);
      expect(first.closed).toBe(true);
      expect(client.state).toBe('connecting');
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('a remote socket that keeps receiving is never probed, and a loopback one never at all', async () => {
    vi.useFakeTimers();
    const run = async (url: string, chatty: boolean): Promise<string[]> => {
      const { client, sockets } = withSockets(url, 'secret');
      const socket = await handshake(client, sockets, 'owner');
      for (let second = 0; second < 120; second += 1) {
        if (chatty && second % 10 === 0) socket.receive({ method: 'core.log', params: { level: 'info', message: 'tick', at: second } });
        await vi.advanceTimersByTimeAsync(1_000);
      }
      const methods = socket.sent.map(raw => JSON.parse(raw).method as string);
      expect(socket.closed).toBe(false);
      expect(sockets).toHaveLength(1);
      client.close();
      return methods;
    };
    try {
      expect(await run('https://core.test', true)).toEqual(['hello']);
      expect(await run('http://127.0.0.1:8777', false)).toEqual(['hello']);
    } finally { vi.useRealTimers(); }
  });

  test('a remote socket is asked after 48 seconds while nobody uses the page, before its core asks, and soon once somebody does', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'secret');
    try {
      const socket = await handshake(client, sockets, 'owner');
      const asked = () => socket.sent.length - 1;
      document.documentElement.toggleAttribute('data-at-rest', true);
      await vi.advanceTimersByTimeAsync(47_000);
      expect(asked()).toBe(0);
      await vi.advanceTimersByTimeAsync(2_000);
      expect(asked()).toBe(1);
      socket.receive({ id: socket.frame(1).id, result: { core: CORE, principal: 'owner' } });
      await vi.advanceTimersByTimeAsync(20_000);
      expect(asked()).toBe(1);
      document.documentElement.removeAttribute('data-at-rest');
      await vi.advanceTimersByTimeAsync(12_000);
      expect(asked()).toBe(2);
    } finally { document.documentElement.removeAttribute('data-at-rest'); client.close(); vi.useRealTimers(); }
  });

  test('a synchronous send failure does not leave a pending request or timer', async () => {
    vi.useFakeTimers();
    const { client, socket } = connected();
    try {
      socket.open();
      socket.receive({ id: socket.frame(0).id, result: { core: CORE, principal: 'owner' } });
      await client.connect();
      socket.send = () => { throw new Error('socket send failed'); };
      await expect(client.call('projects.list', {})).rejects.toThrow('socket send failed');
      expect(vi.getTimerCount()).toBe(0);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('a frame over the core limit is refused before it leaves, and the connection keeps working', async () => {
    const { client, socket } = connected();
    try {
      socket.open();
      socket.receive({ id: socket.frame(0).id, result: { core: CORE, principal: 'owner' } });
      await client.connect();
      const prompt = 'x'.repeat(RPC_MAX_FRAME_BYTES);
      let failure: unknown;
      await client.call('turns.start', { threadId: 'thread', prompt }).catch((error) => { failure = error; });
      expect(failure).toBeInstanceOf(RpcFailure);
      expect((failure as RpcFailure).code).toBe(RpcErrorCode.InvalidParams);
      expect((failure as Error).message).toBe('turns.start is 16 MB, over the 16 MB the core reads in one frame');
      expect(socket.sent).toHaveLength(1);
      expect(client.state).toBe('ready');

      const next = client.call('projects.list', {});
      socket.receive({ id: socket.frame(1).id, result: [] });
      expect(await next).toEqual([]);
    } finally { client.close(); }
  });

  test('a close for a frame too big says so to every call it drops', async () => {
    const { client, socket } = connected();
    socket.open();
    socket.receive({ id: socket.frame(0).id, result: { core: CORE, principal: 'owner' } });
    await client.connect();
    const pending = client.call('threads.list', {}).catch((error: Error) => error.message);
    socket.close(1009);
    expect(await pending).toBe('the core refused a frame over 16 MB and closed the connection');
  });

  test('a close for too many long requests says which limit it was', async () => {
    const { client, socket } = connected();
    socket.open();
    socket.receive({ id: socket.frame(0).id, result: { core: CORE, principal: 'owner' } });
    await client.connect();
    const pending = client.call('threads.list', {}).catch((error: Error) => error.message);
    socket.close(1009, 'No more than 2 long requests may come at a time.');
    expect(await pending).toBe('the core closed the connection: No more than 2 long requests may come at a time.');
  });

  test('resuming replaces a half-open socket without replaying a pending prompt', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'session');
    try {
      const connecting = client.connect();
      const first = take(sockets, 0);
      first.open();
      first.receive({ id: first.frame(0).id, result: { core: CORE, principal: 'session' } });
      await connecting;
      const pending = client.call('turns.start', { threadId: 'thread', prompt: 'once' }).catch(error => error);
      const resumed = client.resume();
      // The probe gets nothing back within its deadline.
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'turns.start', 'hello']);
      await vi.advanceTimersByTimeAsync(4_000);
      expect(first.closed).toBe(true);
      const second = take(sockets, 1);
      second.open();
      second.receive({ id: second.frame(0).id, result: { core: CORE, principal: 'session' } });
      await resumed;
      expect(await pending).toBeInstanceOf(Error);
      expect(second.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello']);
      client.close();
      await client.resume();
      expect(sockets).toHaveLength(2);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test.each([false, true])('a page return while a machine is being connected does not fail that connection: it ends as the new socket does (hello already sent: %s)', async (sent) => {
    const { client, sockets } = withSockets('http://127.0.0.1:8777', 'key');
    const outcome = (connecting: Promise<CoreInfo>) => connecting.then((core) => core.pid, (error: Error) => error.message);
    const connecting = outcome(client.connect());
    const first = take(sockets, 0);
    if (sent) first.open();
    // The browser hid the page and showed it again: the socket out may be dead, so another one opens.
    void client.resume().catch(() => undefined);
    expect([sockets.length, first.closed]).toEqual([2, true]);
    // And once more before that one answered.
    if (sent) take(sockets, 1).open();
    void client.resume().catch(() => undefined);
    const last = take(sockets, 2);
    last.open();
    last.receive({ id: last.frame(0).id, result: { core: CORE, principal: 'owner' } });
    expect(await connecting).toBe(CORE.pid);
    client.close();

    // Refused or closed after such a return, the connection still says so.
    const refused = withSockets('http://127.0.0.1:8777', 'key');
    const ending = outcome(refused.client.connect());
    void refused.client.resume().catch(() => undefined);
    const refusing = take(refused.sockets, 1);
    refusing.open();
    refusing.receive({ id: refusing.frame(0).id, error: { code: RpcErrorCode.Unauthorized, message: 'wrong key' } });
    expect(await ending).toBe('wrong key');
    refused.client.close();
    const closed = withSockets('http://127.0.0.1:8777', 'key');
    const stopping = outcome(closed.client.connect());
    void closed.client.resume().catch(() => undefined);
    closed.client.close();
    expect(await stopping).toBe('connection replaced');
  });

  test('resuming on a socket that answers keeps it, and the call it carries', async () => {
    const { client, sockets } = withSockets('https://core.test', 'session');
    const states: string[] = [];
    client.onState((state) => states.push(state));
    const connecting = client.connect();
    const first = take(sockets, 0);
    first.open();
    first.receive({ id: first.frame(0).id, result: { core: CORE, principal: 'session' } });
    await connecting;
    const pending = client.call('threads.compact', { threadId: 'thread' });
    const resumed = client.resume();
    first.receive({ id: first.frame(2).id, result: { core: CORE, principal: 'session' } });
    await resumed;
    first.receive({ id: first.frame(1).id, result: { ok: true } });
    expect(await pending).toEqual({ ok: true });
    expect(first.closed).toBe(false);
    expect(sockets).toHaveLength(1);
    expect(states).toEqual(['connecting', 'ready']);
    client.close();
  });
  test('back after 30 s away with a dead socket: a new socket opens beside the probe and is ready in one handshake', async () => {
    vi.useFakeTimers({ now: 1_000_000 });
    const { client, sockets } = withSockets('https://core.test', 'session', 60_000);
    const states: string[] = [];
    client.onState((state) => states.push(state));
    try {
      const first = await handshake(client, sockets, 'session', SLICING);
      const subscribed = client.call('threads.subscribe', { threadId: 'thr_open' });
      first.receive({ id: first.frame(1).id, result: { ok: true } });
      await subscribed;
      const pending = client.call('turns.start', { threadId: 'thr_open', prompt: 'once' }).catch((error: unknown) => error);

      const started = Date.now();
      const resumed = client.resume(30_000);
      // The old socket is asked, and a new one is on its way at the same instant.
      expect(first.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'threads.subscribe', 'turns.start', 'hello']);
      expect(sockets).toHaveLength(2);
      // A second signal of the same return joins the race: never two candidates.
      void client.resume(30_000);
      await client.wake();
      expect(sockets).toHaveLength(2);
      const second = take(sockets, 1);
      await vi.advanceTimersByTimeAsync(50);
      second.open();
      expect(second.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello']);
      // The core answers the new hello 50 ms later, its clock 5 s ahead; the old socket never answers.
      await vi.advanceTimersByTimeAsync(50);
      second.receive({ id: second.frame(0).id, result: { core: { ...SLICING, now: Date.now() - 25 + 5_000 }, principal: 'session' } });
      await resumed;
      expect(Date.now() - started).toBe(100);
      expect(client.state).toBe('ready');
      expect(states).toEqual(['connecting', 'ready', 'connecting', 'ready']);
      expect(first.closed).toBe(true);
      // The old socket's calls fail as after any resume, marked dropped so the store asks again.
      const failure = await pending;
      expect((failure as Error).message).toBe('connection resumed; check the conversation before resending');
      expect(wasDropped(failure)).toBe(true);
      expect(client.clockOffset).toBe(5_000);
      // The new socket follows what the old one did, and carries the calls from now on.
      expect(second.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'threads.subscribe']);
      const next = client.call('projects.list', {});
      second.receive({ id: second.frame(2).id, result: [] });
      expect(await next).toEqual([]);
      await vi.advanceTimersByTimeAsync(10_000);
      expect(sockets).toHaveLength(2);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('back after 30 s away with a socket that answers: the new socket closes and nothing is torn down', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'session', 60_000);
    const states: string[] = [];
    client.onState((state) => states.push(state));
    try {
      const first = await handshake(client, sockets, 'session', SLICING);
      const pending = client.call('threads.compact', { threadId: 'thread' });
      const resumed = client.resume(30_000);
      const second = take(sockets, 1);
      second.open();
      first.receive({ id: first.frame(2).id, result: { core: SLICING, principal: 'session' } });
      expect(await resumed).toBeUndefined();
      expect(second.closed).toBe(true);
      // Its hello answered late changes nothing.
      second.receive({ id: second.frame(0).id, result: { core: SLICING, principal: 'session' } });
      first.receive({ id: first.frame(1).id, result: { ok: true } });
      expect(await pending).toEqual({ ok: true });
      expect(first.closed).toBe(false);
      expect(states).toEqual(['connecting', 'ready']);
      await vi.advanceTimersByTimeAsync(5_000);
      expect(sockets).toHaveLength(2);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('back after 30 s away, the old socket silent and the new one slow: the old goes at the probe deadline and the new one is the reconnect', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'session', 60_000);
    try {
      const first = await handshake(client, sockets, 'session', SLICING);
      const resumed = client.resume(30_000);
      const second = take(sockets, 1);
      await vi.advanceTimersByTimeAsync(4_000);
      expect(first.closed).toBe(true);
      expect(client.state).toBe('connecting');
      expect(sockets).toHaveLength(2);
      second.open();
      second.receive({ id: second.frame(0).id, result: { core: SLICING, principal: 'session' } });
      await resumed;
      expect(client.state).toBe('ready');
      expect(sockets).toHaveLength(2);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('back after less than 8 s, or to a loopback core, only the probe asks: no new socket', async () => {
    vi.useFakeTimers();
    try {
      for (const [url, away] of [['https://core.test', 7_999], ['http://127.0.0.1:8777', 30_000]] as const) {
        const { client, sockets } = withSockets(url, 'session', 60_000);
        const first = await handshake(client, sockets, 'session');
        const resumed = client.resume(away);
        expect(sockets).toHaveLength(1);
        await vi.advanceTimersByTimeAsync(4_000);
        expect(first.closed).toBe(true);
        expect(sockets).toHaveLength(2);
        client.close();
        await resumed.catch(() => undefined);
      }
    } finally { vi.useRealTimers(); }
  });

  test('a page in sight through a system sleep is told how long it slept, by a timer that stops while it is hidden', async () => {
    vi.useFakeTimers();
    let slept = 0;
    const clock = vi.spyOn(performance, 'now').mockImplementation(() => Date.now() - slept);
    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
    const woke: number[] = [];
    let stop = (): void => undefined;
    try {
      stop = watchWake((away) => woke.push(away));
      await vi.advanceTimersByTimeAsync(10_000);
      expect(woke).toEqual([]);
      // The lid closes for 30 s: the wall clock moves on, the page's own clock and its timers do not.
      slept += 30_000;
      vi.setSystemTime(Date.now() + 30_000);
      await vi.advanceTimersByTimeAsync(1_000);
      expect(woke).toEqual([30_000]);
      // A 4 s jump is a clock correction or a busy tab, not a sleep.
      slept += 4_000;
      vi.setSystemTime(Date.now() + 4_000);
      await vi.advanceTimersByTimeAsync(1_000);
      expect(woke).toEqual([30_000]);
      visibility.mockReturnValue('hidden');
      document.dispatchEvent(new Event('visibilitychange'));
      expect(vi.getTimerCount()).toBe(0);
      visibility.mockReturnValue('visible');
      document.dispatchEvent(new Event('visibilitychange'));
      expect(vi.getTimerCount()).toBe(1);
      stop();
      expect(vi.getTimerCount()).toBe(0);
    } finally { stop(); clock.mockRestore(); visibility.mockRestore(); vi.useRealTimers(); }
  });

  test('a page back from the back-forward cache ends its absence, so the next one counts from its own hide', () => {
    vi.useFakeTimers();
    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
    const back: number[] = [];
    const stop = watchAbsence((away) => back.push(away));
    const hide = (): void => { visibility.mockReturnValue('hidden'); document.dispatchEvent(new Event('visibilitychange')); };
    const show = (): void => { visibility.mockReturnValue('visible'); document.dispatchEvent(new Event('visibilitychange')); };
    try {
      hide();
      vi.setSystemTime(Date.now() + 20_000);
      // Restored from the cache: the page comes back by `pageshow` alone.
      visibility.mockReturnValue('visible');
      window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
      vi.setSystemTime(Date.now() + 5_000);
      hide();
      vi.setSystemTime(Date.now() + 1_000);
      show();
      // A 1 s absence only probes; counted from the first hide it would be 26 s and race a new socket.
      expect(back).toEqual([20_000, 1_000]);
      // A `pageshow` that is not a restore is the first load, not a return.
      window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: false }));
      expect(back).toEqual([20_000, 1_000]);
    } finally { stop(); visibility.mockRestore(); vi.useRealTimers(); }
  });

  test('hello is the first frame, and it carries the token and the device', async () => {
    const sockets: FakeSocket[] = [];
    const client = new WsClient({
      url: 'http://127.0.0.1:8777',
      token: 'secret',
      clientName: 'shell',
      version: '2.0.0-beta.1',
      device: () => 'office-pc',
      socketFactory: collect(sockets),
      reconnect: false
    });
    const connecting = client.connect();
    const live = take(sockets, 0);

    expect(live.sent).toHaveLength(0);
    live.open();

    const hello = live.frame(0);
    expect(hello.method).toBe('hello');
    expect(hello.params).toEqual({
      token: 'secret',
      protocolVersion: PROTOCOL_VERSION,
      client: { name: 'shell', version: '2.0.0-beta.1', device: 'office-pc' },
      accepts: ['thread.load', 'thread.progress', 'composer.revision', 'answer.paced']
    });

    live.receive({ jsonrpc: '2.0', id: hello.id, result: { core: CORE, principal: 'owner' } });
    await expect(connecting).resolves.toEqual(CORE);
    expect(client.state).toBe('ready');
    expect(client.core).toEqual(CORE);
    expect(client.principal).toBe('owner');
  });

  test('a client given no version says the release the build defined, not a literal', async () => {
    // A version the repository never had: a literal left in client.ts could not match it.
    const setup = (globalThis as { __BOITE_VERSION__?: string }).__BOITE_VERSION__;
    vi.resetModules();
    vi.stubGlobal('__BOITE_VERSION__', '9.8.7-nightly.20991231.1');
    try {
      const { WsClient: Fresh } = await import('./client');
      const sockets: FakeSocket[] = [];
      // QuotaApp and the group links open clients this way.
      const client = new Fresh({
        url: 'http://127.0.0.1:8777',
        token: 'secret',
        socketFactory: collect(sockets),
        reconnect: false
      });
      void client.connect().catch(() => {});
      const live = take(sockets, 0);
      live.open();
      const hello = live.frame(0) as { params: { client: { version: string } } };
      expect(hello.params.client.version).toBe('9.8.7-nightly.20991231.1');
      client.close();
    } finally {
      vi.stubGlobal('__BOITE_VERSION__', setup);
      vi.resetModules();
    }
  });

  test('a grant goes out on the first hello, and the session that comes back is the token from then on', async () => {
    const sockets: FakeSocket[] = [];
    const stored: { id: string; token: string }[] = [];
    const client = new WsClient({
      url: 'http://127.0.0.1:8777',
      token: '',
      grant: 'one-time',
      onSession: (session) => stored.push(session),
      socketFactory: collect(sockets),
      backoff: () => 0
    });
    void client.connect().catch(() => undefined);
    const first = take(sockets, 0);
    first.open();
    expect(first.frame(0).params).toMatchObject({ grant: 'one-time' });
    expect(first.frame(0).params).not.toHaveProperty('token');
    first.receive({
      jsonrpc: '2.0',
      id: first.frame(0).id,
      result: { core: CORE, principal: 'session', session: { id: 'ses-1', token: 'minted' } }
    });
    await Promise.resolve();
    expect(client.principal).toBe('session');
    expect(stored).toEqual([{ id: 'ses-1', token: 'minted' }]);

    // The reconnect says hello with the minted token, never with the grant again.
    first.close();
    await new Promise((resolve) => setTimeout(resolve, 5));
    const second = take(sockets, 1);
    second.open();
    expect(second.frame(0).params).toMatchObject({ token: 'minted' });
    expect(second.frame(0).params).not.toHaveProperty('grant');
    client.close();
  });

  test('a key is taken only from a core that was shown a grant: one handed back to a plain token is ignored', async () => {
    const sockets: FakeSocket[] = [];
    const stored: { id: string; token: string }[] = [];
    const client = new WsClient({
      url: 'http://192.0.2.1:8777',
      token: 'held',
      onSession: (session) => stored.push(session),
      socketFactory: collect(sockets),
      reconnect: false
    });
    const connecting = client.connect();
    const socket = take(sockets, 0);
    socket.open();
    socket.receive({ jsonrpc: '2.0', id: socket.frame(0).id, result: { core: CORE, principal: 'owner', session: { id: 'ses-9', token: 'unasked' } } });
    await connecting;
    expect(stored).toEqual([]);
    client.close();
  });

  test('through another member, its key goes on the hello that opens each socket, read anew, and on no other frame', async () => {
    const sockets: FakeSocket[] = [];
    const urls: string[] = [];
    let relayKey: string | null = 'key-for-m2';
    const client = new WsClient({
      url: 'https://m2.example/group/relay/' + 'f'.repeat(64),
      token: 'key-for-pc',
      relay: () => relayKey,
      backoff: () => 0,
      socketFactory: (target) => {
        urls.push(target);
        const socket = new FakeSocket();
        sockets.push(socket);
        return socket;
      }
    });
    const connecting = client.connect();
    const first = take(sockets, 0);
    // The socket opens under the relay route.
    expect(urls[0]).toBe('wss://m2.example/group/relay/' + 'f'.repeat(64) + '/rpc');
    first.open();
    expect(first.frame(0).params).toMatchObject({ token: 'key-for-pc', relay: 'key-for-m2' });
    first.receive({ id: first.frame(0).id, result: { core: CORE, principal: 'session' } });
    await connecting;
    // A liveness hello on the open socket goes to the machine at the end: no key of m2's on it.
    void client.resume().catch(() => undefined);
    expect(first.frame(1).method).toBe('hello');
    expect(first.frame(1).params?.['relay']).toBeUndefined();
    first.receive({ id: first.frame(1).id, result: { core: CORE, principal: 'session' } });
    // The next socket reads the key as it stands then.
    relayKey = 'renewed';
    first.close(1006);
    await new Promise((resolve) => setTimeout(resolve, 5));
    const second = take(sockets, 1);
    second.open();
    expect(second.frame(0).params).toMatchObject({ relay: 'renewed' });
    second.receive({ id: second.frame(0).id, result: { core: CORE, principal: 'session' } });
    // No longer paired with m2: the hello, which carries the key for the machine at the end, goes nowhere, and no socket follows.
    relayKey = null;
    second.close(1006);
    await new Promise((resolve) => setTimeout(resolve, 5));
    const third = take(sockets, 2);
    third.open();
    expect(third.sent).toEqual([]);
    expect(third.closed).toBe(true);
    await new Promise((resolve) => setTimeout(resolve, 5));
    expect(sockets).toHaveLength(3);
    expect(client.state).toBe('closed');
    client.close();
  });

  test('a key the caller refuses is not used: the client closes instead of going on with it', async () => {
    const sockets: FakeSocket[] = [];
    const client = new WsClient({
      url: 'http://192.0.2.1:8777',
      token: '',
      ticket: 'one-time',
      // The machine was dropped by its group while this ticket was being exchanged.
      onSession: () => false,
      socketFactory: collect(sockets)
    });
    const connecting = client.connect();
    const socket = take(sockets, 0);
    socket.open();
    socket.receive({ jsonrpc: '2.0', id: socket.frame(0).id, result: { core: CORE, principal: 'owner', session: { id: 'ses-9', token: 'late' } } });
    await expect(connecting).rejects.toThrow('left its group');
    expect(socket.closed).toBe(true);
    await new Promise((resolve) => setTimeout(resolve, 5));
    expect(sockets).toHaveLength(1);
  });

  test('a ticket the caller no longer accepts is never sent: the hello does not go, and the client closes', async () => {
    const sockets: FakeSocket[] = [];
    let accepted = true;
    const client = new WsClient({
      url: 'http://192.0.2.1:8777',
      token: '',
      ticket: 'one-time',
      // The admission or the route the ticket was issued for ended while the socket opened.
      acceptTicket: () => accepted,
      socketFactory: collect(sockets)
    });
    const connecting = client.connect();
    const socket = take(sockets, 0);
    accepted = false;
    socket.open();
    await expect(connecting).rejects.toThrow('left its group');
    expect([socket.sent, socket.closed]).toEqual([[], true]);
    await new Promise((resolve) => setTimeout(resolve, 5));
    expect(sockets).toHaveLength(1);
  });

  test.each(['wake', 'resume', 'connect'] as const)('an explicit %s asks again just before its hello: refused by then, that socket goes unheard and nothing of its making sends another', async (how) => {
    const sockets: FakeSocket[] = [];
    let wait = 60_000;
    const client = new WsClient({ url: 'http://192.0.2.1:8777', token: 'key', socketFactory: collect(sockets), backoff: () => wait });
    // Waiting out its backoff, or closed: a Reconnect press opens it through `connect`.
    if (how !== 'connect') {
      void client.connect().catch(() => undefined);
      take(sockets, 0).close(1006);
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
    let allowed = true;
    const admit = vi.fn(() => allowed);
    const opening = how === 'wake' ? client.wake(admit) : how === 'resume' ? client.resume(0, admit) : client.connect(admit);
    // The group's rosters moved while the socket opened; a retry, were one scheduled, would go at once.
    allowed = false;
    wait = 0;
    const late = take(sockets, sockets.length - 1), opened = sockets.length;
    late.open();
    await expect(opening).rejects.toThrow('no longer reached this way');
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect([late.sent, late.closed, client.state, sockets.length - opened, admit.mock.calls.length]).toEqual([[], true, 'closed', 0, 1]);
    // A later open asks what its own caller asks: nothing here.
    void client.connect().catch(() => undefined);
    const next = take(sockets, opened);
    next.open();
    expect([next.frame(0).method, admit.mock.calls.length]).toEqual(['hello', 1]);
    client.close();
  });

  test.each(['wake', 'connect', 'resume'] as const)('an explicit %s joins the socket already opening without restarting it: its check comes before that hello and each retry until ready, never after', async (how) => {
    const sockets: FakeSocket[] = [];
    const client = new WsClient({ url: 'http://192.0.2.1:8777', token: 'key', socketFactory: collect(sockets), backoff: () => 0 });
    void client.connect().catch(() => undefined);
    const admit = vi.fn(() => true);
    void (how === 'wake' ? client.wake(admit) : how === 'connect' ? client.connect(admit) : client.resume(0, admit)).catch(() => undefined);
    // A wake or a Reconnect joins the attempt out; a page return starts it again, as it always did.
    const first = take(sockets, how === 'resume' ? 1 : 0);
    expect([sockets.length, first.closed]).toEqual([how === 'resume' ? 2 : 1, false]);
    first.open();
    expect([first.frame(0).method, admit.mock.calls.length]).toEqual(['hello', 1]);
    // The hello goes unanswered: the retry before ready asks again.
    first.close(1006);
    await vi.waitFor(() => expect(sockets.length).toBe(how === 'resume' ? 3 : 2));
    const retry = take(sockets, sockets.length - 1);
    retry.open();
    expect(admit).toHaveBeenCalledTimes(2);
    retry.receive({ id: retry.frame(0).id, result: { core: CORE, principal: 'owner' } });
    await vi.waitFor(() => expect(client.state).toBe('ready'));
    // An established session lost: its own retries are as they were, unasked.
    retry.close(1006);
    await vi.waitFor(() => expect(sockets.length).toBe(how === 'resume' ? 4 : 3), { timeout: 2_000 });
    take(sockets, sockets.length - 1).open();
    expect([take(sockets, sockets.length - 1).frame(0).method, admit.mock.calls.length]).toEqual(['hello', 2]);
    client.close();
  });

  test.each(['refused before its hello', 'silent past its deadline'] as const)('a socket the client let go, %s, whose close lands only once a new one is opening, leaves the new one the client\'s', async (how) => {
    const sockets: FakeSocket[] = [];
    const client = new WsClient({ url: 'http://192.0.2.1:8777', token: 'key', socketFactory: collect(sockets), openDeadline: () => (how === 'silent past its deadline' ? 20 : 10_000) });
    const first = client.connect(how === 'refused before its hello' ? () => false : undefined);
    const old = take(sockets, 0);
    // As a browser does: close() asks, and the close event comes later.
    old.close = () => { old.closed = true; };
    old.open();
    await expect(first).rejects.toThrow();
    expect(old.closed).toBe(true);
    // Reconnect pressed before the browser reports the old socket closed: asked nothing, its open owes the refused check nothing.
    const second = client.connect();
    const next = take(sockets, 1);
    next.open();
    // The close event lands now, on whatever handler the old socket still has.
    old.onclose?.({ code: 1000 });
    next.receive({ id: next.frame(0).id, result: { core: CORE, principal: 'owner' } });
    await expect(second).resolves.toEqual(CORE);
    void client.call('projects.list', {}).catch(() => undefined);
    expect([client.state, next.frame(1).method, sockets.length]).toEqual(['ready', 'projects.list', 2]);
    client.close();
  });

  test('the client\'s own retry, from a socket it lost by itself, still asks nothing and comes as it did', async () => {
    const sockets: FakeSocket[] = [];
    const client = new WsClient({ url: 'http://192.0.2.1:8777', token: 'key', socketFactory: collect(sockets), backoff: () => 0 });
    void client.connect().catch(() => undefined);
    take(sockets, 0).close(1006);
    await vi.waitFor(() => expect(sockets).toHaveLength(2));
    expect(client.state).toBe('connecting');
    client.close();
  });

  test('closing a pending open releases its check for the next connection', async () => {
    const { client, sockets } = withSockets('http://192.0.2.1:8777', 'key');
    const admit = vi.fn(() => true);
    try {
      const opening = client.connect(admit);
      client.close();
      await expect(opening).rejects.toThrow();
      void client.connect().catch(() => undefined);
      const next = take(sockets, 1);
      next.open();
      expect(next.frame(0).method).toBe('hello');
      expect(admit).not.toHaveBeenCalled();
    } finally {
      client.close();
    }
  });

  test('a retry of an explicit open that failed before its hello still checks the route', async () => {
    const { client, sockets } = withSockets('http://192.0.2.1:8777', 'key', 0);
    let allowed = true;
    try {
      const opening = client.connect(() => allowed);
      take(sockets, 0).close(1006);
      await expect(opening).rejects.toThrow('connection closed');
      allowed = false;
      await vi.waitFor(() => expect(sockets).toHaveLength(2));
      const retry = take(sockets, 1);
      retry.open();
      expect([retry.sent, retry.closed, client.state]).toEqual([[], true, 'closed']);
    } finally {
      client.close();
    }
  });

  test('a device key joins under its system and browser, and the hello still says what the device is', async () => {
    const device = await deviceKey();
    const sockets: FakeSocket[] = [];
    const client = new WsClient({
      url: 'http://192.0.2.1:8777', token: '', grant: 'one-time',
      signer: { key: async () => device, coreId: null },
      device: () => 'phone', deviceName: () => 'Android · Chrome',
      socketFactory: collect(sockets), backoff: () => 0
    });
    try {
      void client.connect().catch(() => undefined);
      sockets[0]!.open();
      await vi.waitFor(() => expect(sockets[0]!.sent).toHaveLength(1));
      expect(sockets[0]!.frame(0).params).toMatchObject({ grant: 'one-time', device: { name: 'Android · Chrome' }, client: { device: 'phone' } });
    } finally {
      client.close();
    }
  });

  test('a grant hello whose answer is lost is retried with the same grant and nonce', async () => {
    const sockets: FakeSocket[] = [];
    const stored: { id: string; token: string }[] = [];
    const client = new WsClient({
      url: 'http://192.0.2.1:8777',
      token: '',
      grant: 'one-time',
      onSession: (session) => stored.push(session),
      socketFactory: collect(sockets),
      backoff: () => 0
    });
    void client.connect().catch(() => undefined);
    const first = take(sockets, 0);
    first.open();
    const nonce = first.frame(0).params?.['nonce'];
    expect(nonce).toMatch(/^[0-9a-f]{32}$/);
    // The socket dies before the answer carrying the session arrives.
    first.close();
    await new Promise((resolve) => setTimeout(resolve, 5));

    const second = take(sockets, 1);
    second.open();
    expect(second.frame(0).params).toMatchObject({ grant: 'one-time', nonce });
    second.receive({
      jsonrpc: '2.0',
      id: second.frame(0).id,
      result: { core: CORE, principal: 'session', session: { id: 'ses-1', token: 'minted' } }
    });
    await Promise.resolve();
    expect(stored).toEqual([{ id: 'ses-1', token: 'minted' }]);
    expect(client.state).toBe('ready');
    client.close();
  });

  test('a session whose key stops opening the core is revoked: closed for good, and the caller told', async () => {
    const sockets: FakeSocket[] = [];
    let revoked = 0;
    const unauthorized = vi.fn();
    const client = new WsClient({
      url: 'http://127.0.0.1:8777',
      token: 'minted',
      onRevoked: () => {
        revoked += 1;
      },
      onUnauthorized: unauthorized,
      backoff: () => 0,
      socketFactory: collect(sockets)
    });
    void client.connect().catch(() => undefined);
    const first = take(sockets, 0);
    first.open();
    first.receive({ jsonrpc: '2.0', id: first.frame(0).id, result: { core: CORE, principal: 'session' } });
    await Promise.resolve();
    expect(client.principal).toBe('session');

    // The core closes the socket on the revoke; the reconnect's hello is refused.
    first.close(RpcCloseCode.Unauthorized);
    await new Promise((resolve) => setTimeout(resolve, 5));
    const second = take(sockets, 1);
    second.open();
    second.receive({ jsonrpc: '2.0', id: second.frame(0).id, error: { code: RpcErrorCode.Unauthorized, message: 'the token is wrong' } });
    await new Promise((resolve) => setTimeout(resolve, 5));
    expect(revoked).toBe(1);
    expect(unauthorized).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ code: RpcErrorCode.Unauthorized, message: 'the token is wrong' }));
    expect(client.state).toBe('closed');
    expect(sockets).toHaveLength(2);
  });

  test('a group key survives an unverified refusal and is revoked by a signed hello refusal', async () => {
    const { privateKey, publicKey: key } = generateKeyPairSync('ed25519');
    const publicKey = key.export({ type: 'spki', format: 'pem' }).toString();
    const coreId = createHash('sha256').update(publicKey).digest('hex');
    const device = await deviceKey();
    const sockets: FakeSocket[] = [];
    const revoked = vi.fn();
    const client = new WsClient({
      url: 'http://192.0.2.1:8777', token: '', paired: true,
      signer: { key: async () => device, coreId },
      onRevoked: revoked, backoff: () => 0, socketFactory: collect(sockets),
    });
    try {
      const opening = client.connect();
      sockets[0]!.open();
      await vi.waitFor(() => expect(sockets[0]!.sent).toHaveLength(1));
      const first = sockets[0]!.frame(0);
      sockets[0]!.receive({ jsonrpc: '2.0', id: first.id, result: { core: { ...CORE, coreId }, principal: 'session' } });
      await opening;
      sockets[0]!.close(RpcCloseCode.DeviceRevoked);
      expect(revoked).not.toHaveBeenCalled();

      const reconnect = async (index: number) => {
        await vi.waitFor(() => expect(sockets.length).toBeGreaterThan(index));
        const socket = sockets[index]!;
        socket.open();
        return socket;
      };
      const second = await reconnect(1);
      const replayed = (first.params!.device as { nonce: string }).nonce;
      const refusal = (nonce: string) => ({
        code: RpcErrorCode.Unauthorized, message: 'Device removed from group', data: {
          reason: 'device-revoked', publicKey,
          sig: sign(null, Buffer.from(deviceRevokedInput(coreId, nonce, device.id)), privateKey).toString('base64'),
        },
      });
      second.receive({ jsonrpc: '2.0', id: second.frame(0).id, error: { code: RpcErrorCode.Unauthorized, message: 'Unauthorized' } });
      const third = await reconnect(2);
      third.receive({ jsonrpc: '2.0', id: third.frame(0).id, error: refusal(replayed) });
      const fourth = await reconnect(3);
      expect(revoked).not.toHaveBeenCalled();
      const last = fourth.frame(0);
      fourth.receive({ jsonrpc: '2.0', id: last.id, error: refusal((last.params!.device as { nonce: string }).nonce) });
      await vi.waitFor(() => expect(revoked).toHaveBeenCalledExactlyOnceWith());
      expect(client.state).toBe('closed');
    } finally { client.close(); }
  });

  test('a key another machine refuses is not retried, while the shell core keeps being asked', async () => {
    const refusal = { code: RpcErrorCode.Unauthorized, message: 'the token is wrong' };
    const run = async (url: string) => {
      const sockets: FakeSocket[] = [];
      const client = new WsClient({
        url,
        token: '',
        backoff: () => 0,
        socketFactory: collect(sockets)
      });
      void client.connect().catch(() => undefined);
      const first = take(sockets, 0);
      first.open();
      first.receive({ jsonrpc: '2.0', id: first.frame(0).id, error: refusal });
      await new Promise((resolve) => setTimeout(resolve, 5));
      const outcome = { state: client.state, sockets: sockets.length };
      client.close();
      return outcome;
    };
    // A phone on the page its core serves, holding no key: retrying would say so forever.
    expect(await run('https://core.example')).toEqual({ state: 'closed', sockets: 1 });
    // The shell's own core restarts with a new token and is followed there.
    expect((await run('http://127.0.0.1:8777')).state).toBe('connecting');
  });

  test('a paired key that speaks as the owner is still revoked when it stops opening the core', async () => {
    const sockets: FakeSocket[] = [];
    let revoked = 0;
    const client = new WsClient({
      url: 'http://127.0.0.1:8777',
      token: 'minted',
      paired: true,
      onRevoked: () => {
        revoked += 1;
      },
      backoff: () => 0,
      socketFactory: collect(sockets)
    });
    void client.connect().catch(() => undefined);
    const first = take(sockets, 0);
    first.open();
    first.receive({ jsonrpc: '2.0', id: first.frame(0).id, result: { core: CORE, principal: 'owner' } });
    await Promise.resolve();
    expect(client.principal).toBe('owner');

    first.close(RpcCloseCode.Unauthorized);
    await new Promise((resolve) => setTimeout(resolve, 5));
    const second = take(sockets, 1);
    second.open();
    second.receive({ jsonrpc: '2.0', id: second.frame(0).id, error: { code: RpcErrorCode.Unauthorized, message: 'the token is wrong' } });
    await new Promise((resolve) => setTimeout(resolve, 5));
    expect(revoked).toBe(1);
    expect(client.state).toBe('closed');
  });

  test('a grant the core refuses closes the client for good', async () => {
    const sockets: FakeSocket[] = [];
    const unauthorized = vi.fn();
    const client = new WsClient({
      url: 'http://127.0.0.1:8777',
      token: '',
      grant: 'spent',
      onUnauthorized: unauthorized,
      backoff: () => 0,
      socketFactory: collect(sockets)
    });
    const connecting = client.connect();
    const rejection = expect(connecting).rejects.toThrow('already used');
    const socket = take(sockets, 0);
    socket.open();
    socket.receive({
      jsonrpc: '2.0',
      id: socket.frame(0).id,
      error: { code: RpcErrorCode.Unauthorized, message: 'the pairing link was already used, expired, or never issued' }
    });
    await rejection;
    await new Promise((resolve) => setTimeout(resolve, 5));
    expect(client.state).toBe('closed');
    expect(sockets).toHaveLength(1);
    expect(unauthorized).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ code: RpcErrorCode.Unauthorized, message: 'the pairing link was already used, expired, or never issued' }));
  });

  test('a response resolves the matching call', async () => {
    const { client, socket } = connected();
    socket.open();
    socket.receive({ jsonrpc: '2.0', id: socket.frame(0).id, result: { core: CORE } });
    await Promise.resolve();

    const pending = client.call('threads.list', {});
    const request = socket.frame(1);
    expect(request.method).toBe('threads.list');

    socket.receive({ jsonrpc: '2.0', id: request.id, result: [] });
    await expect(pending).resolves.toEqual([]);
  });

  test('an answer in slices reports each one against the total, outlives the call timeout while it arrives, and resolves once joined', async () => {
    vi.useFakeTimers();
    const { client, socket } = connected();
    try {
      socket.open();
      socket.receive({ id: socket.frame(0).id, result: { core: CORE, principal: 'owner' } });
      await client.connect();
      const seen: [number, number][] = [];
      const pending = client.call('threads.list', {}, { onProgress: (received, total) => seen.push([received, total]) });
      const request = JSON.parse(socket.sent[1]!) as { id: number; progress?: boolean };
      // Asking for progress is what makes the core slice the answer.
      expect(request.progress).toBe(true);
      const whole = JSON.stringify({ jsonrpc: '2.0', id: request.id, result: [{ title: 'é'.repeat(30) }] });
      const bytes = new TextEncoder().encode(whole).length;
      const cuts = [0, 20, 45, whole.length];
      for (let index = 0; index + 1 < cuts.length; index += 1) {
        const body = whole.slice(cuts[index], cuts[index + 1]);
        // Each slice lands just before the call would have expired.
        await vi.advanceTimersByTimeAsync(110_000);
        socket.onmessage?.({ data: `${RPC_CHUNK_MARK}${JSON.stringify({ id: request.id, bytes: new TextEncoder().encode(body).length, total: bytes })}\n${body}` });
      }
      expect(await pending).toEqual([{ title: 'é'.repeat(30) }]);
      expect(seen.map(([, total]) => total)).toEqual([bytes, bytes, bytes]);
      expect(seen.at(-1)).toEqual([bytes, bytes]);
      expect(seen.map(([received]) => received)).toEqual(seen.map(([received]) => received).sort((a, b) => a - b));
      // A call that asked nothing sends no flag.
      void client.call('projects.list', {}).catch(() => undefined);
      expect('progress' in JSON.parse(socket.sent[2]!)).toBe(false);
    } finally { client.close(); vi.useRealTimers(); }
  });

  test('a notification reaches its handler', async () => {
    const { client, socket } = connected();
    socket.open();
    socket.receive({ jsonrpc: '2.0', id: socket.frame(0).id, result: { core: CORE } });
    await Promise.resolve();

    const seen: string[] = [];
    const off = client.on('core.log', (entry) => seen.push(entry.message));
    socket.receive({
      jsonrpc: '2.0',
      method: 'core.log',
      params: { level: 'info', message: 'ready', at: 1 }
    });
    expect(seen).toEqual(['ready']);

    off();
    socket.receive({
      jsonrpc: '2.0',
      method: 'core.log',
      params: { level: 'info', message: 'again', at: 2 }
    });
    expect(seen).toEqual(['ready']);
  });

  test('a burst of row changes renders together, in wire order, before a reply or disconnect', async () => {
    const { client, sockets } = withSockets('https://core.test', 'session');
    const socket = await handshake(client, sockets, 'session');
    const seen: string[] = [], renders: string[][] = [];
    let rendering = false;
    client.on('thread.updated', row => {
      seen.push(row.id);
      if (!rendering) {
        rendering = true;
        queueMicrotask(() => { renders.push([...seen]); rendering = false; });
      }
    });
    client.on('turn.started', turn => seen.push(turn.id));
    const rows = client.call('threads.list', {}).then(() => seen.push('reply'));
    socket.receive({ method: 'thread.updated', params: { id: 'one' } });
    await Promise.resolve();
    socket.receive({ method: 'turn.started', params: { id: 'turn' } });
    await Promise.resolve();
    socket.receive({ method: 'thread.updated', params: { id: 'two' } });
    await Promise.resolve();
    socket.receive({ id: socket.frame(1).id, result: [] });
    await rows;
    expect(renders).toEqual([['one', 'turn', 'two']]);
    socket.receive({ method: 'thread.updated', params: { id: 'last' } });
    client.onState(state => { if (state === 'closed') seen.push('closed'); });
    client.close();
    expect(seen).toEqual(['one', 'turn', 'two', 'reply', 'last', 'closed']);
  });

  test('a lone row reaches current listeners without another frame, even when background timers are suspended', async () => {
    vi.useFakeTimers();
    const { client, sockets } = withSockets('https://core.test', 'session');
    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
    try {
      const socket = await handshake(client, sockets, 'session');
      const seen: string[] = [];
      const off = client.on('thread.updated', () => seen.push('removed'));
      client.on('thread.updated', row => seen.push(row.id));
      socket.receive({ method: 'thread.updated', params: { id: 'one' } });
      off();
      client.on('thread.updated', () => seen.push('new'));
      await vi.advanceTimersByTimeAsync(16);
      expect(seen).toEqual(['one']);
      socket.receive({ method: 'thread.updated', params: { id: 'pending' } });
      visibility.mockReturnValue('hidden');
      document.dispatchEvent(new Event('visibilitychange'));
      expect(seen).toEqual(['one', 'pending', 'new']);
      socket.receive({ method: 'thread.updated', params: { id: 'two' } });
      expect(seen).toEqual(['one', 'pending', 'new', 'two', 'new']);
    } finally { client.close(); visibility.mockRestore(); vi.useRealTimers(); }
  });

  test('an error frame rejects with the code the core sent', async () => {
    const { client, socket } = connected();
    socket.open();
    socket.receive({ jsonrpc: '2.0', id: socket.frame(0).id, result: { core: CORE } });
    await Promise.resolve();

    const pending = client.call('threads.get', { threadId: 'nope' });
    const request = socket.frame(1);
    socket.receive({
      jsonrpc: '2.0',
      id: request.id,
      error: { code: RpcErrorCode.NotFound, message: 'no such thread: nope', data: { id: 'nope' } }
    });

    await expect(pending).rejects.toBeInstanceOf(RpcFailure);
    await pending.catch((error: unknown) => {
      const failure = error as RpcFailure;
      expect(failure.code).toBe(RpcErrorCode.NotFound);
      expect(failure.message).toBe('no such thread: nope');
      expect(failure.data).toEqual({ id: 'nope' });
    });
  });

  test('the subscribed thread is subscribed again after a reconnect', async () => {
    const sockets: FakeSocket[] = [];
    const client = new WsClient({
      url: 'http://127.0.0.1:8777',
      token: 'secret',
      socketFactory: collect(sockets),
      backoff: () => 0
    });
    void client.connect().catch(() => undefined);
    const first = take(sockets, 0);
    first.open();
    first.receive({ jsonrpc: '2.0', id: first.frame(0).id, result: { core: CORE } });
    await Promise.resolve();

    const subscribing = client.call('threads.subscribe', { threadId: 't-1' });
    first.receive({ jsonrpc: '2.0', id: first.frame(1).id, result: { ok: true } });
    await subscribing;

    first.close();
    await new Promise((resolve) => setTimeout(resolve, 5));

    const second = take(sockets, 1);
    second.open();
    second.receive({ jsonrpc: '2.0', id: second.frame(0).id, result: { core: CORE } });
    await Promise.resolve();
    await Promise.resolve();

    expect(second.frame(1).method).toBe('threads.subscribe');
    expect(second.frame(1).params).toEqual({ threadId: 't-1' });
    client.close();
  });
});

test('a permanent protocol rejection closes the client without reconnecting', async () => {
  vi.useFakeTimers();
  const sockets: FakeSocket[] = [];
  const client = new WsClient({
    url: 'http://127.0.0.1:8777', token: 'secret', backoff: () => 1,
    socketFactory: collect(sockets)
  });
  try {
    const connecting = client.connect();
    const rejection = expect(connecting).rejects.toThrow('protocolVersion must be');
    const socket = take(sockets, 0);
    socket.open();
    socket.receive({ jsonrpc: '2.0', id: socket.frame(0).id, error: {
      code: RpcErrorCode.InvalidParams, message: `protocolVersion must be ${PROTOCOL_VERSION + 1}`
    } });
    await Promise.resolve();
    socket.close(RpcCloseCode.ProtocolMismatch);
    await rejection;
    await vi.advanceTimersByTimeAsync(100);
    expect(client.state).toBe('closed');
    expect(sockets).toHaveLength(1);
  } finally {
    client.close();
    vi.useRealTimers();
  }
});

test('delegation wait keeps its bounded server deadline beyond ordinary RPC timeouts', async () => {
  vi.useFakeTimers();
  const { client, socket } = connected();
  try {
    socket.open();
    socket.receive({ id: socket.frame(0).id, result: { core: CORE, principal: 'owner' } });
    await client.connect();
    let answered = false;
    const wait = client.call('delegation.wait', { threadId: 'parent' }).then(result => { answered = true; return result; });
    await vi.advanceTimersByTimeAsync(120_001);
    expect(answered).toBe(false);
    expect(socket.closed).toBe(false);
    expect(socket.sent.map(raw => JSON.parse(raw).method)).toEqual(['hello', 'delegation.wait']);
    socket.receive({ id: socket.frame(1).id, result: { state: 'settled', timedOut: false, agents: [] } });
    expect((await wait).state).toBe('settled');
    expect(vi.getTimerCount()).toBe(0);
  } finally { client.close(); vi.useRealTimers(); }
});
