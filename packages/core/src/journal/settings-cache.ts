import type { Database } from 'bun:sqlite';
import { parseJson } from './rows.ts';
import { settingsStamp } from './thread-versions.ts';

const MISSING = Symbol('missing');

/**
 * In-memory cache of `settings` rows backed by a per-tick stamp check
 * (`temp._thread_rev` + `PRAGMA data_version`) so batches like
 * `threads.listChanges` pay one lookup per event-loop turn instead of thousands
 * of point queries while still seeing both external and raw-SQL writes.
 *
 * Raw JSON strings are cached rather than parsed objects so callers can never
 * alias or mutate shared references. Missing keys cache a sentinel and skip
 * both SQLite and `JSON.parse`. When two distinct lookups share a `prefix:`
 * under the same stamp, that entire sparse prefix is loaded in one indexed
 * range scan so per-thread settings (such as `created-by:`, `move-note:`,
 * `folder-gone:`, `thread-machine-out:`) cost 1 query instead of N.
 */
export class SettingsCache {
  readonly #entries = new Map<string, string | typeof MISSING>();
  readonly #prefixSeen = new Set<string>();
  readonly #prefixesLoaded = new Set<string>();
  #stamp = '';
  #batchDepth = 0;

  constructor(private readonly db: Database) {}

  #sync(): void {
    const stamp = settingsStamp(this.db);
    if (stamp !== this.#stamp) {
      this.#stamp = stamp;
      this.#entries.clear();
      this.#prefixSeen.clear();
      this.#prefixesLoaded.clear();
    }
  }

  /** Run a read-only batch against one verified settings stamp. */
  withBatch<T>(fn: () => T): T {
    if (this.#batchDepth === 0) this.#sync();
    this.#batchDepth += 1;
    try {
      return fn();
    } finally {
      this.#batchDepth -= 1;
    }
  }

  #loadPrefix(prefix: string): void {
    this.#prefixesLoaded.add(prefix);
    const upper = prefix.slice(0, -1) + String.fromCharCode(prefix.charCodeAt(prefix.length - 1) + 1);
    const rows = this.db.query('SELECT key, value FROM settings WHERE key >= ? AND key < ?').all(prefix, upper) as { key: string; value: string }[];
    for (const row of rows) this.#entries.set(row.key, row.value);
  }

  get(key: string): unknown {
    if (this.#batchDepth === 0) this.#sync();
    const cached = this.#entries.get(key);
    if (cached !== undefined) {
      if (cached === MISSING) return undefined;
      return parseJson<unknown>(cached, `settings.value row ${key}`);
    }
    const colon = key.indexOf(':');
    if (colon > 0) {
      const prefix = key.slice(0, colon + 1);
      if (this.#prefixesLoaded.has(prefix)) return undefined;
      if (this.#prefixSeen.has(prefix)) {
        this.#loadPrefix(prefix);
        const found = this.#entries.get(key);
        if (found === undefined || found === MISSING) return undefined;
        return parseJson<unknown>(found, `settings.value row ${key}`);
      }
      this.#prefixSeen.add(prefix);
    }
    const row = this.db.query('SELECT value FROM settings WHERE key = ?').get(key) as { value: string } | null;
    if (row === null) {
      this.#entries.set(key, MISSING);
      return undefined;
    }
    this.#entries.set(key, row.value);
    return parseJson<unknown>(row.value, `settings.value row ${key}`);
  }

  #write(key: string, nextValue: string | typeof MISSING, write: () => void): void {
    if (this.db.inTransaction) {
      write();
      this.#entries.delete(key);
      this.#prefixesLoaded.clear();
      this.#stamp = '';
      return;
    }
    this.#sync();
    const beforeDv = this.#stamp.split(':')[1];
    write();
    const afterStamp = settingsStamp(this.db);
    if (afterStamp.split(':')[1] !== beforeDv) {
      this.clear();
      this.#stamp = afterStamp;
      return;
    }
    this.#stamp = afterStamp;
    this.#entries.set(key, nextValue);
  }

  set(key: string, json: string, write: () => void): void {
    this.#write(key, json, write);
  }

  delete(key: string, write: () => void): void {
    this.#write(key, MISSING, write);
  }

  clear(): void {
    this.#entries.clear();
    this.#prefixSeen.clear();
    this.#prefixesLoaded.clear();
  }
}
