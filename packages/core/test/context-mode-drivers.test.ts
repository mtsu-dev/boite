import { afterEach, expect, test } from 'bun:test';
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { resolveContextFor, TOOL_FREE_CONTEXT, type ThreadContextMode } from '@boite/contracts';
import { openCodeContext } from '../src/drivers/acp/opencode-context.ts';
import { antigravitySessionMeta } from '../src/drivers/antigravity.ts';
import { contextArgs as codexArgs } from '../src/drivers/codex/protocol.ts';
import { contextArgs as piArgs } from '../src/drivers/pi/mapping.ts';

const pi = { protocol: 'pi', name: 'pi' };
const codex = { protocol: 'codex-appserver', name: 'Codex' };
const opencode = { protocol: 'acp', id: 'opencode', name: 'OpenCode' };
const opencode2 = { protocol: 'acp', id: 'opencode-v2', name: 'OpenCode' };
const antigravity = { protocol: 'acp', id: 'antigravity', quirks: ['antigravity'], name: 'Antigravity' };
const mode = (provider: typeof pi, request: unknown): ThreadContextMode => resolveContextFor(provider, request)!;

const dirs: string[] = [];
afterEach(() => { for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true }); });

test('pi: light keeps its hooks and drops MCP apart, neutral drops every extension, a custom list goes as --tools', () => {
  const instructions = ['--no-context-files', '--no-skills', '--no-prompt-templates', '--append-system-prompt', ''];
  expect(piArgs(mode(pi, 'light'))).toEqual(['--tools', 'bash,powershell,read,write,edit,find,grep', '--no-mcp', ...instructions]);
  expect(piArgs(mode(pi, 'neutral'))).toEqual(['--no-mcp', '--no-extensions', ...instructions]);
  expect(piArgs(mode(pi, { drop: ['mcp'], tools: ['read', 'grep'] }))).toEqual(['--tools', 'read,grep', '--no-mcp']);
  expect(piArgs(TOOL_FREE_CONTEXT)).toEqual(['--no-tools', '--no-mcp', '--no-extensions', ...instructions]);
  expect(piArgs(null)).toEqual([]);
});

test('codex: light adds the skills and optional-tool switches, neutral turns hooks off and keeps the tools', () => {
  const light = codexArgs(mode(codex, 'light'));
  for (const flag of ['features.plugins=false', 'project_doc_max_bytes=0', 'skills.include_instructions=false', 'skills.bundled.enabled=false',
    'features.skip_host_skill_discovery=true', 'web_search="disabled"', 'features.browser_use=false', 'features.image_generation=false', 'features.memories=false']) expect(light).toContain(flag);
  expect(light).not.toContain('features.hooks=false');
  // Its shell stays: only protected execution turns it off.
  expect(light).not.toContain('features.shell_tool=false');
  const neutral = codexArgs(mode(codex, 'neutral'));
  expect(neutral).toContain('features.hooks=false');
  expect(neutral).toContain('skills.include_instructions=false');
  expect(neutral).not.toContain('features.browser_use=false');
  expect(codexArgs(mode(codex, { drop: ['hooks'] }))).toEqual(['--config', 'features.hooks=false']);
  // A mochi keeps its skills, as before.
  expect(codexArgs(null, true)).toEqual(['--config', 'features.hooks=false', '--config', 'project_doc_max_bytes=0']);
});

test('antigravity: a tool list goes as enabledTools beside the workflow switch', () => {
  expect(antigravitySessionMeta('1.5.2', mode(antigravity, 'light'))).toEqual({ antigravity: { disabledTools: ['run_workflow'],
    enabledTools: ['run_command', 'view_file', 'create_file', 'edit_file', 'find_file', 'search_directory', 'list_directory'] } });
  expect(antigravitySessionMeta('1.5.2', mode(antigravity, 'neutral'))).toEqual({ antigravity: { disabledTools: ['run_workflow'] } });
  expect(antigravitySessionMeta('1.5.2', mode(antigravity, { tools: ['view_file'] }))?.antigravity.enabledTools).toEqual(['view_file']);
  expect(antigravitySessionMeta('1.5.2', TOOL_FREE_CONTEXT)?.antigravity.enabledTools).toEqual([]);
  expect(antigravitySessionMeta('1.4.1', mode(antigravity, 'light'))).toBeUndefined();
});

function userConfig(): { home: string; config: string; project: string } {
  const home = mkdtempSync(join(tmpdir(), 'boite-oc-context-'));
  dirs.push(home);
  const config = join(home, '.config');
  mkdirSync(join(config, 'opencode', 'skills'), { recursive: true });
  mkdirSync(join(config, 'gh'), { recursive: true });
  writeFileSync(join(config, 'opencode', 'AGENTS.md'), 'global rules');
  writeFileSync(join(config, 'opencode', 'opencode.jsonc'), '{ // comment\n "instructions": ["~/rules.md"], "model": "a/b", "mcp": { "ssh": { "type": "local", "command": ["ssh-mcp"] } } }');
  const project = join(home, 'project');
  mkdirSync(project);
  writeFileSync(join(project, 'opencode.json'), JSON.stringify({ mcp: { db: { type: 'remote', url: 'http://localhost' } } }));
  return { home, config, project };
}

test('opencode 1: light shadows the global instructions, turns each MCP server off and denies the tools it leaves out', () => {
  const { home, config, project } = userConfig();
  const context = openCodeContext('opencode', mode(opencode, 'light'), { HOME: home, OPENCODE_CONFIG_CONTENT: '{"model":"x/y"}' }, project)!;
  const env = context.env;
  expect(env).toMatchObject({ OPENCODE_DISABLE_PROJECT_CONFIG: '1', OPENCODE_DISABLE_CLAUDE_CODE: '1', OPENCODE_DISABLE_EXTERNAL_SKILLS: '1' });
  expect(env['OPENCODE_PURE']).toBeUndefined();
  const shadow = env['XDG_CONFIG_HOME']!;
  expect(shadow).not.toBe(config);
  // Other programs' config is linked; OpenCode's global instructions and skills are not there.
  expect(lstatSync(join(shadow, 'gh')).isSymbolicLink()).toBe(true);
  expect(existsSync(join(shadow, 'opencode', 'AGENTS.md'))).toBe(false);
  expect(existsSync(join(shadow, 'opencode', 'skills'))).toBe(false);
  expect(JSON.parse(readFileSync(join(shadow, 'opencode', 'opencode.jsonc'), 'utf8'))).toEqual({ model: 'a/b', mcp: { ssh: { type: 'local', command: ['ssh-mcp'] } } });
  const inline = JSON.parse(env['OPENCODE_CONFIG_CONTENT']!);
  expect(inline.model).toBe('x/y');
  // The project config does not load without instructions, so only the global server is named.
  expect(inline.mcp).toEqual({ ssh: { enabled: false } });
  expect(inline.permission).toEqual({ list: 'deny', task: 'deny', webfetch: 'deny', websearch: 'deny', codesearch: 'deny', todowrite: 'deny', todoread: 'deny', skill: 'deny', lsp: 'deny', question: 'deny' });
  context.dispose();
  expect(existsSync(shadow)).toBe(false);
});

test('opencode 1 and 2: neutral turns plugins off their own way and keeps every tool; a mode that keeps instructions keeps the config home', () => {
  const { home, project } = userConfig();
  const one = openCodeContext('opencode', mode(opencode, 'neutral'), { HOME: home }, project)!;
  expect(one.env).toMatchObject({ OPENCODE_PURE: '1', OPENCODE_DISABLE_DEFAULT_PLUGINS: '1' });
  expect(JSON.parse(one.env['OPENCODE_CONFIG_CONTENT']!).permission).toBeUndefined();
  one.dispose();
  const two = openCodeContext('opencode-v2', mode(opencode2, 'light'), { HOME: home }, project)!;
  expect(two.env['OPENCODE_PURE']).toBeUndefined();
  expect(JSON.parse(two.env['OPENCODE_CONFIG_CONTENT']!)).toEqual({ mcp: { servers: { ssh: { disabled: true } } } });
  two.dispose();
  const twoNeutral = openCodeContext('opencode-v2', mode(opencode2, 'neutral'), { HOME: home }, project)!;
  expect(JSON.parse(twoNeutral.env['OPENCODE_CONFIG_CONTENT']!).plugins).toEqual(['-*']);
  twoNeutral.dispose();
  // MCP alone: the project's own servers go off too, and nothing else changes.
  const mcpOnly = openCodeContext('opencode', mode(opencode, { drop: ['mcp'] }), { HOME: home }, project)!;
  expect(mcpOnly.env['XDG_CONFIG_HOME']).toBeUndefined();
  expect(JSON.parse(mcpOnly.env['OPENCODE_CONFIG_CONTENT']!)).toEqual({ mcp: { ssh: { enabled: false }, db: { enabled: false } } });
  expect(openCodeContext('opencode', null, { HOME: home }, project)).toBeNull();
});
