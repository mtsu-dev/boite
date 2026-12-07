import { accessSync, closeSync, constants, existsSync, openSync, readSync, realpathSync, statSync } from 'node:fs';
import { basename, delimiter, dirname, isAbsolute, normalize, resolve, sep } from 'node:path';
import type { ExecutableCandidate, Os, OsProfile, ProviderDescriptor } from '@boite/contracts';
import { currentOs } from '../paths.ts';
import { codexBehindLauncher } from './codex-launcher.ts';
import { substituteHome } from './expand.ts';
import { nodeManagerShim, staleNodeShim } from './node-managers.ts';
import { globalRoots, npmInstallOf, resolveNpm } from './npm.ts';
import { BOITEOS_AGENT_SHIM } from './opencode.ts';
import { prefixPackageOf } from './termux.ts';
import { majorAt, pendingVersion } from './versions.ts';
import { which, whichAny } from './which.ts';

/**
 * `BOITE_HOST_AGENTS=0` keeps a core away from the agents installed on the
 * machine it runs on: the shipped descriptors still load, but none of them
 * resolves a program, so no version check, quota read or model probe starts
 * one. The e2e suite sets it, because a core it drives must never run the
 * developer's own CLIs.
 */
export function hostAgentsEnabled(): boolean {
  return process.env['BOITE_HOST_AGENTS'] !== '0';
}

/**
 * The shipped candidate lists `BOITE_HOST_AGENTS=0` resolves to nothing. A test
 * that swaps a profile's list for its own fixture program gets that program.
 */
export const HOST_CANDIDATES = new WeakSet<ExecutableCandidate[]>();

/**
 * A global npm `node_modules` directory, expanded when a file candidate is
 * resolved rather than when the descriptor loads: which prefix holds the
 * package (default npm, nvm-windows, fnm, scoop, a custom prefix) is only known
 * from the environment and PATH of the moment.
 */
export const NPM_ROOT = '{npmRoot}';

/**
 * The environment a process of this provider runs under: what it inherited,
 * minus the names the profile unsets, plus the account's own. `unsetEnv` is
 * matched without case, because Windows treats a variable name that way and an
 * alias would otherwise slip through.
 */
export function agentEnv(
  descriptor: ProviderDescriptor,
  accountEnv: Record<string, string>,
  base: Record<string, string | undefined> = process.env,
): Record<string, string | undefined> {
  const unset = new Set((profileFor(descriptor)?.unsetEnv ?? []).map((name) => name.toUpperCase()));
  const env: Record<string, string | undefined> = {};
  for (const [key, value] of Object.entries(base)) {
    if (unset.has(key.toUpperCase())) continue;
    env[key] = value;
  }
  return { ...env, ...accountEnv };
}

/**
 * What a profile launches: the program, the arguments that belong to it before
 * the descriptor's own (the bin script, for an `npm` candidate), and the path a
 * person recognises as the agent, which for a script is the script, not Node.
 */
export interface ResolvedCommand {
  executable: string;
  prefix: string[];
  shown: string;
  /** The candidate's `updateEnv`, empty when it names none. */
  updateEnv: Record<string, string>;
}

/**
 * A Windows launcher script (an npm `.cmd` or `.ps1` shim, a `.bat`). The
 * drivers spawn through node's `child_process.spawn`, which refuses one with
 * EINVAL, so a PATH hit on one is not a way to start the agent.
 */
function isLauncherScript(path: string): boolean {
  return process.platform === 'win32' && /\.(cmd|bat|ps1)$/i.test(path);
}

/**
 * `which`, passing over launcher scripts on Windows to the next PATH
 * directory that holds a real program of that name. `scripts` keeps them, for a
 * profile that names a launcher script itself and maps it to its program.
 */
function whichProgram(name: string, scripts = false): string | null {
  // Named outright: Bun.which alone would keep the PATH the process started with.
  const PATH = process.env['PATH'] ?? '';
  const found = which(name, PATH);
  if (found !== null && reachesNothing(found)) return null;
  if (found === null || scripts || !isLauncherScript(found)) return found;
  for (const dir of PATH.split(delimiter)) {
    if (dir.length === 0) continue;
    const hit = which(name, dir);
    if (hit !== null && !isLauncherScript(hit)) return hit;
  }
  return null;
}

function realpathOr(path: string): string {
  try {
    return realpathSync(path);
  } catch {
    return path;
  }
}

/**
 * `path` as the system reads it, a link followed before a `..` after it
 * (Bun's `realpathSync` drops `link/..` by its text), or `path` as written
 * when part of it is missing: never a shorter path that exists.
 */
export function systemPath(path: string): string {
  try {
    return realpathSync.native(path);
  } catch {
    return path;
  }
}

/**
 * A launcher with no agent behind it: the BoiteOS one before the agent is
 * installed, or one whose next copy on PATH is a manager's shim no selected
 * Node answers for ({@link staleNodeShim}), which it would still run.
 */
function reachesNothing(executable: string): boolean {
  return missingBoiteOsAgent(executable) || staleNodeShim(programBehindWrappers(executable));
}

/** BoiteOS creates these launchers even before the corresponding agents are installed. */
function missingBoiteOsAgent(executable: string): boolean {
  if (process.platform !== 'linux') return false;
  const shim = realpathOr(BOITEOS_AGENT_SHIM);
  if (realpathOr(executable) !== shim) return false;
  const here = realpathOr(dirname(executable));
  const name = basename(executable);
  let foundShimDir = false;
  let before = false;
  for (const dir of (process.env.PATH ?? '').split(delimiter)) {
    const path = realpathOr(dir || '.');
    if (path === here) {
      foundShimDir = true;
      continue;
    }
    const candidate = resolve(path, name);
    if (!runnableFile(candidate) || realpathOr(candidate) === shim) continue;
    if (foundShimDir) return false;
    before = true;
  }
  // As in the shim, a program before its directory counts only when the shim is invoked off PATH.
  return foundShimDir || !before;
}

/** A file that starts with `#!`: a script the kernel hands to its interpreter. */
function startsWithShebang(path: string): boolean {
  let fd: number | null = null;
  try {
    // A regular file only, opened without blocking: a named pipe or a device on PATH must not hang the core.
    if (!statSync(path).isFile()) return false;
    fd = openSync(path, constants.O_RDONLY | constants.O_NONBLOCK);
    const head = Buffer.alloc(2);
    return readSync(fd, head, 0, 2, 0) === 2 && head.toString('latin1') === '#!';
  } catch {
    return false;
  } finally {
    if (fd !== null) closeSync(fd);
  }
}

/**
 * The copy of an agent a wrapper first on PATH runs. A launcher that caps,
 * traces or sandboxes agents is linked under each agent's name at the head of
 * PATH and runs the next program of that name after its own directory, so the
 * program PATH resolves says nothing about where the agent is installed. When
 * `found` is what PATH resolves for its name and is a script that is not an
 * install by itself (a package's own bin script under `node_modules`, a Termux
 * package), this is the next program of that name on PATH whose real path
 * differs from the wrapper's, followed again when that one is a wrapper too.
 * Anything else, and every program on Windows, whose launchers
 * `isLauncherScript` covers, is returned as is. The updater reads that copy's
 * install and still runs `found`, so the wrapper's own caps apply to it.
 * `selected` (the default: a path the core looked up, which its launch, version
 * reads and updater all start) is {@link wrapperChain}'s.
 */
export function programBehindWrappers(found: string, PATH = process.env['PATH'], cwd?: string, selected = true): string {
  return wrapperChain(found, false, PATH, cwd, selected).at(-1) ?? found;
}

/** Where Boite's own probes and updates of an agent start (`core.dataDir`), set by the provider registry. */
let probeDirectory: string | null = null;

/** Sets {@link probeDirectory}: a relative or empty PATH entry of a wrapper chain read for them is read from there. */
export function setProbeDirectory(dir: string | null): void {
  probeDirectory = dir;
}

/**
 * Every copy `programBehindWrappers` passes on its way, the last one included:
 * a wrapper's text is not read, so any of them may be the one it runs, and an
 * update of any of them may change what answers. Empty when `found` is no wrapper.
 * With `every`, the copies after the first program that is no wrapper count too:
 * the wrapper may pick any install of its name further down PATH.
 * With `selected` (the default), `found` is a path the core already picked: a
 * relative entry before it holding another copy where the child starts (the data
 * folder of an update or a version read) does not end the chain; false for a
 * bare name a child looks up itself.
 */
export function wrapperChain(found: string, every = false, PATH = process.env['PATH'], cwd = probeDirectory ?? process.cwd(), selected = true): string[] {
  if (process.platform === 'win32') return [];
  // A Node manager's shim (asdf, mise), or a link to one, is a script that picks its own install, never the next copy on PATH.
  const wraps = (path: string): boolean => {
    if (!startsWithShebang(path) || prefixPackageOf(path) !== null) return false;
    const real = realpathOr(path);
    // A package npm installed, its `node_modules` a link to another disk included, runs itself.
    return !real.includes(`${sep}node_modules${sep}`) && npmInstallOf(path) === null && !nodeManagerShim(path);
  };
  if (!wraps(found)) return [];
  const name = basename(found);
  const chain: string[] = [];
  let copy = found;
  let first = true;
  // A relative or empty entry (the current directory) is read from the directory the program starts in.
  for (const entry of (PATH ?? '').split(delimiter)) {
    const dir = isAbsolute(entry) ? entry : systemPath(`${cwd}/${entry}`);
    // The program is where Boite's lookup finds it, past a shim it skips; what the launcher reaches after it is any file, that shim included.
    const hit = first ? which(name, dir) : whichAny(name, dir);
    if (hit === null) continue;
    // Only the program PATH resolves runs a wrapper's contract; a file named outright is what it says.
    if (first) {
      // The same file by its folder: a lookup reads a relative entry by its real path, while `found` may name a link to it.
      if (resolve(hit) !== resolve(found) && (basename(hit) !== basename(found) || systemPath(dirname(hit)) !== systemPath(dirname(found)))) {
        // `selected`: a program the core already looked up by name, from its own folder, where a relative entry before
        // it reads another folder than where the child starts; the launcher, once running, reads PATH after its own.
        if (selected && !isAbsolute(entry)) continue;
        return [];
      }
      first = false;
      continue;
    }
    if (realpathOr(hit) === realpathOr(copy)) continue;
    copy = hit;
    chain.push(copy);
    if (!every && !wraps(copy)) return chain;
  }
  return chain;
}

/** True when the profile names a launcher script as a file, so its driver knows what to make of one. */
function takesScripts(profile: OsProfile): boolean {
  return profile.executable.some((candidate) => candidate.kind === 'file' && isLauncherScript(candidate.value));
}

/**
 * `ask` false resolves from what is already known and starts no program: a
 * candidate that names a major and has no reading yet stays unresolved. It is
 * how a provider that is turned off is listed. `launcher` true keeps npm's
 * Codex launcher instead of the binary behind it: the binary's updater reads
 * how it was installed from the environment that launcher sets.
 */
export function resolveCommand(profile: OsProfile, ask = true, launcher = false): ResolvedCommand | null {
  const command = resolveCommandOrRead(profile, ask, launcher);
  return command instanceof Promise ? null : command;
}

/**
 * How many programs the profile's candidates may stand for, so how many
 * version reads a resolution can wait on in turn: a `{npmRoot}` file counts
 * once per global root.
 */
export function candidatePrograms(profile: OsProfile): number {
  return profile.executable.reduce((count, candidate) => count + (candidate.kind === 'file' ? filePaths(candidate.value, profile).length : 1), 0);
}

/** The first unresolved candidate blocks the command and every fallback after it. */
export function pendingCommandVersion(profile: OsProfile): Promise<void> | undefined {
  const command = resolveCommandOrRead(profile, true, false);
  return command instanceof Promise ? command : undefined;
}

function resolveCommandOrRead(profile: OsProfile, ask: boolean, launcher: boolean): ResolvedCommand | Promise<void> | null {
  if (HOST_CANDIDATES.has(profile.executable)) return null;
  const scripts = takesScripts(profile);
  for (const candidate of profile.executable) {
    const updateEnv = candidate.updateEnv ?? {};
    if (candidate.kind === 'path') {
      const found = whichProgram(candidate.value, scripts);
      if (found === null) continue;
      const program = (!launcher && candidate.value === 'codex' ? codexBehindLauncher(found) : null) ?? found;
      const fits = atMajor(candidate, program, profile, ask);
      // Not known yet: a later candidate must not stand in for the one that may well be right.
      if (fits === undefined) return ask ? pendingVersion(program) ?? null : null;
      if (fits) return { executable: program, prefix: [], shown: found, updateEnv };
    } else if (candidate.kind === 'file') {
      for (const path of filePaths(candidate.value, profile)) {
        if (!runnableFile(path) || reachesNothing(path)) continue;
        const fits = atMajor(candidate, path, profile, ask);
        if (fits === undefined) return ask ? pendingVersion(path) ?? null : null;
        if (fits) return { executable: path, prefix: [], shown: path, updateEnv };
      }
    } else if (candidate.kind === 'npm') {
      const found = resolveNpm(candidate.value);
      if (found !== null) return { executable: found.executable, prefix: [found.script], shown: found.script, updateEnv };
    }
  }
  return null;
}

/**
 * A candidate that names a major only counts when the program found there
 * reports it. Undefined while the program has not answered yet: the read is on
 * its way, the profile resolves to nothing meanwhile, and whoever listens to
 * the version readings resolves again once it is in.
 */
function atMajor(candidate: ExecutableCandidate, path: string, profile: OsProfile, ask: boolean): boolean | undefined {
  if (candidate.major === undefined) return true;
  // A wrapper may run any install of its name further down PATH: an update of any of them asks again.
  const major = majorAt(path, profile.update?.versionArgs ?? ['--version'], ask, wrapperChain(path, true));
  return major === undefined ? undefined : major === candidate.major;
}

function runnableFile(path: string): boolean {
  try {
    if (!statSync(path).isFile()) return false;
    accessSync(path, constants.X_OK);
    return true;
  } catch {
    // Missing or non-executable candidates leave the next one available.
    return false;
  }
}

/**
 * The paths a file candidate stands for: itself, or with `{npmRoot}` one per
 * global npm root. The profile's PATH names are the hints, so the prefix whose
 * shim is on PATH is looked in, whatever Node manager put it there.
 */
export function filePaths(value: string, profile: OsProfile): string[] {
  if (!value.startsWith(NPM_ROOT)) return [value];
  const rest = value.slice(NPM_ROOT.length);
  const hints = profile.executable.filter((candidate) => candidate.kind === 'path').map((candidate) => candidate.value);
  const roots: string[] = [];
  for (const hint of hints.length === 0 ? [null] : hints) {
    for (const root of globalRoots(hint)) if (!roots.includes(root)) roots.push(root);
  }
  return roots.map((root) => normalize(root + rest));
}

/**
 * The launcher script PATH holds for this profile when nothing it names is a
 * program Boite can start: what the person installed, and the reason the agent
 * still reads as missing. Null off Windows, when a candidate resolves, or when
 * the profile takes launcher scripts itself.
 */
export function launcherScriptOnly(profile: OsProfile): string | null {
  if (process.platform !== 'win32' || HOST_CANDIDATES.has(profile.executable) || takesScripts(profile)) return null;
  if (resolveCommand(profile) !== null) return null;
  for (const candidate of profile.executable) {
    if (candidate.kind !== 'path') continue;
    const found = which(candidate.value);
    if (found !== null && isLauncherScript(found)) return found;
  }
  return null;
}

/** The program to spawn, for a driver that passes no prefix (its profile has no `npm` candidate). */
export function resolveExecutable(profile: OsProfile): string | null {
  return resolveCommand(profile)?.executable ?? null;
}

/** What a spawn needs: the program and the arguments it takes before the descriptor's own. */
export interface Launch {
  executable: string;
  prefix: string[];
}

/**
 * The program and its prefix from one resolution, so both come from the same
 * candidate: two resolutions could straddle a PATH answer expiring, and a
 * native program would then get an npm script as its first argument.
 */
export function resolveLaunch(profile: OsProfile | undefined): Launch | null {
  const found = profile === undefined ? null : resolveCommand(profile);
  return found === null ? null : { executable: found.executable, prefix: found.prefix };
}

export function detectResolves(profile: OsProfile, agentsDir: string, dataDir: string): boolean {
  if (profile.detect.file !== undefined && !existsSync(substituteHome(profile.detect.file, agentsDir, dataDir))) {
    return false;
  }
  if (profile.detect.command !== undefined && whichProgram(profile.detect.command, takesScripts(profile)) === null) return false;
  return true;
}

export function profileFor(descriptor: ProviderDescriptor, os: Os = currentOs()): OsProfile | undefined {
  return descriptor.profiles[os];
}
