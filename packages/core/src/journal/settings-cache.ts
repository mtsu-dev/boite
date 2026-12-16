import type { Database } from 'bun:sqlite';
import { parseJson } from './rows.ts';
import { settingsStamp } from './thread-versions.ts';

const MISSING = Symbol('missing');

/**
 * Check the local settings revision and SQLite's external data version once
 * per read, or once for a synchronous batch such as `threads.listChanges`.
 *
 * Raw JSON strings are cached rather than parsed objects so callers can never
 * alias or mutate shared references. Missing keys cache a sentinel and skip
 * both SQLite and `JSON.parse`. When two batch lookups share a `prefix:`
 * under the same stamp, the sparse prefix is loaded in one indexed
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
      this.#clear();
    }
  }

  /** Run a read-only batch against one verified settings stamp. */
  withBatch<T>(fn: () => T): T {
    if (this.db.inTransaction) return fn();
    if (this.#batchDepth === 0) this.#sync();
    this.#batchDepth += 1;
    try {
      return fn();
    } finally {
      this.#batchDepth -= 1;
    }
  }

  #loadPrefix(prefix: string): void {
    const upper = prefix.slice(0, -1) + ';';
    const rows = this.db.query('SELECT key, value FROM settings WHERE key >= ? AND key < ?').all(prefix, upper) as { key: string; value: string }[];
    for (const row of rows) this.#entries.set(row.key, row.value);
    this.#prefixesLoaded.add(prefix);
  }

  #read(key: string): string | typeof MISSING {
    const row = this.db.query('SELECT value FROM settings WHERE key = ?').get(key) as { value: string } | null;
    return row === null ? MISSING : row.value;
  }

  #lookup(key: string): string | typeof MISSING {
    // A rollback also rolls back the trigger counter. A later write could
    // reuse the same revision, so never cache an uncommitted value.
    if (this.#batchDepth === 0) {
      if (this.db.inTransaction) return this.#read(key);
      this.#sync();
    }
    const cached = this.#entries.get(key);
    if (cached !== undefined) return cached;
    const colon = key.indexOf(':');
    if (colon > 0) {
      const prefix = key.slice(0, colon + 1);
      if (this.#prefixesLoaded.has(prefix)) return MISSING;
      if (this.#batchDepth && this.#prefixSeen.has(prefix)) {
        this.#loadPrefix(prefix);
        return this.#entries.get(key) ?? MISSING;
      }
      if (this.#batchDepth) this.#prefixSeen.add(prefix);
    }
    const value = this.#read(key);
    this.#entries.set(key, value);
    return value;
  }

  get(key: string): unknown {
    const value = this.#lookup(key);
    return value === MISSING ? undefined : parseJson<unknown>(value, `settings.value row ${key}`);
  }

  #write(key: string, nextValue: string | typeof MISSING, write: () => void): void {
    if (this.db.inTransaction) return write();
    this.#sync();
    const beforeDv = this.#stamp.split(':')[1];
    write();
    const afterStamp = settingsStamp(this.db);
    if (afterStamp.split(':')[1] !== beforeDv) {
      this.#clear();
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

  #clear(): void {
    this.#entries.clear();
    this.#prefixSeen.clear();
    this.#prefixesLoaded.clear();
  }
}
