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
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import manifest from '../../../package.json';
import { RUST_CORE } from '../../../scripts/ci/core-kind.ts';
import { crateLicenses } from './crate-licenses.ts';
import { shellTarget } from './targets.ts';

const root = resolve(import.meta.dir, '..', '..', '..');
const ANDROID = 'aarch64-linux-android';

async function run(command: string[], env = process.env): Promise<void> {
  const child = Bun.spawn(command, { cwd: root, env, stdout: 'inherit', stderr: 'inherit', stdin: 'inherit', windowsHide: true });
  if (await child.exited !== 0) process.exit(child.exitCode ?? 1);
}

/**
 * Rust programs run on the glibc they were linked with and on newer ones. The
 * runners' own is 2.35, and servers are older than that: CI links the core in
 * the images of Python's `manylinux_2_28`, with the runner's Rust.
 */
const GLIBC: Record<string, string> = {
  x64: 'quay.io/pypa/manylinux_2_28_x86_64@sha256:70ef1f19865cfe172f19bc340a8937d119f29a00822803ae3f1880a6e5ae4de7',
  arm64: 'quay.io/pypa/manylinux_2_28_aarch64@sha256:1f465d74b21124b939ef162897c89b92d97d287e3e82480618edd5a9ae5126a6',
};

/** A clean Windows has no Visual C++ runtime, so the program has it inside. */
export const INSIDE = { CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS: '-C target-feature=+crt-static' };

/**
 * What `build` made for one target of the same sources before, from the folder
 * that CI keeps from run to run (.github/actions/kept-core), or what it makes
 * now, which goes there.
 */
export async function keptOr(folder: string | undefined, target: string, build: () => Promise<string>): Promise<string> {
  if (!folder) return build();
  const kept = join(folder, target);
  if (existsSync(kept)) return kept;
  const made = await build();
  mkdirSync(folder, { recursive: true });
  copyFileSync(made, kept);
  return made;
}

const core = (triple: string | null, more: Record<string, string> = {}, image?: string) =>
  keptOr(process.env.BOITE_CORE_KEPT && resolve(root, process.env.BOITE_CORE_KEPT), triple ?? 'here', () => cargo(triple, more, image));

/** Builds `crates/cli` for one target, or for this machine, and says where it is. */
async function cargo(triple: string | null, more: Record<string, string>, image?: string): Promise<string> {
  // `quick` for a package that nobody installs. What is published is `release`.
  const profile = process.env.BOITE_CORE_PROFILE || 'release';
  // What a published shell is built with is for a program that waits for a person, not for this one.
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith('CARGO_PROFILE_RELEASE_')));
  // The image has a C library of its own, so what is built in it is kept apart.
  const target = resolve(root, process.env.CARGO_TARGET_DIR ?? 'target', image ? 'manylinux' : '');
  const own = { ...INSIDE, ...more, BOITE_VERSION: process.env.BOITE_VERSION ?? manifest.version, BOITE_RELEASE_TELEMETRY: process.env.BOITE_RELEASE_TELEMETRY ?? '' };
  const command = ['cargo', 'build', '--profile', profile, '--locked', '--package', 'boite-cli', '--target-dir', target, ...(triple ? ['--target', triple] : [])];
  if (image) {
    const home = homedir();
    const mounts = [root, env.CARGO_HOME ?? join(home, '.cargo'), env.RUSTUP_HOME ?? join(home, '.rustup')];
    const user = `${process.getuid!()}:${process.getgid!()}`;
    await run(['docker', 'run', '--rm', '--user', user, '--workdir', root, ...mounts.flatMap((folder) => ['--volume', `${folder}:${folder}`]),
      ...Object.entries({ ...own, HOME: home, CARGO_HOME: mounts[1]!, RUSTUP_HOME: mounts[2]!, CARGO_BUILD_JOBS: env.CARGO_BUILD_JOBS ?? '4' }).flatMap(([name, value]) => ['--env', `${name}=${value}`]),
      image, join(mounts[1]!, 'bin', 'cargo'), ...command.slice(1)]);
  } else await run(command, { ...env, ...own });
  return join(target, triple ?? '', profile, `boite${process.platform === 'win32' ? '.exe' : ''}`);
}

/**
 * The library of Visual C++ that a Windows program asks for, if any: a clean
 * Windows has none, and the program ends there before its first line. The names
 * of the libraries are plain text in it.
 */
export function visualCpp(program: Uint8Array): string | null {
  return /(?:vcruntime|msvcp)\d+(?:_\d+)?\.dll/i.exec(Buffer.from(program).toString('latin1'))?.[0] ?? null;
}

async function rustCore(): Promise<void> {
  const { triple, suffix, cross, arch } = shellTarget();
  const image = process.platform === 'linux' && process.env.GITHUB_ACTIONS === 'true' ? GLIBC[arch] : undefined;
  const program = await core(cross ? triple : null, {}, image);
  const missing = process.platform === 'win32' ? visualCpp(readFileSync(program)) : null;
  if (missing) throw new Error(`${program} needs ${missing}, which a clean Windows does not have: RUSTFLAGS must not be set, it takes the place of the flag that puts it inside`);
  const dist = join(root, 'packages', 'core', 'dist');
  mkdirSync(dist, { recursive: true });
  copyFileSync(program, join(dist, `boite-core${suffix}`));
  // The interface is built after the core and shows them, and the Android bundle has the same interface.
  writeFileSync(join(root, 'packages', 'ui', 'public', 'crate-licenses.txt'), crateLicenses([triple, ANDROID]));
}

/** The core of a phone, which the NDK of the machine links: `ANDROID_NDK_LATEST_HOME` on GitHub's runners. */
export async function androidCore(): Promise<string> {
  const ndk = process.env.ANDROID_NDK_LATEST_HOME ?? process.env.ANDROID_NDK_HOME;
  if (!ndk) throw new Error('ANDROID_NDK_HOME must name an Android NDK to build the core of Boite Server on Android');
  const bin = join(ndk, 'toolchains', 'llvm', 'prebuilt', 'linux-x86_64', 'bin');
  // minSdk of apps/android-server.
  const clang = join(bin, `${ANDROID}24-clang`);
  await run(['rustup', 'target', 'add', ANDROID]);
  return core(ANDROID, { CC_aarch64_linux_android: clang, AR_aarch64_linux_android: join(bin, 'llvm-ar'), CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER: clang });
}

if (import.meta.main) {
  if (RUST_CORE) await rustCore();
  else await run([process.execPath, 'run', process.platform === 'win32' ? 'build:core' : 'build:core:exe']);
}
