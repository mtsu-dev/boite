import pkg from '../package.json';

export const CORE_VERSION: string = pkg.version;

/**
 * The version these sources run as when it is not the stamped one: the test
 * harness names a Dev build in `BOITE_BUILD_VERSION` (`tests/preload.ts`), so
 * the tests of a tagged feature run on a tree stamped for a Release too. Read
 * from the sources only: a bundle was compiled as its stamped kind
 * (`__BOITE_BUILD_KIND__`) and keeps its version, whatever its environment says.
 */
export function sourceBuildVersion(env: Record<string, string | undefined> = process.env, compiled: boolean = typeof __BOITE_BUILD_KIND__ !== 'undefined'): string | undefined {
  return compiled ? undefined : env.BOITE_BUILD_VERSION || undefined;
}

/**
 * The version a feature gate outside the core reads (`boite design`): the one
 * the sources run as, else the stamped one, as the core takes it.
 */
export function runVersion(): string {
  return sourceBuildVersion() ?? CORE_VERSION;
}
