/*
 * The worktrees a project's repository carries, and their removal. A person
 * reads the list and removes one at a time; `worktree-cleanup.ts` removes the
 * settled ones on its own through `removeSettled`, under the same refusals.
 * The list is what `git worktree list` reports, not what threads remember, so
 * a worktree whose thread was deleted, or one the user added by hand, shows
 * too. A removal refuses what would lose work unless the caller says `force`
 * or a merged pull request names the exact head, and never touches a worktree
 * a live thread stands in.
 */

import { lstat, stat } from 'node:fs/promises';
import { basename, dirname, join, resolve } from 'node:path';
import type { Project, ProjectId, ThreadId, ThreadSummary, WorktreeEntry } from '@boite/contracts';
import type { Core } from './core.ts';
import { folderGone, invalidParams, messageOf, refused } from './errors.ts';
import { git as readGit } from './git/read.ts';
import { inside, keyOf } from './checkouts.ts';
import { fetchedRepositories } from './pull-requests.ts';

export { inside } from './checkouts.ts';
import { assertCheckoutVacant, publishInterruptedCheckoutRecoveries, realKey, removeCleanCheckout, restoreInterruptedCheckout, withVacantCheckout } from './checkout-removal.ts';
import { listCheckoutRecoveries } from './checkout-recovery.ts';
export { realKey } from './checkout-removal.ts';
import { followedRemote, withRegistration, worktreeRoot } from './worktree.ts';

/**
 * How many worktrees are described at once. Each costs a `git status` walk of
 * its tree and a `for-each-ref --contains`: CPU-bound reads that share the
 * core's git read slots with the panels.
 */
const DESCRIBE_AT_ONCE = 4;

/**
 * What the `applied` reads (`defaultHeads`, `appliedIn`) run with: no
 * replacement object and no graft file, whatever the repository holds, so
 * the comparison sees the commits and trees as recorded, and no lazy fetch,
 * so a partial clone's missing object fails the read instead of being
 * fetched and written under `.git` (`GIT_NO_LAZY_FETCH`, Git 2.44). Git opens
 * the graft file by this exact name only, and nothing can exist under a
 * regular file such as the running executable. Only that report uses it:
 * every read and command that decides or performs a removal sees the
 * repository as the person's git does.
 */
const ANCESTRY_ENV = { GIT_NO_REPLACE_OBJECTS: '1', GIT_GRAFT_FILE: join(process.execPath, 'no-grafts'), GIT_NO_LAZY_FETCH: '1' } as const;

/**
 * Put before the reads that open objects (`merge-base`, `diff-tree`): the
 * same switch as `GIT_NO_LAZY_FETCH`, which a Git older than 2.44 ignores
 * but rejects as an option, so there the comparison fails and stays
 * unverified instead of fetching.
 */
const NO_LAZY_FETCH = '--no-lazy-fetch';

interface GitRun {
  code: number;
  stdout: string;
  stderr: string;
}

/**
 * How a branch may go once its worktree is removed: at `sha`, and with
 * `requireContainment` only while another branch holds that commit.
 */
/** `keep`: the branch stays whatever holds its commit. */
type BranchProof = { sha: string; branch: string | null; requireContainment?: true; keep?: true };

/** How `removeSettled` goes beyond its strict default. */
export interface SettledRemoval {
  keepBranch?: boolean;
  dropIgnored?: boolean;
  retiring?: readonly ThreadId[];
}

/** Where a retired checkout's commits that only its HEAD log reached are kept. */
export const KEPT_REFS = 'refs/boite/kept';

/** A default branch as `for-each-ref` reads it. */
export interface DefaultHead { ref: string; oid: string }

/**
 * What `appliedIn` found, branch by branch: `applied`, the branch with every
 * change, or null; `bases`, every default branch it compared; and, for those
 * without the changes, whether the comparison completed and found a
 * differing path (`differs`), found no shared history (`unrelated`), or
 * could not be read (`unread`, with git's reason: a missing object in a
 * partial clone, a failed read).
 */
export interface AppliedCheck {
  applied: DefaultHead | null;
  bases: DefaultHead[];
  differs: DefaultHead[];
  unrelated: DefaultHead[];
  unread: { base: DefaultHead; why: string }[];
}

/** A folder itself: a checkout made again at the same path has another inode or change time. */
export interface FolderIdentity { dev: bigint; ino: bigint; ctimeNs: bigint }

/** `path`'s own identity (`lstat`), read before its contents and commit are checked; null without one. */
export async function folderIdentity(path: string): Promise<FolderIdentity | null> {
  const info = await lstat(path, { bigint: true }).catch(() => null);
  return info === null ? null : { dev: info.dev, ino: info.ino, ctimeNs: info.ctimeNs };
}

/**
 * A worktree as the cleanup checked it, by the path git lists, its real key,
 * branch, head and folder: the removal goes on only while git lists that
 * same one, in that same folder.
 */
export interface CheckedWorktree { path: string; key: string; branch: string; head: string; folder: FolderIdentity }

/** Why the removal must stop at the reservation, or null: read with no await before it. */
export type LateRefusal = () => string | null;

/** What `git status --porcelain=v1 -z --untracked-files=normal --ignored=matching` reports, by kind. */
export interface CheckoutLeftovers {
  /** Changed, staged or conflicted tracked files. */
  tracked: string[];
  untracked: string[];
  ignored: string[];
}

export function parseLeftovers(porcelain: string): CheckoutLeftovers {
  const found: CheckoutLeftovers = { tracked: [], untracked: [], ignored: [] };
  const records = porcelain.split('\0');
  for (let at = 0; at < records.length; at += 1) {
    const record = records[at]!;
    if (record.length < 4) continue;
    const code = record.slice(0, 2);
    const path = record.slice(3);
    if (code === '??') found.untracked.push(path);
    else if (code === '!!') found.ignored.push(path);
    else {
      found.tracked.push(path);
      // A rename or copy, staged or in the worktree, carries its source as the next record.
      if (code[0] === 'R' || code[0] === 'C' || code[1] === 'R' || code[1] === 'C') at += 1;
    }
  }
  return found;
}

export interface Listed {
  path: string;
  head: string | null;
  branch: string | null;
  main: boolean;
  /** Why git keeps it locked (`locked <reason>`), '' with no reason, null when it is not locked: a person's hold, which the cleanup keeps. */
  locked: string | null;
}

/** Git's first error line for `command`, or its exit code. */
function gitError(command: string, run: GitRun): string {
  return `git ${command}: ${run.stderr.trim().split('\n')[0] || `exit ${run.code}`}`;
}

/** The trace id the sweep's git runs under: one per project, like `workspace:<id>` for a mission. */
function traceId(projectId: ProjectId): string {
  return `worktrees:${projectId}`;
}

/** `work` on every item, at most `limit` at once, the answers in the items' order. */
async function inOrder<T, R>(items: readonly T[], limit: number, work: (item: T) => Promise<R>): Promise<R[]> {
  const out = new Array<R>(items.length);
  let next = 0;
  const lane = async (): Promise<void> => {
    while (next < items.length) {
      const at = next;
      next += 1;
      out[at] = await work(items[at] as T);
    }
  };
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, lane));
  return out;
}


async function exists(path: string): Promise<boolean> {
  try {
    return (await stat(path)).isDirectory();
  } catch {
    return false;
  }
}

async function present(path: string): Promise<boolean> {
  try {
    await stat(path);
    return true;
  } catch {
    return false;
  }
}

/** `git worktree list --porcelain -z`: one record per worktree, the main checkout first. */
export function parseWorktreeList(out: string): Listed[] {
  const entries: Listed[] = [];
  for (const block of out.split('\0\0')) {
    const fields = block.split('\0').filter((field) => field.length > 0);
    const location = fields.find((field) => field.startsWith('worktree '))?.slice('worktree '.length);
    if (location === undefined) continue;
    const head = fields.find((field) => field.startsWith('HEAD '))?.slice('HEAD '.length) ?? null;
    const ref = fields.find((field) => field.startsWith('branch '))?.slice('branch '.length) ?? null;
    const locked = fields.find((field) => field === 'locked' || field.startsWith('locked '))?.slice('locked '.length) ?? null;
    entries.push({
      path: resolve(location),
      head: head !== null && /^0+$/.test(head) ? null : head,
      branch: ref === null ? null : ref.replace(/^refs\/heads\//, ''),
      main: entries.length === 0 || fields.includes('bare'),
      locked,
    });
  }
  return entries;
}

export class WorktreeSweep {
  constructor(private readonly core: Core) {}

  /** Only overlapping panel reads share a listing. Removal and cleanup always inspect Git themselves. */
  readonly #listing = new Map<ProjectId, Promise<Listed[]>>();

  async list(projectId: ProjectId): Promise<WorktreeEntry[]> {
    const project = this.project(projectId);
    let pending = this.#listing.get(projectId);
    if (!pending) {
      pending = this.listed(project).finally(() => this.#listing.delete(projectId));
      this.#listing.set(projectId, pending);
    }
    const listed = await pending;
    const [own, keys, holders] = await Promise.all([
      realKey(project.path),
      Promise.all(listed.map((worktree) => realKey(worktree.path))),
      this.holders(project, listed),
    ]);
    const linked = listed.flatMap((worktree, at) => (worktree.main || keys[at] === own ? [] : [{ worktree, key: keys[at] as string }]));
    // Read once for the list: whether a default branch already has the changes of an unmerged head. A failed read says no.
    let defaults: Promise<DefaultHead[]> | null = null;
    const applied = (worktree: Listed) => worktree.head === null ? Promise.resolve(false)
      : this.appliedIn(project, worktree.head, worktree.branch, defaults ??= this.defaultHeads(project, null)).then((found) => found.applied !== null, () => false);
    return inOrder(linked, DESCRIBE_AT_ONCE, ({ worktree, key }) => this.describe(project, worktree, key, holders, applied));
  }

  async remove(params: { projectId: ProjectId; path: string; force?: boolean }): Promise<{ ok: true; branchDeleted: boolean }> {
    const { projectId, path, force } = params;
    if (typeof path !== 'string' || path.length === 0) {
      throw invalidParams('worktrees.remove path must be a non-empty string', { field: 'path', expected: 'a worktree of this project' });
    }
    if (force !== undefined && typeof force !== 'boolean') {
      throw invalidParams('worktrees.remove force must be a boolean', { field: 'force', expected: 'true, false or absent' });
    }
    const project = this.project(projectId);
    const listed = await this.listed(project);
    const wanted = await realKey(path);
    const keys = await Promise.all(listed.map((worktree) => realKey(worktree.path)));
    const target = listed.find((_, at) => keys[at] === wanted);
    if (target === undefined) {
      throw refused(`${path} is not a worktree git lists for ${project.name}`, {
        projectId, path, field: 'path', expected: 'a worktree of this project',
      });
    }
    if (target.main || wanted === (await realKey(project.path))) {
      throw refused(`${path} is the project's own checkout, not a worktree to remove`, {
        projectId, path, field: 'path', expected: 'a linked worktree, not the main checkout',
      });
    }
    await assertCheckoutVacant(this.core, project, target.path);
    const entry = await this.describe(project, target, wanted, await this.holders(project, listed));
    if (force !== true && (entry.dirty || entry.unmerged)) {
      const reasons = [
        ...(entry.dirty ? ['This worktree has uncommitted changes.'] : []),
        ...(entry.unmerged ? ['This worktree has commits on no other branch.'] : []),
      ];
      throw refused(reasons.join(' '), {
        projectId, path, dirty: entry.dirty, unmerged: entry.unmerged,
        field: 'force', expected: 'force: true, or a worktree with nothing to lose',
      });
    }
    const branchDeleted = await this.detach(project, path, target, force === true ? 'force' : 'merged-only');
    return { ok: true, branchDeleted };
  }

  /**
   * The automatic removal of `worktree-cleanup.ts`: `remove` without force,
   * read again at this moment, of the worktree the cleanup `checked` and no
   * other: git must still list that path, real key, branch and head, here and
   * again under the registration gate. An unmerged head passes only when
   * `merged` names it, the head of a pull request GitHub says was merged (a
   * squash or rebase merge leaves those commits on no local branch). A head
   * whose changes a default branch already has (`appliedIn`) proves nothing
   * here: the cleanup keeps it. Only a worktree on a branch goes: a
   * detached head would lose its last reference if its witness went during
   * the removal. The checkout must still be there, and once staged still be
   * that folder on that branch at that head (`removeCleanCheckout`, which
   * takes no git lock, as on main). `late` is asked again as the removal takes its
   * reservation. The branch then goes only if it still points at that head
   * and no other worktree has it. Any ignored file keeps the worktree.
   *
   * `options.keepBranch` retires the folder alone: an unmerged head passes,
   * its branch stays with every commit, and commits only the checkout's HEAD
   * log holds get a ref under `refs/boite/kept/`. `options.dropIgnored`
   * deletes ignored files instead of keeping the worktree for them.
   * `options.retiring` names open, idle threads that give the checkout up.
   */
  async removeSettled(project: Project, checked: CheckedWorktree, merged: { sha: string; branch: string | null } | null, late?: LateRefusal, options: SettledRemoval = {}): Promise<{ branch: string | null; branchDeleted: boolean }> {
    const { path } = checked;
    const listed = await this.listed(project);
    const target = listed.find((worktree) => worktree.path === path);
    const changed = target === undefined ? 'git no longer lists it' : target.main ? 'it is the main checkout' : await this.changedSince(project, target, checked);
    if (target === undefined || changed !== null) {
      throw refused(`${path} is no longer the worktree the cleanup checked: ${changed}`, { projectId: project.id, path });
    }
    const retiring = options.retiring ?? [];
    await assertCheckoutVacant(this.core, project, target.path, retiring);
    const entry = await this.describe(project, target, checked.key, await this.holders(project, listed));
    if (entry.missing) throw refused(`${path} is already gone`, { projectId: project.id, path });
    if (entry.dirty) throw refused('This worktree has uncommitted changes.', { projectId: project.id, path, dirty: true });
    const proof: BranchProof | null = merged !== null && checked.head === merged.sha ? merged : null;
    if (entry.unmerged && proof === null && options.keepBranch !== true) throw refused('This worktree has commits on no other branch.', { projectId: project.id, path, unmerged: true });
    const rule: BranchProof = options.keepBranch === true ? { sha: checked.head, branch: checked.branch, keep: true } : proof ?? { sha: checked.head, branch: checked.branch, requireContainment: true };
    const branchDeleted = await this.detach(project, path, target, rule, { checked, late, dropIgnored: options.dropIgnored === true, retiring });
    return { branch: checked.branch, branchDeleted };
  }

  /** Why `worktree` is not the one `checked` names: another path, key, branch, head or folder, or the project's own checkout. Null when it is. */
  private async changedSince(project: Project, worktree: Listed, checked: CheckedWorktree): Promise<string | null> {
    if (worktree.path !== checked.path || worktree.branch !== checked.branch || worktree.head !== checked.head) return 'git lists another branch or head there';
    const key = await realKey(worktree.path);
    if (key !== checked.key || key === await realKey(project.path)) return 'its path resolves to another folder';
    const folder = await folderIdentity(worktree.path);
    if (folder === null || folder.dev !== checked.folder.dev || folder.ino !== checked.folder.ino || folder.ctimeNs !== checked.folder.ctimeNs) return 'another folder, or one changed since, is at its path';
    return null;
  }

  /**
   * `git worktree remove`, then the branch. No prune: it would also drop the
   * HEAD and index of any other worktree whose folder is unavailable for now.
   * `merged-only` lets git
   * keep a branch it does not see merged (`branch -d`); `force` deletes it
   * (`branch -D`); a proof deletes it only while it still points at the
   * proved head (`update-ref -d` compares first) and no worktree has it.
   */
  private async detach(project: Project, path: string, target: Listed, branchRule: 'force' | 'merged-only' | BranchProof, settledBy?: { checked: CheckedWorktree; late?: LateRefusal; dropIgnored?: boolean; retiring?: readonly ThreadId[] }): Promise<boolean> {
    // A vanished directory loses its registration to the same unforced `remove` (git 2.55 exits 0 on it).
    const removal = ['worktree', 'remove', ...(branchRule === 'force' ? ['--force'] : []), target.path];
    // Reserve immediately after the final occupancy check and hold through removal.
    const git = (args: string[], indexFile?: string) => this.git(project, project.path, args, indexFile);
    // A proof comes from `removeSettled` alone, for a checkout on its branch at the proved head.
    const settled = typeof branchRule === 'string' || target.branch === null || settledBy === undefined ? null : {
      branch: target.branch, head: branchRule.sha, folder: settledBy.checked.folder,
      dropIgnored: settledBy.dropIgnored === true,
      keepOrphansUnder: `${KEPT_REFS}/${basename(path).replace(/[^A-Za-z0-9_-]+/g, '-') || 'worktree'}`,
    };
    const remove = () => {
      if (typeof branchRule === 'string') return git(removal);
      if (settled === null) throw refused(`${path} has a detached head: only a worktree on a branch is removed on its own`, { projectId: project.id, path });
      return removeCleanCheckout(this.core, target.path, git, undefined, settled);
    };
    const removed = await this.registered(project, async (): Promise<GitRun> => {
      if (typeof branchRule !== 'string') {
        await restoreInterruptedCheckout(this.core, project, target.path, target.branch, git);
        // Under the gate no Boite registration moves; read git's list again for one made outside.
        if (settledBy === undefined) return { code: 1, stdout: '', stderr: `${path} was not checked for an automatic removal` };
        const again = await this.read(project, project.path, ['worktree', 'list', '--porcelain', '-z']);
        if (again.code !== 0) return again;
        const now = parseWorktreeList(again.stdout).find((worktree) => worktree.path === target.path);
        const changed = now === undefined ? 'git no longer lists it' : now.locked !== null ? 'git keeps it locked' : await this.changedSince(project, now, settledBy.checked);
        if (changed !== null) return { code: 1, stdout: '', stderr: `it is no longer the worktree the cleanup checked: ${changed}` };
      }
      return withVacantCheckout(this.core, project, target.path, remove, [path], settledBy?.retiring ?? [], settledBy?.late);
    });
    if (removed.code !== 0) {
      throw refused(`git worktree remove failed for ${path}: ${removed.stderr.trim() || `exit ${removed.code}`}`, { projectId: project.id, path });
    }
    let branchDeleted = false;
    if (target.branch !== null && !(typeof branchRule !== 'string' && branchRule.keep === true)) {
      const deleted = typeof branchRule === 'string'
        ? await this.registered(project, () => this.git(project, project.path, ['branch', branchRule === 'force' ? '-D' : '-d', target.branch!]))
        : await this.deleteProvedBranch(project, target.branch, branchRule, settledBy?.late);
      branchDeleted = deleted.code === 0;
      if (!branchDeleted) this.core.log('info', `kept the branch ${target.branch} after removing ${path}: ${deleted.stderr.trim() || `exit ${deleted.code}`}`);
    }
    return branchDeleted;
  }

  /** `late` is asked again under the lock, with no await before the deletion starts. */
  private async deleteProvedBranch(project: Project, branch: string, proof: BranchProof, late?: LateRefusal): Promise<GitRun> {
    if (proof.branch !== branch) return { code: 1, stdout: '', stderr: `the merge proof is for ${proof.branch ?? 'a detached head'}, not ${branch}` };
    // One locked section: `update-ref` does not refuse a branch a worktree has, so
    // no registration may take the branch back between the list and the deletion.
    return this.registered(project, async () => {
      const listed = await this.read(project, project.path, ['worktree', 'list', '--porcelain', '-z']);
      if (listed.code !== 0) return { code: listed.code, stdout: '', stderr: `cannot list worktrees: ${listed.stderr.trim() || `exit ${listed.code}`}` };
      const holder = parseWorktreeList(listed.stdout).find((worktree) => worktree.branch === branch);
      if (holder !== undefined) return { code: 1, stdout: '', stderr: `${branch} is checked out at ${holder.path}` };
      const own = `refs/heads/${branch}`;
      // A live thread may have linked a pull request on the branch while git removed the worktree.
      const update = (args: string[], transaction?: string): Promise<GitRun> => {
        const why = late?.() ?? null;
        return why !== null ? Promise.resolve({ code: 1, stdout: '', stderr: why }) : this.git(project, project.path, args, undefined, transaction);
      };
      if (!proof.requireContainment) return update(['update-ref', '-d', own, proof.sha]);
      let witness;
      try {
        witness = (await this.containingRefs(project, proof.sha)).find(ref => ref.name !== own && !ref.symbolic);
      } catch (error) {
        return { code: 1, stdout: '', stderr: messageOf(error) };
      }
      if (!witness) return { code: 1, stdout: '', stderr: 'no other branch contains its commit' };
      // Git locks and verifies the containing ref in the same transaction as the deletion.
      const transaction = `verify ${witness.name} ${witness.oid}\noption no-deref\ndelete ${own} ${proof.sha}\n`;
      return update(['update-ref', '--stdin'], transaction);
    });
  }

  private project(projectId: ProjectId): Project {
    if (typeof projectId !== 'string') throw invalidParams('projectId must be a string', { field: 'projectId', expected: 'a project id' });
    return this.core.projects.require(projectId);
  }

  async listed(project: Project): Promise<Listed[]> {
    // A `.git` folder, or the file a linked worktree has: the test `Worktrees.add` refuses on.
    if (!(await present(project.path))) throw folderGone(project.path, { field: 'projectId', projectId: project.id, project: project.name });
    if (!(await present(resolve(project.path, '.git')))) {
      throw refused(`${project.path} is not a git repository: it has no worktrees`, {
        projectId: project.id, path: project.path, field: 'projectId', expected: 'a project that is a git repository',
      });
    }
    const listed = await this.registered(project, () => this.read(project, project.path, ['worktree', 'list', '--porcelain', '-z']));
    if (listed.code !== 0) throw refused(`cannot list worktrees in ${project.path}: ${listed.stderr.trim() || `exit ${listed.code}`}`, { projectId: project.id });
    return parseWorktreeList(listed.stdout);
  }

  /**
   * The threads that may stand in one of these worktrees, archived ones
   * included, by the real key of their folder. Only those are resolved: the
   * project's own threads, and any whose folder as written lies in the
   * project, its worktree folder or a worktree git lists. Every thread in the
   * database went through `realpath` before, most of them in other projects.
   */
  async holders(project: Project, listed: readonly Listed[]): Promise<{ key: string; thread: ThreadSummary }[]> {
    const near = this.near(project, listed.map((worktree) => worktree.path));
    const threads = this.core.threads.list({ includeArchived: true }).filter((thread) => thread.projectId === project.id || near(thread.cwd));
    return Promise.all(threads.map(async (thread) => ({ key: await realKey(thread.cwd), thread })));
  }

  /** Whether a folder as written lies in the project, its worktree folder or one of `paths`. */
  private near(project: Project, paths: readonly string[]): (cwd: string) => boolean {
    const roots = new Set([project.path, worktreeRoot(project.path, this.core.settings.get().worktreeStorage, project.id), ...paths].map(keyOf));
    return (cwd) => {
      for (let at = keyOf(cwd); ; at = dirname(at)) {
        if (roots.has(at)) return true;
        if (dirname(at) === at) return false;
      }
    };
  }

  /** `applied` reads `WorktreeEntry.applied` for an unmerged head; false without it. */
  async describe(project: Project, worktree: Listed, key: string, holders: { key: string; thread: ThreadSummary }[], applied?: (worktree: Listed) => Promise<boolean>): Promise<WorktreeEntry> {
    // A removal holds this checkout: no git may start in it, and it is about to be gone.
    const leaving = (): boolean => this.core.worktrees.reservations.holder(worktree.path) !== null;
    let missing = leaving() || !(await exists(worktree.path));
    const standing = holders.filter((holder) => inside(key, holder.key)).map((holder) => holder.thread);
    const holder = standing.find((thread) => !thread.archived) ?? standing[0] ?? null;
    const [dirty, unmerged] = await Promise.all([
      missing ? Promise.resolve(false) : this.dirty(project, worktree.path).catch((error: unknown) => {
        if (!leaving()) throw error;
        missing = true;
        return false;
      }),
      this.unmerged(project, worktree),
    ]);
    return {
      path: worktree.path,
      branch: worktree.branch,
      dirty,
      unmerged,
      applied: unmerged && applied !== undefined && await applied(worktree),
      missing,
      threadId: holder?.id ?? null,
      threadTitle: holder?.title ?? null,
      threadArchived: holder?.archived ?? false,
    };
  }

  /**
   * The repositories the project fetches from, as `host/owner/name`. Null
   * when git cannot say or names none that a pull request could live in.
   */
  async fetched(project: Project): Promise<ReadonlySet<string> | null> {
    const remotes = await this.read(project, project.path, ['remote', '-v']).catch(() => null);
    if (remotes === null || remotes.code !== 0) return null;
    const repositories = fetchedRepositories(remotes.stdout);
    return repositories.size > 0 ? repositories : null;
  }

  async dirty(project: Project, path: string, includeIgnored = false): Promise<boolean> {
    const status = await this.read(project, path, ['status', '--porcelain=v1', '-z', '--untracked-files=normal', ...(includeIgnored ? ['--ignored=matching'] : [])]);
    if (status.code !== 0) throw refused(`git status failed in ${path}: ${status.stderr.trim() || `exit ${status.code}`}`, { projectId: project.id, path });
    return status.stdout.length > 0;
  }

  /** What would keep a removal from being clean, ignored files included. */
  async leftovers(project: Project, path: string): Promise<CheckoutLeftovers> {
    const status = await this.read(project, path, ['status', '--porcelain=v1', '-z', '--untracked-files=normal', '--ignored=matching']);
    if (status.code !== 0) throw refused(`git status failed in ${path}: ${status.stderr.trim() || `exit ${status.code}`}`, { projectId: project.id, path });
    return parseLeftovers(status.stdout);
  }

  /**
   * The project's default branch, as the cleanup's local lookup sees it,
   * with no network call (new worktrees can start elsewhere: the remote's
   * advertised HEAD or a sole local branch): the branch the followed
   * remote's HEAD names, read as a symref so that a name whose branch is
   * not fetched still counts, as that remote and the local branch have it.
   * Only when no remote HEAD names one, the first local branch of
   * `init.defaultBranch`, `main` and `master`, alone. One per commit, never
   * `own`: a worktree on a local `main` does not witness itself.
   */
  async defaultHeads(project: Project, own: string | null): Promise<DefaultHead[]> {
    const [refs, configured, remotes, preferred] = await Promise.all([
      this.readAncestry(project, ['for-each-ref', '--format=%(refname)%09%(objectname)%09%(symref)', 'refs/heads/', 'refs/remotes/']),
      this.readAncestry(project, ['config', '--get', 'init.defaultBranch']),
      this.readAncestry(project, ['remote']),
      this.readAncestry(project, ['config', '--get', 'checkout.defaultRemote']),
    ]);
    if (refs.code !== 0) throw refused(`git for-each-ref failed in ${project.path}: ${refs.stderr.trim() || `exit ${refs.code}`}`, { projectId: project.id });
    if (remotes.code !== 0) throw refused(`git remote failed in ${project.path}: ${remotes.stderr.trim() || `exit ${remotes.code}`}`, { projectId: project.id });
    const rows = refs.stdout.split('\n').filter(Boolean).map((line) => {
      const [ref, oid, symref] = line.split('\t');
      return { ref: ref!, oid: oid!, symref: symref ?? '' };
    });
    const direct = (ref: string) => rows.find((entry) => entry.ref === ref && entry.symref === '');
    const remote = followedRemote(remotes.stdout.trim().split(/\s+/).filter(Boolean), preferred.code === 0 ? preferred.stdout.trim() : '');
    let wanted: string[] = [];
    if (remote !== null) {
      // `for-each-ref` skips a symref whose branch is missing; `symbolic-ref` still reads its name.
      const prefix = `refs/remotes/${remote}/`;
      const head = await this.readAncestry(project, ['symbolic-ref', '-q', `${prefix}HEAD`]);
      if (head.code === 0 && head.stdout.trim().startsWith(prefix)) {
        const followed = head.stdout.trim();
        wanted = [followed, `refs/heads/${followed.slice(prefix.length)}`];
      } else if (head.code !== 0 && head.code !== 1) {
        throw refused(`git symbolic-ref failed in ${project.path}: ${head.stderr.trim() || `exit ${head.code}`}`, { projectId: project.id });
      }
    }
    if (wanted.length === 0) {
      const fallback = [configured.code === 0 ? configured.stdout.trim() : '', 'main', 'master'].filter(Boolean).map((name) => `refs/heads/${name}`).find((ref) => direct(ref) !== undefined);
      if (fallback !== undefined) wanted = [fallback];
    }
    const heads: DefaultHead[] = [];
    for (const ref of wanted) {
      if (own !== null && ref === `refs/heads/${own}`) continue;
      const row = direct(ref);
      if (row && !heads.some((head) => head.oid === row.oid)) heads.push({ ref: row.ref, oid: row.oid });
    }
    return heads;
  }

  /**
   * The default branch that already has every change of `head` though no
   * branch holds it, as when the work landed rebased, cherry-picked or
   * squashed: each path `head` changed from its merge base with that branch
   * has the same mode and object in that branch. Objects are compared by id,
   * with replacements, grafts and lazy fetching off (`ANCESTRY_ENV`, these
   * reads only): no merge, no merge driver, nothing written. A comparison git
   * cannot read, such as one that needs an object a partial clone lacks, is
   * `unread`, never applied. `own`, the worktree's branch, is no witness. It
   * proves the files only, never the commits behind them: it is reported,
   * and removes nothing. `heads`: `defaultHeads(project, null)`, read once
   * for many heads, else read here; the result names the bases it compared,
   * so an explanation never reads them again.
   */
  async appliedIn(project: Project, head: string, own: string | null, heads?: Promise<DefaultHead[]>): Promise<AppliedCheck> {
    const bases = heads === undefined ? await this.defaultHeads(project, own) : (await heads).filter((base) => own === null || base.ref !== `refs/heads/${own}`);
    const check: AppliedCheck = { applied: null, bases, differs: [], unrelated: [], unread: [] };
    for (const base of bases) {
      const fork = await this.readAncestry(project, [NO_LAZY_FETCH, 'merge-base', base.oid, head]);
      // Exit 1 with nothing printed: the two share no commit.
      if (fork.code === 1 && fork.stdout.trim() === '' && fork.stderr.trim() === '') {
        check.unrelated.push(base);
        continue;
      }
      if (fork.code !== 0) {
        check.unread.push({ base, why: gitError('merge-base', fork) });
        continue;
      }
      const [changed, differs] = await Promise.all([this.changedPaths(project, fork.stdout.trim(), head), this.changedPaths(project, base.oid, head)]);
      const failed = typeof changed === 'string' ? changed : typeof differs === 'string' ? differs : null;
      if (failed !== null) check.unread.push({ base, why: failed });
      else if ([...changed as Set<string>].some((path) => (differs as Set<string>).has(path))) check.differs.push(base);
      else {
        check.applied = base;
        return check;
      }
    }
    return check;
  }

  /**
   * The paths whose mode or object differs between two commits, renames off,
   * or why git could not read them. A path that is not UTF-8 may read as
   * another: that can only add a difference, never hide one.
   */
  private async changedPaths(project: Project, from: string, to: string): Promise<Set<string> | string> {
    const diff = await this.readAncestry(project, [NO_LAZY_FETCH, 'diff-tree', '-r', '-z', '--no-renames', '--ignore-submodules=none', from, to]);
    if (diff.code !== 0) return gitError('diff-tree', diff);
    // `:<modes> <objects> <status>` and the path, each ending in NUL.
    const fields = diff.stdout.split('\0');
    const paths = new Set<string>();
    for (let at = 0; at + 1 < fields.length; at += 2) paths.add(fields[at + 1]!);
    return paths;
  }

  /**
   * HEAD on no ref but the worktree's own branch. A worktree on an unborn
   * branch has nothing to lose.
   */
  async unmerged(project: Project, worktree: Pick<Listed, 'head' | 'branch'>): Promise<boolean> {
    if (worktree.head === null) return false;
    const own = worktree.branch === null ? null : `refs/heads/${worktree.branch}`;
    return !(await this.containingRefs(project, worktree.head)).some(ref => ref.name !== own);
  }

  private async containingRefs(project: Project, head: string): Promise<{ name: string; oid: string; symbolic: boolean }[]> {
    const refs = await this.read(project, project.path, ['--no-replace-objects', 'for-each-ref', '--format=%(refname)%09%(objectname)%09%(symref)', '--contains', head, 'refs/heads/', 'refs/remotes/']);
    if (refs.code !== 0) throw refused(`git for-each-ref failed in ${project.path}: ${refs.stderr.trim() || `exit ${refs.code}`}`, { projectId: project.id });
    return refs.stdout.split('\n').filter(Boolean).map(line => {
      const [name, oid, symref] = line.split('\t');
      return { name: name!, oid: oid!, symbolic: symref !== '' };
    });
  }

  /**
   * A read under the project's trace id, through the panels' reader: a
   * deadline, a shared slot, no index lock and no fsmonitor hook, so a status
   * in a worktree an agent is committing in takes no lock.
   */
  private read(project: Project, cwd: string, args: string[]): Promise<GitRun> {
    return readGit(this.core, traceId(project.id) as ThreadId, cwd, args, undefined, 'the worktree list');
  }

  /** `read` in the project's folder with `ANCESTRY_ENV`: for the `applied` report alone (`defaultHeads`, `appliedIn`). */
  private readAncestry(project: Project, args: string[]): Promise<GitRun> {
    return readGit(this.core, traceId(project.id) as ThreadId, project.path, args, undefined, 'the worktree list', undefined, ANCESTRY_ENV);
  }

  /** A registration command of the project's repository, behind the gate `Worktrees.add` holds. */
  private registered<T>(project: Project, work: () => Promise<T>): Promise<T> {
    return withRegistration(project.path, work);
  }

  /** A change under the project's trace id. No deadline: deleting a large tree takes what it takes. */
  private async git(project: Project, cwd: string, args: string[], indexFile?: string, input?: string): Promise<GitRun> {
    let spawned;
    try {
      const options = { cwd, env: indexFile === undefined ? undefined : { GIT_INDEX_FILE: indexFile } };
      if (input === undefined) spawned = this.core.procs.spawn(traceId(project.id), 'git', args, options);
      else {
        const piped = this.core.procs.spawnPiped(traceId(project.id), 'git', args, options);
        piped.proc.stdin.write(input);
        piped.proc.stdin.end();
        spawned = piped;
      }
    } catch (error) {
      throw refused(`git did not start in ${cwd} (${messageOf(error)}): the worktree list needs git on PATH`, { projectId: project.id, cwd });
    }
    const [stdout, stderr, code] = await Promise.all([new Response(spawned.proc.stdout).text(), new Response(spawned.proc.stderr).text(), spawned.exited]);
    return { code, stdout, stderr };
  }
}

export function registerWorktreeMethods(core: Core, sweep: WorktreeSweep = new WorktreeSweep(core)): void {
  // Owner only, absent from DEVICE_METHODS: both name paths on the host, and a removal deletes a folder.
  core.router.register('worktrees.list', (params) => sweep.list(params.projectId));
  core.router.register('worktrees.recoveries', async () => {
    await publishInterruptedCheckoutRecoveries(core, (commonDir, publish) => withRegistration(commonDir, publish, { cwdIsCommonDir: true }));
    return listCheckoutRecoveries(core);
  });
  core.router.register('worktrees.remove', (params) => sweep.remove(params));
}
