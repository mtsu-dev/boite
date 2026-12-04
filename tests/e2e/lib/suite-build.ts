/**
 * The build the end-to-end suite runs as: a Dev one whatever the tree is
 * stamped (`testBuildVersion` in contracts), so the tests of a tagged feature
 * still run on a tree stamped for a Release or a Nightly. On a Dev tree it is
 * the stamped version and nothing changes.
 *
 * `tests/preload.ts` puts it in `BOITE_BUILD_VERSION` for every test process.
 * The UI builds and dev servers read it (`packages/ui/vite.config.ts`), and so
 * does a core run from the sources (`sourceBuildVersion` in
 * `packages/core/src/main.ts`); a core bundle ignores it. The native shell runs
 * the Release it packaged, so its tests cover finished features only
 * (`tests/e2e/shell.test.ts`).
 */
import { testBuildVersion } from '../../../packages/contracts/src/experiments.ts';
import { releaseVersion } from '../../../packages/ui/release-version.ts';

export const SUITE_VERSION: string = testBuildVersion(releaseVersion());

/** What a process that builds or serves the UI, or starts a core, needs in its environment to be the suite's build. */
export const SUITE_ENV: Readonly<Record<string, string>> = { BOITE_BUILD_VERSION: SUITE_VERSION };
