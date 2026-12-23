import { Database, type Changes, type SQLQueryBindings } from 'bun:sqlite';

/**
 * Bun's statement cache holds 20 by default, and the core runs about a hundred
 * distinct statements: one in nine `query` calls prepared its SQL again. The
 * setting is static and read on every call, so it covers every Database in the
 * process; a cached statement costs about 14 KiB. The journal imports this
 * module before it opens its database.
 */
Database.MAX_QUERY_CACHE_SIZE = 128;

/**
 * SQLite's default 2 MiB of cached pages is less than one thread list on a
 * journal of a few thousand threads, so each list read the file again. Under
 * memory pressure the kernel drops those file pages within seconds and the read
 * waited on the disk with the event loop stopped
 * (`bench/results/2026-10-28-journal-cache.md`). Pages cached here stay in the
 * core's memory across the connection's own writes and the Worker's passive
 * checkpoints; 64 MiB is four times what the core read from a 4 GiB journal in
 * three minutes on a loaded machine.
 *
 * Sorts and the undo pages of a statement stay in memory too. SQLite opened a
 * temporary file for a message row whose triggers changed more than 64 KiB, and
 * on btrfs creating a file waits for the commit another program asked for: 61 s
 * of 7 minutes, with the event loop stopped, beside agents running builds.
 */
export function cachePages(db: Database): Database {
  db.exec(`PRAGMA cache_size = -${64 * 1024}; PRAGMA temp_store = MEMORY`);
  return db;
}

/**
 * Over this many characters, a bound value runs on a statement of its own.
 * A statement from `db.query` is cached and keeps the values of its last run
 * alive until it runs again: after binding a 20 MB string and dropping it, RSS
 * stayed 21 MiB higher; prepared and finalized, 1.2 MiB (Bun 1.4.2, 2026-10-15).
 */
const LARGE_BIND_CHARS = 64 * 1024;

const large = (value: SQLQueryBindings): boolean =>
  (typeof value === 'string' && value.length > LARGE_BIND_CHARS) || (ArrayBuffer.isView(value) && value.byteLength > LARGE_BIND_CHARS);

/**
 * Runs a write that may bind a message's parts or a moved value: on the cached
 * statement when every value is small, else on a statement finalized right
 * after, so the value is freed when the caller drops it.
 */
export function runWrite(db: Database, sql: string, ...params: SQLQueryBindings[]): Changes {
  if (!params.some(large)) return db.query(sql).run(...params);
  const statement = db.prepare(sql);
  try {
    return statement.run(...params);
  } finally {
    statement.finalize();
  }
}

/** Whether the SQLite of a connection has `octet_length`, asked once. */
const octets = new WeakMap<Database, boolean>();

/**
 * SQL for the bytes `value` holds. `octet_length` (SQLite 3.43+) reads them
 * from the row's header; an older system SQLite, such as macOS 13's (3.39.5),
 * has no such function and reads the whole value.
 */
export function bytesOf(db: Database, value: string): string {
  let known = octets.get(db);
  if (known === undefined) {
    try {
      db.query("SELECT octet_length('')").get();
      known = true;
    } catch (error) {
      if (!(error instanceof Error) || !/no such function/i.test(error.message)) throw error;
      known = false;
    }
    octets.set(db, known);
  }
  return known ? `octet_length(${value})` : `length(CAST(${value} AS BLOB))`;
}

/** Runs synchronous work and tells `note` what it took, for the stall report (`loop-watch.ts`). */
export function timedBy(note: ((label: string, ms: number) => void) | undefined): <T>(label: string, run: () => T) => T {
  if (note === undefined) return (_label, run) => run();
  return (label, run) => {
    const started = performance.now();
    try { return run(); } finally { note(label, performance.now() - started); }
  };
}
