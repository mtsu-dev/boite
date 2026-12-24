import { lstatSync, readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { zipSync, type ZipOptions, type Zippable } from 'fflate';

/** A program for `zipSync`: the mode, which Unix keeps in the upper half, lets every unpacker leave it one. */
const program = (file: string): [Uint8Array, ZipOptions] => [readFileSync(file), { os: 3, attrs: 0o100_755 << 16 }];

/**
 * Resolves fflate from the core workspace that owns this dependency. `host` is
 * how the Rust core talks to the process its agents run in: they outlive an
 * update to a release that says the same.
 */
export function serverBundle(core: string, ui: string, version: string, host?: number): Uint8Array {
  if (!/^\d+\.\d+\.\d+(?:-[\w.-]+)?$/.test(version)) throw new Error('Server bundle version must be a semantic version');
  const entries: Zippable = {
    'boite-core': program(core),
    'boite': program(join(import.meta.dir, '../shims/boite')),
    'server-release.json': Buffer.from(JSON.stringify({ version, host })),
  };
  addTree(entries, ui, 'ui/');
  if (!entries['ui/index.html']) throw new Error('Server UI bundle is missing index.html');
  return zipSync(entries, { level: 6 });
}

/** The Bun pin of apps/android-server/termux/install.sh, which every Android release runs on. */
export function androidBunPin(installer: string): { version: string; sha256: string } {
  const version = /^BUN_VERSION=(\d+\.\d+\.\d+)$/m.exec(installer)?.[1];
  const sha256 = /^BUN_SHA256=([0-9a-f]{64})$/m.exec(installer)?.[1];
  if (!version || !sha256) throw new Error('install.sh must set BUN_VERSION=<x.y.z> and BUN_SHA256=<64 hex digits>');
  return { version, sha256 };
}

/**
 * What `core/main.js` is beside the Rust core: the controllers of older releases
 * ask for that file, and start it. Newer ones start the program themselves.
 */
const TO_PROGRAM = `import { spawn } from 'node:child_process';
import { chmodSync } from 'node:fs';
import { join } from 'node:path';
const program = join(import.meta.dir, 'boite-core');
chmodSync(program, 0o755);
const core = spawn(program, process.argv.slice(2), { stdio: 'inherit' });
for (const signal of ['SIGTERM', 'SIGINT']) process.on(signal, () => core.kill(signal));
core.on('exit', (code) => process.exit(code ?? 1));
`;

/**
 * The Android server, with the controller that installs and supervises it in
 * Termux (docs/internals/android-server.md). `core` is the Rust core for
 * Android, or the folder of `bun run build`: Bun compiles no Android
 * executable, so the TypeScript core ships as scripts for the Bun the bundle
 * names, which runs the controller either way.
 */
export async function androidServerBundle(core: string, ui: string, termux: string, version: string): Promise<Uint8Array> {
  if (!/^\d+\.\d+\.\d+(?:-[\w.-]+)?$/.test(version)) throw new Error('Server bundle version must be a semantic version');
  const bun = androidBunPin(readFileSync(join(termux, 'install.sh'), 'utf8'));
  const entries: Zippable = {
    'managed-update.ts': readFileSync(join(termux, 'managed-update.ts')),
    'server-release.json': Buffer.from(JSON.stringify({ version, bun })),
  };
  if (lstatSync(core).isFile()) {
    entries['core/boite-core'] = program(core);
    entries['core/main.js'] = Buffer.from(TO_PROGRAM);
  } else addScripts(entries, core);
  addTree(entries, ui, 'ui/');
  if (!entries['ui/index.html']) throw new Error('Server UI bundle is missing index.html');
  // Existing installers and supervisors copy the controller as a single file.
  const { outputs: [controller] } = await Bun.build({ entrypoints: [join(termux, 'boite-server.ts')], target: 'bun' });
  if (!controller) throw new Error('Android server controller build produced no output');
  entries['boite-server.ts'] = new Uint8Array(await controller.arrayBuffer());
  return zipSync(entries, { level: 6 });
}

function addScripts(entries: Zippable, dist: string): void {
  // The echo provider's login script, which the core finds beside its scripts (Dockerfile).
  entries['core/shipped/echo-login.ts'] = readFileSync(join(import.meta.dir, '../src/providers/shipped/echo-login.ts'));
  for (const entry of readdirSync(dist, { withFileTypes: true })) {
    // The compiled executables of other platforms stay out; the scripts and their assets go in.
    if (!entry.isFile() || entry.name.startsWith('boite-core')) continue;
    entries[`core/${entry.name}`] = readFileSync(join(dist, entry.name));
  }
  if (!entries['core/main.js']) throw new Error(`${dist} has no main.js: run bun run build:core first`);
}

function addTree(entries: Zippable, directory: string, prefix: string): void {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const file = join(directory, entry.name);
    if (lstatSync(file).isSymbolicLink()) throw new Error(`Server UI bundle must not contain symlinks: ${file}`);
    if (entry.isDirectory()) addTree(entries, file, `${prefix}${entry.name}/`);
    else if (entry.isFile()) entries[`${prefix}${entry.name}`] = readFileSync(file);
    else throw new Error(`Expected a regular server UI file: ${file}`);
  }
}
