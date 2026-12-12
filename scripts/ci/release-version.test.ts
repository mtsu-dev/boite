import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';

const version = JSON.parse(readFileSync('package.json', 'utf8')).version;

function run(env: Record<string, string>) {
  const clean = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('GITHUB_') && key !== 'RELEASE_TAG'));
  return Bun.spawnSync(['bun', 'scripts/ci/release-version.ts'], { env: { ...clean, ...env }, stdout: 'pipe', stderr: 'pipe' });
}

test('a release candidate pushed to its branch takes the manifest version', () => {
  const result = run({ GITHUB_EVENT_NAME: 'push', GITHUB_REF_TYPE: 'branch', GITHUB_REF_NAME: 'release/2.1' });
  expect(result.stderr.toString()).toBe('');
  expect(result.exitCode).toBe(0);
});

test('a tag push or a published release must name the manifest version', () => {
  expect(run({ GITHUB_EVENT_NAME: 'push', GITHUB_REF_TYPE: 'tag', GITHUB_REF_NAME: `v${version}` }).exitCode).toBe(0);
  expect(run({ GITHUB_EVENT_NAME: 'push', GITHUB_REF_TYPE: 'tag', GITHUB_REF_NAME: 'v0.0.1' }).exitCode).not.toBe(0);
  expect(run({ GITHUB_EVENT_NAME: 'release', GITHUB_REF_TYPE: 'tag', GITHUB_REF_NAME: 'v0.0.1' }).exitCode).not.toBe(0);
});
