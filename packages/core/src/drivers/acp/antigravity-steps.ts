import { Database } from 'bun:sqlite';
import { lstatSync, realpathSync } from 'node:fs';
import { join } from 'node:path';

// The harness stores protobuf steps. Only an error step's leading diagnostic
// is relevant. Never decode a planner response, tool input or earlier error.
const ERROR = 17;
const PLANNER = 15;
const MAX_BYTES = 16_384;

export type PromptStep = { error: string } | { answered: true };
type Check = () => PromptStep | undefined;

function sessionFile(home: string, id: string) {
  let path = home;
  for (const dir of ['antigravity-acp', 'conversations']) {
    path = join(path, dir);
    const stat = lstatSync(path, { throwIfNoEntry: false });
    if (stat && !stat.isDirectory()) return undefined;
  }
  path = join(path, id + '.db');
  const file = lstatSync(path, { throwIfNoEntry: false });
  if (file && (!file.isFile() || file.nlink !== 1)) return undefined;
  return { path, file };
}

function read<T>(path: string, query: (db: Database) => T): T | undefined {
  const db = new Database(path, { readonly: true });
  try {
    db.run('PRAGMA busy_timeout = 0');
    if (!db.query("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'steps'").get()) return undefined;
    return query(db);
  } finally {
    db.close();
  }
}

/** Snapshot before dispatch. A missing file or table is normal on the first
 * prompt. A locked, replaced or unreadable one leaves ACP in charge. */
export function antigravitySteps(home: string, sessionId: string): Check | undefined {
  if (!/^[\w-]{1,128}$/.test(sessionId)) return undefined;
  try {
    const root = realpathSync(home);
    const before = sessionFile(root, sessionId);
    if (!before) return undefined;
    const index = before.file && read(before.path, db =>
      db.query<{ idx: number | null }, []>('SELECT max(idx) AS idx FROM steps').get()?.idx);
    return () => {
      try {
        const after = sessionFile(root, sessionId);
        if (!after?.file || (before.file && (before.file.dev !== after.file.dev || before.file.ino !== after.file.ino))) return undefined;
        return read(after.path, db => {
          const row = db.query<{ step_type: number; body: Uint8Array | null }, [number, number, number]>(
            'SELECT step_type, CASE WHEN step_type = ? THEN substr(step_payload, 1, ?) END AS body FROM steps WHERE idx > ? ORDER BY idx DESC LIMIT 1',
          ).get(ERROR, MAX_BYTES, index ?? -1);
          if (row?.step_type === ERROR) return { error: new TextDecoder().decode(row.body ?? new Uint8Array()) };
          if (row?.step_type === PLANNER) return { answered: true } as const;
          return undefined;
        });
      } catch {
        return undefined;
      }
    };
  } catch {
    return undefined;
  }
}
