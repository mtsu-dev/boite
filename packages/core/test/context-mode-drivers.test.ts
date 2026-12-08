import { afterEach, expect, test } from 'bun:test';
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { resolveContextFor, TOOL_FREE_CONTEXT, type ThreadContextMode } from '@boite/contracts';
import { openCodeContext } from '../src/drivers/acp/opencode-context.ts';
import { antigravitySessionMeta } from '../src/drivers/antigravity.ts';
import { contextArgs as codexArgs, overUserEnables } from '../src/drivers/codex/protocol.ts';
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
  // codex 0.174.0 applies --enable after every --config whatever their order; only --disable beats it.
  expect(overUserEnables(['--enable', 'image_generation', '--enable=plugins', '--enable', 'goals', 'app-server', ...light])).toEqual(
    ['--enable', 'image_generation', '--enable=plugins', '--enable', 'goals', 'app-server', ...light, '--disable', 'image_generation', '--disable', 'plugins']);
  expect(overUserEnables(['app-server', ...light])).toEqual(['app-server', ...light]);
  // A mochi keeps its skills, as before.
  expect(codexArgs(null, true)).toEqual(['--config', 'features.hooks=false', '--config', 'project_doc_max_bytes=0']);
});

test('antigravity: a tool list goes as enabledTools beside the workflow switch', () => {
  expect(antigravitySessionMeta('1.5.2', mode(antigravity, 'light'))).toEqual({ antigravity: { disabledTools: ['run_workflow'],
    enabledTools: ['run_command', 'view_file', 'create_file', 'edit_file', 'find_file', 'search_directory', 'list_directory'] } });
  expect(antigravitySessionMeta('1.5.2', mode(antigravity, 'neutral'))).toEqual({ antigravity: { disabledTools: ['run_workflow'] } });
  expect(antigravitySessionMeta('1.5.2', mode(antigravity, { tools: ['view_file'] }))?.antigravity.enabledTools).toEqual(['view_file']);
  expect(antigravitySessionMeta('1.5.2', TOOL_FREE_CONTEXT)?.antigravity.enabledTools).toEqual([]);
  expect(antigravitySessionMeta('1.4.1', mode(antigravity, 'neutral'))).toBeUndefined();
  // An older agent would take the thread without the list and start with every tool.
  expect(() => antigravitySessionMeta('1.4.1', mode(antigravity, 'light'))).toThrow('context.tools: Antigravity 1.4.1 cannot start with only some of its tools; that needs 1.4.2 or later');
  expect(() => antigravitySessionMeta(null, TOOL_FREE_CONTEXT)).toThrow('context.tools: Antigravity of an unknown version');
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
  // OpenCode 2 drops an entry without its definition, so the definition comes along.
  expect(JSON.parse(two.env['OPENCODE_CONFIG_CONTENT']!)).toEqual({ mcp: { servers: { ssh: { type: 'local', command: ['ssh-mcp'], disabled: true } } } });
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

test('opencode 1: a mode composes with the config the user names through OPENCODE_CONFIG, OPENCODE_CONFIG_DIR, the inline config and OPENCODE_PERMISSION', () => {
  const { home, project } = userConfig();
  const extra = join(home, 'extra.json');
  writeFileSync(extra, JSON.stringify({ instructions: ['extra.md'], mcp: { fromFile: { type: 'local', command: ['a'] } }, model: 'c/d' }));
  const dir = join(home, 'config-dir');
  mkdirSync(join(dir, 'agents'), { recursive: true });
  writeFileSync(join(dir, 'opencode.json'), JSON.stringify({ instructions: ['dir.md'], mcp: { fromDir: { type: 'local', command: ['b'] } } }));
  const env = { HOME: home, OPENCODE_CONFIG: extra, OPENCODE_CONFIG_DIR: dir, OPENCODE_PERMISSION: '{"webfetch":"allow","bash":"ask"}',
    OPENCODE_CONFIG_CONTENT: JSON.stringify({ instructions: ['inline.md'], mcp: { inline: { type: 'local', command: ['c'] } } }) };
  const context = openCodeContext('opencode', mode(opencode, 'light'), env, project)!;
  const next = context.env;
  // The explicit config and folder are shadowed without their instructions; the rest of them stays.
  expect(next['OPENCODE_CONFIG']).not.toBe(extra);
  expect(JSON.parse(readFileSync(next['OPENCODE_CONFIG']!, 'utf8'))).toEqual({ mcp: { fromFile: { type: 'local', command: ['a'] } }, model: 'c/d' });
  expect(next['OPENCODE_CONFIG_DIR']).not.toBe(dir);
  expect(JSON.parse(readFileSync(join(next['OPENCODE_CONFIG_DIR']!, 'opencode.json'), 'utf8')).instructions).toBeUndefined();
  expect(lstatSync(join(next['OPENCODE_CONFIG_DIR']!, 'agents')).isSymbolicLink()).toBe(true);
  const inline = JSON.parse(next['OPENCODE_CONFIG_CONTENT']!);
  expect(inline.instructions).toBeUndefined();
  expect(Object.keys(inline.mcp).sort()).toEqual(['fromDir', 'fromFile', 'inline', 'ssh']);
  for (const server of Object.values(inline.mcp)) expect(server).toMatchObject({ enabled: false });
  // OPENCODE_PERMISSION merges last, so the tools left out are denied there too.
  expect(JSON.parse(next['OPENCODE_PERMISSION']!)).toMatchObject({ webfetch: 'deny', bash: 'ask', task: 'deny' });
  context.dispose();
  expect(existsSync(next['OPENCODE_CONFIG']!)).toBe(false);
  // Keeping the instructions keeps the user's paths as they are.
  const mcpOnly = openCodeContext('opencode', mode(opencode, { drop: ['mcp'] }), env, project)!;
  expect(mcpOnly.env['OPENCODE_CONFIG']).toBe(extra);
  expect(mcpOnly.env['OPENCODE_CONFIG_DIR']).toBe(dir);
  expect(mcpOnly.env['OPENCODE_PERMISSION']).toBe(env.OPENCODE_PERMISSION);
  mcpOnly.dispose();
});
