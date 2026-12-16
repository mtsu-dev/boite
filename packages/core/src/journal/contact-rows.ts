import type { Database } from 'bun:sqlite';
import type { ThreadStatus } from '@boite/contracts';
import { parseJson } from './rows.ts';
import { VISIBLE_THREAD_ROWS } from './thread-rows.ts';

/** A thread as the agent directory describes it, its saved settings parsed as `Journal.getSetting` does (undefined when none). */
export interface ContactRow {
  id: string;
  title: string;
  status: ThreadStatus;
  providerId: string;
  model: string | null;
  branch: string | null;
  updatedAt: number;
  project: { name: string; archived: boolean } | null;
  lastCompletedAt: number | null;
  config: unknown;
  autoPause: unknown;
}

export interface ContactQuery {
  projectId?: string;
  /** Settings keys, each followed by the thread's id. */
  configKey: string;
  autoPauseKey: string;
  /**
   * Leaves out a thread whose saved `mode` is `off`, and with `remote` one whose saved `remote` is falsy.
   * A saved value SQLite cannot read as JSON (nested past its depth limit) is kept for the caller to judge.
   */
  remote: boolean;
  /** Whether a thread with no saved config, or a falsy one, qualifies: what its default config says. */
  unsaved: boolean;
  limit: number;
}

interface Row {
  id: string; title: string; status: ThreadStatus; provider_id: string; model: string | null; branch: string | null; updated_at: number;
  project_name: string | null; project_archived: number | null; last_completed_at: number | null; saved_config: string | null; auto_pause: string | null;
}

/** Whether the JSON at `path` in `column` is truthy once parsed in JavaScript; false when missing. */
function truthy(column: string, path: string): string {
  const value = `json_extract(${column}, '${path}')`;
  return `CASE json_type(${column}, '${path}') WHEN 'true' THEN 1 WHEN 'object' THEN 1 WHEN 'array' THEN 1
    WHEN 'integer' THEN ${value} <> 0 WHEN 'real' THEN ${value} <> 0 WHEN 'text' THEN ${value} <> '' ELSE 0 END`;
}

function contactSql(project: boolean, remote: boolean): string {
  const open = `NOT (json_type(saved.value, '$.mode') IS 'text' AND json_extract(saved.value, '$.mode') IS 'off')${remote ? ` AND ${truthy('saved.value', '$.remote')}` : ''}`;
  // The partial indexes on `updated_at` read the newest rows first, the one per project from its `project_id`.
  // Joined, the saved config is read once a row; `+status` keeps the last completion on the thread's own turns.
  return `SELECT t.id, t.title, t.status, t.provider_id, t.model, t.branch, t.updated_at, saved.value AS saved_config,
      (SELECT value FROM settings WHERE key = ?2 || t.id) AS auto_pause, p.name AS project_name, p.archived AS project_archived,
      (SELECT finished_at FROM turns WHERE thread_id = t.id AND +status = 'done' AND finished_at IS NOT NULL ORDER BY rowid DESC LIMIT 1) AS last_completed_at
    FROM (SELECT rowid AS row_order, id, project_id, title, status, provider_id, model, branch, updated_at ${VISIBLE_THREAD_ROWS}
        AND archived = 0 AND coalesce(team_id, '') = '' AND coalesce(debate_id, '') = ''${project ? ' AND project_id = ?5' : ''}) AS t
      LEFT JOIN settings saved ON saved.key = ?1 || t.id
      LEFT JOIN projects p ON p.id = t.project_id AND p.removed_at IS NULL
    WHERE CASE WHEN saved.value IS NULL THEN ?3 WHEN typeof(saved.value) <> 'text' OR NOT json_valid(saved.value) THEN 1
      WHEN ${truthy('saved.value', '$')} THEN ${open} ELSE ?3 END
    ORDER BY t.updated_at DESC, t.row_order LIMIT ?4`;
}

/**
 * The `limit` most recently updated live threads that may be contacts, no team or council chat,
 * in the order a stable sort of `listThreads` by update time gives.
 */
export function contactRows(db: Database, query: ContactQuery): ContactRow[] {
  const params: (string | number)[] = [query.configKey, query.autoPauseKey, query.unsaved ? 1 : 0, query.limit];
  if (query.projectId !== undefined) params.push(query.projectId);
  const rows = db.query(contactSql(query.projectId !== undefined, query.remote)).all(...params) as Row[];
  return rows.map(row => ({
    id: row.id, title: row.title, status: row.status, providerId: row.provider_id, model: row.model, branch: row.branch, updatedAt: row.updated_at,
    project: row.project_name === null ? null : { name: row.project_name, archived: Boolean(row.project_archived) },
    lastCompletedAt: row.last_completed_at,
    config: row.saved_config === null ? undefined : parseJson<unknown>(row.saved_config, `settings.value row ${query.configKey}${row.id}`),
    autoPause: row.auto_pause === null ? undefined : parseJson<unknown>(row.auto_pause, `settings.value row ${query.autoPauseKey}${row.id}`),
  }));
}
