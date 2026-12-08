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
  expect(overUserEnables(['--enable', 'image_generation', '--enable=plugins', '--enable', 'goals', 'app-server'], light)).toEqual(
    ['--enable', 'image_generation', '--enable=plugins', '--enable', 'goals', 'app-server', ...light, '--disable', 'image_generation', '--disable', 'plugins']);
  expect(overUserEnables(['app-server'], light)).toEqual(['app-server', ...light]);
  // The user's own `features.goals=false` beside `--enable goals` is theirs to settle: Boite does not turn goals off.
  const own = ['--config', 'features.goals=false', '--enable', 'goals', 'app-server'];
  expect(overUserEnables(own, [])).toEqual(own);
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
  mkdirSync(join(project, '.git'), { recursive: true });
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
  expect(inline.mcp).toEqual({ ssh: { type: 'local', command: ['ssh-mcp'], enabled: false } });
  // A key of its own after every other: OpenCode's last matching rule wins, and a merge keeps a key where it first came.
  expect(inline.permission).toEqual({ 'list*': 'deny', 'task*': 'deny', 'webfetch*': 'deny', 'websearch*': 'deny', 'codesearch*': 'deny', 'todowrite*': 'deny', 'todoread*': 'deny', 'skill*': 'deny', 'lsp*': 'deny', 'question*': 'deny' });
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
  expect(JSON.parse(mcpOnly.env['OPENCODE_CONFIG_CONTENT']!)).toEqual({ mcp: { ssh: { type: 'local', command: ['ssh-mcp'], enabled: false }, db: { type: 'remote', url: 'http://localhost', enabled: false } } });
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
  expect(JSON.parse(next['OPENCODE_PERMISSION']!)).toMatchObject({ webfetch: 'allow', bash: 'ask', 'webfetch*': 'deny', 'task*': 'deny' });
  context.dispose();
  expect(existsSync(next['OPENCODE_CONFIG']!)).toBe(false);
  // Keeping the instructions keeps the user's paths as they are.
  const mcpOnly = openCodeContext('opencode', mode(opencode, { drop: ['mcp'] }), env, project)!;
  expect(mcpOnly.env['OPENCODE_CONFIG']).toBe(extra);
  expect(mcpOnly.env['OPENCODE_CONFIG_DIR']).toBe(dir);
  expect(mcpOnly.env['OPENCODE_PERMISSION']).toBe(env.OPENCODE_PERMISSION);
  mcpOnly.dispose();
});

test('opencode 1: every config OpenCode reads names its servers, agents and permissions, whatever its place or syntax', () => {
  const { home, project } = userConfig();
  const server = (command: string) => ({ type: 'local', command: [command] });
  // A config in a parent of the folder, up to the repository root, and in each .opencode folder on the way.
  const cwd = join(project, 'packages', 'app');
  mkdirSync(join(project, '.opencode', 'agents', 'review'), { recursive: true });
  mkdirSync(cwd, { recursive: true });
  writeFileSync(join(project, '.opencode', 'opencode.jsonc'), JSON.stringify({ mcp: { dotted: server('d') } }));
  writeFileSync(join(project, 'packages', 'opencode.json'), JSON.stringify({ mcp: { parent: server('p') } }));
  writeFileSync(join(project, '.opencode', 'agents', 'review', 'strict.md'), '---\ndescription: strict\n---\nReview.');
  // ~/.opencode loads even without the project config, its instructions and skills with it.
  mkdirSync(join(home, '.opencode', 'skills', 'deploy'), { recursive: true });
  mkdirSync(join(home, '.opencode', 'bin'));
  writeFileSync(join(home, '.opencode', 'opencode.json'), JSON.stringify({ instructions: ['home.md'], mcp: { homeDot: server('h') },
    agent: { rev: { permission: 'allow' }, build: { permission: { webfetch: 'allow', '*': 'allow' } } } }));
  writeFileSync(join(home, 'prompt.txt'), 'Be brief.');
  // {file:} is read beside the config that names it.
  const extra = join(home, 'extra.json');
  writeFileSync(extra, JSON.stringify({ instructions: ['extra.md'], agent: { plan: { prompt: '{file:./prompt.txt}' } }, mcp: { tokened: { ...server('t'), environment: { KEY: '{file:./prompt.txt}' } } } }));
  // OpenCode reads its inline config as JSONC.
  const env = { HOME: home, OPENCODE_CONFIG: extra, OPENCODE_PERMISSION: '{"webfetch":"allow","*":"allow"}',
    OPENCODE_CONFIG_CONTENT: '{ // mine\n "mcp": { "inline": { "type": "local", "command": ["i"] }, }, }' };

  const kept = openCodeContext('opencode', mode(opencode, { drop: ['mcp'] }), env, cwd)!;
  const servers = JSON.parse(kept.env['OPENCODE_CONFIG_CONTENT']!).mcp;
  expect(Object.keys(servers).sort()).toEqual(['db', 'dotted', 'homeDot', 'inline', 'parent', 'ssh', 'tokened']);
  for (const definition of Object.values(servers)) expect(definition).toMatchObject({ enabled: false });
  // A definition copied away from its file still reads the file beside it.
  expect(servers.tokened.environment.KEY).toBe(`{file:${join(home, 'prompt.txt').replaceAll('\\', '/')}}`);
  kept.dispose();

  const light = openCodeContext('opencode', mode(opencode, 'light'), env, cwd)!;
  const next = light.env;
  // The parent and .opencode configs do not load without instructions; ~/.opencode does, so it is shadowed.
  expect(Object.keys(JSON.parse(next['OPENCODE_CONFIG_CONTENT']!).mcp).sort()).toEqual(['homeDot', 'inline', 'ssh', 'tokened']);
  const dotHome = join(next['OPENCODE_TEST_HOME']!, '.opencode');
  expect(JSON.parse(readFileSync(join(dotHome, 'opencode.json'), 'utf8')).instructions).toBeUndefined();
  expect(existsSync(join(dotHome, 'skills'))).toBe(false);
  expect(lstatSync(join(dotHome, 'bin')).isSymbolicLink()).toBe(true);
  expect(JSON.parse(readFileSync(next['OPENCODE_CONFIG']!, 'utf8')).agent.plan.prompt).toBe(`{file:${join(home, 'prompt.txt').replaceAll('\\', '/')}}`);
  // Each agent the configs name gets the denials after its own rules; a permission given as one action stays that action.
  const inline = JSON.parse(next['OPENCODE_CONFIG_CONTENT']!);
  expect(Object.keys(inline.agent).sort()).toEqual(['build', 'plan', 'rev']);
  expect(inline.agent.rev.permission).toMatchObject({ '*': 'allow', 'webfetch*': 'deny' });
  expect(inline.agent.build.permission).toEqual(inline.permission);
  const permission = JSON.parse(next['OPENCODE_PERMISSION']!);
  expect(Object.keys(permission).slice(0, 2)).toEqual(['webfetch', '*']);
  expect(permission['webfetch*']).toBe('deny');
  light.dispose();

  // With the instructions kept, the markdown agents of the project's .opencode folder are named too.
  const tools = openCodeContext('opencode', mode(opencode, { tools: ['read'] }), env, cwd)!;
  expect(Object.keys(JSON.parse(tools.env['OPENCODE_CONFIG_CONTENT']!).agent).sort()).toEqual(['build', 'plan', 'rev', 'review/strict']);
  expect(tools.env['OPENCODE_TEST_HOME']).toBeUndefined();
  tools.dispose();
});
