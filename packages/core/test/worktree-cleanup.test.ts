import { closeSync, existsSync, fstatSync, linkSync, mkdirSync, openSync, readdirSync, readFileSync, readlinkSync, realpathSync, renameSync, rmSync, rmdirSync, symlinkSync, utimesSync, writeFileSync, writeSync } from 'node:fs';
import * as fs from 'node:fs';
import * as promisedFs from 'node:fs/promises';
import { basename, dirname, join } from 'node:path';
import { afterEach, beforeEach, describe, expect, spyOn, test } from 'bun:test';
import type { ThreadSummary } from '@boite/contracts';
import { assertAllowed } from '../src/access.ts';
import { runCli } from '../src/cli.ts';
import { keyOf } from '../src/checkouts.ts';
import { realKey, restoreInterruptedCheckout, RETIRED_REASON } from '../src/checkout-removal.ts';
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
  return { code: run.exitCode, stdout: run.stdout.toString(), stderr: run.stderr.toString() };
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

  test('keeps an unmerged head when the merged pull request names another commit', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Moved on');
    const merged = commitWork(thread.cwd);
    writeFileSync(join(thread.cwd, 'later.txt'), 'after the merge\n');
    git(thread.cwd, 'add', 'later.txt');
    git(thread.cwd, 'commit', '-q', '-m', 'later');
    await client.call('threads.archive', { threadId: thread.id });
    mergedPullRequest(git(thread.cwd, 'branch', '--show-current'), merged);

    expect(await cleanup.run()).toEqual([]);
    expect(existsSync(thread.cwd)).toBe(true);
    expect((await summary(thread.id)).worktreeRemoved ?? null).toBeNull();
  });

  test('keeps a live thread\'s worktree, a fresh archive, a dirty one, an unproved one and a project that turned it off', async () => {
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

    // No gh: an unmerged head without a proof stays.
    expect((await cleanup.run()).map((entry) => entry.path)).toEqual([expect.stringContaining(fresh.cwd.split(/[\\/]/).pop()!)]);
    for (const thread of [live, dirty, unproved]) expect(existsSync(thread.cwd)).toBe(true);

    const off = await worktreeThread(project, 'Off');
    await client.call('threads.archive', { threadId: off.id });
    const updated = await client.call('projects.setAutoRemoveWorktrees', { projectId: project.id, enabled: false });
    expect(updated.autoRemoveWorktrees).toBe(false);
    expect(await cleanup.run()).toEqual([]);
    expect(existsSync(off.cwd)).toBe(true);
  });

  test.each([false, true])('keeps ignored files in archived worktrees, written at removal: %s', async late => {
    const project = await repoProject();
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

  test.skipIf(process.platform !== 'linux').each(['fixed', 'directory-dependent'])('keeps a late save that the %s Git filter maps to the original blob', async filter => {
    const project = await repoProject();
    writeFileSync(join(project.path, '.gitattributes'), '*.fixture filter=recovery\n');
    git(project.path, 'config', 'filter.recovery.clean', 'tr a-z A-Z');
    git(project.path, 'config', 'filter.recovery.smudge', filter === 'fixed' ? 'tr A-Z a-z'
      : 'case "$PWD" in */boite-recovery-git-*/checkout) cat >/dev/null; printf "TeXt\\n";; *) tr A-Z a-z;; esac');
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

  test('a recovery releases only the locks its interrupted removal took', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Stopped while locked');
    const path = thread.cwd;
    const staged = join(dirname(path), '.boite-removing-locked', 'checkout');
    const admin = await realKey(git(path, 'rev-parse', '--absolute-git-dir'));
    const commit = git(path, 'rev-parse', 'HEAD');
    mkdirSync(dirname(staged));
    git(project.path, 'worktree', 'move', path, staged);
    // Its HEAD lock is a hard link to its mark; the index lock is another git's, with the same bytes.
    writeFileSync(join(admin, 'boite-removal-own.mark'), 'boite checkout removal\n');
    linkSync(join(admin, 'boite-removal-own.mark'), join(admin, 'HEAD.lock'));
    writeFileSync(join(admin, 'index.lock'), 'boite checkout removal\n');
    const key = `checkout-removal:${await realKey(path)}`;
    harness.core.journal.setSetting(key, { path, staged, admin, commit, mark: 'boite-removal-own.mark' });

    await restoreInterruptedCheckout(harness.core, harness.core.projects.require(project.id), path, thread.branch!, async (args, index) => gitResult(project.path, args, index));
    expect(readFileSync(join(admin, 'index.lock'), 'utf8')).toBe('boite checkout removal\n');
    expect(git(path, 'rev-parse', 'HEAD')).toBe(commit);
    expect(existsSync(join(admin, 'HEAD.lock'))).toBe(false);
    expect(existsSync(join(admin, 'boite-removal-own.mark'))).toBe(false);
    expect(harness.core.journal.getSetting(key)).toBeUndefined();
  });

  test('a recovery releases no lock when the checkout git lists at the staged path names another admin folder', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Staged under its own admin');
    const other = await worktreeThread(project, 'Recorded admin');
    const path = thread.cwd;
    const staged = join(dirname(path), '.boite-removing-other', 'checkout');
    // Same path and branch as recorded, but the recorded admin folder is another registration's.
    const admin = await realKey(git(other.cwd, 'rev-parse', '--absolute-git-dir'));
    const commit = git(path, 'rev-parse', 'HEAD');
    mkdirSync(dirname(staged));
    git(project.path, 'worktree', 'move', path, staged);
    writeFileSync(join(admin, 'boite-removal-own.mark'), 'boite checkout removal\n');
    linkSync(join(admin, 'boite-removal-own.mark'), join(admin, 'HEAD.lock'));
    const key = `checkout-removal:${await realKey(path)}`;
    harness.core.journal.setSetting(key, { path, staged, admin, commit, mark: 'boite-removal-own.mark' });

    const recovery = restoreInterruptedCheckout(harness.core, harness.core.projects.require(project.id), path, thread.branch!, async (args, index) => gitResult(project.path, args, index));
    expect(String((await rejection(recovery)).reason)).toContain('cannot prove the checkout staged');
    expect(existsSync(join(admin, 'HEAD.lock'))).toBe(true);
    expect(existsSync(join(admin, 'boite-removal-own.mark'))).toBe(true);
  });

  /** The lock a retiring removal publishes in `admin`, and the journal's record of it. */
  function ownLock(admin: string, attempt: string): { path: string; attempt: string; dev: string; ino: string } {
    const path = join(admin, 'locked');
    writeFileSync(path, `${RETIRED_REASON}; attempt ${attempt}\n`, { flag: 'wx' });
    const own = fs.lstatSync(path, { bigint: true });
    return { path, attempt, dev: String(own.dev), ino: String(own.ino) };
  }

  test('a recovery releases and passes no lock it cannot prove its own', async () => {
    const project = await repoProject();
    const stale = await worktreeThread(project, 'Staged under a lock with the bare reason');
    const cut = await worktreeThread(project, 'Stopped as its lock was created');
    const run = async (args: string[], index?: string) => gitResult(project.path, args, index);
    const projectRow = harness.core.projects.require(project.id);
    // Staged, and locked with the reason alone: a person's, or one this attempt never recorded.
    const staged = join(dirname(stale.cwd), '.boite-removing-stale', 'checkout');
    const staleAdmin = await realKey(git(stale.cwd, 'rev-parse', '--absolute-git-dir'));
    const staleCommit = git(stale.cwd, 'rev-parse', 'HEAD');
    mkdirSync(dirname(staged));
    git(project.path, 'worktree', 'move', stale.cwd, staged);
    git(project.path, 'worktree', 'lock', '--reason', RETIRED_REASON, staged);
    const staleKey = `checkout-removal:${await realKey(stale.cwd)}`;
    harness.core.journal.setSetting(staleKey, { path: stale.cwd, staged, admin: staleAdmin, commit: staleCommit, lock: { path: join(staleAdmin, 'locked'), attempt: 'stale' } });

    const recovery = restoreInterruptedCheckout(harness.core, projectRow, stale.cwd, stale.branch!, run);
    expect(String((await rejection(recovery)).reason)).toContain('cannot prove its own');
    expect(readFileSync(join(staleAdmin, 'locked'), 'utf8').trim()).toBe(RETIRED_REASON);
    expect(git(staged, 'rev-parse', 'HEAD')).toBe(staleCommit);
    expect(harness.core.journal.getSetting(staleKey)).toBeDefined();

    // Still at its path: the attempt was recorded, the lock created and nothing written in it yet.
    const cutAdmin = await realKey(git(cut.cwd, 'rev-parse', '--absolute-git-dir'));
    const cutCommit = git(cut.cwd, 'rev-parse', 'HEAD');
    writeFileSync(join(cutAdmin, 'locked'), '');
    const cutKey = `checkout-removal:${await realKey(cut.cwd)}`;
    const cutStaged = join(dirname(cut.cwd), '.boite-removing-cut', 'checkout');
    mkdirSync(dirname(cutStaged));
    harness.core.journal.setSetting(cutKey, { path: cut.cwd, staged: cutStaged, admin: cutAdmin, commit: cutCommit, lock: { path: join(cutAdmin, 'locked'), attempt: 'cut' } });

    await restoreInterruptedCheckout(harness.core, projectRow, cut.cwd, cut.branch!, run);
    expect(readFileSync(join(cutAdmin, 'locked'), 'utf8')).toBe('');
    expect(git(cut.cwd, 'rev-parse', 'HEAD')).toBe(cutCommit);
    expect(git(cut.cwd, 'status', '--porcelain')).toBe('');
    expect(harness.core.journal.getSetting(cutKey)).toBeUndefined();
    expect(existsSync(dirname(cutStaged))).toBe(false);
  });

  test('a recovery leaves a retired registration locked once its folder is empty, and unlocks one it can still put back', async () => {
    const project = await repoProject();
    const emptied = await worktreeThread(project, 'Stopped once emptied');
    const partway = await worktreeThread(project, 'Stopped before emptying');
    const run = async (args: string[], index?: string) => gitResult(project.path, args, index);
    const stopped = await Promise.all([emptied, partway].map(async (thread, at) => {
      const path = thread.cwd;
      const temporary = join(dirname(path), `.boite-removing-retired-${at}`);
      const staged = join(temporary, 'checkout');
      const admin = await realKey(git(path, 'rev-parse', '--absolute-git-dir'));
      const commit = git(path, 'rev-parse', 'HEAD');
      mkdirSync(temporary);
      git(project.path, 'worktree', 'move', path, staged);
      writeFileSync(join(admin, 'boite-removal-own.mark'), 'boite checkout removal\n');
      linkSync(join(admin, 'boite-removal-own.mark'), join(admin, 'HEAD.lock'));
      const lock = ownLock(admin, `retired-${at}`);
      const key = `checkout-removal:${await realKey(path)}`;
      harness.core.journal.setSetting(key, { path, staged, admin, commit, mark: 'boite-removal-own.mark', lock });
      return { thread, path, temporary, staged, admin, commit, key };
    }));
    // The first stopped after its folder was emptied: its tracked file saved, its pointer held.
    const [gone, back] = stopped as [typeof stopped[0], typeof stopped[0]];
    mkdirSync(join(gone.temporary, 'saved'));
    renameSync(join(gone.staged, 'README.md'), join(gone.temporary, 'saved', 'README.md'));
    renameSync(join(gone.staged, '.git'), join(gone.temporary, 'git-pointer'));
    rmdirSync(gone.staged);
    const projectRow = harness.core.projects.require(project.id);

    await restoreInterruptedCheckout(harness.core, projectRow, gone.path, gone.thread.branch!, run);
    expect(registration(project, gone.thread.branch!)).toContain(`locked ${RETIRED_REASON}`);
    expect(existsSync(gone.path)).toBe(false);
    expect(existsSync(gone.temporary)).toBe(false);
    expect(readdirSync(gone.admin).filter((name) => name.endsWith('.lock') || name.startsWith('boite-removal'))).toEqual([]);
    expect(harness.core.journal.getSetting(gone.key)).toBeUndefined();

    await restoreInterruptedCheckout(harness.core, projectRow, back.path, back.thread.branch!, run);
    expect(git(back.path, 'rev-parse', 'HEAD')).toBe(back.commit);
    expect(registration(project, back.thread.branch!)).not.toContain('locked');
    expect(existsSync(join(back.admin, 'HEAD.lock'))).toBe(false);
    expect(harness.core.journal.getSetting(back.key)).toBeUndefined();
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
  function cleanupLogs(): { events: () => { event: string; message: string }[] } {
    const log = spyOn(harness.core, 'log');
    return {
      events: () => log.mock.calls
        .filter(([, , context]) => context?.source === 'worktree-cleanup')
        .map(([, message, context]) => ({ event: String(context?.event), message })),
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

  test('a head whose changes reached the default branch without a pull request goes, and its branch keeps every commit', async () => {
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
    // The same change lands on main as a new commit: rebased, cherry-picked or squashed.
    writeFileSync(join(project.path, 'work.txt'), 'done\n');
    git(project.path, 'add', 'work.txt');
    git(project.path, 'commit', '-qm', 'work, squashed');
    expect(git(project.path, 'branch', '--contains', sha)).not.toContain('main');
    for (const thread of [applied, pending]) await client.call('threads.archive', { threadId: thread.id });

    // Only the worktree's files go: a matching tree is no proof for the commits behind it.
    expect(await cleanup.run()).toEqual([expect.objectContaining({ reason: 'applied', branch: applied.branch, branchDeleted: false })]);
    expect(existsSync(applied.cwd)).toBe(false);
    expect(existsSync(pending.cwd)).toBe(true);
    expect(branches(project).sort()).toEqual(['main', applied.branch!, pending.branch!].sort());
    expect(git(project.path, 'rev-parse', applied.branch!)).toBe(sha);
    expect(git(project.path, 'branch', '--format=%(refname:short)', '--contains', draft)).toBe(applied.branch!);
    expect((await summary(applied.id)).worktreeRemoved).toMatchObject({ reason: 'applied', branch: applied.branch, branchDeleted: false });
  });

  /** The same files land on main as a new commit: rebased, cherry-picked or squashed. */
  function landOnMain(project: { path: string }, ...names: string[]): void {
    for (const name of names) writeFileSync(join(project.path, name), 'done\n');
    git(project.path, 'add', ...names);
    git(project.path, 'commit', '-qm', 'landed');
  }

  /** `during` runs once, just before the sweep starts `git worktree <verb>` with one of `verbs`. */
  function beforeWorktree(verbs: string[], during: (args: string[]) => void): void {
    let done = false;
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    const spy = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      if (!done && command === 'git' && args[0] === 'worktree' && verbs.includes(args[1]!)) {
        done = true;
        during(args);
      }
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => spy.mockRestore();
  }

  /** `during` runs once, while the removal has set the tracked files and `.git` aside (its status of `saved`). */
  function whileSetAside(during: (staged: string) => void): void {
    let done = false;
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    const spy = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      if (!done && command === 'git' && args[0] === '-C' && basename(args[1]!) === 'saved' && args.includes('status')) {
        done = true;
        during(join(dirname(args[1]!), 'checkout'));
      }
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => spy.mockRestore();
  }

  /**
   * `during` runs once, just before the retiring lock is published, by either
   * writer: before `git worktree lock` starts, or before `admin`'s `locked`
   * is opened (`file`, `during` by default). `write` replaces the write that
   * publication makes in the file it opened.
   */
  function atPublication(admin: string, during: () => void, options: { file?: () => void; write?: (handle: promisedFs.FileHandle, bytes: Uint8Array) => Promise<unknown> } = {}): void {
    beforeWorktree(['lock'], during);
    const restoreLock = restoreSpawn;
    const open = promisedFs.open;
    let done = false;
    const spy = spyOn(promisedFs, 'open').mockImplementation((async (path: fs.PathLike, flags?: string | number, mode?: fs.Mode) => {
      const creates = typeof flags === 'number' && (flags & fs.constants.O_CREAT) !== 0;
      if (done || !creates || basename(String(path)) !== 'locked' || basename(dirname(String(path))) !== basename(admin)) return open(path, flags, mode);
      done = true;
      (options.file ?? during)();
      const handle = await open(path, flags, mode);
      const write = options.write;
      if (write === undefined) return handle;
      return new Proxy(handle, {
        get: (target, name) => {
          if (name === 'write') return (bytes: Uint8Array) => write(target, bytes);
          const value = Reflect.get(target, name, target);
          return typeof value === 'function' ? value.bind(target) : value;
        },
      });
    }) as typeof promisedFs.open);
    restoreSpawn = () => { spy.mockRestore(); restoreLock?.(); };
  }

  test('an applied head loses only its files: ORIG_HEAD stays, the registration stays locked and no pass comes back to it', async () => {
    const project = await repoProject();
    git(project.path, 'config', 'core.logAllRefUpdates', 'false');
    const thread = await worktreeThread(project, 'Reset with reflogs off');
    const admin = git(thread.cwd, 'rev-parse', '--absolute-git-dir');
    // No reflog at all: only ORIG_HEAD names the commit a reset leaves.
    for (const logs of [join(project.path, '.git', 'logs'), join(admin, 'logs')]) rmSync(logs, { recursive: true, force: true });
    const sha = commitWork(thread.cwd);
    writeFileSync(join(thread.cwd, 'later.txt'), 'left by a reset\n');
    git(thread.cwd, 'add', 'later.txt');
    git(thread.cwd, 'commit', '-qm', 'later');
    const left = git(thread.cwd, 'rev-parse', 'HEAD');
    git(thread.cwd, 'reset', '-q', '--hard', sha);
    landOnMain(project, 'work.txt');
    await client.call('threads.archive', { threadId: thread.id });
    // Git itself counts no ORIG_HEAD as a root: the removal must leave its view as it was.
    const fsck = () => gitResult(project.path, ['fsck', '--unreachable']).stdout;
    const before = fsck();

    expect(await cleanup.run()).toEqual([expect.objectContaining({ reason: 'applied', branch: thread.branch, branchDeleted: false })]);
    expect(existsSync(thread.cwd)).toBe(false);
    expect(git(project.path, 'rev-parse', `worktrees/${basename(admin)}/ORIG_HEAD`)).toBe(left);
    expect(git(project.path, 'cat-file', '-t', left)).toBe('commit');
    expect(fsck()).toBe(before);
    const record = registration(project, thread.branch!);
    expect(record).toContain(`locked ${RETIRED_REASON}`);
    expect(readdirSync(admin).filter((name) => name.endsWith('.lock') || name.startsWith('boite-removal'))).toEqual([]);
    // Settled: no later pass, list or sweep comes back to it.
    const logs = cleanupLogs();
    expect(await cleanup.run()).toEqual([]);
    expect(logs.events()).toEqual([]);
    expect(await client.call('worktrees.list', { projectId: project.id })).toEqual([]);
    // A person can still drop it with git.
    git(project.path, 'worktree', 'unlock', record!.split('\n')[0]!.slice('worktree '.length));
    git(project.path, 'worktree', 'prune');
    expect(registration(project, thread.branch!)).toBeUndefined();
    expect(existsSync(admin)).toBe(false);
  });

  test('a ref of its own written while an applied worktree goes stays with its registration', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'A ref written at removal');
    const admin = git(thread.cwd, 'rev-parse', '--absolute-git-dir');
    commitWork(thread.cwd);
    const aside = git(thread.cwd, 'commit-tree', git(thread.cwd, 'rev-parse', 'HEAD^{tree}'), '-m', 'aside');
    landOnMain(project, 'work.txt');
    await client.call('threads.archive', { threadId: thread.id });
    // Another git writes a ref of that worktree after every check, as its registration is settled.
    whileSetAside(() => git(project.path, '--git-dir', admin, 'update-ref', 'refs/worktree/late', aside));

    expect(await cleanup.run()).toEqual([expect.objectContaining({ reason: 'applied', branch: thread.branch, branchDeleted: false })]);
    expect(existsSync(thread.cwd)).toBe(false);
    expect(git(project.path, 'rev-parse', `worktrees/${basename(admin)}/refs/worktree/late`)).toBe(aside);
  });

  test('the HEAD reflog of an applied worktree stays when the default branch moves after the proof', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Visited main, then main moved');
    const admin = git(thread.cwd, 'rev-parse', '--absolute-git-dir');
    commitWork(thread.cwd);
    landOnMain(project, 'work.txt');
    const visited = git(project.path, 'rev-parse', 'main');
    // The worktree's HEAD reflog names main's tip of the moment.
    git(thread.cwd, 'checkout', '-q', '--detach', 'main');
    git(thread.cwd, 'checkout', '-q', thread.branch!);
    await client.call('threads.archive', { threadId: thread.id });
    // Once the proof is read, main is rewritten without that commit.
    beforeWorktree(['move'], () => {
      git(project.path, 'update-ref', 'refs/heads/main', git(project.path, 'commit-tree', `${visited}^{tree}`, '-p', `${visited}^`, '-m', 'rewritten'));
    });

    expect(await cleanup.run()).toEqual([expect.objectContaining({ reason: 'applied', branch: thread.branch, branchDeleted: false })]);
    expect(existsSync(thread.cwd)).toBe(false);
    expect(git(project.path, 'branch', '--contains', visited)).toBe('');
    expect(readFileSync(join(admin, 'logs', 'HEAD'), 'utf8')).toContain(visited);
  });

  test('a branch that comes to hold an applied head between the two checks deletes nothing', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Contained after the first check');
    const sha = commitWork(thread.cwd);
    landOnMain(project, 'work.txt');
    await client.call('threads.archive', { threadId: thread.id });
    const appliedIn = cleanup.sweep.appliedIn.bind(cleanup.sweep);
    let calls = 0;
    spyOn(cleanup.sweep, 'appliedIn').mockImplementation(async (...args) => {
      const found = await appliedIn(...args);
      // A fetch brings a branch that holds the head right after the cleanup chose `applied`.
      if (calls++ === 0) git(project.path, 'branch', 'witness', sha);
      return found;
    });

    expect(await cleanup.run()).toEqual([expect.objectContaining({ reason: 'applied', branch: thread.branch, branchDeleted: false })]);
    expect(git(project.path, 'rev-parse', thread.branch!)).toBe(sha);
    expect(registration(project, thread.branch!)).toContain(`locked ${RETIRED_REASON}`);
    expect((await summary(thread.id)).worktreeRemoved).toMatchObject({ reason: 'applied', branchDeleted: false });
  });

  test('a file that appears as an applied worktree empties unlocks its registration and puts the checkout back', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'A file during the retirement');
    commitWork(thread.cwd);
    landOnMain(project, 'work.txt');
    await client.call('threads.archive', { threadId: thread.id });
    whileSetAside((staged) => writeFileSync(join(staged, 'late.txt'), 'late\n'));

    expect(await cleanup.run()).toEqual([]);
    expect(readFileSync(join(thread.cwd, 'work.txt'), 'utf8')).toBe('done\n');
    expect(readFileSync(join(thread.cwd, 'late.txt'), 'utf8')).toBe('late\n');
    expect(registration(project, thread.branch!)).not.toContain('locked');
  });

  test('a prune while an applied worktree is set aside leaves its registration and its refs', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Pruned while set aside');
    const admin = git(thread.cwd, 'rev-parse', '--absolute-git-dir');
    commitWork(thread.cwd);
    const aside = git(thread.cwd, 'commit-tree', git(thread.cwd, 'rev-parse', 'HEAD^{tree}'), '-m', 'aside');
    git(thread.cwd, 'update-ref', 'refs/worktree/kept', aside);
    landOnMain(project, 'work.txt');
    await client.call('threads.archive', { threadId: thread.id });
    // Its `.git` is in `saved`: the registration points at a missing file, which is all an unlocked prune needs.
    whileSetAside(() => git(project.path, 'worktree', 'prune'));

    expect(await cleanup.run()).toEqual([expect.objectContaining({ reason: 'applied', branch: thread.branch, branchDeleted: false })]);
    expect(existsSync(thread.cwd)).toBe(false);
    expect(registration(project, thread.branch!)).toContain(`locked ${RETIRED_REASON}`);
    expect(git(project.path, 'rev-parse', `worktrees/${basename(admin)}/refs/worktree/kept`)).toBe(aside);
  });

  /** The checkout is still at `cwd`, on its branch at `sha`, with nothing to commit. */
  function usable(cwd: string, sha: string): void {
    expect(existsSync(cwd)).toBe(true);
    expect(git(cwd, 'rev-parse', 'HEAD')).toBe(sha);
    expect(git(cwd, 'status', '--porcelain')).toBe('');
    expect(harness.core.journal.db.query("SELECT key FROM settings WHERE key GLOB 'checkout-removal:*'").all()).toEqual([]);
  }

  test('a lock another hand holds, before the cleanup or as its lock is published, keeps the worktree whole', async () => {
    const project = await repoProject();
    const early = await worktreeThread(project, 'Locked before the cleanup');
    const late = await worktreeThread(project, 'Locked as the cleanup locks');
    // Two different commits, both landed: one head on another's branch would be `clean`, not `applied`.
    const shas = [commitWork(early.cwd)];
    writeFileSync(join(late.cwd, 'late.txt'), 'done\n');
    git(late.cwd, 'add', 'late.txt');
    git(late.cwd, 'commit', '-qm', 'late');
    shas.push(git(late.cwd, 'rev-parse', 'HEAD'));
    landOnMain(project, 'work.txt', 'late.txt');
    for (const thread of [early, late]) await client.call('threads.archive', { threadId: thread.id });
    git(project.path, 'worktree', 'lock', '--reason', 'mine', early.cwd);
    const lateAdmin = git(late.cwd, 'rev-parse', '--absolute-git-dir');
    atPublication(lateAdmin, () => writeFileSync(join(lateAdmin, 'locked'), 'mine too\n'));

    expect(await cleanup.run()).toEqual([]);
    usable(early.cwd, shas[0]!);
    usable(late.cwd, shas[1]!);
    expect(registration(project, early.branch!)).toContain('locked mine');
    expect(readFileSync(join(lateAdmin, 'locked'), 'utf8')).toBe('mine too\n');
  });

  test('a lock publication cut short keeps the checkout at its path, usable and locked', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Lock written in part');
    const sha = commitWork(thread.cwd);
    landOnMain(project, 'work.txt');
    await client.call('threads.archive', { threadId: thread.id });
    const locked = join(git(thread.cwd, 'rev-parse', '--absolute-git-dir'), 'locked');
    // `git worktree lock` truncates, then its write stops partway; the exclusive create gets a short write.
    atPublication(dirname(locked), () => writeFileSync(locked, 'boite: ret'), { file: () => undefined, write: (handle, bytes) => handle.write(bytes, 0, 10, 0) });

    expect(await cleanup.run()).toEqual([]);
    usable(thread.cwd, sha);
    expect(readFileSync(locked, 'utf8')).toBe('boite: ret');
    // The partial lock is not this cleanup's to drop: a later pass keeps the worktree too.
    expect(await cleanup.run()).toEqual([]);
    expect(existsSync(locked)).toBe(true);
  });

  test('a link where the lock goes is never followed and keeps the worktree', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'A link where the lock goes');
    const sha = commitWork(thread.cwd);
    landOnMain(project, 'work.txt');
    await client.call('threads.archive', { threadId: thread.id });
    const target = join(harness.dataDir, 'not-a-lock.txt');
    writeFileSync(target, 'keep me\n');
    const locked = join(git(thread.cwd, 'rev-parse', '--absolute-git-dir'), 'locked');
    atPublication(dirname(locked), () => symlinkSync(target, locked));

    expect(await cleanup.run()).toEqual([]);
    usable(thread.cwd, sha);
    expect(fs.lstatSync(locked).isSymbolicLink()).toBe(true);
    expect(readFileSync(target, 'utf8')).toBe('keep me\n');
  });

  test('Settings lists a retiring worktree while its staged folder is there, and hides it once gone', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Stopped while retiring');
    await client.call('threads.archive', { threadId: thread.id });
    const staged = join(dirname(thread.cwd), '.boite-removing-listed', 'checkout');
    mkdirSync(dirname(staged));
    git(project.path, 'worktree', 'move', thread.cwd, staged);
    git(project.path, 'worktree', 'lock', '--reason', RETIRED_REASON, staged);
    const listed = async () => (await client.call('worktrees.list', { projectId: project.id })).map((entry) => basename(dirname(entry.path)));

    expect(await listed()).toEqual(['.boite-removing-listed']);
    rmSync(staged, { recursive: true });
    expect(await listed()).toEqual([]);
  });

  test('a merge driver that keeps the default side, or a replaced object, never proves a head applied', async () => {
    const project = await repoProject();
    const driven = await worktreeThread(project, 'Edited what main edited too');
    writeFileSync(join(driven.cwd, 'README.md'), 'mine\n');
    git(driven.cwd, 'commit', '-qam', 'mine');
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

    expect(await cleanup.run()).toEqual([]);
    for (const thread of [driven, replaced]) expect(existsSync(thread.cwd)).toBe(true);
    expect(branches(project).sort()).toEqual(['main', driven.branch!, replaced.branch!].sort());
  });

  test('ignored build output keeps a settled worktree whole', async () => {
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
    // A link to a shared store: neither the link nor what it points at may go.
    const store = join(harness.dataDir, 'shared-store');
    mkdirSync(join(store, 'pkg'), { recursive: true });
    writeFileSync(join(store, 'pkg', 'keep.js'), 'built\n');
    if (process.platform !== 'win32') {
      mkdirSync(join(built.cwd, 'web'));
      symlinkSync(store, join(built.cwd, 'web', 'node_modules'));
    }
    await client.call('threads.archive', { threadId: built.id });
    const logs = cleanupLogs();

    expect(await cleanup.run()).toEqual([]);
    expect(readFileSync(join(built.cwd, 'node_modules', 'pkg', 'index.js'), 'utf8')).toBe('built\n');
    expect(readFileSync(join(built.cwd, 'target', 'debug', 'app'), 'utf8')).toBe('built\n');
    expect(readFileSync(join(store, 'pkg', 'keep.js'), 'utf8')).toBe('built\n');
    expect(branches(project)).toContain(built.branch!);
    expect(logs.events().filter((entry) => entry.event === 'worktrees.kept')).toEqual([
      expect.objectContaining({ message: expect.stringContaining('ignored') }),
    ]);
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

  test('no git can move the head or stage anything between the last check and the removal', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Head moved at removal');
    const admin = git(thread.cwd, 'rev-parse', '--absolute-git-dir');
    const late = git(thread.cwd, 'commit-tree', '-p', 'HEAD', '-m', 'late', 'HEAD^{tree}');
    await client.call('threads.archive', { threadId: thread.id });
    let moved: ReturnType<typeof gitResult> | null = null;
    let staged: ReturnType<typeof gitResult> | null = null;
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    const removing = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      if (moved === null && command === 'git' && args[0] === 'worktree' && args[1] === 'remove') {
        moved = gitResult(project.path, ['--git-dir', admin, 'update-ref', '--no-deref', 'HEAD', late]);
        // Index-only work would go with the registration's private index.
        staged = gitResult(project.path, ['--git-dir', admin, 'read-tree', '--empty']);
      }
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => removing.mockRestore();

    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, reason: 'clean' })]);
    expect(moved).not.toBeNull();
    expect(moved!.code).not.toBe(0);
    expect(moved!.stderr).toContain('HEAD.lock');
    expect(staged!.code).not.toBe(0);
    expect(staged!.stderr).toContain('index.lock');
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

  test('a graft that makes the default branch seem to contain a head proves nothing', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Grafted under main');
    const sha = commitWork(thread.cwd);
    git(project.path, 'commit', '-q', '--allow-empty', '-m', 'main moves on');
    // main's tip names the unpublished commit as its parent, and git stops saying grafts are deprecated.
    git(project.path, 'config', 'advice.graftFileDeprecated', 'false');
    writeFileSync(join(project.path, '.git', 'info', 'grafts'), `${git(project.path, 'rev-parse', 'HEAD')} ${sha}\n`);
    expect(git(project.path, 'branch', '--contains', sha)).toContain('main');
    await client.call('threads.archive', { threadId: thread.id });

    expect(await cleanup.run()).toEqual([]);
    expect(existsSync(thread.cwd)).toBe(true);
    expect(git(project.path, 'rev-parse', thread.branch!)).toBe(sha);
  });

  test('a graft written while the worktree goes keeps its branch', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Grafted at deletion');
    const sha = commitWork(thread.cwd);
    git(project.path, 'branch', 'witness', sha);
    git(project.path, 'commit', '-q', '--allow-empty', '-m', 'main moves on');
    const tip = git(project.path, 'rev-parse', 'HEAD');
    git(project.path, 'config', 'advice.graftFileDeprecated', 'false');
    await client.call('threads.archive', { threadId: thread.id });
    const spawn = harness.core.procs.spawn.bind(harness.core.procs);
    const grafting = spyOn(harness.core.procs, 'spawn').mockImplementation((id, command, args, options) => {
      // The real witness goes and a graft takes its place before the branch is deleted.
      if (command === 'git' && args[0] === 'worktree' && args[1] === 'remove') {
        git(project.path, 'branch', '-D', 'witness');
        writeFileSync(join(project.path, '.git', 'info', 'grafts'), `${tip} ${sha}\n`);
      }
      return spawn(id, command, args, options);
    });
    restoreSpawn = () => grafting.mockRestore();

    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, branchDeleted: false })]);
    expect(git(project.path, 'rev-parse', thread.branch!)).toBe(sha);
  });

  test.skipIf(process.platform === 'win32')('a graft file whose name ends in a space proves nothing either', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Grafted through the environment');
    const sha = commitWork(thread.cwd);
    git(project.path, 'commit', '-q', '--allow-empty', '-m', 'main moves on');
    git(project.path, 'config', 'advice.graftFileDeprecated', 'false');
    // Git reads this exact name, trailing space included; the one without the space does not exist.
    const grafts = join(harness.dataDir, 'grafts ');
    writeFileSync(grafts, `${git(project.path, 'rev-parse', 'HEAD')} ${sha}\n`);
    const grafted = Bun.spawnSync({ cmd: ['git', 'branch', '--contains', sha], cwd: project.path, env: { ...FIXTURE_GIT_ENV, GIT_GRAFT_FILE: grafts } });
    expect(grafted.stdout.toString()).toContain('main');
    await client.call('threads.archive', { threadId: thread.id });
    const before = process.env.GIT_GRAFT_FILE;
    process.env.GIT_GRAFT_FILE = grafts;
    try {
      expect(await cleanup.run()).toEqual([]);
    } finally {
      if (before === undefined) delete process.env.GIT_GRAFT_FILE;
      else process.env.GIT_GRAFT_FILE = before;
    }
    expect(existsSync(thread.cwd)).toBe(true);
    expect(git(project.path, 'rev-parse', thread.branch!)).toBe(sha);
  });

  test('a lock another git took first is never released by the removal', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Index locked elsewhere');
    const admin = git(thread.cwd, 'rev-parse', '--absolute-git-dir');
    // Same bytes as the removal's former marker: only the file itself tells whose lock it is.
    writeFileSync(join(admin, 'index.lock'), 'boite checkout removal\n');
    await client.call('threads.archive', { threadId: thread.id });
    const logs = cleanupLogs();

    expect(await cleanup.run()).toEqual([]);
    expect(readFileSync(join(admin, 'index.lock'), 'utf8')).toBe('boite checkout removal\n');
    expect(existsSync(join(admin, 'HEAD.lock'))).toBe(false);
    expect(readdirSync(admin).filter((name) => name.startsWith('boite-removal'))).toEqual([]);
    expect(existsSync(thread.cwd)).toBe(true);
    expect(logs.events().filter((entry) => entry.event === 'worktrees.kept')).toEqual([
      expect.objectContaining({ message: expect.stringContaining('another git holds its index') }),
    ]);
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
    const logs = cleanupLogs();

    expect(await cleanup.run()).toEqual([]);
    expect(git(project.path, 'rev-parse', thread.branch!)).toBe(sha);
    expect(logs.events().filter((entry) => entry.event === 'worktrees.kept')).toEqual([
      expect.objectContaining({ message: expect.stringContaining('not in origin/trunk, and') }),
    ]);
  });

  test.skipIf(process.platform === 'win32')('a link at the marker\'s former fixed name, boite-removal.mark, is never written through', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'Marker name taken');
    const admin = git(thread.cwd, 'rev-parse', '--absolute-git-dir');
    const victim = join(harness.dataDir, 'victim.txt');
    writeFileSync(victim, 'mine\n');
    symlinkSync(victim, join(admin, 'boite-removal.mark'));
    await client.call('threads.archive', { threadId: thread.id });

    expect(await cleanup.run()).toEqual([expect.objectContaining({ branch: thread.branch, reason: 'clean' })]);
    expect(readFileSync(victim, 'utf8')).toBe('mine\n');
  });

  test('a filesystem that gives the lock marker no inode keeps the worktree, and no lock is taken', async () => {
    const project = await repoProject();
    const thread = await worktreeThread(project, 'No inode to compare');
    const admin = git(thread.cwd, 'rev-parse', '--absolute-git-dir');
    await client.call('threads.archive', { threadId: thread.id });
    const logs = cleanupLogs();
    const realSync = fs.lstatSync;
    const sync = spyOn(fs, 'lstatSync').mockImplementation(((path: fs.PathLike, options?: object) => {
      const found = realSync(path, options as never);
      if (found === undefined || !String(path).endsWith('.mark')) return found;
      return new Proxy(found, { get: (target, name) => {
        if (name === 'ino') return typeof target.ino === 'bigint' ? 0n : 0;
        const value = Reflect.get(target, name);
        return typeof value === 'function' ? value.bind(target) : value;
      } });
    }) as typeof fs.lstatSync);
    try { expect(await cleanup.run()).toEqual([]); }
    finally { sync.mockRestore(); }
    expect(existsSync(thread.cwd)).toBe(true);
    expect(readdirSync(admin).filter((name) => name.endsWith('.lock') || name.startsWith('boite-removal'))).toEqual([]);
    expect(logs.events().filter((entry) => entry.event === 'worktrees.kept')).toEqual([
      expect.objectContaining({ message: expect.stringContaining('gives the lock marker no inode to compare') }),
    ]);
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
    const logs = cleanupLogs();
    const kept = () => logs.events().filter((entry) => entry.event === 'worktrees.kept').map((entry) => entry.message);

    expect(await cleanup.run()).toEqual([]);
    expect(git(project.path, 'rev-parse', thread.branch!)).toBe(sha);
    // A failed git read would say so instead: the dangling name was read, and nothing stood in for it.
    expect(kept()).toEqual([expect.stringContaining('commits on no other branch, not in a default branch, and')]);

    // No remote default at all: init.defaultBranch names trunk, as new worktrees start from it; main is not looked at.
    git(project.path, 'symbolic-ref', '--delete', 'refs/remotes/origin/HEAD');
    git(project.path, 'branch', 'trunk', 'main~1');
    git(project.path, 'config', 'init.defaultBranch', 'trunk');
    const again = new WorktreeCleanup(harness.core, { graceMs: 0, startDelayMs: 3_600_000 });
    try { expect(await again.run()).toEqual([]); }
    finally { await again.close(); }
    expect(git(project.path, 'rev-parse', thread.branch!)).toBe(sha);
    expect(kept()).toEqual([expect.any(String), expect.stringContaining('commits on no other branch, not in trunk, and')]);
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

    git(thread.cwd, 'add', 'notes.txt');
    git(thread.cwd, 'commit', '-qm', 'notes');
    expect(await cleanup.run()).toEqual([]);
    expect(await cleanup.run()).toEqual([]);
    expect(kept()).toEqual([
      expect.objectContaining({ message: expect.stringContaining('untracked') }),
      expect.objectContaining({ message: expect.stringContaining('not in main') }),
    ]);
    expect(existsSync(thread.cwd)).toBe(true);
  });
});
