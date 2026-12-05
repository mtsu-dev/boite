/**
 * `threads.recoverFolder`, the ways out of a live thread whose folder is gone
 * (`ThreadSummary.folderGone`), as the contract describes the core's: look
 * again, work in an existing project's folder, or in a fresh worktree.
 */
import { threadActive, type MoveEnd, type MoveNotice, type Project, type Thread, type ThreadSummary } from '@boite/contracts';
import { missingFolder, pathKey } from './checks';
import { folderGone } from './project-archive';
import { resumeTurn } from './recovery';
import { fakeWorktree, refusal, T0, toSummary } from './shared';
import { familyOf, fakeMoveNote, moveNow, startAfresh } from './thread-move';
import { assertFakeMachineWritable } from './thread-machine-move';
import { fakeCwdPresent, fakeFolderGone, markFolderGone, registerFakeWorktree } from './worktrees';
import type { FakeContext, FakeMethods } from './context';

/** The refusals every action shares, by field. */
function recoverable(ctx: FakeContext, thread: Thread): void {
  const threadId = thread.id;
  assertFakeMachineWritable(thread);
  if (thread.machineMove?.status === 'waiting') {
    throw refusal('Cancel the move to another machine before recovering this folder', { threadId });
  }
  if (thread.archived) throw refusal('cannot recover the folder of an archived thread', { threadId, field: 'threadId', expected: 'a thread that is not archived' });
  if (thread.parentThreadId) throw refusal('a sub-thread works where its parent does; recover the parent thread instead', { threadId, parentThreadId: thread.parentThreadId, field: 'threadId', expected: 'a thread that is not a sub-thread' });
  if (threadActive(thread.status) || ctx.inFlight.has(threadId)) {
    throw refusal('this thread has a turn running or queued; stop it first', { threadId, reason: 'turn-in-flight', status: thread.status, expected: 'an idle thread' });
  }
}

/** `folder` and `worktree` move the whole family, as the core's `ThreadMove`: a sub-thread with a turn in flight works in the same folder. */
function idleFamily(ctx: FakeContext, thread: Thread): void {
  const threadId = thread.id;
  const busy = familyOf(ctx, thread).find((one) => threadActive(one.status) || ctx.inFlight.has(one.id));
  if (busy) {
    throw refusal(`sub-thread ${busy.id} has a turn running or queued; stop it first`,
      { threadId, busyThreadId: busy.id, reason: 'turn-in-flight', status: busy.status, expected: 'an idle thread' });
  }
}

/** `folder` and `worktree` want a folder that is gone: one that is there needs neither. */
function gone(ctx: FakeContext, thread: Thread): void {
  if (fakeFolderGone(ctx, thread.cwd)) return;
  throw refusal(`the folder ${thread.cwd} of this thread is there`, { threadId: thread.id, cwd: thread.cwd, field: 'threadId', expected: 'a thread whose folder is gone' });
}

/** The thread and its sub-threads in `cwd` of their own project, the agent told on its next message (`moveNote`). */
function relocate(ctx: FakeContext, thread: Thread, project: Project, cwd: string, branch: string | null, namingPending = false): ThreadSummary {
  const to: MoveEnd = { projectId: project.id, name: project.name, cwd };
  let answer = toSummary(thread);
  for (const one of familyOf(ctx, thread)) {
    startAfresh(ctx, one);
    const from: MoveEnd = one.moveNote?.from ?? { projectId: project.id, name: project.name, cwd: one.cwd };
    one.moveNote = from.cwd === cwd ? null : { from, to, note: fakeMoveNote(from, to, branch), at: ctx.now() } satisfies MoveNotice;
    Object.assign(one, { cwd, branch, branchNamingPending: namingPending, folderGone: null, worktreeRemoved: null });
    const summary = ctx.touch(one);
    if (one.id === thread.id) answer = summary;
  }
  return structuredClone(answer);
}

function check(ctx: FakeContext, thread: Thread): ThreadSummary {
  const failed = thread.folderGone?.turnId ?? null;
  if (!fakeCwdPresent(ctx, thread)) {
    markFolderGone(ctx, thread);
    return structuredClone(toSummary(thread));
  }
  thread.folderGone = null;
  thread.worktreeRemoved = null;
  ctx.touch(thread);
  // The turn the missing folder failed resumes when it is still the last one.
  const last = thread.turns.findLast((turn) => turn.execution?.operation !== 'keepalive')?.id;
  if (failed !== null && thread.recovery?.turnId === failed && last === failed) {
    try { resumeTurn(ctx, { threadId: thread.id, turnId: failed }); } catch { /* the interrupted card stays */ }
  }
  return structuredClone(toSummary(thread));
}

function intoProject(ctx: FakeContext, thread: Thread, projectId: string | undefined): ThreadSummary {
  if (typeof projectId !== 'string' || projectId.length === 0) throw refusal('folder needs the project to work in', { threadId: thread.id, field: 'projectId', expected: 'the id of a project whose folder exists' });
  const target = ctx.projects.find((p) => p.id === projectId);
  if (!target) throw ctx.notFound('project', projectId);
  if (fakeFolderGone(ctx, target.path) || missingFolder(target.path)) throw folderGone(target.path, { threadId: thread.id, field: 'projectId', projectId, project: target.name });
  if (target.id !== thread.projectId) {
    moveNow(ctx, thread.id, target.id);
    for (const one of familyOf(ctx, thread)) {
      Object.assign(one, { folderGone: null, worktreeRemoved: null });
      ctx.touch(one);
    }
    return structuredClone(toSummary(thread));
  }
  return relocate(ctx, thread, target, target.path, null);
}

function intoWorktree(ctx: FakeContext, thread: Thread): ThreadSummary {
  const project = ctx.projects.find((p) => p.id === thread.projectId);
  if (!project) throw ctx.notFound('project', thread.projectId ?? '');
  if (fakeFolderGone(ctx, project.path)) throw folderGone(project.path, { threadId: thread.id, field: 'projectId', projectId: project.id, project: project.name });
  if (project.kind === 'drafts' || project.repository === false) {
    throw refusal(`${project.path} is not a git repository: it has no worktrees`, { threadId: thread.id, projectId: project.id, path: project.path, field: 'projectId', expected: 'a project that is a git repository' });
  }
  // The thread's branch is checked out again while it still exists; otherwise one from the default branch.
  const kept = thread.branch !== null && !ctx.deletedBranches.has(pathKey(thread.cwd)) && thread.worktreeRemoved?.branchDeleted !== true;
  const placed = fakeWorktree(project.path, thread.title, kept ? thread.branch! : undefined, ctx.settings.worktreeStorage, project.id);
  const taken = (path: string) => pathKey(path) === pathKey(thread.cwd) || ctx.worktrees.some((entry) => pathKey(entry.path) === pathKey(path));
  const path = taken(placed.path) ? `${placed.path}-${++ctx.seq}` : placed.path;
  ctx.goneFolders.delete(pathKey(path));
  registerFakeWorktree(ctx, project.id, { path, branch: placed.branch });
  return relocate(ctx, thread, project, path, placed.branch, placed.namingPending);
}

export function folderRecoveryMethods(ctx: FakeContext) {
  return {
    'threads.recoverFolder': async (params) => {
      const thread = ctx.thread(params.threadId);
      recoverable(ctx, thread);
      if (params.action === 'check') return check(ctx, thread);
      if (params.action === 'folder') {
        gone(ctx, thread);
        idleFamily(ctx, thread);
        return intoProject(ctx, thread, params.projectId);
      }
      if (params.action === 'worktree') {
        gone(ctx, thread);
        idleFamily(ctx, thread);
        return intoWorktree(ctx, thread);
      }
      throw refusal('action must be check, folder or worktree', { threadId: thread.id, field: 'action', expected: 'check, folder or worktree' });
    },
  } satisfies Partial<FakeMethods>;
}

/**
 * `?fake=1&folderGone=1`: "Tidy the export dialog", a thread of boite whose
 * worktree folder went with its branch while it worked. Its last turn failed
 * on it, the core left the generic interrupted card, and the row waits for a
 * way out. The latest thread, so `&open=recent` opens it.
 */
export function seedFolderGoneDemo(ctx: FakeContext): void {
  const at = Date.now() - 20 * 60_000;
  const cwd = 'C:\\src\\boite\\.boite\\worktrees\\tidy-the-export-dialog';
  const branch = 'boite/tidy-the-export-dialog';
  const turnId = 'turn-folder-gone-1';
  const threadId = 't-folder-gone';
  const prompt = 'Tidy the spacing of the export dialog and keep its buttons on one row.';
  const thread: Thread = {
    id: threadId, projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null,
    permissionMode: 'default', archived: false, pinned: false, title: 'Tidy the export dialog', titleSource: 'prompt',
    cwd, branch, status: 'idle', unread: false, sessionId: 'sess-folder-gone', load: null, context: null,
    createdAt: Math.max(T0, at - 60_000), updatedAt: at, messagesBefore: null, commands: [],
    turns: [{ id: turnId, threadId, status: 'error', queuedAt: at, startedAt: at, finishedAt: at + 4_000, usage: null, error: 'the working directory is unavailable' }],
    messages: [
      { id: 'm-folder-gone-1', threadId, turnId, role: 'user', state: 'complete', createdAt: at, parts: [{ type: 'text', text: prompt }] },
      { id: 'm-folder-gone-2', threadId, turnId, role: 'assistant', state: 'complete', createdAt: at + 2_000, parts: [{ type: 'text', text: 'I will start with the dialog\'s footer, where the two buttons wrap.' }] },
    ],
    recovery: { kind: 'interrupted', turnId, detail: 'the working directory is unavailable' },
  };
  ctx.threads.set(threadId, thread);
  ctx.goneFolders.add(pathKey(cwd));
  ctx.deletedBranches.add(pathKey(cwd));
  markFolderGone(ctx, thread, turnId);
  // `touch` stamps the fake clock's time; the failure stays the latest thing, so `&open=recent` lands here.
  thread.updatedAt = at + 4_000;
  thread.folderGone!.at = at + 4_000;
}
