/**
 * The build the end-to-end suite runs as: a Dev one whatever the tree is
 * stamped (`testBuildVersion` in contracts), so the tests of a tagged feature
 * still run on a tree stamped for a Release or a Nightly. On a Dev tree it is
 * the stamped version and nothing changes.
 *
 * `tests/preload.ts` puts it in `BOITE_BUILD_VERSION` for every test process.
 * The UI builds and dev servers read it (`packages/ui/vite.config.ts`), and so
 * does a core run from the sources (`sourceBuildVersion` in
 * `packages/core/src/main.ts`); a core bundle ignores it. The production UI the
 * suite builds goes to `SUITE_UI_DIR`, never to `packages/ui/dist`, which the
 * packagers take as it is (`prod-ui.ts`).
 *
 * `tests/e2e/shell.test.ts` drives the shell a workflow packaged, a Release or
 * a Nightly as it was stamped, so its own cases cover what that build has. The
 * browser files it starts run in test processes of their own, as this build.
 */
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { testBuildVersion } from '../../../packages/contracts/src/experiments.ts';
import { releaseVersion } from '../../../packages/ui/release-version.ts';

export const SUITE_VERSION: string = testBuildVersion(releaseVersion());

/** What a process that builds or serves the UI, or starts a core, needs in its environment to be the suite's build. */
export const SUITE_ENV: Readonly<Record<string, string>> = { BOITE_BUILD_VERSION: SUITE_VERSION };

/** The suite's production UI, which `prod-ui.ts` builds. No packager reads this directory, and Docker leaves `tests` out. */
export const SUITE_UI_DIR: string = join(import.meta.dir, '..', '.artifacts', 'prod-ui');

/** The UI a core the suite starts serves: the suite's, once built. Never an override the test process inherited. */
export function suiteUiDir(): string {
  return existsSync(join(SUITE_UI_DIR, 'index.html')) ? SUITE_UI_DIR : '';
}
