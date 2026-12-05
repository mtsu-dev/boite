import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { needsNightly, nightlyVersion } from './nightly.ts';

test('nightly versions count daily builds and reuse a reserved version after failure', () => {
  const sha = 'a'.repeat(40);
  expect(nightlyVersion('2.0.0-beta.1', '20260915', sha, [])).toBe('2.0.0-nightly.20260915.1');
  const tags = [{ name: 'v2.0.0-nightly.20260915.1', commit: { sha } }];
  expect(nightlyVersion('2.0.0-beta.1', '20260915', 'b'.repeat(40), tags)).toBe('2.0.0-nightly.20260915.2');
  expect(nightlyVersion('2.0.0-beta.1', '20260916', sha, tags)).toBe('2.0.0-nightly.20260915.1');
  expect(nightlyVersion('2.0.0-beta.1', '20260916', 'b'.repeat(40), tags)).toBe('2.0.0-nightly.20260916.1');
});

test('nightly retries unpublished commits and skips already published commits', () => {
  const head = 'a'.repeat(40);
  expect(needsNightly(head, [])).toBe(true);
  expect(needsNightly(head, ['b'.repeat(40)])).toBe(true);
  expect(needsNightly(head, [head])).toBe(false);
  // A dry run of a published commit still builds and tests it.
  expect(needsNightly(head, [head], true)).toBe(true);
});

test('nightly refuses branch names instead of silently skipping a revision', () => {
  expect(() => needsNightly('main', [])).toThrow('full commit SHA');
});

test('the nightly plans the commit whose CI passed, even with the planner of an older commit', () => {
  // Falling back to an older green commit runs that commit's nightly.ts, which reads only GITHUB_SHA.
  const workflow = readFileSync(join(import.meta.dir, '../../.github/workflows/nightly.yml'), 'utf8');
  const planner = workflow.split('\n').filter((line) => line.includes('scripts/ci/nightly.ts'));
  expect(planner).toEqual([expect.stringMatching(/^\s+GITHUB_SHA="\$NIGHTLY_SHA" bun scripts\/ci\/nightly\.ts /)]);
});

test('a draft nightly reaches no app and no server', () => {
  type Step = { id?: string; name?: string; if?: string; uses?: string; run?: string; with?: { tags?: string }; env?: Record<string, string> };
  const { jobs } = Bun.YAML.parse(readFileSync(join(import.meta.dir, '../../.github/workflows/nightly.yml'), 'utf8')) as { jobs: Record<string, { steps?: Step[] }> };
  const steps = jobs.publish!.steps!;
  // Apps read the feed, servers the moving image tag and the published releases.
  expect(steps.find((step) => step.name === 'Publish nightly desktop feed')!.if).toBe('${{ !inputs.draft }}');
  const reserve = steps.find((step) => step.id === 'reserve')!;
  expect(reserve.env!.NIGHTLY_DRAFT).toBe("${{ inputs.draft && 'true' || '' }}");
  expect(reserve.run).toMatch(/channel=\$\(\[\[ "\$NIGHTLY_DRAFT" != true && /);
  expect(steps.find((step) => step.uses === './.github/actions/server-manifest')!.with!.tags!.split('\n')[0]).toBe('${{ steps.reserve.outputs.channel }}');
  const publish = steps.find((step) => step.run?.includes('gh release create'))!;
  expect(publish.env!.NIGHTLY_DRAFT).toBe("${{ inputs.draft && 'true' || '' }}");
  expect(publish.run).toMatch(/gh release create .*\$\{NIGHTLY_DRAFT:\+--draft\}/);
  const edits = publish.run!.split('\n').filter((line) => line.includes('gh release edit'));
  expect(edits.map((line) => line.includes('--draft=false'))).toEqual([false, true]);
});
