import { expect, test } from 'bun:test';
import { readdirSync, readFileSync } from 'node:fs';
import { join, posix } from 'node:path';

const repo = join(import.meta.dir, '../..');

/** The steps of one job of a workflow, by name, as raw YAML text. */
function steps(job: string, file = 'ci.yml'): Map<string, string> {
  const workflow = readFileSync(join(repo, '.github/workflows', file), 'utf8');
  const start = workflow.indexOf(`\n  ${job}:\n`);
  if (start < 0) throw new Error(`${file}: no job ${job}`);
  const end = workflow.slice(start + 1).search(/\n {2}[a-z][\w-]*:\n/);
  const body = end < 0 ? workflow.slice(start) : workflow.slice(start, start + 1 + end);
  const named = new Map<string, string>();
  for (const step of body.split(/\n {6}- /).slice(1)) {
    const name = /^name: (.+)$/m.exec(step)?.[1]?.trim();
    if (name) named.set(name, step);
  }
  return named;
}

test('the Windows E2E steps keep Chrome profiles and data directories on the runner temp drive', () => {
  // On C:, Chrome held page loads for 15 to 60 s after the server had answered
  // (PR #513): the shards failed on a different test in about one run in four.
  // The first shard holds the steps; the others alias them (`*e2e-steps`).
  const e2e = steps('e2e-1');
  for (const name of ['Prepare end-to-end tests', 'Browser and core end-to-end tests']) {
    const step = e2e.get(name);
    if (step === undefined) throw new Error(`ci.yml: the e2e-1 job has no step named ${name}`);
    expect(step).toMatch(/^ {8}env:\n(?: {10}\S.*\n)*? {10}TEMP: \$\{\{ runner\.temp \}\}$/m);
    expect(step).toMatch(/^ {8}env:\n(?: {10}\S.*\n)*? {10}TMP: \$\{\{ runner\.temp \}\}$/m);
  }
});

test('the Windows core shards and the installer job stop the Storage Service before anything else', () => {
  // Its read of C:'s file table held a program start for up to 45 s, not always in the same test.
  type Step = { if?: string; run?: string; 'continue-on-error'?: boolean };
  const first = (file: string, job: string) => {
    const { jobs } = Bun.YAML.parse(readFileSync(join(repo, '.github/workflows', file), 'utf8')) as { jobs: Record<string, { steps: Step[] }> };
    return jobs[job]!.steps[0]!;
  };
  // Linux and macOS share the core steps.
  expect(first('ci.yml', 'core-windows-x64-1').if).toBe("runner.os == 'Windows'");
  const steps = [first('ci.yml', 'core-windows-x64-1'), first('ci.yml', 'core-windows-x64-2'), first('desktop.yml', 'windows'), first('rust.yml', 'windows-1')];
  for (const step of steps) {
    expect(step.run).toContain('Set-Service StorSvc -StartupType Disabled');
    expect(step.run).toContain('Stop-Service StorSvc');
    expect(step['continue-on-error']).toBe(true);
  }
});

test('the native shell E2E step keeps test shells and their WebView2 profiles on the runner temp drive', () => {
  // On C:, the first document request waited for the fresh profile's cookie
  // database: 1.1 s on average and 10.4 s at worst, against 0.5 s at worst on
  // D:. The page stayed about:blank past the 15 s wait in five runs.
  const step = steps('windows', 'desktop.yml').get('Native shell end-to-end tests');
  if (step === undefined) throw new Error('desktop.yml: the windows job has no step named Native shell end-to-end tests');
  expect(step).toMatch(/^ {8}env:\n(?: {10}\S.*\n)*? {10}TEMP: \$\{\{ runner\.temp \}\}$/m);
  expect(step).toMatch(/^ {8}env:\n(?: {10}\S.*\n)*? {10}TMP: \$\{\{ runner\.temp \}\}$/m);
});

test('every E2E shard stops a hung run before its job limit and uploads the report', () => {
  // A shard cut by its job limit (35 min then) kept no log and no artifact (run
  // 39321123064): the run must end itself, from a deadline counted from the
  // job's first step, while the upload step can still run.
  const workflow = readFileSync(join(repo, '.github/workflows/ci.yml'), 'utf8');
  const e2e = steps('e2e-1');
  expect([...e2e.keys()][0]).toBe('Note when the job started');
  expect(e2e.get('Note when the job started')).toContain('BOITE_JOB_STARTED_MS=');
  const run = e2e.get('Browser and core end-to-end tests') ?? '';
  const minutes = /bun scripts\/ci\/flaky\.ts --job-started \$env:BOITE_JOB_STARTED_MS --job-minutes (\d+) @files/.exec(run)?.[1];
  expect(minutes).toBeDefined();
  expect(run).toContain('bun scripts/ci/e2e-shards.ts $env:E2E_SHARD 5');
  const { jobs } = Bun.YAML.parse(workflow) as { jobs: Record<string, { if: string }> };
  expect(jobs.changes).toMatchObject({ outputs: { skipE2E: '${{ steps.filter.outputs.skipE2E }}' } });
  for (const job of ['e2e-1', 'e2e-2', 'e2e-3', 'e2e-4', 'e2e-5']) {
    const start = workflow.indexOf(`\n  ${job}:\n`);
    expect(jobs[job]!.if).toContain(`needs.changes.outputs.e2e == 'true' && !contains(needs.changes.outputs.skipE2E, '${job.at(-1)}')`);
    expect(/timeout-minutes: (\d+)/.exec(workflow.slice(start))?.[1], job).toBe(minutes);
  }
  const upload = workflow.slice(workflow.indexOf('name: e2e-${{ env.E2E_SHARD }}-failure-captures') - 300);
  expect(upload).toMatch(/if: failure\(\) \|\| cancelled\(\)\n\s+with:\n\s+name: e2e-\$\{\{ env\.E2E_SHARD \}\}-failure-captures\n\s+path: tests\/e2e\/\.artifacts\//);
});

// A job that a failed need skips counts as passed in the ruleset, which does not require `Build core`.
test('what starts the core that builds pack runs without it too, and fails', () => {
  const { jobs } = Bun.YAML.parse(readFileSync(join(repo, '.github/workflows/ci.yml'), 'utf8')) as {
    jobs: Record<string, { if: string; needs: string[]; steps: { if?: string; uses?: string; with?: Record<string, string> }[] }>;
  };
  for (const id of ['e2e-1', 'e2e-2', 'e2e-3', 'e2e-4', 'e2e-5', 'stress']) {
    const job = jobs[id]!;
    expect(job.needs, id).toEqual(['changes', 'ui', 'e2e-core']);
    expect(job.if, id).toStartWith("${{ !cancelled() && needs.ui.result == 'success' && ");
    const fetched = job.steps.find((step) => step.uses?.startsWith('actions/download-artifact@') && step.with?.name === 'e2e-core');
    expect(fetched, id).toMatchObject({ if: "needs.changes.outputs.e2eCore == 'true'", with: { path: 'target/debug' } });
  }
});

test('the core main keeps is made again whenever a file its build reads changes', () => {
  const action = readFileSync(join(repo, '.github/actions/kept-core/action.yml'), 'utf8');
  const key = /key: core-\$\{\{ inputs\.name \}\}-\$\{\{ hashFiles\((.+)\) \}\}/.exec(action)?.[1] ?? '';
  const globs = [...key.matchAll(/'([^']+)'/g)].map(([, glob]) => glob!);
  const wanted = (file: string) => globs.some((glob) => !glob.startsWith('!') && new Bun.Glob(glob).match(file));
  const left = globs.filter((glob) => glob.startsWith('!')).map((glob) => new Bun.Glob(glob.slice(1)));
  const outside = new Set<string>();
  for (const file of new Bun.Glob('crates/*/src/**/*.rs').scanSync(repo)) {
    if (left.some((glob) => glob.match(file.replaceAll('\\', '/')))) continue;
    const source = readFileSync(join(repo, file), 'utf8');
    for (const [path] of source.matchAll(/(?:\.\.\/){3,}[\w./-]*/g)) outside.add(posix.join(posix.dirname(file.replaceAll('\\', '/')), path));
  }
  expect(outside.size).toBeGreaterThan(3);
  expect([...outside].filter((file) => !wanted(file.endsWith('/') ? `${file}one` : file))).toEqual([]);
});

test('the focused PR run exercises desktop and paired phone and retains its results', () => {
  const workflow = Bun.YAML.parse(readFileSync(join(repo, '.github/workflows/ci.yml'), 'utf8')) as {
    jobs: Record<string, { if: string; steps: { if?: string; name?: string; run?: string; with?: { name?: string } }[] }>;
  };
  const { ui, 'e2e-1': first, 'e2e-2': second } = workflow.jobs;
  expect(ui!.if).toContain("needs.changes.outputs.e2ePr == 'true'");
  expect(first!.if).toContain("needs.changes.outputs.e2ePr == 'true'");
  expect(second!.if).not.toContain('e2ePr');
  const run = first!.steps.find(step => step.name === 'Browser and core end-to-end tests');
  expect(run?.run).toContain('tests/e2e/phone-changes.test.ts');
  expect(run?.run).toContain('tests/e2e/mobile-focus.test.ts');
  const upload = first!.steps.find(step => step.with?.name === 'e2e-${{ env.E2E_SHARD }}-results');
  expect(upload?.if).toBe('always()');
});

test('every E2E teardown names a deadline of at least 30 s', () => {
  // Bun gives a hook 5 s by default. Closing a browser on the Windows runner
  // took 7 s, and the file failed after all its tests had passed.
  const short: string[] = [];
  const dir = join(repo, 'tests/e2e');
  for (const file of readdirSync(dir).filter((name) => name.endsWith('.test.ts'))) {
    const text = readFileSync(join(dir, file), 'utf8');
    for (const match of text.matchAll(/\bafterAll\(/g)) {
      let depth = 1;
      let index = (match.index ?? 0) + match[0].length;
      while (depth > 0 && index < text.length) {
        const char = text[index];
        if (char === '(') depth += 1;
        else if (char === ')') depth -= 1;
        index += 1;
      }
      const call = text.slice(match.index, index);
      const deadline = /,\s*([\d_]+)\s*\)$/.exec(call)?.[1];
      if (deadline === undefined || Number(deadline.replaceAll('_', '')) < 30_000) {
        short.push(`${file}:${text.slice(0, match.index).split('\n').length}`);
      }
    }
  }
  expect(short).toEqual([]);
});

test('the installer prepares native E2E independently of the browser UI and shards', () => {
  const workflow = Bun.YAML.parse(readFileSync(join(repo, '.github/workflows/ci.yml'), 'utf8')) as {
    jobs: { desktop: { with: Record<string, string> }; ui: { if: string } };
  };
  expect(workflow.jobs.desktop.with['native-e2e']).toBe("${{ needs.changes.outputs.desktop == 'true' }}");
  expect(workflow.jobs.desktop.with.enabled).toBe(workflow.jobs.desktop.with['native-e2e']);
  expect(workflow.jobs.ui.if).toBe("needs.changes.outputs.stress == 'true' || needs.changes.outputs.e2e == 'true' || needs.changes.outputs.e2ePr == 'true'");
  const installer = steps('windows', 'desktop.yml');
  expect(installer.get('Build installer once')).toContain('bun run build:shell');
  expect(installer.get('Native shell end-to-end tests')).toContain('if: inputs.native-e2e');
  expect(installer.get('Native shell end-to-end tests')).toContain('bun test tests/e2e/shell.test.ts');
});
