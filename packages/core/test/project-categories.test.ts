import { afterEach, beforeEach, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { AGENT_ENV, type ProjectCategory } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { connect, type CoreClient } from '../src/client.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

let harness: TestCore;
let owner: CoreClient;

beforeEach(async () => {
  harness = await startTestCore();
  owner = await harness.connect();
});

afterEach(async () => {
  await harness.stop();
});

function folder(name: string): string {
  const path = join(harness.dataDir, name);
  mkdirSync(path, { recursive: true });
  return path;
}

test('the owner makes, renames, orders and deletes categories; every client hears the list and each project its own', async () => {
  const alpha = await owner.call('projects.add', { path: folder('alpha'), name: 'Alpha' });
  const beta = await owner.call('projects.add', { path: folder('beta'), name: 'Beta' });
  const other = await harness.connect();
  const heard: ProjectCategory[][] = [];
  other.on('project.categories', ({ categories }) => heard.push(categories));

  const focus = await owner.call('projects.addCategory', { name: '  Focus ' });
  expect(focus.name).toBe('Focus');
  // The same name, whatever its case, is the same category.
  expect(await owner.call('projects.addCategory', { name: 'focus' })).toEqual(focus);
  const later = await owner.call('projects.addCategory', { name: 'Later' });
  await waitFor(() => heard.length === 2);
  expect(heard[1]!.map(category => category.name)).toEqual(['Focus', 'Later']);

  expect(await owner.call('projects.setCategory', { projectId: alpha.id, categoryId: focus.id })).toMatchObject({ id: alpha.id, category: focus.id });
  await owner.call('projects.setCategory', { projectId: beta.id, categoryId: focus.id });
  expect((await owner.call('projects.list', {})).filter(project => project.category === focus.id).map(project => project.name).sort()).toEqual(['Alpha', 'Beta']);

  expect(await thrown(owner.call('projects.renameCategory', { categoryId: later.id, name: 'FOCUS' }))).toThrow('already the category "Focus"');
  expect(await thrown(owner.call('projects.addCategory', { name: '   ' }))).toThrow('projects.addCategory.name must be');
  expect(await thrown(owner.call('projects.orderCategories', { categoryIds: [later.id] }))).toThrow('every id');
  expect(await thrown(owner.call('projects.setCategory', { projectId: alpha.id, categoryId: 'cat_missing' }))).toThrow('names no category');
  await owner.call('projects.renameCategory', { categoryId: later.id, name: 'Someday' });
  expect((await owner.call('projects.orderCategories', { categoryIds: [later.id, focus.id] })).map(category => category.name)).toEqual(['Someday', 'Focus']);

  // Deleting a category leaves its projects with none, and says so for each.
  const freed: string[] = [];
  other.on('project.updated', project => { if (project.category === undefined) freed.push(project.id); });
  await owner.call('projects.removeCategory', { categoryId: focus.id });
  await waitFor(() => freed.length === 2);
  expect((await owner.call('projects.list', {})).some(project => project.category !== undefined)).toBe(false);
  expect(await owner.call('projects.categories', {})).toEqual([{ id: later.id, name: 'Someday' }]);
  other.close();
});

test('a paired phone reads and changes the categories, and a restarted core keeps them', async () => {
  const dataDir = mkdtempSync(join(tmpdir(), 'boite-project-categories-'));
  let kept = await startTestCore({ dataDir });
  try {
    const client = await kept.connect();
    const project = await client.call('projects.add', { path: dataDir, name: 'Gamma' });
    const { grant } = await client.call('pairing.grant', {});
    const phone = await connect(kept.url, '', { grant, client: { name: 'pwa', version: 'test' } });
    const category = await phone.call('projects.addCategory', { name: 'Phone' });
    await phone.call('projects.setCategory', { projectId: project.id, categoryId: category.id });
    phone.close();
    await kept.stop();
    kept = await startTestCore({ dataDir });
    const again = await kept.connect();
    expect(await again.call('projects.categories', {})).toEqual([category]);
    expect((await again.call('projects.list', {})).find(each => each.id === project.id)?.category).toBe(category.id);
  } finally {
    await kept.stop();
    rmSync(dataDir, { recursive: true, force: true });
  }
});

test('an agent manages categories through boite projects, by name, and the listing names each project\'s category', async () => {
  const { threadId } = await echoThread(harness, owner);
  await owner.call('projects.add', { path: folder('delta'), name: 'Delta' });
  const env = { [AGENT_ENV.threadId]: threadId, [AGENT_ENV.coreUrl]: harness.url, [AGENT_ENV.token]: harness.core.agents.tokenFor(threadId) };
  const run = async (...args: string[]) => {
    let output = '';
    const code = await runCli(args, { env, cwd: harness.dataDir, out: text => { output += text; }, err: text => { output += text; } });
    return { code, output };
  };
  expect(await run('projects', 'categories')).toMatchObject({ code: 0, output: expect.stringContaining('No categories.') });
  expect(await run('projects', 'category', 'add', 'Client', 'work')).toMatchObject({ code: 0, output: expect.stringContaining('"Client work": no project') });
  expect(await run('projects', 'category', 'set', 'Delta', 'client WORK')).toMatchObject({ code: 0, output: expect.stringContaining('"Client work": "Delta"') });
  expect((await run('projects')).output).toMatch(/"Delta" .* category "Client work"/);
  expect(await run('projects', 'category', 'add', 'Games')).toMatchObject({ code: 0 });
  expect((await run('projects', 'category', 'order', 'Games')).output).toMatch(/"Games"[^\n]*\n[^\n]*"Client work"/);
  expect(await run('projects', 'category', 'clear', 'Delta')).toMatchObject({ code: 0, output: expect.stringContaining('"Client work": no project') });
  expect((await run('projects', 'category', 'remove', 'Nope')).output).toContain('no category is named "Nope"');
  expect(await run('projects', 'category', 'remove', 'Games')).toMatchObject({ code: 0 });
  expect((await owner.call('projects.categories', {})).map(category => category.name)).toEqual(['Client work']);
});

test('the owner\'s terminal runs the same category commands without a thread', async () => {
  await owner.call('projects.add', { path: folder('epsilon'), name: 'Epsilon' });
  const env = { BOITE_TOKEN: harness.token };
  let output = '';
  const io = { env, cwd: harness.dataDir, out: (text: string) => { output += text; }, err: (text: string) => { output += text; } };
  expect(await runCli(['projects', 'category', 'add', 'Focus', '--core', harness.url], io)).toBe(0);
  expect(await runCli(['projects', 'category', 'set', 'Epsilon', 'Focus', '--core', harness.url], io)).toBe(0);
  expect(output).toContain('"Focus": "Epsilon"');
});

test('a Release reads categories but makes none: the experiment runs in Nightly and Dev builds only', async () => {
  const release = await startTestCore({ version: '2.0.0', agentDefaults: 'boot' });
  try {
    const client = await release.connect();
    expect(await client.call('projects.categories', {})).toEqual([]);
    expect(await thrown(client.call('projects.addCategory', { name: 'Focus' }))).toThrow('runs in Nightly and Dev builds only');
  } finally { await release.stop(); }
});
