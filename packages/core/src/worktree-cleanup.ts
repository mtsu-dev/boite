/*
 * Removes the worktrees the core created once agents are done with them. A
 * worktree goes when every thread standing in it has been archived (or done,
 * or deleted) for an hour, a retired subagent's at once, it is on a branch
 * and nothing in it is uncommitted: no tracked change, no untracked file.
 * Files git ignores (`node_modules`, build output) are rebuilt, not work:
 * they go with it unless `storageCleanup.worktreeKeepWhen` is
 * `any-local-files`. What happens to its branch depends on its head:
 * - on another branch, or the head of a merged pull request: the folder and
 *   the branch go (`remove`), as they always did;
 * - on no other branch: only the folder goes (`retire`). The branch keeps
 *   every commit, commits only the worktree's HEAD log reached get a ref under
 *   `refs/boite/kept/`, and the next message to its conversation checks the
 *   branch out again.
 * The removal itself is `WorktreeSweep.removeSettled`, of that same worktree
 * only: a final check of the checkout and a branch deletion at the verified SHA.
 *
 * A conversation still open whose clean worktree nobody touched for
 * `storageCleanup.worktreeIdleDays` has its folder retired the same way,
 * branch kept, so its next message brings it back.
 *
 * A registration whose folder is gone stays, for a person or
 * `git worktree prune` to drop, and never stops the rest of its project. Why
 * a worktree stays is logged when a pass sees that reason change, not on every pass.
 *
 * Only worktrees under a folder the core places them in are considered: the
 * project's `.boite/worktrees`, or the shared storage folder of that project.
 * A worktree no thread stands in also needs a `boite/` branch, no draft reservation and an hour since git last touched it. Any
 * worktree stays while a live thread links an open pull request whose head is
 * its branch in a repository the project fetches from:
 * a delegated worker often runs from another folder and waits on CI there.
 *
 * `sweepAll(apply)` runs the same rules over everything at once, with no
 * per-pass budget: the list first (`boite cleanup`), then the removals
 * (`boite cleanup --apply`).
 */

import { existsSync } from 'node:fs';
import { readFile, stat } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { storageCleanupOf, type Project, type StorageCleanupItem, type ThreadId, type ThreadSummary, type ThreadWorktreeRemoval } from '@boite/contracts';
import type { Core } from './core.ts';
import { stagedForRemoval } from './checkout-removal.ts';
import { messageOf } from './errors.ts';
import { threadFolders } from './journal/thread-rows.ts';
import { claimsBranch, openLinkedHeads, type LinkedHead } from './linked-pull-requests.ts';
import type { MergedPrProof } from './pull-requests.ts';
import { occupiesCheckout } from './threads/occupancy.ts';
import { withLoad } from './threads/records.ts';
import { BRANCH_PREFIX, worktreeRoot } from './worktree.ts';
import { autoRemoveWorktreesKey, worktreeRemovalKey } from './worktree-cleanup-state.ts';
import { folderIdentity, inside, realKey, WorktreeSweep, type Listed } from './worktree-sweep.ts';

/** How long every thread in a worktree must have been put away: Undo and second thoughts come first. */
const SETTLED_GRACE_MS = 60 * 60_000;

const DAY_MS = 24 * 60 * 60_000;
/** How soon a pass follows a subagent's retirement: its result is in, its checkout is done. */
const SOON_MS = 30_000;
const START_DELAY_MS = 5 * 60_000;
const INTERVAL_MS = 10 * 60_000;
/** Removals per pass: a backlog of a hundred worktrees drains over an hour, not in one burst of git. */
const PASS_REMOVALS = 8;
/** Merge proofs per pass: each can cost a GitHub call. */
const PASS_PROOFS = 8;
const PASS_BUDGET_MS = 120_000;
/** A worktree kept for a reason is looked at again after this, unless its head moved. */
const KEPT_FOR_MS = 60 * 60_000;

interface Holder {
  id: ThreadId;
  cwd: string;
  branch: string | null;
  archived: boolean;
  status: ThreadSummary['status'];
  /** When it was archived or deleted, null while it is visible. */
  settledAt: number | null;
  /** Its row's last change: a turn, a rename, a move. */
  updatedAt: number;
  deleted: boolean;
  /** A subagent: retired once its result reached its parent, with no hour of grace. */
  child: boolean;
}

/** A folder threads stand in, and its real key. */
interface Folder { cwd: string; key: string }

/** Why a worktree must wait, or the open idle threads that give it up (none once every thread is put away). */
type Waiting = string | { retiring: ThreadId[] };

/**
 * A pass: the periodic one, bounded and acting, or `sweep`, over everything,
 * acting only with `apply`, each worktree reported.
 */
interface PassMode {
  apply: boolean;
  bounded: boolean;
  report: StorageCleanupItem[] | null;
}

const PERIODIC: PassMode = { apply: true, bounded: true, report: null };

/** Whether a branch is claimed, by the heads read at the pass's start or by `current`. */
type Claims = (branch: string, current?: readonly LinkedHead[]) => Promise<boolean>;

export interface WorktreeCleanupOptions {
  graceMs?: number;
  startDelayMs?: number;
  intervalMs?: number;
}

export interface WorktreeCleanupResult {
  projectId: string;
  path: string;
  reason: ThreadWorktreeRemoval['reason'];
  branch: string | null;
  branchDeleted: boolean;
  /** Only the folder went: its branch stays with commits on no other branch, or for an open conversation. */
  branchKept: boolean;
  /** Why, as the log and `boite cleanup` say it. */
  why: string;
}

export class WorktreeCleanup {
  readonly sweep: WorktreeSweep;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #pending: Promise<WorktreeCleanupResult[]> | null = null;
  #closed = false;
  /** `<worktree key>\0<head>` to the time it may be looked at again. */
  readonly #kept = new Map<string, number>();
  /** `<worktree key>` to the reason last logged for keeping it. */
  readonly #why = new Map<string, { projectId: string; reason: string }>();
  #soon: ReturnType<typeof setTimeout> | null = null;
  private readonly graceMs: number;
  private readonly startDelayMs: number;
  private readonly intervalMs: number;

  readonly #core: Core;

  constructor(core: Core, options: WorktreeCleanupOptions = {}) {
    this.#core = core;
    this.sweep = new WorktreeSweep(core);
    this.graceMs = options.graceMs ?? SETTLED_GRACE_MS;
    this.startDelayMs = options.startDelayMs ?? START_DELAY_MS;
    this.intervalMs = options.intervalMs ?? INTERVAL_MS;
  }

  start(): void {
    const schedule = (delay: number): void => {
      if (this.#closed) return;
      this.#timer = setTimeout(() => {
        void this.run().finally(() => schedule(this.intervalMs));
      }, delay);
      this.#timer.unref();
    };
    schedule(this.startDelayMs);
  }

  /** A pass shortly, as a subagent retires: one timer however many retire together. */
  soon(): void {
    if (this.#closed || this.#soon !== null) return;
    this.#soon = setTimeout(() => {
      this.#soon = null;
      void this.run();
    }, SOON_MS);
    this.#soon.unref();
  }

  async close(): Promise<void> {
    this.#closed = true;
    if (this.#timer) clearTimeout(this.#timer);
    if (this.#soon) clearTimeout(this.#soon);
    await this.#pending?.catch(() => undefined);
  }

  /** One pass, shared with a pass already under way. */
  run(): Promise<WorktreeCleanupResult[]> {
    if (this.#closed || this.#core.journal.isClosed()) return Promise.resolve([]);
    if (this.#pending !== null) return this.#pending;
    const held: Promise<WorktreeCleanupResult[]> = this.#pass(PERIODIC).catch((error: unknown) => {
      this.#core.log('warn', `worktree cleanup pass failed: ${messageOf(error)}`, { source: 'worktree-cleanup', event: 'worktrees.cleanupFailed' });
      return [];
    }).finally(() => { if (this.#pending === held) this.#pending = null; });
    this.#pending = held;
    return held;
  }

  /**
   * Every worktree the rules reach, once, with what they do to it and why:
   * removed or retired with `apply`, only listed without. It waits for a pass
   * under way, and the periodic pass waits for it.
   */
  async sweepAll(apply: boolean): Promise<StorageCleanupItem[]> {
    if (this.#closed || this.#core.journal.isClosed()) return [];
    while (this.#pending !== null) await this.#pending.catch(() => undefined);
    const report: StorageCleanupItem[] = [];
    const work = this.#pass({ apply, bounded: false, report });
    // What `run` hands out never rejects: the caller of this sweep gets the error.
    const held: Promise<WorktreeCleanupResult[]> = work.catch(() => []).finally(() => { if (this.#pending === held) this.#pending = null; });
    this.#pending = held;
    await work;
    return report;
  }

  #stopped(deadline: number): boolean {
    return this.#closed || this.#core.stopping || this.#core.journal.isClosed() || Date.now() >= deadline;
  }

  async #pass(mode: PassMode): Promise<WorktreeCleanupResult[]> {
    const deadline = mode.bounded ? Date.now() + PASS_BUDGET_MS : Number.POSITIVE_INFINITY;
    const budget = mode.bounded ? { removals: PASS_REMOVALS, proofs: PASS_PROOFS } : { removals: Number.POSITIVE_INFINITY, proofs: Number.POSITIVE_INFINITY };
    const removed: WorktreeCleanupResult[] = [];
    const now = Date.now();
    for (const [key, until] of this.#kept) if (until <= now) this.#kept.delete(key);
    let folders: Folder[] | null = null;
    let heads: LinkedHead[] | null = null;
    for (const project of this.#core.journal.listProjects()) {
      if (this.#stopped(deadline) || budget.removals === 0) break;
      if (this.#core.journal.getSetting(autoRemoveWorktreesKey(project.id)) === false) continue;
      // The drafts folder and plain folders have no worktrees; a missing folder has nothing to clean.
      if (!existsSync(join(project.path, '.git'))) continue;
      // A project cannot have a removable checkout outside these roots.
      // Avoid a git process (and resolving every thread's folder) for an empty project.
      const storage = this.#core.settings.get().worktreeStorage;
      if (!existsSync(worktreeRoot(project.path)) && !existsSync(worktreeRoot(project.path, storage, project.id))) continue;
      try {
        folders ??= await this.#folders();
        heads ??= openLinkedHeads(this.#core.journal);
        removed.push(...await this.#project(project, folders, this.#claims(project, heads), deadline, budget, mode));
      } catch (error) {
        // A folder gone or a git that fails here says nothing about the other projects.
        this.#core.log('info', `worktree cleanup skipped ${project.name}: ${messageOf(error)}`, { source: 'worktree-cleanup', event: 'worktrees.cleanupSkipped' });
      }
    }
    return removed;
  }

  /** The folders this project's worktrees are created in, the current shared one included. */
  async #roots(project: Project): Promise<string[]> {
    const storage = this.#core.settings.get().worktreeStorage;
    const roots = [worktreeRoot(project.path)];
    if (storage?.mode === 'shared' && storage.directory) roots.push(worktreeRoot(project.path, storage, project.id));
    return Promise.all(roots.map(realKey));
  }

  /** Every folder a thread stands in, archived and deleted ones included. */
  async #folders(): Promise<Folder[]> {
    return Promise.all(threadFolders(this.#core.journal.db).map(async (cwd) => ({ cwd, key: await realKey(cwd) })));
  }

  /** The threads standing in a worktree, archived and deleted ones included, as their rows are now. */
  #standing(key: string, folders: readonly Folder[]): Holder[] {
    const here = folders.filter((folder) => inside(key, folder.key)).map((folder) => folder.cwd);
    const query = `SELECT t.id, t.cwd, t.branch, t.status, t.archived, t.archived_at, t.updated_at, t.parent_thread_id, d.deleted_at
      FROM threads t LEFT JOIN thread_deletions d ON d.thread_id = t.id WHERE t.cwd IN (SELECT value FROM json_each(?)) ORDER BY t.rowid`;
    type Row = { id: ThreadId; cwd: string; branch: string | null; status: ThreadSummary['status']; archived: number; archived_at: number | null; updated_at: number; parent_thread_id: string | null; deleted_at: number | null };
    const rows = this.#core.journal.db.query(query).all(JSON.stringify(here)) as Row[];
    return rows.map((row) => ({
      id: row.id,
      cwd: row.cwd,
      branch: row.branch,
      archived: row.archived === 1,
      status: row.status,
      deleted: row.deleted_at !== null,
      // An archive written by an older core has no date of its own.
      settledAt: row.deleted_at ?? (row.archived ? row.archived_at ?? row.updated_at : null),
      updatedAt: row.updated_at,
      child: row.parent_thread_id !== null && row.parent_thread_id !== '',
    }));
  }

  /**
   * Whether an open pull request a live conversation linked has this branch
   * of this project as its head: the same name in a repository the project
   * fetches from. The remotes are read once, and only for a name some head has.
   */
  #claims(project: Project, heads: readonly LinkedHead[]): Claims {
    let remotes: Promise<ReadonlySet<string> | null> | null = null;
    return async (branch, current = heads) => {
      if (!current.some((head) => head.branch === branch)) return false;
      remotes ??= this.sweep.fetched(project);
      return claimsBranch(current, branch, await remotes);
    };
  }

  async #project(project: Project, folders: readonly Folder[], claimed: Claims, deadline: number, budget: { removals: number; proofs: number }, mode: PassMode): Promise<WorktreeCleanupResult[]> {
    const listed = await this.sweep.listed(project);
    const roots = await this.#roots(project);
    const own = await realKey(project.path);
    const reserved = await Promise.all(this.#core.drafts.reservedPaths().map(realKey));
    // A folder deleted outside git: nothing left to check, only a registration git keeps.
    const vanished = (worktree: Listed) => !existsSync(worktree.path) && this.#core.worktrees.reservations.holder(worktree.path) === null;
    const done: WorktreeCleanupResult[] = [];
    const seen = new Set<string>();
    const keep = (worktree: Listed, key: string, reason: string) => {
      this.#keep(project, worktree, key, reason);
      mode.report?.push({ kind: 'worktree', path: worktree.path, projectId: project.id, branch: worktree.branch, action: 'keep', reason });
    };
    // One loop, as on main: each path is resolved and settled in turn, so a
    // slow path on shared storage stops the pass only after what came before it.
    for (const worktree of listed) {
      if (this.#stopped(deadline) || budget.removals === 0) break;
      if (worktree.main || stagedForRemoval(worktree.path)) continue;
      const key = await realKey(worktree.path);
      // A resolution that used up the pass leaves that worktree to the next one.
      if (this.#stopped(deadline)) break;
      if (key === own || !roots.some((root) => key !== root && inside(root, key))) continue;
      seen.add(key);
      if (vanished(worktree)) {
        // A prune would also drop the HEAD and index of any worktree that is only unavailable for now.
        keep(worktree, key, 'its folder is gone; its registration stays for `git worktree prune`');
        continue;
      }
      const memo = `${key}\0${worktree.head ?? ''}`;
      if (mode.bounded && this.#kept.has(memo)) continue;
      const standing = this.#standing(key, folders);
      let outcome: WorktreeCleanupResult | StorageCleanupItem | string | null;
      try {
        const waiting = await this.#waiting(worktree, key, standing, reserved, claimed);
        if (typeof waiting === 'string') {
          keep(worktree, key, waiting);
          continue;
        }
        outcome = await this.settle(project, worktree, key, standing, claimed, budget, mode, waiting.retiring);
      } catch (error) {
        // One worktree git cannot read says nothing about the others.
        outcome = `git could not check it: ${messageOf(error)}`;
      }
      if (outcome === null) continue;
      if (typeof outcome === 'string') {
        this.#kept.set(memo, Date.now() + KEPT_FOR_MS);
        keep(worktree, key, outcome);
        continue;
      }
      if ('kind' in outcome) {
        mode.report?.push(outcome);
        continue;
      }
      this.#why.delete(key);
      budget.removals--;
      done.push(outcome);
      mode.report?.push({
        kind: 'worktree', path: worktree.path, projectId: project.id, branch: worktree.branch,
        action: outcome.branchKept ? 'retire' : 'remove', reason: outcome.why, done: true,
      });
    }
    // A pass that stopped early saw only part of the project.
    if (!this.#stopped(deadline) && budget.removals > 0) {
      for (const [key, logged] of this.#why) if (logged.projectId === project.id && !seen.has(key)) this.#why.delete(key);
    }
    return done;
  }

  /** Logs why a worktree stays when that differs from the last time. */
  #keep(project: Project, worktree: Listed, key: string, reason: string): void {
    if (this.#why.get(key)?.reason === reason) return;
    this.#why.set(key, { projectId: project.id, reason });
    this.#core.log('info', `kept the worktree ${worktree.path}: ${reason}`, {
      source: 'worktree-cleanup', event: 'worktrees.kept', data: { projectId: project.id, branch: worktree.branch, reason },
    });
  }

  /**
   * Why it must wait, while something live stands in it or that ended too
   * recently; else the open threads that give it up, idle for
   * `worktreeIdleDays` (none once every thread is put away).
   */
  async #waiting(worktree: Listed, key: string, standing: Holder[], reserved: string[], claimed: Claims): Promise<Waiting> {
    const now = Date.now();
    if (reserved.some((path) => inside(key, path) || inside(path, key))) return 'a draft is about to use it';
    if (worktree.branch !== null && await claimed(worktree.branch)) return `a live thread links an open pull request on ${worktree.branch}`;
    if (standing.length > 0) {
      // Automatic Done may still have a prompt, including a runtime with no tracked process.
      const open = standing.filter((holder) => holder.settledAt === null);
      if (open.length > 0) {
        const notPutAway = `${open.length} thread${open.length === 1 ? '' : 's'} not archived, done or deleted (${open.map((holder) => holder.id).join(', ')})`;
        const idleDays = storageCleanupOf(this.#core.settings.get()).worktreeIdleDays;
        if (idleDays === 0 || worktree.branch === null) return notPutAway;
        if (open.some((holder) => holder.status !== 'idle' && holder.status !== 'error')) return `${notPutAway}, at work`;
        const lastActive = Math.max(...standing.map((holder) => holder.updatedAt), await lastTouched(worktree.path) ?? now);
        const idleFor = Math.floor((now - lastActive) / DAY_MS);
        if (idleFor < idleDays) return `${notPutAway}, idle for ${idleFor} of ${idleDays} days`;
        const running = standing.filter((holder) => occupiesCheckout(this.#core, { ...holder, deleted: true }));
        if (running.length > 0) return `${running.length} idle thread${running.length === 1 ? '' : 's'} still running a process there (${running.map((holder) => holder.id).join(', ')})`;
        return { retiring: open.map((holder) => holder.id) };
      }
      const running = standing.filter((holder) => occupiesCheckout(this.#core, holder));
      if (running.length > 0) return `${running.length} put-away thread${running.length === 1 ? '' : 's'} still using it (${running.map((holder) => holder.id).join(', ')})`;
      // A retired subagent's result is in: its parent reads it, not its folder.
      const due = standing.every((holder) => (holder.child && !holder.deleted) || now - holder.settledAt! >= this.graceMs);
      return due ? { retiring: [] } : 'a thread in it was put away less than an hour ago';
    }
    // No thread: only a branch the core names, and not one a draft is about to adopt.
    if (worktree.branch !== null && !worktree.branch.startsWith(BRANCH_PREFIX)) return `no thread, and ${worktree.branch} is not a ${BRANCH_PREFIX} branch`;
    const touched = await lastTouched(worktree.path);
    if (touched === null) return 'its .git file cannot be read';
    return now - touched >= this.graceMs ? { retiring: [] } : 'git touched it less than an hour ago';
  }

  /**
   * The removal when nothing in it would be lost, else why it stays, or null
   * when this pass has no proof left to spend. Without `mode.apply`, what
   * would happen. `retiring`: open, idle threads whose folder goes with their
   * branch kept, whatever holds their commits.
   */
  private async settle(project: Project, worktree: Listed, key: string, standing: Holder[], claimed: Claims, budget: { proofs: number }, mode: PassMode, retiring: ThreadId[]): Promise<WorktreeCleanupResult | StorageCleanupItem | string | null> {
    // Its branch keeps the commit once the worktree goes; a detached head has only its witness.
    if (worktree.branch === null) return 'a detached head: only a worktree on a branch is removed on its own';
    if (worktree.head === null) return 'git names no commit for it';
    // A person's hold: git's own remove and prune pass it by, and so does the cleanup.
    if (worktree.locked !== null) return `git keeps it locked${worktree.locked ? ` (${worktree.locked})` : ''}`;
    const { branch, head } = worktree;
    const rules = storageCleanupOf(this.#core.settings.get());
    // Captured before the contents and commit are checked: the removal goes
    // only from this same folder, and a replacement after it is refused when seen.
    const folder = await folderIdentity(worktree.path);
    if (folder === null) return 'its folder cannot be read';
    // The cheap reads first; `removeSettled` reads everything again before it removes.
    const left = await this.sweep.leftovers(project, worktree.path);
    const keepIgnored = rules.worktreeKeepWhen === 'any-local-files';
    const unsaved = [
      ...(left.tracked.length > 0 ? [`${left.tracked.length} uncommitted change${left.tracked.length === 1 ? '' : 's'}`] : []),
      ...(left.untracked.length > 0 ? [`${left.untracked.length} untracked (${left.untracked.slice(0, 3).join(', ')})`] : []),
      ...(keepIgnored && left.ignored.length > 0 ? [`${left.ignored.length} ignored (${left.ignored.slice(0, 3).join(', ')})`] : []),
    ];
    if (unsaved.length > 0) return unsaved.join('; ');
    const idle = retiring.length > 0;
    let merged: { sha: string; branch: string | null; number: number; url: string } | null = null;
    let keepBranch = idle;
    // An open conversation keeps its branch to come back to, whatever else holds the commit.
    if (!idle && await this.sweep.unmerged(project, worktree)) {
      keepBranch = true;
      // A merged pull request at this head lets the branch go too; without one only the folder goes.
      if (mode.apply) {
        if (budget.proofs === 0) return null;
        budget.proofs--;
        const owner = standing.find((holder) => !holder.deleted) ?? standing[0];
        let proof: MergedPrProof | null;
        try {
          proof = await this.#core.pullRequests.proveMerged({
            id: owner?.id ?? (`worktrees:${project.id}` as ThreadId),
            cwd: worktree.path,
            branch: owner?.branch ?? branch,
            projectId: project.id,
          });
        } catch {
          // No gh, no GitHub remote, a lookup that failed: the branch stays.
          proof = null;
        }
        if (proof !== null && proof.sha === head) {
          merged = { sha: proof.sha, branch: proof.branch, number: proof.number, url: proof.url };
          keepBranch = false;
        }
      }
    }
    const why = idle
      ? `its conversation${retiring.length === 1 ? ' was' : 's were'} idle for ${rules.worktreeIdleDays} days; ${branch} stays and the next message checks it out again`
      : merged ? `pull request #${merged.number} merged`
      : keepBranch ? `put away with commits on no other branch; ${branch} keeps them${mode.apply ? '' : ' (and goes too if a merged pull request names its head)'}`
      : 'put away, nothing left that another branch lacks';
    if (!mode.apply) {
      return { kind: 'worktree', path: worktree.path, projectId: project.id, branch, action: keepBranch ? 'retire' : 'remove', reason: why };
    }
    // A restore or a thread that arrived during the awaits above is one
    // `removeSettled` refuses: it checks every thread again as git deletes,
    // and the pull requests linked by then as it takes the reservation.
    if (await claimed(branch, openLinkedHeads(this.#core.journal))) return null;
    const remotes = await this.sweep.fetched(project);
    const late = () => claimsBranch(openLinkedHeads(this.#core.journal), branch, remotes) ? `a live thread links an open pull request on ${branch}` : null;
    let removal: { branch: string | null; branchDeleted: boolean };
    try {
      removal = await this.sweep.removeSettled(project, { path: worktree.path, key, branch, head, folder }, merged, late, {
        keepBranch, dropIgnored: !keepIgnored, retiring,
      });
    } catch (error) {
      return `the removal refused: ${messageOf(error)}`;
    }
    const reason: ThreadWorktreeRemoval['reason'] = merged ? 'pr-merged' : 'clean';
    for (const holder of standing) {
      // A kept branch comes back by itself on the next message: no notice stands in its way.
      if (keepBranch) continue;
      this.#core.journal.setSetting(worktreeRemovalKey(holder.id), {
        path: holder.cwd, branch: removal.branch, branchDeleted: removal.branchDeleted, reason,
        ...(merged ? { pullRequest: { number: merged.number, url: merged.url } } : {}),
        removedAt: Date.now(),
      } satisfies ThreadWorktreeRemoval);
      if (removal.branchDeleted) this.#core.delegation?.worktrees.removedByCleanup(holder.id, holder.cwd);
      const thread: ThreadSummary | null = holder.deleted ? null : this.#core.journal.getThread(holder.id);
      if (thread) this.#core.bus.emit('thread.updated', withLoad(this.#core, thread));
    }
    this.#core.log('info', `${keepBranch ? 'retired' : 'removed'} the worktree ${worktree.path} (${why})${removal.branch ? `, branch ${removal.branch} ${removal.branchDeleted ? 'deleted' : 'kept'}` : ''}`, {
      source: 'worktree-cleanup', event: 'worktrees.removed', data: { projectId: project.id, reason: keepBranch ? 'retired' : reason, branchDeleted: removal.branchDeleted },
    });
    return { projectId: project.id, path: worktree.path, reason, branch: removal.branch, branchDeleted: removal.branchDeleted, branchKept: keepBranch, why };
  }
}

/**
 * When git last wrote to the worktree: its `.git` file, or the HEAD, index or
 * HEAD log in its admin folder, which a checkout, a commit or a status refresh
 * moves. Null when the `.git` file cannot be read.
 */
async function lastTouched(path: string): Promise<number | null> {
  const marker = join(path, '.git');
  let newest: number;
  let admin: string | null = null;
  try {
    newest = (await stat(marker)).mtimeMs;
    const gitdir = /^gitdir:\s*(.+?)\s*$/m.exec(await readFile(marker, 'utf8'))?.[1];
    if (gitdir) admin = resolve(path, gitdir);
  } catch {
    return null;
  }
  if (admin === null) return newest;
  for (const file of [join(admin, 'HEAD'), join(admin, 'index'), join(admin, 'logs', 'HEAD')]) {
    try {
      newest = Math.max(newest, (await stat(file)).mtimeMs);
    } catch { /* A worktree with no commit yet has no HEAD log. */ }
  }
  return newest;
}
