import type { Database } from 'bun:sqlite';

const bump = (key: string) =>
  `INSERT INTO _thread_rev (thread_id, rev) VALUES (${key}, 1)
   ON CONFLICT(thread_id) DO UPDATE SET rev = rev + 1`;
const SETTINGS = '__settings__';

/**
 * Installs an in-memory `TEMP TABLE` and `TEMP TRIGGER`s that increment a
 * per-thread revision whenever a thread's `messages`, `turns`, `part_blobs`,
 * or `media_previews` rows change on this connection. Combined with
 * `PRAGMA data_version` (which detects external connections), this lets
 * `threads.get` resume proof caching stay valid for untouched threads even
 * while other threads are actively streaming or writing.
 */
export function installThreadVersionTriggers(db: Database): void {
  db.exec(`
    CREATE TEMP TABLE IF NOT EXISTS _thread_rev (
      thread_id TEXT PRIMARY KEY,
      rev INTEGER NOT NULL
    );
  `);
  for (const table of ['messages', 'turns', 'part_blobs', 'media_previews', 'settings']) {
    for (const event of ['INSERT', 'UPDATE', 'DELETE']) {
      const key = table === 'settings' ? `'${SETTINGS}'` : event === 'DELETE' ? 'OLD.thread_id' : 'NEW.thread_id';
      db.exec(`CREATE TEMP TRIGGER IF NOT EXISTS _rev_${table}_${event} AFTER ${event} ON ${table}
        BEGIN ${bump(key)}; END`);
    }
    // A row moving between threads changes both histories. Ordinary updates only bump once.
    if (table !== 'settings') db.exec(`CREATE TEMP TRIGGER IF NOT EXISTS _rev_${table}_move
      AFTER UPDATE OF thread_id ON ${table} WHEN OLD.thread_id IS NOT NEW.thread_id
      BEGIN ${bump('OLD.thread_id')}; END`);
  }
}

/** In-connection write counter for `settings`, plus external `data_version`. */
export function settingsStamp(db: Database): string {
  return threadContentStamp(db, SETTINGS);
}

/**
 * How many times this connection changed one thread's messages, turns or
 * stored values. Unlike `threadContentStamp` it holds through a checkpoint the
 * Worker runs, which moves `data_version` with no row changed: for what is
 * derived from rows only the core writes.
 */
export function threadRevision(db: Database, threadId: string): number {
  return (db.query('SELECT rev FROM temp._thread_rev WHERE thread_id = ?').get(threadId) as { rev: number } | null)?.rev ?? 0;
}

/**
 * Exact content stamp for one thread: its in-connection mutation revision plus
 * SQLite's external-writer `data_version`. Writes to other threads on the
 * same connection leave this stamp alone.
 */
export function threadContentStamp(db: Database, threadId: string): string {
  const row = db.query('SELECT COALESCE((SELECT rev FROM temp._thread_rev WHERE thread_id = ?), 0) AS rev, (SELECT data_version FROM pragma_data_version) AS dv').get(threadId) as { rev: number; dv: number };
  return `${row.rev}:${row.dv}`;
}
