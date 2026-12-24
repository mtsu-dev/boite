/*
 * Which native sessions the journal names. Read by the journal itself before
 * it erases incognito conversations, and by the transcript purge, so this
 * module has no runtime imports from the core.
 */

import type { Database } from 'bun:sqlite';
import type { Journal } from '../journal.ts';

/**
 * The provider session a turn ran in and the one its checkpoint names, as
 * their indexes store them: a row whose JSON is malformed indexes null
 * rather than failing the write. A query must repeat the expression exactly
 * for SQLite to use the index.
 */
export const TURN_EXECUTION_SESSION = "(CASE WHEN json_valid(execution) THEN json_extract(execution, '$.sessionId') END)";
export const TURN_CHECKPOINT_SESSION = "(CASE WHEN json_valid(checkpoint) THEN json_extract(checkpoint, '$.sessionId') END)";

export interface NativeSession {
  accountId: string;
  sessionId: string;
}

export interface OpenCodeDatabase {
  accountId: string;
  threadId: string;
}

export type TranscriptTarget = NativeSession | OpenCodeDatabase;

/** Remember only Boite-selected databases, across account changes and failed launches. */
export function noteOpenCodeDatabase(journal: Journal, threadId: string, accountId: string): void {
  const key = `opencode-db:${threadId}`;
  const accounts = (journal.getSetting(key) as string[] | undefined) ?? [];
  if (!accounts.includes(accountId)) journal.setSetting(key, [...accounts, accountId]);
}

/** A launch may have created SQLite files even if it never returned a session ID. */
export function threadDatabases(db: Database, ids: readonly string[]): OpenCodeDatabase[] {
  const rows = db.query(`SELECT t.value AS threadId, a.value AS accountId
    FROM json_each(?) t JOIN settings s ON s.key = 'opencode-db:' || t.value
    JOIN json_each(s.value) a WHERE a.type = 'text'`).all(JSON.stringify(ids));
  return rows as OpenCodeDatabase[];
}

export interface NamedSession {
  threadId: string;
  sessionId: string;
  /** The account the session ran under, when the journal says. */
  accountId: string | null;
}

function fieldOf(text: string | null, field: 'accountId' | 'sessionId'): string | null {
  if (text === null) return null;
  try {
    const value = (JSON.parse(text) as Record<string, unknown>)[field];
    return typeof value === 'string' && value.length > 0 ? value : null;
  } catch {
    return null;
  }
}

/** The sessions a thread keeps for a switch back to their accounts (`threads/account-sessions.ts`, setting `account-sessions:`). */
function savedSessions(db: Database, threadId: string): NativeSession[] {
  const row = db.query('SELECT value FROM settings WHERE key = ?').get(`account-sessions:${threadId}`) as { value: string } | null;
  if (row === null) return [];
  try {
    const saved = (JSON.parse(row.value) as { saved?: Record<string, { sessionId?: unknown }> }).saved ?? {};
    return Object.entries(saved).flatMap(([accountId, session]) => typeof session?.sessionId === 'string' && session.sessionId.length > 0 ? [{ accountId, sessionId: session.sessionId }] : []);
  } catch {
    return [];
  }
}

/**
 * Every session the threads ran on, with the account it ran under: the
 * current one, the ones kept for a switch back, and each turn's frozen
 * execution and checkpoint, which keep the sessions an account change or a
 * fresh retry left behind.
 */
export function threadSessions(db: Database, threadIds: readonly string[]): TranscriptTarget[] {
  const out = new Map<string, NativeSession>();
  const add = (accountId: string, sessionId: string | null) => {
    if (sessionId !== null) out.set(`${accountId}\0${sessionId}`, { accountId, sessionId });
  };
  const threadQuery = db.query('SELECT account_id, session_id FROM threads WHERE id = ?');
  const turnQuery = db.query('SELECT execution, checkpoint FROM turns WHERE thread_id = ?');
  for (const id of threadIds) {
    const thread = threadQuery.get(id) as { account_id: string; session_id: string | null } | null;
    if (thread === null) continue;
    add(thread.account_id, thread.session_id);
    for (const saved of savedSessions(db, id)) add(saved.accountId, saved.sessionId);
    for (const turn of turnQuery.all(id) as { execution: string | null; checkpoint: string | null }[]) {
      const accountId = fieldOf(turn.execution, 'accountId') ?? thread.account_id;
      add(accountId, fieldOf(turn.execution, 'sessionId'));
      add(accountId, fieldOf(turn.checkpoint, 'sessionId'));
    }
  }
  return [...out.values(), ...threadDatabases(db, threadIds)];
}

/**
 * Whether any thread still in the journal names the session: a fork can
 * resume its source's. Asked right before each removal, so a thread that
 * took the session up while the purge was waiting on the disk keeps it. Each
 * part goes through an index (`schema.ts`): on the settings a range of keys,
 * since a LIKE on the key reads the whole table.
 */
export function sessionReferenced(db: Database, sessionId: string): boolean {
  return db.query(`SELECT 1 FROM threads WHERE session_id = ?1
    UNION ALL SELECT 1 FROM settings WHERE key >= 'account-sessions:' AND key < 'account-sessions;' AND value LIKE '%' || ?1 || '%' AND json_valid(value)
      AND EXISTS (SELECT 1 FROM json_each(settings.value, '$.saved') AS saved WHERE json_extract(saved.value, '$.sessionId') = ?1)
    UNION ALL SELECT 1 FROM turns WHERE ${TURN_EXECUTION_SESSION} = ?1
    UNION ALL SELECT 1 FROM turns WHERE ${TURN_CHECKPOINT_SESSION} = ?1
    LIMIT 1`).get(sessionId) !== null;
}

/**
 * Every session the journal names with the thread that names it and the
 * account it ran under, deleted threads included: a provider session whose id
 * is not among them belongs to no conversation. A scan of every turn: run it
 * off the core's thread.
 */
export function namedSessions(db: Database): NamedSession[] {
  const rows = db.query(`SELECT id AS threadId, session_id AS sessionId, account_id AS accountId FROM threads WHERE session_id IS NOT NULL
    UNION SELECT u.thread_id, json_extract(u.execution, '$.sessionId'), COALESCE(json_extract(u.execution, '$.accountId'), t.account_id)
      FROM turns u JOIN threads t ON t.id = u.thread_id WHERE u.execution IS NOT NULL AND json_valid(u.execution)
    UNION SELECT u.thread_id, json_extract(u.checkpoint, '$.sessionId'), COALESCE(CASE WHEN json_valid(u.execution) THEN json_extract(u.execution, '$.accountId') END, t.account_id)
      FROM turns u JOIN threads t ON t.id = u.thread_id WHERE u.checkpoint IS NOT NULL AND json_valid(u.checkpoint)
    UNION SELECT substr(settings.key, ${'account-sessions:'.length + 1}), json_extract(saved.value, '$.sessionId'), saved.key FROM settings, json_each(settings.value, '$.saved') AS saved
      WHERE settings.key LIKE 'account-sessions:%' AND json_valid(settings.value)`).all() as { threadId: unknown; sessionId: unknown; accountId: unknown }[];
  return rows.flatMap(row => typeof row.threadId === 'string' && typeof row.sessionId === 'string' && row.sessionId.length > 0
    ? [{ threadId: row.threadId, sessionId: row.sessionId, accountId: typeof row.accountId === 'string' && row.accountId.length > 0 ? row.accountId : null }] : []);
}
