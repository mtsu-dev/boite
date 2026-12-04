import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { SUITE_ENV, SUITE_VERSION } from './suite-build.ts';

const ROOT = join(import.meta.dir, '..', '..', '..');
const UI = join(ROOT, 'packages', 'ui');
export const UI_DIST = join(UI, 'dist');
const UI_INDEX = join(UI_DIST, 'index.html');
/**
 * What the build reads: a change to any of these makes a `dist` stale. The
 * bundle inlines the runtime values of `@boite/contracts`, and the lockfile
 * moves whenever an installed dependency the bundle carries does.
 */
const UI_INPUTS = [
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

function builtScripts(): { name: string; text: string }[] {
  const assets = join(UI_DIST, 'assets');
  if (!existsSync(assets)) return [];
  return readdirSync(assets).filter((name) => name.endsWith('.js')).map((name) => ({ name, text: readFileSync(join(assets, name), 'utf8') }));
}

/**
 * Whether the bundle is the suite's build (`suite-build.ts`): it names that
 * version, as the app's own build (`packages/ui/vite.config.ts`) or as the
 * stamped one on a Dev tree. A Release that `build:shell` left there does not.
 */
export function isSuiteBuild(files: { name: string; text: string }[], version: string = SUITE_VERSION): boolean {
  return files.some((file) => file.text.includes(version));
}

/** Whether `dist` is a production build of the suite's version, newer than everything it was built from. */
export function productionUiIsFresh(): boolean {
  if (!existsSync(UI_INDEX) || statSync(UI_INDEX).mtimeMs < newestInput()) return false;
  const scripts = builtScripts();
  return developmentMarkers(scripts).length === 0 && isSuiteBuild(scripts);
}

/**
 * The production UI a real core serves, the one the user gets, built as the
 * suite's version (`suite-build.ts`). Built again only when `dist` is missing,
 * older than its sources, a development build an earlier run left or a build
 * of another kind, and always with `NODE_ENV=production`. CI builds it once
 * (`bun tests/e2e/lib/prod-ui.ts`, the job "Build UI") and sets
 * `BOITE_E2E_PREBUILT_UI=1`. No package ships that artifact: `build:shell`
 * and the Docker image build the UI again from the stamped version.
 */
export function ensureProductionUi(): void {
  if (process.env.BOITE_E2E_PREBUILT_UI !== '1') {
    if (!productionUiIsFresh()) {
      const built = Bun.spawnSync({
        cmd: ['bun', 'run', '--cwd', UI, 'build'],
        env: { ...process.env, ...SUITE_ENV, NODE_ENV: 'production' },
        stdout: 'pipe',
        stderr: 'pipe',
        windowsHide: true,
      });
      if (!built.success) throw new Error(`the ui did not build:\n${built.stderr.toString()}`);
    }
  }
  if (!existsSync(UI_INDEX)) throw new Error(`Missing prebuilt UI: ${UI_INDEX}. Run bun tests/e2e/lib/prod-ui.ts first.`);
  const scripts = builtScripts();
  const markers = developmentMarkers(scripts);
  if (markers.length > 0) throw new Error(`${UI_DIST} is a development build (${markers.join(', ')}); run bun tests/e2e/lib/prod-ui.ts`);
  if (!isSuiteBuild(scripts)) throw new Error(`${UI_DIST} is not built as ${SUITE_VERSION}, the suite's build; run bun tests/e2e/lib/prod-ui.ts`);
}

if (import.meta.main) {
  ensureProductionUi();
  console.log(`prod-ui: ${UI_DIST} is a production build as ${SUITE_VERSION}`);
}
