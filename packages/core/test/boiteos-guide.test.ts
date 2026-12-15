import { afterEach, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { BOITEOS_GUIDE_PATHS, boiteosGuide, guidePaths } from '../src/boiteos-guide.ts';

const dirs: string[] = [];
afterEach(() => { for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true }); });

function files(contents: Record<string, string>): string[] {
  const dir = mkdtempSync(join(tmpdir(), 'boiteos-guide-'));
  dirs.push(dir);
  return Object.entries(contents).map(([name, text]) => { const path = join(dir, name); writeFileSync(path, text); return path; });
}

const GUIDE = '# BoiteOS agent guide\n\nThe `os` command answers in short plain text.\n';

test('every harness but Claude Code gets the BoiteOS guide, read from the first file that holds it', () => {
  const [neutral, claude] = files({ 'agent-guide.md': GUIDE, 'CLAUDE.md': '# BoiteOS agent guide\nold\n' });
  for (const protocol of ['codex-appserver', 'acp', 'pi', 'muse'] as const) {
    expect(boiteosGuide(protocol, [neutral!, claude!], 'linux')).toBe(`${GUIDE.trim()}\n\n`);
  }
  expect(boiteosGuide('claude-sdk', [neutral!, claude!], 'linux')).toBe('');
  expect(boiteosGuide('echo', [neutral!, claude!], 'linux')).toBe('');
});

test('an older image: the Claude Code file counts only while it is the BoiteOS guide', () => {
  const [missing, claude] = [join(tmpdir(), 'boiteos-guide-missing', 'agent-guide.md'), ...files({ 'CLAUDE.md': GUIDE })];
  expect(boiteosGuide('codex-appserver', [missing, claude!], 'linux')).toContain('The `os` command');
  const [other] = files({ 'CLAUDE.md': '# Company policy\nNo os here.\n' });
  expect(boiteosGuide('codex-appserver', [missing, other!], 'linux')).toBe('');
});

test('off Linux, or with no guide on disk, nothing is added', () => {
  const [guide] = files({ 'agent-guide.md': GUIDE });
  expect(boiteosGuide('codex-appserver', [guide!], 'win32')).toBe('');
  expect(boiteosGuide('codex-appserver', [join(tmpdir(), 'no-such-boiteos-guide.md')], 'linux')).toBe('');
});

test('an edited guide is read again', () => {
  const [guide] = files({ 'agent-guide.md': GUIDE });
  expect(boiteosGuide('pi', [guide!], 'linux')).toContain('short plain text');
  writeFileSync(guide!, '# BoiteOS agent guide\n\nUse os wait file.\n');
  utimesSync(guide!, new Date(), new Date(Date.now() + 5_000));
  expect(boiteosGuide('pi', [guide!], 'linux')).toBe('# BoiteOS agent guide\n\nUse os wait file.\n\n');
});

test('BOITE_BOITEOS_GUIDE names another file, or turns the guide off when empty', () => {
  expect(guidePaths({})).toEqual(BOITEOS_GUIDE_PATHS);
  expect(guidePaths({ BOITE_BOITEOS_GUIDE: '/srv/guide.md' })).toEqual(['/srv/guide.md']);
  expect(guidePaths({ BOITE_BOITEOS_GUIDE: '' })).toEqual([]);
});
