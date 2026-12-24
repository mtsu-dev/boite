import { appendFileSync } from 'node:fs';
import { RUST_CORE } from './core-kind.ts';
import { assignShards, e2eFiles, NATIVE, readDurations } from './e2e-shards.ts';

/** The workflows a `ci` run executes: itself and the ones it calls. */
export const CI_WORKFLOWS = ['.github/workflows/ci.yml', '.github/workflows/desktop.yml', '.github/workflows/server-verify.yml', '.github/workflows/android-server.yml'];

/**
 * Scripts only the nightly, a release, another workflow outside CI_WORKFLOWS
 * or a person runs, or only their tests import. `changes.test.ts` fails when
 * a job of CI_WORKFLOWS or a package starts using one.
 */
export const REPOSITORY_SCRIPTS = ['changelog.ts', 'commit-ci.ts', 'feature-modules.ts', 'nightly-retry.ts', 'nightly.ts', 'pr-comment.ts', 'pr-title.ts', 'queue-health.ts', 'server-provenance.ts', 'version-note.ts'].map((name) => `scripts/ci/${name}`);

/** The script tests the Windows installer job runs (desktop.yml), and their helpers. */
export const INSTALLER_SCRIPTS = ['installer-hooks.test.ts', 'installer-shortcuts.test.ts', 'installed-cli-windows.test.ts', 'stop-core.test.ts', 'installer-prerequisites.ts', 'installer-prerequisites.test.ts', 'stall-trace.ts', 'stall-trace.test.ts'].map((name) => `scripts/ci/${name}`);

// Unknown files run the complete suite. Documentation-only PRs still get the
// required job, so branch protection never waits for a filtered-out workflow.
export function affectedChecks(files: string[], rust = RUST_CORE) {
  const checks = { core: false, web: false, desktop: false, shellRust: false, server: false, androidServer: false, telemetry: false, e2eTypes: false, stress: false, browser: false };
  for (const file of files) {
    // The UI shows the same words, whichever core builds pack (instruction-blocks.test.ts).
    if (file === 'crates/core/src/guide/blocks.txt') checks.web = true;
    if (
      /^(docs\/.*\.md|README\.md|AGENTS\.md|CONTRIBUTING\.md|SECURITY\.md|CODE_OF_CONDUCT\.md|LICENSE)$/.test(file) ||
      /^\.github\/(ISSUE_TEMPLATE\/|pull_request_template\.md$|topics\.json$|CODEOWNERS$|labeler\.yml$)/.test(file) ||
      file === '.coderabbit.yaml' ||
      // Pictures and clips the docs show; code under docs/ still runs everything.
      /^docs\/.*\.(png|gif|jpe?g|webp|svg|mp4|webm)$/.test(file) ||
      // Repository checks, on every change, run oxlint, actionlint and the
      // tests of scripts/ci. A workflow or a script no job of ci.yml or the
      // workflows it calls reaches needs nothing more.
      file === '.oxlintrc.json' ||
      (/^\.github\/workflows\/[^/]+\.yml$/.test(file) && !CI_WORKFLOWS.includes(file)) ||
      (/^scripts\/ci\/[^/]+\.test\.ts$/.test(file) && file !== 'scripts/ci/changes.test.ts' && !INSTALLER_SCRIPTS.includes(file)) ||
      REPOSITORY_SCRIPTS.includes(file) ||
      // The core and the window in Rust have their tests in a workflow of their own (rust.yml).
      (/^(crates\/|Cargo\.(toml|lock)$)/.test(file) && (!rust || /^crates\/(app\/|[^/]+\/tests\/)/.test(file))) ||
      // The native Android app has its own workflow (mobile.yml); its
      // package.json is a workspace member and stays a shared input.
      (file.startsWith('apps/mobile/') && file !== 'apps/mobile/package.json')
    ) continue;
    if (/^(crates\/|Cargo\.(toml|lock)$)/.test(file)) {
      // The core that every package and the server image hold. The shell's build.rs counts the steps of its journal.
      checks.desktop = checks.shellRust = checks.server = true;
    } else if (file.startsWith('apps/android-server/termux/')) {
      // The release bundle: the core suite packs it, the web job type-checks
      // it and the Linux x64 desktop job builds it. The changes job always
      // runs its tests.
      checks.core = checks.web = checks.desktop = true;
      if (file === 'apps/android-server/termux/minisign.ts') checks.server = true;
    } else if (file.startsWith('apps/android-server/') || file === '.github/workflows/android-server.yml' || file === 'scripts/ci/android-server-apk.ts' || file === 'scripts/ci/android-version.ts') {
      // Boite Server's APK drives the core through Termux and reads nothing from it.
      checks.androidServer = true;
    } else if (file.startsWith('apps/shell/')) {
      checks.desktop = checks.shellRust = true;
    } else if (/^packages\/(core|contracts)\//.test(file)) {
      // The shell's Rust tests compile apps/shell/src-tauri and start inline
      // fake cores, never this code; its build.rs reads only SCHEMA_VERSION,
      // which the desktop builds compile.
      checks.core = checks.web = checks.desktop = checks.server = checks.telemetry = checks.e2eTypes = checks.stress = true;
      if (file.startsWith('packages/contracts/')) checks.browser = true;
    } else if (file.startsWith('tests/e2e/')) {
      checks.desktop = checks.e2eTypes = checks.browser = true;
      // Stress fixtures use the same isolated core and browser harness.
      if (file.startsWith('tests/e2e/lib/')) checks.stress = true;
    } else if (file.startsWith('tests/contract/')) {
      // The scenarios both transports pass: the real core's contract tests
      // and the fake client's (packages/ui/src/lib/fake-client.contract.test.ts).
      checks.core = checks.web = true;
    } else if (INSTALLER_SCRIPTS.includes(file)) {
      checks.desktop = true;
    } else if (file === 'scripts/ci/core-durations.json') {
      // Recorded seconds only move files between shards of the same suite.
      checks.core = true;
    } else if (file === 'scripts/ci/ui-durations.json') {
      checks.web = true;
    } else if (file === 'scripts/ci/e2e-durations.json') {
      checks.desktop = true;
    } else if (/^(Dockerfile$|\.dockerignore$|docker\/)/.test(file)) {
      checks.server = true;
    } else if (file.startsWith('packages/ui/')) {
      checks.web = checks.desktop = checks.server = checks.stress = checks.browser = true;
      // browser.rs embeds these two page scripts with include_str!.
      if (/^packages\/ui\/src\/lib\/preview-(picker|highlight)\.js$/.test(file)) checks.shellRust = true;
    } else if (file.startsWith('telemetry/')) {
      checks.web = checks.telemetry = true;
    } else if (/^(tests\/stress\/|bench\/agent-stress\.ts$|bench\/lib\/)/.test(file)) {
      checks.web = checks.stress = true;
    } else if (/^(bench\/|scripts\/architecture\/|packages\/plugin-sdk\/|examples\/plugins\/)/.test(file)) {
      // The web job type-checks these; the changes job tests architecture
      // scripts and the plugin SDK. The core never imports the SDK.
      checks.web = true;
    } else {
      // Dependencies, shared builds and unknown inputs stay safe.
      checks.core = checks.web = checks.desktop = checks.shellRust = checks.server = checks.androidServer = checks.telemetry = checks.e2eTypes = checks.stress = checks.browser = true;
    }
  }
  return checks;
}

export function needsCodeChecks(files: string[]): boolean {
  return Object.values(affectedChecks(files)).some(Boolean);
}

export function needsWorkflowLint(files: string[]): boolean {
  return files.some((file) => /^\.github\/(workflows|actions)\//.test(file) || file.startsWith('scripts/ci/'));
}

/** Protection and shared inputs need the actual Windows boundary, including on pull requests. */
export function needsNativeWindows(files: string[]): boolean {
  return files.some((file) => /^packages\/core\/(src\/(platform\/|execution-|drivers\/(?:[^/]+\/)?protected[^/]*\.ts$|contacts\/native-execution\.ts$)|bin\/install-windows-sandbox\.ts$|test\/protected)/.test(file)
    // Both native helpers run its opt-in provider scope tests in ci.yml.
    || file === 'packages/core/test/shared-access.test.ts'
    || ['package.json', 'bun.lock', '.github/workflows/ci.yml', '.github/actions/setup/action.yml', 'scripts/ci/changes.ts', 'scripts/ci/changes.test.ts'].includes(file))
    || Object.values(affectedChecks(files)).every(Boolean);
}

// Linux builds on the oldest runner that carries WebKitGTK 4.1: its glibc (2.35)
// is the floor for every Linux user a published package can serve. Intel macOS
// is cross-built on Apple Silicon and smoke-tested under Rosetta: the Intel
// runner took 14 minutes where Apple Silicon took 8 (nightly 37234148865).
export type Platform = { id: string; name: string; runner: string; target?: string };
const LINUX_X64: Platform = { id: 'linux-x64', name: 'Linux x64', runner: 'ubuntu-22.04' };
const LINUX_ARM64: Platform = { id: 'linux-arm64', name: 'Linux arm64', runner: 'ubuntu-22.04-arm' };
const MACOS_ARM64: Platform = { id: 'macos-arm64', name: 'macOS arm64', runner: 'macos-15' };
const MACOS_X64: Platform = { id: 'macos-x64', name: 'macOS x64', runner: 'macos-15', target: 'x86_64-apple-darwin' };
// The merge queue builds no Mac and no arm64 package: main does, after the merge.
const PORTABLE_QUEUE = [LINUX_X64];
export const PORTABLE_ALL = [LINUX_X64, LINUX_ARM64, MACOS_ARM64, MACOS_X64];

// The merge queue runs the core suite where every pull request's users are and
// where its jobs start at once: Linux x64 and Windows. Three groups of the old
// matrix asked for nine Mac jobs where the organization gets five at a time, so
// a group's Mac suite ended up to 70 minutes after it started, and that suite
// failed in 54 of the 210 groups that reached a verdict from 2026-12-15 to
// 2026-12-17. Main pushes, releases and manual runs keep the Linux arm64 and
// both Mac suites, the Intel one on a scarce runner (322 to 409 s a PR on
// 2026-10-17): a failure only they can see shows on main, which the nightly
// publishes from only when green.
// `shards` splits a runner's files over that many jobs, cut on recorded seconds
// (scripts/ci/core-shards.ts): Linux x64 gates every pull request and Windows
// is the slowest suite; both Macs' and Linux arm64's ran out of their 15 minutes. Each shard
// is a job of its own in ci.yml.
export type CoreRunner = { os: string; name: string; shards?: number };
const CORE_QUEUE: CoreRunner[] = [
  { os: 'ubuntu-24.04', name: 'Linux x64', shards: 2 },
  { os: 'windows-2025', name: 'Windows x64', shards: 2 },
];
export const CORE_ALL: CoreRunner[] = [
  CORE_QUEUE[0]!,
  { os: 'ubuntu-24.04-arm', name: 'Linux arm64', shards: 2 },
  CORE_QUEUE[1]!,
  { os: 'macos-15', name: 'macOS arm64', shards: 2 },
  { os: 'macos-15-intel', name: 'macOS x64', shards: 3 },
];

// `queue` gates a merge in the merge queue, `warm` follows it on main, `full`
// is a release or a manual run. Main runs the Mac and arm64 packages and core
// suites the queue leaves out, and refreshes caches. `pr`, a pull request draft
// or ready, normally runs the Linux checks; protection inputs add native
// Windows. The queue runs the Windows and Linux x64 rest on top of main
// (docs/internals/ci.md#pull-request-runs).
// A push event alone provides no proof that its tree passed PR tests, so every
// mode runs the affected suites. A main push compares with the last main commit
// whose CI passed, not the previous push: a cancelled or failed run's changes
// are tested again, so a green main commit has every suite passing on some tree
// that its later changes did not affect. The nightly publishes on that alone.
export type Mode = 'pr' | 'queue' | 'warm' | 'full';

export function ciMode(event: string, force: boolean): Mode {
  if (force) return 'full';
  if (event === 'pull_request') return 'pr';
  if (event === 'merge_group') return 'queue';
  if (event === 'push') return 'warm';
  return 'full';
}

// A pull request keeps the Linux core suite, type checks, UI tests, focused
// checks and its bundle sizes; protection inputs also select Windows
// core/native tests and browser inputs add a focused desktop/phone shard.
// Desktop packages, full E2E, stress, Docker and APKs wait for the queue;
// macOS and Linux arm64 for main.
const CORE_PR: CoreRunner[] = CORE_QUEUE.slice(0, 1);

type Plan = ReturnType<typeof affectedChecks> & {
  size: boolean;
  nativeWindows: boolean;
  e2e: boolean;
  e2ePr: boolean;
  /** The jobs that start the core which builds pack need the one of `crates/` built first. */
  e2eCore: boolean;
  portable: string;
  coreRunners: string;
  skipE2E?: string;
};

export function plan(checks: ReturnType<typeof affectedChecks>, mode: Mode, nativeWindows = false, rust = RUST_CORE): Plan {
  if (mode === 'pr') {
    const pr = plan({ ...checks, desktop: false, server: false, androidServer: false, stress: false }, 'queue', nativeWindows, rust);
    const runners = nativeWindows ? CORE_QUEUE.filter((runner) => runner.os === 'ubuntu-24.04' || runner.os === 'windows-2025') : CORE_PR;
    // The queue skips Bundle size, which compares a pull request with its base.
    return { ...pr, size: checks.desktop, e2ePr: checks.browser, e2eCore: rust && checks.browser, coreRunners: JSON.stringify(runners) };
  }
  return {
    ...checks,
    size: checks.desktop,
    nativeWindows,
    // Full suites already cover these focused checks.
    telemetry: checks.telemetry && !checks.core,
    e2eTypes: checks.e2eTypes && !checks.web,
    e2e: checks.desktop,
    e2ePr: false,
    e2eCore: rust && (checks.desktop || checks.stress),
    portable: JSON.stringify(mode === 'queue' ? PORTABLE_QUEUE : PORTABLE_ALL),
    coreRunners: JSON.stringify(mode === 'queue' ? CORE_QUEUE : CORE_ALL),
  };
}

// A queue base can itself be another pending group. Only narrow queue jobs
// when both the event diff and every change since main are isolated test edits.
export function queueTests(base: string, head = 'HEAD', main = 'refs/remotes/origin/main', cwd = process.cwd()): string[] | undefined {
  function git(...args: string[]) {
    const result = Bun.spawnSync(['git', ...args], { cwd, stdout: 'pipe', stderr: 'pipe' });
    return result.exitCode === 0 ? result.stdout.toString() : undefined;
  }
  if (git('merge-base', '--is-ancestor', base, head) === undefined) return;
  const start = git('merge-base', '--all', main, base)?.trim();
  if (!start || !/^[a-f0-9]{40}$/.test(start)) return;
  const files = new Set<string>();
  const ranges = [[base, head] as const];
  if (start !== base) ranges.push([start, base]);
  for (const [from, to] of ranges) {
    // No rename detection: moves, additions, deletions and symlinks all fall back.
    const raw = git('diff', '--raw', '--no-renames', '-z', from, to);
    if (!raw?.endsWith('\0')) return;
    const entries = raw.slice(0, -1).split('\0');
    for (let i = 0; i < entries.length; i += 2) {
      const file = entries[i + 1];
      if (!/^:100644 100644 [a-f0-9]+ [a-f0-9]+ M$/.test(entries[i]!) ||
          !file || !/^(packages\/core\/test|tests\/e2e)\/[a-zA-Z0-9_-]+\.test\.ts$/.test(file)) return;
      // ALLGREEN requires each predecessor to pass its own jobs. Validate
      // both ranges, but schedule only the entries edited by this group.
      if (from === base) files.add(file);
    }
  }
  return [...files];
}

// shell.test.ts spawns these again with BOITE_E2E_SHELL_EXE set.
const nativeBrowserTests = ['browser-parity', 'browser-remote', 'browser-placement'].map(name => `tests/e2e/${name}.test.ts`);

function skippedBrowserShards(entries: string[]): string | undefined {
  if (!entries.length) return '';
  const files = e2eFiles();
  if (entries.some(file => !files.includes(file))) return;
  return assignShards(files, readDurations().seconds, 5)
    .flatMap((shard, index) => shard.files.some(file => entries.includes(file)) ? [] : [index + 1]).join(',');
}

export function queuePlan(checks: ReturnType<typeof affectedChecks>, nativeWindows: boolean, tests?: string[], rust = RUST_CORE) {
  if (!tests?.length) return plan(checks, 'queue', nativeWindows, rust);
  const jobs = plan(checks, 'queue', nativeWindows || needsNativeWindows(tests), rust);
  const browser = tests.filter(file => file.startsWith('tests/e2e/') && file !== NATIVE);
  const skipE2E = skippedBrowserShards(browser);
  if (skipE2E === undefined) return jobs;
  const core = tests.filter(file => file.startsWith('packages/core/test/')).map(file => file.slice('packages/core/test/'.length));
  // Core test entries feed neither the sidecar nor browser fixtures. Keep
  // both UI shards for Core edits (one type-checks Core).
  return {
    ...jobs,
    desktop: tests.includes(NATIVE) || browser.some(file => nativeBrowserTests.includes(file)),
    e2e: browser.length > 0,
    e2eCore: rust && browser.length > 0,
    skipE2E,
    stress: false,
    server: false,
    portable: '[]',
    queueCoreTests: JSON.stringify(core),
  };
}

type Run = { head_sha: string };

/** The newest main commit whose CI passed, other than `head` and older than it. */
export function lastGreen(runs: Run[], head: string, isAncestor: (sha: string) => boolean): string | undefined {
  return runs.find((run) => run.head_sha !== head && isAncestor(run.head_sha))?.head_sha;
}

async function mainBase(head: string): Promise<string | undefined> {
  const { GITHUB_API_URL: api = 'https://api.github.com', GITHUB_REPOSITORY: repo, GH_TOKEN: token } = process.env;
  if (!repo || !token) return undefined;
  try {
    const response = await fetch(`${api}/repos/${repo}/actions/workflows/ci.yml/runs?branch=main&event=push&status=success&per_page=50`, {
      headers: { authorization: `Bearer ${token}`, accept: 'application/vnd.github+json' }, signal: AbortSignal.timeout(30_000),
    });
    if (!response.ok) throw new Error(`answered ${response.status}`);
    const { workflow_runs: runs } = await response.json() as { workflow_runs: Run[] };
    const isAncestor = (sha: string) => /^[a-f0-9]{40}$/.test(sha) &&
      Bun.spawnSync(['git', 'merge-base', '--is-ancestor', sha, head], { stdout: 'ignore', stderr: 'ignore' }).exitCode === 0;
    return lastGreen(runs, head, isAncestor);
  } catch (error) {
    console.warn(`::warning::no passing main commit to compare with (${error instanceof Error ? error.message : String(error)}); running every check`);
    return undefined;
  }
}

if (import.meta.main) {
  const force = process.env.FORCE_CHECKS === 'true';
  const head = Bun.spawnSync(['git', 'rev-parse', 'HEAD'], { stdout: 'pipe' }).stdout.toString().trim();
  const mainPush = process.env.GITHUB_EVENT_NAME === 'push' && process.env.GITHUB_REF === 'refs/heads/main';
  const base = force ? undefined : mainPush ? await mainBase(head) : process.env.BASE_SHA;
  if (mainPush && base) console.log(`Comparing with ${base}, the last main commit whose CI passed`);
  const mode = ciMode(process.env.GITHUB_EVENT_NAME ?? '', force);
  let tests: string[] | undefined;
  let checks = affectedChecks(['unknown']);
  let workflows = true;
  let nativeWindows = true;
  if (!force && base && /^[a-f0-9]{40}$/.test(base) && !/^0+$/.test(base)) {
    // A move between packages affects both its old and new runtime.
    const diff = Bun.spawnSync(['git', 'diff', '--no-renames', '--name-only', '-z', base, 'HEAD'], { stdout: 'pipe', stderr: 'pipe' });
    if (diff.exitCode !== 0) console.warn('::warning::Cannot read change history, running every check');
    else {
      const files = diff.stdout.toString().split('\0').filter(Boolean);
      checks = affectedChecks(files);
      workflows = needsWorkflowLint(files);
      nativeWindows = needsNativeWindows(files);
      if (mode === 'queue') tests = queueTests(base);
    }
  }
  const jobs = mode === 'queue' ? queuePlan(checks, nativeWindows, tests) : plan(checks, mode, nativeWindows);
  const output = Object.entries({ ...jobs, workflows, mode }).map(([key, value]) => `${key}=${value}\n`).join('');
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, output);
  process.stdout.write(output);
}
