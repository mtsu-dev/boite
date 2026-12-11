import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { afterEach, beforeEach, expect, test } from 'bun:test';
import { startTestCore, type TestCore } from './harness.ts';
import { DEVICE_METHODS } from '@boite/contracts';
import { thrown } from './settle.ts';
let harness: TestCore;
beforeEach(async () => { harness = await startTestCore(); });
afterEach(async () => { await harness.stop(); });
test('folder browsing names only directories, navigates parents and refuses invalid paths', async () => {
  const client = await harness.connect();
  const root = join(harness.dataDir, 'folders');
  mkdirSync(join(root, 'alpha'), { recursive: true });
  mkdirSync(join(root, 'with spaces'));
  writeFileSync(join(root, 'file.txt'), 'file');
  const listing = await client.call('projects.browse', { path: root });
  expect(listing).toEqual({ path: root, parent: dirname(root), directories: [
    { name: 'alpha', path: join(root, 'alpha') }, { name: 'with spaces', path: join(root, 'with spaces') }
  ] });
  expect((await client.call('projects.browse', { path: join(root, 'alpha') })).directories).toEqual([]);
  // A home's dot folders come after the folders a person names.
  for (const name of ['.cache', '.config', 'robot-arm', 'Documents']) mkdirSync(join(root, 'alpha', name));
  expect((await client.call('projects.browse', { path: join(root, 'alpha') })).directories.map((entry) => entry.name))
    .toEqual(['Documents', 'robot-arm', '.cache', '.config']);
  expect(await thrown(client.call('projects.browse', { path: 'relative' }))).toThrow('absolute directory path');
  expect(await thrown(client.call('projects.browse', { path: join(root, 'file.txt') }))).toThrow('projects.browse.path');
  expect(await thrown(client.call('projects.browse', { path: join(root, 'missing') }))).toThrow('missing');
  // Why, for the form to say in the reader's language: nothing there, or a file.
  const why = async (path: string) => { try { await client.call('projects.browse', { path }); } catch (error) { return (error as { rpc?: { data?: unknown } }).rpc?.data; } };
  expect(await why(join(root, 'missing'))).toEqual({ field: 'path', path: join(root, 'missing'), reason: 'missing', expected: 'a readable folder' });
  expect(await why(join(root, 'file.txt'))).toMatchObject({ field: 'path', reason: 'not-a-folder' });
  expect(await why('relative/folder')).toMatchObject({ field: 'path', path: 'relative/folder', reason: 'relative' });
  // A paired device browses too, for its Add a project form; access.test.ts holds its rules.
  expect(DEVICE_METHODS.has('projects.browse')).toBe(true);
});
test('adding a path that is no folder says why, as browsing it does', async () => {
  const client = await harness.connect();
  const root = join(harness.dataDir, 'folders');
  mkdirSync(root, { recursive: true });
  writeFileSync(join(root, 'file.txt'), 'file');
  const why = async (path: string) => { try { await client.call('projects.add', { path }); } catch (error) { return (error as { rpc?: { data?: unknown } }).rpc?.data; } };
  expect(await why(join(root, 'missing'))).toEqual({ field: 'path', path: join(root, 'missing'), reason: 'missing', expected: 'a readable folder' });
  expect(await why(join(root, 'file.txt'))).toMatchObject({ field: 'path', reason: 'not-a-folder' });
  expect(await why('relative/folder')).toMatchObject({ field: 'path', path: 'relative/folder', reason: 'relative' });
});
