import { afterEach, beforeEach, expect, test } from 'bun:test';
import { lstatSync, mkdirSync, mkdtempSync, readFileSync, readlinkSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { BrainStore } from '../src/brain.ts';
import { BrainSkillLinks } from '../src/brain-skills.ts';
import { connect } from '../src/client.ts';
import { startTestCore, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';
import type { BrainEntry } from '@boite/contracts';

let root: string, home: string, brain: string;
function file(path: string, text: string) { mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, text); }
function skill(folder: string, name = folder.split('/').pop()!) { file(join(brain, folder, 'SKILL.md'), `---\nname: ${name}\ndescription: Does ${name}.\n---\nBody of ${name}`); }
const entries = (...paths: string[]): BrainEntry[] => paths.map(path => ({ kind: 'skill', path: `${path}/SKILL.md`, name: path, description: 'x', error: null }));

beforeEach(() => {
  root = realpathSync(mkdtempSync(join(tmpdir(), 'boite-brain-skills-')));
  home = join(root, 'home'); brain = join(root, 'brain');
  mkdirSync(home); mkdirSync(brain);
});
afterEach(() => { rmSync(root, { recursive: true, force: true }); });

test('only harnesses whose profile exists or command is installed get a row, with overrides honored', () => {
  mkdirSync(join(home, '.claude', 'skills', 'review'), { recursive: true });
  const pi = join(root, 'pi-profile'); mkdirSync(pi);
  const bin = join(root, 'bin'); mkdirSync(bin);
  file(join(bin, 'grok'), '#!/bin/sh\n'); if (process.platform !== 'win32') Bun.spawnSync(['chmod', '+x', join(bin, 'grok')]);
  const links = new BrainSkillLinks({ home, env: { PI_CODING_AGENT_DIR: pi, PATH: process.platform === 'win32' ? '' : bin } });
  const rows = links.status(brain, entries('skills/review', 'skills/notes/focus', 'skills/broken'));
  expect(rows.map(row => row.harness)).toEqual(process.platform === 'win32' ? ['claude', 'pi'] : ['claude', 'pi', 'grok']);
  const claude = rows.find(row => row.harness === 'claude')!;
  expect(claude).toMatchObject({ name: 'Claude Code', path: join(home, '.claude', 'skills'), total: 3, present: 1, missing: ['broken', 'focus'], error: null });
  expect(rows.find(row => row.harness === 'pi')).toMatchObject({ path: join(pi, 'skills'), total: 3, present: 0 });
});

test('a skill with an error is not counted, and a repeated folder name counts once', () => {
  mkdirSync(join(home, '.codex'));
  const links = new BrainSkillLinks({ home, env: {} });
  const list = entries('skills/review', '.claude/skills/review', 'skills/bad');
  list[2]!.error = 'skills/bad/SKILL.md: expected YAML frontmatter with name and description';
  expect(links.status(brain, list)).toEqual([{ harness: 'codex', name: 'Codex', path: join(home, '.codex', 'skills'), total: 1, present: 0, missing: ['review'], error: null }]);
});

test('Link creates the folder and one link per missing skill, never replacing what is there', () => {
  skill('skills/review'); skill('skills/focus'); skill('skills/mine'); skill('skills/dangling');
  const codex = join(home, '.codex'); mkdirSync(codex);
  const links = new BrainSkillLinks({ home, env: {} });
  const list = entries('skills/review', 'skills/focus', 'skills/mine', 'skills/dangling');
  // The user's own folder of the same name, and a link pointing elsewhere, both count as present.
  const own = join(codex, 'skills', 'mine'); file(join(own, 'SKILL.md'), 'My own');
  symlinkSync(join(root, 'nowhere'), join(codex, 'skills', 'dangling'), 'dir');
  expect(links.status(brain, list)[0]).toMatchObject({ total: 4, present: 2, missing: ['focus', 'review'] });
  links.link('codex', brain, list);
  const [row] = links.status(brain, list);
  expect(row).toMatchObject({ total: 4, present: 4, missing: [], error: null });
  expect(lstatSync(join(codex, 'skills', 'review')).isSymbolicLink()).toBe(true);
  expect(readFileSync(join(codex, 'skills', 'review', 'SKILL.md'), 'utf8')).toContain('Body of review');
  expect(readFileSync(join(own, 'SKILL.md'), 'utf8')).toBe('My own');
  expect(lstatSync(own).isSymbolicLink()).toBe(false);
  expect(readlinkSync(join(codex, 'skills', 'dangling'))).toBe(join(root, 'nowhere'));
  // Linking again changes nothing.
  links.link('codex', brain, list);
  expect(links.status(brain, list)[0]).toEqual(row!);
});

test('a skills folder that cannot be created is reported with its path', () => {
  const pi = join(home, '.pi', 'agent'); mkdirSync(pi, { recursive: true });
  writeFileSync(join(pi, 'skills'), 'a file where the folder goes');
  const links = new BrainSkillLinks({ home, env: {} });
  const list = entries('skills/review');
  links.link('pi', brain, list);
  const [row] = links.status(brain, list);
  expect(row?.error).toContain(join(pi, 'skills'));
  expect(readFileSync(join(pi, 'skills'), 'utf8')).toBe('a file where the folder goes');
});

let h: TestCore;
test('brain.linkSkills is owner-only, checks its harness and links through the real store', async () => {
  h = await startTestCore();
  try {
    skill('skills/review'); skill('skills/focus');
    mkdirSync(join(home, '.config', 'opencode'), { recursive: true });
    const store = new BrainStore(h.core, undefined, { home, env: {} });
    try {
      expect(await thrown(store.linkSkills({ harness: 'opencode' }))).toThrow('connect a brain folder');
      const status = await store.configure({ path: brain, enabled: false });
      expect(status.skills).toEqual([{ harness: 'opencode', name: 'OpenCode', path: join(home, '.config', 'opencode', 'skills'), total: 2, present: 0, missing: ['focus', 'review'], error: null }]);
      expect(await thrown(store.linkSkills({ harness: 'nope' as never }))).toThrow('expected one of claude, codex, opencode, pi, grok');
      expect(await thrown(store.linkSkills({ harness: 'pi' }))).toThrow(join(home, '.pi', 'agent'));
      const linked = await store.linkSkills({ harness: 'opencode' });
      expect(linked.skills?.[0]).toMatchObject({ total: 2, present: 2, missing: [] });
      // The core's own store shares this journal and reads the real home: it must find no folder.
      await store.configure({ path: null, enabled: false });
    } finally { await store.close(); }
    const owner = await h.connect();
    expect(await thrown(owner.call('brain.linkSkills', { harness: 'codex' }))).toThrow('connect a brain folder');
    const { grant } = await owner.call('pairing.grant', {});
    const device = await connect(h.url, '', { grant, client: { name: 'pwa', version: 'test' } });
    try { expect(await thrown(device.call('brain.linkSkills', { harness: 'codex' }))).toThrow('owner'); }
    finally { device.close(); }
  } finally { await h.stop(); }
});
