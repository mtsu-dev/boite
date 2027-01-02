import { afterEach, expect, spyOn, test } from 'bun:test';
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, realpathSync, rmdirSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { DEFAULT_DELEGATION_CONFIG, checkSteps } from '@boite/contracts';
import { keyOf } from '../src/checkouts.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import type { SpawnedPipedProcess, SpawnedProcess } from '../src/procs.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';
import { makeAgent } from './agent-fixture.ts';

const cores: TestCore[] = [];
const restores: (() => void)[] = [];
afterEach(async () => { for (const h of cores.splice(0)) await h.stop(); for (const restore of restores.splice(0)) restore(); });

/** The fixture repository's own identity: a commit needs one, and the machine's config is not the test's business. */
const GIT_ENV = { ...process.env, GIT_AUTHOR_NAME: 'boite test', GIT_AUTHOR_EMAIL: 'test@boite.invalid', GIT_COMMITTER_NAME: 'boite test', GIT_COMMITTER_EMAIL: 'test@boite.invalid' };
function git(cwd: string, ...args: string[]): string {
  const run = Bun.spawnSync({ cmd: ['git', ...args], cwd, env: GIT_ENV, stdout: 'pipe', stderr: 'pipe', windowsHide: true });
  if (!run.success) throw new Error(`git ${args.join(' ')} failed: ${run.stderr.toString()}`);
  return run.stdout.toString().trim();
}
/** Git on a Windows runner takes seconds per worktree; a turn here runs several git commands. */
const SLOW_GIT_MS = 30_000;
const branchExists = (cwd: string, branch: string) => Bun.spawnSync({ cmd: ['git', 'rev-parse', '--verify', '--quiet', `refs/heads/${branch}`], cwd, stdout: 'pipe', stderr: 'pipe', windowsHide: true }).success;

/** Each turn of a child runs `work` in its working directory before it answers; the parent's turns answer at once. */
async function setup(work: (ctx: TurnContext) => void | Promise<void> = () => {}) {
  const parentPrompts: string[] = [];
  restores.push(setDriver('echo', { protocol: 'echo', startTurn(ctx) {
    if (!ctx.thread.parentThreadId) parentPrompts.push(ctx.prompt);
    const done = Promise.withResolvers<TurnResult>();
    queueMicrotask(async () => {
      // A failing fixture answers with its error rather than leaving the turn hanging.
      let failure = '';
      try { if (ctx.thread.parentThreadId) await work(ctx); } catch (error) { failure = ` but failed: ${(error as Error).message}`; }
      const message = ctx.emit.startMessage('assistant');
      ctx.emit.part(message, 0, { type: 'text', text: `worked in ${ctx.thread.cwd}${failure}` });
      ctx.emit.complete(message, 'complete');
      done.resolve({ status: 'done', sessionId: null, usage: null });
    });
    return { done: done.promise, stop() { done.resolve({ status: 'stopped', sessionId: null, usage: null }); } };
  } }));
  const h = await startTestCore(); cores.push(h);
  const client = await h.connect();
  const repo = join(h.dataDir, 'repo');
  mkdirSync(repo, { recursive: true });
  git(repo, 'init', '-q');
  git(repo, 'config', 'core.autocrlf', 'false');
  git(repo, 'commit', '-q', '--allow-empty', '-m', 'init');
  const project = await client.call('projects.add', { path: repo, name: 'repo' });
  const accountId = (await client.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!.id;
  const parent = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId, title: 'Parent' });
  await client.call('delegation.configure', { threadId: parent.id, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true } });
  const results = () => h.core.delegation.get(parent.id).messages.filter(letter => letter.origin === 'result');
  return { h, client, repo, threadId: parent.id, results, parentPrompts };
}

test('a child spawned with worktree works on its own branch from the parent HEAD and removes it when it leaves nothing', async () => {
  const s = await setup();
  // A commit the main checkout makes after the project was added: the child starts from it, not from the first one.
  if (process.platform !== 'win32') {
    symlinkSync('missing-target', join(s.repo, 'tracked-link'));
    git(s.repo, 'add', 'tracked-link');
  }
  git(s.repo, 'commit', '-q', '--allow-empty', '-m', 'parent work');
  const head = git(s.repo, 'rev-parse', 'HEAD');
  const child = await s.client.call('delegation.spawn', { threadId: s.threadId, task: 'Read the code. Do not edit files.', worktree: true, requestId: 'reader' });
  expect(child.worktree).toMatchObject({ state: 'pending', base: null });
  const { path, branch } = child.worktree!;
  expect(branch).toMatch(/^boite\/sub-/);
  expect(child.thread).toMatchObject({ cwd: path, branch });
  await waitFor(() => s.results().length === 1, SLOW_GIT_MS);
  const result = s.results()[0]!.text;
  expect(result).toContain(`worked in ${path}`);
  expect(result).toContain(`removed with its branch ${branch}`);
  const settled = s.h.core.delegation.get(s.threadId).agents[0]!.worktree!;
  expect(settled).toMatchObject({ state: 'removed', base: head, commits: 0, dirty: false });
  expect(existsSync(path)).toBe(false);
  expect(branchExists(s.repo, branch)).toBe(false);
  // A follow-up makes it again, from the parent's HEAD of now.
  git(s.repo, 'commit', '-q', '--allow-empty', '-m', 'more parent work');
  await s.client.call('delegation.send', { threadId: s.threadId, toThreadId: child.thread.id, text: 'Look again.', requestId: 'again' });
  await waitFor(() => s.results().length === 2, SLOW_GIT_MS);
  expect(s.results()[1]!.text).toContain(`worked in ${path}`);
  expect(s.h.core.delegation.worktrees.get(child.thread.id)).toMatchObject({ state: 'removed', base: git(s.repo, 'rev-parse', 'HEAD') });
}, 90_000);

test.each(['resume the child', 'disable the team'] as const)('recovering a Stop result can %s during worktree recovery', async action => {
  const started = Promise.withResolvers<void>(), release = Promise.withResolvers<void>();
  const s = await setup(async () => { started.resolve(); await release.promise; });
  const child = await s.client.call('delegation.spawn', { threadId: s.threadId, task: 'Read the files.', worktree: true, requestId: 'paused-reader' });
  const threadId = child.thread.id, core = s.h.core;
  const settled = Promise.withResolvers<void>(), finishCleanup = Promise.withResolvers<void>();
  try {
    await started.promise;
    const turn = core.journal.runningTurn(threadId)!;
    const config = core.delegation.config(s.threadId);
    core.journal.setSetting(`delegation:${s.threadId}`, { ...config, paused: true, pausedBy: 'restart' });
    const settle = spyOn(core.delegation.worktrees, 'settle').mockReturnValue(null);
    try {
      await s.client.call('delegation.stop', { threadId: s.threadId, agentId: threadId });
      await waitFor(() => core.journal.getTurn(turn.id)?.status === 'stopped');
    } finally { settle.mockRestore(); }

    // The restart kept the already owed result while the team was paused.
    const pending = `delegation-composer-result:${turn.id}`;
    core.journal.setSetting(pending, true);
    const changes = core.worktrees.changes.bind(core.worktrees);
    const inspect = spyOn(core.worktrees, 'changes').mockImplementationOnce(async (...args) => {
      settled.resolve();
      await finishCleanup.promise;
      return changes(...args);
    });
    try {
      if (action === 'resume the child') {
        expect((await s.client.call('delegation.resume', { threadId: s.threadId })).agents).toEqual([threadId]);
        await waitFor(() => core.journal.runningTurn(threadId)?.id !== undefined);
        finishCleanup.resolve();
        await waitFor(() => s.results().length === 1, SLOW_GIT_MS);
        expect(inspect).not.toHaveBeenCalled();
        expect(core.delegation.worktrees.get(threadId)).toMatchObject({ state: 'active' });
      } else {
        await s.client.call('delegation.configure', { threadId: s.threadId, config });
        await settled.promise;
        await s.client.call('delegation.configure', { threadId: s.threadId, config: { ...config, enabled: false } });
        finishCleanup.resolve();
        await core.delegation.worktrees.settle(threadId);
        expect(core.journal.getSetting(pending)).toBeUndefined();
        expect(s.results()).toEqual([]);
      }
    } finally { inspect.mockRestore(); }
  } finally { finishCleanup.resolve(); release.resolve(); }
}, 30_000);

test('a child that commits keeps its worktree, and its result names the branch to merge', async () => {
  const s = await setup(ctx => {
    writeFileSync(join(ctx.thread.cwd, 'fix.txt'), 'fixed\n');
    git(ctx.thread.cwd, 'add', 'fix.txt');
    git(ctx.thread.cwd, 'commit', '-q', '-m', 'fix');
    writeFileSync(join(ctx.thread.cwd, 'notes.txt'), 'draft\n');
  });
  const child = await s.client.call('delegation.spawn', { threadId: s.threadId, task: 'Fix it and commit.', worktree: true, requestId: 'fixer' });
  const { path, branch } = child.worktree!;
  await waitFor(() => s.results().length === 1, SLOW_GIT_MS);
  expect(s.results()[0]!.text).toContain(`Worktree kept: ${path} on branch ${branch}, 1 commit beyond`);
  expect(s.results()[0]!.text).toContain(`git merge ${branch} once its changes are committed`);
  expect(s.h.core.delegation.worktrees.get(child.thread.id)).toMatchObject({ state: 'kept', commits: 1, dirty: true });
  expect(existsSync(join(path, 'fix.txt'))).toBe(true);
  expect(branchExists(s.repo, branch)).toBe(true);
  // The main checkout is untouched: the work waits on the branch.
  expect(existsSync(join(s.repo, 'fix.txt'))).toBe(false);
}, 90_000);

test('a git that ended holds no checkout while its usage is awaited', async () => {
  const s = await setup();
  // Windows tells what a process used after its end, or never: here it never does.
  const { procs } = s.h.core;
  const late = spyOn(procs, 'capability').mockReturnValue({ os: 'windows', mode: 'events', note: 'usage that never comes' });
  const assigned = spyOn(procs['unassigned'], 'add').mockImplementation(() => procs['unassigned']);
  try {
    const child = await s.client.call('delegation.spawn', { threadId: s.threadId, task: 'Read.', worktree: true, requestId: 'late-usage' });
    await waitFor(() => s.results().length === 1, SLOW_GIT_MS);
    expect(s.h.core.delegation.worktrees.get(child.thread.id)).toMatchObject({ state: 'removed' });
  } finally { late.mockRestore(); assigned.mockRestore(); }
}, 90_000);

test.each(['during stop', 'ignored during stop', 'ignored after the last status'])('a child keeps new files: %s', async timing => {
  const s = await setup();
  if (timing !== 'during stop') {
    writeFileSync(join(s.repo, '.gitignore'), 'late-note.txt\n');
    git(s.repo, 'add', '.gitignore');
    git(s.repo, 'commit', '-qm', 'ignore notes');
  }
  const stop = s.h.core.procs.stopAndWait.bind(s.h.core.procs);
  const stopped = spyOn(s.h.core.procs, 'stopAndWait').mockImplementation(async id => {
    await stop(id);
    const worktree = s.h.core.delegation.worktrees.get(id);
    if (timing !== 'ignored after the last status' && worktree?.state === 'active') writeFileSync(join(worktree.path, 'late-note.txt'), 'keep me');
  });
  const spawn = s.h.core.procs.spawn.bind(s.h.core.procs);
  let wroteAfterStatus = false;
  const removing = spyOn(s.h.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
    if (timing === 'ignored after the last status' && command === 'git' && args[0] === 'worktree' && (args[1] === 'move' || args[1] === 'remove')) {
      const worktree = s.h.core.delegation.worktrees.get(id);
      const location = args.at(args[1] === 'move' ? -2 : -1);
      // Git can report the physical path while the child records an alias.
      if (worktree && location && existsSync(location) && existsSync(worktree.path) &&
        keyOf(realpathSync.native(location)) === keyOf(realpathSync.native(worktree.path))) {
        writeFileSync(join(worktree.path, 'late-note.txt'), 'keep me');
        wroteAfterStatus = true;
      }
    }
    return spawn(id, command, args, options);
  });
  try {
    const child = await s.client.call('delegation.spawn', { threadId: s.threadId, task: 'Read the project.', worktree: true, requestId: 'late-file' });
    const { path, branch } = child.worktree!;
    await waitFor(() => s.results().length === 1, SLOW_GIT_MS);
    if (timing === 'ignored after the last status') expect(wroteAfterStatus).toBe(true);
    expect(s.h.core.delegation.worktrees.get(child.thread.id)).toMatchObject({ state: 'kept', dirty: true });
    expect(readFileSync(join(path, 'late-note.txt'), 'utf8')).toBe('keep me');
    expect(branchExists(s.repo, branch)).toBe(true);
  } finally { removing.mockRestore(); stopped.mockRestore(); }
}, 90_000);

test.skipIf(process.platform !== 'linux')('cleanup keeps an ignored file written through an open directory after the last status', async () => {
  let directory: number | undefined;
  const s = await setup(ctx => { directory = openSync(ctx.thread.cwd, 'r'); });
  writeFileSync(join(s.repo, '.gitignore'), 'late-note.txt\n');
  git(s.repo, 'add', '.gitignore');
  git(s.repo, 'commit', '-qm', 'ignore notes');
  let staged: string | undefined;
  let wrote = false;
  const spawn = s.h.core.procs.spawn.bind(s.h.core.procs);
  const observed = spyOn(s.h.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
    if (command === 'git' && args[0] === 'worktree' && args[1] === 'move' && !staged) staged = args.at(-1);
    if (command === 'git' && staged && directory !== undefined && !wrote &&
      (args[1] === join(dirname(staged), 'saved') && args.includes('status') || args[0] === 'worktree' && args[1] === 'remove' && args.at(-1) === staged)) {
      writeFileSync(`/proc/self/fd/${directory}/late-note.txt`, 'keep me');
      wrote = true;
    }
    return spawn(id, command, args, options);
  });
  try {
    const child = await s.client.call('delegation.spawn', { threadId: s.threadId, task: 'Read.', worktree: true, requestId: 'open-directory' });
    await waitFor(() => s.results().length === 1, SLOW_GIT_MS);
    const { path, branch } = child.worktree!;
    expect(wrote).toBe(true);
    expect(s.h.core.delegation.worktrees.get(child.thread.id)).toMatchObject({ state: 'kept', dirty: true });
    expect(readFileSync(join(path, 'late-note.txt'), 'utf8')).toBe('keep me');
    expect(readFileSync(join(path, '.gitignore'), 'utf8')).toBe('late-note.txt\n');
    expect(branchExists(s.repo, branch)).toBe(true);
  } finally { observed.mockRestore(); if (directory !== undefined) closeSync(directory); }
}, 90_000);

test.each(['move', 'tracked files staged'] as const)('an abruptly exited cleanup restores its checkout after %s', async phase => {
  const s = await setup();
  writeFileSync(join(s.repo, 'readme.txt'), 'tracked file');
  git(s.repo, 'add', 'readme.txt');
  git(s.repo, 'commit', '-qm', 'tracked file');
  const root = s.h.core.threads.require(s.threadId);
  const project = s.h.core.projects.require(root.projectId!);
  const thread = await s.client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: root.accountId, title: 'Recover me', worktree: {} });
  // Archive so this process can retire the checkout. Its data directory and repo are test-owned.
  await s.client.call('threads.archive', { threadId: thread.id });
  const source = `
    import { writeFileSync } from 'node:fs';
    import { dirname, join } from 'node:path';
    import { Core } from ${JSON.stringify(fileURLToPath(new URL('../src/core.ts', import.meta.url)))};
    const core = new Core({ dataDir: ${JSON.stringify(s.h.dataDir)}, token: 'checkout-crash-fixture' });
    const thread = core.threads.require(${JSON.stringify(thread.id)});
    const project = core.projects.require(thread.projectId);
    const spawn = core.procs.spawn.bind(core.procs);
    let staged;
    const stop = () => {
      writeFileSync(join(staged, 'survivor.txt'), 'keep me');
      console.log(JSON.stringify({ staged }));
      process.exit(0);
    };
    core.procs.spawn = (id, command, args, options) => {
      if (command === 'git' && args[0] === 'worktree' && args[1] === 'move') {
        staged = args.at(-1);
        if (${phase === 'move'}) {
          const moved = Bun.spawnSync({ cmd: ['git', ...args], cwd: options.cwd, stdout: 'pipe', stderr: 'pipe', windowsHide: true });
          if (!moved.success) throw new Error(moved.stderr.toString());
          stop();
        }
      }
      if (command === 'git' && staged && args[1] === join(dirname(staged), 'saved') && args.includes('status')) stop();
      return spawn(id, command, args, options);
    };
    await core.worktrees.remove(thread.id, project, { path: thread.cwd, branch: thread.branch });
    process.exit(1);
  `;
  const crashed = s.h.core.procs.spawn('checkout_crash_fixture', process.execPath, ['-e', source], { cwd: s.h.dataDir, env: { BOITE_DATA_DIR: s.h.dataDir, BOITE_DRAFTS_DIR: join(s.h.dataDir, 'drafts'), BOITE_ECHO: '1', BOITE_HOST_AGENTS: '0', BOITE_TAILNET: '0' } });
  const [out, err, code] = await Promise.all([new Response(crashed.proc.stdout).text(), new Response(crashed.proc.stderr).text(), crashed.exited]);
  expect({ code, err }).toEqual({ code: 0, err: '' });
  const { staged } = JSON.parse(out.trim()) as { staged: string };
  expect(existsSync(thread.cwd)).toBe(false);
  expect(readFileSync(join(staged, 'survivor.txt'), 'utf8')).toBe('keep me');
  mkdirSync(thread.cwd);
  writeFileSync(join(thread.cwd, 'competing.txt'), 'other work');
  expect(await thrown(s.h.core.worktrees.recover(thread.id, project, thread.branch!, thread.cwd))).toThrow('already exists');
  expect(readFileSync(join(thread.cwd, 'competing.txt'), 'utf8')).toBe('other work');
  expect(readFileSync(join(staged, 'survivor.txt'), 'utf8')).toBe('keep me');
  unlinkSync(join(thread.cwd, 'competing.txt'));
  rmdirSync(thread.cwd);
  expect(await s.h.core.worktrees.recover(thread.id, project, thread.branch!, thread.cwd)).toBe(true);
  expect(readFileSync(join(thread.cwd, 'survivor.txt'), 'utf8')).toBe('keep me');
  expect(readFileSync(join(thread.cwd, 'readme.txt'), 'utf8')).toBe('tracked file');
  expect(existsSync(staged)).toBe(false);
}, 90_000);

test('a kept child reattaches only its surviving branch after its worktree is removed', async () => {
  const s = await setup(ctx => {
    if (ctx.prompt.includes('Initial read')) git(ctx.thread.cwd, 'commit', '-q', '--allow-empty', '-m', 'child work');
  });
  const child = await s.client.call('delegation.spawn', { threadId: s.threadId, task: 'Initial read', worktree: true, requestId: 'keep-branch' });
  const { path, branch } = child.worktree!;
  await waitFor(() => s.results().length === 1, SLOW_GIT_MS);
  const head = git(path, 'rev-parse', 'HEAD');
  git(s.repo, 'worktree', 'remove', path);
  git(s.repo, 'commit', '-q', '--allow-empty', '-m', 'parent work');
  await s.client.call('delegation.send', { threadId: s.threadId, toThreadId: child.thread.id, text: 'Reattach the branch.', requestId: 'reattach' });
  await waitFor(() => s.results().length === 2, SLOW_GIT_MS);
  expect(git(path, 'rev-parse', 'HEAD')).toBe(head);

  git(s.repo, 'worktree', 'remove', path);
  git(s.repo, 'branch', '-D', branch);
  await s.client.call('delegation.send', { threadId: s.threadId, toThreadId: child.thread.id, text: 'Reattach again.', requestId: 'missing-branch' });
  await waitFor(() => s.results().length === 3, SLOW_GIT_MS);
  expect(s.h.core.delegation.worktrees.get(child.thread.id)).toMatchObject({ state: 'kept', error: expect.stringContaining(branch) });
  expect(branchExists(s.repo, branch)).toBe(false);
  expect(existsSync(path)).toBe(false);
}, 90_000);

test('cleanup preserves a branch that advances just before its ref is deleted', async () => {
  const s = await setup();
  let advanced: string | null = null;
  const spawn = s.h.core.procs.spawn.bind(s.h.core.procs);
  const observed = spyOn(s.h.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
    if (command === 'git' && (args[0] === 'update-ref' && args[1] === '-d' || args[0] === 'branch' && args[1] === '-D')) {
      const child = s.h.core.delegation.worktrees.get(id);
      if (child) {
        advanced = git(s.repo, 'commit-tree', 'HEAD^{tree}', '-p', 'HEAD', '-m', 'concurrent commit');
        git(s.repo, 'update-ref', `refs/heads/${child.branch}`, advanced);
      }
    }
    return spawn(id, command, args, options);
  });
  try {
    const child = await s.client.call('delegation.spawn', { threadId: s.threadId, task: 'Read.', worktree: true, requestId: 'advanced-branch' });
    await waitFor(() => s.results().length === 1, SLOW_GIT_MS);
    expect(advanced).not.toBeNull();
    expect(s.h.core.delegation.worktrees.get(child.thread.id)).toMatchObject({ state: 'kept', error: expect.any(String) });
    expect(git(s.repo, 'rev-parse', `refs/heads/${child.worktree!.branch}`)).toBe(advanced!);
  } finally { observed.mockRestore(); }
}, 90_000);

test('a mochi child worktree branches from its entrusted project HEAD, including after a follow-up', async () => {
  const s = await setup();
  const projectId = s.h.core.threads.require(s.threadId).projectId!;
  const { agent, threadId } = await makeAgent(s.h, s.client, { projectIds: [projectId] });
  await s.client.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: agent.revision, config: {
    defaultRoute: agent.selection, allowedRoutes: [{ id: 'main', name: 'Main', ...agent.selection, model: 'echo' }],
    subagents: { ...DEFAULT_DELEGATION_CONFIG, enabled: true }, autoMemory: false, dailyBudgetUsd: null,
  } });
  const results = () => s.h.core.delegation.get(threadId).messages.filter(letter => letter.origin === 'result');
  git(s.repo, 'commit', '-q', '--allow-empty', '-m', 'project work');
  const head = git(s.repo, 'rev-parse', 'HEAD');
  const child = await s.client.call('delegation.spawn', { threadId, task: 'Inspect the project', project: projectId, worktree: true, requestId: 'bot-reader' });
  expect(child.thread).toMatchObject({ projectId, parentThreadId: threadId, cwd: child.worktree!.path, branch: child.worktree!.branch });
  await waitFor(() => results().length === 1, SLOW_GIT_MS);
  expect(results()[0]!.text).toContain(`worked in ${child.worktree!.path}`);
  expect(s.h.core.delegation.worktrees.get(child.thread.id)).toMatchObject({ state: 'removed', base: head });
  git(s.repo, 'commit', '-q', '--allow-empty', '-m', 'updated project work');
  await s.client.call('delegation.send', { threadId, toThreadId: child.thread.id, text: 'Inspect again', requestId: 'bot-follow-up' });
  await waitFor(() => results().length === 2, SLOW_GIT_MS);
  expect(s.h.core.delegation.worktrees.get(child.thread.id)).toMatchObject({ state: 'removed', base: git(s.repo, 'rev-parse', 'HEAD') });
}, 90_000);

test('worktree is refused outside a git repository, and a plan step checks its worktree field', async () => {
  restores.push(setDriver('echo', { protocol: 'echo', startTurn() { return { done: new Promise<TurnResult>(() => {}), stop() {} }; } }));
  const h = await startTestCore(); cores.push(h);
  const client = await h.connect();
  const { threadId } = await echoThread(h, client);
  await client.call('delegation.configure', { threadId, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true } });
  expect(await thrown(client.call('delegation.spawn', { threadId, task: 'Edit things', worktree: true, requestId: 'no-repo' }))).toThrow('is not a git repository');
  expect(await thrown(client.call('delegation.spawn', { threadId, task: 'Edit things', worktree: 'yes' as unknown as boolean, requestId: 'bad-flag' }))).toThrow('worktree: expected true, false or absent');
  expect(h.core.delegation.get(threadId).agents).toEqual([]);
  expect(() => checkSteps([{ id: 'fix', task: 'Fix', worktree: 'yes' }], { profiles: [] })).toThrow('steps[0].worktree: expected true or false');
  expect(checkSteps([{ id: 'fix', task: 'Fix', worktree: true }], { profiles: [] })[0]!.worktree).toBe(true);
});

test('a workflow step with worktree runs on its own branch and the summary names it', async () => {
  const s = await setup(ctx => {
    writeFileSync(join(ctx.thread.cwd, 'step.txt'), 'step\n');
    git(ctx.thread.cwd, 'add', 'step.txt');
    git(ctx.thread.cwd, 'commit', '-q', '-m', 'step');
  });
  const run = await s.client.call('workflows.start', { threadId: s.threadId, plan: { name: 'Isolated', steps: [{ id: 'edit', task: 'Edit step.txt', worktree: true }] }, requestId: 'isolated' });
  await waitFor(() => s.h.core.workflows.get(s.threadId, run.id).status === 'done', SLOW_GIT_MS);
  const inst = s.h.core.workflows.get(s.threadId, run.id).nodes[0]!.instances[0]!;
  expect(inst.worktree).toMatchObject({ state: 'kept', commits: 1 });
  const thread = s.h.core.threads.require(inst.threadId!);
  expect(thread.cwd).toBe(inst.worktree!.path);
  expect(branchExists(s.repo, inst.worktree!.branch)).toBe(true);
  expect(existsSync(join(s.repo, 'step.txt'))).toBe(false);
  await waitFor(() => s.parentPrompts.some(prompt => prompt.includes('Boite workflow done')), SLOW_GIT_MS);
  // The summary is JSON: a Windows path's backslashes arrive escaped.
  expect(s.parentPrompts.find(prompt => prompt.includes('Boite workflow done'))).toContain(JSON.stringify(`Worktree kept: ${inst.worktree!.path} on branch ${inst.worktree!.branch}`).slice(1, -1));
}, 90_000);

test.each(['resume', 'stop'] as const)('a paused output correction and its checkout survive until %s', async action => {
  const firstAnswer = Promise.withResolvers<void>();
  const visits: { threadId: string; head: string }[] = [];
  const s = await setup(async ctx => {
    visits.push({ threadId: ctx.thread.id, head: git(ctx.thread.cwd, 'rev-parse', 'HEAD') });
    if (visits.length === 1) await firstAnswer.promise;
  });
  const base = git(s.repo, 'rev-parse', 'HEAD');
  const run = await s.client.call('workflows.start', {
    threadId: s.threadId, requestId: 'retry-original-base',
    plan: { name: 'Isolated retry', steps: [{ id: 'edit', task: 'Edit.', worktree: true, output: { valid: 'boolean' } }] },
  });
  const current = () => s.h.core.workflows.get(s.threadId, run.id);
  try {
    await waitFor(() => visits.length === 1, SLOW_GIT_MS);
    await s.client.call('workflows.control', { threadId: s.threadId, runId: run.id, action: 'pause' });
  } finally { firstAnswer.resolve(); }
  const firstThread = visits[0]!.threadId;
  await waitFor(() => !!current().nodes[0]!.instances[0]!.outputCorrection &&
    s.h.core.journal.getThread(firstThread)?.status === 'idle' && !s.h.core.delegation.worktrees.isSettling(firstThread), SLOW_GIT_MS);
  expect(s.h.core.delegation.worktrees.get(firstThread)).toMatchObject({ state: 'active', base });
  if (action === 'stop') {
    await s.client.call('workflows.control', { threadId: s.threadId, runId: run.id, action });
    await waitFor(() => s.h.core.delegation.worktrees.get(firstThread)?.state === 'removed', SLOW_GIT_MS);
    expect(visits).toEqual([{ threadId: firstThread, head: base }]);
    return;
  }
  git(s.repo, 'commit', '-q', '--allow-empty', '-m', 'new parent commit');
  await s.client.call('workflows.control', { threadId: s.threadId, runId: run.id, action });
  await waitFor(() => current().status === 'failed', SLOW_GIT_MS);
  const first = current().nodes[0]!.instances[0]!;
  expect(first.worktree?.base).toBe(base);
  expect(s.h.core.journal.listTurns(first.threadId!)).toHaveLength(2);
  expect(visits).toEqual([{ threadId: first.threadId!, head: base }, { threadId: first.threadId!, head: base }]);
  await s.client.call('workflows.control', { threadId: s.threadId, runId: run.id, action: 'retry', stepId: 'edit' });
  await waitFor(() => current().status === 'failed', SLOW_GIT_MS);
  const second = current().nodes[0]!.instances[0]!;
  expect(second.threadId).not.toBe(first.threadId);
  expect(second.previousAttempts).toEqual([{ threadId: first.threadId!, startedAt: first.startedAt, finishedAt: first.finishedAt }]);
  expect(second.worktree?.base).toBe(base);
  expect(second.worktree?.branch).not.toBe(first.worktree?.branch);
}, 90_000);

test.each(['partial checkout', 'branch only', 'reserved ref', 'absent ref', 'index lock', 'foreign index lock', 'foreign ref'])('a child stopped during worktree preparation preserves %s on the next instruction', async leftover => {
  const filesAtDriver: string[][] = [];
  const s = await setup(ctx => {
    filesAtDriver.push(['first.txt', 'nested/second.txt'].map(file => readFileSync(join(ctx.thread.cwd, file), 'utf8')));
    // Keep the recovered checkout so its preserved files remain observable after settlement.
    writeFileSync(join(ctx.thread.cwd, 'notes.txt'), 'keep this work\n');
  });
  writeFileSync(join(s.repo, 'first.txt'), 'first tracked file\n');
  mkdirSync(join(s.repo, 'nested'));
  writeFileSync(join(s.repo, 'nested/second.txt'), 'second tracked file\n');
  if (leftover === 'index lock') writeFileSync(join(s.repo, '.gitattributes'), 'nested/second.txt filter=checkout-barrier\n');
  git(s.repo, 'add', '.'); git(s.repo, 'commit', '-q', '-m', 'tracked fixture');
  const base = git(s.repo, 'rev-parse', 'HEAD');
  const ready = join(s.h.dataDir, 'partial-worktree-ready');
  const release = join(s.h.dataDir, 'release-partial-worktree');
  const spawn = s.h.core.procs.spawn.bind(s.h.core.procs);
  const noFolder = ['branch only', 'reserved ref', 'absent ref'].includes(leftover);
  let partial: SpawnedProcess | SpawnedPipedProcess | undefined;
  let foreignLock: { fd: number; path: string } | undefined;
  let indexLockedAtStop = false;
  const started = performance.now();
  // Read only the captured checkout's group/session, immediately before its signal.
  const libc = leftover === 'index lock' && process.platform !== 'win32'
    ? (await import('bun:ffi')).dlopen(process.platform === 'darwin' ? '/usr/lib/libSystem.B.dylib' : 'libc.so.6', {
      getpgid: { args: ['i32'], returns: 'i32' }, getsid: { args: ['i32'], returns: 'i32' },
      getuid: { args: [], returns: 'u32' }, geteuid: { args: [], returns: 'u32' },
    }) : undefined;
  let checkoutOwner: { pid: number; uid: number; startedAt: number | null; sampledMs: number } | undefined;
  if (leftover === 'index lock') {
    const filter = join(s.h.dataDir, 'checkout-filter.cjs');
    writeFileSync(filter, `
      const { existsSync, readFileSync, writeFileSync } = require('node:fs');
      const input = readFileSync(0);
      writeFileSync(${JSON.stringify(ready)}, 'real checkout filter');
      const tick = setInterval(() => { if (existsSync(${JSON.stringify(release)})) { clearInterval(tick); process.stdout.write(input); } }, 5);
    `);
    // Git invokes this through its shell on Windows too; these are fixture-owned paths.
    const quote = (path: string) => "'" + path.replace(/\\/g, '/').replace(/'/g, "'\"'\"'") + "'";
    git(s.repo, 'config', 'filter.checkout-barrier.smudge', `${quote(process.execPath)} ${quote(filter)}`);
    git(s.repo, 'config', 'filter.checkout-barrier.clean', `${quote(process.execPath)} ${quote(filter)}`);
    git(s.repo, 'config', 'filter.checkout-barrier.required', 'true');
  }
  const spawnPiped = s.h.core.procs.spawnPiped.bind(s.h.core.procs);
  const piped = spyOn(s.h.core.procs, 'spawnPiped').mockImplementation((id, cmd, args, options) => {
    const child = spawnPiped(id, cmd, args, options);
    if (leftover === 'index lock' && cmd === 'git' && args.includes('checkout-index')) partial = child;
    return child;
  });
  const killTree = s.h.core.procs.killTree.bind(s.h.core.procs);
  // Record identity belongs to this captured spawn, even before Bun reports exit.
  const forcedCheckouts = new WeakSet<SpawnedProcess['record']>();
  const forcedStop = spyOn(s.h.core.procs, 'killTree').mockImplementation(id => {
    // Model the forced Job termination with a captured process, not a name/pattern kill.
    if (leftover === 'index lock' && partial?.record.threadId === id && partial.proc.exitCode === null && !forcedCheckouts.has(partial.record)) {
      // worktree add starts another Git to write the index. Off Windows this
      // captured root leads its own group; kill that group without SIGTERM cleanup.
      try {
        if (process.platform !== 'win32') {
          const pid = partial.proc.pid;
          const identity = { pid, pgid: libc!.symbols.getpgid(pid), sid: libc!.symbols.getsid(pid),
            uid: libc!.symbols.getuid(), euid: libc!.symbols.geteuid(),
            runningSince: s.h.core.procs.platform.runningSince(pid),
            sampledOwner: checkoutOwner, ms: performance.now() - started };
          console.error('CHECKOUT_SIGNAL_IDENTITY', JSON.stringify(identity));
          // Never send a group signal after the fixture lost proof of ownership.
          if (identity.pgid !== pid || checkoutOwner?.pid !== pid || checkoutOwner.uid !== identity.euid) {
            throw new Error('the captured checkout no longer proves ownership of its process group');
          }
          process.kill(-pid, 'SIGKILL');
        }
        else partial.proc.kill();
        forcedCheckouts.add(partial.record);
      } catch (error) {
        // RPC deliberately hides internal errors. Keep this fixture's failed signal
        // visible in CI without changing Stop or suppressing the original failure.
        console.error('CHECKOUT_FORCED_STOP_FAILED', {
          platform: process.platform, pid: partial.proc.pid,
          exitCode: partial.proc.exitCode, signalCode: partial.proc.signalCode,
          code: (error as NodeJS.ErrnoException).code,
          syscall: (error as NodeJS.ErrnoException).syscall,
          message: error instanceof Error ? error.message : String(error),
        });
        throw error;
      }
    }
    return killTree(id);
  });
  const intercepted = spyOn(s.h.core.procs, 'spawn').mockImplementation((id, cmd, args, options) => {
    const add = args.indexOf('worktree');
    const target = leftover === 'absent ref' ? args.join(' ') === 'rev-parse --git-path info/exclude'
      : leftover === 'reserved ref' ? args[0] === 'update-ref' : add >= 0 && args[add + 1] === 'add';
    if (leftover === 'index lock') {
      const child = spawn(id, cmd, args, options);
      if (cmd === 'git' && target && !args.includes('--no-checkout')) partial = child;
      return child;
    }
    if (partial || cmd !== 'git' || !target) return spawn(id, cmd, args, options);
    // Real ref and checkout registration, but no tracked files yet: the point where
    // a terminated checkout can leave its branch behind. Only the barrier is synthetic.
    const noCheckout = [...args];
    if (leftover !== 'reserved ref' && leftover !== 'absent ref') noCheckout.splice(add + 2, 0, '--no-checkout');
    partial = spawn(id, process.execPath, ['-e', `
      const { existsSync, writeFileSync } = require('node:fs');
      const result = Bun.spawnSync({cmd: ['git', ...${JSON.stringify(noCheckout)}], cwd: ${JSON.stringify(s.repo)}, stdout: 'pipe', stderr: 'pipe', windowsHide: true});
      if (!result.success) { console.error(result.stderr.toString()); process.exit(7); }
      ${leftover === 'branch only' ? `
        const removed = Bun.spawnSync({cmd: ['git', 'worktree', 'remove', '--force', ${JSON.stringify(s.h.core.delegation.worktrees.get(id)!.path)}], cwd: ${JSON.stringify(s.repo)}, stdout: 'pipe', stderr: 'pipe', windowsHide: true});
        if (!removed.success) { console.error(removed.stderr.toString()); process.exit(8); }
      ` : ''}
      writeFileSync(${JSON.stringify(ready)}, 'registered');
      setInterval(() => { if (existsSync(${JSON.stringify(release)})) process.exit(0); }, 5);
    `], options);
    return partial;
  });
  const checkpoints = spyOn(s.h.core.threads.codeCheckpoints, 'begin');
  try {
    const child = await s.client.call('delegation.spawn', { threadId: s.threadId, task: 'Accepted before checkout', worktree: true, requestId: 'interrupted-checkout' });
    const id = child.thread.id, { path, branch } = child.worktree!;
    await waitFor(() => existsSync(ready), SLOW_GIT_MS);
    expect(branchExists(s.repo, branch)).toBe(leftover !== 'absent ref');
    expect(git(s.repo, 'worktree', 'list', '--porcelain').includes(`branch refs/heads/${branch}`)).toBe(!noFolder);
    if (leftover !== 'index lock') expect(existsSync(join(path, 'first.txt'))).toBe(false);
    if (leftover === 'index lock') {
      const index = git(path, 'rev-parse', '--git-path', 'index');
      const locked = indexLockedAtStop = existsSync(index + '.lock');
      // The RED has the actual checkout's lock and no index. The fixed mechanism
      // must avoid that shared lock, publishing its index before the filter runs.
      expect(existsSync(index)).toBe(!locked);
      console.error(`CHECKOUT_INDEX_AT_STOP index=${existsSync(index)} lock=${locked}`);
      if (process.platform !== 'win32') {
        const pid = partial!.proc.pid;
        // No global ps: this is one captured, fixture-owned PID, with no command line.
        const identity = spawn(s.threadId, 'ps', ['-p', String(pid), '-o', 'uid=']);
        const [uid, error, code] = await Promise.all([new Response(identity.proc.stdout).text(), new Response(identity.proc.stderr).text(), identity.exited]);
        if (code !== 0 || !/^\s*\d+\s*$/.test(uid)) throw new Error(`cannot read the captured checkout UID: ${code}, ${error}`);
        checkoutOwner = { pid, uid: Number(uid.trim()), startedAt: s.h.core.procs.platform.runningSince(pid), sampledMs: performance.now() - started };
      }
    }
    const first = s.h.core.journal.runningTurn(id)!;
    expect(await s.client.call('turns.stop', { threadId: id })).toEqual({ stopped: true });
    expect(await partial!.exited).not.toBe(0);
    await waitFor(() => s.results().length === 1, SLOW_GIT_MS);
    expect(s.h.core.journal.getTurn(first.id)?.status).toBe('stopped');
    expect(filesAtDriver).toEqual([]);
    expect(checkpoints.mock.calls.filter(([thread]) => thread.id === id)).toHaveLength(0);
    expect(s.h.core.journal.listMessages(id).some(message => message.turnId === first.id
      && message.parts.some(part => part.type === 'text' && part.text.includes('Accepted before checkout')))).toBe(true);
    if (s.h.core.procs.liveCount(id) !== 0) {
      console.error('CHECKOUT_STOP_LIVE_PROCESSES', JSON.stringify({
        leftover, platform: process.platform,
        stopped: { pid: partial!.proc.pid, exitCode: partial!.proc.exitCode, signalCode: partial!.proc.signalCode },
        live: s.h.core.procs.liveOf(id).map(record => ({
          ...record, runningSince: s.h.core.procs.platform.runningSince(record.pid),
        })),
      }));
    }
    // Wrapper exit precedes native descendant events; wait for registry retirement.
    const waitingAt = performance.now();
    await s.h.core.procs.waitForExit(id);
    console.error('CHECKOUT_REGISTRY_RETIRED', JSON.stringify({ leftover, ms: performance.now() - started,
      waitedMs: performance.now() - waitingAt, live: s.h.core.procs.liveCount(id) }));
    expect(s.h.core.procs.liveCount(id)).toBe(0);
    if (leftover === 'index lock') expect(existsSync(git(path, 'rev-parse', '--git-path', 'index') + '.lock')).toBe(indexLockedAtStop);
    // Files created while preparation was paused must survive the recovery too.
    if (!noFolder) {
      writeFileSync(join(path, 'first.txt'), 'useful edit before recovery\n');
      writeFileSync(join(path, 'untracked.txt'), 'preserve this note\n');
    }
    if (leftover === 'partial checkout') {
      git(path, 'read-tree', 'HEAD');
      git(path, 'add', 'first.txt');
    }
    if (leftover === 'index lock') writeFileSync(release, 'finish the next checkout');
    if (leftover === 'absent ref') {
      // Recovery owns the durable base, even when the parent moved in the meantime.
      git(s.repo, 'commit', '-q', '--allow-empty', '-m', 'parent moved during Stop');
      expect(git(s.repo, 'rev-parse', 'HEAD')).not.toBe(base);
      expect(s.h.core.delegation.worktrees.get(id)).toMatchObject({ state: 'pending', base });
    }
    if (leftover === 'foreign index lock') {
      const lock = git(path, 'rev-parse', '--git-path', 'index') + '.lock';
      foreignLock = { path: lock, fd: openSync(lock, 'wx') };
      writeFileSync(foreignLock.fd, 'an active foreign index writer\n');
    }
    let foreign: string | undefined;
    if (leftover === 'foreign ref') {
      git(s.repo, 'commit', '-q', '--allow-empty', '-m', 'another actor owns this commit');
      foreign = git(s.repo, 'rev-parse', 'HEAD');
      git(s.repo, 'update-ref', '-m', 'foreign replacement', `refs/heads/${branch}`, foreign, base);
    }
    await s.client.call('delegation.send', { threadId: s.threadId, toThreadId: id, text: 'Complete the checkout and continue', requestId: 'resume-checkout' });
    await waitFor(() => s.results().length === 2, SLOW_GIT_MS);
    const next = s.h.core.journal.listTurns(id).at(-1)!;
    if (foreignLock) {
      expect(next.status).toBe('error');
      expect(next.error).toContain('lock');
      expect(filesAtDriver).toEqual([]);
      expect(readFileSync(foreignLock.path, 'utf8')).toBe('an active foreign index writer\n');
      expect(existsSync(git(path, 'rev-parse', '--git-path', 'index'))).toBe(false);
    } else if (foreign) {
      expect(next.status).toBe('error');
      expect(next.error).toContain('expected a branch reserved by');
      expect(filesAtDriver).toEqual([]);
      expect(git(s.repo, 'rev-parse', `refs/heads/${branch}`)).toBe(foreign);
      expect(readFileSync(join(path, 'first.txt'), 'utf8')).toBe('useful edit before recovery\n');
    } else {
      expect(next).toMatchObject({ status: 'done', error: null });
      const expectedFiles = [[noFolder ? 'first tracked file\n' : 'useful edit before recovery\n', 'second tracked file\n']];
      if (process.platform === 'win32' || JSON.stringify(filesAtDriver) !== JSON.stringify(expectedFiles)) {
        console.error('CHECKOUT_CONTENT_BYTES', JSON.stringify({
          leftover, platform: process.platform,
          actualHex: filesAtDriver.map(files => files.map(text => Buffer.from(text).toString('hex'))),
          expectedHex: expectedFiles.map(files => files.map(text => Buffer.from(text).toString('hex'))),
          autocrlf: git(path, 'config', '--get', '--default', 'unset', 'core.autocrlf'),
          eol: git(path, 'config', '--get', '--default', 'unset', 'core.eol'),
          attributes: git(path, 'check-attr', 'text', 'eol', '--', 'first.txt', 'nested/second.txt'),
        }));
      }
      expect(filesAtDriver).toEqual(expectedFiles);
      expect(git(path, 'rev-parse', 'HEAD')).toBe(base);
      expect(s.h.core.delegation.worktrees.get(id)).toMatchObject({ state: 'kept', base, dirty: true });
    }
    if (leftover === 'partial checkout') expect(git(path, 'show', ':first.txt')).toBe('useful edit before recovery');
    if (!noFolder) expect(readFileSync(join(path, 'untracked.txt'), 'utf8')).toBe('preserve this note\n');
  } finally {
    writeFileSync(release, 'finish');
    if (foreignLock) { closeSync(foreignLock.fd); unlinkSync(foreignLock.path); }
    await partial?.exited;
    await waitFor(() => s.h.core.scheduler.state().running.length === 0, SLOW_GIT_MS);
    checkpoints.mockRestore(); intercepted.mockRestore(); piped.mockRestore(); forcedStop.mockRestore();
    libc?.close();
  }
}, 90_000);
