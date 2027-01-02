import { closeSync, existsSync, fstatSync, mkdirSync, openSync, readdirSync, readFileSync, readlinkSync, realpathSync, renameSync, rmSync, rmdirSync, symlinkSync, utimesSync, writeFileSync, writeSync } from 'node:fs';
import * as fs from 'node:fs';
import * as promisedFs from 'node:fs/promises';
import { basename, dirname, join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { afterEach, beforeEach, describe, expect, spyOn, test } from 'bun:test';
import type { ThreadSummary } from '@boite/contracts';
import { assertAllowed } from '../src/access.ts';
import { runCli } from '../src/cli.ts';
import { keyOf } from '../src/checkouts.ts';
import { realKey, restoreInterruptedCheckout } from '../src/checkout-removal.ts';
import { finishCheckoutRecovery } from '../src/checkout-recovery.ts';
import { Journal } from '../src/journal.ts';
import { WorktreeCleanup } from '../src/worktree-cleanup.ts';
import { worktreeRoot } from '../src/worktree.ts';
import { startTestCore, type TestCore } from './harness.ts';
import type { CoreClient } from '../src/client.ts';
import { rejection } from './settle.ts';

let harness: TestCore;
let client: CoreClient;
let cleanup: WorktreeCleanup;
let restoreSpawn: (() => void) | undefined;

beforeEach(async () => {
  harness = await startTestCore();
  client = await harness.connect();
  // The core's own pass waits five minutes; the test runs one with no grace.
  cleanup = new WorktreeCleanup(harness.core, { graceMs: 0, startDelayMs: 3_600_000 });
});

afterEach(async () => {
  restoreSpawn?.();
  restoreSpawn = undefined;
  await cleanup.close();
  await harness.stop();
});

const FIXTURE_GIT_ENV = {
  ...process.env,
  GIT_AUTHOR_NAME: 'boite test',
  GIT_AUTHOR_EMAIL: 'test@boite.invalid',
  GIT_COMMITTER_NAME: 'boite test',
  GIT_COMMITTER_EMAIL: 'test@boite.invalid',
};

function gitResult(cwd: string, args: string[], indexFile?: string) {
  const env = indexFile === undefined ? FIXTURE_GIT_ENV : { ...FIXTURE_GIT_ENV, GIT_INDEX_FILE: indexFile };
  const run = Bun.spawnSync({ cmd: ['git', ...args], cwd, env, stdout: 'pipe', stderr: 'pipe', windowsHide: true });
  return { code: run.exitCode ?? -1, stdout: run.stdout.toString(), stderr: run.stderr.toString() };
}

function git(cwd: string, ...args: string[]): string {
  const result = gitResult(cwd, args);
  if (result.code !== 0) throw new Error(`git ${args.join(' ')} failed: ${result.stderr}`);
  return result.stdout.trim();
}

async function repoProject(): Promise<{ id: string; path: string }> {
  const path = join(harness.dataDir, 'repo');
  mkdirSync(path, { recursive: true });
  git(path, 'init', '-q', '-b', 'main');
  git(path, 'config', 'core.autocrlf', 'false');
  writeFileSync(join(path, 'README.md'), 'hello\n');
  git(path, 'add', 'README.md');
  git(path, 'commit', '-q', '-m', 'init');
  git(path, 'remote', 'add', 'origin', 'https://github.com/example/repo.git');
  return client.call('projects.add', { path, name: 'repo' });
}

async function worktreeThread(project: { id: string }, title: string): Promise<ThreadSummary> {
  const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'echo');
  if (account === undefined) throw new Error('no echo account');
  return client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title, worktree: {} });
}

/** A commit only this worktree's branch has, as an agent's work before a squash merge. */
function commitWork(cwd: string): string {
  writeFileSync(join(cwd, 'work.txt'), 'done\n');
  git(cwd, 'add', 'work.txt');
  git(cwd, 'commit', '-q', '-m', 'work');
  return git(cwd, 'rev-parse', 'HEAD');
}

/** Dates the worktree's `.git` file and its admin folder's HEAD, index and HEAD log two hours back. */
function ageGitFiles(cwd: string): void {
  const old = (Date.now() - 2 * 3_600_000) / 1000;
  const admin = git(cwd, 'rev-parse', '--absolute-git-dir');
  for (const path of [join(cwd, '.git'), join(admin, 'HEAD'), join(admin, 'index'), join(admin, 'logs', 'HEAD')]) {
    if (existsSync(path)) utimesSync(path, old, old);
  }
}

function branches(project: { path: string }): string[] {
  return git(project.path, 'branch', '--format=%(refname:short)').split('\n').filter(Boolean);
}

/** The `git worktree list --porcelain` record of the worktree on `branch`. */
function registration(project: { path: string }, branch: string): string | undefined {
  return git(project.path, 'worktree', 'list', '--porcelain').split('\n\n').find((record) => record.includes(`branch refs/heads/${branch}\n`) || record.endsWith(`branch refs/heads/${branch}`));
}

async function summary(threadId: string): Promise<ThreadSummary> {
  const found = (await client.call('threads.list', { includeArchived: true })).find((thread) => thread.id === threadId);
  if (found === undefined) throw new Error(`${threadId} not listed`);
  return found;
}

/** `gh pr list` answers this merged pull request for any branch it is asked about. */
function mergedPullRequest(branch: string, sha: string, during?: () => void): { calls: () => number } {
  let calls = 0;
  const spawn = harness.core.procs.spawn.bind(harness.core.procs);
  const replacement = spyOn(harness.core.procs, 'spawn').mockImplementation((scope, command, args, options) => {
    if (command !== 'gh') return spawn(scope, command, args, options);
    calls++;
    during?.();
    const pr = { number: 12, url: 'https://github.com/example/repo/pull/12', state: 'MERGED', headRefName: branch, headRefOid: sha, headRepository: { name: 'repo' }, headRepositoryOwner: { login: 'example' }, isCrossRepository: false, mergedAt: '2026-10-15T10:00:00Z' };
    return spawn(scope, process.execPath, ['-e', `console.log(${JSON.stringify(JSON.stringify([pr]))})`], options);
  });
  restoreSpawn = () => replacement.mockRestore();
  return { calls: () => calls };
}

describe('settled worktree cleanup', () => {
  test('a repository without a worktree folder needs no background git listing', async () => {
    await repoProject();
    const listed = spyOn(cleanup.sweep, 'listed');
    try {
      await cleanup.run();
      expect(listed).not.toHaveBeenCalled();
    } finally {
      listed.mockRestore();
    }
  });

  test('keeps a Done conversation checkout until its prompt finishes, even with no tracked process', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Finishing in Done');
    const sha = commitWork(thread.cwd);
    mergedPullRequest(thread.branch!, sha);
    const journal = harness.core.journal;
    journal.putThread({ ...journal.getThread(thread.id)!, archived: true, archivedAt: 1, doneAt: 1, status: 'running' });
    expect(harness.core.procs.liveCount(thread.id)).toBe(0);
    expect(await cleanup.run()).toEqual([]);
    expect(existsSync(thread.cwd)).toBe(true);
    journal.putThread({ ...journal.getThread(thread.id)!, status: 'idle' });
    expect(await cleanup.run()).toEqual([expect.objectContaining({ projectId: project.id, branch: thread.branch, reason: 'pr-merged' })]);
    expect(existsSync(thread.cwd)).toBe(false);
  });

  test('keeps a worktree whose conversation is restored while the merge proof is read', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Restored meanwhile');
    const sha = commitWork(thread.cwd);
    await client.call('threads.archive', { threadId: thread.id });
    const gh = mergedPullRequest(thread.branch!, sha, () => harness.core.journal.putThread({ ...harness.core.journal.getThread(thread.id)!, archived: false }));
    expect(await cleanup.run()).toEqual([]);
    expect(gh.calls()).toBeGreaterThan(0);
    expect(existsSync(thread.cwd)).toBe(true);
  });

  test('removes an archived thread\'s clean worktree with its branch, and the restored thread says so', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Settled');
    await client.call('threads.archive', { threadId: thread.id });

    const removed = await cleanup.run();
    expect(removed).toEqual([expect.objectContaining({ path: expect.any(String), reason: 'clean', branch: thread.branch, branchDeleted: true })]);
    expect(existsSync(thread.cwd)).toBe(false);
    if (process.platform !== 'darwin') {
      expect(readdirSync(dirname(thread.cwd)).filter(name => name.startsWith('.boite-removing-'))).toEqual([]);
      expect(await client.call('worktrees.recoveries', {})).toEqual([]);
    }
    expect(branches(project)).toEqual(['main']);
    expect((await summary(thread.id)).worktreeRemoved).toMatchObject({ path: thread.cwd, reason: 'clean', branch: thread.branch, branchDeleted: true });

    const restored = await client.call('threads.archive', { threadId: thread.id, archived: false });
    expect(restored.worktreeRemoved).toMatchObject({ path: thread.cwd, reason: 'clean' });
    expect((await rejection(client.call('turns.start', { threadId: thread.id, prompt: 'still there?' }))).reason).toMatchObject({
      rpc: { message: expect.stringContaining(thread.cwd) },
    });
  });

  test('a squash-merged head goes with its branch once the merged pull request names that exact commit', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Squashed');
    const sha = commitWork(thread.cwd);
    const branch = git(thread.cwd, 'branch', '--show-current');
    await client.call('threads.archive', { threadId: thread.id });
    const gh = mergedPullRequest(branch, sha);

    expect(await cleanup.run()).toEqual([expect.objectContaining({ reason: 'pr-merged', branch, branchDeleted: true })]);
    expect(gh.calls()).toBeGreaterThan(0);
    expect(existsSync(thread.cwd)).toBe(false);
    expect(branches(project)).toEqual(['main']);
    expect((await summary(thread.id)).worktreeRemoved).toMatchObject({ reason: 'pr-merged', pullRequest: { number: 12, url: 'https://github.com/example/repo/pull/12' } });
  });

  test('retires an unmerged head when the merged pull request names another commit: the branch stays and the next message restores it', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Moved on');
    const merged = commitWork(thread.cwd);
    writeFileSync(join(thread.cwd, 'later.txt'), 'after the merge\n');
    git(thread.cwd, 'add', 'later.txt');
    git(thread.cwd, 'commit', '-q', '-m', 'later');
    const later = git(thread.cwd, 'rev-parse', 'HEAD');
    await client.call('threads.archive', { threadId: thread.id });
    mergedPullRequest(git(thread.cwd, 'branch', '--show-current'), merged);

    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, branchDeleted: false, branchKept: true })]);
    expect(existsSync(thread.cwd)).toBe(false);
    expect(git(project.path, 'rev-parse', thread.branch!)).toBe(later);
    // No notice: nothing was lost, so nothing stands in the way of the next message.
    expect((await summary(thread.id)).worktreeRemoved ?? null).toBeNull();
    await client.call('threads.archive', { threadId: thread.id, archived: false });
    await client.call('turns.start', { threadId: thread.id, prompt: 'back to it' });
    expect(readFileSync(join(thread.cwd, 'later.txt'), 'utf8')).toBe('after the merge\n');
    expect(git(thread.cwd, 'branch', '--show-current')).toBe(thread.branch!);
  });

  test('keeps a live thread\'s worktree, a fresh archive, a dirty one and a project that turned it off; retires an unproved one', async () => {
    const project = await repoProject();
    const live = await worktreeThread(project, 'Live');
    const dirty = await worktreeThread(project, 'Dirty');
    writeFileSync(join(dirty.cwd, 'notes.txt'), 'unsaved\n');
    const unproved = await worktreeThread(project, 'Unproved');
    commitWork(unproved.cwd);
    const fresh = await worktreeThread(project, 'Fresh');
    for (const thread of [dirty, unproved, fresh]) await client.call('threads.archive', { threadId: thread.id });
    // A fresh archive waits out the grace; every other one here has none.
    const graceful = new WorktreeCleanup(harness.core, { graceMs: 3_600_000, startDelayMs: 3_600_000 });
    expect(await graceful.run()).toEqual([]);
    await graceful.close();

    // No gh: an unmerged head without a proof loses its folder, never its branch.
    const ran = await cleanup.run();
    expect(ran.map((entry) => [entry.branch, entry.branchKept]).sort()).toEqual([[fresh.branch, false], [unproved.branch, true]].sort());
    for (const thread of [live, dirty]) expect(existsSync(thread.cwd)).toBe(true);
    expect(existsSync(unproved.cwd)).toBe(false);
    expect(branches(project)).toContain(unproved.branch!);

    const off = await worktreeThread(project, 'Off');
    await client.call('threads.archive', { threadId: off.id });
    const updated = await client.call('projects.setAutoRemoveWorktrees', { projectId: project.id, enabled: false });
    expect(updated.autoRemoveWorktrees).toBe(false);
    expect(await cleanup.run()).toEqual([]);
    expect(existsSync(off.cwd)).toBe(true);
  });

  test.each([false, true])('keeps ignored files in archived worktrees when any local file keeps one, written at removal: %s', async late => {
    const project = await repoProject();
    await client.call('settings.set', { storageCleanup: { worktreeKeepWhen: 'any-local-files' } });
    writeFileSync(join(project.path, '.gitignore'), 'notes.txt\n');
    git(project.path, 'add', '.gitignore');
    git(project.path, 'commit', '-qm', 'ignore notes');
    const thread = await worktreeThread(project, 'Ignored notes');
    const note = join(thread.cwd, 'notes.txt');
    if (!late) writeFileSync(note, 'keep me');
    if (late) {
      const checkout = keyOf(realpathSync.native(thread.cwd));
      const spawn = harness.core.procs.spawn.bind(harness.core.procs);
      const removing = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
        if (command === 'git' && args[0] === 'worktree' && (args[1] === 'move' || args[1] === 'remove')) {
          const location = args.at(args[1] === 'move' ? -2 : -1);
          if (location && existsSync(location) && keyOf(realpathSync.native(location)) === checkout) writeFileSync(note, 'keep me');
        }
        return spawn(id, command, args, options);
      });
      restoreSpawn = () => removing.mockRestore();
    }
    await client.call('threads.archive', { threadId: thread.id });
    expect(await cleanup.run()).toEqual([]);
    expect(readFileSync(note, 'utf8')).toBe('keep me');
    expect(branches(project)).toContain(thread.branch!);
  });

  test.skipIf(process.platform === 'win32')('keeps a tracked write through an open handle after the last status', async () => {
    const project = await repoProject();
    writeFileSync(join(project.path, 'unchanged.txt'), 'tracked content\n');
    writeFileSync(join(project.path, 'open.txt'), 'before\n');
    git(project.path, 'add', 'unchanged.txt', 'open.txt');
    git(project.path, 'commit', '-qm', 'add another file');
    const thread = await worktreeThread(project, 'Late tracked write');
    const checkout = realpathSync.native(thread.cwd);
    const commit = git(thread.cwd, 'rev-parse', 'HEAD');
    await client.call('threads.archive', { threadId: thread.id });
    const fd = openSync(join(thread.cwd, 'README.md'), 'a');
    const stillOpen = openSync(join(thread.cwd, 'open.txt'), 'a');
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    let saved: string | undefined;
    const removing = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      if (command === 'git' && args[0] === 'worktree' && args[1] === 'remove') {
        saved = join(dirname(args[2]!), 'saved');
        writeSync(fd, 'late edit\n');
      }
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => removing.mockRestore();
    const log = spyOn(harness.core, 'log');
    try {
      expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch })]);
      expect(saved).toBeDefined();
      expect(existsSync(thread.cwd)).toBe(false);
      expect(fstatSync(fd).nlink).toBeGreaterThan(0);
      expect(readFileSync(join(saved!, 'README.md'), 'utf8')).toBe('hello\nlate edit\n');
      expect(log.mock.calls.some(([, message]) => message.includes(saved!))).toBe(true);
      // This descriptor was unchanged through both statuses and Git's removal.
      writeSync(stillOpen, 'written after cleanup returned\n');
      expect(readFileSync(join(saved!, 'open.txt'), 'utf8')).toBe('before\nwritten after cleanup returned\n');
      expect(existsSync(join(saved!, '.git'))).toBe(false);
      if (process.platform === 'linux') expect(readdirSync(saved!).sort()).toEqual(['README.md', 'open.txt']);
      expect(JSON.parse(readFileSync(join(dirname(saved!), 'recovery.json'), 'utf8'))).toMatchObject({ path: checkout, commit });
    } finally {
      log.mockRestore();
      closeSync(fd);
      closeSync(stillOpen);
    }
  });

  test.skipIf(process.platform !== 'linux').each([false, true])('keeps an atomic save at compaction unlink (symlink=%s)', async symlink => {
    const project = await repoProject();
    const name = symlink ? 'link' : 'README.md';
    if (symlink) {
      symlinkSync('README.md', join(project.path, name));
      git(project.path, 'add', name);
      git(project.path, 'commit', '-qm', 'add link');
    }
    const saved = join(harness.dataDir, 'atomic-save', 'saved');
    mkdirSync(saved, { recursive: true });
    const path = join(saved, name);
    if (symlink) symlinkSync('README.md', path);
    else writeFileSync(path, 'hello\n');
    const replacement = join(dirname(saved), 'replacement');
    if (symlink) symlinkSync('late-target', replacement);
    else writeFileSync(replacement, 'late save\n');
    const unlink = fs.unlinkSync;
    let injected = false;
    const intercept = spyOn(fs, 'unlinkSync').mockImplementation(candidate => {
      if (typeof candidate === 'string' && basename(candidate) === name && !injected) {
        renameSync(replacement, path);
        injected = true;
      }
      return unlink(candidate);
    });
    try {
      await finishCheckoutRecovery(harness.core, { path: project.path, commit: git(project.path, 'rev-parse', 'HEAD'), recoveryPath: saved },
        async (args, index) => gitResult(project.path, args, index));
      expect(injected).toBe(true);
      expect(existsSync(saved)).toBe(true);
      expect(symlink ? readlinkSync(path) : readFileSync(path, 'utf8')).toBe(symlink ? 'late-target' : 'late save\n');
    } finally { intercept.mockRestore(); }
  });

  test.skipIf(process.platform !== 'linux')('compacts clean CRLF and keeps files requiring external Git filters', async () => {
    const project = await repoProject();
    writeFileSync(join(project.path, '.gitattributes'), '*.txt text eol=crlf\n*.fixture filter=recovery\n');
    git(project.path, 'config', 'filter.recovery.clean', 'tr a-z A-Z');
    git(project.path, 'config', 'filter.recovery.smudge', 'tr A-Z a-z');
    writeFileSync(join(project.path, 'doc.txt'), 'one\ntwo\n');
    writeFileSync(join(project.path, 'doc.fixture'), 'TEXT\n');
    git(project.path, 'add', '.');
    git(project.path, 'commit', '-qm', 'attributes');
    const thread = await worktreeThread(project, 'Clean conversions');
    const checkout = realpathSync.native(thread.cwd);
    const commit = git(thread.cwd, 'rev-parse', 'HEAD');
    expect(readFileSync(join(thread.cwd, 'doc.txt'), 'utf8')).toBe('one\r\ntwo\r\n');
    expect(readFileSync(join(thread.cwd, 'doc.fixture'), 'utf8')).toBe('text\n');
    expect(git(thread.cwd, 'status', '--porcelain')).toBe('');
    // The current repository tree must not supply the removed checkout's attributes.
    writeFileSync(join(project.path, '.gitattributes'), '*.txt -text\n*.fixture -filter\n');
    await client.call('threads.archive', { threadId: thread.id });
    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch })]);
    const [recovery] = await client.call('worktrees.recoveries', {});
    expect(recovery).toEqual({ path: checkout, commit, recoveryPath: expect.any(String) });
    expect(readdirSync(recovery!.recoveryPath)).toEqual(['doc.fixture']);
    expect(readFileSync(join(recovery!.recoveryPath, 'doc.fixture'), 'utf8')).toBe('text\n');
    expect(readdirSync(dirname(thread.cwd)).filter(name => name.startsWith('.boite-removing-'))).toEqual([basename(dirname(recovery!.recoveryPath))]);
  });

  test.skipIf(process.platform === 'darwin')('leaves no copy of a clean checkout when Git can write only inside the repository', async () => {
    const project = await repoProject();
    writeFileSync(join(project.path, '.gitattributes'), '*.txt text eol=crlf\n');
    writeFileSync(join(project.path, 'doc.txt'), 'one\ntwo\n');
    git(project.path, 'add', '.');
    git(project.path, 'commit', '-qm', 'attributes');
    const temporary = join(project.path, '.boite', 'worktrees', '.boite-removing-confined');
    const saved = join(temporary, 'saved');
    mkdirSync(saved, { recursive: true });
    for (const [name, text] of [['.gitattributes', '*.txt text eol=crlf\n'], ['README.md', 'hello\n'], ['doc.txt', 'one\r\ntwo\r\n']] as const) writeFileSync(join(saved, name), text);
    const root = realpathSync.native(project.path);
    await finishCheckoutRecovery(harness.core, { path: join(root, 'gone'), commit: git(project.path, 'rev-parse', 'HEAD'), recoveryPath: saved }, async (args, index) => {
      // A sandboxed Git sees the repository and nothing of the system's temporary folder.
      if (index !== undefined && !index.startsWith(root)) return { code: 128, stdout: '', stderr: `fatal: Unable to create '${index}.lock': Permission denied\n` };
      return gitResult(project.path, args, index);
    });
    expect(existsSync(temporary)).toBe(false);
    expect(await client.call('worktrees.recoveries', {})).toEqual([]);
  });

  test.skipIf(process.platform === 'darwin')('finishes a cleanup that stopped during its Git comparison', async () => {
    const project = await repoProject();
    writeFileSync(join(project.path, '.gitattributes'), '*.txt text eol=crlf\n');
    writeFileSync(join(project.path, 'doc.txt'), 'one\ntwo\n');
    git(project.path, 'add', '.');
    git(project.path, 'commit', '-qm', 'attributes');
    const commit = git(project.path, 'rev-parse', 'HEAD');
    const run = async (args: string[], index?: string) => gitResult(project.path, args, index);
    const recovery = (name: string) => ({ path: join(project.path, 'gone'), commit, recoveryPath: join(harness.dataDir, name, 'saved') });
    const stopped = recovery('.boite-removing-stopped');
    mkdirSync(stopped.recoveryPath, { recursive: true });
    writeFileSync(join(stopped.recoveryPath, 'doc.txt'), 'one\r\ntwo\r\n');
    let folder: string | undefined;
    await finishCheckoutRecovery(harness.core, stopped, async (args, index) => {
      if (index !== undefined) folder = basename(dirname(index));
      return run(args, index);
    });
    expect(folder).toBeDefined();
    // What a process killed there leaves: its lock, and the file it was comparing, captured or already gone.
    for (const captured of [true, false]) {
      const next = recovery(`.boite-removing-again-${captured}`);
      const temporary = dirname(next.recoveryPath);
      mkdirSync(join(temporary, folder!), { recursive: true });
      writeFileSync(join(temporary, folder!, 'index.lock'), '');
      const capture = join(next.recoveryPath, '.boite-compacting-stopped');
      if (captured) {
        mkdirSync(capture, { recursive: true });
        for (const path of [join(capture, 'doc.txt'), join(next.recoveryPath, 'doc.txt')]) writeFileSync(path, 'one\r\ntwo\r\n');
      }
      await finishCheckoutRecovery(harness.core, next, run);
      expect(existsSync(temporary) ? readdirSync(temporary).sort() : []).toEqual(captured ? ['recovery.json', 'saved'] : []);
      if (captured) expect(readdirSync(next.recoveryPath)).toEqual([basename(capture)]);
    }
  });

  test.skipIf(process.platform === 'darwin')('finishes a cleanup whose comparison folder another process holds', async () => {
    const project = await repoProject();
    writeFileSync(join(project.path, '.gitattributes'), '*.txt text eol=crlf\n');
    writeFileSync(join(project.path, 'doc.txt'), 'one\ntwo\n');
    git(project.path, 'add', '.');
    git(project.path, 'commit', '-qm', 'attributes');
    const saved = join(harness.dataDir, '.boite-removing-held', 'saved');
    mkdirSync(saved, { recursive: true });
    writeFileSync(join(saved, 'doc.txt'), 'one\r\ntwo\r\n');
    let folder: string | undefined;
    const remove = promisedFs.rm;
    const held = spyOn(promisedFs, 'rm').mockImplementation(async (path, options) => {
      if (folder !== undefined && path === folder) throw Object.assign(new Error('held'), { code: 'EACCES' });
      return remove(path, options);
    });
    try {
      await finishCheckoutRecovery(harness.core, { path: join(project.path, 'gone'), commit: git(project.path, 'rev-parse', 'HEAD'), recoveryPath: saved }, async (args, index) => {
        if (index !== undefined) folder = dirname(index);
        return gitResult(project.path, args, index);
      });
    } finally { held.mockRestore(); }
    expect(readdirSync(dirname(saved))).toEqual([basename(folder!)]);
    expect(await client.call('worktrees.recoveries', {})).toEqual([]);
  });

  // A repository missing one object still proves the others. A damaged one proves nothing.
  test.skipIf(process.platform === 'darwin').each([['lost', ['doc.txt']], ['damaged', ['README.md', 'doc.txt']]] as const)('keeps the last copy of a file whose committed content is %s', async (state, kept) => {
    const project = await repoProject();
    writeFileSync(join(project.path, 'doc.txt'), 'the only copy\n');
    git(project.path, 'add', '.');
    git(project.path, 'commit', '-qm', 'doc');
    const blob = git(project.path, 'rev-parse', 'HEAD:doc.txt');
    const saved = join(harness.dataDir, '.boite-removing-lost', 'saved');
    mkdirSync(saved, { recursive: true });
    for (const name of ['README.md', 'doc.txt']) writeFileSync(join(saved, name), readFileSync(join(project.path, name)));
    const object = join(project.path, '.git', 'objects', blob.slice(0, 2), blob.slice(2));
    rmSync(object, { force: true });
    if (state === 'damaged') writeFileSync(object, '');
    await finishCheckoutRecovery(harness.core, { path: join(project.path, 'gone'), commit: git(project.path, 'rev-parse', 'HEAD'), recoveryPath: saved },
      async (args, index) => gitResult(project.path, args, index));
    expect(readdirSync(saved).sort()).toEqual([...kept]);
    expect(readFileSync(join(saved, 'doc.txt'), 'utf8')).toBe('the only copy\n');
  });

  test.skipIf(process.platform === 'darwin')('compares an unchanged checkout without a Git process per file', async () => {
    const project = await repoProject();
    const temporary = join(harness.dataDir, '.boite-removing-unchanged');
    const saved = join(temporary, 'saved');
    for (let i = 0; i < 12; i++) {
      const name = join('src', `part-${i % 3}`, `file-${i}.ts`);
      for (const root of [project.path, saved]) {
        mkdirSync(dirname(join(root, name)), { recursive: true });
        writeFileSync(join(root, name), `export const value = ${i};\n`);
      }
    }
    git(project.path, 'add', '.');
    git(project.path, 'commit', '-qm', 'sources');
    const commands: string[][] = [];
    await finishCheckoutRecovery(harness.core, { path: join(project.path, 'gone'), commit: git(project.path, 'rev-parse', 'HEAD'), recoveryPath: saved }, async (args, index) => {
      commands.push(args);
      return gitResult(project.path, args, index);
    });
    expect(existsSync(temporary)).toBe(false);
    expect(commands.map(args => args[1])).toEqual(['ls-tree', 'rev-list']);
  });

  test.skipIf(process.platform !== 'linux').each(['fixed', 'directory-dependent'])('keeps a late save that the %s Git filter maps to the original blob', async filter => {
    const project = await repoProject();
    writeFileSync(join(project.path, '.gitattributes'), '*.fixture filter=recovery\n');
    git(project.path, 'config', 'filter.recovery.clean', 'tr a-z A-Z');
    git(project.path, 'config', 'filter.recovery.smudge', filter === 'fixed' ? 'tr A-Z a-z'
      : 'case "$PWD" in */boite-recovery-git/checkout) cat >/dev/null; printf "TeXt\\n";; *) tr A-Z a-z;; esac');
    writeFileSync(join(project.path, 'doc.fixture'), 'TEXT\n');
    git(project.path, 'add', '.');
    git(project.path, 'commit', '-qm', 'attributes');
    const thread = await worktreeThread(project, 'Late filtered save');
    const checkout = realpathSync.native(thread.cwd);
    const commit = git(thread.cwd, 'rev-parse', 'HEAD');
    expect(readFileSync(join(thread.cwd, 'doc.fixture'), 'utf8')).toBe('text\n');
    await client.call('threads.archive', { threadId: thread.id });

    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    let saved: string | undefined;
    const removing = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      if (command === 'git' && args[0] === 'worktree' && args[1] === 'remove') {
        saved = join(dirname(args[2]!), 'saved');
        const replacement = join(dirname(saved), 'replacement');
        writeFileSync(replacement, 'TeXt\n');
        renameSync(replacement, join(saved, 'doc.fixture'));
      }
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => removing.mockRestore();

    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch })]);
    expect(saved).toBeDefined();
    expect(existsSync(thread.cwd)).toBe(false);
    expect(await client.call('worktrees.recoveries', {})).toEqual([{ path: checkout, commit, recoveryPath: saved! }]);
    expect(readFileSync(join(saved!, 'doc.fixture'), 'utf8')).toBe('TeXt\n');
    expect(readdirSync(saved!)).toEqual(['doc.fixture']);
    git(project.path, 'worktree', 'add', '--detach', thread.cwd, commit);
    expect(readFileSync(join(thread.cwd, 'doc.fixture'), 'utf8')).toBe('text\n');
  });

  test('keeps the captured edit when its public name is published again', async () => {
    const project = await repoProject();
    const saved = join(harness.dataDir, 'captured-edit', 'saved');
    mkdirSync(saved, { recursive: true });
    const path = join(saved, 'README.md');
    writeFileSync(path, 'captured edit\n');
    const physicalPath = realpathSync.native(path);
    const rename = fs.renameSync;
    let captured: string | undefined;
    const intercept = spyOn(fs, 'renameSync').mockImplementation((from, to) => {
      rename(from, to);
      if (from === physicalPath && typeof to === 'string') {
        captured = to;
        writeFileSync(path, 'published again\n');
      }
    });
    try {
      await finishCheckoutRecovery(harness.core, { path: project.path, commit: git(project.path, 'rev-parse', 'HEAD'), recoveryPath: saved },
        async (args, index) => gitResult(project.path, args, index));
      expect(captured).toBeDefined();
      expect(readFileSync(captured!, 'utf8')).toBe('captured edit\n');
      expect(readFileSync(path, 'utf8')).toBe('published again\n');
    } finally { intercept.mockRestore(); }
  });

  test('detaches a recovery when a completed Git removal was interrupted', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Interrupted removal');
    const path = thread.cwd;
    const parent = dirname(path);
    const temporary = join(parent, '.boite-removing-interrupted');
    const staged = join(temporary, 'checkout');
    const saved = join(temporary, 'saved');
    const admin = await realKey(git(path, 'rev-parse', '--absolute-git-dir'));
    const commit = git(path, 'rev-parse', 'HEAD');
    mkdirSync(saved, { recursive: true });
    git(project.path, 'worktree', 'move', path, staged);
    for (const name of ['.git', 'README.md']) renameSync(join(staged, name), join(saved, name));
    rmdirSync(staged);
    git(project.path, 'worktree', 'remove', staged);
    writeFileSync(join(saved, 'notes.txt'), 'untracked recovery\n');
    const projectRow = harness.core.projects.require(project.id);
    const key = `checkout-removal:${await realKey(path)}`;
    harness.core.journal.setSetting(key, { path, staged, admin, commit });

    // Git can now reuse the old administrative directory for another checkout.
    git(project.path, 'worktree', 'add', '--detach', path);
    await restoreInterruptedCheckout(harness.core, projectRow, path, thread.branch!, async (args, index) => gitResult(project.path, args, index));
    expect(existsSync(join(saved, '.git'))).toBe(false);
    if (process.platform !== 'darwin') expect(readdirSync(saved)).toEqual(['notes.txt']);
    expect(readFileSync(join(saved, 'notes.txt'), 'utf8')).toBe('untracked recovery\n');
    const recovery = { path, commit, recoveryPath: saved };
    expect(JSON.parse(readFileSync(join(temporary, 'recovery.json'), 'utf8'))).toMatchObject(recovery);
    expect(harness.core.journal.getSetting(key)).toBeUndefined();
    const reopened = new Journal(join(harness.dataDir, 'journal.db'));
    try { expect(reopened.getSetting('checkout-recoveries')).toEqual([recovery]); }
    finally { reopened.close(); }
    let output = '';
    const cli = await runCli(['projects', 'recoveries', '--core', harness.url, '--json'], {
      cwd: project.path, env: { BOITE_TOKEN: harness.token }, out: text => { output += text; }, err: text => { throw new Error(text); },
    });
    expect(cli).toBe(0);
    expect(JSON.parse(output)).toEqual([recovery]);
    rmSync(saved, { recursive: true });
    expect(await client.call('worktrees.recoveries', {})).toEqual([]);
    expect(harness.core.journal.getSetting('checkout-recoveries') ?? []).toEqual([]);
  });

  test.skipIf(process.platform === 'darwin')('reopening a checkout whose cleanup stopped leaves what the project has staged', async () => {
    const project = await repoProject();
    writeFileSync(join(project.path, '.gitattributes'), '*.txt text eol=crlf\n');
    writeFileSync(join(project.path, 'doc.txt'), 'one\ntwo\n');
    git(project.path, 'add', '.');
    git(project.path, 'commit', '-qm', 'attributes');
    const thread = await worktreeThread(project, 'Interrupted removal');
    const path = thread.cwd;
    const temporary = join(dirname(path), '.boite-removing-interrupted');
    const staged = join(temporary, 'checkout');
    const saved = join(temporary, 'saved');
    const admin = await realKey(git(path, 'rev-parse', '--absolute-git-dir'));
    const commit = git(path, 'rev-parse', 'HEAD');
    mkdirSync(saved, { recursive: true });
    git(project.path, 'worktree', 'move', path, staged);
    for (const name of ['.gitattributes', 'README.md', 'doc.txt']) renameSync(join(staged, name), join(saved, name));
    renameSync(join(staged, '.git'), join(temporary, 'git-pointer'));
    rmdirSync(staged);
    git(project.path, 'worktree', 'remove', staged);
    harness.core.journal.setSetting(`checkout-removal:${await realKey(path)}`, { path, staged, admin, commit });
    writeFileSync(join(project.path, 'README.md'), 'staged\n');
    git(project.path, 'add', 'README.md');
    writeFileSync(join(project.path, 'README.md'), 'edited since\n');

    expect(await harness.core.worktrees.recover(thread.id, harness.core.projects.require(project.id), thread.branch!, path)).toBe(true);
    expect(git(project.path, 'show', ':README.md')).toBe('staged');
    expect(existsSync(temporary)).toBe(false);
  });

  test('inventories a completed interrupted removal after restart without compacting the saved files', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Interrupted removal');
    await client.call('threads.archive', { threadId: thread.id });
    const path = thread.cwd;
    const temporary = join(dirname(path), '.boite-removing-interrupted');
    const staged = join(temporary, 'checkout');
    const saved = join(temporary, 'saved');
    const admin = await realKey(git(path, 'rev-parse', '--absolute-git-dir'));
    const commit = git(path, 'rev-parse', 'HEAD');
    mkdirSync(saved, { recursive: true });
    git(project.path, 'worktree', 'move', path, staged);
    renameSync(join(staged, 'README.md'), join(saved, 'README.md'));
    renameSync(join(staged, '.git'), join(temporary, 'git-pointer'));
    rmdirSync(staged);
    git(project.path, 'worktree', 'remove', staged);
    writeFileSync(join(saved, 'notes.txt'), 'late save\n');
    const key = `checkout-removal:${await realKey(path)}`;
    harness.core.journal.setSetting(key, { path, staged, admin, commit });

    await cleanup.close();
    client.close();
    await harness.core.drain();
    await harness.server.stop();
    await harness.core.close();
    const next = await startTestCore({ dataDir: harness.dataDir });
    try {
      const owner = await next.connect();
      const recovery = { path, commit, recoveryPath: saved };
      expect(await Promise.all([owner.call('worktrees.recoveries', {}), owner.call('worktrees.recoveries', {})]))
        .toEqual([[recovery], [recovery]]);
      expect(await owner.call('worktrees.recoveries', {})).toEqual([recovery]);
      expect(next.core.journal.getSetting(key)).toBeUndefined();
      expect(JSON.parse(readFileSync(join(temporary, 'recovery.json'), 'utf8'))).toMatchObject(recovery);
      expect(existsSync(join(temporary, 'git-pointer'))).toBe(false);
      expect(readFileSync(join(saved, 'notes.txt'), 'utf8')).toBe('late save\n');
      expect(readFileSync(join(saved, 'README.md'), 'utf8')).toBe('hello\n');
    } finally { await next.stop(); }
  });

  test('keeps a branch that advances to another merged commit during cleanup', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Advancing branch');
    const ref = `refs/heads/${thread.branch}`;
    git(project.path, 'commit', '--allow-empty', '-qm', 'advance main');
    const head = git(project.path, 'rev-parse', 'HEAD');
    const spawnPiped = harness.core.procs.spawnPiped.bind(harness.core.procs);
    const deleting = spyOn(harness.core.procs, 'spawnPiped').mockImplementation((id, command, args, options) => {
      if (command === 'git' && args[0] === 'update-ref' && args[1] === '--stdin') {
        git(project.path, 'update-ref', ref, head);
      }
      return spawnPiped(id, command, args, options);
    });
    restoreSpawn = () => deleting.mockRestore();
    await client.call('threads.archive', { threadId: thread.id });
    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, branchDeleted: false })]);
    expect(git(project.path, 'rev-parse', ref)).toBe(head);
  });

  test('keeps the last branch containing a commit when its other branch goes during cleanup', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Last branch');
    const head = commitWork(thread.cwd).trim();
    git(project.path, 'branch', 'other-copy', head);
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    const removing = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      if (command === 'git' && args[0] === 'worktree' && args[1] === 'remove') git(project.path, 'branch', '-D', 'other-copy');
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => removing.mockRestore();
    await client.call('threads.archive', { threadId: thread.id });
    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, branchDeleted: false })]);
    expect(git(project.path, 'rev-parse', thread.branch!).trim()).toBe(head);
  });

  test('keeps the last branch containing a commit when a remote ref is pruned at deletion', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Last branch before prune');
    const head = commitWork(thread.cwd);
    const remoteRef = 'refs/remotes/origin/other-copy';
    git(project.path, 'update-ref', remoteRef, head);
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    const spawnPiped = harness.core.procs.spawnPiped.bind(harness.core.procs);
    let pruned = false;
    const prune = () => {
      git(project.path, 'update-ref', '-d', remoteRef, head);
      pruned = true;
    };
    const deleting = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      if (command === 'git' && args[0] === 'update-ref' && args[1] === '-d' && args[2] === `refs/heads/${thread.branch}`) prune();
      return spawn(id, command, args, options);
    });
    const transaction = spyOn(harness.core.procs, 'spawnPiped').mockImplementation((id, command, args, options) => {
      if (command === 'git' && args[0] === 'update-ref' && args[1] === '--stdin') prune();
      return spawnPiped(id, command, args, options);
    });
    restoreSpawn = () => { transaction.mockRestore(); deleting.mockRestore(); };
    await client.call('threads.archive', { threadId: thread.id });
    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, branchDeleted: false })]);
    expect(pruned).toBe(true);
    expect(git(project.path, 'rev-parse', `refs/heads/${thread.branch}`)).toBe(head);
  });

  test('keeps a staged checkout when a directory replaces a tracked file', async () => {
    const project = await repoProject();
    writeFileSync(join(project.path, 'z-last'), 'tracked');
    git(project.path, 'add', 'z-last');
    git(project.path, 'commit', '-qm', 'track another file');
    const thread = await worktreeThread(project, 'Replaced entry');
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    const listing = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      if (command === 'git' && args[0] === '-C' && args[2] === 'ls-files' && args[3] === '-z' && basename(args[1]!) === 'checkout') {
        const path = join(args[1]!, 'z-last');
        rmSync(path);
        mkdirSync(path);
        writeFileSync(join(path, 'keep.txt'), 'user data');
      }
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => listing.mockRestore();
    await client.call('threads.archive', { threadId: thread.id });
    const log = spyOn(harness.core, 'log');
    try {
      expect(await cleanup.run()).toEqual([]);
      expect(readFileSync(join(thread.cwd, 'README.md'), 'utf8')).toBe('hello\n');
      expect(readFileSync(join(thread.cwd, 'z-last', 'keep.txt'), 'utf8')).toBe('user data');
      expect(log.mock.calls).toContainEqual(['info', expect.stringMatching(/kept the worktree .*git worktree remove failed.*is not a file or symlink/),
        expect.objectContaining({ source: 'worktree-cleanup', event: 'worktrees.kept' })]);
      expect(readdirSync(dirname(thread.cwd)).some(name => name.startsWith('.boite-removing-'))).toBe(false);
    } finally { log.mockRestore(); }
  });

  test.skipIf(process.platform === 'win32').each([Buffer.from('missing/target'), Buffer.from([0xff, 0x2f, 0xfe])])('restores a dangling tracked symlink after a file appears during cleanup (%s)', async target => {
    const project = await repoProject();
    symlinkSync(target, join(project.path, 'tracked-link'));
    git(project.path, 'add', 'tracked-link');
    git(project.path, 'commit', '-qm', 'track symlink');
    const thread = await worktreeThread(project, 'Tracked symlink');
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    const checking = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      if (command === 'git' && args[0] === '-C' && basename(args[1]!) === 'saved' && args.includes('status')) {
        writeFileSync(join(dirname(args[1]!), 'checkout', 'notes.txt'), 'keep me');
      }
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => checking.mockRestore();
    const link = promisedFs.link;
    const platformLink = spyOn(promisedFs, 'link').mockImplementation(async (from, to) => {
      if (typeof from === 'string' && basename(from) === 'tracked-link') throw Object.assign(new Error('cannot hard-link a symlink'), { code: 'EINVAL' });
      await link(from, to);
    });
    await client.call('threads.archive', { threadId: thread.id });
    try {
      expect(await cleanup.run()).toEqual([]);
      expect(readlinkSync(join(thread.cwd, 'tracked-link'), { encoding: 'buffer' })).toEqual(target);
      expect(readFileSync(join(thread.cwd, 'notes.txt'), 'utf8')).toBe('keep me');
      expect(readdirSync(dirname(thread.cwd)).some(name => name.startsWith('.boite-removing-'))).toBe(false);
    } finally { platformLink.mockRestore(); }
  });

  test('a worktree no thread stands in goes only on a boite branch, outside a reservation, an hour after git last touched it', async () => {
    const project = await repoProject();
    const root = worktreeRoot(project.path);
    const orphan = join(root, 'orphan');
    git(project.path, 'worktree', 'add', '-q', '-b', 'boite/orphan', orphan);
    const recent = join(root, 'recent');
    git(project.path, 'worktree', 'add', '-q', '-b', 'boite/recent', recent);
    const mine = join(root, 'mine');
    git(project.path, 'worktree', 'add', '-q', '-b', 'feature/mine', mine);
    const elsewhere = join(harness.dataDir, 'elsewhere');
    git(project.path, 'worktree', 'add', '-q', '-b', 'boite/elsewhere', elsewhere);
    for (const path of [orphan, mine, elsewhere]) ageGitFiles(path);
    // Made two hours ago, but its HEAD, index and HEAD log moved just now: an agent still works in it.
    const active = join(root, 'active');
    git(project.path, 'worktree', 'add', '-q', '-b', 'boite/active', active);
    const old = (Date.now() - 2 * 3_600_000) / 1000;
    utimesSync(join(active, '.git'), old, old);

    const hourly = new WorktreeCleanup(harness.core, { graceMs: 3_600_000, startDelayMs: 3_600_000 });
    expect((await hourly.run()).map((entry) => entry.branch)).toEqual(['boite/orphan']);
    await hourly.close();
    expect(existsSync(orphan)).toBe(false);
    for (const path of [recent, mine, elsewhere, active]) expect(existsSync(path)).toBe(true);
  });

  test('a worktree listed before a path whose resolution uses up the pass is still removed', async () => {
    const project = await repoProject();
    const root = worktreeRoot(project.path);
    for (const name of ['one', 'two']) {
      git(project.path, 'worktree', 'add', '-q', '-b', `boite/${name}`, join(root, name));
      ageGitFiles(join(root, name));
    }
    // Whichever git lists second sits on slow shared storage: resolving it takes past the deadline.
    const order = git(project.path, 'worktree', 'list', '--porcelain').split('\n').filter((line) => line.startsWith('worktree ')).map((line) => realpathSync(line.slice('worktree '.length)));
    const [first, slow] = order.slice(1);
    const now = Date.now.bind(Date);
    let late = 0;
    const clock = spyOn(Date, 'now').mockImplementation(() => now() + late);
    const realpath = promisedFs.realpath.bind(promisedFs);
    const resolving = spyOn(promisedFs, 'realpath').mockImplementation((async (path: string) => {
      if (path === slow) late = 24 * 3_600_000;
      return realpath(path);
    }) as typeof promisedFs.realpath);
    restoreSpawn = () => { resolving.mockRestore(); clock.mockRestore(); };

    expect(await cleanup.run()).toEqual([expect.objectContaining({ path: first, reason: 'clean' })]);
    expect(existsSync(first!)).toBe(false);
    expect(existsSync(slow!)).toBe(true);
    expect(late).toBeGreaterThan(0);
  });

  test('a worktree no thread stands in stays while a live thread links an open pull request on its branch', async () => {
    const project = await repoProject();
    const linked = join(worktreeRoot(project.path), 'linked');
    git(project.path, 'worktree', 'add', '-q', '-b', 'boite/linked', linked);
    ageGitFiles(linked);
    // A delegated worker runs in another folder, made the worktree with git and linked its pull request.
    const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'echo');
    if (account === undefined) throw new Error('no echo account');
    const worker = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Worker' });
    harness.core.journal.setSetting(`linked-pull-requests:${worker.id}`, [{
      url: 'https://github.com/example/repo/pull/7', repository: 'example/repo', number: 7, title: 'work', state: 'OPEN', draft: false,
      head: 'boite/linked', base: 'main', headRepository: 'example/repo', checkedAt: Date.now(),
    }]);

    const hourly = new WorktreeCleanup(harness.core, { graceMs: 3_600_000, startDelayMs: 3_600_000 });
    expect(await hourly.run()).toEqual([]);
    expect(existsSync(linked)).toBe(true);
    await hourly.close();

    // Once the worker is archived, the abandoned worktree goes as before.
    await client.call('threads.archive', { threadId: worker.id });
    const later = new WorktreeCleanup(harness.core, { graceMs: 3_600_000, startDelayMs: 3_600_000 });
    expect((await later.run()).map((entry) => entry.branch)).toEqual(['boite/linked']);
    await later.close();
    expect(existsSync(linked)).toBe(false);
  });

  test('an open pull request claims a worktree only from a repository the project fetches', async () => {
    const project = await repoProject();
    git(project.path, 'remote', 'add', 'fork', 'git@github.com:me/repo.git');
    const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'echo');
    if (account === undefined) throw new Error('no echo account');
    const worker = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Worker' });
    const link = (url: string, head: string, headRepository: string) => ({
      url, repository: url.split('/').slice(3, 5).join('/'), number: Number(url.split('/').pop()), title: 'work', state: 'OPEN', draft: false,
      head, base: 'main', headRepository, checkedAt: Date.now(),
    });
    const worktrees = Object.fromEntries(['unrelated', 'forked', 'unnamed'].map((slug) => {
      const path = join(worktreeRoot(project.path), slug);
      git(project.path, 'worktree', 'add', '-q', '-b', `boite/${slug}`, path);
      ageGitFiles(path);
      return [slug, path];
    }));
    harness.core.journal.setSetting(`linked-pull-requests:${worker.id}`, [
      // Another repository's branch of the same name claims nothing here.
      link('https://github.com/other/unrelated/pull/1', 'boite/unrelated', 'other/unrelated'),
      // A pull request from the project's fork, and one whose head repository GitHub no longer names.
      link('https://github.com/example/repo/pull/2', 'boite/forked', 'me/repo'),
      link('https://github.com/example/repo/pull/3', 'boite/unnamed', ''),
    ]);
    const hourly = new WorktreeCleanup(harness.core, { graceMs: 3_600_000, startDelayMs: 3_600_000 });
    expect((await hourly.run()).map((entry) => entry.branch)).toEqual(['boite/unrelated']);
    await hourly.close();
    expect(existsSync(worktrees.unrelated!)).toBe(false);
    expect(existsSync(worktrees.forked!)).toBe(true);
    expect(existsSync(worktrees.unnamed!)).toBe(true);
  });

  test('the project policy is on by default, owner only, and refuses anything but a boolean', async () => {
    const project = await repoProject();
    expect((await client.call('projects.list', {})).find((entry) => entry.id === project.id)?.autoRemoveWorktrees).toBe(true);
    expect((await rejection(client.call('projects.setAutoRemoveWorktrees', { projectId: project.id, enabled: 'no' as unknown as boolean }))).reason).toMatchObject({
      rpc: { data: expect.objectContaining({ field: 'enabled' }) },
    });
    expect((await client.call('projects.setAutoRemoveWorktrees', { projectId: project.id, enabled: true })).autoRemoveWorktrees).toBe(true);
    for (const principal of ['session', 'agent'] as const) {
      expect(() => assertAllowed('projects.setAutoRemoveWorktrees', { identity: { principal, threadId: 'thr_fixture', sessionId: 'fixture' } } as never, { projectId: project.id, enabled: false })).toThrow();
    }
  });
});

describe('why a settled worktree stays', () => {
  /** What the cleanup logged, by event. */
  function cleanupLogs(): { events: () => { event: string; message: string; reason: string | undefined }[] } {
    const log = spyOn(harness.core, 'log');
    return {
      events: () => log.mock.calls
        .filter(([, , context]) => context?.source === 'worktree-cleanup')
        .map(([, message, context]) => ({ event: String(context?.event), message, reason: (context?.data as { reason?: string } | undefined)?.reason })),
    };
  }

  test('a folder gone by hand stops nothing and leaves every registration to git', async () => {
    const project = await repoProject();
    const gone = await worktreeThread(project, 'Folder deleted by hand');
    const clean = await worktreeThread(project, 'Clean');
    for (const thread of [gone, clean]) await client.call('threads.archive', { threadId: thread.id });
    // A detached worktree outside the core's folders, unavailable for now, its last commit on no branch.
    const away = join(harness.dataDir, 'away');
    git(project.path, 'worktree', 'add', '-q', '--detach', away);
    git(away, 'commit', '-q', '--allow-empty', '-m', 'only here');
    const orphan = git(away, 'rev-parse', 'HEAD');
    const awayAdmin = git(away, 'rev-parse', '--absolute-git-dir');
    renameSync(away, `${away}-unmounted`);
    const goneAdmin = git(gone.cwd, 'rev-parse', '--absolute-git-dir');
    rmSync(gone.cwd, { recursive: true, force: true });
    // Old enough for `git worktree prune --expire 1.hour.ago` to drop both.
    const old = (Date.now() - 2 * 3_600_000) / 1000;
    for (const admin of [awayAdmin, goneAdmin]) for (const name of readdirSync(admin)) utimesSync(join(admin, name), old, old);
    const logs = cleanupLogs();

    expect((await cleanup.run()).map((entry) => entry.branch)).toEqual([clean.branch]);
    expect(await cleanup.run()).toEqual([]);
    expect(existsSync(clean.cwd)).toBe(false);
    const listed = git(project.path, 'worktree', 'list', '--porcelain');
    expect(listed).toContain(basename(gone.cwd));
    expect(listed).toContain(`HEAD ${orphan}`);
    expect(readFileSync(join(awayAdmin, 'HEAD'), 'utf8').trim()).toBe(orphan);
    expect(branches(project)).toContain(gone.branch!);
    expect(logs.events().filter((entry) => entry.event === 'worktrees.cleanupSkipped')).toEqual([]);
    expect(logs.events().filter((entry) => entry.event === 'worktrees.kept' && entry.message.includes(gone.cwd))).toEqual([
      expect.objectContaining({ message: expect.stringContaining('folder is gone') }),
    ]);
  });

  test('a head whose changes reached the default branch without a pull request loses its folder, never its branch or its history', async () => {
    const project = await repoProject();
    const applied = await worktreeThread(project, 'Squashed into main by hand');
    // Work the branch reverted before its tip: the net change matches main, this commit does not.
    writeFileSync(join(applied.cwd, 'draft.txt'), 'only in history\n');
    git(applied.cwd, 'add', 'draft.txt');
    git(applied.cwd, 'commit', '-qm', 'draft');
    const draft = git(applied.cwd, 'rev-parse', 'HEAD');
    git(applied.cwd, 'rm', '-q', 'draft.txt');
    git(applied.cwd, 'commit', '-qm', 'drop the draft');
    const sha = commitWork(applied.cwd);
    const pending = await worktreeThread(project, 'Not in main yet');
    writeFileSync(join(pending.cwd, 'extra.txt'), 'only here\n');
    git(pending.cwd, 'add', 'extra.txt');
    git(pending.cwd, 'commit', '-qm', 'extra');
    const extra = git(pending.cwd, 'rev-parse', 'HEAD');
    landOnMain(project, 'work.txt');
    expect(git(project.path, 'branch', '--contains', sha)).not.toContain('main');
    for (const thread of [applied, pending]) await client.call('threads.archive', { threadId: thread.id });

    // A matching tree proves the files, not the commits behind them: both branches stay.
    const logs = cleanupLogs();
    const ran = await cleanup.run();
    // First, so that a worktree left behind says why.
    expect(logs.events().filter((entry) => entry.event === 'worktrees.kept').map((entry) => entry.message)).toEqual([]);
    expect(ran.map((entry) => [entry.branch, entry.branchDeleted, entry.branchKept]).sort()).toEqual([[applied.branch, false, true], [pending.branch, false, true]].sort());
    for (const thread of [applied, pending]) expect(existsSync(thread.cwd)).toBe(false);
    expect(branches(project).sort()).toEqual(['main', applied.branch!, pending.branch!].sort());
    expect(git(project.path, 'rev-parse', applied.branch!)).toBe(sha);
    expect(git(project.path, 'rev-parse', pending.branch!)).toBe(extra);
    expect(git(project.path, 'branch', '--format=%(refname:short)', '--contains', draft)).toBe(applied.branch!);
    expect((await summary(applied.id)).worktreeRemoved ?? null).toBeNull();
    expect(await cleanup.run()).toEqual([]);
  });

  /** The same files land on main as a new commit: rebased, cherry-picked or squashed. */
  function landOnMain(project: { path: string }, ...names: string[]): void {
    for (const name of names) writeFileSync(join(project.path, name), 'done\n');
    git(project.path, 'add', ...names);
    git(project.path, 'commit', '-qm', 'landed');
  }

  test('an applied head that a merged pull request names still goes with its branch', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Squash-merged on GitHub');
    const sha = commitWork(thread.cwd);
    landOnMain(project, 'work.txt');
    await client.call('threads.archive', { threadId: thread.id });
    mergedPullRequest(thread.branch!, sha);

    expect(await cleanup.run()).toEqual([expect.objectContaining({ reason: 'pr-merged', branch: thread.branch, branchDeleted: true })]);
    expect(existsSync(thread.cwd)).toBe(false);
    expect(branches(project)).toEqual(['main']);
  });

  test('a lock a person holds keeps an otherwise removable worktree whole', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Locked before the cleanup');
    const sha = commitWork(thread.cwd);
    git(project.path, 'branch', 'witness', sha);
    await client.call('threads.archive', { threadId: thread.id });
    git(project.path, 'worktree', 'lock', '--reason', 'mine', thread.cwd);
    const logs = cleanupLogs();

    expect(await cleanup.run()).toEqual([]);
    expect(git(thread.cwd, 'rev-parse', 'HEAD')).toBe(sha);
    expect(git(thread.cwd, 'status', '--porcelain')).toBe('');
    expect(registration(project, thread.branch!)).toContain('locked mine');
    expect(logs.events().filter((entry) => entry.event === 'worktrees.kept')).toEqual([
      expect.objectContaining({ message: expect.stringContaining('git keeps it locked (mine)') }),
    ]);
  });

  test('a merge driver that keeps the default side, or a replaced object, never lets a branch go', async () => {
    const project = await repoProject();
    const driven = await worktreeThread(project, 'Edited what main edited too');
    writeFileSync(join(driven.cwd, 'README.md'), 'mine\n');
    git(driven.cwd, 'commit', '-qam', 'mine');
    const mine = git(driven.cwd, 'rev-parse', 'HEAD');
    const replaced = await worktreeThread(project, 'Added what main added otherwise');
    const sha = commitWork(replaced.cwd);
    writeFileSync(join(project.path, 'README.md'), 'theirs\n');
    writeFileSync(join(project.path, 'work.txt'), 'other\n');
    git(project.path, 'add', '-A');
    git(project.path, 'commit', '-qm', 'main moves on');
    // A driver that keeps the current side and reports success: the merge equals main.
    writeFileSync(join(project.path, '.git', 'info', 'attributes'), 'README.md merge=keep\n');
    git(project.path, 'config', 'merge.keep.driver', 'true');
    // A replacement makes the worktree's file read as main's.
    git(project.path, 'replace', git(project.path, 'rev-parse', `${sha}:work.txt`), git(project.path, 'rev-parse', 'main:work.txt'));
    for (const thread of [driven, replaced]) await client.call('threads.archive', { threadId: thread.id });

    expect((await cleanup.run()).map((entry) => entry.branchKept)).toEqual([true, true]);
    expect(branches(project).sort()).toEqual(['main', driven.branch!, replaced.branch!].sort());
    expect(git(project.path, 'rev-parse', driven.branch!)).toBe(mine);
    expect(git(project.path, 'rev-parse', replaced.branch!)).toBe(sha);
  });

  test('ignored build output goes with a settled worktree, never what a link in it points at', async () => {
    const project = await repoProject();
    writeFileSync(join(project.path, '.gitignore'), 'node_modules\ntarget/\n');
    writeFileSync(join(project.path, 'Cargo.toml'), '[package]\n');
    git(project.path, 'add', '-A');
    git(project.path, 'commit', '-qm', 'a crate');
    const built = await worktreeThread(project, 'Only build output');
    for (const name of ['node_modules/pkg/index.js', 'target/debug/app']) {
      mkdirSync(dirname(join(built.cwd, name)), { recursive: true });
      writeFileSync(join(built.cwd, name), 'built\n');
    }
    // A link to a shared store: the link goes, what it points at stays.
    const store = join(harness.dataDir, 'shared-store');
    mkdirSync(join(store, 'pkg'), { recursive: true });
    writeFileSync(join(store, 'pkg', 'keep.js'), 'built\n');
    if (process.platform !== 'win32') {
      mkdirSync(join(built.cwd, 'web'));
      symlinkSync(store, join(built.cwd, 'web', 'node_modules'));
    }
    await client.call('threads.archive', { threadId: built.id });

    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: built.branch, branchDeleted: true })]);
    expect(existsSync(built.cwd)).toBe(false);
    expect(readFileSync(join(store, 'pkg', 'keep.js'), 'utf8')).toBe('built\n');
    if (process.platform !== 'darwin') expect(readdirSync(dirname(built.cwd)).filter(name => name.startsWith('.boite-removing-'))).toEqual([]);
  });

  test('an ignored folder holding a repository of its own keeps the worktree whole', async () => {
    const project = await repoProject();
    writeFileSync(join(project.path, '.gitignore'), 'vendor/\n');
    git(project.path, 'add', '-A');
    git(project.path, 'commit', '-qm', 'ignore vendor');
    const thread = await worktreeThread(project, 'A clone inside');
    const inner = join(thread.cwd, 'vendor', 'lib');
    mkdirSync(inner, { recursive: true });
    git(inner, 'init', '-q', '-b', 'main');
    writeFileSync(join(inner, 'local.txt'), 'never pushed\n');
    await client.call('threads.archive', { threadId: thread.id });
    const logs = cleanupLogs();

    expect(await cleanup.run()).toEqual([]);
    expect(readFileSync(join(inner, 'local.txt'), 'utf8')).toBe('never pushed\n');
    expect(branches(project)).toContain(thread.branch!);
    expect(logs.events().filter((entry) => entry.event === 'worktrees.kept').map((entry) => entry.message)).toEqual([expect.stringContaining('repository')]);
  });

  test('what a removal asks of the journal does not grow with the archive', async () => {
    const project = await repoProject();
    writeFileSync(join(project.path, '.gitignore'), 'vendor/\n');
    git(project.path, 'add', '-A');
    git(project.path, 'commit', '-qm', 'ignore vendor');
    // Kept for the repository inside it, after every check a removal makes.
    const thread = await worktreeThread(project, 'A clone inside');
    mkdirSync(join(thread.cwd, 'vendor'));
    git(join(thread.cwd, 'vendor'), 'init', '-q');
    await client.call('threads.archive', { threadId: thread.id });
    const { journal } = harness.core;
    const parent = journal.getThread(thread.id)!;
    const statements = async (): Promise<number> => {
      const again = new WorktreeCleanup(harness.core, { graceMs: 0, startDelayMs: 3_600_000 });
      const query = spyOn(journal.db, 'query');
      try {
        expect(await again.run()).toEqual([]);
        return query.mock.calls.length;
      } finally {
        query.mockRestore();
        await again.close();
      }
    };

    const few = await statements();
    journal.db.transaction(() => {
      for (let at = 0; at < 200; at += 1) {
        journal.putThread({ ...parent, id: `thr_retired${at}`, parentThreadId: parent.id, cwd: join(harness.dataDir, 'gone', String(at % 20)), branch: null });
      }
    })();
    expect(await statements() - few).toBeLessThan(20);
    expect(existsSync(thread.cwd)).toBe(true);
  }, 30_000);

  test('a commit only the worktree\'s reflog holds gets a ref before the folder goes', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Reset away');
    const lost = commitWork(thread.cwd);
    git(thread.cwd, 'reset', '-q', '--hard', 'HEAD~1');
    await client.call('threads.archive', { threadId: thread.id });

    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch })]);
    expect(existsSync(thread.cwd)).toBe(false);
    const kept = git(project.path, 'for-each-ref', '--format=%(refname) %(objectname)', 'refs/boite/kept/');
    expect(kept).toContain(lost);
    expect(git(project.path, 'cat-file', '-t', lost)).toBe('commit');
  });

  test('a checkout that leaves its proved head while it is removed keeps its registration', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Detached under the removal');
    await client.call('threads.archive', { threadId: thread.id });
    let late: string | null = null;
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    const moving = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      // Another git, after the sweep's read: a detached, clean commit no ref holds.
      if (late === null && command === 'git' && args[0] === 'worktree' && args[1] === 'move') {
        git(thread.cwd, 'checkout', '-q', '--detach');
        git(thread.cwd, 'commit', '-q', '--allow-empty', '-m', 'late');
        late = git(thread.cwd, 'rev-parse', 'HEAD');
      }
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => moving.mockRestore();

    expect(await cleanup.run()).toEqual([]);
    expect(late).not.toBeNull();
    expect(git(project.path, 'worktree', 'list', '--porcelain')).toContain(`HEAD ${late}`);
    expect(git(thread.cwd, 'rev-parse', 'HEAD')).toBe(late!);
  });

  test('a detached worktree stays even when another branch holds its commit', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Detached with a witness');
    git(thread.cwd, 'checkout', '-q', '--detach');
    const sha = commitWork(thread.cwd);
    git(project.path, 'branch', 'witness', sha);
    await client.call('threads.archive', { threadId: thread.id });
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    const removing = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      // The witness goes as git removes the checkout: only the worktree's HEAD held the commit then.
      if (command === 'git' && args[0] === 'worktree' && args[1] === 'remove') git(project.path, 'branch', '-D', 'witness');
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => removing.mockRestore();

    expect(await cleanup.run()).toEqual([]);
    expect(git(thread.cwd, 'rev-parse', 'HEAD')).toBe(sha);
  });

  test('a folder that goes after the last check keeps its registration, its detached commit and its staged change', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Unmounted at removal');
    const admin = git(thread.cwd, 'rev-parse', '--absolute-git-dir');
    await client.call('threads.archive', { threadId: thread.id });
    let late: string | null = null;
    const reservations = harness.core.worktrees.reservations;
    const reserve = reservations.reserve.bind(reservations);
    const unmounting = spyOn(reservations, 'reserve').mockImplementation((path, keys) => {
      // Another git leaves the proved head, then the storage goes offline, as the removal starts.
      if (late === null && basename(path) === basename(thread.cwd)) {
        git(thread.cwd, 'checkout', '-q', '--detach');
        git(thread.cwd, 'commit', '-q', '--allow-empty', '-m', 'late');
        writeFileSync(join(thread.cwd, 'staged.txt'), 'staged\n');
        git(thread.cwd, 'add', 'staged.txt');
        late = git(thread.cwd, 'rev-parse', 'HEAD');
        renameSync(thread.cwd, `${thread.cwd}-offline`);
      }
      return reserve(path, keys);
    });
    restoreSpawn = () => unmounting.mockRestore();

    expect(await cleanup.run()).toEqual([]);
    expect(late).not.toBeNull();
    expect(readFileSync(join(admin, 'HEAD'), 'utf8').trim()).toBe(late!);
    renameSync(`${thread.cwd}-offline`, thread.cwd);
    expect(git(thread.cwd, 'diff', '--cached', '--name-only')).toBe('staged.txt');
  });

  test('a checkout that replaces the checked one at its path is not removed', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Replaced at its path');
    await client.call('threads.archive', { threadId: thread.id });
    git(project.path, 'branch', 'feature');
    const removeSettled = cleanup.sweep.removeSettled.bind(cleanup.sweep);
    const replacing = spyOn(cleanup.sweep, 'removeSettled').mockImplementation(async (...args) => {
      // After every check of the cleanup: another checkout, on a branch no rule of the cleanup admitted, takes the path.
      git(project.path, 'worktree', 'remove', thread.cwd);
      git(project.path, 'worktree', 'add', '-q', thread.cwd, 'feature');
      return removeSettled(...args);
    });
    restoreSpawn = () => replacing.mockRestore();

    expect(await cleanup.run()).toEqual([]);
    expect(git(thread.cwd, 'symbolic-ref', '--short', 'HEAD')).toBe('feature');
    expect(branches(project)).toContain('feature');
  });

  test('a live thread that links a pull request on the branch during the removal keeps it', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Claimed at removal');
    await client.call('threads.archive', { threadId: thread.id });
    const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'echo');
    if (account === undefined) throw new Error('no echo account');
    const worker = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Worker' });
    const removeSettled = cleanup.sweep.removeSettled.bind(cleanup.sweep);
    const claiming = spyOn(cleanup.sweep, 'removeSettled').mockImplementation(async (...args) => {
      // A worker in another folder links its pull request on this branch after the cleanup's last claim check.
      harness.core.journal.setSetting(`linked-pull-requests:${worker.id}`, [{
        url: 'https://github.com/example/repo/pull/8', repository: 'example/repo', number: 8, title: 'work', state: 'OPEN', draft: false,
        head: thread.branch, base: 'main', headRepository: 'example/repo', checkedAt: Date.now(),
      }]);
      return removeSettled(...args);
    });
    restoreSpawn = () => claiming.mockRestore();

    expect(await cleanup.run()).toEqual([]);
    expect(existsSync(thread.cwd)).toBe(true);
    expect(branches(project)).toContain(thread.branch!);
  });

  test('a local main with the same change proves nothing when the project follows another default branch', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Only in an experimental main');
    const sha = commitWork(thread.cwd);
    // The project follows origin/trunk, which lacks the change.
    git(project.path, 'update-ref', 'refs/remotes/origin/trunk', git(project.path, 'rev-parse', 'main'));
    git(project.path, 'symbolic-ref', 'refs/remotes/origin/HEAD', 'refs/remotes/origin/trunk');
    // An unrelated local main reproduces it.
    writeFileSync(join(project.path, 'work.txt'), 'done\n');
    git(project.path, 'add', 'work.txt');
    git(project.path, 'commit', '-qm', 'experiment');
    await client.call('threads.archive', { threadId: thread.id });

    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, branchDeleted: false, branchKept: true })]);
    expect(git(project.path, 'rev-parse', thread.branch!)).toBe(sha);
  });

  test('a remote default whose branch is not fetched, or the one fallback chosen, never lets another local branch witness', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Only in an experimental main');
    const sha = commitWork(thread.cwd);
    // origin/HEAD names trunk, which this clone has not fetched: git skips the dangling symref when it lists refs.
    git(project.path, 'symbolic-ref', 'refs/remotes/origin/HEAD', 'refs/remotes/origin/trunk');
    writeFileSync(join(project.path, 'work.txt'), 'done\n');
    git(project.path, 'add', 'work.txt');
    git(project.path, 'commit', '-qm', 'experiment');
    await client.call('threads.archive', { threadId: thread.id });

    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, branchDeleted: false, branchKept: true })]);
    expect(git(project.path, 'rev-parse', thread.branch!)).toBe(sha);

    // No remote default at all: init.defaultBranch names trunk, as new worktrees start from it; main is not looked at.
    git(project.path, 'symbolic-ref', '--delete', 'refs/remotes/origin/HEAD');
    git(project.path, 'branch', 'trunk', 'main~1');
    git(project.path, 'config', 'init.defaultBranch', 'trunk');
    const second = await worktreeThread(project, 'Only in main again');
    writeFileSync(join(second.cwd, 'again.txt'), 'again\n');
    git(second.cwd, 'add', 'again.txt');
    git(second.cwd, 'commit', '-qm', 'again');
    const again = git(second.cwd, 'rev-parse', 'HEAD');
    expect(git(project.path, 'branch', '--contains', again, '--format=%(refname:short)')).toBe(second.branch!);
    await client.call('threads.archive', { threadId: second.id });
    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: second.branch, branchDeleted: false, branchKept: true })]);
    expect(git(project.path, 'rev-parse', second.branch!)).toBe(again);
  });

  test('a fresh checkout of the same branch and commit at the checked path is not removed', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Checked out again');
    await client.call('threads.archive', { threadId: thread.id });
    const removeSettled = cleanup.sweep.removeSettled.bind(cleanup.sweep);
    const replacing = spyOn(cleanup.sweep, 'removeSettled').mockImplementation(async (...args) => {
      // After every check of the cleanup, another checkout takes the path on the same branch at the same commit.
      git(project.path, 'worktree', 'remove', thread.cwd);
      git(project.path, 'worktree', 'add', '-q', thread.cwd, thread.branch!);
      return removeSettled(...args);
    });
    restoreSpawn = () => replacing.mockRestore();
    const logs = cleanupLogs();

    expect(await cleanup.run()).toEqual([]);
    expect(git(thread.cwd, 'symbolic-ref', '--short', 'HEAD')).toBe(thread.branch!);
    expect(logs.events().filter((entry) => entry.event === 'worktrees.kept')).toEqual([
      expect.objectContaining({ message: expect.stringContaining('another folder') }),
    ]);
  });

  test('a pull request linked on the branch while git removes the worktree keeps the branch', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Claimed at branch deletion');
    await client.call('threads.archive', { threadId: thread.id });
    const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'echo');
    if (account === undefined) throw new Error('no echo account');
    const worker = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Worker' });
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    const claiming = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      // After the reservation: a worker in another folder links its pull request on this branch.
      if (command === 'git' && args[0] === 'worktree' && args[1] === 'remove') {
        harness.core.journal.setSetting(`linked-pull-requests:${worker.id}`, [{
          url: 'https://github.com/example/repo/pull/9', repository: 'example/repo', number: 9, title: 'work', state: 'OPEN', draft: false,
          head: thread.branch, base: 'main', headRepository: 'example/repo', checkedAt: Date.now(),
        }]);
      }
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => claiming.mockRestore();

    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, branchDeleted: false })]);
    expect(branches(project)).toContain(thread.branch!);
  });

  test('a tracked file git was told not to look at keeps the worktree', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Assumed unchanged');
    git(thread.cwd, 'update-index', '--assume-unchanged', 'README.md');
    writeFileSync(join(thread.cwd, 'README.md'), 'edited, hidden from git status\n');
    expect(git(thread.cwd, 'status', '--porcelain')).toBe('');
    await client.call('threads.archive', { threadId: thread.id });
    const logs = cleanupLogs();

    expect(await cleanup.run()).toEqual([]);
    expect(logs.events().filter((entry) => entry.event === 'worktrees.kept')).toEqual([
      expect.objectContaining({ message: expect.stringContaining('assume-unchanged') }),
    ]);
    expect(readFileSync(join(thread.cwd, 'README.md'), 'utf8')).toBe('edited, hidden from git status\n');
  });

  test('a HEAD that a replacement gives staged changes in ordinary git is kept, by the cleanup and by Remove', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Replaced head');
    const head = git(thread.cwd, 'rev-parse', 'HEAD');
    // The replacement commit has one more file: ordinary git sees its deletion staged.
    writeFileSync(join(harness.dataDir, 'extra.txt'), 'extra\n');
    const blob = git(project.path, 'hash-object', '-w', join(harness.dataDir, 'extra.txt'));
    const listing = git(project.path, 'ls-tree', 'HEAD');
    const bigger = Bun.spawnSync({ cmd: ['git', 'mktree'], cwd: project.path, env: FIXTURE_GIT_ENV, stdin: Buffer.from(`${listing}\n100644 blob ${blob}\textra.txt\n`) }).stdout.toString().trim();
    git(project.path, 'replace', head, git(project.path, 'commit-tree', '-m', 'replacement', bigger));
    expect(git(thread.cwd, 'status', '--porcelain')).toBe('D  extra.txt');
    await client.call('threads.archive', { threadId: thread.id });
    const logs = cleanupLogs();

    expect(await cleanup.run()).toEqual([]);
    expect(existsSync(join(thread.cwd, 'README.md'))).toBe(true);
    expect(registration(project, thread.branch!)).toBeDefined();
    expect(branches(project)).toContain(thread.branch!);
    expect(logs.events().filter((entry) => entry.event === 'worktrees.kept').map((entry) => entry.message)).toEqual([expect.stringContaining('uncommitted')]);
    expect((await rejection(client.call('worktrees.remove', { projectId: project.id, path: thread.cwd }))).reason).toMatchObject({
      rpc: { message: expect.stringContaining('uncommitted changes') },
    });
    expect(registration(project, thread.branch!)).toBeDefined();
  });

  test('a graft that cuts the default branch off a head keeps its branch, by the cleanup and by Remove', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Grafted away');
    const sha = commitWork(thread.cwd);
    git(project.path, 'merge', '-q', '--ff-only', sha);
    git(project.path, 'commit', '-q', '--allow-empty', '-m', 'after');
    // main's tip loses its parent in ordinary git: main no longer holds the work.
    git(project.path, 'config', 'advice.graftFileDeprecated', 'false');
    writeFileSync(join(project.path, '.git', 'info', 'grafts'), `${git(project.path, 'rev-parse', 'HEAD')}\n`);
    expect(git(project.path, 'branch', '--contains', sha, '--format=%(refname:short)')).toBe(thread.branch!);
    await client.call('threads.archive', { threadId: thread.id });

    expect((await rejection(client.call('worktrees.remove', { projectId: project.id, path: thread.cwd }))).reason).toMatchObject({
      rpc: { message: expect.stringContaining('commits on no other branch') },
    });
    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, branchDeleted: false, branchKept: true })]);
    expect(git(project.path, 'rev-parse', thread.branch!)).toBe(sha);
  });

  test('a local read that fails after the pull request lookup is the worktree\'s error, read once', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Default branch unreadable');
    commitWork(thread.cwd);
    await client.call('threads.archive', { threadId: thread.id });
    let reads = 0;
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    const failing = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      // The lookup answers: its merged pull request names another commit.
      if (command === 'gh') {
        const pr = { number: 12, url: 'https://github.com/example/repo/pull/12', state: 'MERGED', headRefName: thread.branch, headRefOid: 'f'.repeat(40), headRepository: { name: 'repo' }, headRepositoryOwner: { login: 'example' }, isCrossRepository: false, mergedAt: '2026-10-15T10:00:00Z' };
        return spawn(id, process.execPath, ['-e', `console.log(${JSON.stringify(JSON.stringify([pr]))})`], options);
      }
      // The default branch lookup's ref list fails; `--contains` reads go through.
      if (command === 'git' && args.includes('for-each-ref') && !args.includes('--contains')) {
        reads++;
        return spawn(id, command, ['rev-parse', '--verify', '-q', 'refs/heads/no-such-branch'], options);
      }
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => failing.mockRestore();
    const logs = cleanupLogs();

    expect(await cleanup.run()).toEqual([]);
    expect(reads).toBe(1);
    expect(logs.events().filter((entry) => entry.event === 'worktrees.kept').map((entry) => entry.message)).toEqual([expect.stringContaining("git could not list the checkout's own refs")]);
    expect(branches(project)).toContain(thread.branch!);
  });

  test('a partial clone fetches nothing when its worktree is retired', async () => {
    // A bare origin that serves filters, and a seed that pushes to it.
    const seed = join(harness.dataDir, 'seed');
    mkdirSync(join(seed, 'dir', 'sub'), { recursive: true });
    git(seed, 'init', '-q', '-b', 'main');
    writeFileSync(join(seed, 'dir', 'sub', 'base.txt'), 'base\n');
    git(seed, 'add', '.');
    git(seed, 'commit', '-qm', 'init');
    const bare = join(harness.dataDir, 'origin.git');
    git(harness.dataDir, 'clone', '-q', '--bare', seed, bare);
    git(bare, 'config', 'uploadpack.allowFilter', 'true');
    git(bare, 'config', 'uploadpack.allowAnySHA1InWant', 'true');
    const path = join(harness.dataDir, 'repo');
    git(harness.dataDir, 'clone', '-q', '--filter=tree:0', pathToFileURL(bare).href, path);
    git(path, 'config', 'core.autocrlf', 'false');
    const project = await client.call('projects.add', { path, name: 'repo' });
    const thread = await worktreeThread(project, 'Applied in a partial clone');
    writeFileSync(join(thread.cwd, 'dir', 'sub', 'work.txt'), 'done\n');
    git(thread.cwd, 'add', '.');
    git(thread.cwd, 'commit', '-qm', 'work');
    // The same change lands on the origin's main beside another one; the clone fetches its commit, not its trees.
    writeFileSync(join(seed, 'dir', 'sub', 'work.txt'), 'done\n');
    writeFileSync(join(seed, 'other.txt'), 'other\n');
    git(seed, 'add', '.');
    git(seed, 'commit', '-qm', 'landed');
    // Fetched by the bare origin rather than pushed to it: the same refs, without a push.
    git(bare, 'fetch', '-q', seed, '+main:main');
    git(path, 'fetch', '-q', 'origin');
    const missing = () => Bun.spawnSync({ cmd: ['git', 'cat-file', '-e', 'origin/main^{tree}'], cwd: path, env: { ...FIXTURE_GIT_ENV, GIT_NO_LAZY_FETCH: '1' } }).exitCode !== 0;
    expect(missing()).toBe(true);
    const objects = () => {
      const found: string[] = [];
      const walk = (folder: string) => {
        for (const entry of readdirSync(folder, { withFileTypes: true })) {
          if (entry.isDirectory()) walk(join(folder, entry.name));
          else found.push(join(folder, entry.name));
        }
      };
      walk(join(path, '.git', 'objects'));
      return found.sort();
    };
    const before = objects();
    await client.call('threads.archive', { threadId: thread.id });

    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, branchKept: true })]);
    expect(objects()).toEqual(before);
    expect(missing()).toBe(true);
  });

  test('logs why a worktree stays once, and again only when the reason changes', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Left a file behind');
    writeFileSync(join(thread.cwd, 'notes.txt'), 'scratch\n');
    await client.call('threads.archive', { threadId: thread.id });
    const logs = cleanupLogs();
    const kept = () => logs.events().filter((entry) => entry.event === 'worktrees.kept');

    expect(await cleanup.run()).toEqual([]);
    expect(await cleanup.run()).toEqual([]);
    expect(kept()).toEqual([expect.objectContaining({ message: expect.stringContaining('untracked') })]);

    // Committed, it is no longer at risk: the folder goes and the branch keeps the commit.
    git(thread.cwd, 'add', 'notes.txt');
    git(thread.cwd, 'commit', '-qm', 'notes');
    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, branchKept: true })]);
    expect(kept()).toHaveLength(1);
    expect(existsSync(thread.cwd)).toBe(false);
  });
});

describe('what Boite deletes by itself', () => {
  test('an open conversation idle past worktreeIdleDays loses its folder, keeps its branch and gets it back on its next message', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Left open');
    const sha = commitWork(thread.cwd);
    const busy = await worktreeThread(project, 'Still recent');
    commitWork(busy.cwd);
    const journal = harness.core.journal;
    const old = Date.now() - 20 * 86_400_000;
    journal.putThread({ ...journal.getThread(thread.id)!, updatedAt: old });
    for (const path of [join(thread.cwd, '.git'), join(git(thread.cwd, 'rev-parse', '--absolute-git-dir'), 'HEAD'), join(git(thread.cwd, 'rev-parse', '--absolute-git-dir'), 'index'), join(git(thread.cwd, 'rev-parse', '--absolute-git-dir'), 'logs', 'HEAD')]) {
      if (existsSync(path)) utimesSync(path, old / 1000, old / 1000);
    }

    // 0 never retires.
    await client.call('settings.set', { storageCleanup: { worktreeIdleDays: 0 } });
    expect(await cleanup.run()).toEqual([]);
    await client.call('settings.set', { storageCleanup: { worktreeIdleDays: 14 } });
    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, branchDeleted: false, branchKept: true })]);
    expect(existsSync(thread.cwd)).toBe(false);
    expect(existsSync(busy.cwd)).toBe(true);
    expect((await summary(thread.id)).worktreeRemoved ?? null).toBeNull();

    await client.call('turns.start', { threadId: thread.id, prompt: 'back to it' });
    expect(git(thread.cwd, 'rev-parse', 'HEAD')).toBe(sha);
  });

  test('a retired subagent\'s worktree goes without the hour of grace an archived conversation waits', async () => {
    const project = await repoProject();
    const parent = await worktreeThread(project, 'Parent');
    const child = await worktreeThread(project, 'Subagent');
    const archived = await worktreeThread(project, 'Archived by hand');
    const journal = harness.core.journal;
    const now = Date.now();
    journal.putThread({ ...journal.getThread(child.id)!, parentThreadId: parent.id, archived: true, archivedAt: now, doneAt: now });
    await client.call('threads.archive', { threadId: archived.id });
    const graceful = new WorktreeCleanup(harness.core, { graceMs: 3_600_000, startDelayMs: 3_600_000 });
    try {
      expect((await graceful.run()).map((entry) => entry.branch)).toEqual([child.branch]);
    } finally {
      await graceful.close();
    }
    expect(existsSync(child.cwd)).toBe(false);
    expect(existsSync(archived.cwd)).toBe(true);
    expect(existsSync(parent.cwd)).toBe(true);
  });

  test('storage.cleanup lists first and changes nothing, then applies the same plan; owner only', async () => {
    const project = await repoProject();
    const clean = await worktreeThread(project, 'Clean');
    const unpushed = await worktreeThread(project, 'Unpushed');
    const sha = commitWork(unpushed.cwd);
    const dirty = await worktreeThread(project, 'Dirty');
    writeFileSync(join(dirty.cwd, 'notes.txt'), 'unsaved\n');
    for (const thread of [clean, unpushed, dirty]) await client.call('threads.archive', { threadId: thread.id });
    // The core's own cleanup answers the RPC, after the same hour of grace.
    const journal = harness.core.journal;
    for (const thread of [clean, unpushed, dirty]) journal.putThread({ ...journal.getThread(thread.id)!, archivedAt: Date.now() - 2 * 3_600_000 });

    const listed = await client.call('storage.cleanup', {});
    const plan = (report: typeof listed) => report.items.filter((item) => item.kind === 'worktree').map((item) => [item.branch, item.action]).sort();
    expect(listed.applied).toBe(false);
    expect(plan(listed)).toEqual([[clean.branch, 'remove'], [dirty.branch, 'keep'], [unpushed.branch, 'retire']].sort());
    for (const thread of [clean, unpushed, dirty]) expect(existsSync(thread.cwd)).toBe(true);
    expect(listed.items.every((item) => item.done === undefined)).toBe(true);

    let output = '';
    const cli = await runCli(['projects', 'cleanup', '--core', harness.url], {
      cwd: project.path, env: { BOITE_TOKEN: harness.token }, out: text => { output += text; }, err: text => { throw new Error(text); },
    });
    expect(cli).toBe(0);
    // The plan names a worktree as the filesystem does (`/private/var` for macOS `/var`).
    expect(output).toContain(`retire worktree ${realpathSync(unpushed.cwd)} (${unpushed.branch})`);
    expect(output).toContain('Run boite projects cleanup apply to do it.');

    const applied = await client.call('storage.cleanup', { apply: true });
    expect(applied.applied).toBe(true);
    expect(plan(applied)).toEqual(plan(listed));
    expect(existsSync(clean.cwd)).toBe(false);
    expect(existsSync(unpushed.cwd)).toBe(false);
    expect(readFileSync(join(dirty.cwd, 'notes.txt'), 'utf8')).toBe('unsaved\n');
    expect(git(project.path, 'rev-parse', unpushed.branch!)).toBe(sha);
    expect(branches(project)).not.toContain(clean.branch!);
    // The periodic pass still starts its own after the RPC's.
    const later = await worktreeThread(project, 'Later');
    await client.call('threads.archive', { threadId: later.id });
    journal.putThread({ ...journal.getThread(later.id)!, archivedAt: Date.now() - 2 * 3_600_000 });
    expect(await harness.core.worktreeCleanup.run()).toContainEqual(expect.objectContaining({ branch: later.branch }));
    expect(existsSync(later.cwd)).toBe(false);
    for (const principal of ['session', 'agent', 'device'] as const) {
      expect(() => assertAllowed('storage.cleanup', { identity: { principal, threadId: 'thr_fixture', sessionId: 'fixture' } } as never, {})).toThrow();
    }
  });
});
