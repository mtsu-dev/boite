import { mkdir, readdir, readFile, rename, rm, writeFile } from 'node:fs/promises';
import { basename, dirname, join } from 'node:path';
import { REWIND_GIT_PATHS, type ThreadRewind, type ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { FileView } from '../file-view.ts';
import { messageOf, refused } from '../errors.ts';
import { collectSharedBlobs, contains, diskView, firstChanged, gitScope, overlap, restoredView, restoreFiles, same, snapshot, workspaceRoot, type FileChange, type FileSnapshot, type SnapshotCache } from './checkpoint-files.ts';
import { provenance, readHead, StashUnreadable, stashDropped, unstashed, type GitHead, type GitProvenance, type ReadHead } from './checkpoint-git.ts';
import { decodeManifest, encodeManifest, StoreMigration, trimFolder } from './checkpoint-store.ts';

type FileResult = NonNullable<ThreadRewind['files']>;
/** The files a rewind wrote, in the workspace root it wrote them under: what `putBack` writes again. */
export interface RestoredFiles { root: string; changes: FileChange[] }
/**
 * `git`: HEAD beside each snapshot, in a repository; when it moved, the files
 * the move changed (`checkpoint-git.ts`), which a rewind leaves as they are.
 */
interface Checkpoint { root: string; messages?: string[]; before?: FileSnapshot; after?: FileSnapshot; reason?: string; git?: CheckpointGit }
interface CheckpointGit { before: GitHead; after?: GitHead; moved?: GitProvenance }
/** How the removed turns changed one file: by the agent alone, by a Git operation alone, or both. */
type Origin = 'agent' | 'incoming' | 'mixed';
interface Active {
  threadId: string; turnId: string; checkpoint: Checkpoint; beforeReady: boolean; beforeSignal?: AbortSignal; afterSignal?: AbortSignal;
  /** Without `checkpoint.git`, what Git said at the start: the folder was in no repository, or nothing it could stand by. */
  start?: 'outside' | 'unknown';
}

function saving(active: Active): boolean {
  return (active.beforeReady || !active.beforeSignal?.aborted) && !active.afterSignal?.aborted;
}

/** About 300 bytes each: the metadata cache stays near 30 MB at worst. */
const CACHED_FILES = 100_000;
/** Blobs written this recently stay through a collection: a snapshot may be linking them. */
const COLLECT_GRACE_MS = 10 * 60_000;
/** The shared blob store, beside the thread folders; never a thread id. */
const SHARED = 'objects';
/** A head as a manifest keeps it, without the reflog's path. */
function storedHead({ head, branch, log, reftable, stash, stashTotal, stashTail }: GitHead): GitHead {
  return { head, branch, log, ...(reftable ? { reftable } : {}), ...(stash ? { stash } : {}), ...(stashTotal ? { stashTotal, stashTail } : {}) };
}

/** Turns of one thread that keep their checkpoints; older ones lose their rewind. */
export const KEEP_TURNS = 50;
/** A thread archived or done longer than this keeps no checkpoint. */
export const IDLE_THREAD_MS = 7 * 86_400_000;
/** A thread is trimmed at the end of a turn once it holds this many more manifests than it keeps. */
const TRIM_SLACK = 10;
/** The background pass: first a few minutes after start, then bounded ticks, then a retention sweep now and then. */
const STORE_FIRST_MS = 3 * 60_000;
const STORE_TICK_MS = 200;
const STORE_WAIT_MS = 1000;
const RETAIN_EVERY_MS = 6 * 3_600_000;
const TICK_NAMES = 500;
const TICK_BYTES = 16 * 1024 * 1024;
/** The last thread folder moved to the shared, compressed form; `true` once every folder was. */
const STORE_CURSOR = 'checkpoints:stored-through';

/** `paths`: the blobs, then the manifests, of the folder under way. */
interface Walk { folders: string[]; index: number; paths?: string[]; next: number }

/** The change that undoes `change`. */
function reversed(change: FileChange): FileChange {
  return { name: change.name, before: change.after, after: change.before };
}

/** Private file snapshots, independent of the driver's native conversation checkpoints. */
export class CodeCheckpoints {
  readonly #active = new Map<string, Active>();
  readonly #restoring = new Set<string>();
  /** Threads a rewind is reading; a trim waits for them. */
  readonly #rewinding = new Set<string>();
  /** A trim in flight per thread, which a turn or a rewind of that thread waits for. */
  readonly #trims = new Map<string, Promise<void>>();
  /** File metadata per real workspace root, least recently used first. */
  readonly #previous = new Map<string, SnapshotCache>();
  #pruned: Promise<void> | undefined;
  #collecting: Promise<number> | undefined;
  /** Snapshots and saves under way; the background pass waits while any is. */
  private writing = 0;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #pass: Promise<void> | undefined;
  #walk: Walk | undefined;
  #migration: StoreMigration | undefined;
  #closed = false;

  readonly #core: Core;
  constructor(core: Core) {
    this.#core = core;
    this.#pruned = this.#prune().catch(error => this.#core.log('warn', `file checkpoint cleanup failed: ${messageOf(error)}`));
    void this.#pruned.then(() => this.collect());
    this.#arm(STORE_FIRST_MS);
  }
  #root(): string { return join(this.#core.dataDir, 'checkpoints'); }
  #folder(threadId: string): string { return join(this.#root(), threadId); }
  #objects(threadId: string): string { return join(this.#folder(threadId), 'objects'); }
  #shared(): string { return join(this.#root(), SHARED); }

  /**
   * Blobs live once in the shared store, so threads on the same root reuse
   * one metadata map; a hit only links the blob into the thread's folder.
   */
  async #cachedSnapshot(threadId: string, root: string, signal?: AbortSignal): Promise<FileSnapshot> {
    const files = this.#previous.get(root) ?? new Map();
    this.#previous.delete(root);
    this.#previous.set(root, files);
    let total = 0;
    for (const cached of this.#previous.values()) total += cached.size;
    for (const [key, cached] of this.#previous) {
      if (total <= CACHED_FILES || key === root) break;
      total -= cached.size;
      this.#previous.delete(key);
    }
    this.writing += 1;
    try { return await snapshot(this.#core, threadId, root, this.#objects(threadId), files, this.#shared(), signal); }
    finally { this.writing -= 1; }
  }

  /** Cached metadata that names a folder whose blobs were removed is forgotten. */
  #forget(objects: string): void {
    for (const files of this.#previous.values()) for (const [name, cached] of files) if (cached.objects === objects) files.delete(name);
  }

  /**
   * Remove shared blobs that no thread folder links to, in the background.
   * Runs after startup cleanup and after a discard, one pass after another.
   */
  collect(graceMs = COLLECT_GRACE_MS): Promise<number> {
    const pass = (this.#collecting ?? Promise.resolve(0)).then(() => collectSharedBlobs(this.#shared(), graceMs))
      .catch(error => { this.#core.log('warn', `file checkpoint blob cleanup failed: ${messageOf(error)}`); return 0; });
    this.#collecting = pass;
    return pass;
  }

  assertAvailable(cwd: string): void {
    if ([...this.#restoring].some(root => contains(root, cwd) || contains(cwd, root))) {
      throw refused('the project files are being restored; wait before starting another turn', { field: 'cwd', path: cwd, reason: 'rewind-in-flight' });
    }
  }

  begin(thread: ThreadSummary, turnId: string, signal?: AbortSignal): Promise<void> | undefined {
    // Persistent sessions and a workspace containing the database cannot be
    // snapshotted. Preserve synchronous admission when there is no file work.
    if (thread.agentSessionId || contains(thread.cwd, this.#core.dataDir)) return;
    return this.#capture(thread, turnId, signal);
  }

  async #capture(thread: ThreadSummary, turnId: string, signal?: AbortSignal): Promise<void> {
    let root: string;
    try { root = await workspaceRoot(thread.cwd); } catch { return; }
    if (signal?.aborted) return;
    const checkpoint: Checkpoint = { root, messages: [...this.#core.journal.walkTurnMessages(thread.id, turnId, { blobs: false })].filter(message => message.role === 'user').map(message => message.id) };
    this.assertAvailable(root);
    // Registered first: a turn that starts while this one compares sees it.
    const others = [...this.#active.values()];
    const active: Active = { threadId: thread.id, turnId, checkpoint, beforeReady: false, beforeSignal: signal };
    this.#active.set(turnId, active);
    try {
      for (const other of others) {
        if (!saving(other)) continue;
        const shared = await overlap(this.#core, thread.id, root, other.checkpoint.root, signal);
        signal?.throwIfAborted();
        if (shared && saving(other)) checkpoint.reason = other.checkpoint.reason = 'turns ran concurrently in the same workspace';
      }
      this.#pruned ??= this.#prune();
      await this.#pruned;
      await this.#trims.get(thread.id);
      signal?.throwIfAborted();
      // HEAD is read beside the snapshot: nothing moves it before the turn starts.
      // A Git that cannot answer here (a dubious owner, a broken HEAD) keeps the rewind it had before Git was read,
      // unless the end reads a repository that the start could not see. A repository whose stash Git cannot list
      // keeps none: a pop during the turn would go unseen whatever the end reads.
      const [head, before] = await Promise.all([
        readHead(this.#core, gitScope(this.#core, thread.id), root, signal).then(read => read ?? 'outside' as const, error => {
          if (signal?.aborted || error instanceof StashUnreadable) throw error;
          return 'unknown' as const;
        }),
        this.#cachedSnapshot(thread.id, root, signal),
      ]);
      if (typeof head === 'string') active.start = head;
      else checkpoint.git = { before: storedHead(head) };
      checkpoint.before = before;
      signal?.throwIfAborted();
      await this.#save(thread.id, turnId, checkpoint);
      signal?.throwIfAborted();
    } catch (error) { checkpoint.reason = messageOf(error); }
    if (signal?.aborted) {
      try { await this.#save(thread.id, turnId, checkpoint); }
      catch (error) { this.#core.log('warn', `file checkpoint ${turnId} unavailable: ${messageOf(error)}`); }
      finally { this.#active.delete(turnId); }
    } else active.beforeReady = true;
  }

  end(turnId: string, signal?: AbortSignal): Promise<void> | undefined {
    const active = this.#active.get(turnId);
    if (!active?.beforeReady) return;
    active.afterSignal = signal;
    return this.#finish(active);
  }

  async #finish(active: Active): Promise<void> {
    const { turnId } = active;
    try {
      const { checkpoint, threadId } = active;
      const signal = active.afterSignal;
      if (!checkpoint.reason) {
        signal?.throwIfAborted();
        // Check the Git authority before launching either promise: revocation can throw synchronously. A folder whose
        // Git could not answer at the start either keeps its rewind without it, as before Git was read at all.
        let scope: string | undefined;
        try { scope = gitScope(this.#core, threadId); } catch (error) { if (active.start !== 'unknown') throw error; }
        // HEAD is read before and after the files: a Git operation still running (left in the background) that lands
        // in between would make its files read as the turn's edits.
        const readNow = () => scope === undefined ? Promise.resolve(undefined) : readHead(this.#core, scope, checkpoint.root, signal);
        const [head] = await Promise.allSettled([readNow()]);
        const after = await this.#cachedSnapshot(threadId, checkpoint.root, signal);
        checkpoint.after = after;
        signal?.throwIfAborted();
        // A folder outside any repository is read again too: a clone or `git init` and a pull may land meanwhile.
        if (head.status === 'fulfilled' && scope !== undefined) {
          const first = head.value;
          const again = await readNow().then(value => ({ value }), () => undefined);
          signal?.throwIfAborted();
          const now = again?.value;
          if (!again || (first ? !now || now.head !== first.head || now.log !== first.log || now.stashAll.join() !== first.stashAll.join() : now)) {
            throw new Error('Git moved HEAD while the turn\'s files were read');
          }
        }
        // A repository made during the turn (`git init`, then a pull; a clone into the folder) starts from no commit;
        // a folder that was in none and that Git can no longer read may hold one.
        if (active.start === 'outside' && head.status === 'rejected') {
          throw new Error(`Git could not say whether a repository was made during this turn: ${messageOf(head.reason)}`);
        }
        // A stash Git cannot list is in a repository HEAD confirms, as much as a HEAD that reads.
        if (active.start === 'unknown' && (head.status === 'fulfilled' ? head.value : head.reason instanceof StashUnreadable)) {
          throw new Error('Git could not read HEAD when the turn began, so what Git changed during it is unknown');
        }
        if (active.start === 'outside' && head.status === 'fulfilled' && head.value?.head) {
          checkpoint.git = { before: { head: '', branch: null, log: 0, ...(head.value.reftable ? { reftable: true as const } : {}) } };
        }
        if (checkpoint.git) await this.#provenance(threadId, checkpoint, head, signal);
      }
      signal?.throwIfAborted();
      await this.#save(threadId, turnId, checkpoint);
      signal?.throwIfAborted();
    } catch (error) {
      active.checkpoint.reason = messageOf(error);
      if (active.afterSignal?.aborted) delete active.checkpoint.after;
      try { await this.#save(active.threadId, turnId, active.checkpoint); }
      catch (failure) { this.#core.log('warn', `file checkpoint ${turnId} unavailable: ${messageOf(failure)}`); }
    } finally { this.#active.delete(turnId); }
    void this.#trimFull(active.threadId);
  }

  /**
   * Record HEAD after the turn and, when it moved, which changed files came
   * from that Git operation. Git that cannot answer leaves the turn without a
   * file rewind, never one that might undo what was pulled.
   */
  async #provenance(threadId: string, checkpoint: Checkpoint, read: PromiseSettledResult<ReadHead | undefined>, signal?: AbortSignal): Promise<void> {
    const git = checkpoint.git!;
    const scope = gitScope(this.#core, threadId);
    try {
      if (read.status === 'rejected') throw read.reason;
      const head = read.value;
      if (!head) throw new Error('HEAD can no longer be read');
      git.after = storedHead(head);
      // HEAD where it was and no reflog entry since: nothing moved it. An entry since, even back to the same
      // commit (a pull, then a soft reset), is read like any move.
      const still = head.head === git.before.head && head.log === git.before.log && !head.reftable === !git.before.reftable;
      const moved = still ? undefined : await provenance(this.#core, scope, checkpoint.root, git.before, head, checkpoint.before!, checkpoint.after!, signal);
      const dropped = stashDropped(git.before, head);
      const restashed = dropped.length ? await unstashed(this.#core, scope, checkpoint.root, dropped, checkpoint.before!, checkpoint.after!, signal) : [];
      if (!moved && !restashed.length) return;
      const mixed = new Set([...moved?.mixed ?? [], ...restashed]);
      git.moved = { incoming: (moved?.incoming ?? []).filter(name => !mixed.has(name)), mixed: [...mixed] };
    } catch (error) {
      signal?.throwIfAborted();
      checkpoint.reason = `Git moved HEAD during this turn and its changes could not be read: ${messageOf(error)}`;
    }
  }

  /**
   * Hold the workspace through both the file restoration and the journal cut. `admit` first reads the files as the
   * restoration will leave them, before anything is written: a throw there leaves the disk and the journal untouched.
   */
  async rewind<T>(thread: ThreadSummary, turnIds: string[], messageId: string, cut: (files: FileResult, restored?: RestoredFiles) => T, admit: (files: FileView) => void = () => {}): Promise<T> {
    this.#core.sharedAccess.denyTool(thread.id);
    this.#rewinding.add(thread.id);
    try {
      await this.#trims.get(thread.id);
      return await this.#rewindHeld(thread, turnIds, messageId, cut, admit);
    } finally { this.#rewinding.delete(thread.id); }
  }

  async #rewindHeld<T>(thread: ThreadSummary, turnIds: string[], messageId: string, cut: (files: FileResult, restored?: RestoredFiles) => T, admit: (files: FileView) => void): Promise<T> {
    let root: string;
    try { root = await workspaceRoot(thread.cwd); }
    catch (error) {
      admit(diskView(thread.cwd));
      return cut({ status: 'unavailable', count: 0, reason: `the working directory is unavailable: ${messageOf(error)}` });
    }
    this.assertAvailable(root);
    // Held before comparing, so no turn starts here while the files are restored.
    this.#restoring.add(root);
    try {
      // A turn still working here (a sub-agent winding down after a Stop, a
      // second conversation) ran beside the removed ones, so their checkpoint
      // is not exact, and restoring would write under that agent. The edit
      // still goes through; only the files stay as they are.
      for (const active of [...this.#active.values()]) {
        if (!saving(active)) continue;
        if (await overlap(this.#core, thread.id, root, active.checkpoint.root)) {
          admit(diskView(thread.cwd));
          return cut({ status: 'unavailable', count: 0, reason: 'another turn is working in this folder; files were left as they are', busy: true });
        }
      }
      const { files, changes } = await this.#plan(thread, root, turnIds, messageId);
      admit(restoredView(root, this.#objects(thread.id), changes, thread.cwd));
      if (changes.length) await restoreFiles(root, this.#objects(thread.id), changes);
      try { return cut(files, { root, changes }); }
      catch (error) {
        await restoreFiles(root, this.#objects(thread.id), changes.map(reversed));
        throw error;
      }
    }
    finally { this.#restoring.delete(root); }
  }

  /**
   * Write again what a rewind restored (`RestoredFiles`): each file as the
   * removed turns left it, then `write`, held as a rewind is. Refused, with
   * nothing written, when the folder is another one, a turn works in it, or a
   * file changed since that rewind; a throw from `write` restores them again.
   */
  async putBack<T>(thread: ThreadSummary, restored: RestoredFiles, write: () => T): Promise<T> {
    this.#core.sharedAccess.denyTool(thread.id);
    this.#rewinding.add(thread.id);
    try {
      await this.#trims.get(thread.id);
      if (!restored.changes.length) return write();
      let root: string | null;
      try { root = await workspaceRoot(thread.cwd); } catch { root = null; }
      if (root !== restored.root) throw refused('cannot put the files back: the conversation works in another folder since the undo', { field: 'cwd', path: thread.cwd, expected: restored.root });
      this.assertAvailable(root);
      this.#restoring.add(root);
      try {
        for (const active of [...this.#active.values()]) {
          if (saving(active) && await overlap(this.#core, thread.id, root, active.checkpoint.root)) {
            throw refused('another turn is working in this folder; put the exchange back once it is done', { field: 'cwd', path: thread.cwd, reason: 'turn-in-flight' });
          }
        }
        const back = restored.changes.map(reversed);
        const changed = await firstChanged(root, back);
        if (changed !== null) throw refused(`cannot put the files back: ${changed} changed since the undo`, { field: 'path', path: changed, reason: 'file-conflict', expected: 'the file as the undo left it' });
        await restoreFiles(root, this.#objects(thread.id), back);
        try { return write(); }
        catch (error) {
          await restoreFiles(root, this.#objects(thread.id), restored.changes);
          throw error;
        }
      } finally { this.#restoring.delete(root); }
    } finally { this.#rewinding.delete(thread.id); }
  }

  /**
   * The changes that put the files back as they were before `turnIds`, and what the edit reports of them. A file a Git
   * operation of those turns changed stays as it is: kept when only Git changed it, refused when another edit did too.
   */
  async #plan(thread: ThreadSummary, root: string, turnIds: string[], messageId: string): Promise<{ files: FileResult; changes: FileChange[] }> {
    const unavailable = (reason: string) => ({ files: { status: 'unavailable' as const, count: 0, reason }, changes: [] });
    const changes = new Map<string, FileChange>();
    const origins = new Map<string, Set<Origin>>();
    for (const turnId of turnIds) {
      let checkpoint: Checkpoint;
      try { checkpoint = await decodeManifest<Checkpoint>(await readFile(join(this.#folder(thread.id), `${turnId}.json`))); }
      catch { return unavailable(this.#beyondKept(thread.id, turnId) ? `file checkpoints are kept for the newest ${KEEP_TURNS} turns of a conversation` : 'this turn has no saved file checkpoint'); }
      if (checkpoint.reason || !checkpoint.before || !checkpoint.after || checkpoint.root !== root) {
        return unavailable(checkpoint.reason ?? 'this turn has no complete checkpoint in the current folder');
      }
      if (this.#core.journal.getMessage(messageId)?.turnId === turnId && !checkpoint.messages?.includes(messageId)) {
        return unavailable('no file checkpoint inside a running turn');
      }
      const incoming = new Set(checkpoint.git?.moved?.incoming);
      const mixed = new Set(checkpoint.git?.moved?.mixed);
      for (const name of new Set([...Object.keys(checkpoint.before), ...Object.keys(checkpoint.after)])) {
        const before = Object.hasOwn(checkpoint.before, name) ? checkpoint.before[name] : undefined;
        const after = Object.hasOwn(checkpoint.after, name) ? checkpoint.after[name] : undefined;
        const previous = changes.get(name);
        if (previous && !same(previous.after, before)) {
          throw refused(`cannot rewind: ${name} changed between the removed turns`, { field: 'path', path: name, reason: 'file-conflict' });
        }
        if (previous) previous.after = after;
        else if (!same(before, after)) changes.set(name, { name, before, after });
        if (same(before, after)) continue;
        const origin = origins.get(name) ?? new Set<Origin>();
        origin.add(mixed.has(name) ? 'mixed' : incoming.has(name) ? 'incoming' : 'agent');
        origins.set(name, origin);
      }
    }
    const modified = [...changes.values()].filter(change => !same(change.before, change.after));
    const restored: FileChange[] = [];
    let kept = 0;
    const refusedPaths: string[] = [];
    for (const change of modified) {
      const origin = origins.get(change.name);
      if (!origin?.has('incoming') && !origin?.has('mixed')) restored.push(change);
      else if (origin.size === 1 && origin.has('incoming')) kept += 1;
      else refusedPaths.push(change.name);
    }
    const unbacked = restored.find(change => change.before?.unbacked || change.after?.unbacked);
    if (unbacked) return unavailable(`${unbacked.name} had a version over the 16 MiB checkpoint limit, which has no backup`);
    refusedPaths.sort();
    const git = kept || refusedPaths.length ? { git: { kept, refused: refusedPaths.length, refusedPaths: refusedPaths.slice(0, REWIND_GIT_PATHS) } } : {};
    return { files: { status: restored.length ? 'restored' : 'unchanged', count: restored.length, ...git }, changes: restored };
  }

  /** Whether `turnId` is older than the turns whose checkpoints a thread keeps. */
  #beyondKept(threadId: string, turnId: string): boolean {
    const turns = this.#core.journal.listTurns(threadId);
    const index = turns.findIndex(turn => turn.id === turnId);
    return index >= 0 && turns.length - index > KEEP_TURNS;
  }

  async #save(threadId: string, turnId: string, checkpoint: Checkpoint): Promise<void> {
    const folder = this.#folder(threadId);
    this.writing += 1;
    try {
      await mkdir(folder, { recursive: true, mode: 0o700 });
      const path = join(folder, `${turnId}.json`);
      await writeFile(`${path}.tmp`, await encodeManifest(checkpoint), { mode: 0o600 });
      await rename(`${path}.tmp`, path);
    } finally { this.writing -= 1; }
  }

  async discard(threadIds: string[]): Promise<void> {
    const folders = threadIds.filter(threadId => threadId !== SHARED);
    for (const threadId of folders) await rm(this.#folder(threadId), { recursive: true, force: true });
    if (folders.length) void this.collect();
  }

  /** Deletions kept undoable in a session are purged by the journal on restart. */
  async #prune(): Promise<void> {
    let entries;
    try { entries = await readdir(this.#root(), { withFileTypes: true }); }
    catch (error) { if ((error as NodeJS.ErrnoException).code === 'ENOENT') return; throw error; }
    if (!this.#core.journal.isClosed()) await this.discard(entries.filter(entry => entry.isDirectory() && !this.#core.journal.retainsThread(entry.name)).map(entry => entry.name));
  }

  /**
   * Run one trim of a thread at a time, never beside its turn or its rewind:
   * blobs a snapshot just wrote are in no manifest yet.
   */
  #trim(threadId: string, work: () => Promise<void>): Promise<void> {
    if (this.#trims.has(threadId) || this.#rewinding.has(threadId) || [...this.#active.values()].some(active => active.threadId === threadId)) return Promise.resolve();
    const running = work().catch(error => { if (!this.#closed) this.#core.log('warn', `file checkpoint retention for ${threadId} failed: ${messageOf(error)}`); })
      .finally(() => this.#trims.delete(threadId));
    this.#trims.set(threadId, running);
    return running;
  }

  /** At the end of a turn, a thread far over its kept turns drops the oldest. */
  async #trimFull(threadId: string): Promise<void> {
    const names = await readdir(this.#folder(threadId)).catch(() => [] as string[]);
    if (names.filter(name => name.endsWith('.json')).length > KEEP_TURNS + TRIM_SLACK) await this.retainThread(threadId);
  }

  /**
   * Keep the newest `KEEP_TURNS` turns of a thread, and nothing for a thread
   * archived or done longer than `IDLE_THREAD_MS`. The shared blobs no folder
   * links any more leave at the next collection.
   */
  retainThread(threadId: string, now = Date.now()): Promise<void> {
    return this.#trim(threadId, async () => {
      const thread = this.#core.journal.isClosed() ? null : this.#core.journal.getThread(threadId);
      if (!thread) return;
      // Restoring clears `doneAt`; the archived flag is still the one that counts.
      const since = thread.archived ? thread.doneAt ?? thread.archivedAt ?? thread.updatedAt : null;
      if (since != null && now - since > IDLE_THREAD_MS) {
        await rm(this.#folder(threadId), { recursive: true, force: true });
        this.#forget(this.#objects(threadId));
        return;
      }
      const names = (await readdir(this.#folder(threadId)).catch(() => [] as string[])).filter(name => name.endsWith('.json')).map(name => name.slice(0, -'.json'.length));
      if (names.length <= KEEP_TURNS) return;
      const order = new Map(this.#core.journal.listTurns(threadId).map((turn, index) => [turn.id, index]));
      names.sort((a, b) => (order.get(a) ?? -1) - (order.get(b) ?? -1));
      const removed = await trimFolder(this.#folder(threadId), new Set(names.slice(-KEEP_TURNS)));
      if (removed.blobs) this.#forget(this.#objects(threadId));
    });
  }

  /**
   * The background pass, to completion: thread folders moved to the shared,
   * compressed form (once), retention on every thread, then a collection.
   * The timer runs it in bounded ticks; tests and the restart path call it whole.
   */
  async maintain(now = Date.now()): Promise<void> {
    while (!this.#closed && !await this.migrateSome(Infinity)) { /* until every folder is done */ }
    await this.#retainAll(now);
    await this.collect();
  }

  #arm(delay: number): void {
    if (this.#closed) return;
    this.#timer = setTimeout(() => { this.#timer = null; this.#pass = this.#tick(); }, delay);
    this.#timer.unref?.();
  }

  async #tick(): Promise<void> {
    if (this.#closed || this.#core.journal.isClosed()) return;
    if (this.writing > 0 || this.#restoring.size > 0) { this.#arm(STORE_WAIT_MS); return; }
    try {
      if (!await this.migrateSome(TICK_NAMES)) { this.#arm(STORE_TICK_MS); return; }
      await this.#retainAll(Date.now());
      await this.collect();
    } catch (error) {
      if (this.#closed) return;
      this.#core.log('warn', `file checkpoint store pass failed: ${messageOf(error)}`);
    }
    this.#arm(RETAIN_EVERY_MS);
  }

  /**
   * Up to `names` blobs and manifests of the walk, stopping early when a
   * snapshot starts. True once every thread folder was moved, which a setting
   * keeps across restarts.
   */
  private async migrateSome(names: number): Promise<boolean> {
    if (this.#core.journal.isClosed()) return true;
    const cursor = this.#core.journal.getSetting(STORE_CURSOR);
    if (cursor === true) return true;
    if (!this.#walk) {
      const after = typeof cursor === 'string' ? cursor : '';
      const entries = await readdir(this.#root(), { withFileTypes: true }).catch(() => []);
      this.#walk = { folders: entries.filter(entry => entry.isDirectory() && entry.name !== SHARED && entry.name > after).map(entry => entry.name).sort(), index: 0, next: 0 };
    }
    const walk = this.#walk;
    const migration = this.#migration ??= new StoreMigration(this.#shared());
    const bytes = migration.counts.bytesRead + TICK_BYTES;
    let done = 0;
    while (walk.index < walk.folders.length) {
      const threadId = walk.folders[walk.index]!;
      if (!walk.paths) {
        const objects = (await readdir(this.#objects(threadId)).catch(() => [] as string[])).map(name => join(this.#objects(threadId), name));
        const manifests = (await readdir(this.#folder(threadId)).catch(() => [] as string[])).filter(name => name.endsWith('.json')).map(name => join(this.#folder(threadId), name));
        walk.paths = [...objects, ...manifests];
      }
      while (walk.next < walk.paths.length) {
        if (this.#closed || (names !== Infinity && (done >= names || migration.counts.bytesRead >= bytes || this.writing > 0))) return false;
        const path = walk.paths[walk.next]!;
        if (!path.endsWith('.json')) await migration.blob(dirname(path), basename(path));
        else if (!this.#active.has(basename(path, '.json'))) await migration.manifest(path);
        walk.next += 1; done += 1;
      }
      if (this.#core.journal.isClosed()) return true;
      this.#core.journal.setSetting(STORE_CURSOR, threadId);
      walk.index += 1; walk.paths = undefined; walk.next = 0;
    }
    if (this.#core.journal.isClosed()) return true;
    this.#core.journal.setSetting(STORE_CURSOR, true);
    const { linked, adopted, compressed, manifests, mismatched, unlinked } = migration.counts;
    this.#core.log('info', `file checkpoint store: ${linked} copies linked, ${adopted} adopted, ${compressed} blobs and ${manifests} manifests compressed, ${mismatched} not matching their name, ${unlinked} kept without a hard link`);
    this.#walk = undefined; this.#migration = undefined;
    return true;
  }

  async #retainAll(now: number): Promise<void> {
    const entries = await readdir(this.#root(), { withFileTypes: true }).catch(() => []);
    for (const entry of entries) {
      if (this.#closed) return;
      if (entry.isDirectory() && entry.name !== SHARED) await this.retainThread(entry.name, now);
    }
  }

  /** Stops the background pass and waits for the step under way. */
  async close(): Promise<void> {
    this.#closed = true;
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    await this.#pass;
    await Promise.all(this.#trims.values());
  }
}
