import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, realpathSync, renameSync, rmSync, symlinkSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathInside, rememberedCall, type PermissionRequest } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { offeredFolder } from '../src/threads/permission-folder.ts';
import { openEchoThread, startTestCore, startTurn, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

test('Always allow keeps a command by its command, whatever its description says', () => {
  expect(rememberedCall('Bash', { command: 'bun test', description: 'Run the tests' })).toBe(rememberedCall('Bash', { command: 'bun test', description: 'Run them again' }));
  expect(rememberedCall('Bash', { command: 'bun test' })).not.toBe(rememberedCall('Bash', { command: 'bun test --watch' }));
  expect(rememberedCall('Bash', { command: 'bun test' })).not.toBe(rememberedCall('Shell', { command: 'bun test' }));
  expect(rememberedCall('exec', { cmd: 'rm -rf build', workdir: '/a' })).not.toBe(rememberedCall('exec', { cmd: 'rm -rf build', workdir: '/b' }));
  expect(rememberedCall('Run', { command: 'git', path: 'a' })).not.toBe(rememberedCall('Run', { command: 'git', path: 'b' }));
});

test('Always allow keeps a file tool by its file, and any other call by its whole input', () => {
  expect(rememberedCall('Edit', { file_path: 'src/a.ts', old_string: 'a', new_string: 'b' })).toBe(rememberedCall('Edit', { file_path: 'src/a.ts', old_string: 'c', new_string: 'd' }));
  expect(rememberedCall('Edit', { file_path: 'src/a.ts' })).not.toBe(rememberedCall('Edit', { file_path: 'src/b.ts' }));
  expect(rememberedCall('fetch', { url: 'https://a.example' })).not.toBe(rememberedCall('fetch', { url: 'https://b.example' }));
  expect(rememberedCall('fake_tool', { echo: true })).toBe(rememberedCall('fake_tool', { echo: true }));
});

describe('the folder an "Always in" answer grants', () => {
  test('holds a path by whole segments, `..` resolved', () => {
    expect(pathInside('/a/b/c.pdf', '/a/b')).toBe(true);
    expect(pathInside('/a/b', '/a/b')).toBe(true);
    expect(pathInside('/a/b/deep/er/c.pdf', '/a/b/')).toBe(true);
    // A sibling whose name starts the same is another folder.
    expect(pathInside('/a/bc/d.pdf', '/a/b')).toBe(false);
    expect(pathInside('/a/c.pdf', '/a/b')).toBe(false);
    expect(pathInside('/a/b/../c/d.pdf', '/a/b')).toBe(false);
    expect(pathInside('/a/b/./x/../d.pdf', '/a/b')).toBe(true);
    expect(pathInside('/../../a/b/d.pdf', '/a/b')).toBe(true);
    expect(pathInside('a/b/c.pdf', '/a/b')).toBe(false);
  });

  test('on Windows, ignores case and reads both separators', () => {
    expect(pathInside('C:\\Users\\sam\\Reports\\a.pdf', 'c:/users/sam/reports', true)).toBe(true);
    expect(pathInside('C:\\Users\\sam\\Reports2\\a.pdf', 'C:\\Users\\sam\\Reports', true)).toBe(false);
    expect(pathInside('D:\\Users\\sam\\Reports\\a.pdf', 'C:\\Users\\sam\\Reports', true)).toBe(false);
    expect(pathInside('\\\\host\\share\\docs\\a.pdf', '//HOST/share/docs', true)).toBe(true);
    expect(pathInside('C:\\Users\\sam\\Reports\\..\\a.pdf', 'C:\\Users\\sam\\Reports', true)).toBe(false);
  });

  test('is never a filesystem root or the home folder', () => {
    expect(offeredFolder('/report.pdf')).toBeNull();
    expect(offeredFolder(join(homedir(), 'report.pdf'))).toBeNull();
    expect(offeredFolder(homedir())).toBeNull();
    expect(offeredFolder(join(homedir(), 'Documents', 'reports', 'a.pdf'))).toBe(join(homedir(), 'Documents', 'reports'));
  });

  test('is never the home folder or a root reached through a link, on either side', () => {
    const base = realpathSync(mkdtempSync(join(tmpdir(), 'folder-alias-')));
    try {
      mkdirSync(join(base, 'home'));
      symlinkSync(join(base, 'home'), join(base, 'home-link'));
      symlinkSync('/', join(base, 'root-link'));
      expect(offeredFolder(join(base, 'home-link', 'a.pdf'), join(base, 'home'))).toBeNull();
      expect(offeredFolder(join(base, 'home', 'a.pdf'), join(base, 'home-link'))).toBeNull();
      expect(offeredFolder(join(base, 'root-link', 'a.pdf'), join(base, 'home'))).toBeNull();
      // The folder offered is the link's target, which the grant keeps.
      expect(offeredFolder(join(base, 'home-link', 'reports', 'a.pdf'), join(base, 'home'))).toBe(join(base, 'home', 'reports'));
    } finally {
      rmSync(base, { recursive: true, force: true });
    }
  });
});

describe('Always in a folder, on a running core', () => {
  let harness: TestCore;
  let root: string;
  beforeEach(async () => {
    harness = await startTestCore();
    root = realpathSync(mkdtempSync(join(harness.dataDir, 'folders-')));
    mkdirSync(join(root, 'reports'));
    mkdirSync(join(root, 'reportsbis'));
    mkdirSync(join(root, 'private'));
  });
  afterEach(async () => {
    await harness.stop();
  });

  /** Asks to read each path at once and answers nothing: the cards it raised, and the turn's end. */
  async function ask(client: CoreClient, threadId: string, paths: string[]): Promise<{ cards: PermissionRequest[]; finished: Promise<unknown> }> {
    const cards: PermissionRequest[] = [];
    const listener = (request: PermissionRequest) => { if (request.threadId === threadId) cards.push(request); };
    client.on('permission.requested', listener);
    const { finished } = await startTurn(client, threadId, `[permission-file:${paths.join('|')}]`, 10000);
    return { cards, finished };
  }

  /** Grants the reports folder on a first read in it. */
  async function grant(client: CoreClient, threadId: string): Promise<void> {
    const first = await ask(client, threadId, [join(root, 'reports', 'a.pdf')]);
    await waitFor(() => first.cards.length === 1, 10000);
    expect(first.cards[0]?.folder).toBe(join(root, 'reports'));
    await client.call('permissions.answer', { requestId: first.cards[0]!.id, decision: 'allow', always: true, scope: 'folder' });
    await first.finished;
  }

  /** How many cards reading `path` raises once the folder is granted; each is denied so the turn ends. */
  async function cardsFor(client: CoreClient, threadId: string, path: string): Promise<number> {
    const { cards, finished } = await ask(client, threadId, [path]);
    let done = false;
    void finished.then(() => { done = true; });
    await waitFor(() => cards.length > 0 || done, 10000);
    for (const card of cards) await client.call('permissions.answer', { requestId: card.id, decision: 'deny' });
    await finished;
    return cards.length;
  }

  test('lets the same tool read anywhere inside, and asks again outside, beside it or through `..`', async () => {
    const { client, threadId } = await openEchoThread(harness);
    await grant(client, threadId);
    expect(await cardsFor(client, threadId, join(root, 'reports', 'b.pdf'))).toBe(0);
    expect(await cardsFor(client, threadId, join(root, 'reports', 'q4', 'c.pdf'))).toBe(0);
    expect(await cardsFor(client, threadId, join(root, 'private', 'd.pdf'))).toBe(1);
    expect(await cardsFor(client, threadId, join(root, 'reportsbis', 'e.pdf'))).toBe(1);
    expect(await cardsFor(client, threadId, `${join(root, 'reports')}/../private/f.pdf`)).toBe(1);
    const resolved = harness.core.journal.db.query("SELECT payload FROM events WHERE thread_id = ? AND type = 'permission.resolved' ORDER BY id").all(threadId) as { payload: string }[];
    expect(JSON.parse(resolved[0]!.payload)).toMatchObject({ decision: 'allow', always: true, scope: 'folder', folder: join(root, 'reports') });
  });

  test('a link inside the folder that points out of it still asks', async () => {
    symlinkSync(join(root, 'private'), join(root, 'reports', 'elsewhere'));
    const { client, threadId } = await openEchoThread(harness);
    await grant(client, threadId);
    expect(await cardsFor(client, threadId, join(root, 'reports', 'elsewhere', 'secret.pdf'))).toBe(1);
  });

  test('a link followed by `..`, a dangling link or missing folders beyond a link still ask', async () => {
    mkdirSync(join(root, 'private', 'deep'));
    symlinkSync(join(root, 'private', 'deep'), join(root, 'reports', 'deeplink'));
    symlinkSync(join(root, 'private', 'gone'), join(root, 'reports', 'dangling'));
    symlinkSync(join(root, 'private'), join(root, 'reports', 'elsewhere'));
    const { client, threadId } = await openEchoThread(harness);
    await grant(client, threadId);
    // Runtimes disagree on whether `deeplink/..` is private or reports. Neither spelling gets a grant.
    expect(await cardsFor(client, threadId, `${join(root, 'reports', 'deeplink')}/../f.pdf`)).toBe(1);
    expect(offeredFolder(`${join(root, 'reports', 'deeplink')}/../f.pdf`)).toBeNull();
    mkdirSync(join(root, 'reports', 'real'));
    expect(await cardsFor(client, threadId, `${join(root, 'reports', 'real')}/../f.pdf`)).toBe(0);
    expect(await cardsFor(client, threadId, join(root, 'reports', 'dangling', 'f.pdf'))).toBe(1);
    expect(await cardsFor(client, threadId, join(root, 'reports', 'elsewhere', 'new', 'sub', 'f.pdf'))).toBe(1);
    expect(await cardsFor(client, threadId, `${join(root, 'reports', 'new')}/../../private/f.pdf`)).toBe(1);
    // Folders still to be made inside the granted one, with no link on the way, pass.
    expect(await cardsFor(client, threadId, join(root, 'reports', 'new', 'sub', 'f.pdf'))).toBe(0);
  });

  test('a granted folder swapped for a link elsewhere no longer lets the tool through', async () => {
    const { client, threadId } = await openEchoThread(harness);
    await grant(client, threadId);
    renameSync(join(root, 'reports'), join(root, 'reports-old'));
    symlinkSync(join(root, 'private'), join(root, 'reports'));
    expect(await cardsFor(client, threadId, join(root, 'reports', 'b.pdf'))).toBe(1);
  });

  test('no folder is offered at a root, the home folder, or for a call with no path', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const { cards, finished } = await ask(client, threadId, ['/report.pdf', join(homedir(), 'report.pdf')]);
    await waitFor(() => cards.length === 2, 10000);
    expect(cards.map(card => card.folder)).toEqual([undefined, undefined]);
    expect(await thrown(client.call('permissions.answer', { requestId: cards[0]!.id, decision: 'allow', always: true, scope: 'folder' }))).toThrow(/no folder field/);
    for (const card of cards) await client.call('permissions.answer', { requestId: card.id, decision: 'deny' });
    await finished;
    const plain = client.next('permission.requested', (request) => request.threadId === threadId, 10000);
    const turn = await startTurn(client, threadId, '[permission]', 10000);
    const card = await plain;
    expect(card.folder).toBeUndefined();
    await client.call('permissions.answer', { requestId: card.id, decision: 'deny' });
    await turn.finished;
  });

  test('a mode change takes the folder back', async () => {
    const { client, threadId } = await openEchoThread(harness);
    await grant(client, threadId);
    await client.call('threads.update', { threadId, permissionMode: 'acceptEdits' });
    await client.call('threads.update', { threadId, permissionMode: 'default' });
    expect(await cardsFor(client, threadId, join(root, 'reports', 'b.pdf'))).toBe(1);
  });

  test('the cards already waiting inside the folder are allowed with it, the others keep waiting', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const { cards, finished } = await ask(client, threadId, [join(root, 'reports', 'a.pdf'), join(root, 'reports', 'q4', 'b.pdf'), join(root, 'private', 'c.pdf')]);
    await waitFor(() => cards.length === 3, 10000);
    await client.call('permissions.answer', { requestId: cards[0]!.id, decision: 'allow', always: true, scope: 'folder' });
    expect((await client.call('permissions.list', { threadId })).map(card => card.id)).toEqual([cards[2]!.id]);
    await client.call('permissions.answer', { requestId: cards[2]!.id, decision: 'deny' });
    await finished;
  });
});
