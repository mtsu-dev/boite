#!/usr/bin/env bun
/**
 * The window as a page of the web, beside the interface of packages/ui:
 *
 *   bun crates/app/page/build.ts [--quick]
 *
 * It compiles crates/app for a browser and puts the page in packages/ui/public, which no commit holds: the next
 * `bun run build:ui` packs it, and the core serves it at /window.html. `--quick` leaves out what makes it small, which
 * takes most of the time.
 *
 * It takes the Rust target wasm32-unknown-unknown, and the wasm-bindgen of Cargo.lock on the PATH
 * (`cargo install --locked wasm-bindgen-cli --version <that one>`).
 */
import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { windowLicenses } from '../package/licenses.ts';

const root = resolve(import.meta.dir, '..', '..', '..');
const TARGET = 'wasm32-unknown-unknown';
/** Makes the program a fifth smaller. */
const OPTIMIZER = 'binaryen@134.0.0';
/** What the browsers of docs/internals/phone.md have, and Rust writes. */
const FEATURES = ['bulk-memory', 'nontrapping-float-to-int', 'sign-ext', 'mutable-globals', 'reference-types', 'multivalue'];

/** The wasm-bindgen that the program is compiled with: another one refuses it. */
export function bindgen(lock: string): string {
  const version = /name = "wasm-bindgen"\nversion = "([^"]+)"/.exec(lock.replaceAll('\r\n', '\n'))?.[1];
  if (!version) throw new Error('Cargo.lock names no wasm-bindgen');
  return version;
}

/** The files of the page by where they go: the program and what starts it change their name with their bytes. */
export function pageOf(html: string, script: string, program: Uint8Array): Record<string, string | Uint8Array> {
  const name = `window-${createHash('sha256').update(script).update(program).digest('hex').slice(0, 8)}`;
  return {
    'window.html': html.replaceAll('__NAME__', name),
    [`assets/${name}.js`]: script.replaceAll('window_bg.wasm', `${name}_bg.wasm`),
    [`assets/${name}_bg.wasm`]: program,
  };
}

async function run(command: string[], env: Record<string, string> = {}): Promise<void> {
  const code = await Bun.spawn(command, { cwd: root, env: { ...process.env, ...env }, stdio: ['ignore', 'inherit', 'inherit'], windowsHide: true }).exited;
  if (code !== 0) throw new Error(`${command.join(' ')} ended with ${code}`);
}

async function main(quick: boolean): Promise<void> {
  const version = bindgen(readFileSync(join(root, 'Cargo.lock'), 'utf8'));
  const found = Bun.which('wasm-bindgen') ? Bun.spawnSync(['wasm-bindgen', '--version'], { windowsHide: true }).stdout.toString().trim() : 'none';
  if (found !== `wasm-bindgen ${version}`) {
    throw new Error(`the page takes wasm-bindgen ${version}, and the PATH has ${found}: cargo install --locked wasm-bindgen-cli --version ${version}`);
  }
  const small = { CARGO_PROFILE_RELEASE_LTO: 'fat', CARGO_PROFILE_RELEASE_CODEGEN_UNITS: '1', CARGO_PROFILE_RELEASE_OPT_LEVEL: 's' };
  const fast = { CARGO_PROFILE_RELEASE_LTO: 'off', CARGO_PROFILE_RELEASE_CODEGEN_UNITS: '16', CARGO_PROFILE_RELEASE_OPT_LEVEL: '2' };
  await run(['cargo', 'rustc', '--locked', '--package', 'boite-app', '--lib', '--release', '--crate-type', 'cdylib', '--target', TARGET],
    { CARGO_PROFILE_RELEASE_PANIC: 'abort', CARGO_PROFILE_RELEASE_STRIP: 'none', ...(quick ? fast : small) });
  const room = mkdtempSync(join(tmpdir(), 'boite-window-'));
  try {
    const built = join(process.env.CARGO_TARGET_DIR ?? join(root, 'target'), TARGET, 'release', 'app.wasm');
    await run(['wasm-bindgen', '--target', 'web', '--no-typescript', '--out-name', 'window', '--out-dir', room, built]);
    const program = join(room, 'window_bg.wasm');
    if (!quick) {
      const features = FEATURES.map((feature) => `--enable-${feature}`);
      await run(['bunx', '--package', OPTIMIZER, 'wasm-opt', '-O2', '--strip-debug', '--strip-producers', ...features, program, '-o', program]);
    }
    const files = pageOf(readFileSync(join(import.meta.dir, 'window.html'), 'utf8'), readFileSync(join(room, 'window.js'), 'utf8'), readFileSync(program));
    const out = join(root, 'packages', 'ui', 'public');
    mkdirSync(join(out, 'assets'), { recursive: true });
    for (const name of readdirSync(join(out, 'assets')).filter((name) => name.startsWith('window-'))) rmSync(join(out, 'assets', name));
    for (const [name, bytes] of Object.entries(files)) writeFileSync(join(out, name), bytes);
    writeFileSync(join(out, 'window-licenses.txt'), windowLicenses(TARGET));
  } finally {
    rmSync(room, { recursive: true, force: true });
  }
}

if (import.meta.main) await main(process.argv.includes('--quick'));
