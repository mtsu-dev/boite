/**
 * The core build `stage-sidecar.ts` stages, the first half of `stage:core`.
 *
 * On Windows the sidecar is Bun's signed runtime running the bundle of
 * `build:core`, so compiling `dist/boite-core.exe` there only cost time and a
 * 100 MB write nothing read. Everywhere else the sidecar is that compiled core,
 * from `build:core:exe`, which runs `build:core` first. The benches that time
 * the compiled core on Windows still build it on request: `bun run build:core:exe`.
 *
 * The Rust core (scripts/ci/core-kind.ts) is one program on every platform. It
 * goes where the compiled TypeScript core would be, under the same name.
 */
import { copyFileSync, mkdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import manifest from '../../../package.json';
import { RUST_CORE } from '../../../scripts/ci/core-kind.ts';
import { shellTarget } from './targets.ts';

const root = resolve(import.meta.dir, '..', '..', '..');

async function run(command: string[], env = process.env): Promise<void> {
  const child = Bun.spawn(command, { cwd: root, env, stdout: 'inherit', stderr: 'inherit', stdin: 'inherit', windowsHide: true });
  if (await child.exited !== 0) process.exit(child.exitCode ?? 1);
}

async function rustCore(): Promise<void> {
  const { triple, suffix, cross } = shellTarget();
  // What a published shell is built with is for a program that waits for a person, not for this one.
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith('CARGO_PROFILE_RELEASE_')));
  const target = resolve(root, process.env.CARGO_TARGET_DIR ?? 'target');
  await run(['cargo', 'build', '--release', '--locked', '--package', 'boite-cli', '--target-dir', target, ...(cross ? ['--target', triple] : [])],
    { ...env, BOITE_VERSION: process.env.BOITE_VERSION ?? manifest.version });
  const dist = join(root, 'packages', 'core', 'dist');
  mkdirSync(dist, { recursive: true });
  copyFileSync(join(target, ...(cross ? [triple] : []), 'release', `boite${suffix}`), join(dist, `boite-core${suffix}`));
}

if (RUST_CORE) await rustCore();
else await run([process.execPath, 'run', process.platform === 'win32' ? 'build:core' : 'build:core:exe']);
