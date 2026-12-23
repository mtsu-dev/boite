import { Database } from 'bun:sqlite';
import { MESSAGE_PAGE_MAX_BYTES } from '@boite/contracts';
import type {
  Account,
  DeletedThreadSummary,
  Message,
  MessagePart,
  PairingRole,
  Project,
  ProcessRecord,
  QuestionRequest,
  ThreadSummary,
  Timestamp,
  Turn,
} from '@boite/contracts';
import { isNativeAgentPart } from './journal/native-agent-parts.ts';
import { eraseThreadApps } from './journal/panel-apps.ts';
import { TRAIL_ONLY, UNWRITTEN, pruneOldEvents, pruneTrail, rewindTrailCursor, trailOf } from './journal/trail.ts';
import { analyze, staleStatistics } from './journal/statistics.ts';
import { hydrate, hydratePart, type HydrateOptions } from './journal/part-blobs.ts';
import { migrate } from './journal/schema.ts';
import { openAsyncQuestions, projectQuestion } from './journal/questions.ts';
import { PROCESS_COLUMNS, PROCESS_FROM, ProcessRows } from './journal/processes.ts';
import { archivedThreadCounts, getProject, listProjects, projectIconImage, projectIcons, putProjectIcon, type ProjectIconImage } from './journal/project-rows.ts';
import { cachePages, runWrite } from './journal/statements.ts';
import { WAL_LIMIT_BYTES, WalCheckpoints, type WalCheckpointOptions } from './journal/wal-checkpoints.ts';
import { toAccount, toMessage, toProcess, toThread, toTurn } from './journal/rows.ts';
import { ensureThreadIndexes, REMOVED_PROJECTS, restoreDeletedRows, threadsWhere, VISIBLE_THREAD_ROWS, VISIBLE_THREADS, writeThread } from './journal/thread-rows.ts';
import { SettingsCache } from './journal/settings-cache.ts';
import { installThreadVersionTriggers, threadContentStamp } from './journal/thread-versions.ts';
import { oneTurn, pageTurns, requestTurnStop, sumSessionUsage, turnStopRequested, writeTurn, type SessionUsage } from './journal/turn-rows.ts';
import type { AccountRow, MessageRow, ProcessRow, ProjectIconRow, ThreadRow, TurnRow } from './journal/rows.ts';
import type { DetectedIcon as StoredProjectIcon } from './project-icons.ts';
import { copyStoredParts, foldStreamingParts, StreamBuffer } from './journal/stream-buffer.ts';
import { requestSince } from './journal/request-since.ts';
import { threadStats } from './journal/thread-stats.ts';
import { eraseThreadUsage } from './journal/usage-slots.ts';
import { keepRemovedTurnUsage, usageByBucket, usageByThread, usageOfTree, type UsageGroupRow, type UsageSumRow, type UsageThreadRow } from './journal/usage-sums.ts';
import { sent, type Projection } from './journal/sent.ts';
import { threadSessions, type TranscriptTarget } from './threads/native-sessions.ts';
import { deleteComposerInput } from './journal/composer-assets.ts';

export interface JournalOptions {
  /** Where a write that fails on a timer, with no caller to throw to, is reported. */
  onError?: (message: string) => void;
  /** Overrides the WAL checkpoint thresholds, for tests (`journal/wal-checkpoints.ts`). */
  checkpoints?: WalCheckpointOptions;
}

/** What `listMessagePage` hands back: the page itself and the cursor for what is behind it. */
export interface MessagePage {
  /** The rows as journalled: a resume proof covers what a page deferred too. */
  messages: Message[];
  /** The same messages as `project` sends them; the stored ones when the read is internal. */
  sent: Message[];
  before: string | null;
}

export interface JournalEvent {
  type: string;
  threadId: string | null;
  version: number;
  payload: unknown;
  ts?: Timestamp;
}

/** A paired client. The token is stored hashed: the journal never holds a credential. */
export interface SessionRow {
  id: string;
  token_hash: string;
  client_name: string;
  client_version: string;
  /** What the pairing link granted: `owner` says hello as the owner. */
  role: PairingRole;
  created_at: number;
  last_seen_at: number;
}

/**
 * Append-only event log plus the projections the RPC reads from. Every write
 * goes through `append`, which puts the event and the projection update in the
 * same transaction.
 */
export class Journal {
  readonly db: Database;
  collectComposerAssets?: (assetIds: string[]) => void;
  /** The streaming write path: deltas and the parts of messages still streaming. */
  readonly stream: StreamBuffer;
  private readonly processes: ProcessRows;
  private readonly settingsCache: SettingsCache;
  private readonly turnListeners = new Set<(turn: Turn) => void>();
  private readonly onError: (message: string) => void;
  private closed = false;
  #incognitoSessions: TranscriptTarget[] = [];
  /** Checkpoints the WAL off the event loop; null for a database without a WAL file. */
  readonly checkpoints: WalCheckpoints | null = null;
  /** The schema version found on disk and the one after migration, for the startup log. */
  schema = { from: 0, to: 0 };

  constructor(file: string, options: JournalOptions = {}) {
    this.onError = options.onError ?? ((message) => console.error(message));
    this.db = cachePages(new Database(file, { create: true }));
    this.stream = new StreamBuffer(this.db, this, this.onError);
    this.processes = new ProcessRows(this.db);
    this.settingsCache = new SettingsCache(this.db);
    try {
      if ((this.db.query('PRAGMA page_count').get() as { page_count: number }).page_count === 0) this.db.exec('PRAGMA auto_vacuum = INCREMENTAL');
      this.db.exec('PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000');
      this.db.exec(`PRAGMA journal_size_limit = ${options.checkpoints?.limitBytes ?? WAL_LIMIT_BYTES}`);
      this.schema = this.db.transaction(() => migrate(this.db, file))();
      ensureThreadIndexes(this.db);
      installThreadVersionTriggers(this.db);
      foldStreamingParts(this.db);
      this.purgeIncognitoThreads();
      this.checkpoints = WalCheckpoints.start(this.db, file, this.onError, options.checkpoints, () => this.db.exec('PRAGMA shrink_memory'));
    } catch (error) {
      this.checkpoints?.close();
      this.db.close(false);
      throw error;
    }
  }

  append<T>(event: JournalEvent, apply: (db: Database) => T): T {
    this.flushDeltas();
    return this.db.transaction((): T => { this.writeEvent(event); return apply(this.db); })();
  }

  appendDelta(threadId: string, messageId: string, partIndex: number, text: string): void {
    this.stream.appendDelta(threadId, messageId, partIndex, text);
  }

  flushDeltas(): void { this.stream.flushDeltas(); }
  flushDeltasFor(threadId: string): void { this.stream.flushDeltas(threadId); }
  persistMessages(): void { this.stream.persistMessages(); }

  /**
   * The turn is over: whatever message its driver left open is written and no
   * longer held in memory. Its state stays what the driver left.
   */
  releaseTurn(turnId: string): void {
    this.stream.releaseTurn(turnId);
  }

  isClosed(): boolean {
    return this.closed;
  }

  /** Events written before `before` among the `limit` oldest (`journal/trail.ts`); 0 when none is left at the front. */
  pruneEvents(before: number, limit: number): number {
    return this.closed ? 0 : pruneOldEvents(this.db, before, limit);
  }

  /** Trail events written before `before`, walked forward from `afterId` (`journal/trail.ts`). */
  pruneTrail(afterId: number, before: number, limit: number): { through: number; done: boolean } {
    return this.closed ? { through: afterId, done: true } : pruneTrail(this.db, afterId, before, limit);
  }

  /** The `ANALYZE` statements stale now, to run one per tick (`journal/statistics.ts`). */
  staleStatistics(all = false): string[] {
    return this.closed ? [] : staleStatistics(this.db, all);
  }

  analyze(statement: string): void {
    if (!this.closed) analyze(this.db, statement);
  }

  close(): void {
    if (this.closed) return;
    try {
      this.flushDeltas();
      this.stream.writeRows();
      this.purgeIncognitoThreads();
    } finally {
      this.stream.clear();
      this.closed = true;
      this.checkpoints?.close();
      this.db.close(false);
    }
  }

  // -- projects -------------------------------------------------------------

  putProject(project: Project): void {
    this.db
      .query(`INSERT OR REPLACE INTO projects (id, name, path, created_at, archived, worktree_default, removed_at)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, (SELECT removed_at FROM projects WHERE id = ?1))`)
      .run(project.id, project.name, project.path, project.createdAt, project.archived === true ? 1 : 0, project.worktreeDefault === true ? 1 : 0);
  }

  archivedThreadCounts(): Map<string, { archived: number; done: number; activity: number | null }> {
    return archivedThreadCounts(this.db);
  }

  projectIcons(): Map<string, ProjectIconRow> { return projectIcons(this.db); }
  projectIconImage(projectId: string): ProjectIconImage | null { return projectIconImage(this.db, projectId); }
  putProjectIcon(projectId: string, icon: StoredProjectIcon, checkedAt: number): void {
    putProjectIcon(this.db, projectId, icon, checkedAt);
  }

  getProject(projectId: string): Project | null { return getProject(this.db, projectId); }
  listProjects(): Project[] { return listProjects(this.db, false); }
  listRemovedProjects(): Project[] { return listProjects(this.db, true); }

  removeProject(projectId: string, at: number): void {
    this.db.query('UPDATE projects SET removed_at = ? WHERE id = ?').run(at, projectId);
  }

  restoreProject(projectId: string, name: string): void {
    this.db.query('UPDATE projects SET removed_at = NULL, archived = 0, name = ? WHERE id = ?').run(name, projectId);
  }

  // -- threads --------------------------------------------------------------

  /**
   * Every thread row written, created, moved, restored or set running passes
   * here first. The core refuses a row that would work in a checkout a
   * removal holds (`checkouts.ts`); a throw rolls back the write around it.
   */
  admitThread: (thread: ThreadSummary) => void = () => {};

  putThread(thread: ThreadSummary): void { this.admitThread(thread); writeThread(this.db, thread); }

  getThread(threadId: string): ThreadSummary | null {
    const row = this.db.query(`${VISIBLE_THREADS} AND id = ?`).get(threadId) as ThreadRow | null;
    return row === null ? null : toThread(row);
  }

  /** A removed project's conversations still own their checkpoints. */
  retainsThread(threadId: string): boolean {
    return this.db.query('SELECT 1 FROM threads WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM thread_deletions WHERE thread_id = ?1)').get(threadId) !== null;
  }

  listThreads(projectId?: string, { includeArchived = true } = {}): ThreadSummary[] {
    const visible = includeArchived ? '' : 'AND archived = 0';
    return projectId === undefined ? threadsWhere(this.db, visible) : threadsWhere(this.db, `${visible} AND project_id = ?`, projectId);
  }

  /** The root and its direct children, using the thread and parent indexes. */
  listThreadFamily(threadId: string): ThreadSummary[] {
    return threadsWhere(this.db, 'AND (id = ? OR parent_thread_id = ?)', threadId, threadId);
  }

  listChildren(threadId: string, projectId: string | null): ThreadSummary[] {
    return projectId === null ? threadsWhere(this.db, 'AND parent_thread_id = ?', threadId)
      : threadsWhere(this.db, 'AND parent_thread_id = ? AND project_id = ?', threadId, projectId);
  }

  listThreadsOnBranch(cwd: string, branch: string): ThreadSummary[] {
    return threadsWhere(this.db, 'AND cwd = ? AND branch = ?', cwd, branch);
  }

  /** Every folder a thread row names, deleted threads included, read from the index on it alone: far fewer than threads once agents retire by the thousand. */
  threadFolders(): string[] {
    return (this.db.query('SELECT DISTINCT cwd FROM threads').all() as { cwd: string }[]).map(row => row.cwd);
  }
  listThreadsInFolders(folders: readonly string[]): ThreadSummary[] { return threadsWhere(this.db, 'AND cwd IN (SELECT value FROM json_each(?))', JSON.stringify(folders)); }

  hasThreadsWithStatus(statuses: readonly ThreadSummary['status'][]): boolean {
    return this.db.query(`SELECT 1 ${VISIBLE_THREAD_ROWS} AND status IN (SELECT value FROM json_each(?)) LIMIT 1`).get(JSON.stringify(statuses)) !== null;
  }

  /** Startup reads: only the threads each recovery acts on, not every thread's JSON. */
  listChildThreads(): ThreadSummary[] { return threadsWhere(this.db, "AND parent_thread_id IS NOT NULL AND parent_thread_id <> ''"); }
  /** Subagents that may still have work to stop: not archived, or at work again in the archive. */
  listOpenChildThreads(): ThreadSummary[] { return threadsWhere(this.db, "AND parent_thread_id IS NOT NULL AND parent_thread_id <> '' AND (archived = 0 OR status IN ('running', 'queued', 'waiting'))"); }
  listThreadsIn(ids: Iterable<string>): ThreadSummary[] { return threadsWhere(this.db, 'AND id IN (SELECT value FROM json_each(?))', JSON.stringify([...ids])); }
  listThreadsWithStatus(statuses: readonly ThreadSummary['status'][]): ThreadSummary[] { return threadsWhere(this.db, 'AND status IN (SELECT value FROM json_each(?))', JSON.stringify(statuses)); }
  /** Threads whose title state may ask for a refinement; the caller reads the flag. */
  listThreadsWithTitleState(): ThreadSummary[] { return threadsWhere(this.db, "AND title_state LIKE '%needsRefinement%'"); }

  /** Keep full hydration's corruption errors before startup recovery writes. */
  validateVisibleThreadJson(): void {
    // SQLite's JSON depth and storage-type rules differ from the JavaScript row parser.
    const candidates = this.db.query(`SELECT id FROM threads WHERE id NOT IN (SELECT thread_id FROM thread_deletions)
      AND ((context IS NOT NULL AND (typeof(context) <> 'text' OR NOT json_valid(context)))
        OR (prompt_cache IS NOT NULL AND (typeof(prompt_cache) <> 'text' OR NOT json_valid(prompt_cache)))
        OR (title_state IS NOT NULL AND title_state <> '' AND (typeof(title_state) <> 'text' OR NOT json_valid(title_state)))) ORDER BY rowid`).all() as { id: string }[];
    for (const thread of candidates) this.getThread(thread.id);
  }

  /** Hide the stopped family while keeping its rows and deletion time across restarts. */
  stageThreadDeletion(rootId: string, threads: ThreadSummary[]): void {
    this.flushDeltas();
    this.stream.writeRows(new Set(threads.map(t => t.id))); // Forgotten below: a restore needs whole rows.
    const now = Date.now();
    this.db.transaction(() => {
      for (const thread of threads) {
        this.db.query('INSERT INTO thread_deletions VALUES (?, ?, ?, ?)').run(thread.id, rootId, thread.archived ? 1 : 0, now);
        this.db.query('UPDATE threads SET done_at = NULL WHERE id = ?').run(thread.id);
      }
    })();
    this.stream.forgetThreads(new Set(threads.map(t => t.id)));
  }

  listDeletedThreads(): DeletedThreadSummary[] {
    const rows = this.db.query(`SELECT t.*, d.deleted_at, (SELECT MAX(created_at) FROM messages WHERE thread_id = t.id AND role = 'user') AS last_user_message_at
      FROM threads t JOIN thread_deletions d ON t.id = d.thread_id
      WHERE d.root_id = t.id AND (t.project_id IS NULL OR t.project_id NOT IN (${REMOVED_PROJECTS}))
      ORDER BY d.deleted_at DESC, d.rowid DESC`).all() as (ThreadRow & { deleted_at: number })[];
    return rows.map(row => ({ ...toThread(row), deletedAt: row.deleted_at }));
  }

  restoreDeletedThreads(rootId: string): string[] { return restoreDeletedRows(this.db, rootId, this.admitThread); }

  /**
   * Incognito conversations and the sub-threads they started. Their native
   * sessions wait in `takeIncognitoSessions` for the core, which alone knows
   * which account directories it may clean.
   */
  purgeIncognitoThreads(): void {
    // Almost always none: then the family query is never run.
    const roots = (this.db.query('SELECT id FROM threads WHERE incognito = 1').all() as { id: string }[]).map(row => row.id);
    if (roots.length === 0) return;
    const children = this.db.query(`SELECT id FROM threads WHERE parent_thread_id IN (${roots.map(() => '?').join(', ')})`).all(...roots) as { id: string }[];
    const ids = [...roots, ...children.map(row => row.id)];
    this.#incognitoSessions.push(...threadSessions(this.db, ids));
    this.deleteThreads(ids);
  }

  /** The native sessions of the incognito conversations erased since the last call. */
  takeIncognitoSessions(): TranscriptTarget[] {
    return this.#incognitoSessions.splice(0);
  }

  /** Purge expired families atomically, using their root's deletion time; `beforeDelete` reads their rows last. */
  purgeDeletedThreads(before: number, beforeDelete?: (threadIds: string[]) => void): number {
    if (this.closed) return 0;
    const rows = this.db.query(`SELECT thread_id FROM thread_deletions WHERE root_id IN
      (SELECT root_id FROM thread_deletions WHERE thread_id = root_id AND deleted_at <= ?)`)
      .all(before) as { thread_id: string }[];
    if (rows.length > 0) beforeDelete?.(rows.map(row => row.thread_id));
    this.deleteThreads(rows.map(row => row.thread_id), { keepUsage: true });
    return rows.length;
  }

  /**
   * Purges one deleted family whatever its age, keeping its usage: the archive
   * holds its conversations by then (`transcripts/engine.ts`). Nothing goes
   * unless `rootId` is still deleted since `deletedAt`: a family restored, or
   * restored and deleted again, stays. `beforeDelete` reads their rows last.
   */
  purgeDeletedFamily(rootId: string, deletedAt: number, beforeDelete?: (threadIds: string[]) => void): string[] {
    if (this.closed) return [];
    const rows = this.db.query(`SELECT thread_id FROM thread_deletions WHERE root_id = ?1
      AND EXISTS (SELECT 1 FROM thread_deletions WHERE thread_id = ?1 AND root_id = ?1 AND deleted_at = ?2)`).all(rootId, deletedAt) as { thread_id: string }[];
    const ids = rows.map(row => row.thread_id);
    if (ids.length > 0) beforeDelete?.(ids);
    this.deleteThreads(ids, { keepUsage: true });
    return ids;
  }

  /** Erase conversation history and its dependent records in one transaction, before client notifications. */
  deleteThreads(threadIds: string[], options: { keepUsage?: boolean } = {}): void {
    if (threadIds.length === 0) return;
    // Foreign keys are off: clear dependent records, including unsent composer input.
    this.db.transaction(() => {
      // Trash purge keeps what the usage page counts of the turns; an incognito erase does not.
      if (options.keepUsage === true) keepRemovedTurnUsage(this.db, threadIds);
      // Their turns leave the usage page's slots; the copies just kept count again under no project.
      eraseThreadUsage(this.db, threadIds);
      eraseThreadApps(this, threadIds);
      for (const table of ['background_observations', 'turn_requests', 'turns', 'messages', 'native_agent_messages', 'part_blobs', 'streaming_parts', 'media_previews', 'media_displays', 'processes', 'command_lines', 'coordination_letters', 'coordination_wakes', 'events', 'pending_questions']) {
        const query = this.db.query(`DELETE FROM ${table} WHERE thread_id = ?`);
        for (const id of threadIds) query.run(id);
      }
      rewindTrailCursor(this.db);
      for (const id of threadIds) {
        // A conversation's terminals use separate process groups and trace keys.
        for (const table of ['processes', 'command_lines']) this.db.query(`DELETE FROM ${table} WHERE thread_id = 'terminal:' || ?1 OR (thread_id > 'terminal:' || ?1 || ':' AND thread_id < 'terminal:' || ?1 || ';')`).run(id);
        this.db.query('DELETE FROM delegated_agents WHERE thread_id = ? OR root_id = ?').run(id, id);
        this.db.query('DELETE FROM delegation_messages WHERE root_id = ? OR sender_id = ? OR recipient_id = ?').run(id, id, id);
        this.db.query('DELETE FROM workflow_steps WHERE thread_id = ? OR run_id IN (SELECT id FROM workflow_runs WHERE root_id = ?)').run(id, id);
        this.db.query('DELETE FROM workflow_requests WHERE run_id IN (SELECT id FROM workflow_runs WHERE root_id = ?)').run(id);
        this.db.query('DELETE FROM workflow_runs WHERE root_id = ?').run(id);
        deleteComposerInput(this.db, id, this.collectComposerAssets);
        for (const prefix of ['merged-pr-archive:', 'linked-pull-requests:', 'pr-watches:', 'activity:', 'activity-input:', 'activity-choice:', 'move-note:', 'compaction-tail:', 'history-start:', 'agents:handoff:', 'agents:new-session:', 'session-totals:', 'brain-sent:', 'coordination-sent:', 'account-sessions:', 'opencode-db:', 'memory-notices:', 'coordination:', 'coordination-autopause:', 'delegation:', 'delegation-turns:', 'delegation-episode:', 'delegation-follow-up-end:', 'delegation-worktree:', 'spawn-origin:', 'spawns:', 'worktree-removed:', 'folder-gone:', 'remote-parent:', 'created-by:', 'deferred-answers:', 'background-loss:', 'background-loss-hold:', 'thread-machine-out:']) this.deleteSetting(`${prefix}${id}`);
        this.db.query('DELETE FROM threads WHERE id = ?').run(id);
        this.db.query('DELETE FROM thread_deletions WHERE thread_id = ?').run(id);
      }
    })();
    this.stream.forgetThreads(new Set(threadIds));
  }

  // -- sessions -------------------------------------------------------------
  putSession(row: SessionRow): void {
    this.db
      .query(
        `INSERT OR REPLACE INTO sessions (id, token_hash, client_name, client_version, role, created_at, last_seen_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)`,
      )
      .run(row.id, row.token_hash, row.client_name, row.client_version, row.role, row.created_at, row.last_seen_at);
  }

  getSessionByHash(tokenHash: string): SessionRow | null {
    return (this.db.query('SELECT * FROM sessions WHERE token_hash = ?').get(tokenHash) as SessionRow | null) ?? null;
  }

  getSession(sessionId: string): SessionRow | null {
    return (this.db.query('SELECT * FROM sessions WHERE id = ?').get(sessionId) as SessionRow | null) ?? null;
  }

  touchSession(sessionId: string, at: number): void {
    this.db.query('UPDATE sessions SET last_seen_at = ? WHERE id = ?').run(at, sessionId);
  }

  listSessions(): SessionRow[] {
    return this.db.query('SELECT * FROM sessions ORDER BY rowid').all() as SessionRow[];
  }

  deleteSession(sessionId: string): boolean {
    return this.db.query('DELETE FROM sessions WHERE id = ?').run(sessionId).changes > 0;
  }

  // -- turns ----------------------------------------------------------------

  /** Hear every turn `putTurn` writes, inside the write: a rolled-back write is not taken back. */
  onTurnWritten(listener: (turn: Turn) => void): () => void {
    this.turnListeners.add(listener);
    return () => { this.turnListeners.delete(listener); };
  }

  putTurn(turn: Turn): void {
    writeTurn(this.db, turn);
    for (const listener of this.turnListeners) listener(turn);
  }

  getTurn(turnId: string): Turn | null {
    const row = this.db.query('SELECT * FROM turns WHERE id = ?').get(turnId) as TurnRow | null;
    return row === null ? null : toTurn(row);
  }

  requestStop(turnId: string): boolean { return requestTurnStop(this.db, turnId); }
  stopRequested(turnId: string): boolean { return turnStopRequested(this.db, turnId); }
  turnRequest(threadId: string, requestId: string): { fingerprint: string; turn_id: string } | null {
    return this.db.query('SELECT fingerprint, turn_id FROM turn_requests WHERE thread_id = ? AND request_id = ?').get(threadId, requestId) as { fingerprint: string; turn_id: string } | null;
  }

  putTurnRequest(threadId: string, requestId: string, fingerprint: string, turnId: string, messageId: string | null = null): void {
    this.db.query('INSERT INTO turn_requests (thread_id, request_id, fingerprint, turn_id, message_id) VALUES (?, ?, ?, ?, ?)').run(threadId, requestId, fingerprint, turnId, messageId);
  }

  /** One thread's turns, through `turns_by_thread`. Every turn of the journal at once is no read for the event loop. */
  listTurns(threadId: string): Turn[] {
    return (this.db.query('SELECT * FROM turns WHERE thread_id = ? ORDER BY rowid').all(threadId) as TurnRow[]).map(toTurn);
  }

  /** One turn read without the thread's history (`journal/turn-rows.ts`). */
  runningTurn(threadId: string): Turn | null { return oneTurn(this.db, 'running', threadId); }
  lastTurn(threadId: string, conversation = false): Turn | null { return oneTurn(this.db, conversation ? 'conversation' : 'last', threadId); }
  /** The last turn that started before `turnId`, cache pings aside. */
  statedTurn(threadId: string, turnId: string): Turn | null { return oneTurn(this.db, 'stated', threadId, turnId); }
  /** The newest turn that is neither queued nor running. */
  lastEndedTurn(threadId: string): Turn | null { return oneTurn(this.db, 'ended', threadId); }
  /** The oldest queued turn that runs `operation`. */
  queuedTurn(threadId: string, operation: string): Turn | null { return oneTurn(this.db, 'queued', threadId, operation); }
  sessionUsage(threadId: string, generation: number | readonly number[], exceptTurnId: string): SessionUsage { return sumSessionUsage(this.db, threadId, generation, exceptTurnId); }

  /** A coordination contact needs one completion timestamp, without loading its turn history. */
  lastCompletedAt(threadId: string): number | null {
    const row = this.db.query("SELECT finished_at AS at FROM turns WHERE thread_id = ? AND status = 'done' AND finished_at IS NOT NULL ORDER BY rowid DESC LIMIT 1").get(threadId) as { at: number } | null;
    return row?.at ?? null;
  }

  /**
   * The turns a page of messages refers to, plus any turn of the thread still
   * queued or running, in journal order. What `threads.get` hands back instead
   * of every turn: a thousand-turn thread costs the page, not the lot.
   */
  listTurnsFor(threadId: string, turnIds: Iterable<string>): Turn[] {
    return pageTurns(this.db, threadId, turnIds);
  }

  /** When the turn this thread now runs started, or null when none runs. */
  runningSince(threadId: string): number | null {
    const row = this.db
      .query("SELECT MIN(started_at) AS since FROM turns WHERE thread_id = ? AND status = 'running'")
      .get(threadId) as { since: number | null } | null;
    return row?.since ?? null;
  }

  /** When the user's current request started (`journal/request-since.ts`). */
  requestSince(threadId: string): number | null {
    return requestSince(this.db, threadId);
  }

  /** The compactions and prompts of a whole thread (`journal/thread-stats.ts`). */
  threadStats(threadId: string): { compactions: number; prompts: number } {
    return threadStats(this.db, threadId);
  }

  /** The asynchronous questions asked and never answered or skipped, oldest first (`journal/questions.ts`). */
  openAsyncQuestions(): QuestionRequest[] {
    return openAsyncQuestions(this.db);
  }

  unfinishedTurns(): Turn[] {
    const rows = this.db.query("SELECT * FROM turns WHERE status IN ('running', 'queued') ORDER BY rowid").all() as TurnRow[];
    return rows.map(toTurn);
  }

  /** Finished turns summed per bucket, provider and model (`journal/usage-sums.ts`). */
  usageByBucket(edges: readonly number[]): UsageSumRow[] {
    return usageByBucket(this.db, edges);
  }

  /** The same sums per thread and provider over `[from, to)`. */
  usageByThread(from: number, to: number, threadIds?: readonly string[]): UsageThreadRow[] {
    return usageByThread(this.db, from, to, threadIds);
  }

  /** The same sums per provider and model over a thread and its descendants since `since` (a bot's spend). */
  usageOfTree(rootId: string, since: number): UsageGroupRow[] {
    return usageOfTree(this.db, rootId, since);
  }

  // -- messages -------------------------------------------------------------

  putMessage(message: Message): void {
    const parts = this.stream.track(message);
    runWrite(this.db, 'INSERT OR REPLACE INTO messages (id, thread_id, turn_id, role, parts, state, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)',
      message.id, message.threadId, message.turnId, message.role, parts, message.state, message.createdAt);
    this.checkpoints?.noteActivity();
    if (message.parts.some(isNativeAgentPart)) this.markNativeAgents(message.id, message.threadId);
  }

  /** Names a message among those the team view reads for native agent calls (`native_agent_messages`). */
  markNativeAgents(messageId: string, threadId: string): void {
    this.db.query('INSERT OR IGNORE INTO native_agent_messages (message_id, thread_id) VALUES (?, ?)').run(messageId, threadId);
  }

  /**
   * Writes a copy of message `sourceId` under a new id, thread, turn and state,
   * keeping its role, parts and creation time. The stored parts JSON is copied
   * as text, never parsed. A message still held open is written from memory:
   * its row may be behind. Call after `flushDeltas` (`append` does it first).
   */
  copyMessage(sourceId: string, copy: Pick<Message, 'id' | 'threadId' | 'turnId' | 'state'>): void {
    const open = this.stream.openCopy(sourceId);
    if (open !== undefined) return this.putMessage({ ...open, ...copy });
    this.db.query(`INSERT INTO messages (id, thread_id, turn_id, role, parts, state, created_at)
      SELECT ?, ?, ?, role, parts, ?, created_at FROM messages WHERE id = ?`).run(copy.id, copy.threadId, copy.turnId, copy.state, sourceId);
    this.db.query('INSERT OR IGNORE INTO native_agent_messages (message_id, thread_id) SELECT ?, ? FROM native_agent_messages WHERE message_id = ?')
      .run(copy.id, copy.threadId, sourceId);
    copyStoredParts(this.db, sourceId, copy);
    // Its pictures' copies come along, so the fork draws them without making them again.
    this.db.query('INSERT OR IGNORE INTO media_displays (message_id, part_index, thread_id, data) SELECT ?, part_index, ?, data FROM media_displays WHERE message_id = ?')
      .run(copy.id, copy.threadId, sourceId);
  }

  getMessage(messageId: string, threadId?: string): Message | null {
    this.flushDeltas();
    const open = this.stream.openCopy(messageId);
    if (open !== undefined) return threadId === undefined || open.threadId === threadId ? open : null;
    const row = this.db.query('SELECT * FROM messages WHERE id = ?').get(messageId) as MessageRow | null;
    if (row === null || (threadId !== undefined && row.thread_id !== threadId)) return null;
    return hydrate(this.db, toMessage(row));
  }

  /** Held parts for a selected live message, without reading or writing its stored JSON. */
  streamingMessage(messageId: string): Message | undefined {
    return this.stream.openCopy(messageId);
  }

  hasOpenMessages(): boolean { return this.stream.hasOpen(); }
  hasOpenMessagesFor(threadId: string): boolean { return this.stream.hasOpenFor(threadId); }
  threadStamp(threadId: string): string { return threadContentStamp(this.db, threadId); }
  /** The streaming messages a socket reads when its stream channels widen, without the means to change them. */
  get streaming(): Pick<StreamBuffer, 'openOf' | 'partType'> { return this.stream; }

  listMessages(threadId: string): Message[] {
    this.flushDeltasFor(threadId);
    const rows = this.db
      .query('SELECT * FROM messages WHERE thread_id = ? ORDER BY rowid')
      .all(threadId) as MessageRow[];
    return rows.map((row) => this.currentMessage(row));
  }

  lastUserMessage(threadId: string, turnId: string): Message | null {
    this.flushDeltasFor(threadId);
    const row = this.db.query("SELECT * FROM messages WHERE thread_id = ? AND turn_id = ? AND role = 'user' ORDER BY rowid DESC LIMIT 1")
      .get(threadId, turnId) as MessageRow | null;
    return row === null ? null : this.currentMessage(row);
  }

  /** The agent's messages of a turn, newest first: a notification reads only as far as the last reply. */
  *walkAgentMessagesBackwards(threadId: string, turnId: string, { blobs = true } = {}): Iterable<Message> {
    this.flushDeltasFor(threadId);
    const statement = this.db.prepare("SELECT * FROM messages WHERE thread_id = ? AND turn_id = ? AND role = 'assistant' ORDER BY rowid DESC");
    try {
      for (const row of statement.iterate(threadId, turnId) as Iterable<MessageRow>) yield blobs ? this.currentMessage(row) : this.stream.openCopy(row.id) ?? toMessage(row);
    } finally { statement.finalize(); }
  }

  /**
   * The messages of one turn. With `blobs: false`, values kept in `part_blobs`
   * (tool output and input, file and image data of 32 KiB or more) are not read
   * back: they read as '' beside a `$blob` marker. Use it only to read text,
   * ids, roles or states, and never write such a part back.
   */
  *walkTurnMessages(threadId: string, turnId: string, options: { blobs?: boolean } = {}): Iterable<Message> {
    this.flushDeltasFor(threadId);
    const statement = this.db.prepare('SELECT * FROM messages WHERE thread_id = ? AND turn_id = ? ORDER BY rowid');
    try {
      for (const row of statement.iterate(threadId, turnId)) {
        yield options.blobs === false ? this.stream.openCopy((row as MessageRow).id) ?? toMessage(row as MessageRow) : this.currentMessage(row as MessageRow);
      }
    } finally { statement.finalize(); }
  }

  /** History one message at a time between exclusive rowids, never from a cached statement a caller could leave half read.
   * `blobs: false` leaves the `part_blobs` values unread, empty and `$blob` marked; `messagePart` reads one. */
  *walkMessages(threadId: string, { after = -1, before = Number.MAX_SAFE_INTEGER, newestFirst = false, blobs = true } = {}): Iterable<Message> {
    this.flushDeltasFor(threadId);
    const statement = this.db.prepare(`SELECT * FROM messages WHERE thread_id = ? AND rowid > ? AND rowid < ? ORDER BY rowid${newestFirst ? ' DESC' : ''}`);
    try {
      for (const row of statement.iterate(threadId, after, before) as Iterable<MessageRow>) yield blobs ? this.currentMessage(row) : this.stream.openCopy(row.id) ?? toMessage(row);
    } finally { statement.finalize(); }
  }

  /**
   * The rowid of one message inside one thread, which is the cursor a page walks
   * back from. Null when that id belongs to no message of that thread.
   */
  messageRowid(threadId: string, messageId: string): number | null {
    const row = this.db
      .query('SELECT rowid AS row FROM messages WHERE id = ? AND thread_id = ?')
      .get(messageId, threadId) as { row: number } | null;
    return row === null ? null : row.row;
  }

  /**
   * One page of a thread's messages, oldest first: the last `limit` of them, or
   * the last `limit` written before `beforeRowid`, within the serialized byte
   * budget (`maxBytes`, `MESSAGE_PAGE_MAX_BYTES` by default) except for one complete
   * transportable message. `project` is what the caller sends for each message
   * (compacted tool parts, deferred files): the page holds that, and budgets and the
   * frame ceiling apply to it, not to the stored row. Without it the read is
   * internal and unbounded in bytes. `before` names the oldest one returned while
   * the thread still holds older ones, and is null once the page reaches the first.
   *
   * `messages_by_thread` is `(thread_id)` plus the implicit rowid, so both shapes
   * are an index search, descending, with no sort step and no scan of the rest of
   * the thread.
   */
  listMessagePage(threadId: string, options: HydrateOptions & { beforeRowid?: number; limit: number; project?: Projection; maxBytes?: number }): MessagePage {
    // Subscribers have already received buffered deltas. A reload must not replace
    // those messages with an older projection while the next delta is streaming.
    this.flushDeltasFor(threadId);
    const limit = Math.max(1, Math.trunc(options.limit)), budget = options.maxBytes ?? MESSAGE_PAGE_MAX_BYTES;
    const statement = this.db.prepare(options.beforeRowid === undefined
      ? 'SELECT * FROM messages WHERE thread_id = ? ORDER BY rowid DESC LIMIT ?'
      : 'SELECT * FROM messages WHERE thread_id = ? AND rowid < ? ORDER BY rowid DESC LIMIT ?');
    const rows = options.beforeRowid === undefined
      ? statement.iterate(threadId, limit + 1)
      : statement.iterate(threadId, options.beforeRowid, limit + 1);
    const messages: Message[] = [], out: Message[] = [];
    let bytes = 2, older = false;
    try {
      for (const row of rows) {
        if (messages.length >= limit || (messages.length && bytes >= budget)) { older = true; break; }
        // One complete attachment-sized message can exceed the page budget.
        const message = this.currentMessage(row as MessageRow, options);
        const { sent: projected, size } = sent(message, options.project);
        const next = bytes + size + (messages.length ? 1 : 0);
        if (messages.length && next > budget) { older = true; break; }
        messages.push(message);
        out.push(projected);
        bytes = next;
      }
    } finally { statement.finalize(); }
    messages.reverse();
    out.reverse();
    return { messages, sent: out, before: older ? (messages[0]?.id ?? null) : null };
  }

  /**
   * The mirror of `listMessagePage`: the first `limit` messages from
   * `fromRowid` on, oldest first, within the same byte budget. `after` names the
   * newest one returned while the thread holds newer ones, and is null once
   * the page reaches the last message.
   */
  listMessagesForward(threadId: string, fromRowid: number, limit: number, project?: Projection, hydration: HydrateOptions | boolean = false, maxBytes = MESSAGE_PAGE_MAX_BYTES): { messages: Message[]; sent: Message[]; after: string | null } {
    this.flushDeltasFor(threadId);
    const cap = Math.max(1, Math.trunc(limit));
    const statement = this.db.prepare('SELECT * FROM messages WHERE thread_id = ? AND rowid >= ? ORDER BY rowid ASC LIMIT ?');
    const messages: Message[] = [], out: Message[] = [];
    let bytes = 2, newer = false;
    try {
      for (const row of statement.iterate(threadId, fromRowid, cap + 1)) {
        if (messages.length >= cap || (messages.length && bytes >= maxBytes)) { newer = true; break; }
        const message = this.currentMessage(row as MessageRow, hydration);
        const { sent: projected, size } = sent(message, project);
        const next = bytes + size + (messages.length ? 1 : 0);
        if (messages.length && next > maxBytes) { newer = true; break; }
        messages.push(message);
        out.push(projected);
        bytes = next;
      }
    } finally { statement.finalize(); }
    return { messages, sent: out, after: newer ? (messages.at(-1)?.id ?? null) : null };
  }

  /** How many messages of the thread sit before `rowid`: the position of that message. An index count, no row is read. */
  countMessagesBefore(threadId: string, rowid: number): number {
    const row = this.db.query('SELECT count(*) AS count FROM messages WHERE thread_id = ? AND rowid < ?').get(threadId, rowid) as { count: number };
    return row.count;
  }

  /** The id of the message at `position`, 0 being the thread's first, or null past the last. Walks the index, not the rows. */
  messageIdAt(threadId: string, position: number): string | null {
    const row = this.db.query('SELECT id FROM messages WHERE thread_id = ? ORDER BY rowid LIMIT 1 OFFSET ?').get(threadId, position) as { id: string } | null;
    return row === null ? null : row.id;
  }

  /** The rowid of the message at `position`, 0 being the thread's first, or null past the last. Walks the index, not the rows. */
  rowidAt(threadId: string, position: number): number | null {
    const row = this.db.query('SELECT rowid AS row FROM messages WHERE thread_id = ? ORDER BY rowid LIMIT 1 OFFSET ?').get(threadId, position) as { row: number } | null;
    return row === null ? null : row.row;
  }

  /** How many messages of the thread sit at `fromRowid` or after it: an index count, no row is read. */
  countMessagesFrom(threadId: string, fromRowid: number): number {
    const row = this.db.query('SELECT count(*) AS count FROM messages WHERE thread_id = ? AND rowid >= ?').get(threadId, fromRowid) as { count: number };
    return row.count;
  }

  /** The complete reconnect tail, or null when its count or the serialized bytes `project` sends exceed a page. */
  listMessagesFrom(threadId: string, fromRowid: number, limit: number, project?: Projection, hydration: HydrateOptions | boolean = false): { messages: Message[]; sent: Message[] } | null {
    this.flushDeltasFor(threadId);
    const statement = this.db.prepare('SELECT * FROM messages WHERE thread_id = ? AND rowid >= ? ORDER BY rowid ASC LIMIT ?');
    const messages: Message[] = [], out: Message[] = [];
    let bytes = 2;
    try {
      for (const row of statement.iterate(threadId, fromRowid, limit + 1)) {
        if (messages.length >= limit) return null;
        const message = this.currentMessage(row as MessageRow, hydration);
        const { sent: projected, size } = sent(message, project);
        bytes += size + (messages.length ? 1 : 0);
        if (bytes > MESSAGE_PAGE_MAX_BYTES) return null;
        messages.push(message);
        out.push(projected);
      }
      return { messages, sent: out };
    } finally { statement.finalize(); }
  }

  /**
   * Deletes the message at `fromRowid` and every later one of the thread, and
   * the request keys bound to removed inputs. Kept inputs retain their retry
   * receipts; unidentifiable legacy inputs retain replay protection without
   * acknowledging delivery. The turn rows stay: their
   * usage was spent. Returns what went, oldest first. Run inside `append`.
   */
  truncateMessages(threadId: string, fromRowid: number): { messageIds: string[]; turnIds: string[] } {
    const removed = this.messageIdsFrom(threadId, fromRowid);
    this.db.query('DELETE FROM turn_requests WHERE thread_id = ? AND message_id IN (SELECT id FROM messages WHERE thread_id = ? AND rowid >= ?)').run(threadId, threadId, fromRowid);
    this.db.query('DELETE FROM native_agent_messages WHERE message_id IN (SELECT id FROM messages WHERE thread_id = ? AND rowid >= ?)').run(threadId, fromRowid);
    for (const table of ['part_blobs', 'streaming_parts', 'media_previews', 'media_displays']) this.db.query(`DELETE FROM ${table} WHERE message_id IN (SELECT id FROM messages WHERE thread_id = ? AND rowid >= ?)`).run(threadId, fromRowid);
    this.db.query('DELETE FROM messages WHERE thread_id = ? AND rowid >= ?').run(threadId, fromRowid);
    for (const turnId of removed.turnIds) {
      // An unknown accepted follow-up might be the removed input. Never acknowledge it again.
      this.db.query("UPDATE turn_requests SET fingerprint = replace(fingerprint, 'steer:accepted:', 'steer:pending:') WHERE thread_id = ? AND turn_id = ? AND message_id IS NULL AND fingerprint LIKE 'steer:accepted:%'").run(threadId, turnId);
      // Pending native submissions have no journaled message and remain unsafe to replay even after a full cut.
      this.db.query("DELETE FROM turn_requests WHERE thread_id = ? AND turn_id = ? AND message_id IS NULL AND fingerprint NOT LIKE 'steer:%' AND NOT EXISTS (SELECT 1 FROM messages WHERE thread_id = ? AND turn_id = ? AND role IN ('user', 'system'))").run(threadId, turnId, threadId, turnId);
      this.db.query("UPDATE turn_requests SET fingerprint = 'start:pending:' || fingerprint WHERE thread_id = ? AND turn_id = ? AND message_id IS NULL AND fingerprint NOT LIKE 'steer:%' AND fingerprint NOT LIKE 'start:pending:%'").run(threadId, turnId);
    }
    return removed;
  }

  /** The ids of the message at `fromRowid`, of every later one, and of their turns, oldest first. */
  messageIdsFrom(threadId: string, fromRowid: number): { messageIds: string[]; turnIds: string[] } {
    this.flushDeltas();
    const rows = this.db
      .query('SELECT id, turn_id FROM messages WHERE thread_id = ? AND rowid >= ? ORDER BY rowid')
      .all(threadId, fromRowid) as { id: string; turn_id: string }[];
    return { messageIds: rows.map((row) => row.id), turnIds: [...new Set(rows.map((row) => row.turn_id))] };
  }

  setMessagePart(messageId: string, partIndex: number, part: MessagePart): void {
    this.stream.setMessagePart(messageId, partIndex, part);
  }

  /** Only selected rows need current parts; reads leave the persistence timer alone. */
  private currentMessage(row: MessageRow, hydration: HydrateOptions | boolean = false): Message {
    return hydrate(this.db, this.stream.openCopy(row.id) ?? toMessage(row), hydration);
  }

  /** One part of a message, reading only that part's large values. */
  messagePart(messageId: string, find: number | ((part: MessagePart) => boolean)): { message: Pick<Message, 'id' | 'threadId'>; part: MessagePart | undefined } | null {
    this.flushDeltas();
    const open = this.stream.openCopy(messageId);
    const row = open ? null : this.db.query('SELECT * FROM messages WHERE id = ?').get(messageId) as MessageRow | null;
    const message = open ?? (row && toMessage(row));
    if (!message) return null;
    const index = typeof find === 'number' ? find : message.parts.findIndex(find);
    if (index < 0 || index >= message.parts.length) return { message, part: undefined };
    return { message, part: open ? message.parts[index]! : hydratePart(this.db, messageId, index, message.parts[index]!) };
  }

  setMessageState(messageId: string, state: Message['state']): void {
    this.stream.setMessageState(messageId, state);
  }

  // -- processes ------------------------------------------------------------

  putProcess(record: ProcessRecord): void { this.processes.put(record); }

  /** The exit of a process whose start wrote its row: the exit columns only. */
  finishProcess(record: ProcessRecord): void { this.processes.finish(record); }

  /** At startup, before any spawn or adoption: closes, with no exit code, the rows a previous core
   * left open; a process the keeper still holds is written live again when adopted. Returns the count. */
  closeLiveProcesses(at: number): number { return this.processes.closeLive(at); }

  /** Keeps a thread's newest rows, its live rows and the rows its agent cards read. */
  pruneProcesses(threadId: string, keep?: number): number { return this.processes.prune(threadId, keep); }

  listProcesses(threadId: string, limit: number): ProcessRecord[] {
    const rows = this.db
      .query(`SELECT ${PROCESS_COLUMNS} FROM ${PROCESS_FROM} WHERE p.thread_id = ? ORDER BY p.started_at DESC LIMIT ?`)
      .all(threadId, limit) as ProcessRow[];
    return rows.map(toProcess);
  }

  /**
   * Drops the trace of an id no thread stands behind: a plugin call, a brain
   * sync, a dictation. No RPC reads those rows, and a caller minting an id per
   * call would otherwise add rows for the life of the install.
   */
  forgetProcessesWithoutThread(threadId: string): void {
    if (this.db.query('SELECT 1 FROM threads WHERE id = ?').get(threadId) !== null) return;
    this.db.transaction(() => {
      for (const table of ['processes', 'command_lines']) this.db.query(`DELETE FROM ${table} WHERE thread_id = ?`).run(threadId);
    })();
  }

  // -- accounts -------------------------------------------------------------

  putAccount(account: Account): void {
    this.db
      .query(
        `INSERT OR REPLACE INTO accounts (id, provider_id, label, isolation_dir, status, identity, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)`,
      )
      .run(
        account.id,
        account.providerId,
        account.label,
        account.isolationDir,
        account.status,
        account.identity,
        account.createdAt,
      );
  }

  deleteAccount(accountId: string): void {
    this.db.query('DELETE FROM accounts WHERE id = ?').run(accountId);
  }

  getAccount(accountId: string): Account | null {
    const row = this.db.query('SELECT * FROM accounts WHERE id = ?').get(accountId) as AccountRow | null;
    return row === null ? null : toAccount(row);
  }

  listAccounts(): Account[] {
    const rows = this.db.query('SELECT * FROM accounts ORDER BY rowid').all() as AccountRow[];
    return rows.map(toAccount);
  }

  // -- settings -------------------------------------------------------------

  getSetting(key: string): unknown {
    return this.settingsCache.get(key);
  }

  withSettingsBatch<T>(fn: () => T): T { return this.settingsCache.withBatch(fn); }

  setSetting(key: string, value: unknown): void {
    const json = JSON.stringify(value ?? null);
    this.settingsCache.set(key, json, () => {
      this.db.query('INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)').run(key, json);
    });
    this.checkpoints?.noteActivity();
  }

  deleteSetting(key: string): void {
    this.settingsCache.delete(key, () => {
      this.db.query('DELETE FROM settings WHERE key = ?').run(key);
    });
    this.checkpoints?.noteActivity();
  }

  private writeEvent(event: JournalEvent): void {
    // The message row holds what these said: one INSERT per part change bought nothing.
    if (UNWRITTEN.has(event.type)) return;
    const payload = TRAIL_ONLY.has(event.type) ? trailOf(event.payload) : event.payload;
    this.db.query('INSERT INTO events (thread_id, ts, type, version, payload) VALUES (?, ?, ?, ?, ?)').run(event.threadId, event.ts ?? Date.now(), event.type, event.version, JSON.stringify(payload ?? null));
    this.checkpoints?.noteActivity();
    projectQuestion(this.db, event.type, event.threadId, event.payload);
    if (event.threadId && (event.type === 'thread.rewound' || (event.type === 'thread.archived' && (event.payload as ThreadSummary).archived))) {
      this.deleteSetting(`deferred-answers:${event.threadId}`);
    }
  }
}
