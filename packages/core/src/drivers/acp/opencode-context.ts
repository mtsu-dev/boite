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
 * - MCP servers: each server the global or project config names goes off by
 *   name in `OPENCODE_CONFIG_CONTENT` (version 1 `enabled: false`, version 2
 *   `servers.<name>.disabled`). Boite's own are never registered (`sessionMcp`).
 * - Hooks, which OpenCode runs through plugins: version 1 `OPENCODE_PURE` and
 *   `OPENCODE_DISABLE_DEFAULT_PLUGINS`; version 2 `plugins: ["-*"]`.
 * - Tools, version 1 only: a `deny` permission for each built-in left out,
 *   which removes its schema from the model request (`PermissionNext.disabled`,
 *   1.19.3). Version 2 still sends a denied tool's schema, so its mode keeps
 *   every tool (`contextAbility`).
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
  const next: Record<string, string> = Object.fromEntries(Object.entries(env).filter((entry): entry is [string, string] => entry[1] !== undefined));
  let shadow: string | null = null;
  if (!mode.instructions) {
    Object.assign(next, { OPENCODE_DISABLE_PROJECT_CONFIG: '1', OPENCODE_DISABLE_CLAUDE_CODE: '1', OPENCODE_DISABLE_EXTERNAL_SKILLS: '1' });
    shadow = shadowConfig(source);
    next['XDG_CONFIG_HOME'] = shadow;
  }
  if (!mode.hooks && !v2) Object.assign(next, { OPENCODE_PURE: '1', OPENCODE_DISABLE_DEFAULT_PLUGINS: '1' });
  const servers = mode.mcp ? [] : serverNames(source, mode.instructions ? cwd : null);
  const denied = v2 || mode.tools === null ? [] : deniedPermissions(mode.tools);
  const plugins = !mode.hooks && v2;
  const edited = !plugins && !servers.length && !denied.length ? next : editInlineConfig(next, config => ({
    ...config,
    ...(plugins ? { plugins: ['-*'] } : {}),
    ...(servers.length ? { mcp: withServersOff(config['mcp'], servers, v2) } : {}),
    ...(denied.length ? { permission: { ...objectOf(config['permission']), ...Object.fromEntries(denied.map(key => [key, 'deny'])) } } : {}),
  }));
  return { env: edited, dispose: () => { if (shadow) rmSync(shadow, { recursive: true, force: true }); } };
}

/** Each permission key whose tools are all left out. */
function deniedPermissions(kept: readonly string[]): string[] {
  const keep = new Set(kept.map(tool => PERMISSION_OF[tool] ?? tool));
  return [...new Set(OPENCODE_TOOLS.map(tool => PERMISSION_OF[tool] ?? tool))].filter(key => !keep.has(key));
}

function objectOf(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : {};
}

function withServersOff(mcp: unknown, names: string[], v2: boolean): Record<string, unknown> {
  const declared = objectOf(mcp);
  if (!v2) return { ...declared, ...Object.fromEntries(names.map(name => [name, { ...objectOf(declared[name]), enabled: false }])) };
  const servers = objectOf(declared['servers']);
  return { ...declared, servers: { ...servers, ...Object.fromEntries(names.map(name => [name, { ...objectOf(servers[name]), disabled: true }])) } };
}

function readConfig(file: string): Record<string, unknown> | null {
  try {
    return objectOf(Bun.JSON5.parse(readFileSync(file, 'utf8')));
  } catch {
    return null;
  }
}

/**
 * The MCP servers the user's config files name, version 1 (`mcp.<name>`) and
 * version 2 (`mcp.servers.<name>`) alike. `project`, the thread's folder when
 * its project config still loads, adds that folder's own files.
 */
function serverNames(source: string, project: string | null): string[] {
  const files = CONFIG_DIRS.flatMap(dir => CONFIG_FILES.map(name => join(source, dir, name)));
  if (project !== null) files.push(...['opencode.json', 'opencode.jsonc', '.opencode/opencode.json', '.opencode/opencode.jsonc'].map(name => join(project, name)));
  const names = new Set<string>();
  for (const file of files) {
    if (!existsSync(file)) continue;
    const mcp = objectOf(readConfig(file)?.['mcp']);
    for (const name of Object.keys(mcp)) if (name !== 'servers') names.add(name);
    for (const name of Object.keys(objectOf(mcp['servers']))) names.add(name);
  }
  return [...names];
}

/** A copy of `source`, the user's `XDG_CONFIG_HOME`, without OpenCode's global instructions. */
function shadowConfig(source: string): string {
  const root = mkdtempSync(join(tmpdir(), 'boite-opencode-context-'));
  const link = (target: string, path: string): void => {
    symlinkSync(target, path, process.platform === 'win32' && statSync(target).isDirectory() ? 'junction' : undefined);
  };
  try {
    for (const entry of existsSync(source) ? readdirSync(source) : []) {
      const from = join(source, entry);
      if (!CONFIG_DIRS.includes(entry) || !statSync(from).isDirectory()) {
        link(from, join(root, entry));
        continue;
      }
      const to = join(root, entry);
      mkdirSync(to);
      for (const child of readdirSync(from)) {
        if (OMITTED.has(child)) continue;
        const config = CONFIG_FILES.includes(child) ? readConfig(join(from, child)) : null;
        if (config === null) link(join(from, child), join(to, child));
        else writeFileSync(join(to, child), JSON.stringify({ ...config, instructions: undefined }));
      }
    }
  } catch (error) {
    rmSync(root, { recursive: true, force: true });
    throw error;
  }
  return root;
}
