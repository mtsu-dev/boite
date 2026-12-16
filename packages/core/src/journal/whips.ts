import type { Database } from 'bun:sqlite';

/**
 * The Whip's cracks (`whips.ts`), one row each. A crack keeps its
 * conversation's title, project and model of that moment: a conversation
 * removed later still has its name, and the tally does not move when a
 * conversation switches model afterwards. `thread_id` is null for a crack
 * over no conversation, or over a private one.
 */
export function createWhips(db: Database): void {
  db.exec(`CREATE TABLE IF NOT EXISTS whips (
      at INTEGER NOT NULL, thread_id TEXT, title TEXT, project_id TEXT, provider_id TEXT, model TEXT);
    CREATE INDEX IF NOT EXISTS whips_at ON whips (at);`);
}
