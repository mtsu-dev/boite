import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { PROTOCOL_VERSION, RPC_CHUNK_MARK, type CoreInfo } from '@boite/contracts';
import { WsClient, type SocketLike } from './client';
import { PIECE_CHARS } from './ws-client-pieces';

const WAY_MS = 75;

/** A core at the end of a slow road, on a fake clock: what it is sent arrives in order, each after the time its size takes. */
class FarCore implements SocketLike {
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: SocketLike['onclose'] = null;
  onerror: (() => void) | null = null;
  readonly frames: string[] = [];
  readonly requests: { method: string; params: { prompt?: string } }[] = [];
  /** When the road is free again. */
  #free = 0;
  /** What it has of the requests that have not ended. */
  readonly pieces = new Map<number, string>();
  /** The most that ever waited in line for the road, in characters. */
  line = 0;
  /** How long a piece takes to pass. */
  pieceMs = 100;

  constructor(readonly features: CoreInfo['features']) { setTimeout(() => this.onopen?.(), 0); }

  send(data: string): void {
    this.frames.push(data);
    this.#free = Math.max(this.#free, Date.now()) + data.length / PIECE_CHARS * this.pieceMs;
    this.line = Math.max(this.line, (this.#free - Date.now()) / this.pieceMs * PIECE_CHARS);
    setTimeout(() => this.#receive(data), this.#free - Date.now() + WAY_MS);
  }

  #answer(data: string): void { setTimeout(() => this.onmessage?.({ data }), WAY_MS); }

  #receive(data: string): void {
    if (!data.startsWith(RPC_CHUNK_MARK)) return this.#ask(data);
    const end = data.indexOf('\n') + 1;
    // To the core a line alone says that a piece of an answer is there.
    if (end === data.length) return;
    const { id, more } = JSON.parse(data.slice(1, end)) as { id: number; more: boolean };
    this.#answer(data.slice(0, end));
    const text = (this.pieces.get(id) ?? '') + data.slice(end);
    this.pieces.set(id, text);
    expect(this.pieces.size).toBeLessThanOrEqual(2);
    if (more) return;
    this.pieces.delete(id);
    this.#ask(text);
  }

  #ask(text: string): void {
    // What there is of a request that was given up.
    if (!text.endsWith('}')) return this.#answer(JSON.stringify({ id: null, error: { code: -32600, message: 'This is not a request' } }));
    const { id, method, params } = JSON.parse(text) as { id: number; method: string; params: { prompt?: string } };
    if (method !== 'hello') this.requests.push({ method, params });
    this.#answer(JSON.stringify({ id, result: method === 'hello' ? { core: { version: '2.0.0', protocolVersion: PROTOCOL_VERSION, features: this.features }, principal: 'session' } : {} }));
  }

  close(): void {}
}

async function reach(features: CoreInfo['features'], url = 'https://core.test'): Promise<{ client: WsClient; core: FarCore }> {
  let core!: FarCore;
  const client = new WsClient({ url, token: 'secret', socketFactory: () => (core = new FarCore(features)) });
  void client.connect();
  await vi.advanceTimersByTimeAsync(400);
  expect(client.state).toBe('ready');
  return { client, core };
}
const start = (client: WsClient, prompt: string, onSent?: (sent: number, total: number) => void) =>
  client.call('turns.start', { threadId: 't', prompt } as never, onSent ? { onSent } : {});

beforeEach(() => { vi.useFakeTimers({ now: 1000 }); });
afterEach(() => { vi.useRealTimers(); });

test('a stop does not wait for the photo that goes up', async () => {
  const { client, core } = await reach({ chunkedRequests: true });
  const photo = 'a'.repeat(40 * PIECE_CHARS);
  const sent: number[] = [];
  const whole = start(client, photo, (part) => sent.push(part));
  await vi.advanceTimersByTimeAsync(1500);
  void client.call('turns.stop', { threadId: 't' } as never);
  await vi.advanceTimersByTimeAsync(800);
  expect(core.requests.map(({ method }) => method)).toEqual(['turns.stop']);
  // The road is kept full and no more: what is in line on it is what a tap waits for.
  expect(core.line).toBeLessThanOrEqual(6 * PIECE_CHARS);
  await vi.advanceTimersByTimeAsync(4000);
  await whole;
  expect(core.requests.map(({ method }) => method)).toEqual(['turns.stop', 'turns.start']);
  expect(core.requests[1]!.params.prompt).toBe(photo);
  expect(sent).toHaveLength(41);
  expect(sent).toEqual([...sent].sort((a, b) => a - b));
  client.close();
});

test('a photo that is given up goes no further, and the next one has the road', async () => {
  const { client, core } = await reach({ chunkedRequests: true });
  const stop = new AbortController(), failed = vi.fn();
  void client.call('turns.start', { threadId: 't', prompt: 'a'.repeat(40 * PIECE_CHARS) } as never, { signal: stop.signal }).catch(failed);
  await vi.advanceTimersByTimeAsync(1000);
  const before = core.frames.length;
  const next = start(client, 'b'.repeat(10 * PIECE_CHARS));
  stop.abort();
  await vi.advanceTimersByTimeAsync(2500);
  await next;
  expect(failed).toHaveBeenCalledOnce();
  // The end of the first, and the second.
  expect(core.frames.length - before).toBe(12);
  expect(core.pieces.size).toBe(0);
  expect(core.requests.map(({ params }) => params.prompt![0])).toEqual(['b']);
  client.close();
});

test('a text overtakes a photo, two requests are under way at most, and no letter is cut', async () => {
  const { client, core } = await reach({ chunkedRequests: true });
  const letters = '\u{1f600}'.repeat(PIECE_CHARS);
  const all = [start(client, 'a'.repeat(20 * PIECE_CHARS)), start(client, letters), start(client, `x${letters}`)];
  await vi.advanceTimersByTimeAsync(6000);
  await Promise.all(all);
  expect(core.requests.map(({ params }) => params.prompt!.slice(0, 2))).toEqual(['\u{1f600}', 'x\ud83d', 'aa']);
  expect(core.requests[0]!.params.prompt).toBe(letters);
  expect(core.requests[1]!.params.prompt).toBe(`x${letters}`);
  client.close();
});

test.each([
  ['an older core', {}, 'https://core.test'],
  ['the core of this machine', { chunkedRequests: true }, 'http://127.0.0.1:8777']
])('%s gets a long request whole', async (_, features, url) => {
  const { client, core } = await reach(features, url);
  const whole = start(client, 'a'.repeat(3 * PIECE_CHARS));
  expect(core.frames).toHaveLength(2);
  expect(core.frames[1]!.startsWith('{')).toBe(true);
  await vi.advanceTimersByTimeAsync(1000);
  await whole;
  client.close();
});

test('a slow road still lets a long request end, past the time of a silent call', async () => {
  const { client, core } = await reach({ chunkedRequests: true });
  core.pieceMs = 500;
  let answered = 0;
  // 150 s of road each, one after the other: a call that hears nothing is given up after 120, and the third waits for its turn.
  const all = [1, 2, 3].map(() => start(client, 'a'.repeat(300 * PIECE_CHARS)).then(() => { answered += 1; }));
  await vi.advanceTimersByTimeAsync(140_000);
  expect(core.requests).toEqual([]);
  await vi.advanceTimersByTimeAsync(320_000);
  await Promise.all(all);
  expect(answered).toBe(3);
  client.close();
});
