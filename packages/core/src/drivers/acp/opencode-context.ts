/**
 * What an OpenCode thread in a context mode leaves out, through the launch
 * environment of both majors (docs/internals/context-modes.md). OpenCode 1.19.3
 * reads its config from the global folder, the file `OPENCODE_CONFIG` names,
 * each `opencode.json(c)` from the folder up to the repository root and each
 * `.opencode` folder on that way (both skipped under
 * `OPENCODE_DISABLE_PROJECT_CONFIG`), `~/.opencode`, the folder
 * `OPENCODE_CONFIG_DIR` names, the inline config (JSONC) and last
 * `OPENCODE_PERMISSION`. Every config's `instructions` adds to the others'.
 *
 * - Instructions: `OPENCODE_DISABLE_PROJECT_CONFIG` (every folder's AGENTS.md
 *   and project config), `OPENCODE_DISABLE_CLAUDE_CODE` (`~/.claude/CLAUDE.md`
 *   and Claude skills), `OPENCODE_DISABLE_EXTERNAL_SKILLS`, and shadows of
 *   what still loads and has no switch: `XDG_CONFIG_HOME` (the global
 *   AGENTS.md, skills and config), the `OPENCODE_CONFIG` file, the
 *   `OPENCODE_CONFIG_DIR` folder and, through `OPENCODE_TEST_HOME`, the only
 *   way to move it, `~/.opencode`. A shadow links every entry but the
 *   instructions and skills, and copies each config without its
 *   `instructions`, its `{file:}` references made absolute, so other programs
 *   the agent runs still find their config. The inline config loses its own.
 * - MCP servers: each server a config that loads names goes off by name in
 *   `OPENCODE_CONFIG_CONTENT`, beside its definition (version 1 `enabled:
 *   false`, version 2 `servers.<name>.disabled`). Boite's own are never
 *   registered (`sessionMcp`).
 * - Hooks, which OpenCode runs through plugins: version 1 `OPENCODE_PURE` and
 *   `OPENCODE_DISABLE_DEFAULT_PLUGINS`; version 2 `plugins: ["-*"]`.
 * - Tools, version 1 only: a `deny` permission for each built-in left out,
 *   which removes its schema from the model request (`PermissionNext.disabled`).
 *   OpenCode takes the last rule matching a tool, a merge keeps a key where it
 *   first came, and an agent's own rules come after the config's, so each
 *   denial is a key of its own (`webfetch*`) added last to the inline config,
 *   to `OPENCODE_PERMISSION` and to each agent the configs name. Version 2
 *   still sends a denied tool's schema, so its mode keeps every tool
 *   (`contextAbility`).
 */
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { dirname, isAbsolute, join, resolve } from 'node:path';
import { OPENCODE_TOOLS, type ThreadContextMode } from '@boite/contracts';
import { editInlineConfig, OPENCODE_V2 } from '../../providers/opencode.ts';

/** The config folders OpenCode reads under `XDG_CONFIG_HOME`. */
const CONFIG_DIRS = ['opencode', 'opencode-v2'];
const CONFIG_FILES = ['config.json', 'opencode.json', 'opencode.jsonc'];
const FOLDER_FILES = ['opencode.json', 'opencode.jsonc'];
/** What a shadow config folder leaves out: the global instructions and skills. */
const OMITTED = new Set(['AGENTS.md', 'skill', 'skills']);
/** OpenCode 1 asks one permission for these three tools: `edit`. */
const PERMISSION_OF: Record<string, string> = { write: 'edit', apply_patch: 'edit' };

export interface OpenCodeContext {
  env: Record<string, string>;
  /** Removes the shadow config, once the process has exited. Never throws. */
  dispose(): void;
}

type Config = Record<string, unknown>;

/**
 * The environment `env` becomes for an OpenCode process of `providerId` in
 * `mode`, run in `cwd`; null for a thread without one.
 */
export function openCodeContext(providerId: string, mode: ThreadContextMode | null | undefined, env: Record<string, string | undefined>, cwd: string): OpenCodeContext | null {
  if (!mode) return null;
  const v2 = providerId === OPENCODE_V2;
  const home = env['HOME'] || homedir();
  const source = resolve(cwd, env['XDG_CONFIG_HOME'] || join(home, '.config'));
  const file = env['OPENCODE_CONFIG'] ? resolve(cwd, env['OPENCODE_CONFIG']) : null;
  const folder = env['OPENCODE_CONFIG_DIR'] ? resolve(cwd, env['OPENCODE_CONFIG_DIR']) : null;
  const dotHome = join(resolve(cwd, env['OPENCODE_TEST_HOME'] || home), '.opencode');
  const project = mode.instructions ? projectSources(cwd) : { files: [], folders: [] };
  const folders = [...new Set([...CONFIG_DIRS.map(dir => join(source, dir)), ...project.folders, dotHome, ...(folder === null ? [] : [folder])])].filter(isFolder);
  const configs = [
    ...CONFIG_DIRS.flatMap(dir => CONFIG_FILES.map(name => join(source, dir, name))),
    ...(file === null ? [] : [file]),
    ...project.files,
    ...folders.filter(dir => dirname(dir) !== source).flatMap(dir => FOLDER_FILES.map(name => join(dir, name))),
  ].filter(existsSync).map(readConfig);
  const next: Record<string, string> = Object.fromEntries(Object.entries(env).filter((entry): entry is [string, string] => entry[1] !== undefined));
  let shadow: string | null = null;
  if (!mode.instructions) {
    Object.assign(next, { OPENCODE_DISABLE_PROJECT_CONFIG: '1', OPENCODE_DISABLE_CLAUDE_CODE: '1', OPENCODE_DISABLE_EXTERNAL_SKILLS: '1' });
    shadow = mkdtempSync(join(tmpdir(), 'boite-opencode-context-'));
    try {
      next['XDG_CONFIG_HOME'] = shadowFolder(source, join(shadow, 'config'), entry => CONFIG_DIRS.includes(entry));
      const config = file === null ? null : readConfig(file);
      if (config !== null && config['instructions'] !== undefined) {
        next['OPENCODE_CONFIG'] = join(shadow, 'opencode-config.json');
        writeFileSync(next['OPENCODE_CONFIG'], JSON.stringify({ ...config, instructions: undefined }));
      }
      if (folder !== null && isFolder(folder)) next['OPENCODE_CONFIG_DIR'] = shadowConfigDir(folder, join(shadow, 'config-dir'));
      if (isFolder(dotHome) && carriesInstructions(dotHome)) {
        next['OPENCODE_TEST_HOME'] = join(shadow, 'home');
        mkdirSync(next['OPENCODE_TEST_HOME']);
        shadowConfigDir(dotHome, join(next['OPENCODE_TEST_HOME'], '.opencode'));
      }
    } catch (error) {
      rmSync(shadow, { recursive: true, force: true });
      throw error;
    }
  }
  if (!mode.hooks && !v2) Object.assign(next, { OPENCODE_PURE: '1', OPENCODE_DISABLE_DEFAULT_PLUGINS: '1' });
  const inline = inlineConfig(env['OPENCODE_CONFIG_CONTENT']);
  const servers = mode.mcp ? new Map<string, Config>() : serverDefinitions([...configs, inline]);
  const denied = v2 || mode.tools === null ? {} : denies(mode.tools);
  const denying = Object.keys(denied).length > 0;
  const agents = denying ? agentPermissions([...configs, inline], folders) : new Map<string, unknown>();
  const plugins = !mode.hooks && v2;
  const instructions = !mode.instructions && inline?.['instructions'] !== undefined;
  const edited = !plugins && !servers.size && !denying && !instructions ? next : editInlineConfig(next, config => ({
    ...config,
    ...(instructions ? { instructions: undefined } : {}),
    ...(plugins ? { plugins: ['-*'] } : {}),
    ...(servers.size ? { mcp: withServersOff(config['mcp'], servers, v2) } : {}),
    ...(denying ? { permission: { ...rulesOf(config['permission']), ...denied } } : {}),
    ...(agents.size ? { agent: withDenials(config['agent'], agents, denied) } : {}),
  }));
  const permission = env['OPENCODE_PERMISSION'] === undefined ? undefined : parsed(env['OPENCODE_PERMISSION']);
  if (denying && permission !== undefined) edited['OPENCODE_PERMISSION'] = JSON.stringify({ ...rulesOf(permission), ...denied });
  return { env: edited, dispose: () => { if (shadow) rmSync(shadow, { recursive: true, force: true }); } };
}

/** A deny rule of its own for each permission whose tools are all left out. */
function denies(kept: readonly string[]): Config {
  const keep = new Set(kept.map(tool => PERMISSION_OF[tool] ?? tool));
  const keys = [...new Set(OPENCODE_TOOLS.map(tool => PERMISSION_OF[tool] ?? tool))].filter(key => !keep.has(key));
  return Object.fromEntries(keys.map(key => [`${key}*`, 'deny']));
}

/** A permission as rules: one action alone stands for every tool. */
function rulesOf(permission: unknown): Config {
  return typeof permission === 'string' ? { '*': permission } : objectOf(permission);
}

function parsed(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

function inlineConfig(text: string | undefined): Config | null {
  try {
    return text === undefined ? null : objectOf(Bun.JSON5.parse(text));
  } catch {
    return null;
  }
}

function objectOf(value: unknown): Config {
  return value !== null && typeof value === 'object' && !Array.isArray(value) ? value as Config : {};
}

function isFolder(path: string): boolean {
  return existsSync(path) && statSync(path).isDirectory();
}

/**
 * The project configs and `.opencode` folders OpenCode reads in `cwd`, from
 * the repository root, or the file system root outside one, down to the folder.
 */
function projectSources(cwd: string): { files: string[]; folders: string[] } {
  const chain: string[] = [];
  for (let dir = resolve(cwd); ; dir = dirname(dir)) {
    chain.unshift(dir);
    if (existsSync(join(dir, '.git')) || dirname(dir) === dir) break;
  }
  return { files: chain.flatMap(dir => FOLDER_FILES.map(name => join(dir, name))), folders: chain.map(dir => join(dir, '.opencode')).filter(isFolder) };
}

/**
 * `file`, parsed as JSONC, its relative `{file:}` references made absolute
 * so they still read the file beside it from elsewhere; null when unreadable.
 */
function readConfig(file: string): Config | null {
  const at = dirname(file);
  const absolute = (token: string, path: string): string => path.startsWith('~/') || isAbsolute(path) ? token : `{file:${resolve(at, path).replaceAll('\\', '/')}}`;
  try {
    const text = JSON.stringify(Bun.JSON5.parse(readFileSync(file, 'utf8')));
    return objectOf(JSON.parse(text, (_key, value: unknown) => typeof value === 'string' ? value.replace(/\{file:([^}]+)\}/g, absolute) : value));
  } catch {
    return null;
  }
}

/** Each MCP server the configs declare, version 1 and 2 alike, with its definition, a later config's over an earlier one's. */
function serverDefinitions(configs: (Config | null)[]): Map<string, Config> {
  const servers = new Map<string, Config>();
  const add = (name: string, definition: unknown): void => { servers.set(name, { ...servers.get(name), ...objectOf(definition) }); };
  for (const config of configs) {
    const mcp = objectOf(config?.['mcp']);
    for (const [name, definition] of Object.entries(mcp)) if (name !== 'servers') add(name, definition);
    for (const [name, definition] of Object.entries(objectOf(mcp['servers']))) add(name, definition);
  }
  return servers;
}

/** `mcp` with each of `servers` off, beside the definition its config gave, which OpenCode 2 needs and a config that does not load lacks. */
function withServersOff(mcp: unknown, servers: Map<string, Config>, v2: boolean): Config {
  const declared = objectOf(mcp);
  const inline = v2 ? objectOf(declared['servers']) : declared;
  const off = Object.fromEntries([...servers].map(([name, definition]) => [name, { ...definition, ...objectOf(inline[name]), ...(v2 ? { disabled: true } : { enabled: false }) }]));
  return v2 ? { ...declared, servers: { ...inline, ...off } } : { ...declared, ...off };
}

/**
 * Each agent the configs name, in their `agent` and `mode` sections or as a
 * markdown file of a config folder, with the last permission a config gave it.
 */
function agentPermissions(configs: (Config | null)[], folders: string[]): Map<string, unknown> {
  const agents = new Map<string, unknown>();
  for (const folder of folders) {
    for (const path of [...new Bun.Glob('{agent,agents}/**/*.md').scanSync(folder), ...new Bun.Glob('{mode,modes}/*.md').scanSync(folder)]) {
      agents.set(path.replaceAll('\\', '/').replace(/^[^/]+\//, '').replace(/\.md$/, ''), undefined);
    }
  }
  for (const config of configs) {
    for (const section of ['mode', 'agent']) {
      for (const [name, agent] of Object.entries(objectOf(config?.[section]))) agents.set(name, objectOf(agent)['permission'] ?? agents.get(name));
    }
  }
  return agents;
}

/** `agent` with `denied` after each agent's own rules; one action alone stays the rule for every tool. */
function withDenials(agent: unknown, agents: Map<string, unknown>, denied: Config): Config {
  const declared = objectOf(agent);
  return { ...declared, ...Object.fromEntries([...agents].map(([name, permission]) => {
    const own = objectOf(declared[name]);
    return [name, { ...own, permission: { ...(typeof permission === 'string' ? { '*': permission } : {}), ...rulesOf(own['permission']), ...denied } }];
  })) };
}

/** Whether the config folder `dir` gives instructions or skills OpenCode would read. */
function carriesInstructions(dir: string): boolean {
  return readdirSync(dir).some(entry => OMITTED.has(entry) || (CONFIG_FILES.includes(entry) && readConfig(join(dir, entry))?.['instructions'] !== undefined));
}

/**
 * `to`, a new folder linking every entry of `from` except those `own` picks,
 * which become shadow config folders.
 */
function shadowFolder(from: string, to: string, own: (entry: string) => boolean): string {
  mkdirSync(to);
  for (const entry of existsSync(from) ? readdirSync(from) : []) {
    const path = join(from, entry);
    if (!own(entry) || !statSync(path).isDirectory()) link(path, join(to, entry));
    else shadowConfigDir(path, join(to, entry));
  }
  return to;
}

/** `to`, a new folder holding `from`, an OpenCode config folder, without its instructions and skills. */
function shadowConfigDir(from: string, to: string): string {
  mkdirSync(to);
  for (const child of readdirSync(from)) {
    if (OMITTED.has(child)) continue;
    const config = CONFIG_FILES.includes(child) ? readConfig(join(from, child)) : null;
    if (config === null) link(join(from, child), join(to, child));
    else writeFileSync(join(to, child), JSON.stringify({ ...config, instructions: undefined }));
  }
  return to;
}

function link(target: string, path: string): void {
  symlinkSync(target, path, process.platform === 'win32' && statSync(target).isDirectory() ? 'junction' : undefined);
}
