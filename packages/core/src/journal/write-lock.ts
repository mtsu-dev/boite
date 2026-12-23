import type { Database } from 'bun:sqlite';

/** How long work put off by a held lock waits before it tries again. */
const RETRY_MS = 200;
/** A lock held this long is reported, once. A checkpoint holds it for milliseconds. */
const REPORT_MS = 5_000;

/** Another connection kept the write lock for as long as a write waits for it. */
export function journalLocked(error: unknown): boolean {
  const code = error instanceof Error ? (error as { code?: unknown }).code : undefined;
  return typeof code === 'string' && code.startsWith('SQLITE_BUSY');
}

/**
 * `db.transaction` takes the write lock before its first read. SQLite skips
 * the busy timeout when a transaction that already read asks for the lock:
 * one held for a millisecond failed the write at once, however long the
 * timeout. A transaction that only reads asks for `.deferred`.
 */
export function lockFirst(db: Database): void {
  const transaction = db.transaction.bind(db) as (run: () => unknown) => { immediate: unknown };
  db.transaction = ((run: () => unknown) => transaction(run).immediate) as typeof db.transaction;
}

/**
 * Journal work a timer, a microtask or a native callback starts: a throw there
 * reaches nobody and stops the core. The write lock is tried first, without
 * the busy wait. While another connection keeps it, nothing of the work has
 * run: it waits here, in order, off the event loop. Should the lock be taken
 * between that try and a write, the work runs again from the state it left.
 * Any other error is thrown as before. What still waits when the journal
 * closes is dropped, like the timers it came from.
 */
export class UnattendedWork {
  readonly #waiting: { what: string; work: () => void }[] = [];
  #timer: ReturnType<typeof setTimeout> | null = null;
  #running = false;
  /** When the lock now held was first met, and whether it was reported. */
  #lock: { since: number; told: boolean } | null = null;

  constructor(
    private readonly journal: { readonly db: Database; isClosed(): boolean },
    private readonly onError: (message: string) => void,
    private readonly reportMs = REPORT_MS,
  ) {}

  /** `what` names the work in the log. After a close the work runs as it is, and checks `isClosed` itself. */
  run(what: string, work: () => void): void {
    if (this.journal.isClosed()) return work();
    this.#waiting.push({ what, work });
    if (this.#waiting.length === 1) this.#drain();
  }

  /** For work that reads its whole state as it runs: one that waits stands for all of its name. */
  once(what: string, work: () => void): void {
    if (this.#waiting.some((entry, index) => entry.what === what && (index > 0 || !this.#running))) return;
    this.run(what, work);
  }

  #drain(): void {
    if (this.journal.isClosed()) this.#waiting.length = 0;
    while (this.#waiting.length > 0) {
      const { what, work } = this.#waiting[0]!;
      try {
        if (!this.#free()) return this.#wait(what);
        this.#running = true;
        work();
      } catch (error) {
        if (journalLocked(error)) return this.#wait(what);
        this.#lock = null;
        this.#waiting.shift();
        if (this.#waiting.length > 0) this.#arm();
        throw error;
      } finally {
        this.#running = false;
      }
      this.#lock = null;
      this.#waiting.shift();
    }
  }

  /** Whether a write would get the lock now. A transaction already open holds it. */
  #free(): boolean {
    const { db } = this.journal;
    if (db.inTransaction) return true;
    const { timeout } = db.query('PRAGMA busy_timeout').get() as { timeout: number };
    db.exec('PRAGMA busy_timeout = 0');
    try {
      db.transaction(() => {}).immediate();
      return true;
    } catch (error) {
      if (journalLocked(error)) return false;
      throw error;
    } finally {
      db.exec(`PRAGMA busy_timeout = ${timeout}`);
    }
  }

  #wait(what: string): void {
    const now = performance.now();
    this.#lock ??= { since: now, told: false };
    if (!this.#lock.told && now - this.#lock.since >= this.reportMs) {
      this.#lock.told = true;
      this.onError(`the journal is locked by another connection for ${Math.round((now - this.#lock.since) / 1_000)} s: ${what} and ${this.#waiting.length - 1} more wait for it`);
    }
    this.#arm();
  }

  #arm(): void {
    if (this.#timer !== null) return;
    this.#timer = setTimeout(() => { this.#timer = null; this.#drain(); }, RETRY_MS);
    this.#timer.unref?.();
  }
}
