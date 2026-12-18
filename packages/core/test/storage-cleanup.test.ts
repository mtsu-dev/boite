import { existsSync, mkdirSync, readdirSync, realpathSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import type { StorageCleanupItem } from '@boite/contracts';
import { ScratchCleanup } from '../src/storage-cleanup.ts';
import type { CoreClient } from '../src/client.ts';
import { startTestCore, type TestCore } from './harness.ts';
import { rejection } from './settle.ts';

let harness: TestCore;
let client: CoreClient;
let scratch: ScratchCleanup;
let root: string;

beforeEach(async () => {
  harness = await startTestCore();
  client = await harness.connect();
  scratch = new ScratchCleanup(harness.core, { startDelayMs: 3_600_000 });
  root = join(harness.dataDir, 'scratch');
  mkdirSync(root);
});

afterEach(async () => {
  await scratch.close();
  await harness.stop();
});

const GIT_ENV = { ...process.env, GIT_AUTHOR_NAME: 'boite test', GIT_AUTHOR_EMAIL: 'test@boite.invalid', GIT_COMMITTER_NAME: 'boite test', GIT_COMMITTER_EMAIL: 'test@boite.invalid' };

function git(cwd: string, ...args: string[]): string {
  const run = Bun.spawnSync({ cmd: ['git', ...args], cwd, env: GIT_ENV, stdout: 'pipe', stderr: 'pipe' });
  if (run.exitCode !== 0) throw new Error(`git ${args.join(' ')} failed: ${run.stderr.toString()}`);
  return run.stdout.toString().trim();
}

/** A folder of the scratch root with one file. */
function folder(name: string): string {
  const path = join(root, name);
  mkdirSync(path, { recursive: true });
  writeFileSync(join(path, 'notes.txt'), `${name}\n`);
  return path;
}

function age(path: string, days: number): void {
  const at = (Date.now() - days * 86_400_000) / 1000;
  const walk = (dir: string) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const child = join(dir, entry.name);
      if (entry.isDirectory()) walk(child);
      utimesSync(child, at, at);
    }
  };
  walk(path);
  utimesSync(path, at, at);
}

function repository(path: string): string {
  git(path, 'init', '-q', '-b', 'main');
  git(path, 'add', '-A');
  git(path, 'commit', '-q', '--allow-empty', '-m', 'init');
  return git(path, 'rev-parse', 'HEAD');
}

const byName = (items: StorageCleanupItem[]) => Object.fromEntries(items.map(item => [item.path.split(/[\\/]/).pop(), [item.action, item.reason]]));

describe('scratch folders', () => {
  test('nothing is touched until a scratch folder is named, and a disk, the home folder or a checkout is refused as one', async () => {
    folder('old');
    age(join(root, 'old'), 10);
    expect(await scratch.sweep(true)).toEqual([]);
    expect(existsSync(join(root, 'old'))).toBe(true);
    const checkout = join(harness.dataDir, 'checkout');
    mkdirSync(join(checkout, 'inside'), { recursive: true });
    repository(checkout);
    age(join(checkout, 'inside'), 10);
    await client.call('settings.set', { storageCleanup: { scratchFolders: [checkout] } });
    expect(await scratch.sweep(true)).toEqual([]);
    expect(existsSync(join(checkout, 'inside'))).toBe(true);
    for (const bad of [['relative/path'], ['/a', '/b', '/c', '/d', '/e', '/f', '/g', '/h', '/i', '/j', '/k', '/l', '/m', '/n', '/o', '/p', '/q']]) {
      expect((await rejection(client.call('settings.set', { storageCleanup: { scratchFolders: bad } }))).reason).toMatchObject({ rpc: { data: expect.objectContaining({ field: 'storageCleanup' }) } });
    }
    for (const bad of [{ scratchKeep: ['a/b'] }, { scratchKeep: ['..'] }, { scratchAfterDays: 0 }, { worktreeIdleDays: -1 }, { worktreeKeepWhen: 'never' }, { other: 1 }]) {
      expect((await rejection(client.call('settings.set', { storageCleanup: bad as never }))).reason).toMatchObject({ rpc: { data: expect.objectContaining({ field: 'storageCleanup' }) } });
    }
  });

  test('lists first, then deletes only old folders with nothing at stake, and says why the rest stay', async () => {
    folder('old');
    folder('fresh');
    folder('kept-by-name');
    // A clone whose work is all on its remote.
    const origin = join(harness.dataDir, 'origin');
    mkdirSync(origin);
    writeFileSync(join(origin, 'a.txt'), 'a\n');
    repository(origin);
    git(root, 'clone', '-q', origin, 'pushed');
    // Commits nowhere else, then an untracked file, then a stash.
    repository(folder('unpushed'));
    const dirty = folder('dirty');
    repository(dirty);
    git(root, 'clone', '-q', origin, 'stashed');
    writeFileSync(join(root, 'stashed', 'a.txt'), 'edited\n');
    git(join(root, 'stashed'), 'stash', '-q');
    writeFileSync(join(dirty, 'new.txt'), 'new\n');
    // A linked worktree of a repository outside: its branch outlives the folder.
    git(origin, 'worktree', 'add', '-q', '-b', 'side', join(root, 'linked'));
    // A Boite project inside one, and a process working in another.
    await client.call('projects.add', { path: folder('project'), name: 'inside scratch' });
    // Only Linux reads other processes' folders (`processFolders`).
    const linux = process.platform === 'linux';
    const busy = linux ? folder('busy') : null;
    for (const name of readdirSync(root)) if (name !== 'fresh') age(join(root, name), 10);
    const sleeper = busy === null ? null : Bun.spawn({ cmd: ['sleep', '60'], cwd: busy, stdout: 'ignore', stderr: 'ignore' });
    try {
      await client.call('settings.set', { storageCleanup: { scratchFolders: [root], scratchAfterDays: 7, scratchKeep: ['kept-by-name'] } });

      const listed = byName(await scratch.sweep(false));
      expect(listed).toEqual({
        old: ['remove', expect.stringContaining('untouched for 7 days')],
        pushed: ['remove', expect.any(String)],
        linked: ['remove', expect.any(String)],
        fresh: ['keep', 'changed 0 days ago, kept for 7'],
        'kept-by-name': ['keep', expect.stringContaining('scratchKeep')],
        unpushed: ['keep', 'commits not pushed in .'],
        dirty: ['keep', 'uncommitted changes in .'],
        stashed: ['keep', 'commits not pushed in .'],
        project: ['keep', 'the Boite project inside scratch is inside it'],
        ...(linux ? { busy: ['keep', expect.stringContaining('a process works in')] } : {}),
      });
      for (const name of Object.keys(listed)) expect(existsSync(join(root, name))).toBe(true);

      // The list did not make anything look fresh: applying acts on the same plan.
      const applied = await scratch.sweep(true);
      expect(byName(applied)).toEqual(listed);
      expect(applied.filter(item => item.action === 'remove').every(item => item.done === true)).toBe(true);
      expect(readdirSync(root).sort()).toEqual([...(linux ? ['busy'] : []), 'dirty', 'fresh', 'kept-by-name', 'project', 'stashed', 'unpushed']);
      // The linked worktree's registration went with it; its branch did not.
      expect(git(origin, 'worktree', 'list', '--porcelain')).not.toContain('linked');
      expect(git(origin, 'branch', '--format=%(refname:short)')).toContain('side');
    } finally {
      sleeper?.kill();
    }
  });

  test('a project or a conversation named through a link to the scratch folder still keeps it, even when its folder is gone', async () => {
    // macOS names a temporary folder /var/... and its real path /private/var/...: a link stands for that on every system.
    const alias = join(harness.dataDir, 'alias');
    symlinkSync(root, alias, process.platform === 'win32' ? 'junction' : 'dir');
    folder('old');
    folder('linked-project');
    mkdirSync(join(folder('linked-thread'), 'gone'));
    await client.call('projects.add', { path: join(alias, 'linked-project'), name: 'through a link' });
    // The link itself is a project: the scratch root holds every subfolder, so it keeps none of them.
    const outer = await client.call('projects.add', { path: alias, name: 'the scratch root' });
    const account = (await client.call('accounts.list', {})).find(entry => entry.providerId === 'echo');
    const thread = await client.call('threads.create', { projectId: outer.id, providerId: 'echo', accountId: account?.id ?? '', title: 'linked', cwd: join(alias, 'linked-thread', 'gone') });
    rmSync(join(root, 'linked-thread', 'gone'), { recursive: true });
    for (const name of readdirSync(root)) age(join(root, name), 10);
    await client.call('settings.set', { storageCleanup: { scratchFolders: [alias] } });

    const listed = {
      old: ['remove', expect.stringContaining('untouched for 7 days')],
      'linked-project': ['keep', 'the Boite project through a link is inside it'],
      'linked-thread': ['keep', `the conversation "linked" (${thread.id}) works in it`],
    };
    expect(byName(await scratch.sweep(false))).toEqual(listed);
    expect(byName(await scratch.sweep(true))).toEqual(listed);
    expect(readdirSync(root).sort()).toEqual(['linked-project', 'linked-thread']);
  });

  test('a deletion that stopped half way is finished by the next pass, and a detached head no branch has keeps its worktree', async () => {
    const origin = join(harness.dataDir, 'origin');
    mkdirSync(origin);
    writeFileSync(join(origin, 'a.txt'), 'a\n');
    repository(origin);
    const detached = join(root, 'detached');
    git(origin, 'worktree', 'add', '-q', '--detach', detached);
    git(detached, 'commit', '-q', '--allow-empty', '-m', 'only here');
    mkdirSync(join(root, '.boite-trash-left'));
    writeFileSync(join(root, '.boite-trash-left', 'x'), 'x');
    age(detached, 10);
    await client.call('settings.set', { storageCleanup: { scratchFolders: [root] } });

    expect(byName(await scratch.sweep(true))).toEqual({ detached: ['keep', 'a detached head in . with commits no branch has'] });
    expect(existsSync(join(root, '.boite-trash-left'))).toBe(false);
    expect(statSync(detached).isDirectory()).toBe(true);
  });

  test('storage.cleanup carries the scratch folders beside the worktrees', async () => {
    folder('old');
    age(join(root, 'old'), 10);
    await client.call('settings.set', { storageCleanup: { scratchFolders: [root] } });
    const listed = await client.call('storage.cleanup', {});
    // Reported as the filesystem names it: /private/var/... on macOS.
    expect(listed.items).toEqual([expect.objectContaining({ kind: 'scratch', path: join(realpathSync(root), 'old'), action: 'remove' })]);
    expect(existsSync(join(root, 'old'))).toBe(true);
    const applied = await client.call('storage.cleanup', { apply: true });
    expect(applied.items).toEqual([expect.objectContaining({ kind: 'scratch', action: 'remove', done: true })]);
    expect(existsSync(join(root, 'old'))).toBe(false);
  });
});
