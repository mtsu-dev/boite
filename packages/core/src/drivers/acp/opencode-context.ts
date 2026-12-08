/**
 * What an OpenCode thread in a context mode leaves out, through the launch
 * environment of both majors (docs/internals/context-modes.md):
 *
 * - Instructions: `OPENCODE_DISABLE_PROJECT_CONFIG` (every folder's AGENTS.md
 *   and project config), `OPENCODE_DISABLE_CLAUDE_CODE` (`~/.claude/CLAUDE.md`
 *   and Claude skills), `OPENCODE_DISABLE_EXTERNAL_SKILLS`, and a shadow
 *   `XDG_CONFIG_HOME`: OpenCode reads its global `AGENTS.md` from there with no
 *   switch to skip it. The shadow links every entry of the real one but the
 *   global AGENTS.md and skills, and copies the config files without their
 *   `instructions`, so other programs the agent runs still find their config.
 *   OpenCode appends every config's `instructions` to the others', so the
 *   file `OPENCODE_CONFIG` names and the folder `OPENCODE_CONFIG_DIR` names
 *   are shadowed the same way, and the inline config loses its own.
 * - MCP servers: each server any of those configs, the inline one or, when
 *   its config still loads, the project's names goes off by name in
 *   `OPENCODE_CONFIG_CONTENT` (version 1 `enabled: false`, version 2
 *   `servers.<name>.disabled` beside the server's definition). Boite's own are never registered (`sessionMcp`).
 * - Hooks, which OpenCode runs through plugins: version 1 `OPENCODE_PURE` and
 *   `OPENCODE_DISABLE_DEFAULT_PLUGINS`; version 2 `plugins: ["-*"]`.
 * - Tools, version 1 only: a `deny` permission for each built-in left out,
 *   which removes its schema from the model request (`PermissionNext.disabled`,
 *   1.19.3), in the inline config and in the user's `OPENCODE_PERMISSION`,
 *   which OpenCode merges after every config. Version 2 still sends a denied
 *   tool's schema, so its mode keeps every tool (`contextAbility`).
 */
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { OPENCODE_TOOLS, type ThreadContextMode } from '@boite/contracts';
import { editInlineConfig, OPENCODE_V2 } from '../../providers/opencode.ts';

/** The config folders OpenCode reads under `XDG_CONFIG_HOME`. */
const CONFIG_DIRS = ['opencode', 'opencode-v2'];
const CONFIG_FILES = ['config.json', 'opencode.json', 'opencode.jsonc'];
/** What a shadow config folder leaves out: the global instructions and skills. */
const OMITTED = new Set(['AGENTS.md', 'skill', 'skills']);
/** OpenCode 1 asks one permission for these three tools: `edit`. */
const PERMISSION_OF: Record<string, string> = { write: 'edit', apply_patch: 'edit' };

export interface OpenCodeContext {
  env: Record<string, string>;
  /** Removes the shadow config, once the process has exited. Never throws. */
  dispose(): void;
}

/**
 * The environment `env` becomes for an OpenCode process of `providerId` in
 * `mode`, run in `cwd`; null for a thread without one.
 */
export function openCodeContext(providerId: string, mode: ThreadContextMode | null | undefined, env: Record<string, string | undefined>, cwd: string): OpenCodeContext | null {
  if (!mode) return null;
  const v2 = providerId === OPENCODE_V2;
  const source = resolve(cwd, env['XDG_CONFIG_HOME'] || join(env['HOME'] || homedir(), '.config'));
  const file = env['OPENCODE_CONFIG'] ? resolve(cwd, env['OPENCODE_CONFIG']) : null;
  const folder = env['OPENCODE_CONFIG_DIR'] ? resolve(cwd, env['OPENCODE_CONFIG_DIR']) : null;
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
      if (folder !== null && existsSync(folder)) {
        next['OPENCODE_CONFIG_DIR'] = join(shadow, 'config-dir');
        mkdirSync(next['OPENCODE_CONFIG_DIR']);
        shadowConfigDir(folder, next['OPENCODE_CONFIG_DIR']);
      }
    } catch (error) {
      rmSync(shadow, { recursive: true, force: true });
      throw error;
    }
  }
  if (!mode.hooks && !v2) Object.assign(next, { OPENCODE_PURE: '1', OPENCODE_DISABLE_DEFAULT_PLUGINS: '1' });
  const inline = inlineConfig(env['OPENCODE_CONFIG_CONTENT']);
  const servers = mode.mcp ? new Map<string, Record<string, unknown>>() : serverDefinitions([
    ...CONFIG_DIRS.flatMap(dir => CONFIG_FILES.map(name => join(source, dir, name))),
    ...(file === null ? [] : [file]),
    ...(folder === null ? [] : ['opencode.json', 'opencode.jsonc'].map(name => join(folder, name))),
    ...(mode.instructions ? ['opencode.json', 'opencode.jsonc', '.opencode/opencode.json', '.opencode/opencode.jsonc'].map(name => join(cwd, name)) : []),
  ], inline);
  const denied = v2 || mode.tools === null ? [] : deniedPermissions(mode.tools);
  const plugins = !mode.hooks && v2;
  const instructions = !mode.instructions && inline?.['instructions'] !== undefined;
  const edited = !plugins && !servers.size && !denied.length && !instructions ? next : editInlineConfig(next, config => ({
    ...config,
    ...(instructions ? { instructions: undefined } : {}),
    ...(plugins ? { plugins: ['-*'] } : {}),
    ...(servers.size ? { mcp: withServersOff(config['mcp'], servers, v2) } : {}),
    ...(denied.length ? { permission: { ...objectOf(config['permission']), ...denies(denied) } } : {}),
  }));
  if (denied.length && env['OPENCODE_PERMISSION'] !== undefined) edited['OPENCODE_PERMISSION'] = JSON.stringify({ ...objectOf(parsed(env['OPENCODE_PERMISSION'])), ...denies(denied) });
  return { env: edited, dispose: () => { if (shadow) rmSync(shadow, { recursive: true, force: true }); } };
}

function denies(keys: string[]): Record<string, string> {
  return Object.fromEntries(keys.map(key => [key, 'deny']));
}

function parsed(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

function inlineConfig(text: string | undefined): Record<string, unknown> | null {
  const config = text === undefined ? null : parsed(text);
  return config === null ? null : objectOf(config);
}

/** Each permission key whose tools are all left out. */
function deniedPermissions(kept: readonly string[]): string[] {
  const keep = new Set(kept.map(tool => PERMISSION_OF[tool] ?? tool));
  return [...new Set(OPENCODE_TOOLS.map(tool => PERMISSION_OF[tool] ?? tool))].filter(key => !keep.has(key));
}

function objectOf(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : {};
}

/**
 * `mcp` with each of `servers` off. OpenCode 1 merges `enabled: false` into
 * the server's own entry; OpenCode 2 drops an entry without a definition, so
 * there each one carries the definition its config gave.
 */
function withServersOff(mcp: unknown, servers: Map<string, Record<string, unknown>>, v2: boolean): Record<string, unknown> {
  const declared = objectOf(mcp);
  if (!v2) return { ...declared, ...Object.fromEntries([...servers.keys()].map(name => [name, { ...objectOf(declared[name]), enabled: false }])) };
  const inline = objectOf(declared['servers']);
  return { ...declared, servers: { ...inline, ...Object.fromEntries([...servers].map(([name, definition]) => [name, { ...definition, ...objectOf(inline[name]), disabled: true }])) } };
}

function readConfig(file: string): Record<string, unknown> | null {
  try {
    return objectOf(Bun.JSON5.parse(readFileSync(file, 'utf8')));
  } catch {
    return null;
  }
}

/**
 * The MCP servers `files` and the inline config declare, version 1
 * (`mcp.<name>`) and version 2 (`mcp.servers.<name>`) alike, each with its
 * definition, a later file's over an earlier one's.
 */
function serverDefinitions(files: string[], inline: Record<string, unknown> | null): Map<string, Record<string, unknown>> {
  const servers = new Map<string, Record<string, unknown>>();
  const add = (name: string, definition: unknown): void => { servers.set(name, { ...servers.get(name), ...objectOf(definition) }); };
  for (const config of [...files.filter(existsSync).map(readConfig), inline]) {
    const mcp = objectOf(config?.['mcp']);
    for (const [name, definition] of Object.entries(mcp)) if (name !== 'servers') add(name, definition);
    for (const [name, definition] of Object.entries(objectOf(mcp['servers']))) add(name, definition);
  }
  return servers;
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
    else {
      mkdirSync(join(to, entry));
      shadowConfigDir(path, join(to, entry));
    }
  }
  return to;
}

/** Fills `to` with `from`, an OpenCode config folder, without its global instructions and skills. */
function shadowConfigDir(from: string, to: string): void {
  for (const child of readdirSync(from)) {
    if (OMITTED.has(child)) continue;
    const config = CONFIG_FILES.includes(child) ? readConfig(join(from, child)) : null;
    if (config === null) link(join(from, child), join(to, child));
    else writeFileSync(join(to, child), JSON.stringify({ ...config, instructions: undefined }));
  }
}

function link(target: string, path: string): void {
  symlinkSync(target, path, process.platform === 'win32' && statSync(target).isDirectory() ? 'junction' : undefined);
}
