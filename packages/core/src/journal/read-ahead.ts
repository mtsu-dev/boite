import type { SQLQueryBindings } from 'bun:sqlite';
import { messageOfError } from './stream-buffer.ts';

/**
 * Reads rows from a Worker just before the event loop reads or deletes them.
 *
 * A `messages` row past one page is a chain of 4 KiB pages, and SQLite reads
 * them one after the other: 2,600 reads for a 10 MB row. On a journal larger
 * than the machine's memory each one waits on the disk, 10 to 15 ms on a busy
 * server, with the event loop stopped. The Worker reads the same rows first,
 * on a connection of its own, so the system holds their pages when the core's
 * own statement comes to them.
 *
 * What a row holds never comes from here: the caller runs its statement again
 * on the journal's connection, which alone decides and writes.
 */
export interface AheadWorker {
  onmessage: ((event: MessageEvent<AheadReply>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
  postMessage(request: AheadRequest): void;
  terminate(): void;
  addEventListener?(type: 'close', listener: () => void): void;
  unref?(): void;
}

export interface AheadRequest { id: number; file: string; sql: string; params: SQLQueryBindings[]; state: Int32Array }
export type AheadReply = { id: number; rows: unknown[] } | { id: number; error: string };

export interface ReadAheadOptions {
  /** After this long without a read, the Worker ends. */
  idleMs?: number;
  /** After this long without an answer, a read is left to the caller. */
  waitMs?: number;
  /** Stands in for the Worker, for tests. */
  worker?: () => AheadWorker;
}

const IDLE_MS = 15_000;
const WAIT_MS = 60_000;
/** How long `close` waits in all for the read under way to let go of the file. */
const CLOSE_WAIT_MS = 1_000;

/**
 * The Worker's whole source, run from a blob URL as the checkpoints' is
 * (`wal-checkpoints.ts`): no file to stage beside the core. The connection
 * lasts one read, so none holds the WAL or the file between two of them.
 */
const SOURCE = `import { Database } from 'bun:sqlite';
onmessage = ({ data: { id, file, sql, params, state } }) => {
  let db, statement, reply;
  try {
    if (id < Atomics.load(state, 1)) throw new Error('given up before its turn');
    db = new Database(file, { readonly: true });
    db.run('PRAGMA temp_store = MEMORY');
    statement = db.prepare(sql);
    reply = { id, rows: statement.all(...params) };
  } catch (error) {
    reply = { id, error: error instanceof Error ? error.message : String(error) };
  }
  // A statement left open would keep the file open after the connection closes.
  try { statement?.finalize(); } catch {}
  try { db?.close(); } catch {}
  Atomics.sub(state, 0, 1);
  Atomics.notify(state, 0);
  postMessage(reply);
};`;

let sourceUrl: string | undefined;
export function startWorker(): AheadWorker {
  sourceUrl ??= URL.createObjectURL(new Blob([SOURCE], { type: 'application/javascript' }));
  return new Worker(sourceUrl) as unknown as AheadWorker;
}

export class ReadAhead {
  readonly #file: string | null;
  readonly #onError: (message: string) => void;
  readonly #idleMs: number;
  readonly #waitMs: number;
  readonly #makeWorker: () => AheadWorker;
  readonly #waiting = new Map<number, (rows: unknown[] | null) => void>();
  /**
   * Shared with the Worker. First the reads sent and not over: a connection may
   * be open while it is not 0. Then the first read still wanted: the Worker
   * passes over the ones before it.
   */
  readonly #state = new Int32Array(new SharedArrayBuffer(8));
  #worker: AheadWorker | null = null;
  #idle: ReturnType<typeof setTimeout> | undefined;
  #next = 0;
  /** The read that ran out of time, until the Worker is done with it. */
  #late: number | null = null;
  /** Set once the Worker failed, or at close: every read is then left to the caller. */
  #off = false;

  /** `file` is null for a journal with no file of its own to read (`:memory:`). */
  constructor(file: string | null, onError: (message: string) => void, options: ReadAheadOptions = {}) {
    this.#file = file;
    this.#onError = onError;
    this.#idleMs = options.idleMs ?? IDLE_MS;
    this.#waitMs = options.waitMs ?? WAIT_MS;
    this.#makeWorker = options.worker ?? startWorker;
  }

  /** False when no Worker can read: the caller's own statement is the only read. */
  get available(): boolean { return this.#file !== null && !this.#off; }

  /**
   * The rows of `sql`, read by the Worker one request after the other, or null
   * when it could not: the caller then reads without it. Never rejects. The
   * journal may have closed or changed by the time it answers. While a read
   * past its time still holds the Worker, every other one is null at once.
   */
  rows<T>(sql: string, ...params: SQLQueryBindings[]): Promise<T[] | null> {
    const file = this.#file;
    if (file === null || this.#off || this.#late !== null) return Promise.resolve(null);
    clearTimeout(this.#idle);
    const id = this.#next++;
    return new Promise(resolve => {
      const late = setTimeout(() => this.#giveUp(id), this.#waitMs);
      late.unref?.();
      this.#waiting.set(id, rows => { clearTimeout(late); resolve(rows as T[] | null); });
      try {
        this.#worker ??= this.#start();
        Atomics.add(this.#state, 0, 1);
        this.#worker.postMessage({ id, file, sql, params, state: this.#state });
      } catch (error) {
        this.#fail(messageOfError(error));
      }
    });
  }

  close(): void {
    // The read under way ends, and the Worker passes over those behind it.
    Atomics.store(this.#state, 1, this.#next);
    const until = performance.now() + CLOSE_WAIT_MS;
    while (this.#worker !== null) {
      const open = Atomics.load(this.#state, 0), left = until - performance.now();
      if (open === 0 || left <= 0) break;
      Atomics.wait(this.#state, 0, open, left);
    }
    this.#end();
  }

  #start(): AheadWorker {
    const worker = this.#makeWorker();
    worker.onmessage = ({ data }) => {
      if (data.id === this.#late) this.#late = null;
      // A read SQLite refused (a busy file) is the caller's to make: the next one may pass.
      this.#answer(data.id, 'error' in data ? null : data.rows);
      // Nobody may wait for a read that is still under way: its own answer arms the timer.
      if (this.#waiting.size === 0 && Atomics.load(this.#state, 0) === 0) this.#armIdle();
    };
    worker.onerror = event => {
      event.preventDefault?.();
      if (worker === this.#worker) this.#fail(event.message);
    };
    worker.addEventListener?.('close', () => { if (worker === this.#worker) this.#fail('it ended'); });
    worker.unref?.();
    return worker;
  }

  #answer(id: number, rows: unknown[] | null): void {
    const answer = this.#waiting.get(id);
    this.#waiting.delete(id);
    answer?.(rows);
  }

  /**
   * `id` ran out of time. The Worker cannot stop inside a read, so it keeps the
   * connection until that one ends, and nobody waits behind it meanwhile.
   */
  #giveUp(id: number): void {
    this.#late = id;
    Atomics.store(this.#state, 1, this.#next);
    for (const waiting of this.#waiting.keys()) this.#answer(waiting, null);
  }

  #armIdle(): void {
    clearTimeout(this.#idle);
    this.#idle = setTimeout(() => {
      const worker = this.#worker;
      this.#worker = null;
      worker?.terminate();
    }, this.#idleMs);
    this.#idle.unref?.();
  }

  #fail(reason: string): void {
    if (this.#off) return;
    this.#end();
    this.#onError(`journal read-ahead worker unavailable, reading on the main thread: ${reason}`);
  }

  #end(): void {
    this.#off = true;
    clearTimeout(this.#idle);
    const worker = this.#worker;
    this.#worker = null;
    worker?.terminate();
    for (const answer of this.#waiting.values()) answer(null);
    this.#waiting.clear();
  }
}
