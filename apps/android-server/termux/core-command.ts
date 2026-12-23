/**
 * What runs the core of a release: the program itself, or its scripts on the Bun
 * that the release names (docs/internals/releasing.md#which-core-is-packed).
 */
import { existsSync } from 'node:fs';
import { posix } from 'node:path';

const { join } = posix;

export function coreCommand(release: string, bun: string, ...args: string[]): [string, string[]] {
  const program = join(release, 'core', 'boite-core');
  return existsSync(program) ? [program, args] : [bun, [join(release, 'core', 'main.js'), ...args]];
}

/** The lines of `sh` that become the command line of the release that `current` leads to when they run. */
export function cliLines(current: string, bun: string): string[] {
  const core = join(current, 'core');
  return [
    `[ ! -x "${core}/boite-core" ] || exec "${core}/boite-core" cli "$@"`,
    `exec "${bun}" "${core}/main.js" cli "$@"`,
  ];
}
