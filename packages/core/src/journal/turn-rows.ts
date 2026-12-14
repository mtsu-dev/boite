import type { Database } from 'bun:sqlite';
import type { AgentTotals, Turn } from '@boite/contracts';
import { parseJson, toTurn, type TurnRow } from './rows.ts';
import { usageGroups, type UsageGroup } from './usage-sums.ts';
import { writeTurnUsage } from './usage-slots.ts';

/** The last stated selection and its partial index exclude turns that never ran and cache pings. */
export const STATED_TURN = "started_at IS NOT NULL AND COALESCE(json_extract(execution, '$.operation'), '') <> 'keepalive'";

export function writeTurn(db: Database, turn: Turn): void {
  const usage = turn.usage === null ? null : JSON.stringify(turn.usage);
  const execution = turn.execution === undefined ? null : JSON.stringify(turn.execution);
  // Like writeThread, take the write lock before reading the old usage.
  // SQLite skips the busy timeout when upgrading a read transaction.
  db.transaction(() => {
    writeTurnUsage(db, { id: turn.id, thread_id: turn.threadId, finished_at: turn.finishedAt, usage, execution });
    // A Turn carries no Stop (`requestStop`): the row keeps the one it has, whatever Turn object is written over it.
    // Its wait on the user only grows (`markTurnWaiting`): a Turn object read before the last wait closed takes none of it back.
    db.query(
      `INSERT OR REPLACE INTO turns (id, thread_id, status, queued_at, started_at, finished_at, usage, error, execution, checkpoint, queue_hold, agent_totals, quiet, switched, stop_requested, waited, waiting_since)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, COALESCE((SELECT stop_requested FROM turns WHERE id = ?1), 0),
         NULLIF(MAX(COALESCE(?15, 0), COALESCE((SELECT waited FROM turns WHERE id = ?1), 0)), 0), (SELECT waiting_since FROM turns WHERE id = ?1))`,
    ).run(
      turn.id,
      turn.threadId,
      turn.status,
      turn.queuedAt,
      turn.startedAt,
      turn.finishedAt,
      usage,
      turn.error,
      execution,
      turn.checkpoint ? JSON.stringify(turn.checkpoint) : null,
      turn.queueHold ? JSON.stringify(turn.queueHold) : null,
      turn.agentTotals ? JSON.stringify(turn.agentTotals) : null,
      turn.quiet ? 1 : 0,
      turn.switched ? JSON.stringify(turn.switched) : null,
      turn.waited ?? null,
    );
  }).immediate();
}

/**
 * The running turn of a thread starts or stops standing on the user's answer
 * (`threads/lifecycle.ts`): a wait that closes adds to its `waited`.
 */
export function markTurnWaiting(db: Database, threadId: string, waiting: boolean, at: number): void {
  if (waiting) db.query("UPDATE turns SET waiting_since = ? WHERE thread_id = ? AND status = 'running' AND waiting_since IS NULL").run(at, threadId);
  else db.query(`UPDATE turns SET waited = COALESCE(waited, 0) + MAX(0, ?1 - waiting_since), waiting_since = NULL
    WHERE thread_id = ?2 AND status = 'running' AND waiting_since IS NOT NULL`).run(at, threadId);
}

/** How long the turn this thread now runs already stood on the user, or null when none runs. */
export function runningWaited(db: Database, threadId: string): number | null {
  return (db.query("SELECT MAX(COALESCE(waited, 0)) AS waited FROM turns WHERE thread_id = ? AND status = 'running'").get(threadId) as { waited: number | null } | null)?.waited ?? null;
}

/** A turn that closes closes its wait at `at` too: how long it stood on the user in all, undefined when it never did. */
export function closeTurnWait(db: Database, turnId: string, at: number): number | undefined {
  db.query('UPDATE turns SET waited = COALESCE(waited, 0) + MAX(0, ?1 - waiting_since), waiting_since = NULL WHERE id = ?2 AND waiting_since IS NOT NULL').run(at, turnId);
  return (db.query('SELECT waited FROM turns WHERE id = ?').get(turnId) as { waited: number | null } | null)?.waited || undefined;
}

/**
 * Records the user's explicit Stop on its turn's row (`Journal.requestStop`): no
 * settlement or stale write clears it, and removing the turn takes it. False
 * when no such turn is in the journal.
 */
export function requestTurnStop(db: Database, turnId: string): boolean {
  return db.query('UPDATE turns SET stop_requested = 1 WHERE id = ?').run(turnId).changes > 0;
}

/** Whether the user stopped this turn: its continuations, cuts and dispatch are refused, whatever settled since. */
export function turnStopRequested(db: Database, turnId: string): boolean {
  return (db.query('SELECT stop_requested FROM turns WHERE id = ?').get(turnId) as { stop_requested: number } | null)?.stop_requested === 1;
}

/**
 * One turn of a thread picked in SQL, so a thread with thousands of turns
 * reads one row, not its history. Newest first by rowid, which is what
 * `listTurns(threadId)` ends with; `queued` takes the oldest. `conversation`
 * leaves out a cache keepalive's pings, which are not the conversation's turns.
 */
const ONE_TURN = {
  running: "SELECT * FROM turns WHERE thread_id = ? AND status = 'running' ORDER BY rowid DESC LIMIT 1",
  last: 'SELECT * FROM turns WHERE thread_id = ? ORDER BY rowid DESC LIMIT 1',
  conversation: "SELECT * FROM turns WHERE thread_id = ? AND COALESCE(json_extract(execution, '$.operation'), '') <> 'keepalive' ORDER BY rowid DESC LIMIT 1",
  // The last turn that started before `?2` did, cache pings aside: what the transcript last stated (`threads/switch-notice.ts`).
  stated: `SELECT * FROM turns WHERE thread_id = ?1 AND id <> ?2 AND ${STATED_TURN} ORDER BY started_at DESC, rowid DESC LIMIT 1`,
  ended: "SELECT * FROM turns WHERE thread_id = ? AND status NOT IN ('queued', 'running') ORDER BY rowid DESC LIMIT 1",
  queued: "SELECT * FROM turns WHERE thread_id = ? AND status = 'queued' AND json_extract(execution, '$.operation') = ? ORDER BY rowid LIMIT 1",
} as const;

export function oneTurn(db: Database, which: keyof typeof ONE_TURN, ...params: string[]): Turn | null {
  const row = db.query(ONE_TURN[which]).get(...params) as TurnRow | null;
  return row === null ? null : toTurn(row);
}

/** Primary-key page lookups plus the small active-turn index, in journal order. */
export function pageTurns(db: Database, threadId: string, turnIds: Iterable<string>): Turn[] {
  // CROSS JOIN starts with the requested ids instead of scanning the thread's
  // history. UNION deduplicates an active turn also referenced by the page.
  const rows = db.query(`SELECT * FROM turns WHERE rowid IN (
    SELECT t.rowid FROM json_each(?2) ids CROSS JOIN turns t ON t.id = ids.value WHERE t.thread_id = ?1
    UNION SELECT rowid FROM turns WHERE thread_id = ?1 AND status IN ('running', 'queued')
  ) ORDER BY rowid`).all(threadId, JSON.stringify([...turnIds])) as TurnRow[];
  return rows.map(toTurn);
}

/**
 * What one agent session already used, for an agent that restores its own
 * totals on resume: the last `agentTotals` a turn of the thread in session
 * generation `generation` recorded, except `exceptTurnId`. The agent starts
 * from those, which can be less than the sum of the session's turns: a process
 * that started from zero left the earlier ones out. Turns recorded before
 * those totals fall back to that sum: `groups`, which `usage.ts` reads. A
 * turn with no recorded generation counts in none.
 */
/**
 * What an agent session used before `exceptTurnId`: the turns of `generation`,
 * or of each listed one for a session that ran on several (a session a switch
 * back resumed, `threads/account-sessions.ts`). Totals a turn reported on the
 * generation it moved to (`AgentTotals.sessionGeneration`) count for that one.
 */
export function sumSessionUsage(db: Database, threadId: string, generation: number | readonly number[], exceptTurnId: string): SessionUsage {
  const generations = JSON.stringify(typeof generation === 'number' ? [generation] : generation);
  const reported = db.query(`SELECT id, agent_totals FROM turns WHERE thread_id = ? AND id <> ? AND agent_totals IS NOT NULL
    AND COALESCE(json_extract(agent_totals, '$.sessionGeneration'), json_extract(execution, '$.sessionGeneration')) IN (SELECT value FROM json_each(?))
    ORDER BY rowid DESC LIMIT 1`)
    .get(threadId, exceptTurnId, generations) as { id: string; agent_totals: string } | null;
  if (reported !== null) return { reported: parseJson<AgentTotals>(reported.agent_totals, `turns.agent_totals of ${reported.id}`), groups: [] };
  return { reported: null, groups: usageGroups(db, { where: "t.thread_id = ? AND t.id <> ? AND json_extract(t.execution, '$.sessionGeneration') IN (SELECT value FROM json_each(?))" }, threadId, exceptTurnId, generations) };
}

/** An agent session's last reported totals, or the groups of its turns to sum. */
export interface SessionUsage {
  reported: AgentTotals | null;
  groups: UsageGroup[];
}
