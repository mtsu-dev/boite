import { expect, test, vi } from 'vitest';
import { PROTOCOL_VERSION, type CoreInfo } from '@boite/contracts';
import { WsClient, type SocketLike } from './client';

/**
 * Reconnection timings on a fake clock, printed for the performance page:
 * the time from `resume()` back to ready after 30 s away on a dead socket, from
 * a ready socket's close to the first retry, and from the last frame of a
 * socket that died silently to another one in use. A handshake takes 100 ms: the
 * socket opens after 50 ms and the hello is answered 50 ms later.
 */
const CORE: CoreInfo = {
  version: '2.0.0', protocolVersion: PROTOCOL_VERSION, os: 'linux', channel: 'stable', pid: 1, startedAt: 0,
  endpoint: { host: 'core.test', port: 443 }, dataDir: '/data', trace: { os: 'linux', mode: 'events', note: 'exact' },
  features: { chunkedAnswers: true }
};

class CoreSocket implements SocketLike {
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: SocketLike['onclose'] = null;
  onerror: (() => void) | null = null;
  /** A dead link: nothing it sends is answered. */
  dead = false;

  constructor() {
    setTimeout(() => this.onopen?.(), 50);
  }

  send(data: string): void {
    const { id, method } = JSON.parse(data) as { id: number; method: string };
    if (method !== 'hello' || this.dead) return;
    setTimeout(() => { if (!this.dead) this.onmessage?.({ data: JSON.stringify({ id, result: { core: CORE, principal: 'session' } }) }); }, 50);
  }

  close(): void {
    this.dead = true;
    const close = this.onclose;
    this.onclose = null;
    close?.({});
  }
}

function harness(): { client: WsClient; sockets: CoreSocket[]; made: number[]; ready: number[] } {
  const sockets: CoreSocket[] = [];
  const made: number[] = [];
  const ready: number[] = [];
  const client = new WsClient({
    url: 'https://core.test', token: 'secret',
    socketFactory: () => { const socket = new CoreSocket(); sockets.push(socket); made.push(Date.now()); return socket; }
  });
  client.onState((state) => { if (state === 'ready') ready.push(Date.now()); });
  return { client, sockets, made, ready };
}

test('reconnection timings on a fake clock', async () => {
  vi.useFakeTimers({ now: 0 });
  const random = vi.spyOn(Math, 'random').mockReturnValue(0.5);
  const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  try {
    // Back after 30 s hidden, the socket dead without a close.
    const away = harness();
    void away.client.connect();
    await vi.advanceTimersByTimeAsync(100);
    const old = away.sockets[0]!;
    old.dead = true;
    // Hidden, the page probes nothing: `resume()` asks on the way back.
    visibility.mockReturnValue('hidden');
    await vi.advanceTimersByTimeAsync(30_000);
    visibility.mockReturnValue('visible');
    const resumedAt = Date.now();
    const answered = away.client.resume(30_000);
    await vi.advanceTimersByTimeAsync(10_000);
    await answered;
    const resumeToReady = away.ready.at(-1)! - resumedAt;
    away.client.close();

    // A ready socket closes after a minute of use: when does the next one start?
    const loss = harness();
    void loss.client.connect();
    await vi.advanceTimersByTimeAsync(60_000);
    // Kept alive: the probes are answered meanwhile.
    const lostAt = Date.now();
    loss.sockets.at(-1)!.close();
    await vi.advanceTimersByTimeAsync(5_000);
    const lossToRetry = loss.made.at(-1)! - lostAt;
    loss.client.close();

    // The socket dies silently with the page in front: when is another one in use?
    const silent = harness();
    const states: [string, number][] = [];
    silent.client.onState((state) => states.push([state, Date.now()]));
    void silent.client.connect();
    await vi.advanceTimersByTimeAsync(100);
    silent.sockets[0]!.dead = true;
    const lastFrame = Date.now();
    await vi.advanceTimersByTimeAsync(60_000);
    const silenceToReady = states.find(([state, at]) => state === 'ready' && at > lastFrame)![1] - lastFrame;
    silent.client.close();

    console.log(`resume after 30 s hidden, dead socket -> ready: ${resumeToReady} ms`);
    console.log(`ready socket closed -> first retry: ${lossToRetry} ms`);
    console.log(`silent socket, last frame -> ready on another: ${silenceToReady} ms`);
    expect(resumeToReady).toBe(100);
    expect(lossToRetry).toBe(188);
    expect(silenceToReady).toBe(14_100);
  } finally {
    random.mockRestore();
    visibility.mockRestore();
    vi.useRealTimers();
  }
});

test('an answer nobody watches reaches the page ten times a second beside another program and once hidden, and ends at once', async () => {
  const { ClientEvents } = await import('./ws-client-frames');
  vi.useFakeTimers({ now: 0 });
  const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  const root = document.documentElement;
  try {
    const events = new ClientEvents();
    let [drawn, text] = [0, ''];
    events.on('message.delta', (chunk) => { drawn++; text += chunk.text; });
    events.on('message.completed', () => { text += '.'; });
    const second = (): void => {
      [drawn, text] = [0, ''];
      for (let at = 0; at < 1_000; at += 20) {
        events.emit('message.delta', { threadId: 't1', messageId: 'm1', partIndex: 0, text: 'a' });
        vi.advanceTimersByTime(20);
      }
    };
    second();
    expect(drawn).toBe(50);
    root.toggleAttribute('data-at-rest', true);
    second();
    expect(drawn).toBeLessThanOrEqual(10);
    events.emit('message.completed', { id: 'm1', threadId: 't1' });
    expect(text).toBe(`${'a'.repeat(50)}.`);
    visibility.mockReturnValue('hidden');
    second();
    expect(drawn).toBe(1);
    events.emit('message.delta', { threadId: 't1', messageId: 'm1', partIndex: 0, text: 'b' });
    visibility.mockReturnValue('visible');
    document.dispatchEvent(new Event('visibilitychange'));
    expect(text).toBe(`${'a'.repeat(50)}b`);
  } finally {
    root.removeAttribute('data-at-rest');
    visibility.mockRestore();
    vi.useRealTimers();
  }
});

test('ClientEvents coalesces adjacent message.delta and thread.load frames without reordering other events', async () => {
  const { ClientEvents } = await import('./ws-client-frames');
  vi.useFakeTimers({ now: 0 });
  const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  try {
    const events = new ClientEvents();
    const seen: [string, unknown][] = [];
    events.on('message.delta', (payload) => seen.push(['delta', payload]));
    events.on('thread.load', (payload) => seen.push(['load', payload]));
    events.on('message.completed', (payload) => seen.push(['completed', payload]));

    events.emit('message.delta', { threadId: 't1', messageId: 'm1', partIndex: 0, text: 'Hel' });
    events.emit('message.delta', { threadId: 't1', messageId: 'm1', partIndex: 0, text: 'lo ' });
    events.emit('message.delta', { threadId: 't1', messageId: 'm1', partIndex: 0, text: 'world' });
    const sample = (memoryBytes: number) => ({ threadId: 't1', load: { memoryBytes, processes: 1, cpuPercent: 0 } });
    events.emit('thread.load', sample(100));
    events.emit('thread.load', sample(250));
    const next = { threadId: 't1', messageId: 'm1', partIndex: 0, text: '!' };
    events.emit('message.delta', next);
    events.emit('thread.load', sample(300));
    // Non-batched event flushes queued coalesced frames first in order.
    events.emit('message.completed', { id: 'm1', threadId: 't1' });

    expect(seen).toEqual([
      ['delta', { threadId: 't1', messageId: 'm1', partIndex: 0, text: 'Hello world' }],
      ['load', sample(250)],
      ['delta', next],
      ['load', sample(300)],
      ['completed', { id: 'm1', threadId: 't1' }]
    ]);

    // Timer flush also delivers coalesced deltas after the 8ms frame window.
    seen.length = 0;
    events.emit('message.delta', { threadId: 't1', messageId: 'm2', partIndex: 0, text: 'A' });
    events.emit('message.delta', { threadId: 't1', messageId: 'm2', partIndex: 0, text: 'B' });
    expect(seen).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(10);
    expect(seen).toEqual([['delta', { threadId: 't1', messageId: 'm2', partIndex: 0, text: 'AB' }]]);

    events.emit('message.delta', next);
    const late = vi.fn();
    const unsubscribe = events.on('message.delta', late);
    events.emit('message.delta', next);
    unsubscribe();
    events.on('message.delta', late);
    // As with the fake client, registering the same callback twice keeps one listener.
    events.on('message.delta', late);
    events.emit('message.delta', next);
    events.flush();
    expect(late).toHaveBeenCalledExactlyOnceWith(next);

    // A continuous single-part burst must make progress before the timer gets a turn.
    late.mockClear();
    const chunk = { ...next, text: 'x'.repeat(4096) };
    for (let index = 0; index < 129; index++) events.emit('message.delta', chunk);
    expect(late).toHaveBeenCalledTimes(2);
    events.flush();
    expect(late.mock.calls.map(([value]) => value.text.length)).toEqual([64 * 4096, 64 * 4096, 4096]);

    late.mockClear();
    for (let index = 0; index < 64; index++) events.emit('message.delta', chunk);
    await vi.advanceTimersByTimeAsync(10);
    expect(late).toHaveBeenCalledExactlyOnceWith({ ...chunk, text: chunk.text.repeat(64) });
  } finally {
    visibility.mockRestore();
    vi.useRealTimers();
  }
});
