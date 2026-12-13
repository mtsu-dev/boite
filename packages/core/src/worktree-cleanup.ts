/*
 * Removes the worktrees the core created once their work is settled. A
 * worktree goes when every thread standing in it has been archived (or done,
 * or deleted) for an hour, it is on a branch, nothing in it is uncommitted or
 * ignored, and its head is on another branch or a merged pull request
 * names that exact head. The removal itself is `WorktreeSweep.removeSettled`,
 * of that same worktree only: a final check of the checkout, ignored files
 * included, and a branch deletion at the verified SHA. A head whose changes
 * the default branch already has (it landed rebased, cherry-picked or
 * squashed, `WorktreeSweep.appliedIn`) but no other proof stays whole, with
 * its branch: that reason is logged, and Settings shows it.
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
 */

import { existsSync } from 'node:fs';
import { readFile, stat } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import type { Project, ThreadId, ThreadSummary, ThreadWorktreeRemoval } from '@boite/contracts';
import type { Core } from './core.ts';
import { stagedForRemoval } from './checkout-removal.ts';
import { messageOf } from './errors.ts';
import { claimsBranch, openLinkedHeads, type LinkedHead } from './linked-pull-requests.ts';
import type { MergedPrProof } from './pull-requests.ts';
import { occupiesCheckout } from './threads/occupancy.ts';
import { withLoad } from './threads/records.ts';
import { BRANCH_PREFIX, worktreeRoot } from './worktree.ts';
import { autoRemoveWorktreesKey, worktreeRemovalKey } from './worktree-cleanup-state.ts';
import { folderIdentity, inside, realKey, WorktreeSweep, type AppliedCheck, type DefaultHead, type Listed } from './worktree-sweep.ts';

/** How long every thread in a worktree must have been put away: Undo and second thoughts come first. */
const SETTLED_GRACE_MS = 60 * 60_000;

/**
 * Why an unmerged head stays when the default branch already has its changes
 * (`WorktreeSweep.appliedIn`): `worktrees.kept` carries it as its reason. A
 * matching tree says nothing of the commits behind it, nor of the worktree's
 * own git state, so this proof never removes anything.
 */
const APPLIED = 'applied';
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
  key: string;
  archived: boolean;
  status: ThreadSummary['status'];
  /** When it was archived or deleted, null while it is visible. */
  settledAt: number | null;
  deleted: boolean;
}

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

  async close(): Promise<void> {
    this.#closed = true;
    if (this.#timer) clearTimeout(this.#timer);
    await this.#pending?.catch(() => undefined);
  }

  /** One pass, shared with a pass already under way. */
  run(): Promise<WorktreeCleanupResult[]> {
    if (this.#closed || this.#core.journal.isClosed()) return Promise.resolve([]);
    this.#pending ??= this.#pass().catch((error: unknown) => {
      this.#core.log('warn', `worktree cleanup pass failed: ${messageOf(error)}`, { source: 'worktree-cleanup', event: 'worktrees.cleanupFailed' });
      return [];
    }).finally(() => { this.#pending = null; });
    return this.#pending;
  }

  #stopped(deadline: number): boolean {
    return this.#closed || this.#core.stopping || this.#core.journal.isClosed() || Date.now() >= deadline;
  }

  async #pass(): Promise<WorktreeCleanupResult[]> {
    const deadline = Date.now() + PASS_BUDGET_MS;
    const budget = { removals: PASS_REMOVALS, proofs: PASS_PROOFS };
    const removed: WorktreeCleanupResult[] = [];
    const now = Date.now();
    for (const [key, until] of this.#kept) if (until <= now) this.#kept.delete(key);
    let holders: Holder[] | null = null;
    let heads: LinkedHead[] | null = null;
    for (const project of this.#core.journal.listProjects()) {
      if (this.#stopped(deadline) || budget.removals === 0) break;
      if (this.#core.journal.getSetting(autoRemoveWorktreesKey(project.id)) === false) continue;
      // The drafts folder and plain folders have no worktrees; a missing folder has nothing to clean.
      if (!existsSync(join(project.path, '.git'))) continue;
      // A project cannot have a removable checkout outside these roots.
      // Avoid a git process (and resolving every thread) for an empty project.
      const storage = this.#core.settings.get().worktreeStorage;
      if (!existsSync(worktreeRoot(project.path)) && !existsSync(worktreeRoot(project.path, storage, project.id))) continue;
      try {
        holders ??= await this.#holders();
        heads ??= openLinkedHeads(this.#core.journal);
        removed.push(...await this.#project(project, holders, this.#claims(project, heads), deadline, budget));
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

  /** Every thread, archived and deleted ones included, by the real key of its folder. */
  async #holders(): Promise<Holder[]> {
    return Promise.all(this.rows().map(async (row) => ({ ...row, key: await realKey(row.cwd) })));
  }

  /** The threads' rows as they are now. */
  private rows(): Omit<Holder, 'key'>[] {
    const query = `SELECT t.id, t.cwd, t.branch, t.status, t.archived, t.archived_at, t.updated_at, d.deleted_at
      FROM threads t LEFT JOIN thread_deletions d ON d.thread_id = t.id`;
    type Row = { id: ThreadId; cwd: string; branch: string | null; status: ThreadSummary['status']; archived: number; archived_at: number | null; updated_at: number; deleted_at: number | null };
    const rows = this.#core.journal.db.query(query).all() as Row[];
    return rows.map((row) => ({
      id: row.id,
      cwd: row.cwd,
      branch: row.branch,
      archived: row.archived === 1,
      status: row.status,
      deleted: row.deleted_at !== null,
      // An archive written by an older core has no date of its own.
      settledAt: row.deleted_at ?? (row.archived ? row.archived_at ?? row.updated_at : null),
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

  async #project(project: Project, holders: Holder[], claimed: Claims, deadline: number, budget: { removals: number; proofs: number }): Promise<WorktreeCleanupResult[]> {
    const listed = await this.sweep.listed(project);
    const roots = await this.#roots(project);
    const own = await realKey(project.path);
    const reserved = await Promise.all(this.#core.drafts.reservedPaths().map(realKey));
    // A folder deleted outside git: nothing left to check, only a registration git keeps.
    const vanished = (worktree: Listed) => !existsSync(worktree.path) && this.#core.worktrees.reservations.holder(worktree.path) === null;
    const done: WorktreeCleanupResult[] = [];
    const seen = new Set<string>();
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
        this.#keep(project, worktree, key, 'its folder is gone; its registration stays for `git worktree prune`');
        continue;
      }
      const memo = `${key}\0${worktree.head ?? ''}`;
      if (this.#kept.has(memo)) continue;
      const standing = holders.filter((holder) => inside(key, holder.key));
      let outcome: WorktreeCleanupResult | string | null;
      try {
        const waiting = await this.#waiting(worktree, key, standing, reserved, claimed);
        if (waiting !== null) {
          this.#keep(project, worktree, key, waiting);
          continue;
        }
        outcome = await this.settle(project, worktree, key, standing, claimed, budget);
      } catch (error) {
        // One worktree git cannot read says nothing about the others.
        outcome = `git could not check it: ${messageOf(error)}`;
      }
      if (outcome === null) continue;
      if (typeof outcome === 'string') {
        this.#kept.set(memo, Date.now() + KEPT_FOR_MS);
        this.#keep(project, worktree, key, outcome);
        continue;
      }
      this.#why.delete(key);
      budget.removals--;
      done.push(outcome);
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
    const text = reason === APPLIED ? 'its changes are already on the default branch (applied); nothing was removed, and its branch still holds commits on no other branch' : reason;
    this.#core.log('info', `kept the worktree ${worktree.path}: ${text}`, {
      source: 'worktree-cleanup', event: 'worktrees.kept', data: { projectId: project.id, branch: worktree.branch, reason },
    });
  }

  /** Why it must wait, while something live stands in it or that ended too recently; null once settled. */
  async #waiting(worktree: Listed, key: string, standing: Holder[], reserved: string[], claimed: Claims): Promise<string | null> {
    const now = Date.now();
    if (reserved.some((path) => inside(key, path) || inside(path, key))) return 'a draft is about to use it';
    if (worktree.branch !== null && await claimed(worktree.branch)) return `a live thread links an open pull request on ${worktree.branch}`;
    if (standing.length > 0) {
      // Automatic Done may still have a prompt, including a runtime with no tracked process.
      const open = standing.filter((holder) => holder.settledAt === null);
      if (open.length > 0) return `${open.length} thread${open.length === 1 ? '' : 's'} not archived, done or deleted (${open.map((holder) => holder.id).join(', ')})`;
      const running = standing.filter((holder) => occupiesCheckout(this.#core, holder));
      if (running.length > 0) return `${running.length} put-away thread${running.length === 1 ? '' : 's'} still using it (${running.map((holder) => holder.id).join(', ')})`;
      return standing.every((holder) => now - holder.settledAt! >= this.graceMs) ? null : 'a thread in it was put away less than an hour ago';
    }
    // No thread: only a branch the core names, and not one a draft is about to adopt.
    if (worktree.branch !== null && !worktree.branch.startsWith(BRANCH_PREFIX)) return `no thread, and ${worktree.branch} is not a ${BRANCH_PREFIX} branch`;
    const touched = await lastTouched(worktree.path);
    if (touched === null) return 'its .git file cannot be read';
    return now - touched >= this.graceMs ? null : 'git touched it less than an hour ago';
  }

  /** The removal when its work is proved safe, else why it stays, or null when this pass has no proof left to spend. */
  private async settle(project: Project, worktree: Listed, key: string, standing: Holder[], claimed: Claims, budget: { proofs: number }): Promise<WorktreeCleanupResult | string | null> {
    // Its branch keeps the commit once the worktree goes; a detached head has only its witness.
    if (worktree.branch === null) return 'a detached head: only a worktree on a branch is removed on its own';
    if (worktree.head === null) return 'git names no commit for it';
    // A person's hold: git's own remove and prune pass it by, and so does the cleanup.
    if (worktree.locked !== null) return `git keeps it locked${worktree.locked ? ` (${worktree.locked})` : ''}`;
    const { branch, head } = worktree;
    // Captured before the contents and commit are checked: the removal goes
    // only from this same folder, and a replacement after it is refused when seen.
    const folder = await folderIdentity(worktree.path);
    if (folder === null) return 'its folder cannot be read';
    // The cheap reads first; `removeSettled` reads everything again before it removes.
    const left = await this.sweep.leftovers(project, worktree.path);
    const unsaved = [
      ...(left.tracked.length > 0 ? [`${left.tracked.length} uncommitted change${left.tracked.length === 1 ? '' : 's'}`] : []),
      ...(left.untracked.length > 0 ? [`${left.untracked.length} untracked (${left.untracked.slice(0, 3).join(', ')})`] : []),
      ...(left.ignored.length > 0 ? [`${left.ignored.length} ignored (${left.ignored.slice(0, 3).join(', ')})`] : []),
    ];
    if (unsaved.length > 0) return unsaved.join('; ');
    let reason: ThreadWorktreeRemoval['reason'] = 'clean';
    let merged: { sha: string; branch: string | null; number: number; url: string } | null = null;
    if (await this.sweep.unmerged(project, worktree)) {
      // Work that landed without a pull request, or under another head, is reported (`APPLIED`), never removed.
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
        // No gh, no GitHub remote, a lookup that failed: the worktree waits for a later pass.
        proof = null;
      }
      // Outside the lookup's `try`: a failed local read here is the worktree's error, not the forge's.
      if (proof === null || proof.sha !== head) {
        // One read of the default branches: the line names only what was compared.
        const check = await this.sweep.appliedIn(project, head, branch);
        return check.applied !== null ? APPLIED : `${unappliedWhy(check)}, and the cleanup could not verify a merged pull request for this head`;
      }
      merged = { sha: proof.sha, branch: proof.branch, number: proof.number, url: proof.url };
      reason = 'pr-merged';
    }
    // A restore or a thread that arrived during the awaits above is one
    // `removeSettled` refuses: it checks every thread again as git deletes,
    // and the pull requests linked by then as it takes the reservation.
    if (await claimed(branch, openLinkedHeads(this.#core.journal))) return null;
    const remotes = await this.sweep.fetched(project);
    const late = () => claimsBranch(openLinkedHeads(this.#core.journal), branch, remotes) ? `a live thread links an open pull request on ${branch}` : null;
    let removal: { branch: string | null; branchDeleted: boolean };
    try {
      removal = await this.sweep.removeSettled(project, { path: worktree.path, key, branch, head, folder }, merged, late);
    } catch (error) {
      return `the removal refused: ${messageOf(error)}`;
    }
    const record: ThreadWorktreeRemoval = {
      path: worktree.path,
      branch: removal.branch,
      branchDeleted: removal.branchDeleted,
      reason,
      ...(merged ? { pullRequest: { number: merged.number, url: merged.url } } : {}),
      removedAt: Date.now(),
    };
    for (const holder of standing) {
      this.#core.journal.setSetting(worktreeRemovalKey(holder.id), { ...record, path: holder.cwd });
      const thread: ThreadSummary | null = holder.deleted ? null : this.#core.journal.getThread(holder.id);
      if (thread) this.#core.bus.emit('thread.updated', withLoad(this.#core, thread));
    }
    const why = merged ? `pull request #${merged.number} merged` : 'nothing left that another branch lacks';
    this.#core.log('info', `removed the settled worktree ${worktree.path} (${why})${removal.branch ? `, branch ${removal.branch} ${removal.branchDeleted ? 'deleted' : 'kept'}` : ''}`, {
      source: 'worktree-cleanup', event: 'worktrees.removed', data: { projectId: project.id, reason, branchDeleted: removal.branchDeleted },
    });
    return { projectId: project.id, path: worktree.path, reason, branch: removal.branch, branchDeleted: removal.branchDeleted };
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

/**
 * Why `check` found no default branch with every change: a completed
 * comparison with a differing path (`not in`), no shared history, or a
 * comparison git could not read (a missing object, a failed read), each
 * by the branches it compared.
 */
function unappliedWhy(check: AppliedCheck): string {
  const name = (base: DefaultHead) => base.ref.replace(/^refs\/(heads|remotes)\//, '');
  const names = (bases: readonly DefaultHead[]) => bases.map(name).join(' or ');
  if (check.bases.length === 0) return 'commits on no other branch, not in a default branch';
  const parts = [
    ...(check.differs.length > 0 ? [`not in ${names(check.differs)}`] : []),
    ...(check.unrelated.length > 0 ? [`no history shared with ${names(check.unrelated)}`] : []),
    ...check.unread.map(({ base, why }) => `whether ${name(base)} has its changes could not be verified (${why})`),
  ];
  return `commits on no other branch, ${parts.join(', ')}`;
}
