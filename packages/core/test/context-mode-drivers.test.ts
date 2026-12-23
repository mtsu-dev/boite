import { afterEach, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { resolveContextFor, TOOL_FREE_CONTEXT, type ThreadContextMode } from '@boite/contracts';
import { openCodeContext } from '../src/drivers/acp/opencode-context.ts';
import { antigravitySessionMeta } from '../src/drivers/antigravity.ts';
import { contextArgs as codexArgs, contextConfig as codexConfig, NO_PLUGINS, overUserEnables } from '../src/drivers/codex/protocol.ts';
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
  // Its shell and hooks stay: only protected execution turns the shell off.
  expect(codexConfig(mode(codex, 'light'))).toEqual({ project_doc_max_bytes: 0, 'skills.include_instructions': false, 'features.skip_host_skill_discovery': true,
    web_search: 'disabled', 'features.browser_use': false, 'features.browser_use_external': false, 'features.computer_use': false, 'features.in_app_browser': false,
    'features.image_generation': false, 'features.view_image': false, 'features.memories': false });
  expect(codexConfig(mode(codex, 'neutral'))).toEqual({ 'features.hooks': false, project_doc_max_bytes: 0, 'skills.include_instructions': false, 'features.skip_host_skill_discovery': true });
  expect(codexConfig(mode(codex, { drop: ['hooks'] }))).toEqual({ 'features.hooks': false });
  // The app-server reads these two outside any thread, so they stay on its command line.
  const light = codexArgs(mode(codex, 'light'));
  expect(light).toEqual([...NO_PLUGINS, '--config', 'skills.bundled.enabled=false']);
  expect(codexArgs(mode(codex, { drop: ['hooks'] }))).toEqual([]);
  // codex 0.174.0 applies --enable after every --config whatever their order; only --disable beats it.
  expect(overUserEnables(['--enable', 'image_generation', '--enable=plugins', '--enable', 'goals', 'app-server'], light)).toEqual(
    ['--enable', 'image_generation', '--enable=plugins', '--enable', 'goals', 'app-server', ...light, '--disable', 'plugins']);
  expect(overUserEnables(['app-server'], light)).toEqual(['app-server', ...light]);
  // The user's own `features.goals=false` beside `--enable goals` is theirs to settle: Boite does not turn goals off.
  const own = ['--config', 'features.goals=false', '--enable', 'goals', 'app-server'];
  expect(overUserEnables(own, [])).toEqual(own);
  // A mochi keeps its skills, as before.
  expect(codexConfig(null, true)).toEqual({ 'features.hooks': false, project_doc_max_bytes: 0 });
});

test('antigravity: a tool list goes as enabledTools beside the workflow switch', () => {
  expect(antigravitySessionMeta('1.5.2', mode(antigravity, 'light'))).toEqual({ antigravity: { disabledTools: ['run_workflow', 'invoke_subagent'],
    enabledTools: ['run_command', 'view_file', 'create_file', 'edit_file', 'find_file', 'search_directory', 'list_directory'] } });
  expect(antigravitySessionMeta('1.5.2', mode(antigravity, 'neutral'))).toEqual({ antigravity: { disabledTools: ['run_workflow', 'invoke_subagent'] } });
  expect(antigravitySessionMeta('1.5.2', mode(antigravity, { tools: ['view_file'] }))?.antigravity.enabledTools).toEqual(['view_file']);
  expect(antigravitySessionMeta('1.5.2', TOOL_FREE_CONTEXT)?.antigravity.enabledTools).toEqual([]);
  expect(antigravitySessionMeta('1.4.1', mode(antigravity, 'neutral'))).toBeUndefined();
  // An older agent would take the thread without the list and start with every tool.
  expect(() => antigravitySessionMeta('1.4.1', mode(antigravity, 'light'))).toThrow('context.tools: Antigravity 1.4.1 cannot start with only some of its tools; that needs 1.4.2 or later');
  expect(() => antigravitySessionMeta(null, TOOL_FREE_CONTEXT)).toThrow('context.tools: Antigravity of an unknown version');
});

const server = (command: string) => ({ type: 'local', command: [command] });

function userConfig(): { home: string; config: string; project: string } {
  const home = mkdtempSync(join(tmpdir(), 'boite-oc-context-'));
  dirs.push(home);
  const config = join(home, '.config');
  mkdirSync(join(config, 'opencode'), { recursive: true });
  writeFileSync(join(config, 'opencode', 'opencode.jsonc'), '{ // comment\n "instructions": ["~/rules.md"], "model": "a/b", "mcp": { "ssh": { "type": "local", "command": ["ssh-mcp"] } } }');
  // OpenCode 2's own config home, which a version 1 process never reads.
  mkdirSync(join(config, 'opencode-v2', 'opencode'), { recursive: true });
  writeFileSync(join(config, 'opencode-v2', 'opencode', 'opencode.json'), JSON.stringify({ mcp: { servers: { second: server('v2') } } }));
  const project = join(home, 'project');
  mkdirSync(join(project, '.git'), { recursive: true });
  // Version 1 takes `servers` as one more server's name; version 2 reads its servers there.
  writeFileSync(join(project, 'opencode.json'), JSON.stringify({ mcp: { db: { type: 'remote', url: 'http://localhost' }, servers: { type: 'local', command: ['srv'] } } }));
  return { home, config, project };
}

const LIGHT_DENIALS = { 'list*': 'deny', 'task*': 'deny', 'webfetch*': 'deny', 'websearch*': 'deny', 'codesearch*': 'deny', 'todowrite*': 'deny', 'todoread*': 'deny', 'skill*': 'deny', 'lsp*': 'deny', 'question*': 'deny' };

test('opencode 1: light keeps every config, turns each version 1 server off by name and denies the tools it leaves out', () => {
  const { home, project } = userConfig();
  const context = openCodeContext('opencode', mode(opencode, 'light'), { HOME: home, OPENCODE_CONFIG_CONTENT: '{"model":"x/y"}' }, project)!;
  const env = context.env;
  expect(env).toMatchObject({ OPENCODE_DISABLE_CLAUDE_CODE: '1', OPENCODE_DISABLE_EXTERNAL_SKILLS: '1' });
  // OPENCODE_DISABLE_PROJECT_CONFIG would drop the project's servers, plugins and models too; the config home is the user's own.
  for (const name of ['OPENCODE_DISABLE_PROJECT_CONFIG', 'XDG_CONFIG_HOME', 'OPENCODE_TEST_HOME', 'OPENCODE_CONFIG', 'OPENCODE_PURE']) expect(env[name]).toBeUndefined();
  const inline = JSON.parse(env['OPENCODE_CONFIG_CONTENT']!);
  expect(inline.model).toBe('x/y');
  expect(inline.mcp).toEqual({ ssh: { enabled: false }, db: { enabled: false }, servers: { enabled: false } });
  expect(inline.permission).toEqual(LIGHT_DENIALS);
  context.dispose();
});

test('opencode 2: servers come from mcp.servers of the config home its own XDG_CONFIG_HOME names, each beside its definition', () => {
  const { home, config, project } = userConfig();
  writeFileSync(join(project, 'opencode.json'), JSON.stringify({ mcp: { db: server('v1'), servers: { pdb: { type: 'remote', url: 'http://localhost' } } } }));
  const env = { HOME: home, XDG_CONFIG_HOME: join(config, 'opencode-v2') };
  const two = openCodeContext('opencode-v2', mode(opencode2, 'light'), env, project)!;
  // OpenCode 2 drops an entry without its definition, so the definition comes along.
  expect(JSON.parse(two.env['OPENCODE_CONFIG_CONTENT']!)).toEqual({ mcp: { servers: { second: { ...server('v2'), disabled: true }, pdb: { type: 'remote', url: 'http://localhost', disabled: true } } } });
  expect(two.env['XDG_CONFIG_HOME']).toBe(env.XDG_CONFIG_HOME);
  two.dispose();
  const neutral = openCodeContext('opencode-v2', mode(opencode2, 'neutral'), env, project)!;
  // OpenCode 2's providers and model list are built-in plugins: `-*` alone leaves it no model.
  expect(JSON.parse(neutral.env['OPENCODE_CONFIG_CONTENT']!).plugins).toEqual(['-*', 'opencode.*']);
  expect(neutral.env['OPENCODE_PURE']).toBeUndefined();
  const one = openCodeContext('opencode', mode(opencode, 'neutral'), { HOME: home }, project)!;
  expect(one.env).toMatchObject({ OPENCODE_PURE: '1', OPENCODE_DISABLE_DEFAULT_PLUGINS: '1' });
  expect(JSON.parse(one.env['OPENCODE_CONFIG_CONTENT']!).permission).toBeUndefined();
  expect(openCodeContext('opencode', null, { HOME: home }, project)).toBeNull();
});

test('opencode 1: every config OpenCode reads names its servers and agents, and each denial takes a key no config uses', () => {
  const { home, config, project } = userConfig();
  const cwd = join(project, 'packages', 'app');
  mkdirSync(join(project, '.opencode', 'agents', 'review'), { recursive: true });
  mkdirSync(cwd, { recursive: true });
  // A config in a parent of the folder, up to the repository root, and in each .opencode folder on the way.
  writeFileSync(join(project, '.opencode', 'opencode.jsonc'), JSON.stringify({ mcp: { dotted: server('d') } }));
  writeFileSync(join(project, 'packages', 'opencode.json'), JSON.stringify({ mcp: { parent: server('p') } }));
  writeFileSync(join(project, '.opencode', 'agents', 'review', 'strict.md'), '---\ndescription: strict\npermission:\n  "*": allow\n---\nReview.');
  // A user's own `webfetch*` before `*` would keep its place in a merge, so the denial takes `webfetch**`.
  writeFileSync(join(config, 'opencode', 'opencode.jsonc'), JSON.stringify({ permission: { 'webfetch*': 'allow', '*': 'allow' } }));
  mkdirSync(join(home, '.opencode'));
  writeFileSync(join(home, '.opencode', 'opencode.json'), JSON.stringify({ mcp: { homeDot: server('h') }, agent: { rev: { permission: 'allow' }, build: { permission: { webfetch: 'allow', '*': 'allow' } } } }));
  const extra = join(home, 'extra.json');
  writeFileSync(extra, JSON.stringify({ agent: { plan: { prompt: 'p' } }, mcp: { fromFile: server('a') } }));
  const dir = join(home, 'config-dir');
  mkdirSync(dir);
  writeFileSync(join(dir, 'opencode.json'), JSON.stringify({ mcp: { fromDir: server('b') } }));
  // OpenCode reads its inline config as JSONC.
  const env = { HOME: home, OPENCODE_CONFIG: extra, OPENCODE_CONFIG_DIR: dir, OPENCODE_PERMISSION: '{"webfetch":"allow","*":"allow"}',
    OPENCODE_CONFIG_CONTENT: '{ // mine\n "mcp": { "inline": { "type": "local", "command": ["i"] }, }, }' };

  const light = openCodeContext('opencode', mode(opencode, 'light'), env, cwd)!;
  const inline = JSON.parse(light.env['OPENCODE_CONFIG_CONTENT']!);
  expect(Object.keys(inline.mcp).sort()).toEqual(['db', 'dotted', 'fromDir', 'fromFile', 'homeDot', 'inline', 'parent', 'servers']);
  expect(inline.mcp.inline).toEqual({ ...server('i'), enabled: false });
  expect(inline.permission['webfetch**']).toBe('deny');
  expect(inline.permission['webfetch*']).toBeUndefined();
  // Each agent the configs or a markdown file name gets the denials after its own rules; one action alone stays that action.
  expect(Object.keys(inline.agent).sort()).toEqual(['build', 'plan', 'rev', 'review/strict']);
  expect(inline.agent.rev.permission).toMatchObject({ '*': 'allow', 'webfetch**': 'deny' });
  expect(inline.agent.build.permission).toEqual(inline.permission);
  const permission = JSON.parse(light.env['OPENCODE_PERMISSION']!);
  expect(Object.keys(permission).slice(0, 2)).toEqual(['webfetch', '*']);
  expect(permission['webfetch**']).toBe('deny');
  expect(light.env['OPENCODE_CONFIG']).toBe(extra);
  expect(light.env['OPENCODE_CONFIG_DIR']).toBe(dir);
  light.dispose();
});
