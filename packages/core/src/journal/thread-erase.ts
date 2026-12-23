import type { Journal } from '../journal.ts';
import { deleteComposerInput } from './composer-assets.ts';
import { eraseThreadApps } from './panel-apps.ts';
import type { ReadAhead } from './read-ahead.ts';
import { bytesOf } from './statements.ts';
import { messageOfError } from './stream-buffer.ts';
import { rewindTrailCursor } from './trail.ts';
import { eraseThreadUsage } from './usage-slots.ts';
import { keepRemovedTurnUsage } from './usage-sums.ts';

export interface EraseOptions {
  /** Trash purge keeps what the usage page counts of the turns; an incognito erase does not. */
  keepUsage?: boolean;
  /**
   * Leaves the rows of `HISTORY` to `eraseHistoryOnce` when they are more than
   * one slice. The conversations are gone all the same: their threads, turns,
   * settings and place in the trash go in this transaction, which also notes
   * what is left to erase.
   */
  historyLater?: boolean;
}

/** The setting naming a conversation whose history is still to erase, by thread id. */
const PENDING = 'thread-erase:';

/** A thread's trace: its own rows and those of its terminals, which use separate process groups and trace keys. */
const TRACE = `(thread_id = ?1 OR thread_id = 'terminal:' || ?1 OR (thread_id > 'terminal:' || ?1 || ':' AND thread_id < 'terminal:' || ?1 || ';'))`;

interface HistoryTable {
  table: string;
  /** The rows of thread `?1`. */
  rows: string;
  /** What a slice names its rows by: a table without rowids goes by message. */
  key: 'rowid' | 'message_id';
  /** The column that holds nearly all of a row, if one does: its size is the row's (`bytesOf`). */
  value?: string;
  /** Reads, for a row `r`, the pages its deletion reads: its values, its index entries, what its triggers look up. */
  touch: string;
}

/**
 * The tables that hold what a conversation said and ran, by far the most pages
 * of it. Deleting a row reads every page of its values to free them.
 */
const HISTORY: readonly HistoryTable[] = [
  { table: 'part_blobs', rows: 'thread_id = ?1', key: 'rowid', value: 'data',
    touch: 'unicode(r.data), (SELECT 1 FROM part_blobs x WHERE x.message_id = r.message_id AND x.part_index = r.part_index AND x.field = r.field)' },
  { table: 'media_displays', rows: 'thread_id = ?1', key: 'message_id', value: 'data', touch: 'unicode(r.data)' },
  { table: 'messages', rows: 'thread_id = ?1', key: 'rowid', value: 'parts',
    touch: `unicode(r.parts), (SELECT 1 FROM messages x WHERE x.id = r.id), (SELECT 1 FROM native_agent_messages x WHERE x.message_id = r.id),
      (SELECT 1 FROM message_compactions x WHERE x.message_id = r.id), (SELECT 1 FROM message_uploads x WHERE x.message_id = r.id),
      (SELECT x.created_at FROM message_search_keys x WHERE x.message_id = r.id)` },
  { table: 'events', rows: 'thread_id = ?1', key: 'rowid', value: 'payload', touch: 'unicode(r.payload)' },
  { table: 'processes', rows: TRACE, key: 'rowid', touch: 'r.io_bytes' },
  { table: 'command_lines', rows: TRACE, key: 'rowid', value: 'text', touch: 'unicode(r.text)' },
];

/** What one slice deletes at most: this many rows, or the first ones that hold this many bytes. A larger row goes alone. */
const SLICE_ROWS = 64;
const SLICE_BYTES = 512 * 1024;

/** Erase conversation history and its dependent records in one transaction, before client notifications. */
export function eraseThreads(journal: Journal, threadIds: string[], { keepUsage = false, historyLater = false }: EraseOptions): void {
  if (threadIds.length === 0) return;
  const { db } = journal;
  const later = historyLater && !fitsOneSlice(journal, threadIds);
  // Foreign keys are off: clear dependent records, including unsent composer input.
  db.transaction(() => {
    if (keepUsage) keepRemovedTurnUsage(db, threadIds);
    // Their turns leave the usage page's slots; the copies just kept count again under no project.
    eraseThreadUsage(db, threadIds);
    eraseThreadApps(journal, threadIds);
    for (const table of ['background_observations', 'turn_requests', 'turns', 'streaming_parts', 'media_previews', 'coordination_letters', 'coordination_wakes', 'pending_questions']) {
      const query = db.query(`DELETE FROM ${table} WHERE thread_id = ?`);
      for (const id of threadIds) query.run(id);
    }
    for (const id of threadIds) {
      if (later) journal.setSetting(`${PENDING}${id}`, true);
      else eraseHistory(journal, id);
      db.query('DELETE FROM delegated_agents WHERE thread_id = ? OR root_id = ?').run(id, id);
      db.query('DELETE FROM delegation_messages WHERE root_id = ? OR sender_id = ? OR recipient_id = ?').run(id, id, id);
      db.query('DELETE FROM workflow_steps WHERE thread_id = ? OR run_id IN (SELECT id FROM workflow_runs WHERE root_id = ?)').run(id, id);
      db.query('DELETE FROM workflow_requests WHERE run_id IN (SELECT id FROM workflow_runs WHERE root_id = ?)').run(id);
      db.query('DELETE FROM workflow_runs WHERE root_id = ?').run(id);
      deleteComposerInput(db, id, journal.collectComposerAssets);
      for (const prefix of ['merged-pr-archive:', 'linked-pull-requests:', 'pr-watches:', 'activity:', 'activity-input:', 'activity-choice:', 'move-note:', 'compaction-tail:', 'history-start:', 'agents:handoff:', 'agents:new-session:', 'session-totals:', 'brain-sent:', 'coordination-sent:', 'account-sessions:', 'opencode-db:', 'memory-notices:', 'coordination:', 'coordination-autopause:', 'delegation:', 'delegation-turns:', 'delegation-episode:', 'delegation-follow-up-end:', 'delegation-worktree:', 'spawn-origin:', 'spawns:', 'worktree-removed:', 'folder-gone:', 'remote-parent:', 'created-by:', 'deferred-answers:', 'background-loss:', 'background-loss-hold:', 'thread-machine-out:']) journal.deleteSetting(`${prefix}${id}`);
      db.query('DELETE FROM threads WHERE id = ?').run(id);
      db.query('DELETE FROM thread_deletions WHERE thread_id = ?').run(id);
    }
    if (!later) rewindTrailCursor(db);
  })();
  journal.stream.forgetThreads(new Set(threadIds));
}

/** Every row of `HISTORY` a thread still has, and what names its messages. */
function eraseHistory(journal: Journal, threadId: string): void {
  for (const { table, rows } of HISTORY) journal.db.query(`DELETE FROM ${table} WHERE ${rows}`).run(threadId);
  journal.db.query('DELETE FROM native_agent_messages WHERE thread_id = ?').run(threadId);
}

/**
 * Reads the pages the purge of a deleted family comes to: its turns, whose
 * usage it keeps, and their place in each index.
 */
const TOUCH_TURNS = `SELECT unicode(t.usage), unicode(t.execution), unicode(t.checkpoint), t.agent_totals IS NULL,
    (SELECT 1 FROM turns x WHERE x.id = t.id),
    (SELECT 1 FROM turns x INDEXED BY turns_by_finished WHERE x.finished_at = t.finished_at LIMIT 1),
    (SELECT 1 FROM turn_requests x WHERE x.thread_id = t.thread_id AND x.request_id = '')
  FROM thread_deletions d CROSS JOIN turns t ON t.thread_id = d.thread_id WHERE d.root_id = ?`;

/** The bytes of a row of a table, in SQL. */
const rowBytes = (journal: Journal, { value }: HistoryTable): string => value === undefined ? '0' : bytesOf(journal.db, value);

/** What a thread holds in a table, counted to one row past a slice. */
const sizeOf = (journal: Journal, from: HistoryTable): string => {
  const { table, rows } = from;
  return `SELECT count(*) AS rows, total(bytes) AS bytes FROM (SELECT ${rowBytes(journal, from)} AS bytes FROM ${table} WHERE ${rows} LIMIT ${SLICE_ROWS + 1})`;
};

interface Size { rows: number; bytes: number }

/** Adds `size` to `sum`: false once they no longer fit one slice. */
function stillFits(sum: Size, size: Size): boolean {
  sum.rows += size.rows;
  sum.bytes += size.bytes;
  return sum.rows <= SLICE_ROWS && sum.bytes <= SLICE_BYTES;
}

function fitsOneSlice(journal: Journal, threadIds: string[]): boolean {
  const sum: Size = { rows: 0, bytes: 0 };
  return threadIds.every(id => HISTORY.every(from => stillFits(sum, journal.db.query(sizeOf(journal, from)).get(id) as Size)));
}

/** Has the Worker read what `eraseThreads` deletes at once of the family of `rootId`. */
export async function readFamilyAhead(journal: Journal, rootId: string): Promise<void> {
  const { ahead } = journal, sizes = HISTORY.map(from => sizeOf(journal, from));
  await ahead.rows(TOUCH_TURNS, rootId);
  const ids = (await ahead.rows<{ id: string }>('SELECT thread_id AS id FROM thread_deletions WHERE root_id = ?', rootId) ?? []).map(row => row.id);
  const sum: Size = { rows: 0, bytes: 0 };
  for (const id of ids) for (const sql of sizes) {
    const size = (await ahead.rows<Size>(sql, id))?.[0];
    if (size === undefined || !stillFits(sum, size)) return;
  }
  for (const id of ids) for (const { table, rows, touch } of HISTORY) await ahead.rows(`SELECT ${touch} FROM ${table} r WHERE ${rows}`, id);
}

interface Picked { key: number | string; bytes: number }

function nextPending(journal: Journal): string | null {
  const row = journal.db.query(`SELECT key FROM settings WHERE key >= ? AND key < ? ORDER BY key LIMIT 1`).get(PENDING, `${PENDING.slice(0, -1)};`) as { key: string } | null;
  return row === null ? null : row.key.slice(PENDING.length);
}

/**
 * Erases one slice of the history `eraseThreads` left, its pages read by the
 * Worker first; false once nothing is left. Each slice commits on its own and
 * the setting goes with the last one, so a core stopped in between goes on
 * from the rows that remain.
 */
export async function eraseHistoryOnce(journal: Journal, ahead?: ReadAhead): Promise<boolean> {
  if (journal.isClosed()) return false;
  const id = nextPending(journal);
  if (id === null) return false;
  for (const from of HISTORY) {
    const { table, rows, key, touch } = from;
    const pick = `SELECT ${key} AS key, ${rowBytes(journal, from)} AS bytes FROM ${table} WHERE ${rows} LIMIT ${SLICE_ROWS}`;
    const found = await ahead?.rows<Picked>(pick, id) ?? null;
    if (journal.isClosed()) return false;
    const picked = found ?? journal.timed('deleted history erase', () => journal.db.query(pick).all(id) as Picked[]);
    if (picked.length === 0) continue;
    let held = 0;
    const slice = picked.filter((row, at) => at === 0 || (held += picked[at - 1]!.bytes) + row.bytes <= SLICE_BYTES).map(row => row.key);
    const list = JSON.stringify(slice);
    await ahead?.rows(`SELECT ${touch} FROM ${table} r WHERE r.${key} IN (SELECT value FROM json_each(?))`, list);
    if (journal.isClosed()) return false;
    journal.timed('deleted history erase', () => journal.db.transaction(() => {
      // A rowid may name another thread's row by now: only this one's go.
      if (table === 'messages') {
        journal.db.query(`DELETE FROM native_agent_messages WHERE thread_id = ?1
          AND message_id IN (SELECT id FROM messages WHERE thread_id = ?1 AND rowid IN (SELECT value FROM json_each(?2)))`).run(id, list);
      }
      journal.db.query(`DELETE FROM ${table} WHERE ${rows} AND ${key} IN (SELECT value FROM json_each(?2))`).run(id, list);
      if (table === 'events') rewindTrailCursor(journal.db);
    })());
    return true;
  }
  journal.db.transaction(() => {
    eraseHistory(journal, id);
    journal.deleteSetting(`${PENDING}${id}`);
  })();
  return true;
}

const ERASE_FIRST_MS = 30_000;
/** The spacing of two slices. */
const ERASE_EVERY_MS = 50;
/** How often a journal with nothing to erase is looked at, as often as the trash is purged. */
const ERASE_IDLE_MS = 60_000;
const ERASE_RETRY_MS = 30_000;

/** Erases what the purge of the trash left, one slice per tick. Returns the stop. */
export function scheduleHistoryErase(journal: Journal, ahead: ReadAhead, onError: (message: string) => void): () => void {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let stopped = false;
  const arm = (delay: number): void => {
    if (stopped || journal.isClosed()) return;
    timer = setTimeout(pass, delay);
    timer.unref?.();
  };
  const pass = async (): Promise<void> => {
    timer = null;
    if (stopped || journal.isClosed()) return;
    // Its writes wait while the checkpoints catch up, as the compaction's do.
    if (journal.checkpoints?.behind === true) { arm(ERASE_RETRY_MS); return; }
    try {
      arm(await eraseHistoryOnce(journal, ahead) ? ERASE_EVERY_MS : ERASE_IDLE_MS);
    } catch (error) {
      if (journal.isClosed()) return;
      onError(`deleted history erase: ${messageOfError(error)}`);
      arm(ERASE_RETRY_MS);
    }
  };
  arm(ERASE_FIRST_MS);
  return () => {
    stopped = true;
    if (timer !== null) clearTimeout(timer);
    timer = null;
  };
}
