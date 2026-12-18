import { existsSync, mkdirSync, realpathSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, beforeEach, expect, test } from 'bun:test';
import { DEFAULT_DELEGATION_CONFIG, type ThreadSummary } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import type { CoreClient } from '../src/client.ts';
import { echoDriver } from '../src/drivers/echo.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext } from '../src/drivers/types.ts';
import { worktreeRemovalKey } from '../src/worktree-cleanup-state.ts';
import { removeDir, startTestCore, waitFor, type TestCore } from './harness.ts';
import { rejection } from './settle.ts';

let harness: TestCore;
let client: CoreClient;
/** The folder and prompt of every turn an agent was started for. */
let asked: { cwd: string; prompt: string }[];
let restoreDriver: () => void;

beforeEach(async () => {
  asked = [];
  restoreDriver = setDriver('echo', {
    ...echoDriver,
    startTurn(ctx: TurnContext) {
      asked.push({ cwd: ctx.thread.cwd, prompt: ctx.prompt });
      return echoDriver.startTurn(ctx);
    },
  });
  harness = await startTestCore();
  client = await harness.connect();
});

afterEach(async () => {
  restoreDriver();
  await harness.stop();
});

const GIT_ENV = {
  ...process.env,
  GIT_AUTHOR_NAME: 'boite test', GIT_AUTHOR_EMAIL: 'test@boite.invalid',
  GIT_COMMITTER_NAME: 'boite test', GIT_COMMITTER_EMAIL: 'test@boite.invalid',
};

function git(cwd: string, ...args: string[]): string {
  const run = Bun.spawnSync({ cmd: ['git', ...args], cwd, env: GIT_ENV, stdout: 'pipe', stderr: 'pipe', windowsHide: true });
  if (!run.success) throw new Error(`git ${args.join(' ')} failed: ${run.stderr.toString()}`);
  return run.stdout.toString().trim();
}

async function folderProject(name: string, repository = false): Promise<{ id: string; path: string }> {
  const path = join(harness.dataDir, name);
  mkdirSync(path, { recursive: true });
  if (repository) {
    git(path, 'init', '-q', '-b', 'main');
    git(path, 'commit', '-q', '--allow-empty', '-m', 'init');
  }
  return client.call('projects.add', { path, name });
}

/** A repository whose `origin` is another repository, with `main` as the remote's default. */
async function clonedProject(): Promise<{ id: string; path: string; remote: string }> {
  const remote = join(harness.dataDir, 'upstream');
  mkdirSync(remote);
  git(remote, 'init', '-q', '-b', 'main');
  git(remote, 'commit', '-q', '--allow-empty', '-m', 'init');
  const path = join(harness.dataDir, 'clone');
  git(harness.dataDir, 'clone', '-q', remote, path);
  const project = await client.call('projects.add', { path, name: 'clone' });
  return { ...project, remote };
}

async function echoAccount(): Promise<string> {
  const account = (await client.call('accounts.list', {})).find(entry => entry.providerId === 'echo');
  if (account === undefined) throw new Error('no echo account');
  return account.id;
}

async function thread(projectId: string, worktree?: { branch?: string }): Promise<ThreadSummary> {
  return client.call('threads.create', { projectId, providerId: 'echo', accountId: await echoAccount(), title: 'long-lived', ...(worktree ? { worktree } : {}) });
}

function row(threadId: string): ThreadSummary {
  return harness.core.threads.list({ includeArchived: true }).find(entry => entry.id === threadId)!;
}

async function settled(turnId: string): Promise<void> {
  await waitFor(() => ['done', 'error', 'stopped'].includes(harness.core.journal.getTurn(turnId)?.status ?? ''));
}

/** A worktree thread whose folder and branch are both gone. */
async function lostWorktree(projectId: string, projectPath: string): Promise<ThreadSummary> {
  const lost = await thread(projectId, { branch: 'boite/lost-work' });
  git(projectPath, 'worktree', 'remove', lost.cwd);
  git(projectPath, 'branch', '-D', lost.branch!);
  return lost;
}

test('a send to a thread whose project folder is gone is refused with a typed error and marks the thread, without starting a turn', async () => {
  const project = await folderProject('moved-away');
  const gone = await thread(project.id);
  await removeDir(project.path);
  const updates: ThreadSummary[] = [];
  client.on('thread.updated', summary => { if (summary.id === gone.id) updates.push(summary); });

  for (const prompt of ['hello?', 'hello again?']) {
    const refusal = await rejection(client.call('turns.start', { threadId: gone.id, prompt }));
    expect(refusal.reason).toMatchObject({ rpc: { data: { reason: 'cwd-gone', field: 'cwd', cwd: gone.cwd, threadId: gone.id } } });
  }
  expect(harness.core.journal.listTurns(gone.id)).toHaveLength(0);
  expect(asked).toHaveLength(0);
  expect(row(gone.id).folderGone).toMatchObject({ path: gone.cwd, turnId: null, branch: null, worktree: false });
  await waitFor(() => updates.some(summary => summary.folderGone?.path === gone.cwd));
});

test('a turn Boite starts in a gone folder fails once with the folder named, and nothing retries it', async () => {
  const project = await folderProject('repo', true);
  const lost = await lostWorktree(project.id, project.path);
  const delivered = harness.core.threads.startTurn(lost.id as never, 'your subagent is done', { kind: 'delegation' });
  await settled(delivered.id);
  await Bun.sleep(150);

  expect(harness.core.journal.getTurn(delivered.id)).toMatchObject({ status: 'error', error: expect.stringContaining(lost.cwd) });
  expect(harness.core.journal.listTurns(lost.id)).toHaveLength(1);
  expect(asked).toHaveLength(0);
  const summary = await client.call('threads.get', { threadId: lost.id });
  expect(summary.retry).toBeNull();
  expect(summary.folderGone).toMatchObject({ path: lost.cwd, turnId: delivered.id, branch: 'boite/lost-work', worktree: true });

  // In a fresh worktree, the failed turn can still be resumed; the missing folder no longer explains it.
  const fresh = await client.call('threads.recoverFolder', { threadId: lost.id, action: 'worktree' });
  expect(fresh.recovery).toMatchObject({ kind: 'interrupted', turnId: delivered.id });
  expect(fresh.recovery?.detail).toBeUndefined();
});

test('check again keeps the thread waiting while the folder is missing, then clears it and resumes the failed turn once it is back', async () => {
  const project = await folderProject('repo', true);
  const lost = await lostWorktree(project.id, project.path);
  const delivered = harness.core.threads.startTurn(lost.id as never, 'your subagent is done', { kind: 'delegation' });
  await settled(delivered.id);

  const still = await client.call('threads.recoverFolder', { threadId: lost.id, action: 'check' });
  expect(still.folderGone?.path).toBe(lost.cwd);
  expect(asked).toHaveLength(0);

  mkdirSync(lost.cwd, { recursive: true });
  const back = await client.call('threads.recoverFolder', { threadId: lost.id, action: 'check' });
  expect(back.folderGone ?? null).toBeNull();
  await waitFor(() => asked.length === 1);
  expect(asked[0]!.cwd).toBe(lost.cwd);
  expect(asked[0]!.prompt).toContain('your subagent is done');
});

test('choose another folder puts the thread in its own project folder, or moves it to another project, keeping its history', async () => {
  const project = await folderProject('repo', true);
  const other = await folderProject('elsewhere', true);
  const lost = await lostWorktree(project.id, project.path);
  await rejection(client.call('turns.start', { threadId: lost.id, prompt: 'first try' }));

  const home = await client.call('threads.recoverFolder', { threadId: lost.id, action: 'folder', projectId: project.id });
  expect(home).toMatchObject({ projectId: project.id, cwd: project.path, branch: null });
  expect(home.folderGone ?? null).toBeNull();
  expect(home.moveNote?.to.cwd).toBe(project.path);
  const sent = await client.call('turns.start', { threadId: lost.id, prompt: 'go on here' });
  await settled(sent.id);
  expect(harness.core.journal.getTurn(sent.id)?.status).toBe('done');
  expect(asked.at(-1)?.cwd).toBe(project.path);

  const second = await lostWorktree(project.id, project.path);
  await rejection(client.call('turns.start', { threadId: second.id, prompt: 'first try' }));
  const moved = await client.call('threads.recoverFolder', { threadId: second.id, action: 'folder', projectId: other.id });
  // The folder chosen, not a new worktree of the other repository.
  expect(moved).toMatchObject({ projectId: other.id, cwd: other.path, branch: null });
  expect(moved.folderGone ?? null).toBeNull();
  expect(git(other.path, 'worktree', 'list').split('\n')).toHaveLength(1);
});

test('a fresh worktree starts from the remote default branch as it is now when the branch went everywhere', async () => {
  const project = await clonedProject();
  const lost = await lostWorktree(project.id, project.path);
  git(project.remote, 'commit', '-q', '--allow-empty', '-m', 'merged meanwhile');
  const tip = git(project.remote, 'rev-parse', 'HEAD');
  await rejection(client.call('turns.start', { threadId: lost.id, prompt: 'first try' }));

  const fresh = await client.call('threads.recoverFolder', { threadId: lost.id, action: 'worktree' });
  expect(fresh.folderGone ?? null).toBeNull();
  expect(fresh.cwd).not.toBe(lost.cwd);
  expect(fresh.branch).not.toBeNull();
  expect(existsSync(fresh.cwd)).toBe(true);
  expect(git(fresh.cwd, 'rev-parse', 'HEAD')).toBe(tip);
  expect(git(fresh.cwd, 'rev-parse', '--abbrev-ref', 'HEAD')).toBe(fresh.branch!);
});

test('a fresh worktree checks out the thread branch again from the remote when only the remote kept it', async () => {
  const project = await clonedProject();
  const pushed = await thread(project.id, { branch: 'boite/pushed-work' });
  git(pushed.cwd, 'commit', '-q', '--allow-empty', '-m', 'work pushed before the folder went');
  // Published as a push would, without one: the remote fetches it.
  git(project.remote, 'fetch', '-q', pushed.cwd, `${pushed.branch!}:${pushed.branch!}`);
  const tip = git(pushed.cwd, 'rev-parse', 'HEAD');
  git(project.path, 'worktree', 'remove', pushed.cwd);
  git(project.path, 'branch', '-D', pushed.branch!);
  await rejection(client.call('turns.start', { threadId: pushed.id, prompt: 'first try' }));

  const fresh = await client.call('threads.recoverFolder', { threadId: pushed.id, action: 'worktree' });
  expect(fresh.branch).toBe(pushed.branch);
  expect(git(fresh.cwd, 'rev-parse', 'HEAD')).toBe(tip);
  expect(git(fresh.cwd, 'rev-parse', '--abbrev-ref', '@{upstream}')).toBe(`origin/${pushed.branch}`);
});

test('a fresh worktree gets back the local branch of a worktree the cleanup removed', async () => {
  const project = await folderProject('repo', true);
  const kept = await thread(project.id, { branch: 'boite/kept-branch' });
  git(kept.cwd, 'commit', '-q', '--allow-empty', '-m', 'kept work');
  const tip = git(kept.cwd, 'rev-parse', 'HEAD');
  git(project.path, 'worktree', 'remove', kept.cwd);
  harness.core.journal.setSetting(worktreeRemovalKey(kept.id), { path: kept.cwd, branch: kept.branch, branchDeleted: false, reason: 'clean', removedAt: Date.now() });
  // The cleanup's record keeps the silent restore away: the send is refused and the thread waits.
  await rejection(client.call('turns.start', { threadId: kept.id, prompt: 'hello?' }));
  expect(row(kept.id).folderGone?.path).toBe(kept.cwd);

  const fresh = await client.call('threads.recoverFolder', { threadId: kept.id, action: 'worktree' });
  expect(fresh.branch).toBe(kept.branch);
  expect(git(fresh.cwd, 'rev-parse', 'HEAD')).toBe(tip);
  expect(fresh.worktreeRemoved ?? null).toBeNull();
  const sent = await client.call('turns.start', { threadId: kept.id, prompt: 'back to work' });
  await settled(sent.id);
  expect(realpathSync(asked.at(-1)!.cwd)).toBe(realpathSync(fresh.cwd));
});

test('recovery is refused by field when there is nothing to recover or no way to do it', async () => {
  const project = await folderProject('plain');
  const present = await thread(project.id);
  expect((await rejection(client.call('threads.recoverFolder', { threadId: present.id, action: 'worktree' }))).reason)
    .toMatchObject({ rpc: { data: { field: 'threadId' } } });
  expect((await client.call('threads.recoverFolder', { threadId: present.id, action: 'check' })).folderGone ?? null).toBeNull();

  await removeDir(project.path);
  await rejection(client.call('turns.start', { threadId: present.id, prompt: 'hello?' }));
  expect((await rejection(client.call('threads.recoverFolder', { threadId: present.id, action: 'worktree' }))).reason)
    .toMatchObject({ rpc: { data: { field: 'projectId' } } });
  expect((await rejection(client.call('threads.recoverFolder', { threadId: present.id, action: 'folder' }))).reason)
    .toMatchObject({ rpc: { data: { field: 'projectId' } } });
  expect((await rejection(client.call('threads.recoverFolder', { threadId: present.id, action: 'nope' as never }))).reason)
    .toMatchObject({ rpc: { data: { field: 'action' } } });
});

test('the owner recovers from a terminal with the same choices, and the thread line names the missing folder', async () => {
  const project = await folderProject('moved-away');
  const other = await folderProject('kept-here');
  const gone = await thread(project.id);
  await removeDir(project.path);
  const terminal = async (args: string[]) => {
    let out = '', err = '';
    const code = await runCli([...args, '--core', harness.url], { out: text => { out += text; }, err: text => { err += text; }, env: { BOITE_TOKEN: harness.token }, cwd: harness.dataDir });
    return { code, out, err };
  };

  const still = await terminal(['thread', 'recover', gone.id, 'check']);
  expect(still).toMatchObject({ code: 0, err: '' });
  expect(still.out).toContain(`folder still gone: ${gone.cwd}`);
  expect((await terminal(['threads'])).out).toContain(`folder-gone=${JSON.stringify(gone.cwd)}`);
  expect((await terminal(['thread', 'recover', gone.id, 'elsewhere'])).err).toContain('elsewhere is not check, worktree or folder');
  expect((await terminal(['thread', 'recover', gone.id, 'folder'])).err).toContain('needs the project to work in');

  const moved = await terminal(['thread', 'recover', gone.id, 'folder', 'kept-here']);
  expect(moved).toMatchObject({ code: 0, err: '' });
  expect(moved.out).toContain(`cwd: ${other.path}`);
  expect(row(gone.id).folderGone ?? null).toBeNull();
  expect((await terminal(['threads'])).out).not.toContain('folder-gone=');
});

test('check again after the user puts a cleaned-up worktree back lets the thread run, without the cleanup notice', async () => {
  const project = await folderProject('repo', true);
  const kept = await thread(project.id, { branch: 'boite/put-back' });
  git(project.path, 'worktree', 'remove', kept.cwd);
  harness.core.journal.setSetting(worktreeRemovalKey(kept.id), { path: kept.cwd, branch: kept.branch, branchDeleted: false, reason: 'clean', removedAt: Date.now() });
  await rejection(client.call('turns.start', { threadId: kept.id, prompt: 'hello?' }));

  git(project.path, 'worktree', 'add', '-q', kept.cwd, kept.branch!);
  const back = await client.call('threads.recoverFolder', { threadId: kept.id, action: 'check' });
  expect(back.folderGone).toBeNull();
  // Null on the wire, not absent: a client patching its open row would keep the old notice.
  expect(back.worktreeRemoved).toBeNull();
  const sent = await client.call('turns.start', { threadId: kept.id, prompt: 'back to work' });
  await settled(sent.id);
  expect(harness.core.journal.getTurn(sent.id)?.status).toBe('done');
});

test('a turn Boite starts once the folder is back ends the wait for a recovery', async () => {
  const project = await folderProject('comes-back');
  const gone = await thread(project.id);
  await removeDir(project.path);
  const failed = harness.core.threads.startTurn(gone.id as never, 'first wake', { kind: 'delegation' });
  await settled(failed.id);
  expect(row(gone.id).folderGone?.turnId).toBe(failed.id);

  mkdirSync(project.path);
  const next = harness.core.threads.startTurn(gone.id as never, 'second wake', { kind: 'delegation' });
  await settled(next.id);
  expect(harness.core.journal.getTurn(next.id)?.status).toBe('done');
  expect(row(gone.id).folderGone).toBeNull();
});

test('a fresh worktree undone by a removal keeps the branch it checked out again', async () => {
  const project = await folderProject('repo', true);
  const kept = await thread(project.id, { branch: 'boite/kept-work' });
  git(project.path, 'worktree', 'remove', kept.cwd);
  harness.core.journal.setSetting(worktreeRemovalKey(kept.id), { path: kept.cwd, branch: kept.branch, branchDeleted: false, reason: 'clean', removedAt: Date.now() });
  const recover = harness.core.worktrees.recover.bind(harness.core.worktrees);
  const entered = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  harness.core.worktrees.recover = async (...args) => {
    const done = await recover(...args);
    entered.resolve();
    await release.promise;
    return done;
  };

  const recovering = rejection(client.call('threads.recoverFolder', { threadId: kept.id, action: 'worktree' }));
  await entered.promise;
  await client.call('threads.remove', { threadId: kept.id });
  release.resolve();
  await recovering;
  expect(git(project.path, 'branch', '--list', 'boite/kept-work')).toContain('boite/kept-work');
});

test.each(['inspection', 'checkout'])('a thread archived during worktree recovery keeps its row and leaves no checkout behind (%s)', async phase => {
  const project = await folderProject('repo', true);
  const lost = await lostWorktree(project.id, project.path);
  await rejection(client.call('turns.start', { threadId: lost.id, prompt: 'first try' }));
  const worktreesBefore = git(project.path, 'worktree', 'list');

  const trees = harness.core.worktrees;
  const archive = () => client.call('threads.archive', { threadId: lost.id, archived: true });
  if (phase === 'inspection') {
    // Archive can stop the thread's Git process before it produces any diagnostic.
    const run = trees.git.bind(trees);
    trees.git = async (...args) => {
      if (args[0] !== lost.id || args[2][0] !== 'worktree' || args[2][1] !== 'list') return run(...args);
      await archive();
      return { code: 1, stdout: '', stderr: '' };
    };
  } else {
    const add = trees.add.bind(trees);
    trees.add = async (...args) => {
      const placed = await add(...args);
      await archive();
      return placed;
    };
  }
  const recovering = await rejection(client.call('threads.recoverFolder', { threadId: lost.id, action: 'worktree' }));
  expect(recovering.reason).toMatchObject({ rpc: { data: { field: 'threadId' } } });
  expect(harness.core.threads.require(lost.id as never)).toMatchObject({ archived: true, cwd: lost.cwd });
  expect(git(project.path, 'worktree', 'list')).toBe(worktreesBefore);
});

test('a subagent whose own checkout its cleanup removed is not marked as waiting for a recovery when the user writes to it', async () => {
  const project = await folderProject('repo', true);
  const parent = await thread(project.id);
  await client.call('delegation.configure', { threadId: parent.id, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true } });
  const { thread: child } = await client.call('delegation.spawn', { threadId: parent.id, task: 'Read only', worktree: true, requestId: 'child-own-worktree' });
  await waitFor(() => harness.core.delegation.worktrees.get(child.id)?.state === 'removed', 10_000);
  await waitFor(() => harness.core.journal.getThread(child.id)?.archived === true);
  await client.call('threads.archive', { threadId: child.id, archived: false });
  const updates: ThreadSummary[] = [];
  client.on('thread.updated', summary => { if (summary.id === child.id) updates.push(summary); });

  await client.call('composer.enqueue', { threadId: child.id, prompt: 'Read again', clientRequestId: 'read-again' });
  await waitFor(() => harness.core.journal.listTurns(child.id).length === 2, 10_000);
  await settled(harness.core.journal.lastTurn(child.id)!.id);
  expect(harness.core.journal.lastTurn(child.id)?.status).toBe('done');
  expect(row(child.id).folderGone).toBeNull();
  expect(updates.some(update => update.folderGone)).toBe(false);
});

test('of two recoveries into other folders at once, the one that lands first wins and the other is refused', async () => {
  const gone = await folderProject('gone');
  const first = await folderProject('first');
  const second = await folderProject('second');
  const lost = await thread(gone.id);
  await removeDir(gone.path);
  const moves = harness.core.threads.moves as unknown as { requireFolder: (threadId: string, target: { id: string }) => Promise<void> };
  const requireFolder = moves.requireFolder.bind(moves);
  const entered = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  moves.requireFolder = async (threadId, target) => {
    await requireFolder(threadId, target);
    if (target.id !== first.id) return;
    entered.resolve();
    await release.promise;
  };

  const late = rejection(client.call('threads.recoverFolder', { threadId: lost.id, action: 'folder', projectId: first.id }));
  await entered.promise;
  expect((await client.call('threads.recoverFolder', { threadId: lost.id, action: 'folder', projectId: second.id })).cwd).toBe(second.path);
  release.resolve();
  await late;
  expect(row(lost.id)).toMatchObject({ projectId: second.id, cwd: second.path });
});

test('a recovery into its own folder is refused while a sub-thread still runs a turn there', async () => {
  const ready = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const reset = setDriver('echo', {
    ...echoDriver,
    startTurn() {
      ready.resolve();
      return { done: release.promise.then(() => ({ status: 'done' as const, sessionId: null, usage: null })), stop: () => release.resolve() };
    },
  });
  try {
    const project = await folderProject('repo', true);
    const root = await thread(project.id, { branch: 'boite/lost-root' });
    const child = harness.core.threads.create({ title: 'child', projectId: project.id as never, providerId: 'echo', accountId: root.accountId, cwd: root.cwd }, { id: 'thr_childofroot' as never, branch: root.branch, parentThreadId: root.id as never });
    const turn = await client.call('turns.start', { threadId: child.id, prompt: 'still running' });
    await ready.promise;
    git(project.path, 'worktree', 'remove', '--force', root.cwd);
    git(project.path, 'branch', '-D', root.branch!);

    const refusal = await rejection(client.call('threads.recoverFolder', { threadId: root.id, action: 'folder', projectId: project.id }));
    expect(refusal.reason).toMatchObject({ rpc: { data: { busyThreadId: child.id, reason: 'turn-in-flight' } } });
    expect(row(child.id).cwd).toBe(root.cwd);
    expect(harness.core.journal.getTurn(turn.id)?.status).toBe('running');
    release.resolve();
    await settled(turn.id);
    expect(harness.core.journal.getTurn(turn.id)?.status).toBe('done');
  } finally { release.resolve(); reset(); }
});
