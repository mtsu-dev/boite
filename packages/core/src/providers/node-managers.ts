import { accessSync, constants, existsSync, lstatSync, readdirSync, readFileSync, readlinkSync, realpathSync, statSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, delimiter, dirname, isAbsolute, join, parse, relative, sep } from 'node:path';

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
 * - starts a program that lives in any Node a manager installed, or behind
 *   a launcher that runs one, with that Node's `bin` first on its own PATH
 *   (`nodeManagerLaunchPath`, applied by `spawn-launch.ts` and the login
 *   terminal): its `#!/usr/bin/env node`, the `npm` it runs and the `node` its
 *   commands call are its own Node's, never an older system Node or another
 *   manager's.
 *
 * A manager the inherited PATH already names was set up by a shell (Boite
 * started from a terminal): its directories are not appended again. Windows managers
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
function installFor(dir: string, wanted: string, exact = false): string | null {
  if (wanted.length === 0 || wanted === 'system' || /[\\/]/.test(wanted) || wanted === '.' || wanted === '..') return null;
  const named = join(dir, wanted);
  // A link (mise's `22`, `lts`) is resolved: a changed link is a new path, and a failed reload puts the old one back.
  if (isDir(named)) return realpathOr(named);
  // asdf takes exact versions only (asdf-nodejs): a `22` with no `22` install is no version of it.
  return !exact && /^v?\d+(\.\d+){0,2}$/.test(wanted) ? newestInstall(dir, wanted) : null;
}

/** The absolute value of a variable, or null: a relative or empty one is not where a manager looks. */
function absolute(env: NodeManagerHome['env'], name: string): string | null {
  const value = env[name];
  return value !== undefined && value.length > 0 && isAbsolute(value) ? value : null;
}

/**
 * A directory a manager puts on PATH, and the `scopes` that hold the programs
 * it starts (a Node install, a shim folder, the Volta root): a program from
 * there gets `dir` first on its own PATH, so its `node` is that one.
 */
interface Place {
  dir: string;
  scopes: string[];
  /** For a shim folder: the names whose shim no selected version answers for ({@link withShims}). */
  hides?: ReadonlySet<string>;
  /** A folder of shims, which answer with the installs the manager selects, not an install's `bin`. */
  shim?: true;
}

/** One manager in this home: the folders that hold what it installs, and the directories its shell line would put on PATH. */
interface Manager {
  name: string;
  roots: string[];
  places: Place[];
  /** Selected installs that stay off PATH, where only the manager's shims know their turn (asdf's `path:`): a program in one runs with its Node. */
  aside?: Place[];
}

export function realpathOr(path: string): string {
  try {
    // The system's reading, a link before a `..` followed first (Bun's `realpathSync` drops `link/..` by its text).
    return realpathSync.native(path);
  } catch {
    return path;
  }
}

/** A Node install's `bin`: its programs live in the install, links resolved or not. */
function installPlace(bin: string): Place {
  const install = dirname(bin);
  return { dir: bin, scopes: [...new Set([install, realpathOr(install)])] };
}

/**
 * An install asdf's `path:` names, anywhere (`/usr/local`): one only when its
 * `bin` holds an executable `node`, and only the packages its npm installed
 * (`lib/node_modules`) count as its programs, not every program of its `bin`.
 */
function pathPlace(install: string | null): Place | null {
  if (install === null) return null;
  const bin = join(install, 'bin');
  try {
    if (!statSync(join(bin, 'node')).isFile()) return null;
    accessSync(join(bin, 'node'), constants.X_OK);
  } catch {
    return null;
  }
  // By the text, through the real prefix, and by its own real path: a `node_modules` that is a link to another disk.
  const modules = join(install, 'lib', 'node_modules');
  return { dir: bin, scopes: [...new Set([modules, join(realpathOr(install), 'lib', 'node_modules'), realpathOr(modules)])] };
}

/** A folder of shims: each picks its Node itself. */
function shimPlace(dir: string, scope = dir): Place {
  return { dir, scopes: [scope], shim: true };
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
    // `nvm alias` writes plain files: a link, or a folder that leads out of `alias`, may point anywhere.
    const aliases = realpathOr(join(root, 'alias'));
    const alias = (name: string): string | null => {
      if (!inside(realpathOr(root), aliases)) return null;
      const path = join(root, 'alias', ...name.split('/'));
      return inside(aliases, realpathOr(dirname(path))) ? readText(path, true)?.trim() ?? null : null;
    };
    let value = alias('default');
    for (let hops = 0; value !== null && hops < 8; hops += 1) {
      const newest = value === 'node' || value === 'stable';
      if (newest || /^v?\d+(\.\d+){0,2}$/.test(value)) {
        const bin = binOf(newest ? newestInstall(versions, null) : installFor(versions, value.startsWith('v') ? value : `v${value}`));
        if (bin !== null) found.push(installPlace(bin));
        break;
      }
      // `system`, `iojs` and names nvm does not keep in a file end here.
      if (value.includes('..')) break;
      value = alias(value);
    }
  }
  return { name: 'nvm', roots, places: found };
}

/**
 * fnm: its `aliases/default` link names the install new shells use, in the one
 * folder fnm picks (`default_base_dir`). The install it points at goes on PATH,
 * so a changed default is a new path, read again, and a failed reload puts the
 * old one back.
 */
function fnm({ home, env, os }: NodeManagerHome): Manager {
  const xdg = absolute(env, 'XDG_DATA_HOME') ?? join(home, '.local', 'share');
  const set = absolute(env, 'FNM_DIR');
  const roots = set !== null ? existing([set]) : existing([join(xdg, 'fnm'), join(home, '.fnm'), os === 'macos' ? join(home, 'Library', 'Application Support', 'fnm') : null]).slice(0, 1);
  const found: Place[] = [];
  for (const root of roots) {
    const install = realpathOr(join(root, 'aliases', 'default'));
    const bin = inside(realpathOr(root), install) ? binOf(install) : null;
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

/**
 * The versions a mise config gives `node` in `[tools]`, in order: a version,
 * a list of them, or a table with its `version` (`[tools.node]` too), an entry
 * whose `os` leaves this system out skipped, as mise skips it.
 */
function miseNode(toml: string, os: NodeManagerHome['os']): string[] {
  let parsed: unknown;
  try {
    parsed = Bun.TOML.parse(toml);
  } catch {
    return [];
  }
  const node = fieldOf(fieldOf(parsed, 'tools'), 'node');
  const versions: string[] = [];
  for (const entry of Array.isArray(node) ? node : [node]) {
    if (typeof entry === 'string') versions.push(entry);
    const version = fieldOf(entry, 'version');
    if (typeof version !== 'string') continue;
    const only = fieldOf(entry, 'os');
    const names = typeof only === 'string' ? [only] : Array.isArray(only) ? only.filter((name) => typeof name === 'string') : null;
    if (names === null || names.some((name) => miseOsFits(name, os))) versions.push(version);
  }
  return versions.filter((version) => version.length > 0);
}

/** A mise `os` entry, `linux`, `unix` or `macos/arm64`, read the way mise reads it for this system. */
function miseOsFits(entry: string, os: NodeManagerHome['os']): boolean {
  const [system = '', cpu] = entry.split('/', 2);
  // Managers are read on Linux and macOS only, both in the `unix` family.
  const name = system === 'darwin' ? 'macos' : system;
  const arch = (named: string): string => (['x86_64', 'amd64', 'x64'].includes(named) ? 'x64' : ['aarch64', 'arm64'].includes(named) ? 'arm64' : named);
  return (name === os || name === 'unix') && (cpu === undefined || arch(cpu) === arch(process.arch));
}

function fieldOf(value: unknown, key: string): unknown {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>)[key] : undefined;
}

/** Every version, in order, the first line of `~/.tool-versions` for one of these tools gives. */
function toolVersions(text: string | null, tools: readonly string[]): string[] {
  for (const line of (text ?? '').split('\n')) {
    const [tool, ...versions] = line.replace(/#.*$/, '').trim().split(/\s+/);
    if (tool !== undefined && tools.includes(tool) && versions.length > 0) return versions;
  }
  return [];
}

/**
 * The names in each `<tool>/<version>` of an install folder, one level below
 * (`bin/claude`, a binary at the root) and in `node_modules/.bin`, where mise's
 * `npm:` backend also looks, for the tools `pick` keeps.
 */
function installedNames(installs: string, pick: (tool: string) => boolean): Set<string> {
  const names = new Set<string>();
  for (const tool of readdirOr(installs)) {
    if (!pick(tool)) continue;
    for (const version of readdirOr(join(installs, tool))) {
      for (const entry of readdirOr(join(installs, tool, version))) {
        names.add(entry);
        for (const name of readdirOr(join(installs, tool, version, entry))) names.add(name);
      }
      for (const name of readdirOr(join(installs, tool, version, 'node_modules', '.bin'))) names.add(name);
    }
  }
  return names;
}

function readdirOr(dir: string): string[] {
  try {
    return readdirSync(dir);
  } catch {
    return [];
  }
}

/**
 * A manager's shim folder, after the selected installs. A shim stays for a
 * command any version ever installed, even once uninstalled, and the manager
 * refuses it under a selected version without it. When Boite knows every
 * selected version, a command of Node's is already found in the selected
 * installs, which come first, or not at all: the shims `hides` names, Node's
 * own, are skipped by lookups ({@link staleNodeShim}), so such an agent is not
 * shown available. A name only the manager resolves (`lts`) leaves every shim
 * to it.
 */
function withShims(found: Place[], shims: string, hides: (names: string[]) => string[]): Place[] {
  if (!isDir(shims)) return found;
  const place = shimPlace(shims);
  const hidden = hides(readdirOr(shims));
  if (hidden.length > 0) place.hides = new Set(hidden);
  return [...found, place];
}

/** The plugins an asdf shim names in its `# asdf-plugin: <plugin> <version>` lines. */
function asdfShimPlugins(path: string): string[] {
  return [...(readText(path) ?? '').matchAll(/^# asdf-plugin: (\S+)/gm)].map((line) => line[1] ?? '');
}


/** mise: the global Node versions of its config (or `~/.tool-versions`), then its shims ({@link withShims}). */
function mise({ home, env, os }: NodeManagerHome): Manager {
  const data = absolute(env, 'MISE_DATA_DIR') ?? join(absolute(env, 'XDG_DATA_HOME') ?? join(home, '.local', 'share'), 'mise');
  const config = absolute(env, 'MISE_CONFIG_DIR') ?? join(absolute(env, 'XDG_CONFIG_HOME') ?? join(home, '.config'), 'mise');
  // `MISE_GLOBAL_CONFIG_FILE` replaces the global `config.toml`; `conf.d` and project files are not read.
  // `MISE_NODE_VERSION` overrides every config, as mise reads it, and may name several versions, tried in order.
  const set = env['MISE_NODE_VERSION']?.trim().split(/\s+/).filter((version) => version.length > 0) ?? [];
  let wanted = set.length > 0 ? set : miseNode(readText(absolute(env, 'MISE_GLOBAL_CONFIG_FILE') ?? join(config, 'config.toml')) ?? '', os);
  if (wanted.length === 0) wanted = toolVersions(readText(join(home, '.tool-versions')), ['node', 'nodejs']);
  const found: Place[] = [];
  // Known: each version names an install, is numeric and matches none (not installed), or is `system`.
  let known = wanted.length > 0;
  for (const version of wanted) {
    // `prefix:20` is the newest install whose version starts with 20.
    const bin = binOf(installFor(join(data, 'installs', 'node'), version.startsWith('prefix:') ? version.slice('prefix:'.length) : version));
    // A version only mise resolves (`lts`, `ref:`): its shims answer for it, ahead of the versions after it.
    if (bin === null && !/^\d/.test(version) && version !== 'system') {
      known = false;
      break;
    }
    if (bin !== null && !found.some((place) => place.dir === bin)) found.push(installPlace(bin));
  }
  // A mise shim links to mise itself: a name no other tool's install holds (`npm:` and `aqua:` backends) is Node's.
  const others = (names: string[]): string[] => {
    const held = installedNames(join(data, 'installs'), (tool) => tool !== 'node');
    return names.filter((name) => !held.has(name));
  };
  return { name: 'mise', roots: existing([data]), places: withShims(found, join(data, 'shims'), (names) => (known ? others(names) : [])) };
}

/**
 * asdf: the installs `ASDF_NODEJS_VERSION` or the `nodejs` (or `node`) line of
 * the home's tool-versions file names. An agent there runs with that install's
 * `node`, so it starts in a project pinned to another Node, and with no `asdf`
 * on a desktop PATH. Then its shims ({@link withShims}); asdf takes exact
 * versions only, so a selected version it has no install for is not installed.
 */
function asdf({ home, env }: NodeManagerHome): Manager {
  const data = absolute(env, 'ASDF_DATA_DIR') ?? join(home, '.asdf');
  if (!isDir(data)) return { name: 'asdf', roots: [], places: [] };
  // asdf 0.16 reads `ASDF_TOOL_VERSIONS_FILENAME`; the shell versions before it, the longer name.
  const name = env['ASDF_TOOL_VERSIONS_FILENAME'] || env['ASDF_DEFAULT_TOOL_VERSIONS_FILENAME'] || '.tool-versions';
  const text = readText(isAbsolute(name) ? name : join(home, name));
  const found: Place[] = [];
  const aside: Place[] = [];
  let known = false;
  // Every version the line names, in order: an asdf shim runs the first of them that holds the command.
  for (const plugin of ['nodejs', 'node']) {
    const set = plugin === 'nodejs' ? env['ASDF_NODEJS_VERSION']?.trim() || null : null;
    const wanted = set !== null ? set.split(/\s+/) : toolVersions(text, [plugin]);
    let resolved = wanted.length > 0;
    for (const [index, version] of wanted.entries()) {
      if (version.startsWith('path:')) {
        const place = pathPlace(asdfInstall(join(data, 'installs', plugin), version));
        // Last, its turn is the same for every asdf; before others, asdf 0.16 and later try it after them, older
        // ones in its place: from here its shims decide, and the folder stays off PATH.
        if (place !== null && index === wanted.length - 1) {
          if (!found.some((each) => each.dir === place.dir)) found.push(place);
          continue;
        }
        if (place !== null) aside.push(place);
        resolved = false;
        break;
      }
      const bin = binOf(asdfInstall(join(data, 'installs', plugin), version));
      // A `ref:` without its install is a Node only asdf finds.
      if (bin === null && version.startsWith('ref:')) resolved = false;
      if (bin !== null && !found.some((place) => place.dir === bin)) found.push(installPlace(bin));
    }
    known ||= resolved;
    if (found.length > 0 || aside.length > 0) break;
  }
  // An asdf shim names the plugins that provide it: one only Node's plugin provides is Node's.
  const nodeOnly = (names: string[]): string[] => names.filter((shim) => {
    const plugins = asdfShimPlugins(join(data, 'shims', shim));
    return plugins.length > 0 && plugins.every((plugin) => plugin === 'nodejs' || plugin === 'node');
  });
  return { name: 'asdf', roots: [data], places: withShims(found, join(data, 'shims'), (names) => (known ? nodeOnly(names) : [])), aside };
}

/**
 * The install an asdf version names, as asdf lays them out: exact versions,
 * `ref:<ref>` in `ref-<ref>` (`FormatForFS`), `path:<dir>` that folder itself
 * (`InstallPath`).
 */
function asdfInstall(dir: string, version: string): string | null {
  if (version.startsWith('ref:')) return installFor(dir, `ref-${version.slice('ref:'.length)}`, true);
  if (!version.startsWith('path:')) return installFor(dir, version, true);
  const path = version.slice('path:'.length);
  return isAbsolute(path) && isDir(path) ? realpathOr(path) : null;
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
  // By the text and by the real path: a root that is a link (`~/.asdf` to another disk) is named by the folder it leads to.
  const roots = manager.roots.flatMap((root) => [root, realpathOr(root)]);
  return entries.some((entry) => roots.some((root) => inside(root, entry) || inside(root, realpathOr(entry))) || (manager.name === 'fnm' && entry.split(/[\\/]/).includes('fnm_multishells')));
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
function compose(PATH: string | undefined, at: NodeManagerHome): { path: string | undefined; places: Place[] } {
  const entries = (PATH ?? '').split(delimiter).filter((entry) => entry.length > 0);
  const places: Place[] = [];
  // Appended to the PATH as written: an empty entry is the current directory on POSIX, and stays where it was.
  for (const manager of managers(at)) {
    if (namedBy(manager, entries)) continue;
    const real = entries.map(realpathOr);
    for (const place of manager.places) if (!entries.includes(place.dir) && !real.includes(realpathOr(place.dir)) && !places.some((kept) => kept.dir === place.dir)) places.push(place);
  }
  const added = places.map((place) => place.dir).join(delimiter);
  // An absent PATH stays absent when nothing is added; an empty one is kept as the empty entry it is.
  const path = added.length === 0 ? PATH : PATH === undefined ? added : `${PATH}${delimiter}${added}`;
  return { path, places };
}

/** The inherited `PATH` with the directories of every manager it does not name appended, its own order untouched. */
export function pathWithNodeManagers(PATH: string, at: NodeManagerHome): string {
  return compose(PATH, at).path ?? PATH;
}

/** True when `path` is a shim Boite added that no selected Node version answers for ({@link withShims}). */
export function staleNodeShim(path: string): boolean {
  if (applied === null) return false;
  const dir = dirname(path);
  const name = path.slice(dir.length + 1);
  return applied.places.some((place) => place.dir === dir && place.hides?.has(name) === true);
}

/** The manager whose folders hold `path` in this home (`nvm`, `fnm`, `Volta`, `mise`, `asdf`), or null. */
export function nodeManagerOf(path: string, at?: NodeManagerHome): string | null {
  if (!isAbsolute(path)) return null;
  // The core's own home: the managers read at the last refresh, not read again per call.
  const found = at === undefined && applied !== null ? applied.managers : managers(at ?? currentHome());
  return found.find((manager) => manager.roots.some((root) => inside(root, path) || inside(realpathOr(root), path)))?.name ?? null;
}

/**
 * True when `path` is in a manager's shim folder (asdf's, mise's, Volta's
 * `bin`), or is a link to one: a shim picks its own install, never the next
 * copy on PATH. A script in an install's `bin` is no shim.
 */
export function nodeManagerShim(path: string, at?: NodeManagerHome): boolean {
  if (!isAbsolute(path)) return false;
  const found = at === undefined && applied !== null ? applied.managers : managers(at ?? currentHome());
  const dirs = new Set([dirname(path), dirname(realpathOr(path)), realpathOr(dirname(path))]);
  return found.some((manager) => manager.places.some((place) => place.shim === true && (dirs.has(place.dir) || dirs.has(realpathOr(place.dir)))));
}

/** The home `useNodeManagers` reads, else this process's. */
function currentHome(): NodeManagerHome {
  if (applied !== null) return { home: applied.home, env: applied.env, os: applied.os };
  return { home: homedir(), env: process.env, os: process.platform === 'darwin' ? 'macos' : 'linux' };
}

/** What `useNodeManagers` was given, so a provider reload can read the managers again, and the places it added. */
let applied: { env: Record<string, string | undefined>; inherited: string | undefined; home: string; os: NodeManagerHome['os']; places: Place[]; roots: string[]; managers: Manager[] } | null = null;

/**
 * Adds the managers' directories to `env.PATH`, once at core startup. A later
 * `refreshNodeManagers` reads the managers again from the PATH the core
 * inherited, so a changed default replaces the old one instead of stacking.
 */
export function useNodeManagers(env: Record<string, string | undefined> = process.env, home: string = homedir(), platform: NodeJS.Platform = process.platform): () => void {
  if (platform === 'win32' || !existsSync(home)) return () => {};
  const inherited = env['PATH'];
  const mine = { env, inherited, home, os: platform === 'darwin' ? 'macos' as const : 'linux' as const, places: [], roots: [], managers: [] };
  applied = mine;
  refreshNodeManagers();
  // Puts the inherited PATH back and stops the reloads from reading the managers.
  return () => {
    if (applied !== mine) return;
    applied = null;
    if (inherited === undefined) delete env['PATH'];
    else env['PATH'] = inherited;
  };
}

/** Reads the managers again (a provider reload): a no-op unless the core started with `useNodeManagers`. */
export function refreshNodeManagers(): void {
  if (applied === null) return;
  const { env, inherited, home, os } = applied;
  const at = { home, env, os };
  const composed = compose(inherited, at);
  applied.places = composed.places;
  applied.managers = managers(at);
  applied.roots = applied.managers.flatMap((manager) => manager.roots.map(realpathOr));
  if (composed.path === undefined) delete env['PATH'];
  else env['PATH'] = composed.path;
}

/**
 * Reads `path` one name at a time as the system does, each link on the way (a
 * folder's included) replaced by what its text names, and returns the first
 * `found(at, rest)` that is not null: `at` a folder with no link left in it,
 * `rest` the names still to read, as written. Null once the path is read whole,
 * or past 400 steps (a loop of links).
 */
export function alongLinks<T>(path: string, found: (at: string, rest: readonly string[]) => T | null): T | null {
  // A `\` separates only on Windows: on POSIX it is a character of a folder's name.
  const names = (text: string): string[] => text.split(sep === '\\' ? /[\\/]+/ : '/').filter((name) => name !== '' && name !== '.');
  let at = parse(path).root, rest = names(path.slice(at.length));
  for (let steps = 0; steps < 400; steps++) {
    const hit = found(at, rest);
    if (hit !== null || rest.length === 0) return hit;
    const [name, ...after] = rest as [string, ...string[]];
    rest = after;
    if (name === '..') { at = dirname(at); continue; }
    let text: string;
    try {
      text = readlinkSync(join(at, name));
    } catch {
      at = join(at, name);
      continue;
    }
    const from = isAbsolute(text) ? parse(text).root : '';
    if (from !== '') at = from;
    rest = [...names(text.slice(from.length)), ...rest];
  }
  return null;
}

/**
 * The first path along `program`'s links inside a `lib/node_modules`, a link to
 * a folder included, read as the system follows them; null when none does, or
 * when that path is not `program`. It is met once the folder the system has
 * reached (no link left in it) holds the `lib/node_modules` the rest goes down
 * through without coming back out: that path, its `lib` or `node_modules` a
 * link or not, is what names the prefix. The rest stays as written, its `..`
 * read by name; when a link inside the package makes that name another file,
 * the file the system reaches is named under that `lib/node_modules` instead.
 */
export function npmLinkedPath(program: string): string | null {
  const real = realpathOr(program);
  return alongLinks(program, (at, rest) => {
    if (rest.length < 3 || rest[0] !== 'lib' || rest[1] !== 'node_modules') return null;
    const modules = join(at, 'lib', 'node_modules'), inner: string[] = [];
    for (const name of rest.slice(2)) {
      if (name !== '..') inner.push(name);
      else if (inner.pop() === undefined) return null;
    }
    if (inner.length === 0) return null;
    const named = join(modules, ...inner);
    if (realpathOr(named) === real) return named;
    const within = relative(realpathOr(modules), real);
    return within !== '' && within.split(sep)[0] !== '..' && !isAbsolute(within) ? join(modules, within) : null;
  });
}

/**
 * The `bin` of the Node install that holds `path` under a manager's root, as
 * each lays its versions out: nvm `versions/node/<v>`, fnm
 * `node-versions/<v>/installation`, mise `installs/node/<v>`, asdf
 * `installs/nodejs/<v>`, Volta `tools/image/node/<v>`. Any version counts,
 * the default or not, when its `bin` holds a `node`.
 */
function installHolding(roots: readonly string[], path: string): string | null {
  for (const root of roots) {
    if (!inside(root, path)) continue;
    const parts = relative(root, path).split(sep);
    const depth = (parts[0] === 'versions' && parts[1] === 'node')
      || (parts[0] === 'node-versions' && parts[2] === 'installation')
      || (parts[0] === 'installs' && (parts[1] === 'node' || parts[1] === 'nodejs')) ? 3
      : parts[0] === 'tools' && parts[1] === 'image' && parts[2] === 'node' ? 4 : 0;
    if (depth === 0 || parts.length <= depth) continue;
    const bin = join(root, ...parts.slice(0, depth), 'bin');
    try {
      if (statSync(join(bin, 'node')).isFile()) return bin;
    } catch {
      // No Node in that install: not one this can run.
    }
  }
  return null;
}

/**
 * The PATH `program` starts with: `PATH` with the `bin` of the Node install it
 * lives in first, when a manager holds that install (any version of it) or
 * selects it (an asdf `path:` folder), or the shim folder it came from (Volta,
 * mise, asdf) when `useNodeManagers` appended one; null for any other program,
 * which keeps the PATH it is given.
 */
export function nodeManagerLaunchPath(program: string, PATH: string | undefined): string | null {
  if (applied === null || !isAbsolute(program)) return null;
  const real = realpathOr(program);
  // The places Boite added, then the installs a manager the inherited PATH names selects, an asdf `path:` one included.
  const selected = applied.managers.flatMap((manager) => [...manager.places.filter((place) => place.shim !== true), ...(manager.aside ?? [])]);
  const places = [...applied.places, ...selected];
  // A command npm linked names its install, the prefix whose `bin` holds it, and nothing else does: its `lib/node_modules`
  // may be a link to another install's (an asdf `path:` one to an nvm version's, or to `/usr/local`'s), which its real
  // path would name instead.
  const linked = npmLinkedPath(program);
  const bin = linked === null ? '' : join(linked.slice(0, linked.indexOf(`${sep}lib${sep}node_modules${sep}`)), 'bin');
  const first = linked !== null
    // Its prefix is also read by its real path, as the managers' roots are (`~/.nvm` a link to another disk); the
    // `lib/node_modules` under it stays as linked.
    ? installHolding(applied.roots, linked) ?? installHolding(applied.roots, join(realpathOr(dirname(bin)), 'bin'))
      ?? places.find((place) => place.dir === bin || realpathOr(place.dir) === realpathOr(bin))?.dir ?? null
    // An install's own `node` is its Node, which an `npm` candidate with no command link starts its package's script with,
    // even a link to another install's Node (an asdf `path:` one or an nvm version to another): that `bin`'s `npm` is
    // the install's, a place or one a manager lays out, read by the path asked for before its real path.
    : (basename(program) === 'node'
      ? places.find((place) => [place.dir, realpathOr(place.dir)].some((dir) => dir === dirname(program) || dir === realpathOr(dirname(program))))?.dir
        // Its folder by its real path too, as the managers' roots are (`~/.nvm` a link to another disk), not the file's link.
        ?? installHolding(applied.roots, program) ?? installHolding(applied.roots, join(realpathOr(dirname(program)), 'node'))
      : null)
      ?? installHolding(applied.roots, real) ?? places.find((place) => place.scopes.some((scope) => inside(scope, program) || inside(scope, real)))?.dir ?? null;
  if (first === null) return null;
  // Added in front, never moved: a launcher (the BoiteOS one) runs the first copy after its own folder, which must stay there.
  // The rest is kept as written, an empty entry (the current directory on POSIX, all of an empty PATH) included.
  return PATH === undefined ? first : `${first}${delimiter}${PATH}`;
}

/**
 * The global `node_modules` of every Node install that answers on this core's
 * PATH: an agent installed there with `--no-bin-links` has no command on PATH
 * to point at its prefix. The installs Boite added for a manager the inherited
 * PATH does not name; for one it names, the installs that PATH holds (the
 * active nvm version, not the default), or those its shims answer with.
 */
export function nodeManagerNpmRoots(): string[] {
  if (applied === null) return [];
  const dirs: string[] = [];
  // In the order of the core's PATH, the inherited entries before the places Boite appended.
  for (const entry of (applied.env['PATH'] ?? '').split(delimiter).filter((each) => each.length > 0)) {
    const manager = applied.managers.find((each) => namedBy(each, [entry]) || each.places.some((place) => place.dir === entry));
    if (manager === undefined) continue;
    const shims = manager.places.some((place) => place.shim === true && (place.dir === entry || realpathOr(place.dir) === realpathOr(entry)));
    if (shims) dirs.push(...manager.places.filter((place) => place.shim !== true).map((place) => place.dir), ...(manager.aside ?? []).map((place) => place.dir));
    else dirs.push(entry);
  }
  // Each folder by its real path: a link straight to an install's `bin` names that install.
  const roots = dirs.map((dir) => join(dirname(realpathOr(dir)), 'lib', 'node_modules'));
  return [...new Set(roots)].filter((root) => existsSync(root));
}

/** True once `useNodeManagers` applied to this core (Linux and macOS servers) and found a manager in its home. */
export function nodeManagersApplied(): boolean {
  // A home without any manager: a launch reads nothing more (a reload that finds one turns this on).
  return applied !== null && (applied.roots.length > 0 || applied.places.length > 0 || applied.managers.some((manager) => (manager.aside ?? []).length > 0));
}

/** What a failed reload puts back with the provider list. */
export function nodeManagerState(): { path: string | undefined; read: { places: Place[]; roots: string[]; managers: Manager[] } | null } {
  return { path: process.env['PATH'], read: applied === null ? null : { places: applied.places, roots: applied.roots, managers: applied.managers } };
}

/** True when two states name the same PATH and the same managers' places, by content: each load builds them anew. */
export function sameNodeManagerState(a: ReturnType<typeof nodeManagerState>, b: ReturnType<typeof nodeManagerState>): boolean {
  const text = (state: ReturnType<typeof nodeManagerState>) => JSON.stringify(state, (_key, value: unknown) => (value instanceof Set ? [...value].sort() : value));
  return text(a) === text(b);
}

export function restoreNodeManagerState(state: ReturnType<typeof nodeManagerState>): void {
  if (state.path === undefined) delete process.env['PATH'];
  else process.env['PATH'] = state.path;
  if (applied !== null && state.read !== null) Object.assign(applied, state.read);
}
