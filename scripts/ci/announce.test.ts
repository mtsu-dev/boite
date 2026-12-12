import { afterAll, expect, test } from 'bun:test';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { announcementId, appendAnnouncement, parseFlags } from './announce.ts';

const ROOT = join(import.meta.dir, '../..');
const dir = mkdtempSync(join(tmpdir(), 'boite-announce-'));
afterAll(() => rmSync(dir, { recursive: true, force: true }));
const EMPTY = '{ "version": 1, "items": [] }\n';
const NOW = new Date('2026-12-04T10:30:00.000Z');
const WORKFLOW = join(ROOT, '.github/workflows/announce.yml');

function stageTools(workspace: string): string {
  const tools = join(workspace, 'tools');
  mkdirSync(join(tools, 'scripts/ci'), { recursive: true });
  mkdirSync(join(tools, 'packages/contracts/src'), { recursive: true });
  copyFileSync(join(import.meta.dir, 'announce.ts'), join(tools, 'scripts/ci/announce.ts'));
  copyFileSync(join(ROOT, 'packages/contracts/src/announcements.ts'), join(tools, 'packages/contracts/src/announcements.ts'));
  return tools;
}

test('add derives the id from the day and the English title, keeps line breaks and leaves out what is not given', () => {
  expect(announcementId('2026-12-04T10:30:00Z', 'Boite 2.1 est sortie, déjà !')).toBe('2026-12-04-boite-2-1-est-sortie-deja');
  const { text, id } = appendAnnouncement(EMPTY, parseFlags(['--title', 'Boite 2.1 is out', '--body', 'First line\\nSecond line', '--channels', '', '--url', '']), 'feed.json', NOW);
  expect(id).toBe('2026-12-04-boite-2-1-is-out');
  expect(JSON.parse(text)).toEqual({ version: 1, items: [{ id, at: '2026-12-04T10:30:00Z', text: { en: { title: 'Boite 2.1 is out', body: 'First line\nSecond line' } } }] });
  // Both channels is the default: no field. One channel, French, a link and an expiry are kept.
  const both = appendAnnouncement(EMPTY, { title: 't', body: 'b', channels: 'stable,nightly' }, 'feed.json', NOW);
  expect(JSON.parse(both.text).items[0]).not.toHaveProperty('channels');
  const full = appendAnnouncement(text, { id: 'warning', title: 'Warning', body: 'b', titleFr: 'Attention', bodyFr: 'c', channels: 'nightly', url: 'https://example.com/a', expires: '2026-12-31' }, 'feed.json', NOW);
  expect(JSON.parse(full.text).items[1]).toEqual({ id: 'warning', at: '2026-12-04T10:30:00Z', channels: ['nightly'], expires: '2026-12-31', url: 'https://example.com/a',
    text: { en: { title: 'Warning', body: 'b' }, fr: { title: 'Attention', body: 'c' } } });
});

test('add refuses a bad item or a bad file, naming the field and the value expected', () => {
  const add = (entry: Parameters<typeof appendAnnouncement>[1], text = EMPTY) => {
    try { appendAnnouncement(text, entry, 'feed.json', NOW); return null; } catch (error) { return (error as Error).message; }
  };
  expect(add({ title: 'x'.repeat(121), body: 'b' })).toBe('feed.json: items[0].text.en.title is 121 characters; expected one line of 1 to 120 characters');
  expect(add({ title: 't', body: 'b', url: 'http://example.com' })).toBe('feed.json: items[0].url is "http://example.com"; expected an https:// address of at most 2000 characters');
  expect(add({ title: 't', body: 'b', channels: 'beta' })).toContain('items[0].channels is an array; expected a non-empty list of distinct values among "stable", "nightly"');
  expect(add({ title: 't', body: 'b', titleFr: 'Titre' })).toBe('--title-fr and --body-fr go together: give both or neither');
  const once = appendAnnouncement(EMPTY, { id: 'same', title: 't', body: 'b' }, 'feed.json', NOW).text;
  expect(add({ id: 'same', title: 't', body: 'b' }, once)).toBe('feed.json: items[1].id is "same"; expected an id no earlier item has');
  expect(add({ title: 't', body: 'b' }, '{ "version": 2, "items": [] }')).toBe('feed.json: version is 2; expected 1');
  expect(() => parseFlags(['--colour', 'red'])).toThrow('unknown flag --colour');
});

test('the script runs from the two files the workflow checks out, and check fails on any problem', () => {
  // The workflow's sparse checkout: the script and the contract's file, no node_modules.
  const tools = stageTools(dir);
  const feed = join(dir, 'announcements.json');
  writeFileSync(feed, EMPTY);
  const run = (...args: string[]) => Bun.spawnSync([process.execPath, join(tools, 'scripts/ci/announce.ts'), ...args], { cwd: dir });

  const added = run('add', feed, '--title', 'Hello', '--body', 'World', '--id', 'hello');
  expect(added.stderr.toString()).toBe('');
  expect(added.exitCode).toBe(0);
  expect(added.stdout.toString()).toBe('hello\n');
  expect(run('check', feed).exitCode).toBe(0);

  writeFileSync(feed, JSON.stringify({ version: 1, items: [{ id: 'bad', at: 'soon', text: { en: { title: 't', body: 'b' } } }] }));
  const checked = run('check', feed);
  expect(checked.exitCode).toBe(1);
  expect(checked.stderr.toString()).toContain(`${feed}: items[0].at is "soon"; expected an ISO date`);
});

test('the publishing workflow is manual only, pins its actions and may only write contents', () => {
  const workflow = readFileSync(WORKFLOW, 'utf8');
  const on = workflow.slice(workflow.indexOf('\non:'), workflow.indexOf('\n    inputs:'));
  expect(on.trim()).toBe('on:\n  workflow_dispatch:');
  const uses = [...workflow.matchAll(/uses: (\S+)/g)].map(match => match[1]!);
  expect(uses.length).toBeGreaterThan(0);
  for (const action of uses) expect(action).toMatch(/^[\w-]+\/[\w-]+@[0-9a-f]{40}$/);
  expect(workflow).toContain('\npermissions: {}\n');
  expect([...workflow.matchAll(/^ +permissions:\n((?: {6}.+\n)+)/gm)].map(match => match[1]!.trim())).toEqual(['contents: write']);
  // Inputs reach the shell through the environment, never spliced into a script.
  for (const run of workflow.split(/\n\s+run: \|\n/).slice(1)) expect(run.split(/\n\s+- /)[0]).not.toContain('${{');
});

test.skipIf(process.platform === 'win32')('a first dispatch creates the feed and a racing dispatch keeps the other commit', () => {
  const workflow = readFileSync(WORKFLOW, 'utf8');
  expect(workflow).not.toMatch(/^concurrency:/m); // GitHub otherwise replaces an existing pending run by default.
  const publish = workflow.split(/\n        run: \|\n/)[1];
  if (!publish) throw new Error('Missing publication step');
  const workspace = join(dir, 'workflow');
  const origin = join(workspace, 'origin');
  stageTools(workspace);
  mkdirSync(origin);
  const git = (cwd: string, ...args: string[]) => {
    const result = Bun.spawnSync(['git', ...args], { cwd });
    if (result.exitCode !== 0) throw new Error(`git ${args[0]}: ${result.stderr.toString()}`);
    return result.stdout.toString().trim();
  };
  git(origin, 'init', '-b', 'main');
  writeFileSync(join(origin, 'README.md'), 'Source tree\n');
  git(origin, 'add', 'README.md');
  git(origin, 'config', 'user.name', 'Fixture');
  git(origin, 'config', 'user.email', 'fixture@example.com');
  git(origin, 'commit', '-m', 'Source');
  const ref = 'refs/heads/announcements';

  // Use real Git for branch discovery, sparse checkout, append and commit.
  // Simulate push by updating a local ref, including one lost race.
  const simulatedPush = `
git() {
  if [ "$1" != push ]; then command git "$@"; return; fi
  local ref=${'$'}{3#HEAD:}
  if [ -n "$CONTENDER" ]; then
    command git -C "$ORIGIN" update-ref "$ref" "$CONTENDER"
    CONTENDER=
    return 1
  fi
  command git -C "$ORIGIN" fetch --quiet "$PWD" HEAD
  command git -C "$ORIGIN" update-ref "$ref" FETCH_HEAD
}
`;
  const run = (id: string, contender = '') => {
    const feed = join(workspace, `feed-${id}`);
    git(workspace, 'clone', '--no-checkout', '--depth=1', `file://${origin}`, feed);
    git(feed, 'sparse-checkout', 'set', '--no-cone', 'announcements.json');
    git(feed, 'switch', 'main');
    const result = Bun.spawnSync(['bash', '-e', '-c', simulatedPush + publish], {
      cwd: feed,
      env: { ...process.env, ORIGIN: origin, CONTENDER: contender, ID: id, TITLE: id, BODY: 'A new item', CHANNELS: 'both',
        TITLE_FR: '', BODY_FR: '', URL: '', EXPIRES: '' },
    });
    if (result.exitCode !== 0) throw new Error(result.stderr.toString());
    return git(origin, 'rev-parse', ref);
  };

  const first = run('first');
  expect(git(origin, 'rev-list', '--parents', '-1', ref)).toBe(first);
  expect(git(origin, 'ls-tree', '-r', '--name-only', ref)).toBe('announcements.json');
  const winner = run('winner');
  git(origin, 'update-ref', ref, first, winner);
  run('retry', winner);
  expect(git(origin, 'rev-parse', `${ref}^`)).toBe(winner);
  expect(JSON.parse(git(origin, 'show', `${ref}:announcements.json`)).items.map((item: { id: string }) => item.id))
    .toEqual(['first', 'winner', 'retry']);
});
