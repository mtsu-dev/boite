import type { ProjectId, ThreadId } from './ids';
import type { ThreadLink } from './agent-door';
import type { ThreadSummary } from './threads';

export interface ThreadMoveMachine {
  coreId: string;
  machine: string;
  projectId: ProjectId;
  project: string;
}

export type ThreadMachineMove =
  | { status: 'proposed'; reason: string }
  | { status: 'waiting' | 'moving'; target: ThreadMoveMachine }
  | { status: 'confirming' | 'failed'; target: ThreadMoveMachine; reason: string }
  | { status: 'moved'; target: ThreadMoveMachine; thread: ThreadLink };

export function machineMoveLocks(move: ThreadMachineMove | null | undefined): boolean {
  return move?.status === 'moving' || move?.status === 'confirming' || move?.status === 'moved';
}

export interface ThreadMoveRpcMethods {
  /**
   * Move a thread to another project of the same core. Its folder becomes the
   * target's: the project folder, a new git worktree of the target when the
   * thread had a worktree of its own and the target is a repository, or a new
   * draft folder when the target is the drafts project. The old folder or
   * worktree stays on disk untouched. The agent never works in the old folder
   * again: its warm process is dropped, and the next user message tells it the
   * thread moved (`MoveNotice` on that message's text part). Sub-threads follow
   * their parent. A target project put away comes back. Refused for an unknown
   * thread or project, the same project, an archived thread, a sub-thread, a
   * persistent agent session, a missing target folder, a turn running or
   * queued on one of its sub-threads (`reason: 'turn-in-flight'`), and
   * background work without `stopBackground` (true stops it, false leaves it
   * running in the old folder until the agent's next turn). Every client gets
   * `thread.updated` with the new `projectId`, `cwd` and `branch`.
   *
   * A thread whose own turn runs, waits or is queued is not refused: the move
   * is recorded as `pendingMove` on the answered row and happens when that
   * turn ends, however it ends, through the same path as the agent's own move.
   * A second move replaces a pending one; archiving the thread drops it. The
   * pending move lives in memory and a core restart forgets it.
   */
  'threads.move': { params: { threadId: ThreadId; projectId: ProjectId; stopBackground?: boolean }; result: ThreadSummary };
  /**
   * Drop the move waiting for the thread's turn to end (`pendingMove`), the
   * user's or the agent's. Answers the row without it; a thread with no
   * pending move is refused naming `threadId`.
   */
  'threads.moveCancel': { params: { threadId: ThreadId }; result: ThreadSummary };
  'threads.moveMachines': { params: { threadId: ThreadId }; result: ThreadMoveMachine[] };
  'threads.moveToMachine': { params: { threadId: ThreadId; coreId: string; projectId: ProjectId }; result: ThreadSummary };
  'threads.moveMachineCancel': { params: { threadId: ThreadId }; result: ThreadSummary };
}
