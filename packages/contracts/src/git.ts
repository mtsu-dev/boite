import type { ProjectId, ThreadId } from './ids';

export type GitChangeStatus = 'added' | 'modified' | 'deleted' | 'renamed' | 'copied' | 'untracked' | 'conflict';

/** One path `git status` reports, staged or not, with the numbers `git diff --numstat` gives it. */
export interface GitChange {
  /**
   * Relative to the thread's working directory, as `git.diff` takes it. A change
   * outside a subfolder thread is listed with its `../` (`../top.md`), and
   * `git.diff` refuses that path as outside the directory. Each file of a new
   * folder is one; a folder with too many of them, or that is a repository of
   * its own, is one path that ends with `/`.
   */
  path: string;
  status: GitChangeStatus;
  /** The previous path of a rename or copy, named the same way. */
  oldPath: string | null;
  staged: boolean;
  /** Null on a binary or untracked file, and from `files.changes` when the calls do not tell. */
  additions: number | null;
  deletions: number | null;
}

export interface GitStatus {
  branch: string | null;
  upstream: string | null;
  ahead: number;
  behind: number;
  changes: GitChange[];
}

/** Error data on a Git read refused because the thread is outside a repository. */
export interface GitOutsideRepository {
  reason: 'not-a-repository';
  threadId: ThreadId;
}

/** Maximum full name of a Git branch created by Boite, including prefix and collision suffix. */
export const BRANCH_NAME_MAX = 48;

/**
 * One folder the cleanup looked at. `remove`: the folder goes, and a
 * worktree's branch too once another branch or a merged pull request holds its
 * commit. `retire`: a worktree's folder goes, its branch stays with every
 * commit, and the next message to its conversation checks it out again.
 * `keep`: it stays, for `reason`.
 */
export interface StorageCleanupItem {
  kind: 'worktree' | 'scratch';
  path: string;
  /** The worktree's project; null for a scratch folder. */
  projectId: ProjectId | null;
  branch: string | null;
  action: 'remove' | 'retire' | 'keep';
  reason: string;
  /** Set when applied: whether the action happened; `error` says why not. */
  done?: boolean;
  error?: string;
}

export interface StorageCleanupReport {
  applied: boolean;
  items: StorageCleanupItem[];
}

/**
 * One linked worktree of a project's repository, as `worktrees.list` reads it
 * from `git worktree list`: the core's own in its configured storage and any the
 * user added by hand, never the main checkout. What it says is what a removal
 * would lose.
 */
export interface WorktreeEntry {
  /** The directory, in the form of the machine running the core. */
  path: string;
  /** The branch checked out there without `refs/heads/`, null on a detached HEAD. */
  branch: string | null;
  /** `git status` lists something: a modified, staged or untracked file. False when `missing`. */
  dirty: boolean;
  /**
   * HEAD is reachable from no local branch or remote-tracking ref other than
   * the worktree's own branch: removing the worktree and its branch loses
   * those commits. A branch with no commit of its own is not unmerged.
   */
  unmerged: boolean;
  /**
   * Unmerged, but the project's default branch already has every file its
   * commits changed, as they left it (they landed rebased, cherry-picked or
   * squashed). Reported only, it never authorizes a removal: the automatic
   * cleanup keeps such a worktree and its branch, since those commits are
   * still on no other branch, unless a merged pull request it proves on its
   * own names the exact head, which removes it as any merged head.
   */
  applied: boolean;
  /** Git still lists the worktree but its directory is gone. */
  missing: boolean;
  /**
   * The thread whose working directory is this worktree or a folder inside
   * it, compared without case on Windows. A live thread wins over an archived
   * one; null when no thread stands there.
   */
  threadId: ThreadId | null;
  threadTitle: string | null;
  /** That thread is archived: the worktree can be removed. False when `threadId` is null. */
  threadArchived: boolean;
}

export interface WorktreeRecovery {
  /** The original checkout path on the core's machine. */
  path: string;
  /** The Git commit retired, or null for a removal recorded by an older core. */
  commit: string | null;
  recoveryPath: string;
}

/** Both sides of one file, the working tree against `ref` (HEAD by default). */
export interface GitDiff {
  path: string;
  oldPath: string | null;
  status: GitChangeStatus;
  /** Null when the side does not exist: an added or a deleted file. */
  oldText: string | null;
  newText: string | null;
  binary: boolean;
  /** Either side was cut at `DIFF_MAX_BYTES`. */
  truncated: boolean;
  /** Only when the right to run the file changed: whether it may be run now. */
  executable?: boolean;
}

export interface GitRpcMethods {

  /** `git status` of the thread's working directory. Refused by name outside a repository. */
  'git.status': { params: { threadId: ThreadId }; result: GitStatus };
  /**
   * One file's two sides. `ref` is what the working tree is compared to, HEAD
   * by default. `oldPath` is the origin `git.status` gave the path, null for
   * none: given, the core reads that side without a status of its own, and
   * the answer's `status` is `renamed` or what the two sides show (`added`,
   * `deleted`, `modified`). Absent, the core asks git for the origin.
   */
  'git.diff': { params: { threadId: ThreadId; path: string; ref?: string; oldPath?: string | null }; result: GitDiff };

  /**
   * The linked worktrees of the project's repository, main checkout and the
   * project's own folder left out, each with what removing it would lose and
   * the thread standing in it. Owner only: it names paths.
   */
  'worktrees.list': { params: { projectId: ProjectId }; result: WorktreeEntry[] };
  /**
   * The automatic cleanup's rules run once over every project's worktrees and
   * the scratch folders (`storageCleanup`), with no per-pass budget: what each
   * would do and why. Nothing is touched unless `apply`; then each item says
   * whether it went. Owner only: it names paths and deletes folders.
   */
  'storage.cleanup': { params: { apply?: boolean }; result: StorageCleanupReport };
  /** Owner only. Files retained after a checkout was removed, across all projects. */
  'worktrees.recoveries': { params: Record<string, never>; result: WorktreeRecovery[] };
  /**
   * `git worktree remove`, then `git branch -d` on its branch (`-D` with
   * `force`), then `git worktree prune --expire 1.hour.ago`. Refused by name
   * for a path git does not list for this project, the main checkout, and a
   * worktree a thread that is not archived stands in; refused without `force`
   * when it is dirty or unmerged. A missing directory only loses its
   * registration. `branchDeleted` is false when git kept the branch (not
   * merged, checked out elsewhere) or there was none. Owner only.
   */
  'worktrees.remove': {
    params: { projectId: ProjectId; path: string; force?: boolean };
    result: { ok: true; branchDeleted: boolean };
  };
}
