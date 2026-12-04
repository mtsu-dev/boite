import { afterEach, expect, test, vi } from 'vitest';
import { DEFAULT_DELEGATION_CONFIG, RpcErrorCode, type ThreadSummary } from '@boite/contracts';
import { RpcFailure } from './client';
import { FakeClient } from './fake-client';

/* `threads.recoverFolder` on the fake, with the contract's rules, and the send a missing folder refuses. */

const clients: FakeClient[] = [];
afterEach(() => {
  for (const client of clients.splice(0)) client.close();
});

async function fake(): Promise<FakeClient> {
  const client = new FakeClient({ delayMs: 0, folderGoneDemo: true });
  clients.push(client);
  await client.connect();
  return client;
}

async function refusal(call: Promise<unknown>): Promise<RpcFailure> {
  const error = await call.then(() => null, (failure: unknown) => failure);
  expect(error).toBeInstanceOf(RpcFailure);
  return error as RpcFailure;
}

// The seeded thread whose worktree folder is gone, its branch with it (`fake-client/folder-recovery.ts`).
const GONE = 't-folder-gone';

test('a send to a thread whose folder is gone is refused with cwd-gone, and every client hears the row carry it', async () => {
  const client = await fake();
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo', title: 'Lost folder', cwd: 'C:\\src\\boite\\docs' });
  expect(thread.folderGone ?? null).toBeNull();
  client.loseFolder('C:\\src\\boite\\docs');
  const heard: ThreadSummary[] = [];
  client.on('thread.updated', (row) => { if (row.id === thread.id) heard.push(row); });

  const error = await refusal(client.call('turns.start', { threadId: thread.id, prompt: 'hello' }));
  expect(error.code).toBe(RpcErrorCode.Refused);
  expect(error.data).toMatchObject({ threadId: thread.id, cwd: 'C:\\src\\boite\\docs', reason: 'cwd-gone', field: 'cwd' });
  expect(heard.at(-1)?.folderGone).toMatchObject({ path: 'C:\\src\\boite\\docs', turnId: null, branch: null, worktree: true });
  expect((await client.call('threads.list', {})).find((row) => row.id === thread.id)?.folderGone?.path).toBe('C:\\src\\boite\\docs');
});

test('check keeps the row waiting while the folder is missing, and clears it and resumes the failed turn once it is back', async () => {
  const client = await fake();
  const before = await client.call('threads.get', { threadId: GONE });
  expect(before.folderGone).toMatchObject({ path: before.cwd, branch: 'boite/tidy-the-export-dialog', worktree: true });
  expect(before.recovery?.turnId).toBe(before.folderGone!.turnId);

  const still = await client.call('threads.recoverFolder', { threadId: GONE, action: 'check' });
  expect(still.folderGone?.path).toBe(before.cwd);

  client.restoreFolder(before.cwd);
  const back = await client.call('threads.recoverFolder', { threadId: GONE, action: 'check' });
  expect(back.folderGone ?? null).toBeNull();
  expect(back.cwd).toBe(before.cwd);
  // The turn the missing folder failed was the last one: it resumes.
  const after = await client.call('threads.get', { threadId: GONE });
  expect(after.turns.length).toBe(before.turns.length + 1);
});

test('folder: its own project puts it in the project folder without a branch, another project moves it there', async () => {
  const own = await fake();
  const home = await own.call('threads.recoverFolder', { threadId: GONE, action: 'folder', projectId: 'p-boite' });
  expect(home).toMatchObject({ projectId: 'p-boite', cwd: 'C:\\src\\boite', branch: null, folderGone: null, sessionId: null });
  expect(home.moveNote?.to.cwd).toBe('C:\\src\\boite');
  await own.call('turns.start', { threadId: GONE, prompt: 'carry on' });

  const other = await fake();
  const moved = await other.call('threads.recoverFolder', { threadId: GONE, action: 'folder', projectId: 'p-notes' });
  // The folder chosen, even for a thread that had a branch: not a new worktree of that project.
  const notes = (await other.call('projects.list', {})).find((project) => project.id === 'p-notes')!;
  expect(moved).toMatchObject({ projectId: 'p-notes', cwd: notes.path, branch: null, folderGone: null });
});

test('worktree: a new worktree of its project, the branch kept when it is still there', async () => {
  const client = await fake();
  const before = await client.call('threads.get', { threadId: GONE });
  const fresh = await client.call('threads.recoverFolder', { threadId: GONE, action: 'worktree' });
  expect(fresh.projectId).toBe('p-boite');
  expect(fresh.cwd).not.toBe(before.cwd);
  expect(fresh.cwd.startsWith('C:\\src\\boite')).toBe(true);
  expect(fresh.folderGone ?? null).toBeNull();
  expect(fresh.branch).toMatch(/^boite\//);
  await client.call('turns.start', { threadId: GONE, prompt: 'carry on' });

  const kept = await fake();
  const thread = await kept.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo', title: 'Kept branch', worktree: { branch: 'boite/kept-branch' } });
  // Its whole worktrees folder went, so no silent restore; then that folder came back, empty.
  const root = thread.cwd.slice(0, thread.cwd.lastIndexOf('\\'));
  kept.loseFolder(root);
  kept.loseFolder(thread.cwd);
  await refusal(kept.call('turns.start', { threadId: thread.id, prompt: 'hello' }));
  kept.restoreFolder(root);
  const again = await kept.call('threads.recoverFolder', { threadId: thread.id, action: 'worktree' });
  expect(again.branch).toBe('boite/kept-branch');
  expect(again.cwd).not.toBe(thread.cwd);
});

test('refusals name the field: a folder that is there, no project, a project folder that is gone', async () => {
  const client = await fake();
  expect((await refusal(client.call('threads.recoverFolder', { threadId: 't-trace', action: 'worktree' }))).data).toMatchObject({ field: 'threadId' });
  expect((await refusal(client.call('threads.recoverFolder', { threadId: GONE, action: 'folder' }))).data).toMatchObject({ field: 'projectId' });
  client.loseFolder('C:\\src\\notes');
  expect((await refusal(client.call('threads.recoverFolder', { threadId: GONE, action: 'folder', projectId: 'p-notes' }))).data).toMatchObject({ field: 'projectId' });
  client.loseFolder('C:\\src\\boite');
  expect((await client.call('threads.get', { threadId: GONE })).folderGone?.worktree).toBe(true);
  const worktree = await refusal(client.call('threads.recoverFolder', { threadId: GONE, action: 'worktree' }));
  expect(worktree.data).toMatchObject({ field: 'projectId' });
  // Checked again, the row says a worktree cannot be made now.
  expect((await client.call('threads.recoverFolder', { threadId: GONE, action: 'check' })).folderGone?.worktree).toBe(false);
});

test('the folder and worktree actions are refused while a sub-thread has a turn in flight, as the core refuses them', async () => {
  const client = await fake();
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo', title: 'Busy family', cwd: 'C:\\src\\boite\\docs' });
  await client.call('delegation.configure', { threadId: thread.id, config: {
    ...DEFAULT_DELEGATION_CONFIG, enabled: true,
    profiles: [{ id: 'echo', name: 'Echo', providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null }]
  } });
  const child = await client.call('delegation.spawn', { threadId: thread.id, profileId: 'echo', task: '[permission]', requestId: 'busy-child' });
  await vi.waitFor(async () => expect((await client.call('threads.get', { threadId: child.thread.id })).status).toBe('waiting'));
  client.loseFolder('C:\\src\\boite\\docs');

  for (const params of [{ action: 'worktree' as const }, { action: 'folder' as const, projectId: 'p-boite' }]) {
    const error = await refusal(client.call('threads.recoverFolder', { threadId: thread.id, ...params }));
    expect(error.data).toMatchObject({ threadId: thread.id, busyThreadId: child.thread.id, reason: 'turn-in-flight' });
  }
  // Looking again moves nothing: it stays open.
  expect((await client.call('threads.recoverFolder', { threadId: thread.id, action: 'check' })).folderGone?.path).toBe('C:\\src\\boite\\docs');
});

test('a folder put back clears the cleanup notice on the next send, as the core does', async () => {
  const client = await fake();
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo', title: 'Put back', cwd: 'C:\\src\\boite\\docs' });
  client.removeWorktree(thread.id, { branch: 'boite/put-back', branchDeleted: false, reason: 'clean', removedAt: 0 });
  client.restoreFolder('C:\\src\\boite\\docs');
  await client.call('turns.start', { threadId: thread.id, prompt: 'back' });
  expect((await client.call('threads.get', { threadId: thread.id })).worktreeRemoved ?? null).toBeNull();
});
