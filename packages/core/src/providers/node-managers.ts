import { existsSync, lstatSync, readdirSync, readFileSync, realpathSync, statSync } from 'node:fs';
import { homedir } from 'node:os';
import { delimiter, dirname, isAbsolute, join, relative, sep } from 'node:path';

/**
 * Agent CLIs published on npm (Claude Code, Codex, OpenCode, Pi) are often
 * installed into a Node that a version manager owns: nvm, fnm, Volta, mise or
 * asdf. Each puts its directory on PATH from the shell's startup files, which a
 * desktop launch (Finder, the Dock, a `.desktop` entry, a systemd unit) never
 * reads, so the core would list those agents as missing. This reads each
 * manager's files for its default Node, as a new terminal would pick it, without
 * starting a shell, and:
 *
 * - appends that Node's `bin` to the core's PATH, after the inherited entries,
 *   so a copy found before (a native install, the BoiteOS launcher) stays the
 *   one Boite starts, and one only a manager holds is found after them;
 * - starts a program that lives in one of those Nodes with that Node's
 *   directories first on its own PATH (`nodeManagerLaunchPath`, applied in
 *   `procs`): its `#!/usr/bin/env node`, the `npm` it runs and the `node` its
 *   commands call are its own Node's, never an older system Node or another
 *   manager's.
 *
 * A manager the inherited PATH already names was set up by a shell (Boite
 * started from a terminal): it is left as that shell chose. Windows managers
 * put their directory on the system PATH, which a desktop launch inherits.
 */
export interface NodeManagerHome {
  home: string;
  env: Record<string, string | undefined>;
  os: 'linux' | 'macos';
}

type Version = number[];

/** `v22.11.0` or `22.11.0` to its numbers; null for anything else. */
function fullVersion(name: string): Version | null {
  const match = /^v?(\d+)\.(\d+)\.(\d+)$/.exec(name);
  return match === null ? null : [Number(match[1]), Number(match[2]), Number(match[3])];
}

function newer(a: Version, b: Version): boolean {
  for (let index = 0; index < 3; index += 1) if (a[index] !== b[index]) return (a[index] ?? 0) > (b[index] ?? 0);
  return false;
}

/**
 * The newest install under `dir` whose version starts with `wanted` (`22`,
 * `v22.11`, `22.11.0`); any install when `wanted` is null. Prefix links such
 * as mise's `22` are passed over: the version they point at is listed too.
 */
function newestInstall(dir: string, wanted: string | null): string | null {
  const parts = wanted === null ? [] : wanted.replace(/^v/, '').split('.');
  if (wanted !== null && (parts.length > 3 || parts.some((part) => !/^\d+$/.test(part)))) return null;
  let entries: string[];
  try {
    entries = readdirSync(dir);
  } catch {
    return null;
  }
  let best: { name: string; version: Version } | null = null;
  for (const name of entries) {
    const version = fullVersion(name);
    if (version === null || parts.some((part, index) => Number(part) !== version[index])) continue;
    if (best === null || newer(version, best.version)) best = { name, version };
  }
  return best === null ? null : join(dir, best.name);
}

function isDir(path: string): boolean {
  try {
    return statSync(path).isDirectory();
  } catch {
    return false;
  }
}

/** The text of a small regular file (an alias, a config): a device, a fifo or a large file is not one; with `own`, nor a link. */
function readText(path: string, own = false): string | null {
  try {
    const stat = own ? lstatSync(path) : statSync(path);
    return stat.isFile() && stat.size <= 64 * 1024 ? readFileSync(path, 'utf8') : null;
  } catch {
    return null;
  }
}

/** The `bin` of a Node install, when it holds one. */
function binOf(install: string | null): string | null {
  if (install === null) return null;
  const bin = join(install, 'bin');
  return isDir(bin) ? bin : null;
}

/**
 * An install named outright (mise keeps `22`, `latest` and `lts` links beside
 * its versions), else the newest one a numeric version is a prefix of. Any
 * other name (`lts-iron`, `path:`, `ref:`) is one only the manager resolves:
 * none, and its shims answer instead.
 */
function installFor(dir: string, wanted: string): string | null {
  if (wanted.length === 0 || wanted === 'system' || /[\\/]/.test(wanted) || wanted === '.' || wanted === '..') return null;
  const exact = join(dir, wanted);
  if (isDir(exact)) return exact;
  return /^v?\d+(\.\d+){0,2}$/.test(wanted) ? newestInstall(dir, wanted) : null;
}

/** The absolute value of a variable, or null: a relative or empty one is not where a manager looks. */
function absolute(env: NodeManagerHome['env'], name: string): string | null {
  const value = env[name];
  return value !== undefined && value.length > 0 && isAbsolute(value) ? value : null;
}

/**
 * A directory a manager puts on PATH: `scopes` hold the programs it starts (a
 * Node install, a shim folder), and `run` is what a program from there gets
 * first on its PATH so its `node` is that Node.
 */
interface Place {
  dir: string;
  scopes: string[];
  run: string[];
}

/** One manager in this home: the folders that hold what it installs, and the directories its shell line would put on PATH. */
interface Manager {
  name: string;
  roots: string[];
  places: Place[];
}

function realpathOr(path: string): string {
  try {
    return realpathSync(path);
  } catch {
    return path;
  }
}

/** A Node install's `bin`: its programs live in the install, links resolved or not. */
function installPlace(bin: string, run: string[] = [bin]): Place {
  const install = dirname(bin);
  return { dir: bin, scopes: [...new Set([install, realpathOr(install)])], run };
}

/** A folder of shims: each picks its Node itself. */
function shimPlace(dir: string, scope = dir): Place {
  return { dir, scopes: [scope], run: [dir] };
}

function existing(paths: readonly (string | null)[]): string[] {
  const kept: string[] = [];
  for (const path of paths) if (path !== null && !kept.includes(path) && isDir(path)) kept.push(path);
  return kept;
}

/** nvm: `alias/default`, followed through alias files (`lts/*` to `lts/iron` to `v20.18.0`), as `nvm_resolve_alias` does. */
function nvm({ home, env }: NodeManagerHome): Manager {
  const xdg = absolute(env, 'XDG_CONFIG_HOME');
  // `NVM_DIR` as its installer sets it: `$XDG_CONFIG_HOME/nvm` when that is set, else `~/.nvm`.
  const roots = existing([absolute(env, 'NVM_DIR'), xdg === null ? null : join(xdg, 'nvm'), join(home, '.nvm')]).slice(0, 1);
  const found: Place[] = [];
  for (const root of roots) {
    const versions = join(root, 'versions', 'node');
    // `nvm alias` writes plain files: a link may point anywhere.
    let value = readText(join(root, 'alias', 'default'), true)?.trim() ?? null;
    for (let hops = 0; value !== null && hops < 8; hops += 1) {
      const newest = value === 'node' || value === 'stable';
      if (newest || /^v?\d+(\.\d+){0,2}$/.test(value)) {
        const bin = binOf(newest ? newestInstall(versions, null) : installFor(versions, value.startsWith('v') ? value : `v${value}`));
        if (bin !== null) found.push(installPlace(bin));
        break;
      }
      // `system`, `iojs` and names nvm does not keep in a file end here.
      if (value.includes('..')) break;
      value = readText(join(root, 'alias', ...value.split('/')), true)?.trim() ?? null;
    }
  }
  return { name: 'nvm', roots, places: found };
}

/** fnm: its `aliases/default` link names the install new shells use, in the one folder fnm picks (`default_base_dir`). */
function fnm({ home, env, os }: NodeManagerHome): Manager {
  const xdg = absolute(env, 'XDG_DATA_HOME') ?? join(home, '.local', 'share');
  const set = absolute(env, 'FNM_DIR');
  const roots = set !== null ? existing([set]) : existing([join(xdg, 'fnm'), join(home, '.fnm'), os === 'macos' ? join(home, 'Library', 'Application Support', 'fnm') : null]).slice(0, 1);
  const found: Place[] = [];
  for (const root of roots) {
    const bin = binOf(join(root, 'aliases', 'default'));
    if (bin !== null) found.push(installPlace(bin));
  }
  return { name: 'fnm', roots, places: found };
}

/** Volta: its shims pick the default Node and run the packages installed through it. */
function volta({ home, env }: NodeManagerHome): Manager {
  const root = absolute(env, 'VOLTA_HOME') ?? join(home, '.volta');
  const bin = join(root, 'bin');
  // A package's files sit under `tools/image`, outside the shim folder: the whole root is its scope.
  return { name: 'Volta', roots: existing([root]), places: isDir(bin) ? [shimPlace(bin, root)] : [] };
}

/** The first version a TOML `[tools]` table gives `node`: `"22"`, `'22'`, `["22", "20"]` or `{ version = "22" }`. */
function miseNode(toml: string): string | null {
  let inTools = false;
  for (const raw of toml.split('\n')) {
    const line = raw.replace(/\s+#.*$/, '').trim();
    if (line.startsWith('[')) {
      inTools = /^\[\s*tools\s*\]$/.test(line);
      continue;
    }
    if (!inTools) continue;
    const match = /^(?:node|"node"|'node')\s*=\s*(.+)$/.exec(line);
    if (match === null) continue;
    const quoted = /"([^"]+)"|'([^']+)'/.exec(match[1] ?? '');
    return quoted?.[1] ?? quoted?.[2] ?? null;
  }
  return null;
}

/** The first version `~/.tool-versions` gives one of these tools. */
function toolVersion(text: string | null, tools: readonly string[]): string | null {
  for (const line of (text ?? '').split('\n')) {
    const [tool, version] = line.replace(/#.*$/, '').trim().split(/\s+/);
    if (tool !== undefined && tools.includes(tool) && version !== undefined) return version;
  }
  return null;
}

/** mise: the global Node of its config (or `~/.tool-versions`), then its shims, which a shim-based setup relies on. */
function mise({ home, env }: NodeManagerHome): Manager {
  const data = absolute(env, 'MISE_DATA_DIR') ?? join(absolute(env, 'XDG_DATA_HOME') ?? join(home, '.local', 'share'), 'mise');
  const config = absolute(env, 'MISE_CONFIG_DIR') ?? join(absolute(env, 'XDG_CONFIG_HOME') ?? join(home, '.config'), 'mise');
  // `MISE_GLOBAL_CONFIG_FILE` replaces the global `config.toml`; `conf.d` and project files are not read.
  let wanted = miseNode(readText(absolute(env, 'MISE_GLOBAL_CONFIG_FILE') ?? join(config, 'config.toml')) ?? '');
  wanted ??= toolVersion(readText(join(home, '.tool-versions')), ['node', 'nodejs']);
  const found: Place[] = [];
  const bin = wanted === null ? null : binOf(installFor(join(data, 'installs', 'node'), wanted));
  if (bin !== null) found.push(installPlace(bin));
  const shims = join(data, 'shims');
  if (isDir(shims)) found.push(shimPlace(shims));
  return { name: 'mise', roots: existing([data]), places: found };
}

/**
 * asdf: the install `ASDF_NODEJS_VERSION` or the `nodejs` (or `node`) line of
 * the home's tool-versions file names, then its shims. An agent is looked up in
 * the install first, so it starts in a project pinned to another Node; it runs
 * with the shims first, which its shell line puts on PATH, so its `node` and its
 * commands follow the version of the folder they run in.
 */
function asdf({ home, env }: NodeManagerHome): Manager {
  const data = absolute(env, 'ASDF_DATA_DIR') ?? join(home, '.asdf');
  if (!isDir(data)) return { name: 'asdf', roots: [], places: [] };
  const shims = join(data, 'shims');
  const hasShims = isDir(shims);
  const name = env['ASDF_DEFAULT_TOOL_VERSIONS_FILENAME'] || '.tool-versions';
  const text = readText(isAbsolute(name) ? name : join(home, name));
  const found: Place[] = [];
  for (const plugin of ['nodejs', 'node']) {
    const wanted = (plugin === 'nodejs' ? env['ASDF_NODEJS_VERSION'] || null : null) ?? toolVersion(text, [plugin]);
    const bin = wanted === null ? null : binOf(installFor(join(data, 'installs', plugin), wanted));
    if (bin !== null) {
      found.push(installPlace(bin, hasShims ? [shims, bin] : [bin]));
      break;
    }
  }
  if (hasShims) found.push(shimPlace(shims));
  return { name: 'asdf', roots: [data], places: found };
}

function managers(at: NodeManagerHome): Manager[] {
  return [nvm(at), fnm(at), volta(at), mise(at), asdf(at)];
}

function inside(root: string, path: string): boolean {
  const rest = relative(root, path);
  return rest === '' || (!rest.startsWith(`..${sep}`) && rest !== '..' && !isAbsolute(rest));
}

/** True when an entry of `PATH` is one of this manager's: a shell already set it up. fnm's shell line puts a per-shell link under `fnm_multishells`. */
function namedBy(manager: Manager, entries: readonly string[]): boolean {
  return entries.some((entry) => manager.roots.some((root) => inside(root, entry)) || (manager.name === 'fnm' && entry.split(/[\\/]/).includes('fnm_multishells')));
}

/** Every directory the managers found in this home would put on PATH, without duplicates. */
export function nodeManagerDirs(at: NodeManagerHome): string[] {
  const dirs: string[] = [];
  for (const manager of managers(at)) {
    for (const place of manager.places) if (!dirs.includes(place.dir)) dirs.push(place.dir);
  }
  return dirs;
}

/** The inherited PATH with the places of every manager it does not name appended, and those places. */
function compose(PATH: string, at: NodeManagerHome): { path: string; places: Place[] } {
  const entries = PATH.split(delimiter).filter((entry) => entry.length > 0);
  const places: Place[] = [];
  for (const manager of managers(at)) {
    if (namedBy(manager, entries)) continue;
    for (const place of manager.places) if (!entries.includes(place.dir) && !places.some((kept) => kept.dir === place.dir)) places.push(place);
  }
  return { path: [...entries, ...places.map((place) => place.dir)].join(delimiter), places };
}

/** The inherited `PATH` with the directories of every manager it does not name appended, its own order untouched. */
export function pathWithNodeManagers(PATH: string, at: NodeManagerHome): string {
  return compose(PATH, at).path;
}

/** The manager whose folders hold `path` in this home (`nvm`, `fnm`, `Volta`, `mise`, `asdf`), or null. */
export function nodeManagerOf(path: string, at: NodeManagerHome = currentHome()): string | null {
  if (!isAbsolute(path)) return null;
  return managers(at).find((manager) => manager.roots.some((root) => inside(root, path)))?.name ?? null;
}

/** The home `useNodeManagers` reads, else this process's. */
function currentHome(): NodeManagerHome {
  if (applied !== null) return { home: applied.home, env: applied.env, os: applied.os };
  return { home: homedir(), env: process.env, os: process.platform === 'darwin' ? 'macos' : 'linux' };
}

/** What `useNodeManagers` was given, so a provider reload can read the managers again, and the places it added. */
let applied: { env: Record<string, string | undefined>; inherited: string; home: string; os: NodeManagerHome['os']; places: Place[] } | null = null;

/**
 * Adds the managers' directories to `env.PATH`, once at core startup. A later
 * `refreshNodeManagers` reads the managers again from the PATH the core
 * inherited, so a changed default replaces the old one instead of stacking.
 */
export function useNodeManagers(env: Record<string, string | undefined> = process.env, home: string = homedir(), platform: NodeJS.Platform = process.platform): () => void {
  if (platform === 'win32' || !existsSync(home)) return () => {};
  const inherited = env['PATH'] ?? '';
  const mine = { env, inherited, home, os: platform === 'darwin' ? 'macos' as const : 'linux' as const, places: [] };
  applied = mine;
  refreshNodeManagers();
  // Puts the inherited PATH back and stops the reloads from reading the managers.
  return () => {
    if (applied !== mine) return;
    applied = null;
    env['PATH'] = inherited;
  };
}

/** Reads the managers again (a provider reload): a no-op unless the core started with `useNodeManagers`. */
export function refreshNodeManagers(): void {
  if (applied === null) return;
  const { env, inherited, home, os } = applied;
  const composed = compose(inherited, { home, env, os });
  applied.places = composed.places;
  env['PATH'] = composed.path;
}

/**
 * The PATH `program` starts with: `PATH` with the directories of the Node it
 * lives in first, when that is a Node a manager holds and `useNodeManagers`
 * added; null for any other program, which keeps the PATH it is given.
 */
export function nodeManagerLaunchPath(program: string, PATH: string | undefined): string | null {
  if (applied === null || applied.places.length === 0 || !isAbsolute(program)) return null;
  const real = realpathOr(program);
  const place = applied.places.find((candidate) => candidate.scopes.some((scope) => inside(scope, program) || inside(scope, real)));
  if (place === undefined) return null;
  const rest = (PATH ?? '').split(delimiter).filter((entry) => entry.length > 0 && !place.run.includes(entry));
  return [...place.run, ...rest].join(delimiter);
}

/** What a failed reload puts back with the provider list. */
export function nodeManagerState(): { path: string | undefined; places: Place[] | null } {
  return { path: process.env['PATH'], places: applied?.places ?? null };
}

export function restoreNodeManagerState(state: { path: string | undefined; places: Place[] | null }): void {
  if (state.path === undefined) delete process.env['PATH'];
  else process.env['PATH'] = state.path;
  if (applied !== null && state.places !== null) applied.places = state.places;
}
