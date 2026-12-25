/**
 * Which core `bun run dev:instance` starts, and all that differs between the
 * two: how each is called, and which journal it reads. A core is named as
 * `BOITE_E2E_CORE` names it: a program of the Rust core, or `ts` for the
 * sources of `packages/core`.
 */
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join, resolve } from 'node:path';
import { SCHEMA_VERSION } from '../../packages/core/src/journal/schema.ts';
import { RUST_CORE as PACKED_IN_RUST, rustJournal } from '../ci/core-kind.ts';
import { RUST_CORE } from '../../tests/e2e/lib/core.ts';
import { rustVersion } from './dev-data.ts';

const ROOT = resolve(import.meta.dir, '..', '..');
const MAIN = join(ROOT, 'packages', 'core', 'src', 'main.ts');
const SHELL_BUILDS = join(ROOT, 'apps', 'shell', 'src-tauri', 'target', 'release');

/** The core of a run that has no shell. */
export const BARE_CORE = RUST_CORE === undefined ? 'ts' : resolve(RUST_CORE);
/** The core that `stage:core` puts beside the Boite Dev shell. */
export const SHELL_CORE = PACKED_IN_RUST ? join(SHELL_BUILDS, process.platform === 'win32' ? 'boite-core.exe' : 'boite-core') : 'ts';

export const isRust = (core: string): boolean => core !== 'ts';

/** The journal schema that the sources of this checkout have. */
export function sourceSchema(core: string): number {
  return isRust(core) ? rustJournal() : SCHEMA_VERSION;
}

/** Why `core` cannot be started, or null when it can. Nothing is built here. */
export function missing(core: string): string | null {
  if (!isRust(core) || existsSync(core)) return null;
  return [
    `There is no core at ${core}. Nothing was started. Get one in either way:`,
    '  cargo build -p boite-cli                    build it from crates/',
    '  BOITE_E2E_CORE=<path of a boite-core>       take a built one, for a change of the UI: that of the installed Boite is beside its',
    '                                              program (docs/internals/development.md, "Without compiling")',
  ].join('\n');
}

/**
 * The journal schema `core` brings data to. A program may be older or newer
 * than this checkout, and has no word for it: it is given an empty folder.
 */
export function coreSchema(core: string): number {
  if (!isRust(core)) return SCHEMA_VERSION;
  const folder = mkdtempSync(join(tmpdir(), 'boite-dev-schema-'));
  try {
    const { error } = spawnSync(core, ['try', folder], { env: { ...process.env, BOITE_DATA_DIR: folder }, timeout: 20_000, killSignal: 'SIGKILL', windowsHide: true });
    const found = rustVersion(folder);
    if (found === null) throw new Error(`${core} is not a Rust core of Boite: ${error?.message ?? 'it made no journal'}. Expected the program boite or boite-core of a build that has one, or ts.`);
    return found;
  } finally {
    rmSync(folder, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  }
}

/** What `start` says of the core: a program is as old as its last build. */
export function described(core: string): string {
  return isRust(core) ? `${core}, built ${statSync(core).mtime.toLocaleString('sv')}` : 'packages/core, from this checkout\'s sources';
}

export function coreCommand(core: string, args: string[]): string[] {
  return isRust(core) ? [core, 'core', ...args] : [process.execPath, MAIN, ...args];
}

/** The `boite` command of that same core. A program named `boite-core` takes it for its own after `cli`. */
export function cliCommand(core: string, args: string[]): string[] {
  if (!isRust(core)) return [process.execPath, MAIN, 'cli', ...args];
  return /^boite-core(\.exe)?$/i.test(basename(core)) ? [core, 'cli', ...args] : [core, ...args];
}

/** The sources find the UI of this checkout by themselves, a program looks beside itself. */
export function coreEnv(core: string): Record<string, string> {
  return isRust(core) ? { BOITE_UI_DIR: join(ROOT, 'packages', 'ui', 'dist') } : {};
}
