import { expect, test } from 'bun:test';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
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

test('nightlies move past a published stable minor and stay there through patch releases', () => {
  const sha = 'a'.repeat(40);
  const stable = (tag_name: string) => ({ tag_name, draft: false, prerelease: false });
  const plan = (base: string, releases: string[]) =>
    nightlyVersion(base, '20261220', sha, [], releases.map(stable));
  expect(plan('2.1.0-beta.1', ['v2.1.0'])).toBe('2.2.0-nightly.20261220.1');
  expect(plan('2.2.0-beta.1', ['v2.1.2', 'v2.1.1', 'v2.1.0'])).toBe('2.2.0-nightly.20261220.1');
  expect(plan('2.2.0-beta.1', ['v2.1.2', 'v2.2.0', 'v2.3.0-nightly.20261219.1'])).toBe('2.3.0-nightly.20261220.1');
  expect(plan('3.0.0-beta.1', ['v2.9.4'])).toBe('3.0.0-nightly.20261220.1');
  const releases = [stable('v2.1.0'), { ...stable('v2.2.0'), draft: true }, { ...stable('v2.3.0'), prerelease: true }];
  expect(nightlyVersion('2.1.0-beta.1', '20261220', sha, [], releases)).toBe('2.2.0-nightly.20261220.1');
  const reserved = [{ name: 'v2.1.0-nightly.20261219.1', commit: { sha } }];
  expect(nightlyVersion('2.1.0-beta.1', '20261220', sha, reserved, releases)).toBe('2.1.0-nightly.20261219.1');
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

test('the bench of a nightly measures what was published, and holds nothing back', () => {
  type Workflow = { name: string; on: { workflow_run: { workflows: string[] } }; jobs: Record<string, { if?: string; permissions?: object; steps?: { run?: string; uses?: string; with?: { ref?: string } }[] }> };
  const load = (file: string) => Bun.YAML.parse(readFileSync(join(import.meta.dir, '../../.github/workflows', file), 'utf8')) as Workflow;
  const [nightly, bench] = [load('nightly.yml'), load('nightly-bench.yml')];
  expect(bench.on.workflow_run.workflows).toEqual([nightly.name]);
  expect(JSON.stringify(nightly)).not.toContain('bench');
  const job = bench.jobs.bench!;
  expect(job.permissions).toEqual({ actions: 'read', contents: 'read' });
  for (const part of ["conclusion == 'success'", "head_branch == 'main'", "!contains(github.event.workflow_run.display_title, 'dry run')"]) expect(job.if).toContain(part);
  // The nightly may build another commit than its own run names: the tag it put on that one is in the package.
  expect(job.steps!.find((step) => step.uses?.startsWith('actions/checkout@'))!.with!.ref).toBe('refs/tags/${{ steps.core.outputs.tag }}');
  const run = job.steps!.map((step) => step.run ?? '').join('\n');
  expect(run).toContain('--name desktop-bundle-linux-x64');
  expect(run).toMatch(/bench\/answers\.ts .*--limits/);
});

test('a nightly is published once every build passed, and whatever became of the application on trial', () => {
  type Called = { name?: string; needs?: string[]; if?: string };
  const { jobs } = Bun.YAML.parse(readFileSync(join(import.meta.dir, '../../.github/workflows/nightly.yml'), 'utf8')) as { jobs: Record<string, Called> };
  const { needs, if: when } = jobs.publish!;
  // `prepare` is what each of them needs. nightly-retry.ts knows the one left out by this name.
  expect(needs!.filter((job) => job !== 'prepare' && !when!.includes(`needs.${job}.result == 'success'`))).toEqual(['window-apk']);
  // Without a word on the state of the run, GitHub asks that every one of them passed, that one too.
  expect(when).toContain('!cancelled()');
  expect(when).toContain('!inputs.dry-run');
  expect(jobs['window-apk']!.name).toBe('Window on Android');
});

test('the reservation creates a missing tag, keeps its own and refuses another commit or a failed read', () => {
  const { jobs } = Bun.YAML.parse(readFileSync(join(import.meta.dir, '../../.github/workflows/nightly.yml'), 'utf8')) as { jobs: Record<string, { steps?: { id?: string; run?: string }[] }> };
  const run = jobs.publish!.steps!.find((step) => step.id === 'reserve')!.run!;
  // The reservation alone: the rest of the step reads the published releases.
  const end = run.indexOf('gh api --paginate');
  expect(end).toBeGreaterThan(0);
  const tag = 'v2.1.0-nightly.20261205.3';
  const [sha, other] = ['a'.repeat(40), 'b'.repeat(40)];
  const reserve = (read: string) => {
    const temp = mkdtempSync(join(tmpdir(), 'boite-reserve-'));
    try {
      const gh = `gh() { echo "$*" >> "$RUNNER_TEMP/calls"; if [[ " $* " != *" POST "* ]]; then ${read}; fi; }`;
      // The workflow's `shell: bash`.
      const result = Bun.spawnSync(['bash', '--noprofile', '--norc', '-eo', 'pipefail', '-c', `${gh}\n${run.slice(0, end)}`], {
        env: { PATH: process.env.PATH, GITHUB_REPOSITORY: 'owner/repo', RELEASE_TAG: tag, NIGHTLY_SHA: sha, RUNNER_TEMP: temp },
        stdout: 'pipe', stderr: 'pipe',
      });
      const calls = existsSync(join(temp, 'calls')) ? readFileSync(join(temp, 'calls'), 'utf8').trimEnd().split('\n') : [];
      return { code: result.exitCode, stderr: result.stderr.toString(), created: calls.filter((call) => call.includes(' POST ')) };
    } finally {
      rmSync(temp, { recursive: true, force: true });
    }
  };
  // As gh 2.103.0 fails: the error body on stdout even with --jq, the reason on stderr, exit 1.
  const failed = (status: number, message: string) => `echo '{"message":"${message}","status":"${status}"}'; echo 'gh: ${message} (HTTP ${status})' >&2; return 1`;

  // A missing tag is created on this commit; run 47558527313 took the 404 body for a tag.
  const missing = reserve(failed(404, 'Not Found'));
  expect(missing.code, missing.stderr).toBe(0);
  expect(missing.created).toEqual([`api repos/owner/repo/git/refs --method POST -f ref=refs/tags/${tag} -f sha=${sha}`]);
  // A tag on this commit, reserved before a rerun, is kept.
  expect(reserve(`echo ${sha}`)).toEqual({ code: 0, stderr: '', created: [] });
  // A tag on another commit is refused, naming both.
  const moved = reserve(`echo ${other}`);
  expect(moved.code).toBe(1);
  expect(moved.stderr).toContain(`${tag} names ${other}, not ${sha}`);
  expect(moved.created).toEqual([]);
  // Any other failed read stops the job with its reason, neither creating nor keeping a tag.
  for (const [read, reason] of [
    [failed(401, 'Bad credentials'), 'gh: Bad credentials (HTTP 401)'],
    [failed(502, 'Server Error'), 'gh: Server Error (HTTP 502)'],
    [`echo 'error connecting to api.github.com' >&2; return 1`, 'error connecting to api.github.com'],
  ]) {
    const result = reserve(read!);
    expect(result.code, reason).toBe(1);
    expect(result.stderr).toContain(`${tag} could not be read: ${reason}`);
    expect(result.created).toEqual([]);
  }
});
