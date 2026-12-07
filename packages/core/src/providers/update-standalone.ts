// A copy of an agent no installer owns, updated by putting its npm platform package's program in its place.
import { chmodSync, closeSync, copyFileSync, existsSync, mkdirSync, openSync, readSync, renameSync, rmSync, statSync, writeSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import type { OsProfile, ProviderInstall } from '@boite/contracts';
import { currentOs } from '../paths.ts';
import { compareVersions } from './install-latest.ts';
import { extractRelease, reachesThroughLink } from './install-unpack.ts';
import { freeBytesAt } from './install.ts';
import { nodeManagerOf } from './node-managers.ts';
import { npmInstallOf } from './npm.ts';
import { NPM_ROOT } from './resolve.ts';
import { UpdateUndone } from './update-npm.ts';
import { programIdentity } from './update-program.ts';

/**
 * Folders package managers keep what they install in, as one path segment:
 * a copy under one belongs to that manager, whose updater the agent's own may
 * drive. npm, pnpm, Yarn, Bun, Volta and mise all keep JavaScript packages in a
 * `node_modules`; Volta, mise and asdf keep the rest under their own folder.
 */
const MANAGER_SEGMENTS: Record<string, string> = {
  node_modules: 'a JavaScript package manager',
  cellar: 'Homebrew',
  caskroom: 'Homebrew',
  winget: 'winget',
  scoop: 'Scoop',
  chocolatey: 'Chocolatey',
  '.volta': 'Volta',
  '.asdf': 'asdf',
};

/**
 * The one binary a Node version manager links under every command name it
 * shims (`node`, `npm`, each global package's): a copy that resolves to it is
 * the manager, and replacing it would turn every one of those names into the agent.
 */
const SHIM_PROGRAMS: Record<string, string> = {
  'volta-shim': 'Volta',
  volta: 'Volta',
  mise: 'mise',
  asdf: 'asdf',
};

/** Room left after the archive and the program, so a replacement never fills the disk. */
const FREE_SPACE_MARGIN = 256 * 1024 * 1024;
/** No platform tarball comes near this: a registry answer past it is refused rather than written. */
const TARBALL_MAX_BYTES = 1024 * 1024 * 1024;
/** Reads of the new program's version before it counts as broken: Windows scans a fresh 270 MB program at its first start. */
const START_TRIES = 2;
/** Where a copy no installer owns gets its release from, the registry `npmLatest` reads its version in. */
export const NPM_REGISTRY = 'https://registry.npmjs.org';
/** How long the swap waits for a sign-in or a model check that still runs the program. */
export const STANDALONE_WAIT_MS = 2 * 60 * 1000;
/** A registry download silent this long has stalled. */
export const STANDALONE_IDLE_MS = 30_000;

function fold(path: string): string {
  return currentOs() === 'linux' ? path : path.toLowerCase();
}

/**
 * What installed this copy of the program, or null when nothing did: a binary
 * copied into a folder of the user's own. Read from where the copy sits: a
 * global npm install, a package manager's folder, the Nix store or a snap, or
 * the folder of one of the profile's own `file` candidates (the agent's own
 * installer, or Boite's managed release). `program` is the copy as PATH reaches
 * it, links kept: npm's link names its prefix, and the rest reads its real path.
 */
export function standaloneOwner(program: string, profile: OsProfile): string | null {
  if (npmInstallOf(program) !== null) return 'npm';
  const real = programIdentity(program);
  const shim = SHIM_PROGRAMS[basename(real).toLowerCase().replace(/\.exe$/, '')];
  if (shim !== undefined) return shim;
  // A Node manager's folders as this home sets them (`MISE_DATA_DIR`, `VOLTA_HOME`), whatever their names.
  const managed = nodeManagerOf(real);
  if (managed !== null) return managed;
  // Any case: Homebrew's own is `Cellar`, Chocolatey's `chocolatey`.
  for (const segment of real.split(/[\\/]/).slice(0, -1)) {
    const manager = MANAGER_SEGMENTS[segment.toLowerCase()];
    if (manager !== undefined) return manager;
  }
  // mise's data folder has no dot, and `mise` is a common word: only its own layout counts.
  if (/[\\/]mise[\\/](installs|shims)[\\/]/i.test(real)) return 'mise';
  if (real.startsWith('/nix/store/')) return 'Nix';
  if (real.startsWith('/snap/')) return 'snap';
  const folder = fold(dirname(real));
  for (const candidate of profile.executable) {
    if (candidate.kind !== 'file' || candidate.value.startsWith(NPM_ROOT)) continue;
    const dir = dirname(candidate.value);
    if (fold(dir) === folder || fold(programIdentity(dir)) === folder) return 'its own installer';
  }
  return null;
}

/** How this system's programs start, so a script or a shim is never taken for the binary the package holds. */
const BINARY_MAGIC: Record<'windows' | 'linux' | 'macos', number[][]> = {
  windows: [[0x4d, 0x5a]],
  linux: [[0x7f, 0x45, 0x4c, 0x46]],
  macos: [[0xcf, 0xfa, 0xed, 0xfe], [0xce, 0xfa, 0xed, 0xfe], [0xca, 0xfe, 0xba, 0xbe]],
};

/** True when `program` is a native executable of this system, not a script or a shim a binary would replace badly. */
export function isNativeBinary(program: string): boolean {
  const head = new Uint8Array(4);
  let handle: number | null = null;
  try {
    handle = openSync(program, 'r');
    readSync(handle, head, 0, 4, 0);
  } catch {
    return false;
  } finally {
    if (handle !== null) closeSync(handle);
  }
  return BINARY_MAGIC[currentOs()].some((magic) => magic.every((byte, index) => head[index] === byte));
}

/** What replaces a standalone copy: the platform package, its member that is the program, and the package naming the release. */
export interface StandaloneRelease {
  pkg: string;
  member: string;
  latestNpm: string;
}

/**
 * The npm package and member that replace this copy, when its profile names
 * them and no installer owns the copy: a native binary copied into a folder of
 * the user's own, such as `~/.local/bin`, where the agent's own updater fails,
 * unable to tell how it was installed. Null on any other copy, and on a
 * processor the package is not built for: the agent's updater runs.
 */
export function standaloneRelease(program: string, profile: OsProfile): StandaloneRelease | null {
  const spec = profile.update;
  if (spec?.standalone === undefined || spec.latestNpm === undefined) return null;
  if (process.arch !== 'x64' && process.arch !== 'arm64') return null;
  if (standaloneOwner(program, profile) !== null || !isNativeBinary(program)) return null;
  return { pkg: spec.standalone.npm.replaceAll('{arch}', process.arch), member: spec.standalone.path, latestNpm: spec.latestNpm };
}

/** The registry knows no such package or version. */
class NoSuchRelease extends Error {}

/** One release of an npm package: where its tarball is and what it hashes to. */
export interface NpmRelease {
  tarball: string;
  /** The base64 SHA-512 the registry publishes as the tarball's `integrity`, the digest npm itself checks. */
  sha512: string;
  /** What the package holds once unpacked, null when the registry does not say. */
  unpackedBytes: number | null;
}

/** The registry's record of `name@version`, refused unless its tarball comes from that registry with a SHA-512 integrity. */
export async function npmRelease(registry: string, name: string, version: string, signal: AbortSignal, timeoutMs: number): Promise<NpmRelease> {
  const base = registry.replace(/\/+$/, '');
  const response = await fetch(`${base}/${name.replaceAll('/', '%2F')}/${encodeURIComponent(version)}`, { signal: AbortSignal.any([signal, AbortSignal.timeout(timeoutMs)]), headers: { accept: 'application/json' } });
  if (response.status === 404) throw new NoSuchRelease(`the npm registry has no ${name}@${version}`);
  if (!response.ok) throw new Error(`the npm registry answered ${response.status} for ${name}@${version}`);
  const body = (await response.json()) as { name?: unknown; version?: unknown; dist?: { tarball?: unknown; integrity?: unknown; unpackedSize?: unknown } };
  if (body.name !== name || body.version !== version) throw new Error(`the npm registry answered another package than ${name}@${version}`);
  const tarball = body.dist?.tarball;
  let origin: string | null = null;
  try {
    origin = typeof tarball === 'string' ? new URL(tarball).origin : null;
  } catch { /* refused below */ }
  if (typeof tarball !== 'string' || origin !== new URL(base).origin) {
    throw new Error(`the npm registry named ${String(tarball)} as the tarball of ${name}@${version}, outside ${new URL(base).origin}`);
  }
  const integrity = typeof body.dist?.integrity === 'string' ? body.dist.integrity : '';
  const sha512 = /(?:^|\s)sha512-([A-Za-z0-9+/]+={0,2})(?:\s|$)/.exec(integrity)?.[1];
  if (sha512 === undefined) throw new Error(`the npm registry gave no SHA-512 integrity for ${name}@${version}`);
  const unpacked = body.dist?.unpackedSize;
  return { tarball, sha512, unpackedBytes: typeof unpacked === 'number' && Number.isSafeInteger(unpacked) && unpacked > 0 ? unpacked : null };
}

/** The tarball into `part`, refused unless it hashes to the registry's SHA-512. A connection silent for `idleMs` ends it. */
export async function downloadTarball(release: NpmRelease, part: string, signal: AbortSignal, idleMs: number): Promise<void> {
  mkdirSync(dirname(part), { recursive: true });
  const idle = new AbortController();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const arm = (): void => {
    clearTimeout(timer);
    timer = setTimeout(() => idle.abort(), idleMs);
  };
  const hasher = new Bun.CryptoHasher('sha512');
  let handle: number | null = null;
  let received = 0;
  arm();
  try {
    const response = await fetch(release.tarball, { signal: AbortSignal.any([signal, idle.signal]), headers: { 'accept-encoding': 'identity' } });
    if (!response.ok || response.body === null) throw new Error(`${release.tarball} answered ${response.status}`);
    handle = openSync(part, 'w');
    for await (const chunk of response.body) {
      arm();
      received += chunk.byteLength;
      if (received > TARBALL_MAX_BYTES) throw new Error(`${release.tarball} is larger than ${TARBALL_MAX_BYTES} bytes`);
      hasher.update(chunk);
      writeSync(handle, chunk);
    }
  } catch (error) {
    if (idle.signal.aborted && !signal.aborted) throw new Error(`${release.tarball} sent nothing for ${Math.round(idleMs / 1000)} s`);
    throw error;
  } finally {
    clearTimeout(timer);
    if (handle !== null) closeSync(handle);
  }
  const digest = hasher.digest('base64');
  if (digest !== release.sha512) throw new Error(`${release.tarball} hashes to sha512-${digest}, the npm registry named sha512-${release.sha512}`);
}

/** What {@link replaceStandalone} asks of the update around it. */
export interface StandaloneRun {
  /** The agent's name, for messages. */
  name: string;
  /** The copy to replace, its links followed. */
  program: string;
  /** The release to put in its place. */
  version: string;
  /** The npm package holding that release's program for this machine, and the member that is the program. */
  pkg: string;
  member: string;
  registry: string;
  /** A folder of Boite's own, emptied before and after, where the tarball lands and unpacks. */
  stageDir: string;
  dataDir: string;
  signal: AbortSignal;
  idleMs: number;
  /** The version the program prints as Boite resolves it now; throws when it does not start. */
  starts: () => Promise<string>;
  /** True once no process Boite started from the program is left, false when some still run after `timeoutMs`. */
  unleased: (timeoutMs: number) => Promise<boolean>;
  /** The processes Boite started from the program that run now. */
  leases: () => number;
  /** How long the swap waits for them in all. */
  leaseWaitMs: number;
  /** Who the core runs as, for a folder it cannot write. */
  user: string;
  /** The new release does not start here: it is skipped until a newer one. */
  broken: () => unknown;
  /** After a release that did not start, whether or not the old one came back. */
  settled: () => Promise<void>;
  log: (level: 'info' | 'warn', message: string) => void;
}

/** The names a replacement leaves beside the program while it runs. */
function besides(program: string): { staged: string; previous: string; failed: string } {
  return { staged: `${program}.boite-new`, previous: `${program}.boite-previous`, failed: `${program}.boite-failed` };
}

/** Removes a file, saying in the log when Windows still holds it. */
function drop(path: string, log: StandaloneRun['log']): void {
  try {
    // A scanner reading the file it just saw land holds it for a moment.
    rmSync(path, { force: true, maxRetries: 5, retryDelay: 100 });
  } catch (error) {
    log('warn', `${path} could not be removed yet (${error instanceof Error ? error.message : String(error)}); the next update tries again`);
  }
}

/**
 * Puts the program of `version`, taken from its npm platform tarball, in place
 * of a copy no installer owns, and returns what to report. The tarball must
 * hash to the SHA-512 the registry publishes, as npm requires. The new program
 * is written beside the old one, the two are swapped by renames once no
 * process Boite started from the program is left, and the old one comes back
 * when the new one does not answer its version. Nothing is written outside the
 * program's folder and `stageDir`. A copy already on `version` or later is
 * left as it is.
 */
export async function replaceStandalone(run: StandaloneRun): Promise<string> {
  const { name, program, version, log } = run;
  const before = await run.starts();
  if (compareVersions(before, version) >= 0) return `${name} already reports ${before}`;
  const paths = besides(program);
  for (const path of [paths.staged, paths.failed, paths.previous]) drop(path, log);
  // Before anything is downloaded: a folder this user cannot write fails now, with what to do instead.
  try {
    closeSync(openSync(paths.staged, 'w'));
    rmSync(paths.staged);
  } catch (error) {
    const code = (error as NodeJS.ErrnoException).code ?? 'an error';
    throw new Error(
      `${name} runs from ${program}, a copy no installer owns, and ${run.user} cannot write ${dirname(program)} (${code}), so Boite cannot put ${version} in its place. ` +
        `Let ${run.user} write that folder, or replace the program by hand with ${run.member} from the npm package ${run.pkg}@${version}.`,
    );
  }
  let release: NpmRelease;
  try {
    release = await npmRelease(run.registry, run.pkg, version, run.signal, run.idleMs);
  } catch (error) {
    if (!(error instanceof NoSuchRelease)) throw error;
    throw new Error(
      `${name} runs from ${program}, a copy no installer owns, and the npm registry has no ${run.pkg}@${version} to put in its place: ` +
        `no ${version} program is published for this system. Install ${name} with its own installer, which Boite then updates through it.`,
    );
  }
  const room = release.unpackedBytes === null ? null : release.unpackedBytes + FREE_SPACE_MARGIN;
  if (room !== null) {
    for (const [dir, needed] of [[run.dataDir, room + release.unpackedBytes!], [dirname(program), room]] as const) {
      const free = freeBytesAt(dir);
      if (free !== null && free < needed) throw new Error(`not enough free space to update ${name}: ${Math.round(needed / 1048576)} MB needed in ${dir}, ${Math.round(free / 1048576)} MB free`);
    }
  }
  if (reachesThroughLink(run.dataDir, run.stageDir)) throw new Error(`${run.stageDir} is reached through a link`);
  rmSync(run.stageDir, { recursive: true, force: true });
  try {
    const part = join(run.stageDir, 'package.tgz');
    await downloadTarball(release, part, run.signal, run.idleMs);
    const unpacked = join(run.stageDir, 'package');
    const install: ProviderInstall = { version, url: release.tarball, sha256: '', archiveBytes: 0, format: 'tgz', files: [{ path: run.member, bytes: 0 }] };
    await extractRelease(install, run.signal, part, unpacked, run.dataDir);
    const fresh = join(unpacked, ...run.member.split('/'));
    if (!existsSync(fresh) || statSync(fresh).size === 0) throw new Error(`${run.pkg}@${version} holds no ${run.member}`);
    copyFileSync(fresh, paths.staged);
    if (currentOs() !== 'windows') chmodSync(paths.staged, statSync(program).mode & 0o7777);
  } catch (error) {
    drop(paths.staged, log);
    throw error;
  } finally {
    rmSync(run.stageDir, { recursive: true, force: true });
  }
  // The agent's sessions were released as the update started; a sign-in or a model check may still run it.
  const deadline = Date.now() + run.leaseWaitMs;
  while (run.leases() > 0) {
    if (await run.unleased(Math.max(0, deadline - Date.now()))) continue;
    drop(paths.staged, log);
    const left = run.leases();
    throw new Error(
      `${name} still runs ${left} process${left === 1 ? '' : 'es'} Boite started from ${program}, such as a sign-in or a model check, so it was not replaced. ` +
        'Update again once they end.',
    );
  }
  // Counted none just now, and nothing awaits until the second rename: no turn, check or sign-in can start the program meanwhile.
  try {
    renameSync(program, paths.previous);
  } catch (error) {
    drop(paths.staged, log);
    throw new Error(`${program} could not be moved aside (${error instanceof Error ? error.message : String(error)}), so it was not replaced`);
  }
  try {
    renameSync(paths.staged, program);
  } catch (error) {
    renameSync(paths.previous, program);
    drop(paths.staged, log);
    throw new Error(`${version} could not take the place of ${program} (${error instanceof Error ? error.message : String(error)}); the copy that ran before stays`);
  }
  let reason = '';
  for (let tries = 0; tries < START_TRIES; tries++) {
    try {
      const now = await run.starts();
      drop(paths.previous, log);
      log('info', `${name}: ${program} replaced by ${run.pkg}@${version}, which reports ${now}`);
      return `${program} replaced by ${run.pkg}@${version}`;
    } catch (error) {
      reason = error instanceof Error ? error.message : String(error);
    }
  }
  return putBack(run, before, reason, paths);
}

/** The new program did not start: the one that ran before goes back in its place, and the release is skipped. */
async function putBack(run: StandaloneRun, before: string, reason: string, paths: ReturnType<typeof besides>): Promise<never> {
  const broken = `${run.pkg}@${run.version} put in place of ${run.program} did not start (${reason})`;
  let skipped = `Boite skips ${run.version} until a newer release`;
  try {
    run.broken();
  } catch (error) {
    skipped = `recording that Boite skips ${run.version} failed: ${error instanceof Error ? error.message : String(error)}`;
  }
  try {
    try {
      renameSync(run.program, paths.failed);
      renameSync(paths.previous, run.program);
    } catch (error) {
      throw new UpdateUndone(`${broken}, and putting back ${before} failed: ${error instanceof Error ? error.message : String(error)}; ${skipped}`, null);
    }
    drop(paths.failed, run.log);
    let answered: string;
    try {
      answered = await run.starts();
    } catch (error) {
      throw new UpdateUndone(`${broken}, and ${before} put back does not start either (${error instanceof Error ? error.message : String(error)}); ${skipped}`, null);
    }
    throw new UpdateUndone(`${broken}; Boite put back ${before}${answered === before ? '' : `, which reports ${answered}`}; ${skipped}`, answered);
  } finally {
    await run.settled();
  }
}
