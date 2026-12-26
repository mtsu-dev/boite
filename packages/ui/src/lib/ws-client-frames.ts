// Owns RPC reply and event decoding, including chunked answer assembly.
import { RPC_CHUNK_MARK, RpcErrorCode, type RpcEventName, type RpcEvents, type RpcMethodName } from '@boite/contracts';
import type { EventHandler } from './client';
import { RpcFailure } from './rpc-error';
import { pageAtRest, pageHidden } from './ws-client-utils';

export interface Pending {
  /** A `hello` sent on a ready socket is a liveness probe, not a caller's request. */
  method: RpcMethodName;
  resolve: (value: unknown) => void;
  reject: (reason: Error) => void;
  /** Each slice that lands restarts the call's clock: an answer still arriving is not a dead socket. */
  touch: () => void;
  onProgress?: (received: number, total: number) => void;
  onSent?: (sent: number, total: number) => void;
  signal?: AbortSignal;
  /** The slices of a chunked answer received so far, and their bytes. */
  slices?: string[];
  received?: number;
}

/** The header of a chunk frame, or null when `raw` is not one. */
function chunkHeader(raw: string): { id: number; bytes: number; total: number; body: number } | null {
  if (!raw.startsWith(RPC_CHUNK_MARK)) return null;
  const end = raw.indexOf('\n');
  if (end < 0) return null;
  try {
    const header = JSON.parse(raw.slice(RPC_CHUNK_MARK.length, end)) as Record<string, unknown>;
    const { id, bytes, total } = header;
    if (typeof id !== 'number' || typeof bytes !== 'number' || typeof total !== 'number') return null;
    return { id, bytes, total, body: end + 1 };
  } catch {
    return null;
  }
}

/** Half a frame at 60 Hz. A zero-delay timer can run between every pair of messages. */
const BATCH_MS = 8;
/**
 * And while nobody uses the page (lib/at-rest.ts), a window beside a game: ten
 * frames a second show an answer being written as well as sixty, and leave
 * the processor and the graphics card to what the person does.
 */
const REST_BATCH_MS = 100;
/** And hidden, where nothing is drawn: the words and the load of a second at once. */
const HIDDEN_BATCH_MS = 1000;

type Sample =
  | { method: 'message.delta'; payload: RpcEvents['message.delta'] }
  | { method: 'thread.load'; payload: RpcEvents['thread.load'] };

type Handler = (payload: unknown) => void;
type Listeners = Map<Handler, { handler: Handler }>;

/**
 * Each socket message gets its own browser task. During a burst that meant sorting and
 * rendering the sidebar or timeline between every two frames. Deliver adjacent row, load,
 * delta and turn changes together, coalescing consecutive deltas for the same part and
 * load samples for the same thread while retaining every transition in order. A reply or
 * another event must see all preceding changes, even when it arrives before the timer runs.
 */
export class ClientEvents {
  #handlers = new Map<string, Listeners>();
  #rows: (() => void)[] = [];
  #tail: Sample | undefined;
  #frames = 0;
  #timer: ReturnType<typeof setTimeout> | undefined;
  /** The timers of a page that hides may be suspended, and one that shows again owes its reader the last word. */
  #visibility = () => this.flush();

  on<E extends RpcEventName>(event: E, handler: EventHandler<E>): () => void {
    let listeners = this.#handlers.get(event);
    if (!listeners) this.#handlers.set(event, listeners = new Map());
    // One entry per callback, with a new identity only after it unsubscribes.
    const key = handler as Handler;
    const entry = listeners.get(key) ?? { handler: key };
    if (!listeners.has(key)) {
      this.#tail = undefined;
      listeners.set(key, entry);
    }
    return () => {
      if (listeners.get(key) !== entry) return;
      this.#tail = undefined;
      listeners.delete(key);
    };
  }

  emit(method: string, payload: unknown): void {
    // Count incoming frames, including a continuous stream merged into one sample.
    if (this.#rows.length && this.#frames >= 64) this.flush();
    const previous = this.#tail;
    this.#tail = undefined;
    const set = this.#handlers.get(method);
    if (!set?.size) return;
    // A hidden page may have its timers suspended. What tells the person something is delivered there immediately.
    if (!pageHidden() || method === 'message.delta' || method === 'thread.load') {
      this.#frames++;
      if (method === 'message.delta' && payload && typeof payload === 'object') {
        const chunk = payload as RpcEvents['message.delta'];
        if (previous?.method === method && previous.payload.threadId === chunk.threadId
          && previous.payload.messageId === chunk.messageId && previous.payload.partIndex === chunk.partIndex) {
          previous.payload.text += chunk.text;
          this.#tail = previous;
          return;
        }
        const sample = this.#tail = { method, payload: { ...chunk } } as const;
        this.#enqueue(set, () => sample.payload);
        return;
      }
      if (method === 'thread.load' && payload && typeof payload === 'object') {
        const load = payload as RpcEvents['thread.load'];
        if (previous?.method === method && previous.payload.threadId === load.threadId) {
          previous.payload = load;
          this.#tail = previous;
          return;
        }
        const sample = this.#tail = { method, payload: load } as const;
        this.#enqueue(set, () => sample.payload);
        return;
      }
      const followsRow = this.#rows.length > 0 && (method === 'turn.started' || method === 'thread.commands'
        || method === 'thread.progress' || method === 'turn.toolCompleted');
      if (method === 'thread.updated' || followsRow) {
        this.#enqueue(set, () => payload);
        return;
      }
    }
    this.flush();
    for (const handler of [...set.keys()]) handler(payload);
  }

  #enqueue(set: Listeners, readPayload: () => unknown): void {
    const listeners = [...set.values()];
    this.#rows.push(() => {
      const value = readPayload();
      for (const listener of listeners) if (set.get(listener.handler) === listener) listener.handler(value);
    });
    if (this.#timer === undefined) {
      globalThis.document?.addEventListener('visibilitychange', this.#visibility);
      this.#timer = setTimeout(() => this.flush(), pageHidden() ? HIDDEN_BATCH_MS : pageAtRest() ? REST_BATCH_MS : BATCH_MS);
    }
  }

  flush(): void {
    this.#frames = 0;
    if (!this.#rows.length) return;
    globalThis.document?.removeEventListener('visibilitychange', this.#visibility);
    clearTimeout(this.#timer);
    this.#timer = undefined;
    this.#tail = undefined;
    for (const deliver of this.#rows.splice(0)) {
      // A throwing listener must not swallow later frames or the reply that drained them.
      try { deliver(); } catch (error) { queueMicrotask(() => { throw error; }); }
    }
  }
}

/** Returns which event it was, if it was one. */
export function receiveFrame(
  raw: unknown,
  pendingCalls: Map<number, Pending>,
  events: ClientEvents | null,
  receiveWhole: (raw: string) => void
): string | undefined {
  if (typeof raw !== 'string') return;
  const chunk = chunkHeader(raw);
  if (chunk) {
    events?.flush();
    receiveChunk(chunk, raw, pendingCalls, receiveWhole);
    return;
  }
  let frame: unknown;
  try {
    frame = JSON.parse(raw);
  } catch {
    return;
  }
  if (typeof frame !== 'object' || frame === null) return;
  const record = frame as Record<string, unknown>;

  if (typeof record['id'] === 'number') {
    events?.flush();
    const pending = pendingCalls.get(record['id']);
    if (!pending) return;
    pendingCalls.delete(record['id']);
    const error = record['error'];
    if (error && typeof error === 'object') {
      const shape = error as Record<string, unknown>;
      pending.reject(
        new RpcFailure({
          code: typeof shape['code'] === 'number' ? shape['code'] : RpcErrorCode.Internal,
          message: typeof shape['message'] === 'string' ? shape['message'] : 'unknown error',
          data: shape['data']
        })
      );
      return;
    }
    pending.resolve(record['result']);
    return;
  }

  const method = record['method'];
  if (typeof method !== 'string') return;
  events?.emit(method, record['params']);
  return method;
}

/**
 * One slice of an answer: counted, kept, and once the last one landed the
 * joined text returns to the client as the frame the core would have sent
 * whole. A slice for a call nobody waits for any more is dropped.
 */
function receiveChunk(
  chunk: { id: number; bytes: number; total: number; body: number },
  raw: string,
  pendingCalls: Map<number, Pending>,
  receiveWhole: (raw: string) => void
): void {
  const pending = pendingCalls.get(chunk.id);
  if (!pending) return;
  pending.touch();
  (pending.slices ??= []).push(raw.slice(chunk.body));
  pending.received = (pending.received ?? 0) + chunk.bytes;
  pending.onProgress?.(Math.min(pending.received, chunk.total), chunk.total);
  if (pending.received < chunk.total) return;
  const whole = pending.slices.join('');
  delete pending.slices;
  receiveWhole(whole);
}
