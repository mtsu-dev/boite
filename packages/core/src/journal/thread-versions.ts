import type { Database } from 'bun:sqlite';

const BUMP_SQL = (col: string) =>
  `INSERT INTO temp._thread_rev (thread_id, rev) VALUES (${col}, 1)
   ON CONFLICT(thread_id) DO UPDATE SET rev = rev + 1`;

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
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_msg_ins AFTER INSERT ON messages BEGIN ${BUMP_SQL('NEW.thread_id')}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_msg_upd AFTER UPDATE ON messages BEGIN ${BUMP_SQL('NEW.thread_id')}; ${BUMP_SQL('OLD.thread_id')}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_msg_del AFTER DELETE ON messages BEGIN ${BUMP_SQL('OLD.thread_id')}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_turn_ins AFTER INSERT ON turns BEGIN ${BUMP_SQL('NEW.thread_id')}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_turn_upd AFTER UPDATE ON turns BEGIN ${BUMP_SQL('NEW.thread_id')}; ${BUMP_SQL('OLD.thread_id')}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_turn_del AFTER DELETE ON turns BEGIN ${BUMP_SQL('OLD.thread_id')}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_blob_ins AFTER INSERT ON part_blobs BEGIN ${BUMP_SQL('NEW.thread_id')}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_blob_upd AFTER UPDATE ON part_blobs BEGIN ${BUMP_SQL('NEW.thread_id')}; ${BUMP_SQL('OLD.thread_id')}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_blob_del AFTER DELETE ON part_blobs BEGIN ${BUMP_SQL('OLD.thread_id')}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_prev_ins AFTER INSERT ON media_previews BEGIN ${BUMP_SQL('NEW.thread_id')}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_prev_upd AFTER UPDATE ON media_previews BEGIN ${BUMP_SQL('NEW.thread_id')}; ${BUMP_SQL('OLD.thread_id')}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_prev_del AFTER DELETE ON media_previews BEGIN ${BUMP_SQL('OLD.thread_id')}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_set_ins AFTER INSERT ON settings BEGIN ${BUMP_SQL("'__settings__'")}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_set_upd AFTER UPDATE ON settings BEGIN ${BUMP_SQL("'__settings__'")}; END;
    CREATE TEMP TRIGGER IF NOT EXISTS _tr_set_del AFTER DELETE ON settings BEGIN ${BUMP_SQL("'__settings__'")}; END;
  `);
}

/** In-connection write counter for `settings`, plus external `data_version`. */
export function settingsStamp(db: Database): string {
  const row = db.query("SELECT COALESCE((SELECT rev FROM temp._thread_rev WHERE thread_id = '__settings__'), 0) AS rev, (SELECT data_version FROM pragma_data_version) AS dv").get() as { rev: number; dv: number };
  return `${row.rev}:${row.dv}`;
}

/**
 * Exact content stamp for one thread: its in-connection mutation revision plus
 * SQLite's external-writer `data_version`. Unrelated writes to other threads
 * never invalidate this stamp.
 */
export function threadContentStamp(db: Database, threadId: string): string {
  const row = db.query('SELECT COALESCE((SELECT rev FROM temp._thread_rev WHERE thread_id = ?), 0) AS rev, (SELECT data_version FROM pragma_data_version) AS dv').get(threadId) as { rev: number; dv: number };
  return `${row.rev}:${row.dv}`;
}
