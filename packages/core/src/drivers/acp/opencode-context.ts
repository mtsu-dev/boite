/**
 * What an OpenCode thread in a context mode leaves out, through the launch
 * environment of both majors (docs/internals/context-modes.md). OpenCode
 * reads its config from `$XDG_CONFIG_HOME/opencode`, the file
 * `OPENCODE_CONFIG` names, each `opencode.json(c)` from the folder up to the
 * repository root and each `.opencode` folder on that way, `~/.opencode`, the
 * folder `OPENCODE_CONFIG_DIR` names, the inline config (JSONC) and last
 * `OPENCODE_PERMISSION`. Every config stays where it is.
 *
 * - Instructions, in part: `OPENCODE_DISABLE_CLAUDE_CODE` (`~/.claude/CLAUDE.md`
 *   and Claude skills) and `OPENCODE_DISABLE_EXTERNAL_SKILLS`. The AGENTS.md
 *   files and each config's `instructions` stay: the only switch for the
 *   project's, `OPENCODE_DISABLE_PROJECT_CONFIG`, drops the project config
 *   with them (`contextAbility` records it).
 * - MCP servers: each server a config names goes off by name in
 *   `OPENCODE_CONFIG_CONTENT`: version 1 `mcp.<name>.enabled: false`, version 2
 *   `mcp.servers.<name>.disabled` beside its definition, without which
 *   version 2 drops the entry. Boite's own are never registered (`sessionMcp`).
 * - Hooks, which OpenCode runs through plugins: version 1 `OPENCODE_PURE` and
 *   `OPENCODE_DISABLE_DEFAULT_PLUGINS`; version 2 `plugins: ["-*", "opencode.*"]`:
 *   its providers, tools and model list are built-in plugins named `opencode.*`,
 *   which `-*` turns off with the rest and the second entry turns back on.
 * - Tools, version 1 only: a `deny` permission for each built-in left out,
 *   which removes its schema from the model request (`PermissionNext.disabled`).
 *   OpenCode takes the last rule matching a tool, a merge keeps a key where it
 *   first came, and an agent's own rules come after the config's, so each
 *   denial is a key no config uses (`webfetch*`, or `webfetch**` when one
 *   does), added last to the inline config, to `OPENCODE_PERMISSION` and to
 *   each agent the configs name. Version 2 still sends a denied tool's schema,
 *   so its mode keeps every tool (`contextAbility`).
 */
import { existsSync, readFileSync, statSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, isAbsolute, join, resolve } from 'node:path';
import { OPENCODE_TOOLS, type ThreadContextMode } from '@boite/contracts';
import { editInlineConfig, OPENCODE_V2 } from '../../providers/opencode.ts';

const CONFIG_FILES = ['config.json', 'opencode.json', 'opencode.jsonc'];
const FOLDER_FILES = ['opencode.json', 'opencode.jsonc'];
/** OpenCode 1 asks one permission for these three tools: `edit`. */
const PERMISSION_OF: Record<string, string> = { write: 'edit', apply_patch: 'edit' };

export interface OpenCodeContext {
  env: Record<string, string>;
  /** Kept for the launch's cleanup; the context writes no file. */
  dispose(): void;
}

type Config = Record<string, unknown>;
/** A config OpenCode reads: its text, to pick unused keys, and its content. */
interface Source { text: string; config: Config | null }

/**
 * The environment `env` becomes for an OpenCode process of `providerId` in
 * `mode`, run in `cwd`; null for a thread without one.
 */
export function openCodeContext(providerId: string, mode: ThreadContextMode | null | undefined, env: Record<string, string | undefined>, cwd: string): OpenCodeContext | null {
  if (!mode) return null;
  const v2 = providerId === OPENCODE_V2;
  const home = env['HOME'] || homedir();
  const global = join(resolve(cwd, env['XDG_CONFIG_HOME'] || join(home, '.config')), 'opencode');
  const file = env['OPENCODE_CONFIG'] ? resolve(cwd, env['OPENCODE_CONFIG']) : null;
  const folder = env['OPENCODE_CONFIG_DIR'] ? resolve(cwd, env['OPENCODE_CONFIG_DIR']) : null;
  const project = projectSources(cwd);
  const folders = [...new Set([global, ...project.folders, join(home, '.opencode'), ...(folder === null ? [] : [folder])])].filter(isFolder);
  const sources = [
    ...CONFIG_FILES.map(name => join(global, name)),
    ...(file === null ? [] : [file]),
    ...project.files,
    ...folders.filter(dir => dir !== global).flatMap(dir => FOLDER_FILES.map(name => join(dir, name))),
  ].filter(existsSync).map(readSource);
  const inline: Source = { text: env['OPENCODE_CONFIG_CONTENT'] ?? '', config: parseConfig(env['OPENCODE_CONFIG_CONTENT'] ?? '{}', cwd) };
  const next: Record<string, string> = Object.fromEntries(Object.entries(env).filter((entry): entry is [string, string] => entry[1] !== undefined));
  if (!mode.instructions) Object.assign(next, { OPENCODE_DISABLE_CLAUDE_CODE: '1', OPENCODE_DISABLE_EXTERNAL_SKILLS: '1' });
  if (!mode.hooks && !v2) Object.assign(next, { OPENCODE_PURE: '1', OPENCODE_DISABLE_DEFAULT_PLUGINS: '1' });
  const configs = [...sources, inline].map(source => source.config);
  const servers = mode.mcp ? new Map<string, Config>() : serverDefinitions(configs, v2);
  const markdown = folders.map(dir => agentFiles(dir));
  const denied = v2 || mode.tools === null ? {} : denies(mode.tools, [...sources, inline, ...markdown.flat()].map(source => source.text).join('\n') + (env['OPENCODE_PERMISSION'] ?? ''));
  const denying = Object.keys(denied).length > 0;
  const agents = denying ? agentPermissions(configs, markdown.flat().map(source => source.name)) : new Map<string, unknown>();
  const plugins = !mode.hooks && v2;
  const edited = !plugins && !servers.size && !denying ? next : editInlineConfig(next, config => ({
    ...config,
    ...(plugins ? { plugins: ['-*', 'opencode.*'] } : {}),
    ...(servers.size ? { mcp: withServersOff(config['mcp'], servers, v2) } : {}),
    ...(denying ? { permission: { ...rulesOf(config['permission']), ...denied } } : {}),
    ...(agents.size ? { agent: withDenials(config['agent'], agents, denied) } : {}),
  }));
  const permission = env['OPENCODE_PERMISSION'] === undefined ? undefined : parsed(env['OPENCODE_PERMISSION']);
  if (denying && permission !== undefined) edited['OPENCODE_PERMISSION'] = JSON.stringify({ ...rulesOf(permission), ...denied });
  return { env: edited, dispose: () => undefined };
}

/**
 * A deny rule for each permission whose tools are all left out, under a key
 * `texts` never holds, so no config has it before another rule.
 */
function denies(kept: readonly string[], texts: string): Config {
  const keep = new Set(kept.map(tool => PERMISSION_OF[tool] ?? tool));
  const keys = [...new Set(OPENCODE_TOOLS.map(tool => PERMISSION_OF[tool] ?? tool))].filter(key => !keep.has(key));
  return Object.fromEntries(keys.map(key => {
    let pattern = `${key}*`;
    while (texts.includes(pattern)) pattern += '*';
    return [pattern, 'deny'];
  }));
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

function readSource(file: string): Source {
  try {
    const text = readFileSync(file, 'utf8');
    return { text, config: parseConfig(text, dirname(file)) };
  } catch {
    return { text: '', config: null };
  }
}

/**
 * `text` parsed as JSONC, its relative `{file:}` references made absolute
 * from `at`, so a definition copied elsewhere still reads the file beside its
 * config; null when unreadable.
 */
function parseConfig(text: string, at: string): Config | null {
  const absolute = (token: string, path: string): string => path.startsWith('~/') || isAbsolute(path) ? token : `{file:${resolve(at, path).replaceAll('\\', '/')}}`;
  try {
    const plain = JSON.stringify(Bun.JSON5.parse(text));
    return objectOf(JSON.parse(plain, (_key, value: unknown) => typeof value === 'string' ? value.replace(/\{file:([^}]+)\}/g, absolute) : value));
  } catch {
    return null;
  }
}

/**
 * Each MCP server the configs declare in the syntax of the version: version 1
 * `mcp.<name>`, version 2 `mcp.servers.<name>`, with its definition, a later
 * config's over an earlier one's.
 */
function serverDefinitions(configs: (Config | null)[], v2: boolean): Map<string, Config> {
  const servers = new Map<string, Config>();
  for (const config of configs) {
    const mcp = objectOf(config?.['mcp']);
    for (const [name, definition] of Object.entries(v2 ? objectOf(mcp['servers']) : mcp)) servers.set(name, { ...servers.get(name), ...objectOf(definition) });
  }
  return servers;
}

/** `mcp` with each of `servers` off: version 1 by name, version 2 beside the definition it needs. */
function withServersOff(mcp: unknown, servers: Map<string, Config>, v2: boolean): Config {
  const declared = objectOf(mcp);
  if (!v2) return { ...declared, ...Object.fromEntries([...servers.keys()].map(name => [name, { ...objectOf(declared[name]), enabled: false }])) };
  const inline = objectOf(declared['servers']);
  return { ...declared, servers: { ...inline, ...Object.fromEntries([...servers].map(([name, definition]) => [name, { ...definition, ...objectOf(inline[name]), disabled: true }])) } };
}

/** The markdown agents of the config folder `dir`, named as OpenCode names them, with their text. */
function agentFiles(dir: string): (Source & { name: string })[] {
  const paths = [...new Bun.Glob('{agent,agents}/**/*.md').scanSync(dir), ...new Bun.Glob('{mode,modes}/*.md').scanSync(dir)];
  return paths.map(path => ({ name: path.replaceAll('\\', '/').replace(/^[^/]+\//, '').replace(/\.md$/, ''), text: readSource(join(dir, path)).text, config: null }));
}

/** Each agent the configs name, in their `agent` and `mode` sections or as `markdown` files, with the last permission a config gave it. */
function agentPermissions(configs: (Config | null)[], markdown: string[]): Map<string, unknown> {
  const agents = new Map<string, unknown>(markdown.map(name => [name, undefined]));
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
