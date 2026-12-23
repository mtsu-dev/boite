/**
 * What a memory pass and a tidy read of a mochi's conversation. A mochi keeps
 * one thread for months, hundreds of MB of tool output, and the date of a
 * message sits behind its parts: asked by date alone, SQLite read the whole
 * thread, twice, after each of its turns. Only the user's messages have an
 * index by date, so the answers are found through their turns, newest first
 * (`turns_by_thread_queue`), and the turns further back are never opened.
 */
import type { Database } from 'bun:sqlite';

interface Answer { parts: string; created_at: number }
interface SaidRow extends Answer { role: 'user' | 'assistant' }

/** A picture or an artifact can still join a turn this long after it ended. */
const LATE_MS = 3_600_000;

/** The turns of a thread that started, newest first, until `far` says the rest is too old. */
function turnsBack(db: Database, threadId: string, far: (turnId: string) => boolean): void {
  // Its own statement: the walk stops early, and a cached statement left mid-iteration fails its next use.
  const turns = db.prepare('SELECT id FROM turns WHERE thread_id = ? AND started_at IS NOT NULL ORDER BY queued_at DESC, id DESC');
  try {
    for (const { id } of turns.iterate(threadId) as Iterable<{ id: string }>) if (far(id)) return;
  } finally { turns.finalize(); }
}

/** The last answer written before `at`, pictures and artifacts published alone left out. */
export function answerBefore(db: Database, threadId: string, at: number): Answer | null {
  const last = db.query(`SELECT parts, created_at FROM messages
    WHERE thread_id = ? AND turn_id = ? AND role = 'assistant' AND created_at < ?
    AND NOT (json_array_length(parts) = 1 AND json_extract(parts, '$[0].type') IN ('artifact', 'file'))
    ORDER BY created_at DESC, rowid DESC LIMIT 1`);
  let answer: Answer | null = null;
  turnsBack(db, threadId, id => (answer = last.get(threadId, id, at) as Answer | null) !== null);
  return answer;
}

/** What the user and the mochi said from `since` to `until`, newest first, its quiet turns and its compactions left out. */
export function saidBetween(db: Database, threadId: string, since: number, until: number, limit: number): SaidRow[] {
  const turnIds: string[] = [];
  const finished = db.query('SELECT finished_at AS at FROM turns WHERE id = ?');
  turnsBack(db, threadId, id => {
    turnIds.push(id);
    const { at } = finished.get(id) as { at: number | null };
    return at !== null && at < since - LATE_MS;
  });
  return db.query(`WITH said AS (
      SELECT rowid AS row FROM messages WHERE thread_id = ?1 AND role = 'user' AND created_at >= ?2 AND created_at < ?3
      UNION ALL
      SELECT rowid FROM messages WHERE thread_id = ?1 AND turn_id IN (SELECT value FROM json_each(?4)) AND role = 'assistant' AND created_at >= ?2 AND created_at < ?3
    )
    SELECT m.role, m.parts, m.created_at FROM said CROSS JOIN messages m ON m.rowid = said.row LEFT JOIN turns t ON t.id = m.turn_id
    WHERE COALESCE(t.quiet, 0) = 0 AND COALESCE(json_extract(t.execution, '$.operation'), '') NOT IN ('compact', 'keepalive')
    ORDER BY m.created_at DESC, m.rowid DESC LIMIT ?5`).all(threadId, since, until, JSON.stringify(turnIds), limit) as SaidRow[];
}
