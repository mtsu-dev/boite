import { stat } from 'node:fs/promises';
import { join } from 'node:path';
import type { Project, ProjectId, RpcParams, ThreadFolderAction, ThreadSummary, TurnId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf, refused } from '../errors.ts';
import { worktreeRemovalKey } from '../worktree-cleanup-state.ts';
import { worktreeStart, type PlacedWorktree } from '../worktree.ts';
import { ensureThreadCwd, folderPresent, ThreadCwdGone } from './cwd.ts';
import { clearFolderGone, folderGoneKey, folderGoneOf } from './folder-gone-state.ts';
import { draftFolderName, makeDraftFolder } from './inputs.ts';
import { withLoad } from './records.ts';

const ACTIONS: readonly ThreadFolderAction[] = ['check', 'folder', 'worktree'];

/**
 * `threads.recoverFolder`: the ways out of a missing folder, each answering
 * the row. Everything a refusal can come from is checked before anything is
 * made on disk; a worktree made here is removed again when writing the row
 * fails.
 */
export async function recoverFolder(core: Core, params: RpcParams<'threads.recoverFolder'>): Promise<ThreadSummary> {
  const { threadId, action } = params;
  if (!ACTIONS.includes(action)) {
    throw refused(`threads.recoverFolder.action must be one of ${ACTIONS.join(', ')}`, { threadId, field: 'action', expected: ACTIONS.join(', ') });
  }
  const thread = core.threads.require(threadId);
  requireMovable(core, thread);
  return core.threads.machineMoves.duringFolderRecovery(threadId, async () => {
    if (action === 'check') return check(core, thread);
    if (await folderPresent(thread.cwd)) {
      throw refused(`the folder ${thread.cwd} of thread ${threadId} is there: there is nothing to recover`, { threadId, field: 'threadId', expected: 'a thread whose folder is gone' });
    }
    if (thread.agentSessionId || thread.projectId === null) {
      throw refused('a mochi\'s own thread keeps its folder: put that folder back and check again', { threadId, field: 'threadId', expected: 'a conversation thread' });
    }
    return action === 'folder' ? intoFolder(core, thread, params.projectId) : intoWorktree(core, thread);
  });
}

function requireMovable(core: Core, thread: ThreadSummary): void {
  const threadId = thread.id;
  core.threads.machineMoves.assertWritable(threadId);
  if (core.threads.machineMoves.state(threadId)?.status === 'waiting') {
    throw refused('Cancel the move to another machine before recovering this folder', { threadId });
  }
  if (thread.archived) throw refused('an archived thread runs nothing: restore it first', { threadId, field: 'threadId', expected: 'a thread that is not archived' });
  if (thread.parentThreadId) {
    throw refused('a sub-thread works where its parent does; recover the parent thread instead', { threadId, parentThreadId: thread.parentThreadId, field: 'threadId', expected: 'a thread that is not a sub-thread' });
  }
  if (core.threads.isBusy(threadId)) {
    throw refused('this thread has a turn running or queued; stop it first', { threadId, reason: 'turn-in-flight', field: 'threadId', expected: 'an idle thread' });
  }
}

/**
 * The folder looked at again, after the silent restore a turn tries. Back,
 * the turn it failed resumes when it is still the thread's last; gone, the
 * row keeps its `folderGone`.
 */
async function check(core: Core, thread: ThreadSummary): Promise<ThreadSummary> {
  const failed = folderGoneOf(core.journal, thread)?.turnId ?? null;
  try {
    await ensureThreadCwd(core, thread);
  } catch (error) {
    if (error instanceof ThreadCwdGone) return withLoad(core, core.threads.require(thread.id));
    throw error;
  }
  const back = core.threads.require(thread.id);
  if (failed !== null && core.threads.resumes.recoveryOf(back)?.turnId === failed) {
    // The folder is back either way; a resume refused (an account gone) leaves its Resume card.
    try { core.threads.resumes.resume({ threadId: thread.id, turnId: failed }); }
    catch (error) { core.log('warn', `thread ${thread.id}: its folder is back but the turn it failed did not resume: ${messageOf(error)}`, { threadId: thread.id }); }
  }
  return withLoad(core, core.threads.require(thread.id));
}

/** An existing project's folder: its own project's puts it back there, another's moves it there. */
async function intoFolder(core: Core, thread: ThreadSummary, projectId: ProjectId | undefined): Promise<ThreadSummary> {
  if (typeof projectId !== 'string' || projectId.length === 0) {
    throw refused('choosing another folder names the project to work in', { threadId: thread.id, field: 'projectId', expected: 'a project whose folder exists' });
  }
  const target = core.projects.require(projectId);
  await requireProjectFolder(thread, target);
  if (target.id !== thread.projectId) {
    const failed = folderGoneOf(core.journal, thread)?.turnId ?? null;
    // The project's folder was read meanwhile; the move rechecks after its own waits.
    stillWaiting(core, thread);
    const moved = await core.threads.moves.move(thread.id, target.id, true, 'now', 'user', true);
    recovered(core, thread, failed);
    return withLoad(core, core.threads.require(moved.id));
  }
  const cwd = target.kind === 'drafts' ? makeDraftFolder(target.path, draftFolderName(thread.title, new Date())) : target.path;
  return relocate(core, thread, target, cwd, null, false);
}

/** A new worktree of its project: its branch again, from here or the remote, else the remote's default as it is now. */
async function intoWorktree(core: Core, thread: ThreadSummary): Promise<ThreadSummary> {
  const project = core.projects.require(thread.projectId);
  await requireProjectFolder(thread, project);
  if (project.kind === 'drafts' || !(await stat(join(project.path, '.git')).then(() => true, () => false))) {
    throw refused(`${project.path} is not a git repository: a worktree needs one; choose another folder instead`, { threadId: thread.id, projectId: project.id, field: 'projectId', expected: 'a project in a git repository' });
  }
  const { placed, made } = await freshWorktree(core, thread, project).catch(error => {
    // Archiving stops the thread's Git processes. Recheck the row on interruption
    // just as relocate does after success, preserving Git errors for a current row.
    stillWaiting(core, thread);
    throw error;
  });
  try {
    return relocate(core, thread, project, placed.path, placed.branch, placed.namingPending ?? false, made ? worktreeStart(placed) : thread.worktreeStart);
  } catch (error) {
    // A branch made here goes with its checkout. One that existed stays, checked out in the
    // thread's own folder as the silent restore leaves it, archived or not.
    if (made) await core.worktrees.remove(thread.id, project, placed);
    else core.log('info', `kept ${placed.path}, the branch ${placed.branch} checked out again for thread ${thread.id}: ${messageOf(error)}`, { threadId: thread.id });
    throw error;
  }
}

/** The worktree, and whether its branch is new: a rollback deletes only a branch made here. */
async function freshWorktree(core: Core, thread: ThreadSummary, project: Project): Promise<{ placed: PlacedWorktree; made: boolean }> {
  const branch = thread.branch;
  if (branch === null) return { placed: await core.worktrees.add(thread.id, project), made: true };
  // In the folder it had, as the silent restore does: the caller found it gone.
  if (await core.worktrees.recover(thread.id, project, branch, thread.cwd)) return { placed: { branch, path: thread.cwd }, made: false };
  const placed = await core.worktrees.fromRemote(thread.id, project, branch, thread.cwd) ?? await core.worktrees.add(thread.id, project);
  return { placed, made: true };
}

async function requireProjectFolder(thread: ThreadSummary, project: Project): Promise<void> {
  if (await folderPresent(project.path)) return;
  throw refused(`the folder ${project.path} of project ${project.name} does not exist`, {
    threadId: thread.id, projectId: project.id, path: project.path, field: 'projectId', expected: 'a project whose folder exists',
  });
}

/**
 * The row in its new folder. The records that kept the thread waiting go
 * first, since a worktree made again in the same place keeps the same `cwd`
 * and every client must hear the row without them; they come back when the
 * row cannot be written.
 */
function relocate(core: Core, thread: ThreadSummary, project: Project, cwd: string, branch: string | null, namingPending: boolean, start?: ThreadSummary['worktreeStart']): ThreadSummary {
  stillWaiting(core, thread);
  const kept = [folderGoneKey(thread.id), worktreeRemovalKey(thread.id)].map(key => [key, core.journal.getSetting(key)] as const);
  const failed = folderGoneOf(core.journal, thread)?.turnId ?? null;
  clearRecords(core, thread);
  let moved: ThreadSummary;
  try {
    moved = core.threads.moves.relocate(thread.id, project, cwd, branch, namingPending, start);
  } catch (error) {
    for (const [key, value] of kept) if (value !== undefined) core.journal.setSetting(key, value);
    throw error;
  }
  if (failed !== null) core.threads.resumes.forgetDetail(thread.id, failed);
  return withLoad(core, core.threads.require(moved.id));
}

/**
 * Git and the disk took time: the thread may have been archived, removed,
 * moved or started a turn since it was checked. Throws, so nothing is written.
 */
function stillWaiting(core: Core, thread: ThreadSummary): void {
  const now = core.threads.require(thread.id);
  requireMovable(core, now);
  if (now.cwd !== thread.cwd || now.projectId !== thread.projectId) {
    throw refused(`thread ${thread.id} moved to ${now.cwd} while its folder was recovered`, { threadId: thread.id, cwd: now.cwd, field: 'threadId', expected: `a thread still in ${thread.cwd}` });
  }
}

/**
 * The thread works elsewhere: the cleanup's notice and the missing folder's
 * record go, and the turn the folder failed keeps its Resume without that reason.
 */
function recovered(core: Core, thread: ThreadSummary, failed: TurnId | null): void {
  clearRecords(core, thread);
  if (failed !== null) core.threads.resumes.forgetDetail(thread.id, failed);
}

function clearRecords(core: Core, thread: ThreadSummary): void {
  clearFolderGone(core.journal, thread.id);
  core.journal.deleteSetting(worktreeRemovalKey(thread.id));
}
