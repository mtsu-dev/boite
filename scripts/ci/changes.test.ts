import { expect, test } from 'bun:test';
import { readFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { CI_WORKFLOWS, INSTALLER_SCRIPTS, REPOSITORY_SCRIPTS, affectedChecks, ciMode, lastGreen, needsCodeChecks, needsNativeWindows, needsWorkflowLint, plan, queuePlan, queueTests } from './changes.ts';
import { assignShards, e2eFiles, readDurations } from './e2e-shards.ts';

const none = { core: false, web: false, desktop: false, shellRust: false, server: false, androidServer: false, telemetry: false, e2eTypes: false, stress: false, browser: false };
const allChecks = { core: true, web: true, desktop: true, shellRust: true, server: true, androidServer: true, telemetry: true, e2eTypes: true, stress: true, browser: true };

test('checks follow runtime boundaries and combine changed paths', () => {
  expect(affectedChecks(['apps/shell/src-tauri/src/main.rs'])).toEqual({ ...none, desktop: true, shellRust: true });
  expect(affectedChecks(['Dockerfile'])).toEqual({ ...none, server: true });
  expect(affectedChecks(['packages/ui/src/app.css'])).toEqual({ ...none, web: true, desktop: true, server: true, stress: true, browser: true });
  expect(affectedChecks(['packages/core/src/main.ts'])).toEqual({ ...allChecks, shellRust: false, androidServer: false, browser: false });
  expect(affectedChecks(['tests/e2e/ui.test.ts', 'docker/compose.yml'])).toEqual({ ...none, desktop: true, server: true, e2eTypes: true, browser: true });
});

test('the shell Rust tests run only for the inputs they compile', () => {
  // browser.rs embeds two page scripts; the rest of the UI, the core and the contracts never reach the crate.
  for (const file of ['apps/shell/src-tauri/src/lib.rs', 'apps/shell/src-tauri/Cargo.lock', 'packages/ui/src/lib/preview-picker.js', 'packages/ui/src/lib/preview-highlight.js', '.cargo/config.toml', 'package.json', 'bun.lock']) {
    expect(affectedChecks([file]).shellRust).toBe(true);
  }
  for (const file of ['packages/core/src/main.ts', 'packages/contracts/src/index.ts', 'packages/ui/src/App.svelte', 'packages/ui/src/lib/attention.ts', 'tests/e2e/shell.test.ts', 'Dockerfile']) {
    const checks = affectedChecks([file]);
    expect(checks.shellRust).toBe(false);
    // The desktop builds and their smoke tests still run where the file reaches them.
    if (file.startsWith('packages/')) expect(checks.desktop).toBe(true);
  }
  expect(affectedChecks(['packages/core/src/main.ts', 'apps/shell/src-tauri/src/lib.rs']).shellRust).toBe(true);
  for (const mode of ['pr', 'queue', 'warm', 'full'] as const) {
    expect(plan(affectedChecks(['packages/core/src/main.ts']), mode).shellRust).toBe(false);
    expect(plan(affectedChecks(['unknown']), mode).shellRust).toBe(true);
  }
});

test('Boite Server builds its APK for the app and the bundle checks for its Termux scripts', () => {
  for (const file of ['apps/android-server/app/src/main/java/com/boite/server/App.kt', 'apps/android-server/VERSION', '.github/workflows/android-server.yml', 'scripts/ci/android-server-apk.ts', 'scripts/ci/android-version.ts']) {
    expect(affectedChecks([file])).toEqual({ ...none, androidServer: true });
  }
  // The release bundle carries termux/, not the APK.
  expect(affectedChecks(['apps/android-server/termux/boite-server.ts'])).toEqual({ ...none, core: true, web: true, desktop: true });
  expect(affectedChecks(['apps/android-server/termux/minisign.ts'])).toEqual({ ...none, core: true, web: true, desktop: true, server: true });
});

test('ordinary benches and architecture scripts keep the cheap type-check route', () => {
  for (const file of ['bench/retitle.ts', 'scripts/architecture/check.ts', 'packages/plugin-sdk/src/connect.ts', 'examples/plugins/hello/src/main.ts']) {
    expect(affectedChecks([file])).toEqual({ ...none, web: true });
  }
  expect(affectedChecks(['bench/retitle.ts', 'packages/core/src/main.ts'])).toEqual({ ...allChecks, shellRust: false, androidServer: false, browser: false });
});

test('telemetry-only changes require behavioral relay coverage on PRs and main', () => {
  for (const file of ['telemetry/src/index.ts', 'telemetry/wrangler.toml']) {
    const checks = affectedChecks([file]);
    expect(checks).toEqual({ ...none, web: true, telemetry: true });
    for (const mode of ['pr', 'queue', 'warm', 'full'] as const) expect(plan(checks, mode).telemetry).toBe(true);
  }
});

test('E2E-only changes require focused type checking without UI unit tests', () => {
  for (const file of ['tests/e2e/ui.test.ts', 'tests/e2e/lib/core.ts', 'tests/e2e/tsconfig.json']) {
    expect(plan(affectedChecks([file]), 'queue')).toMatchObject({ desktop: true, e2e: true, e2eTypes: true, web: false });
  }
});

test('pull requests affecting the desktop or phone client run focused browser E2E', () => {
  for (const file of ['packages/ui/src/App.svelte', 'packages/contracts/src/threads.ts', 'tests/e2e/mobile-focus.test.ts', 'bun.lock']) {
    expect(plan(affectedChecks([file]), 'pr'), file).toMatchObject({ desktop: false, e2e: false, e2ePr: true });
  }
  for (const file of ['docs/internals/ci.md', 'packages/core/src/cli.ts', 'Dockerfile']) {
    expect(plan(affectedChecks([file]), 'pr'), file).toMatchObject({ e2ePr: false });
  }
  const ui = affectedChecks(['packages/ui/src/App.svelte']);
  for (const mode of ['queue', 'warm', 'full'] as const) {
    expect(plan(ui, mode), mode).toMatchObject({ e2e: true, e2ePr: false });
  }
});

test('the core of crates/ is built once for the jobs that start one, when builds pack it', () => {
  const built = (file: string, mode: Parameters<typeof plan>[1], rust = true) => plan(affectedChecks([file], rust), mode, false, rust).e2eCore;
  for (const file of ['packages/ui/src/App.svelte', 'crates/core/src/lib.rs', 'tests/e2e/ui.test.ts']) {
    expect(built(file, 'queue'), file).toBe(true);
    expect(built(file, 'queue', false), file).toBe(false);
  }
  expect(built('tests/stress/drivers.test.ts', 'queue')).toBe(true);
  expect(built('docs/internals/ci.md', 'queue')).toBe(false);
  // A pull request starts one for its focused browser tests alone.
  expect(built('packages/ui/src/App.svelte', 'pr')).toBe(true);
  expect(built('crates/core/src/lib.rs', 'pr')).toBe(false);
});

test('stress fixtures and their bench helpers require the bounded stress suite', () => {
  for (const file of ['tests/stress/drivers.test.ts', 'tests/stress/lib/protocol-load.ts', 'bench/agent-stress.ts', 'bench/lib/health.ts']) {
    expect(affectedChecks([file])).toEqual({ ...none, web: true, stress: true });
  }
  for (const mode of ['queue', 'warm', 'full'] as const) {
    expect(plan(affectedChecks(['packages/core/src/scheduler.ts']), mode).stress).toBe(true);
  }
  expect(affectedChecks(['packages/ui/src/App.svelte'])).toEqual({ ...none, web: true, desktop: true, server: true, stress: true, browser: true });
  expect(affectedChecks(['tests/e2e/lib/core.ts'])).toEqual({ ...none, desktop: true, e2eTypes: true, stress: true, browser: true });
});

test('shared inputs and unknown files fail open to every check', () => {
  for (const file of ['bun.lock', 'package.json', '.github/workflows/ci.yml', 'new-config.json']) {
    expect(Object.values(affectedChecks([file])).every(Boolean)).toBe(true);
  }
  expect(affectedChecks(['packages/contracts/src/index.ts'])).toEqual({ ...allChecks, shellRust: false, androidServer: false });
  expect(Object.values(affectedChecks(['README.md', '.coderabbit.yaml'])).some(Boolean)).toBe(false);
});

test('docs-only changes keep the cheap check path', () => {
  expect(needsCodeChecks(['README.md', 'docs/internals/server.md', 'LICENSE'])).toBe(false);
  expect(needsCodeChecks(['SECURITY.md', 'CODE_OF_CONDUCT.md', '.github/CODEOWNERS', '.github/labeler.yml'])).toBe(false);
  expect(needsCodeChecks(['docs/media/boite-dark.gif', 'docs/images/panel.png', 'docs/media/tour.webm'])).toBe(false);
});

test('what only the repository checks run selects no other job', () => {
  for (const file of ['.oxlintrc.json', '.github/workflows/nightly.yml', '.github/workflows/mobile.yml', '.github/workflows/release.yml', 'scripts/ci/required-checks.test.ts', 'scripts/ci/nightly-retry.ts', 'scripts/ci/changelog.ts', 'apps/mobile/src-tauri/gen/android/app/build.gradle.kts', 'crates/core/tests/it/main.rs', 'crates/app/src/app.rs']) {
    expect(needsCodeChecks([file]), file).toBe(false);
    expect(needsNativeWindows([file]), file).toBe(false);
  }
  // They still get actionlint.
  expect(needsWorkflowLint(['.github/workflows/nightly.yml', 'scripts/ci/nightly.ts'])).toBe(true);
  // What a ci run executes, the selection itself and a shared manifest keep every check.
  for (const file of [...CI_WORKFLOWS.filter((path) => !path.endsWith('android-server.yml')), 'scripts/ci/changes.test.ts', 'apps/mobile/package.json']) {
    expect(Object.values(affectedChecks([file])).every(Boolean), file).toBe(true);
  }
});

test('a change of the Rust core builds what holds it, once the packages do', () => {
  for (const file of ['crates/core/src/lib.rs', 'crates/cli/src/main.rs', 'Cargo.lock']) {
    expect(affectedChecks([file], true), file).toEqual({ ...none, desktop: true, shellRust: true, server: true });
    expect(affectedChecks([file], false), file).toEqual(none);
  }
  const words = ['crates/core/src/guide/blocks.txt'];
  expect(affectedChecks(words, true)).toEqual({ ...none, web: true, desktop: true, shellRust: true, server: true });
  expect(affectedChecks(words, false)).toEqual({ ...none, web: true });
});

const root = new URL('../../', import.meta.url).pathname;
/** Tracked files with a match for `pattern`, each with its matches. */
function grep(pattern: string): string[][] {
  const result = Bun.spawnSync(['git', 'grep', '-ozE', pattern], { cwd: root, stdout: 'pipe', stderr: 'pipe' });
  // 1 is no match; anything else is a failed search, not a clean tree.
  expect([0, 1], result.stderr.toString()).toContain(result.exitCode);
  return result.stdout.toString().split('\n').filter(Boolean).map((line) => line.split('\0'));
}

test('no job a ci run executes and no package uses a repository-only script', () => {
  // A file is read by a ci job unless it selects none: a test of scripts/ci
  // the repository checks alone run names the script it tests, harmlessly.
  const reads = (file: string) => CI_WORKFLOWS.includes(file) || file.startsWith('.github/actions/') ||
    (file.startsWith('scripts/ci/') ? !['scripts/ci/changes.ts', 'scripts/ci/changes.test.ts'].includes(file) && needsCodeChecks([file]) : !file.startsWith('.github/'));
  const names = REPOSITORY_SCRIPTS.map((script) => script.slice('scripts/ci/'.length).replace(/\.ts$/, ''));
  // A path to one: `scripts/ci/nightly.ts`, `../ci/nightly`, or `./nightly` beside it.
  const users = grep(`(ci/|['"]\\./)(${names.join('|')})(\\.ts)?['"[:space:])]`).filter(([file]) => reads(file));
  expect(users).toEqual([]);
  // A script a ci workflow runs by name selects at least the job that runs it.
  const named = grep('scripts/ci/[A-Za-z0-9_.-]+\\.(ts|mts|sh)').filter(([file]) => CI_WORKFLOWS.includes(file)).flatMap(([, ...hits]) => hits);
  expect(named).toContain('scripts/ci/installer-hooks.test.ts');
  for (const script of named) expect(needsCodeChecks([script]), script).toBe(true);
  for (const script of INSTALLER_SCRIPTS) expect(affectedChecks([script]), script).toEqual({ ...none, desktop: true });
});

test('contract scenarios and recorded seconds select the suites that read them', () => {
  for (const file of ['tests/contract/scenarios.ts', 'tests/contract/state.ts']) {
    expect(affectedChecks([file])).toEqual({ ...none, core: true, web: true });
    expect(needsNativeWindows([file])).toBe(false);
  }
  expect(affectedChecks(['scripts/ci/core-durations.json'])).toEqual({ ...none, core: true });
  expect(affectedChecks(['scripts/ci/ui-durations.json'])).toEqual({ ...none, web: true });
  expect(affectedChecks(['scripts/ci/e2e-durations.json'])).toEqual({ ...none, desktop: true });
  expect(plan(affectedChecks(['scripts/ci/e2e-durations.json']), 'queue')).toMatchObject({ e2e: true });
});

test('workflow lint follows workflows, local actions and their decision scripts', () => {
  expect(needsWorkflowLint(['README.md'])).toBe(false);
  for (const path of ['.github/workflows/ci.yml', '.github/actions/setup/action.yml', 'scripts/ci/changes.ts']) {
    expect(needsWorkflowLint([path])).toBe(true);
  }
});

test('native Windows proof follows protection code and shared toolchain inputs', () => {
  for (const file of ['packages/core/src/platform/windows/protected-tool.c', 'packages/core/src/platform/protected-checkout.ts', 'packages/core/src/execution-policy.ts', 'packages/core/src/drivers/muse/protected.ts', 'packages/core/src/drivers/protected-bridge.ts', 'packages/core/src/contacts/native-execution.ts', 'packages/core/bin/install-windows-sandbox.ts', 'packages/core/test/protected-windows.test.ts', 'bun.lock', 'package.json', '.github/workflows/ci.yml', 'scripts/ci/changes.ts', 'new-config.json']) {
    expect(needsNativeWindows([file]), file).toBe(true);
    const pr = plan(affectedChecks([file]), 'pr', needsNativeWindows([file]));
    expect(pr.nativeWindows).toBe(true);
    expect(JSON.parse(pr.coreRunners).map((runner: { os: string }) => runner.os)).toEqual(['ubuntu-24.04', 'windows-2025']);
    expect(pr.desktop).toBe(false);
  }
  for (const file of ['docs/internals/ci.md', 'packages/ui/src/App.svelte', 'packages/core/src/cli.ts', 'Dockerfile']) {
    expect(needsNativeWindows([file]), file).toBe(false);
    expect(plan(affectedChecks([file]), 'pr', needsNativeWindows([file])).coreRunners).toBe(plan(affectedChecks([file]), 'pr').coreRunners);
  }
  for (const mode of ['queue', 'warm', 'full'] as const) {
    expect(plan(allChecks, mode, true).nativeWindows).toBe(true);
  }
});

test('shared-access exercises native Windows scopes in every mode', () => {
  const files = ['packages/core/test/shared-access.test.ts'];
  const checks = affectedChecks(files);
  const native = needsNativeWindows(files);
  for (const mode of ['pr', 'queue', 'warm', 'full'] as const) {
    const jobs = mode === 'queue' ? queuePlan(checks, native, files) : plan(checks, mode, native);
    expect(jobs, mode).toMatchObject({ core: true, nativeWindows: true });
    expect(jobs.coreRunners, mode).toContain('"os":"windows-2025"');
  }
  expect(needsNativeWindows(['packages/core/test/shared-access-other.test.ts'])).toBe(false);
});

test('runtime, build inputs and unknown files require the complete suite', () => {
  for (const path of ['packages/core/src/main.ts', 'bun.lock', 'Dockerfile', '.github/workflows/ci.yml', 'new-config.json', 'docs/example.ts']) {
    expect(needsCodeChecks(['README.md', path])).toBe(true);
  }
});

test('pull requests, main pushes and forced runs pick their mode', () => {
  // Draft or ready, a pull request runs the same plan.
  expect(ciMode('pull_request', false)).toBe('pr');
  expect(ciMode('pull_request', true)).toBe('full');
  // A merge group compares with its main base and runs the full matrix.
  expect(ciMode('merge_group', false)).toBe('queue');
  expect(ciMode('push', false)).toBe('warm');
  expect(ciMode('push', true)).toBe('full');
  expect(ciMode('workflow_dispatch', false)).toBe('full');
  expect(ciMode('schedule', false)).toBe('full');
});

test('main pushes run affected tests and the portable architectures the queue leaves out', () => {
  const all = affectedChecks(['packages/core/src/main.ts']);
  const queue = plan(all, 'queue');
  expect(queue).toMatchObject({ core: true, web: true, desktop: true, server: true, e2e: true });
  const runners = (portable: string) => JSON.parse(portable).map((platform: { runner: string; target?: string }) => platform.target ?? platform.runner);
  expect(runners(queue.portable)).toEqual(['ubuntu-22.04']);
  const warm = plan(all, 'warm');
  expect(warm).toMatchObject({ core: true, web: true, desktop: true, server: true, e2e: true, stress: true });
  // Intel macOS is cross-built on Apple Silicon: no portable leg waits for an Intel runner.
  expect(runners(warm.portable)).toEqual(['ubuntu-22.04', 'ubuntu-22.04-arm', 'macos-15', 'x86_64-apple-darwin']);
  expect(JSON.parse(warm.portable).map((platform: { runner: string }) => platform.runner)).not.toContain('macos-15-intel');
  const full = plan(all, 'full');
  expect(full).toMatchObject({ core: true, e2e: true });
  expect(JSON.parse(full.portable)).toHaveLength(4);
  expect(plan(affectedChecks(['README.md']), 'warm')).toMatchObject({ ...none, e2e: false });
});

test('a pull request runs only the Linux checks and leaves the rest to the merge queue', () => {
  const all = affectedChecks(['packages/core/src/main.ts']);
  const pr = plan(all, 'pr');
  expect(pr).toMatchObject({ core: true, web: true, desktop: false, e2e: false, server: false, androidServer: false, stress: false });
  expect(JSON.parse(pr.coreRunners)).toEqual([{ os: 'ubuntu-24.04', name: 'Linux x64', shards: 2 }]);
  // Bundle size still measures a desktop change: the queue skips it.
  expect(pr.size).toBe(true);
  expect(plan(affectedChecks(['telemetry/src/index.ts']), 'pr').size).toBe(false);
  // Focused checks still stand in for absent full suites.
  expect(plan(affectedChecks(['tests/e2e/ui.test.ts']), 'pr')).toMatchObject({ e2eTypes: true, desktop: false, e2e: false, size: true });
  expect(plan(affectedChecks(['telemetry/src/index.ts']), 'pr')).toMatchObject({ web: true, telemetry: true });
  expect(plan(affectedChecks(['README.md']), 'pr')).toMatchObject({ ...none, e2e: false, size: false });
});

test('the merge queue runs every check the changes select, on Linux x64 and Windows', () => {
  const queue = plan(affectedChecks(['unknown']), 'queue', true);
  expect(queue).toMatchObject({ ...allChecks, telemetry: false, e2eTypes: false, e2e: true, nativeWindows: true });
  expect(JSON.parse(queue.coreRunners).map((runner: { os: string }) => runner.os)).toEqual(['ubuntu-24.04', 'windows-2025']);
  expect(JSON.parse(queue.portable).map((platform: { id: string }) => platform.id)).toEqual(['linux-x64']);
});

test('the merge queue runs the core suite without a Mac or arm64 runner; main, releases and manual runs keep them', () => {
  const all = affectedChecks(['packages/core/src/main.ts']);
  const runners = (mode: 'queue' | 'warm' | 'full') => JSON.parse(plan(all, mode).coreRunners).map((runner: { os: string }) => runner.os);
  expect(runners('queue')).toEqual(['ubuntu-24.04', 'windows-2025']);
  for (const mode of ['warm', 'full'] as const) expect(runners(mode)).toEqual(['ubuntu-24.04', 'ubuntu-24.04-arm', 'windows-2025', 'macos-15', 'macos-15-intel']);
  // A pull request's protection inputs still reach both queue runners.
  expect(JSON.parse(plan(all, 'pr', true).coreRunners).map((runner: { os: string }) => runner.os)).toEqual(runners('queue'));
  // ci.yml names each core job after its runner: `Core tests (macOS x64)`.
  expect(JSON.parse(plan(all, 'full').coreRunners).map((runner: { name: string }) => runner.name))
    .toEqual(['Linux x64', 'Linux arm64', 'Windows x64', 'macOS arm64', 'macOS x64']);
});

test('a main push compares with the last main commit whose CI passed, skipping cancelled and failed runs', () => {
  const head = 'h'.repeat(40);
  const [green, older] = ['g', 'o'].map((letter) => letter.repeat(40));
  // The API lists only passing runs, newest first: a cancelled or failed push is absent, so its changes stay in the diff.
  const ancestors = new Set([green, older]);
  expect(lastGreen([{ head_sha: green }, { head_sha: older }], head, (sha) => ancestors.has(sha))).toBe(green);
  // A rerun of the head's own passing run, or a newer commit's run, is no base.
  expect(lastGreen([{ head_sha: head }, { head_sha: 'n'.repeat(40) }, { head_sha: older }], head, (sha) => ancestors.has(sha))).toBe(older);
  expect(lastGreen([], head, () => true)).toBeUndefined();
});

test('focused checks are covered by the full core and web jobs when both apply', () => {
  expect(plan(affectedChecks(['telemetry/src/index.ts', 'packages/core/src/main.ts']), 'warm'))
    .toMatchObject({ core: true, telemetry: false, web: true, e2eTypes: false });
});

test('only edits to existing test entries across the queue can narrow queue jobs', () => {
  const cwd = mkdtempSync(join(tmpdir(), 'queue-'));
  function git(...args: string[]) {
    const result = Bun.spawnSync(['git', ...args], { cwd, stdout: 'pipe', stderr: 'pipe' });
    expect(result.exitCode, result.stderr.toString()).toBe(0);
    return result.stdout.toString().trim();
  }
  function commit() {
    git('add', '-A');
    git('commit', '-qm', 'fixture');
    return git('rev-parse', 'HEAD');
  }
  const a = 'packages/core/test/a.test.ts';
  const b = 'packages/core/test/b.test.ts';
  const e = 'tests/e2e/inline-views.test.ts';
  const edit = (file: string, value = 'edited') => writeFileSync(join(cwd, file), value);
  try {
    git('init', '-q');
    git('config', 'user.name', 'Fixture');
    git('config', 'user.email', 'fixture@example.invalid');
    mkdirSync(join(cwd, 'packages/core/test'), { recursive: true });
    mkdirSync(join(cwd, 'tests/e2e'), { recursive: true });
    for (const path of [a, b, e, 'bun.lock']) edit(path, 'original');
    const sharedInputs = ['tests/e2e/lib/client.ts', 'packages/core/test/harness.ts', 'packages/core/test/settle.ts',
      'apps/shell/scripts/stage-sidecar.ts', 'scripts/ci/desktop-smoke.ts', 'packages/ui/src/App.svelte', 'packages/contracts/src/index.ts'];
    for (const file of sharedInputs) {
      mkdirSync(join(cwd, file, '..'), { recursive: true });
      edit(file, 'original');
    }
    const inputs = commit();
    edit(e);
    const e2e = commit();
    expect(queueTests(inputs, e2e, inputs, cwd)).toEqual([e]);
    for (const file of sharedInputs) {
      edit(file);
      const mixed = commit();
      expect(queueTests(inputs, mixed, inputs, cwd), file).toBeUndefined();
      edit(file, 'original');
    }
    edit(e, 'original');
    const start = commit();
    edit(a);
    const first = commit();
    edit(e);
    edit(b);
    const second = commit();
    const tests = queueTests(first, second, start, cwd);
    expect(tests).toEqual([b, e]);
    const isolated = queuePlan(affectedChecks([a]), false, queueTests(start, first, start, cwd));
    expect(isolated).toMatchObject({ core: true, web: true, desktop: false, e2e: false, stress: false, server: false, queueCoreTests: '["a.test.ts"]' });
    edit(a, 'again');
    const coreOnly = commit();
    expect(queueTests(second, coreOnly, start, cwd)).toEqual([a]);
    git('checkout', '-q', second);
    expect(queuePlan(affectedChecks([a]), false, [a, 'packages/core/test/protected-windows.test.ts'])).toMatchObject({ nativeWindows: true });
    git('update-ref', 'refs/remotes/origin/main', start);
    const output = join(cwd, '.git', 'plan');
    const result = Bun.spawnSync([process.execPath, join(import.meta.dir, 'changes.ts')], {
      cwd, env: { ...process.env, GITHUB_EVENT_NAME: 'merge_group', BASE_SHA: first, GITHUB_OUTPUT: output, FORCE_CHECKS: 'false' },
    });
    expect(result.exitCode, result.stderr.toString()).toBe(0);
    expect(readFileSync(output, 'utf8').split('\n')).toContain('queueCoreTests=["b.test.ts"]');
    // Build the trees in the index so this also works without native symlink privileges.
    for (const mode of ['100755', '120000']) {
      git('update-index', '--cacheinfo', mode, git('rev-parse', 'HEAD:' + a), a);
      const changed = git('commit-tree', git('write-tree'), '-p', second, '-m', 'mode');
      expect(queueTests(second, changed, second, cwd), mode).toBeUndefined();
    }
    git('restore', '--staged', a);
    const checks = affectedChecks([e, b]);
    const jobs = queuePlan(checks, false, tests);
    expect(jobs).toMatchObject({ ...plan(checks, 'queue'), portable: '[]', desktop: false, server: false, stress: false, queueCoreTests: '["b.test.ts"]' });

    expect(queueTests(start, first, 'missing', cwd)).toBeUndefined();
    expect(queueTests(second, first, start, cwd)).toBeUndefined();
    edit('bun.lock');
    const shared = commit();
    edit(a, 'third');
    const third = commit();
    expect(queueTests(shared, third, start, cwd)).toBeUndefined();
    git('mv', a, 'packages/core/test/c.test.ts');
    const renamed = commit();
    git('rm', b);
    const removed = commit();
    for (const [from, to] of [[third, renamed], [renamed, removed]] as const) {
      expect(queueTests(from, to, from, cwd)).toBeUndefined();
    }
    expect(queuePlan(checks, true, undefined)).toEqual(plan(checks, 'queue', true));
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
});

test('Core and E2E test entries are never imported as helpers or application inputs', () => {
  const imports = grep(`(from |import[ (]|require[(])['"][^'"]*[.]test([.]ts)?['"]`);
  expect(imports.filter(([file]) => /^(apps|packages|tests)\//.test(file))).toEqual([]);
});

test('the queue builds the installer only for the shell and the browser tests it launches', () => {
  const shell = 'tests/e2e/shell.test.ts';
  const browser = 'tests/e2e/inline-views.test.ts';
  const select = (...files: string[]) => queuePlan(affectedChecks(files), false, files);
  expect(select(browser)).toMatchObject({ desktop: false, e2e: true, e2eTypes: true, portable: '[]' });
  expect(select(shell)).toMatchObject({ desktop: true, e2e: false, e2eTypes: true, portable: '[]' });
  expect(select(shell, browser)).toMatchObject({ desktop: true, e2e: true, skipE2E: select(browser).skipE2E });
  const launched = readFileSync(join(root, shell), 'utf8').match(/tests\/e2e\/[a-z-]+\.test\.ts/g);
  expect(launched?.length).toBeGreaterThan(0);
  for (const file of launched!) {
    expect(select(file), file).toMatchObject({ desktop: true, e2e: true, portable: '[]' });
  }
  const unknown = 'tests/e2e/unknown.test.ts';
  expect(select(unknown, browser)).toEqual(plan(affectedChecks([unknown, browser]), 'queue'));
});

test('only skip browser shards without a changed entry', () => {
  const tests = ['tests/e2e/inline-views.test.ts', 'tests/e2e/phone-stop.test.ts'];
  const checks = affectedChecks(tests);
  const shards = assignShards(e2eFiles(), readDurations().seconds, 5);
  const selected = queuePlan(checks, false, tests);
  expect(selected.skipE2E?.length).toBeGreaterThan(0);
  for (const [i, shard] of shards.entries()) {
    expect(selected.skipE2E?.includes(String(i + 1))).toBe(!tests.some(file => shard.files.includes(file)));
  }
});
