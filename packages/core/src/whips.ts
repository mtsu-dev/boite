/**
 * The Whip's tally (docs/internals/whips.md): one row per crack in the
 * journal (`journal/whips.ts`), with the conversation open at that moment
 * named as it was then, and its sums per day, conversation and model for the
 * Usage page and the rich presence.
 */
import type { Database } from 'bun:sqlite';
import { deviceBound, WHIP_RANKING, type ThreadId, type WhipModelCount, type WhipStats, type WhipThreadCount } from '@boite/contracts';
import type { Core } from './core.ts';
import { notFound } from './errors.ts';
import { turnRoute } from './journal/usage-sums.ts';
import { VISIBLE_THREAD_ROWS } from './journal/thread-rows.ts';

/** The provider and model the conversation runs: its latest turn's route, or its own choice before any turn. */
function routeOf(db: Database, thread: { id: ThreadId; providerId: string; model: string | null }): { providerId: string; model: string | null } {
  const row = db.query('SELECT execution FROM turns WHERE thread_id = ? AND execution IS NOT NULL ORDER BY queued_at DESC, rowid DESC LIMIT 1').get(thread.id) as { execution: string } | null;
  const execution = row === null ? null : readExecution(row.execution);
  if (execution === null) return { providerId: thread.providerId, model: thread.model };
  const route = turnRoute(execution, { provider_id: thread.providerId, model: thread.model });
  // A turn on the default model reads null, as in the usage, even if another model is picked since.
  return { providerId: route.provider_id, model: route.model };
}

function readExecution(text: string): { providerId?: unknown; model?: unknown } | null {
  try {
    const value = JSON.parse(text) as unknown;
    return typeof value === 'object' && value !== null ? value as { providerId?: unknown; model?: unknown } : null;
  } catch { return null; }
}

/** Keeps one crack, at `now`, on `threadId` or on no conversation. */
export function recordWhip(core: Core, threadId: ThreadId | null, now = Date.now()): { at: number } {
  const db = core.journal.db;
  if (threadId === null) {
    db.query('INSERT INTO whips (at) VALUES (?)').run(now);
    return { at: now };
  }
  const thread = core.journal.getThread(threadId);
  if (thread === null) throw notFound(`threadId: no thread ${threadId}`, { field: 'threadId' });
  // A private conversation leaves no trace once erased: its crack names nothing, not even its model.
  if (thread.incognito === true || thread.incognitoParent === true) {
    db.query('INSERT INTO whips (at) VALUES (?)').run(now);
    return { at: now };
  }
  const route = routeOf(db, thread);
  db.query('INSERT INTO whips (at, thread_id, title, project_id, provider_id, model) VALUES (?, ?, ?, ?, ?, ?)')
    .run(now, thread.id, thread.title, thread.projectId, route.providerId, route.model);
  return { at: now };
}

/**
 * The cracks over `edges`. A device reads the conversations it can still
 * open by name; the others count in the total and the models, as cracks on no
 * conversation.
 */
export function whipStats(core: Core, edges: number[], visibleOnly: boolean): WhipStats {
  const db = core.journal.db;
  const from = edges[0]!;
  const to = edges[edges.length - 1]!;
  const buckets = edges.slice(1).map(() => 0);
  const times = db.query('SELECT at FROM whips WHERE at >= ? AND at < ? ORDER BY at').values(from, to) as [number][];
  let bucket = 0;
  for (const [at] of times) {
    while (at >= edges[bucket + 1]!) bucket += 1;
    buckets[bucket]! += 1;
  }
  // The latest row of each conversation names it: its title and model on its last crack.
  const threadRows = db.query(`SELECT thread_id, COUNT(*) AS count, MAX(at) AS last_at,
      (SELECT title FROM whips w2 WHERE w2.thread_id = w.thread_id AND w2.at >= ?1 AND w2.at < ?2 ORDER BY at DESC, rowid DESC LIMIT 1) AS title,
      (SELECT project_id FROM whips w2 WHERE w2.thread_id = w.thread_id AND w2.at >= ?1 AND w2.at < ?2 ORDER BY at DESC, rowid DESC LIMIT 1) AS project_id,
      (SELECT provider_id FROM whips w2 WHERE w2.thread_id = w.thread_id AND w2.at >= ?1 AND w2.at < ?2 ORDER BY at DESC, rowid DESC LIMIT 1) AS provider_id,
      (SELECT model FROM whips w2 WHERE w2.thread_id = w.thread_id AND w2.at >= ?1 AND w2.at < ?2 ORDER BY at DESC, rowid DESC LIMIT 1) AS model
    FROM whips w WHERE at >= ?1 AND at < ?2 AND thread_id IS NOT NULL
    GROUP BY thread_id ORDER BY count DESC, last_at DESC`).all(from, to) as { thread_id: string; count: number; last_at: number; title: string | null; project_id: string | null; provider_id: string | null; model: string | null }[];
  const shown = visibleOnly ? visibleThreads(db, threadRows.map(row => row.thread_id)) : null;
  const named = shown === null ? threadRows : threadRows.filter(row => shown.has(row.thread_id));
  const threads: WhipThreadCount[] = named.slice(0, WHIP_RANKING).map(row => ({
    threadId: row.thread_id,
    title: row.title ?? '',
    projectId: row.project_id,
    providerId: row.provider_id ?? '',
    model: row.model,
    count: row.count,
    lastAt: row.last_at,
  }));
  const models: WhipModelCount[] = (db.query(`SELECT provider_id, model, COUNT(*) AS count FROM whips
      WHERE at >= ? AND at < ? AND provider_id IS NOT NULL GROUP BY provider_id, model ORDER BY count DESC, provider_id, model`)
    .all(from, to) as { provider_id: string; model: string | null; count: number }[])
    .map(row => ({ providerId: row.provider_id, model: row.model, count: row.count }));
  const total = times.length;
  const attributed = named.reduce((sum, row) => sum + row.count, 0);
  const all = db.query('SELECT COUNT(*) AS count, MAX(at) AS last_at FROM whips').get() as { count: number; last_at: number | null };
  return { edges, buckets, total, unattributed: total - attributed, threads, models, allTime: all.count, lastAt: all.last_at };
}

function visibleThreads(db: Database, ids: readonly string[]): Set<string> {
  const rows = db.query(`SELECT id ${VISIBLE_THREAD_ROWS} AND id IN (SELECT value FROM json_each(?))`).all(JSON.stringify(ids)) as { id: string }[];
  return new Set(rows.map(row => row.id));
}

export function registerWhipMethods(core: Core): void {
  // The params reached here through their rules in contracts' `rpc-params.ts`.
  core.router.register('whips.record', params => recordWhip(core, params.threadId));
  core.router.register('whips.stats', (params, { connection }) => whipStats(core, params.edges, deviceBound(connection.identity.principal)));
}
