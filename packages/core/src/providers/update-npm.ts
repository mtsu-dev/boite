import { existsSync, readFileSync, realpathSync } from 'node:fs';
import { basename, dirname, isAbsolute, join, relative } from 'node:path';
import type { OsProfile } from '@boite/contracts';
import { alongLinks } from './node-managers.ts';
import { binNames, npmCommandIn, npmInstallOf, npmParked, npmReplacedPaths, restoreNpmParked, type NpmCommand, type NpmInstall } from './npm.ts';
import { recheckVersions } from './versions.ts';
import { forgetWhich } from './which.ts';
import { filePaths, programBehindWrappers, resolveCommand, type ResolvedCommand } from './resolve.ts';

/** `npm install -g` of an agent's package at the version the registry named, run in place of the agent's own updater. */
export interface NpmUpdate {
  args: string[];
  /** npm's CLI under Node; `shown` stays the agent's program, whose install the updater environment points npm at. */
  command: ResolvedCommand;
  label: string;
  /** The install it replaces. */
  install: NpmInstall;
  /** The release it installs. */
  version: string;
}

/** The version npm's registry tags latest for that package. */
export async function npmLatest(name: string, timeoutMs: number): Promise<string> {
  const response = await fetch(`https://registry.npmjs.org/${name.replaceAll('/', '%2F')}/latest`, {
    signal: AbortSignal.timeout(timeoutMs),
    headers: { accept: 'application/json' },
  });
  if (!response.ok) throw new Error(`the npm registry answered ${response.status} for ${name}`);
  const body = (await response.json()) as { version?: unknown };
  if (typeof body.version !== 'string') throw new Error(`the npm registry named no version for ${name}`);
  return body.version;
}

/**
 * The npm command that installs the release the registry named, when the
 * copy that runs is a global npm install of the very package the descriptor
 * reads that release from. Boite already knows the version, so it does not
 * ask the agent's updater to find it again: `claude update` gives its own
 * `npm view` five seconds, and a cold npm on a slow laptop takes longer, so
 * every first update failed there (2026-10-15). Null leaves the update to
 * the agent's own updater.
 */
export function npmUpdate(program: string, pkg: string | undefined, latest: string | null, cli: NpmCommand | null): NpmUpdate | null {
  if (pkg === undefined || latest === null) return null;
  const named = npmInstallOf(program);
  if (named === null || named.name !== pkg) return null;
  // The prefix by its real path for the whole update: one named through a link of its own (npm's configured `~/active`)
  // may lead to another prefix once npm runs, and the checks and the put-back stay with the prefix npm was given.
  const prefix = realpathOr(named.prefix);
  const install = { ...named, prefix, packageDir: join(prefix, relative(named.prefix, named.packageDir)) };
  // The npm of the Node the copy lives in (an nvm or fnm version) installs it as its own does, with that Node.
  const npm = ownNpm(install) ?? cli;
  if (npm === null) return null;
  const spec = `${pkg}@${latest}`;
  // The agent's program names the install, so the updater environment points npm at its prefix.
  // npm 12 skips install scripts unless allowed, and Claude's copies its native binary over a stub;
  // an older npm warns about the flag and goes on.
  return { args: ['install', '-g', `--allow-scripts=${pkg}`, spec], command: { executable: npm.executable, prefix: [npm.script], shown: program, updateEnv: {} }, label: `npm install -g ${spec}`, install, version: latest };
}

/** The npm a Node install ships beside the package, run by that install's `node`; null when the prefix holds no Node of its own, and on Windows. */
function ownNpm(install: NpmInstall): NpmCommand | null {
  // Windows keeps the npm found on PATH: its managers put their Node there themselves.
  if (process.platform === 'win32') return null;
  const executable = join(install.prefix, 'bin', 'node');
  const script = join(install.prefix, 'lib', 'node_modules', 'npm', 'bin', 'npm-cli.js');
  return existsSync(executable) && existsSync(script) ? { executable, script } : null;
}

/**
 * Runs npm's install (`run`), and puts back what it parked when it did not
 * finish. npm moves the package and its command links aside before it unpacks
 * the new release, and moves them back itself on an error; the update's time
 * limit ends in a kill, which lands in the middle of an unpacking. OpenCode 2
 * ships four Linux binaries of 200 MB each: on 2026-11-13 the limit cut its
 * install while the fourth was being written, which left the old copy parked,
 * a stub that only says its postinstall did not run, and no command on PATH.
 * A failed update must leave the copy that ran before. `exited` resolves once
 * npm's processes are gone, a child of its group deaf to SIGTERM included,
 * and rejects while one still runs.
 */
export async function runNpmUpdate(npm: NpmUpdate, run: () => Promise<string>, exited: () => Promise<void>): Promise<string> {
  const paths = npmReplacedPaths(npm.install);
  const before = npmParked(paths);
  try {
    return await run();
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    try {
      // The kill goes on to SIGKILL: nothing may write there any more when the old copy moves back.
      await exited();
    } catch {
      throw new Error(`${message}; npm is still running, so what it moved aside under ${npm.install.prefix} was left as it is`);
    }
    let restored: string[];
    try {
      restored = restoreNpmParked(paths, before);
    } catch (cause) {
      throw new Error(`${message}; putting back the copy npm moved aside failed: ${cause instanceof Error ? cause.message : String(cause)}`);
    }
    if (restored.length === 0) throw error;
    throw new Error(`${message}; npm stopped halfway, and the copy that ran before was put back`);
  }
}

/** What {@link installKeepingStart} asks of the updater. */
export interface PutBack {
  /** Resolves once the agent prints its version (`command` when given, else what PATH resolves), and throws when it does not start or `holds` answers false as it starts. */
  starts: (command?: ResolvedCommand, profile?: OsProfile, holds?: () => boolean) => Promise<string>;
  install: (npm: NpmUpdate) => Promise<string>;
  /** The new release is known broken: skip it, so neither automatic updates nor Update all install it again. */
  broken: () => unknown;
  /** Called after a confirmed break, put back or not. */
  settled: () => Promise<void>;
  /** The agent's profile when the update was asked: which of its files led into the package before npm. */
  profile: OsProfile;
  /** Its profile as published now (a reload may have named its copy otherwise), resolved after the install to find the program it runs. */
  now: () => OsProfile;
  /** Runs `read` with no provider reload under way: a reload applies its PATH before its reads settle, and puts the old one back when it fails. */
  betweenReloads: <T>(read: () => T) => Promise<Awaited<T>>;
  /** Why the agent may no longer run (turned off or removed while npm ran), read between reloads; null while it is on. */
  gone: () => string | null;
}

/** Reads of the version after an install before the release counts as broken: the first start of a fresh program can be slow. */
const START_TRIES = 2;

/**
 * Runs npm's install and returns what it printed, or puts back the release
 * that ran before when the new one no longer starts, and throws why. The
 * version to put back is read from the installed package's manifest, and
 * `fallback`, the last reading, only when it has none. npm exits with zero
 * when an optional package is missing from the registry, and an agent that
 * ships its program in one package per platform is then left with nothing to
 * run: Codex 0.169.1 was published on 2026-11-17 without its Windows x64
 * package. The program the agent resolves to must sit in the package npm
 * installed: another copy that answers on PATH is not the one updated.
 */
export async function installKeepingStart(npm: NpmUpdate, fallback: string | null, name: string, io: PutBack): Promise<string> {
  const previous = npmManifestVersion(npm.install) ?? fallback;
  // The profile's `file` paths that lead into the package before npm runs, each with the file it reaches there: only
  // these name that file of the package once a link of the user's leads to another prefix.
  const reached = new Map(io.profile.executable.flatMap((candidate) => candidate.kind === 'file' ? candidatePaths(npm.install, candidate.value, io.profile) : [])
    .filter((each) => existsSync(each) && installedHere(npm.install, each))
    .flatMap((each) => { const at = placeInPackage(npm.install, each); return at === null ? [] : [[each, at] as const]; }));
  const said = await io.install(npm);
  // The version the program printed at its last successful start.
  let answered = '';
  // What PATH resolves, and it again when it is the copy npm installed, read together with no reload under way: by the
  // setup published now, then by the one the update was asked under (a reload may name that copy otherwise, or another).
  // Each read keeps its profile, whose version arguments ask that copy.
  const answering = (): { now: ResolvedCommand | null; ours: ResolvedCommand | null; profile: OsProfile } => {
    const reads = [io.now(), io.profile].map((profile) => {
      const now = resolveCommand(profile, false, true);
      return { now, ours: now !== null && installedHere(npm.install, programBehindWrappers(now.shown)) ? now : null, profile };
    });
    return reads.find((read) => read.ours !== null) ?? reads[0]!;
  };
  // An agent turned off meanwhile is started by nothing, and nothing is skipped or put back for it: checked with no
  // reload under way, where the switch happens, in the call that starts.
  const on = <T>(start: () => T): Promise<Awaited<T>> => io.betweenReloads(() => {
    const gone = io.gone();
    if (gone !== null) throw new Error(gone);
    return start();
  });
  // That copy started in the same call: a reload between could make the launcher PATH resolves run another copy.
  const probe = (fresh: boolean) => on(() => {
    // The install may have moved or removed what PATH and the version cache knew.
    if (fresh) {
      forgetWhich();
      recheckVersions();
    }
    const read = answering();
    return { ...read, started: read.ours === null ? null : io.starts(read.ours, read.profile) };
  });
  const fails = async (): Promise<string | null> => {
    let reason = '';
    for (let tries = 0; tries < START_TRIES; tries++) {
      let read = await probe(true);
      // A candidate that names a major resolves once a program has answered.
      const error = read.now === null ? await on(() => io.starts()).then(() => null, messageOf) : null;
      if (read.now === null) read = await probe(false);
      // What answers must be the copy npm installed, wherever the release moved it in its package, not another one on
      // PATH; that copy is the one started, so a reload meanwhile cannot credit it with another's answer.
      if (read.started === null) {
        reason = error ?? `the program that answers is not in ${npm.install.packageDir}`;
        continue;
      }
      try {
        answered = await read.started;
        return null;
      } catch (failure) {
        reason = messageOf(failure);
      }
    }
    return reason;
  };
  // The copy npm wrote, started by its own path whatever PATH answers now, and only when its version fits the profile.
  const installedRuns = async (): Promise<boolean> => {
    // By the profile published now, then by the one asked for: the copy written stays the one in npm's prefix.
    for (const entry of [...installedEntries(npm.install, io.now(), reached), ...installedEntries(npm.install, io.profile, reached)]) {
      // Still in npm's package in the step that starts it: a link of the user's repointed during an earlier start runs another copy.
      const version = await on(() => io.starts(entry.command, entry.profile, () => installedHere(npm.install, entry.command.shown)).catch(() => null));
      if (version === null || !entry.fits(version)) continue;
      answered = version;
      return true;
    }
    return false;
  };
  const reason = await fails();
  if (reason === null) return said;
  // Another copy answers while the one npm installed starts by its own path: something else (a reload following a
  // Node manager's new default) moved the agent, and the release is fine: nothing to put back or skip.
  const elsewhere = (await io.betweenReloads(answering)).ours === null;
  if (elsewhere && (await installedRuns())) {
    throw new Error(`\`${npm.label}\` installed into ${npm.install.prefix}, where it starts, but ${name} now runs from another copy: check again`);
  }
  // Turned off during the last start: the release is neither skipped nor put back.
  await on(() => undefined);
  const broken = `\`${npm.label}\` left ${name} unable to start (${reason})`;
  let skipped = `Boite skips ${npm.version} until a newer release`;
  try {
    io.broken();
  } catch (error) {
    skipped = `recording that Boite skips ${npm.version} failed: ${messageOf(error)}`;
  }
  try {
    if (previous === null) throw new UpdateUndone(`${broken}, and Boite did not know the version to put back; ${skipped}`, null);
    const spec = `${npm.install.name}@${previous}`;
    try {
      await io.install({ ...npm, args: [...npm.args.slice(0, -1), spec], label: `npm install -g ${spec}`, version: previous });
    } catch (error) {
      throw new UpdateUndone(`${broken}, and putting back ${previous} failed: ${messageOf(error)}; ${skipped}`, null);
    }
    const still = await fails();
    // The release put back may start while PATH answers with another copy.
    if (still !== null && !(await installedRuns())) throw new UpdateUndone(`${broken}, and ${previous} put back does not start either (${still}); ${skipped}`, null);
    const reports = answered === previous ? '' : `, which reports ${answered}`;
    throw new UpdateUndone(`${broken}; Boite put back ${previous}${reports}; ${skipped}`, answered);
  } finally {
    await io.settled();
  }
}

/**
 * What npm wrote for the agent, as each of the profile's candidates reaches it
 * in the prefix npm installed into, with its arguments, environment and major:
 * a `path` candidate by its `<prefix>/bin` link (one the manifest declares,
 * when it declares any), an `npm` one by the script the package declares, run
 * by that prefix's Node (an install made with `--no-bin-links` has no link), a
 * `file` one under `{npmRoot}` in that prefix or as the profile names it. Each
 * must lead into the installed package. A file of the package no candidate reaches any more is
 * not the agent: a release that dropped its command does not start.
 */
function installedEntries(install: NpmInstall, profile: OsProfile, reached: ReadonlyMap<string, string>): { command: ResolvedCommand; fits: (version: string) => boolean; profile: OsProfile }[] {
  const names = binNames(install.packageDir);
  // The `node_modules` the package sits in: `<prefix>/lib/node_modules`, or `<prefix>\\node_modules` on Windows.
  const root = join(install.packageDir, ...install.name.split('/').map(() => '..'));
  return profile.executable.flatMap((candidate) => {
    const updateEnv = candidate.updateEnv ?? {};
    let command: ResolvedCommand | null = null;
    if (candidate.kind === 'path' && (names.length === 0 || names.includes(candidate.value))) {
      const link = join(install.prefix, 'bin', candidate.value);
      if (existsSync(link)) command = { executable: link, prefix: [], shown: link, updateEnv };
    } else if (candidate.kind === 'npm') {
      const found = npmCommandIn(root, candidate.value);
      if (found !== null) command = { executable: found.executable, prefix: [found.script], shown: found.script, updateEnv };
    } else if (candidate.kind === 'file') {
      const paths = candidatePaths(install, candidate.value, profile);
      // A path that led into this package before npm and reaches its package through another prefix now (a link of the
      // user's repointed) names the file of the package npm wrote here it reached then.
      const path = paths.find((each) => existsSync(each) && installedHere(install, each))
        ?? paths.map((each) => samePackageFile(install, each, reached.get(each))).find((each): each is string => each !== null && existsSync(each));
      if (path !== undefined) command = { executable: path, prefix: [], shown: path, updateEnv };
    }
    if (command === null || !installedHere(install, command.shown)) return [];
    return [{ command, fits: (version: string) => candidate.major === undefined || candidate.major === Number.parseInt(version, 10), profile }];
  });
}

/** A `file` candidate's paths: under `{npmRoot}` in the install's prefix, any other as the profile names it. */
function candidatePaths(install: NpmInstall, value: string, profile: OsProfile): string[] {
  // The `node_modules` the package sits in: `<prefix>/lib/node_modules`, or `<prefix>\\node_modules` on Windows.
  const root = join(install.packageDir, ...install.name.split('/').map(() => '..'));
  return value.startsWith('{npmRoot}/') ? [join(root, ...value.slice('{npmRoot}/'.length).split('/'))] : filePaths(value, profile);
}

/**
 * The file of `install`'s package that `path` first reaches, relative to the
 * package as named there: the entry npm writes again (`bin/cli.js`), not what
 * it links to inside the package (`lib/old.js`, or `dist/v1/cli.js` through a
 * linked `bin`), which a release may drop. Read one name at a time, each link
 * on the way replaced by what it names, so a link to a folder inside the
 * package (`~/cli-bin` to its `bin`) enters it as named too.
 */
function placeInPackage(install: NpmInstall, path: string): string | null {
  const root = realpathOr(install.packageDir);
  return alongLinks(path, (at, rest) => (rest.length > 0 && !rest.includes('..') && realpathOr(at) === root ? join(...rest) : null));
}

/** The file `inside` of `install`'s package when `path` now reaches a package of the same name elsewhere, else null. */
function samePackageFile(install: NpmInstall, path: string, inside: string | undefined): string | null {
  if (inside === undefined || !existsSync(path)) return null;
  return (npmInstallOf(path) ?? npmInstallOf(realpathOr(path)))?.name === install.name ? join(install.packageDir, inside) : null;
}

/** An npm update that did not hold: `current` is the version put back, null when none starts. */
export class UpdateUndone extends Error {
  constructor(message: string, readonly current: string | null) {
    super(message);
  }
}

/** The version in the installed package's own manifest, read without starting it. */
function npmManifestVersion(install: NpmInstall): string | null {
  try {
    const parsed = JSON.parse(readFileSync(join(install.packageDir, 'package.json'), 'utf8')) as { version?: unknown };
    return typeof parsed.version === 'string' ? parsed.version : null;
  } catch {
    return null;
  }
}

function realpathOr(path: string): string {
  try {
    return realpathSync.native(path);
  } catch {
    return path;
  }
}

/**
 * True when `program`, as PATH reaches it, is the install's copy: in its
 * package, and of its prefix when the link npm wrote names one, since another
 * prefix whose `lib/node_modules` is a link to this one's runs the same files
 * with its own Node.
 */
function installedHere(install: NpmInstall, program: string): boolean {
  const prefix = npmInstallOf(program)?.prefix;
  return installedBy(install, realpathOr(program)) && (prefix === undefined || realpathOr(prefix) === realpathOr(install.prefix));
}

/** True when the program sits in the install's package, or is npm's Windows shim in its prefix for one of the package's commands. */
function installedBy(install: NpmInstall, program: string): boolean {
  // The package by its path under the prefix and by its real one: a `node_modules` that is a link to another disk.
  for (const dir of new Set([install.packageDir, realpathOr(install.packageDir)])) {
    const inner = relative(dir, program);
    if (inner !== '' && !inner.startsWith('..') && !isAbsolute(inner)) return true;
  }
  if (process.platform !== 'win32' || relative(install.prefix, dirname(program)) !== '') return false;
  const name = basename(program).toLowerCase();
  return binNames(install.packageDir).some((bin) => ['.cmd', '.ps1'].some((ext) => name === `${bin}${ext}`.toLowerCase()));
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
