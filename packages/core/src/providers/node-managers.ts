import { accessSync, constants, existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { homedir } from 'node:os';
import { delimiter, isAbsolute, join, relative, sep } from 'node:path';

/**
 * Agent CLIs published on npm (Claude Code, Codex, OpenCode, Pi) are often
 * installed into a Node that a version manager owns: nvm, fnm, Volta, mise or
 * asdf. Each puts its directory first on PATH from the shell's startup files,
 * which a desktop launch (Finder, the Dock, a `.desktop` entry, a systemd unit)
 * never reads, so the core would list those agents as missing. This reads each
 * manager's files for its default Node, as a new terminal would pick it, and
 * puts that Node's `bin` before the inherited PATH, where the manager's own
 * shell line puts it: the agent, the `node` its `#!/usr/bin/env node` runs and
 * the `npm` that updates it are the terminal's. A manager the inherited PATH
 * already names was set up by a shell (Boite started from a terminal, or a
 * `~/.profile` the session read): it is left as that shell chose. No shell is
 * started. Windows managers put their directory on the system PATH, which a
 * desktop launch inherits.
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

/** The text of a small regular file (an alias, a config): a link to a device, a fifo or a large file is not one. */
function readText(path: string): string | null {
  try {
    const stat = statSync(path);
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

/** One manager in this home: the folders that hold what it installs, and the directories its shell line would put on PATH. */
interface Manager {
  name: string;
  roots: string[];
  dirs: string[];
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
  const found: string[] = [];
  for (const root of roots) {
    const versions = join(root, 'versions', 'node');
    let value = readText(join(root, 'alias', 'default'))?.trim() ?? null;
    for (let hops = 0; value !== null && hops < 8; hops += 1) {
      const newest = value === 'node' || value === 'stable';
      if (newest || /^v?\d+(\.\d+){0,2}$/.test(value)) {
        const bin = binOf(newest ? newestInstall(versions, null) : installFor(versions, value.startsWith('v') ? value : `v${value}`));
        if (bin !== null) found.push(bin);
        break;
      }
      // `system`, `iojs` and names nvm does not keep in a file end here.
      if (value.includes('..')) break;
      value = readText(join(root, 'alias', ...value.split('/')))?.trim() ?? null;
    }
  }
  return { name: 'nvm', roots, dirs: found };
}

/** fnm: its `aliases/default` link names the install new shells use, in the one folder fnm picks (`default_base_dir`). */
function fnm({ home, env, os }: NodeManagerHome): Manager {
  const xdg = absolute(env, 'XDG_DATA_HOME') ?? join(home, '.local', 'share');
  const set = absolute(env, 'FNM_DIR');
  const roots = set !== null ? existing([set]) : existing([join(xdg, 'fnm'), join(home, '.fnm'), os === 'macos' ? join(home, 'Library', 'Application Support', 'fnm') : null]).slice(0, 1);
  const found: string[] = [];
  for (const root of roots) {
    const bin = binOf(join(root, 'aliases', 'default'));
    if (bin !== null) found.push(bin);
  }
  return { name: 'fnm', roots, dirs: found };
}

/** Volta: its shims pick the default Node and run the packages installed through it. */
function volta({ home, env }: NodeManagerHome): Manager {
  const root = absolute(env, 'VOLTA_HOME') ?? join(home, '.volta');
  const bin = join(root, 'bin');
  return { name: 'Volta', roots: existing([root]), dirs: isDir(bin) ? [bin] : [] };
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
  const found: string[] = [];
  const bin = wanted === null ? null : binOf(installFor(join(data, 'installs', 'node'), wanted));
  if (bin !== null) found.push(bin);
  const shims = join(data, 'shims');
  if (isDir(shims)) found.push(shims);
  return { name: 'mise', roots: existing([data]), dirs: found };
}

/**
 * asdf: its shell line puts only its shims on PATH, which pick the version of
 * the folder they run in. Without shims, the install that `ASDF_NODEJS_VERSION`
 * or the `nodejs` (or `node`) line of the home's tool-versions file names.
 */
function asdf({ home, env }: NodeManagerHome): Manager {
  const data = absolute(env, 'ASDF_DATA_DIR') ?? join(home, '.asdf');
  if (!isDir(data)) return { name: 'asdf', roots: [], dirs: [] };
  const shims = join(data, 'shims');
  if (isDir(shims)) return { name: 'asdf', roots: [data], dirs: [shims] };
  const name = env['ASDF_DEFAULT_TOOL_VERSIONS_FILENAME'] || '.tool-versions';
  const text = readText(isAbsolute(name) ? name : join(home, name));
  for (const plugin of ['nodejs', 'node']) {
    const wanted = (plugin === 'nodejs' ? env['ASDF_NODEJS_VERSION'] || null : null) ?? toolVersion(text, [plugin]);
    const bin = wanted === null ? null : binOf(installFor(join(data, 'installs', plugin), wanted));
    if (bin !== null) return { name: 'asdf', roots: [data], dirs: [bin] };
  }
  return { name: 'asdf', roots: [data], dirs: [] };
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
    for (const dir of manager.dirs) if (!dirs.includes(dir)) dirs.push(dir);
  }
  return dirs;
}

/** True when `dir` holds a runnable `node`. */
function holdsNode(dir: string): boolean {
  try {
    accessSync(join(dir, 'node'), constants.X_OK);
    return statSync(join(dir, 'node')).isFile();
  } catch {
    return false;
  }
}

/**
 * The two PATHs a core started without a shell needs.
 *
 * `lookup` finds the agents: the inherited PATH first, then the directories of
 * every manager it does not name, so a copy Boite found before (a native
 * install in `~/.local/bin`, the BoiteOS launcher, an OpenCode 1) stays the one
 * it starts, and a copy only a manager holds is found after them.
 *
 * `env` is what the core and its children run with: a script agent's
 * `#!/usr/bin/env node`, the `npm` that updates it and the `node` an agent's
 * commands call must be the manager's, as in a terminal, not an older system
 * Node. When the inherited PATH names no manager, their directories go just
 * before its first directory that holds a `node`, nothing else moves. When it
 * names one, a shell set that Node up: both PATHs only append the others.
 */
export function nodeManagerPaths(PATH: string, at: NodeManagerHome): { lookup: string; env: string } {
  const entries = PATH.split(delimiter).filter((entry) => entry.length > 0);
  const added: string[] = [];
  let shellNode = false;
  for (const manager of managers(at)) {
    if (namedBy(manager, entries)) {
      shellNode = true;
      continue;
    }
    for (const dir of manager.dirs) if (!added.includes(dir) && !entries.includes(dir)) added.push(dir);
  }
  const lookup = [...entries, ...added].join(delimiter);
  const before = shellNode ? -1 : entries.findIndex(holdsNode);
  const env = before === -1 ? lookup : [...entries.slice(0, before), ...added, ...entries.slice(before)].join(delimiter);
  return { lookup, env };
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

/** What `useNodeManagers` was given, so a provider reload can read the managers again, and the lookup PATH that goes with the current one. */
let applied: { env: Record<string, string | undefined>; inherited: string; home: string; os: NodeManagerHome['os']; path: string; lookup: string } | null = null;

/**
 * Sets the managers' directories in `env.PATH`, once at core startup. A later
 * `refreshNodeManagers` reads the managers again from the PATH the core
 * inherited, so a changed default replaces the old one instead of stacking.
 */
export function useNodeManagers(env: Record<string, string | undefined> = process.env, home: string = homedir(), platform: NodeJS.Platform = process.platform): () => void {
  if (platform === 'win32' || !existsSync(home)) return () => {};
  const inherited = env['PATH'] ?? '';
  const mine = { env, inherited, home, os: platform === 'darwin' ? 'macos' as const : 'linux' as const, path: inherited, lookup: inherited };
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
  const paths = nodeManagerPaths(inherited, { home, env, os });
  applied.path = paths.env;
  applied.lookup = paths.lookup;
  env['PATH'] = paths.env;
}

/** The PATH an agent's program is looked up on: the inherited one before the managers' (`nodeManagerPaths`). */
export function agentLookupPath(): string {
  const current = process.env['PATH'] ?? '';
  return applied !== null && applied.env === process.env && current === applied.path ? applied.lookup : current;
}

/** What a failed reload puts back with the provider list. */
export function nodeManagerState(): { path: string | undefined; lookup: string | null } {
  return { path: process.env['PATH'], lookup: applied?.lookup ?? null };
}

export function restoreNodeManagerState(state: { path: string | undefined; lookup: string | null }): void {
  if (state.path === undefined) delete process.env['PATH'];
  else process.env['PATH'] = state.path;
  if (applied !== null && applied.env === process.env && state.lookup !== null && state.path !== undefined) {
    applied.path = state.path;
    applied.lookup = state.lookup;
  }
}
