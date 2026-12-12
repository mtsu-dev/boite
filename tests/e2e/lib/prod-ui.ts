import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { releaseVersion } from '../../../packages/ui/release-version.ts';
import { SUITE_ENV, SUITE_UI_DIR, SUITE_VERSION } from './suite-build.ts';

const ROOT = join(import.meta.dir, '..', '..', '..');
const UI = join(ROOT, 'packages', 'ui');
/**
 * The suite's production UI, built as the suite's version (`suite-build.ts`).
 * `packages/ui/dist` keeps the stamped build: the Linux and Android server
 * packagers and a deferred `tauri bundle` take that directory as it is.
 */
export const UI_DIST = SUITE_UI_DIR;
/** What `bun run build:ui` writes and `scripts/dev/instance.ts` serves: the build of the stamped version. */
export const STAMPED_UI_DIST = join(UI, 'dist');
/** Beside the suite's build, the stamp and the build it was made for. A restamped tree builds again. */
const SUITE_FILE = 'suite-build.json';
/**
 * What the build reads: a change to any of these makes a `dist` stale. The
 * bundle inlines the runtime values of `@boite/contracts`, the lockfile moves
 * whenever an installed dependency the bundle carries does, and the root
 * `package.json` holds the stamp.
 */
const UI_INPUTS = [
  join(ROOT, 'package.json'),
  ...['src', 'public', 'index.html', 'vite.config.ts', 'one-byte-scripts.ts', 'svelte.config.js', 'package.json'].map((name) => join(UI, name)),
  ...['src', 'package.json'].map((name) => join(ROOT, 'packages', 'contracts', name)),
  join(ROOT, 'bun.lock'),
];

/**
 * What only a development bundle carries: an import of the fake client, which
 * `?fake=1` loads under `import.meta.env.DEV` alone, and Svelte's dev runtime
 * metadata. A child of `bun test` inherits `NODE_ENV=test`, and Vite then
 * builds in development mode while still printing "building for production".
 * The production build resolves the fake client to an empty module
 * (`dropFakeClient` in `packages/ui/vite.config.ts`), so any mention of it
 * marks a development bundle.
 */
export function developmentMarkers(files: { name: string; text: string }[]): string[] {
  const found: string[] = [];
  for (const file of files) {
    if (file.text.includes('fake-client')) found.push(`${file.name}: imports fake-client`);
    if (file.text.includes('__svelte_meta')) found.push(`${file.name}: __svelte_meta`);
  }
  return found;
}

function newestInput(): number {
  let newest = 0;
  const walk = (path: string): void => {
    let stat;
    try {
      stat = statSync(path);
    } catch {
      return;
    }
    if (!stat.isDirectory()) {
      // UI tests sit beside the components but never reach the bundle.
      if (!path.endsWith('.test.ts')) newest = Math.max(newest, stat.mtimeMs);
      return;
    }
    for (const entry of readdirSync(path)) walk(join(path, entry));
  };
  for (const input of UI_INPUTS) walk(input);
  return newest;
}

function builtScripts(dir: string): { name: string; text: string }[] {
  const assets = join(dir, 'assets');
  if (!existsSync(assets)) return [];
  return readdirSync(assets).filter((name) => name.endsWith('.js')).map((name) => ({ name, text: readFileSync(join(assets, name), 'utf8') }));
}

/** What a build of `dir` lacks to be served: nothing when it is a production build newer than everything it was built from. */
function staleness(dir: string): string | null {
  const index = join(dir, 'index.html');
  if (!existsSync(index)) return 'missing';
  if (statSync(index).mtimeMs < newestInput()) return 'older than its sources';
  const markers = developmentMarkers(builtScripts(dir));
  return markers.length > 0 ? `a development build (${markers.join(', ')})` : null;
}

/** The stamp and the build the suite's UI is made for, as `suite-build.json` holds them. */
function suiteBuild(): { stamp: string; build: string } {
  return { stamp: releaseVersion(), build: SUITE_VERSION };
}

/** Why `dir` is not the suite's build of this stamp, from its `suite-build.json`, or null when it is. */
export function suiteBuildProblem(dir: string = UI_DIST): string | null {
  const wanted = suiteBuild();
  let found: unknown;
  try {
    found = JSON.parse(readFileSync(join(dir, SUITE_FILE), 'utf8'));
  } catch {
    return `holds no ${SUITE_FILE}`;
  }
  const { stamp, build } = (found ?? {}) as { stamp?: unknown; build?: unknown };
  return stamp === wanted.stamp && build === wanted.build ? null : `is built as ${String(build)} for ${String(stamp)}, not as ${wanted.build} for ${wanted.stamp}`;
}

/** Whether the suite's UI is a production build of the suite's version for this stamp, newer than everything it was built from. */
export function productionUiIsFresh(): boolean {
  return staleness(UI_DIST) === null && suiteBuildProblem() === null;
}

/**
 * Whether `packages/ui/dist` is a production build newer than everything it was
 * built from, the root `package.json` included, and no build of the suite's
 * version, which an earlier harness wrote there on a tree stamped for a Release.
 */
export function stampedUiIsFresh(): boolean {
  if (staleness(STAMPED_UI_DIST) !== null) return false;
  return SUITE_VERSION === releaseVersion() || !builtScripts(STAMPED_UI_DIST).some((file) => file.text.includes(SUITE_VERSION));
}

function buildUi(outDir: string, env: Record<string, string | undefined>): void {
  const built = Bun.spawnSync({
    cmd: ['bun', 'run', '--cwd', UI, 'build', '--outDir', outDir, '--emptyOutDir'],
    env: { ...env, NODE_ENV: 'production' },
    stdout: 'pipe',
    stderr: 'pipe',
    windowsHide: true,
  });
  if (!built.success) throw new Error(`the ui did not build:\n${built.stderr.toString()}`);
}

/**
 * The production UI a real core serves in the tests, the one the user gets but
 * built as the suite's version (`suite-build.ts`), in `UI_DIST`. Built again
 * only when it is missing, older than its sources, a development build an
 * earlier run left or made for another stamp or build, and always with
 * `NODE_ENV=production`. CI builds it once (`bun tests/e2e/lib/prod-ui.ts`, the
 * job "Build UI") and sets `BOITE_E2E_PREBUILT_UI=1`.
 *
 * Then `BOITE_UI_DIR` names it, for the cores this process starts: in process,
 * the test harness reads it when it starts one, and `startCore` passes it on.
 */
export function ensureProductionUi(): void {
  if (process.env.BOITE_E2E_PREBUILT_UI !== '1' && !productionUiIsFresh()) {
    buildUi(UI_DIST, { ...process.env, ...SUITE_ENV });
    writeFileSync(join(UI_DIST, SUITE_FILE), `${JSON.stringify(suiteBuild())}\n`);
  }
  // A downloaded artifact is newer or older than the checkout as it happens: what it is decides, not its time.
  if (!existsSync(join(UI_DIST, 'index.html'))) throw new Error(`Missing prebuilt UI: ${join(UI_DIST, 'index.html')}. Run bun tests/e2e/lib/prod-ui.ts first.`);
  const markers = developmentMarkers(builtScripts(UI_DIST));
  if (markers.length > 0) throw new Error(`${UI_DIST} is a development build (${markers.join(', ')}); run bun tests/e2e/lib/prod-ui.ts`);
  const other = suiteBuildProblem();
  if (other !== null) throw new Error(`${UI_DIST} ${other}; run bun tests/e2e/lib/prod-ui.ts`);
  process.env.BOITE_UI_DIR = UI_DIST;
}

/**
 * `packages/ui/dist` as `bun run build:ui` makes it, the stamped version's
 * build, for `scripts/dev/instance.ts`: built again only when it is missing,
 * older than its sources or a development build. A `BOITE_BUILD_VERSION` the
 * caller holds does not reach it.
 */
export function ensureStampedUi(): void {
  if (stampedUiIsFresh()) return;
  const env: Record<string, string | undefined> = { ...process.env };
  delete env.BOITE_BUILD_VERSION;
  buildUi(STAMPED_UI_DIST, env);
  const markers = developmentMarkers(builtScripts(STAMPED_UI_DIST));
  if (markers.length > 0) throw new Error(`${STAMPED_UI_DIST} is a development build (${markers.join(', ')})`);
}

if (import.meta.main) {
  ensureProductionUi();
  console.log(`prod-ui: ${UI_DIST} is a production build as ${SUITE_VERSION} for ${releaseVersion()}`);
}
