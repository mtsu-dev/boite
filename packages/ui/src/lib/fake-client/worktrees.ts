/**
 * A project's worktrees and their removal, after `packages/core/src/worktree-sweep.ts`.
 * No git here: `ctx.worktrees` is what `git worktree list` would report, with
 * what the core would read off each one, and the thread standing in it is
 * found by its `cwd` like the core finds it.
 */
import { RpcErrorCode, type Project, type ProjectId, type StorageCleanupItem, type StorageCleanupReport, type Thread, type ThreadCwdGoneData, type ThreadId, type WorktreeEntry } from '@boite/contracts';
import { RpcFailure } from '../client';
import { pathKey } from './checks';
import { folderGone } from './project-archive';
import { T0 } from './shared';
import type { FakeContext, FakeMethods } from './context';

/** One registration git would list, and what the core would find there. */
export interface FakeWorktree {
  projectId: string;
  path: string;
  branch: string | null;
  dirty: boolean;
  unmerged: boolean;
  /** Unmerged, with every change already on the default branch: reported, never removed by the cleanup. */
  applied?: boolean;
  missing: boolean;
  /**
   * Whether `git branch -d` would take the branch once the worktree is gone.
   * False for one whose commits sit on another branch that is not merged into
   * HEAD: not unmerged, but git keeps it and `branchDeleted` says so.
   */
  branchMerged: boolean;
}

const BOITE_ROOT = 'C:\\src\\.boite-worktrees\\boite';

/**
 * The seeded registrations: one clean, one dirty, one unmerged, one gone, one
 * the user made by hand outside the core's folder, one a live thread works in
 * and one an archived thread left behind.
 */
export function seedWorktrees(): FakeWorktree[] {
  const base = { dirty: false, unmerged: false, missing: false, branchMerged: true };
  return [
    // `t-scheduler`, waiting on a question: held, whatever `force` says.
    { ...base, projectId: 'p-boite', path: `${BOITE_ROOT}\\port-the-scheduler`, branch: 'boite/port-the-scheduler', dirty: true },
    // `t-parser`, archived: removable, and its commits are nowhere else.
    { ...base, projectId: 'p-boite', path: `${BOITE_ROOT}\\rework-the-parser`, branch: 'boite/rework-the-parser', unmerged: true },
    { ...base, projectId: 'p-boite', path: `${BOITE_ROOT}\\fix-the-login`, branch: 'boite/fix-the-login' },
    { ...base, projectId: 'p-boite', path: `${BOITE_ROOT}\\try-a-bigger-cache`, branch: 'boite/try-a-bigger-cache', dirty: true },
    { ...base, projectId: 'p-boite', path: `${BOITE_ROOT}\\spike-the-tray`, branch: 'boite/spike-the-tray', unmerged: true, applied: true },
    { ...base, projectId: 'p-boite', path: `${BOITE_ROOT}\\old-bench`, branch: 'boite/old-bench', missing: true },
    { ...base, projectId: 'p-boite', path: 'C:\\src\\boite-release', branch: 'release/2.0', branchMerged: false },
    { ...base, projectId: 'p-notes', path: 'C:\\src\\.boite-worktrees\\notes\\sort-the-journal', branch: 'boite/sort-the-journal' }
  ];
}

/** The archived thread whose worktree `seedWorktrees` keeps: last touched two days before the seed. */
export function seedArchivedThread(): Thread {
  const at = T0 - 2 * 86_400_000;
  return {
    id: 't-parser', projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null,
    permissionMode: 'default', archived: true, pinned: false, title: 'Rework the parser', titleSource: 'prompt',
    cwd: `${BOITE_ROOT}\\rework-the-parser`, branch: 'boite/rework-the-parser', status: 'idle', unread: false,
    sessionId: null, load: null, context: null, createdAt: at, updatedAt: at, messagesBefore: null, commands: [],
    turns: [], messages: []
  };
}

/** What `git worktree add` leaves behind a thread the fake placed in one: a clean registration. */
export function registerFakeWorktree(ctx: FakeContext, projectId: string, placed: { path: string; branch: string }): void {
  ctx.removedWorktrees.delete(pathKey(placed.path));
  ctx.deletedBranches.delete(pathKey(placed.path));
  if (ctx.worktrees.some((entry) => pathKey(entry.path) === pathKey(placed.path))) return;
  ctx.worktrees.push({ projectId, path: placed.path, branch: placed.branch, dirty: false, unmerged: false, missing: false, branchMerged: true });
}

function inside(root: string, target: string): boolean {
  return target === root || target.startsWith(`${root}/`);
}

/** The folders taken off the fake's disk that hold `path`, itself included. */
function goneAbove(ctx: FakeContext, path: string): string[] {
  const key = pathKey(path);
  return [...ctx.removedWorktrees, ...ctx.goneFolders].filter((removed) => inside(removed, key));
}

/** Whether `path` is off the fake's disk. A folder the fake never removed is taken to exist. */
export function fakeFolderGone(ctx: FakeContext, path: string): boolean {
  return goneAbove(ctx, path).length > 0;
}

/**
 * Whether the thread's folder is there, after the core's silent restore
 * (`threads/cwd.ts`): a worktree folder that is gone gets its kept branch
 * checked out there again, unless the cleanup's `worktreeRemoved` names it
 * or the branch went too.
 */
export function fakeCwdPresent(ctx: FakeContext, thread: Thread): boolean {
  const key = pathKey(thread.cwd);
  const gone = goneAbove(ctx, thread.cwd);
  if (gone.length === 0) return true;
  if (thread.branch === null || thread.projectId === null || thread.worktreeRemoved || ctx.deletedBranches.has(key) || !gone.every((removed) => removed === key)) return false;
  ctx.goneFolders.delete(key);
  registerFakeWorktree(ctx, thread.projectId, { path: thread.cwd, branch: thread.branch });
  return true;
}

/**
 * The row's `folderGone`, as the core marks it when a turn or a send meets
 * the missing folder; `worktree` read again each time. `turnId` keeps the
 * failed turn an earlier mark named.
 */
export function markFolderGone(ctx: FakeContext, thread: Thread, turnId: string | null = null): void {
  const project = ctx.projects.find((p) => p.id === thread.projectId);
  const worktree = project !== undefined && project.kind !== 'drafts' && project.repository !== false && !fakeFolderGone(ctx, project.path);
  const earlier = thread.folderGone?.path === thread.cwd ? thread.folderGone : null;
  thread.folderGone = { path: thread.cwd, at: earlier?.at ?? ctx.now(), turnId: turnId ?? earlier?.turnId ?? null, branch: thread.branch, worktree };
  ctx.touch(thread);
}

/**
 * The core's `requireCwd` in `threads/rpc.ts`: a thread whose folder is gone
 * and cannot be restored is refused (`ThreadCwdGoneData`), and its row now
 * carries `folderGone` for every client; one that is there again clears it.
 */
export function requireFakeCwd(ctx: FakeContext, thread: Thread): void {
  if (thread.archived) return;
  if (fakeCwdPresent(ctx, thread)) {
    // Back on the disk: the row stops waiting.
    // Someone put it back: the cleanup's notice for this folder goes too, as the core's `folderBack`.
    if (thread.folderGone || thread.worktreeRemoved) {
      thread.folderGone = null;
      thread.worktreeRemoved = null;
      ctx.touch(thread);
    }
    return;
  }
  markFolderGone(ctx, thread);
  throw new RpcFailure({
    code: RpcErrorCode.Refused,
    message: `the folder ${thread.cwd} this thread works in does not exist any more: its worktree was removed or the folder moved`,
    data: { threadId: thread.id, cwd: thread.cwd, reason: 'cwd-gone', field: 'cwd', expected: 'an existing folder' } satisfies ThreadCwdGoneData
  });
}

function refused(message: string, data: Record<string, unknown>): RpcFailure {
  return new RpcFailure({ code: RpcErrorCode.Refused, message, data });
}

function repository(ctx: FakeContext, projectId: string): Project {
  const project = ctx.projects.find((p) => p.id === projectId);
  if (!project) throw ctx.notFound('project', projectId);
  if (ctx.goneFolders.has(pathKey(project.path))) throw folderGone(project.path, { field: 'projectId', projectId, project: project.name });
  if (project.repository === false) {
    throw refused(`${project.path} is not a git repository: it has no worktrees`, {
      projectId, path: project.path, field: 'projectId', expected: 'a project that is a git repository'
    });
  }
  return project;
}

function describe(ctx: FakeContext, worktree: FakeWorktree): WorktreeEntry {
  const key = pathKey(worktree.path);
  const standing = [...ctx.threads.values()].filter((thread) => inside(key, pathKey(thread.cwd)));
  const holder = standing.find((thread) => !thread.archived) ?? standing[0] ?? null;
  return {
    path: worktree.path,
    branch: worktree.branch,
    dirty: worktree.missing ? false : worktree.dirty,
    unmerged: worktree.unmerged,
    applied: worktree.unmerged && worktree.applied === true,
    missing: worktree.missing,
    threadId: (holder?.id ?? null) as ThreadId | null,
    threadTitle: holder?.title ?? null,
    threadArchived: holder?.archived ?? false
  };
}

/**
 * The core's catch-up pass (`storage.cleanup`, `worktree-cleanup.ts`) over the
 * seeded registrations: a worktree no open conversation uses goes, with its
 * branch when every commit is elsewhere (`remove`), without it otherwise
 * (`retire`, restored by the next message); uncommitted changes keep it. No
 * scratch folder here: the fake has no disk to age.
 */
function storageCleanup(ctx: FakeContext, apply: boolean): StorageCleanupReport {
  const items: StorageCleanupItem[] = [];
  for (const worktree of [...ctx.worktrees]) {
    const project = ctx.projects.find((p) => p.id === worktree.projectId);
    if (!project || worktree.missing || pathKey(worktree.path) === pathKey(project.path)) continue;
    const key = pathKey(worktree.path);
    const standing = [...ctx.threads.values()].filter((thread) => inside(key, pathKey(thread.cwd)));
    if (standing.length === 0 || standing.some((thread) => !thread.archived)) continue;
    const base = { kind: 'worktree' as const, path: worktree.path, projectId: project.id as ProjectId, branch: worktree.branch };
    if (worktree.dirty) { items.push({ ...base, action: 'keep', reason: 'uncommitted changes' }); continue; }
    const action = worktree.unmerged ? 'retire' as const : 'remove' as const;
    const reason = worktree.unmerged ? 'its commits are on no other branch: the branch stays' : 'its last commit is on another branch';
    if (apply) {
      ctx.worktrees.splice(ctx.worktrees.indexOf(worktree), 1);
      ctx.removedWorktrees.add(key);
      if (action === 'remove') ctx.deletedBranches.add(key);
    }
    items.push({ ...base, action, reason, ...(apply ? { done: true } : {}) });
  }
  return { applied: apply, items };
}

export function worktreeMethods(ctx: FakeContext) {
  return {
    'storage.cleanup': async (params) => {
      const apply = params?.apply ?? false;
      if (typeof apply !== 'boolean') {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'storage.cleanup apply must be a boolean', data: { field: 'apply', expected: 'true, false or absent' } });
      }
      return storageCleanup(ctx, apply);
    },
    'worktrees.recoveries': async () => [],
    'worktrees.list': async (params) => {
      const project = repository(ctx, params.projectId);
      return ctx.worktrees
        .filter((entry) => entry.projectId === project.id && pathKey(entry.path) !== pathKey(project.path))
        .map((entry) => describe(ctx, entry));
    },
    'worktrees.remove': async (params) => {
      const { projectId, path, force } = params;
      if (typeof path !== 'string' || path.length === 0) {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'worktrees.remove path must be a non-empty string', data: { field: 'path', expected: 'a worktree of this project' } });
      }
      if (force !== undefined && typeof force !== 'boolean') {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'worktrees.remove force must be a boolean', data: { field: 'force', expected: 'true, false or absent' } });
      }
      const project = repository(ctx, projectId);
      if (pathKey(path) === pathKey(project.path)) {
        throw refused(`${path} is the project's own checkout, not a worktree to remove`, {
          projectId, path, field: 'path', expected: 'a linked worktree, not the main checkout'
        });
      }
      const target = ctx.worktrees.find((entry) => entry.projectId === project.id && pathKey(entry.path) === pathKey(path));
      if (!target) {
        throw refused(`${path} is not a worktree git lists for ${project.name}`, {
          projectId, path, field: 'path', expected: 'a worktree of this project'
        });
      }
      const entry = describe(ctx, target);
      if (entry.threadId !== null && !entry.threadArchived) {
        throw refused(`thread "${entry.threadTitle}" (${entry.threadId}) works in ${path}: archive it first`, {
          projectId, path, threadId: entry.threadId, threadTitle: entry.threadTitle,
          field: 'path', expected: 'a worktree no live thread uses'
        });
      }
      const targetKey = pathKey(target.path);
      const nested = ctx.worktrees.find((candidate) => candidate.projectId === project.id && candidate !== target && inside(targetKey, pathKey(candidate.path)));
      if (nested) {
        throw refused(`${target.path} contains another worktree or repository (${nested.path}). Remove or move it first.`, {
          says: 'worktree-nested', projectId, path: target.path, nested: nested.path,
          field: 'path', expected: 'a worktree with no other worktree or repository inside it'
        });
      }
      if (force !== true && (entry.dirty || entry.unmerged)) {
        const reasons = [
          ...(entry.dirty ? ['This worktree has uncommitted changes.'] : []),
          ...(entry.unmerged ? ['This worktree has commits on no other branch.'] : [])
        ];
        throw refused(reasons.join(' '), {
          projectId, path, dirty: entry.dirty, unmerged: entry.unmerged,
          field: 'force', expected: 'force: true, or a worktree with nothing to lose'
        });
      }
      ctx.worktrees = ctx.worktrees.filter((candidate) => candidate !== target);
      ctx.removedWorktrees.add(pathKey(target.path));
      const branchDeleted = target.branch !== null && (force === true || target.branchMerged);
      if (branchDeleted) ctx.deletedBranches.add(pathKey(target.path));
      return { ok: true as const, branchDeleted };
    }
  } satisfies Partial<FakeMethods>;
}
