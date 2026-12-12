import { existsSync } from 'node:fs';
import { stat } from 'node:fs/promises';
import { join } from 'node:path';
import { RpcErrorCode, type Project, type ThreadCwdGoneData, type ThreadId, type ThreadSummary, type TurnId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf, RpcFailure } from '../errors.ts';
import { worktreeRemovalKey, worktreeRemovalOf } from '../worktree-cleanup-state.ts';
import { clearFolderGone, recordFolderGone } from './folder-gone-state.ts';
import { withLoad } from './records.ts';

/**
 * A thread whose folder is gone: its worktree was removed under it, or the
 * folder moved. `turns.start` refuses it; a turn Boite starts by itself (a
 * subagent's result, a resume, a PR wake) fails with it instead of the cause
 * the agent gives, which misleads (Claude Code blames its native binary).
 */
export class ThreadCwdGone extends RpcFailure {
  constructor(threadId: ThreadId, cwd: string) {
    const data: ThreadCwdGoneData = { threadId, cwd, reason: 'cwd-gone', field: 'cwd', expected: 'an existing folder' };
    super(RpcErrorCode.Refused, `the folder ${cwd} this thread works in does not exist any more: its worktree was removed or the folder moved`, data);
  }
}

/** Whether `cwd` is a folder. Async, so a share whose host is gone stalls this call only. */
export function folderPresent(cwd: string): Promise<boolean> {
  return stat(cwd).then((found) => found.isDirectory(), () => false);
}

/** Throws `ThreadCwdGone` unless `cwd` is a folder. */
export async function requireThreadCwd(threadId: ThreadId, cwd: string): Promise<void> {
  if (!(await folderPresent(cwd))) throw new ThreadCwdGone(threadId, cwd);
}

/**
 * Verify the execution folder before a user turn, restoring a worktree whose
 * branch survived. Still gone, the thread waits for a recovery
 * (`folderGone`) and the send is refused; found, a stale wait ends.
 */
export async function ensureThreadCwd(core: Core, thread: ThreadSummary): Promise<void> {
  if (await folderPresent(thread.cwd)) {
    folderBack(core, thread.id);
    return;
  }
  try {
    await restoreThreadCwd(core, thread);
    await requireThreadCwd(thread.id, thread.cwd);
  } catch (error) {
    if (error instanceof ThreadCwdGone && !reopensItself(core, thread)) await markFolderGone(core, thread.id, null);
    throw error;
  }
  folderBack(core, thread.id);
}

/** A subagent's own checkout its cleanup removed: the runner makes it again before the turn, so nothing waits for a recovery. */
function reopensItself(core: Core, thread: ThreadSummary): boolean {
  const worktree = core.delegation?.worktrees.get(thread.id);
  return worktree?.path === thread.cwd && worktree.state === 'removed';
}

/**
 * The thread waits for a recovery of its folder, which every client shows in
 * place of its composer. `turnId` names the turn the folder failed, which a
 * recovery that finds the folder back resumes.
 */
export async function markFolderGone(core: Core, threadId: ThreadId, turnId: TurnId | null): Promise<void> {
  const thread = core.journal.getThread(threadId);
  if (thread === null || thread.archived || core.journal.isClosed()) return;
  const project = thread.projectId === null ? null : core.journal.getProject(thread.projectId);
  const worktree = project !== null && project.kind !== 'drafts' && await folderPresent(project.path)
    && await stat(join(project.path, '.git')).then(() => true, () => false);
  // A recovery may have moved the thread while the disk was read.
  const now = core.journal.getThread(threadId);
  if (now === null || now.cwd !== thread.cwd || now.archived || core.journal.isClosed()) return;
  recordFolderGone(core.journal, now, worktree, turnId);
  core.bus.emit('thread.updated', withLoad(core, now));
}

/**
 * A folder found again ends the thread's wait for a recovery, and the
 * cleanup's notice that it removed this folder: someone put it back.
 */
export function folderBack(core: Core, threadId: ThreadId): void {
  const thread = core.journal.getThread(threadId);
  const removal = thread !== null && worktreeRemovalOf(core.journal, thread) !== null;
  if (removal) core.journal.deleteSetting(worktreeRemovalKey(threadId));
  if (!clearFolderGone(core.journal, threadId) && !removal) return;
  if (thread !== null) core.bus.emit('thread.updated', withLoad(core, thread));
}

/**
 * A thread in a worktree of its own whose folder went while its branch stayed
 * (`git worktree remove` from a script, a deleted folder): the branch is
 * checked out there again before the turn, as a subagent's is, with every
 * commit it had. Uncommitted work that went with the folder is not back. A
 * thread in its project folder, an archived one, a deleted branch or a
 * worktree the core's own cleanup removed (`worktreeRemoved`, whose notice
 * replaces the composer) is left as is, and a checkout git refuses is logged:
 * the turn then fails by folder.
 * Null, at once, when there is nothing to do, as `ChildWorktrees.enter`: a
 * turn starts its agent in the same tick as before. A folder still gone after
 * recovery is refused before even a warm agent can answer from it.
 */
export function restoreThreadCwd(core: Core, thread: ThreadSummary): Promise<void> | null {
  const { branch, projectId } = thread;
  if (thread.archived || existsSync(thread.cwd)) return null;
  if (branch === null || projectId === null || worktreeRemovalOf(core.journal, thread) !== null) return requireThreadCwd(thread.id, thread.cwd);
  const project = core.journal.getProject(projectId);
  return project
    ? recover(core, thread, project, branch).then(() => requireThreadCwd(thread.id, thread.cwd))
    : requireThreadCwd(thread.id, thread.cwd);
}

async function recover(core: Core, thread: ThreadSummary, project: Project, branch: string): Promise<void> {
  const context = { source: 'threads', threadId: thread.id, data: { cwd: thread.cwd, branch } };
  try {
    if (!(await core.worktrees.recover(thread.id, project, branch, thread.cwd))) return;
  } catch (error) {
    core.log('warn', `could not check ${branch} out again in ${thread.cwd}, the folder of its thread: ${messageOf(error)}`, context);
    return;
  }
  core.log('info', `checked ${branch} out again in ${thread.cwd}: the folder of its thread was gone`, { ...context, event: 'worktrees.restored' });
}
