import type { ProjectId, ThreadId, Timestamp, TurnId } from './ids';
import type { ThreadSummary } from './threads';

/**
 * The folder a live thread works in is gone and Boite could not bring it back
 * by itself: a turn failed on it, or a send was refused by it. The core runs
 * nothing there until one of `threads.recoverFolder`'s actions puts the thread
 * in an existing folder; clients show the choices in the composer's place.
 * Null once `cwd` names an existing folder again.
 */
export interface ThreadFolderGone {
  /** The missing folder: the thread's `cwd`. */
  path: string;
  /** When a turn or a send found it gone. */
  at: Timestamp;
  /** The turn that failed on it; null when a send was refused before any turn. */
  turnId: TurnId | null;
  /** The branch the thread was on, which a fresh worktree checks out again when it still exists here or on the remote. */
  branch: string | null;
  /** The thread's project folder exists and is a git repository, so `worktree` can run. */
  worktree: boolean;
}

/**
 * The ways out of a missing folder (`threads.recoverFolder`): look again,
 * work in another existing folder, or work in a new worktree of the project.
 */
export type ThreadFolderAction = 'check' | 'folder' | 'worktree';

export interface ThreadFolderRpcMethods {
  /**
   * Get a live thread whose folder is gone (`folderGone`) working again,
   * keeping its history. Each action answers the row, which every client also
   * hears with `thread.updated`:
   * - `check`: looks at the folder again, first trying the same silent restore
   *   a turn tries (its worktree's branch checked out again). Found, the thread
   *   runs again and the turn the missing folder failed, when it is still the
   *   last one, resumes. Still missing, the row keeps `folderGone`.
   * - `folder`: works in the folder of project `projectId`, an existing one.
   *   Its own project puts it in the project's folder; another project moves it
   *   there as `threads.move` does.
   * - `worktree`: works in a new worktree of its project, made from the
   *   project's default branch as the remote has it now. The thread's branch
   *   is checked out instead when it still exists locally or on the remote.
   * After `folder` and `worktree`, the agent starts afresh in the new folder
   * unless its session follows folders, and the next message tells it where it
   * is (`moveNote`). Refused, naming the field, for an unknown or archived
   * thread, a sub-thread, a thread whose folder is there (`folder`,
   * `worktree`), a turn in flight, a missing `projectId` or target folder, and
   * a project that is no git repository (`worktree`).
   */
  'threads.recoverFolder': { params: { threadId: ThreadId; action: ThreadFolderAction; projectId?: ProjectId }; result: ThreadSummary };
}
