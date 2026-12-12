import { expect, test } from 'bun:test';
import { ANTIGRAVITY_LIGHT_TOOLS, contextDropped, LIGHT_TOOLS, OPENCODE_LIGHT_TOOLS, PI_LIGHT_TOOLS, resolveContext } from '@boite/contracts';
import { checkContext, checkContextOn } from '../src/context-mode.ts';

test('a context request resolves to a preset, a custom mode or the whole setup, and is refused by field', () => {
  expect(resolveContext(undefined)).toBeNull();
  expect(resolveContext('full')).toBeNull();
  expect(resolveContext({ preset: 'light', keep: ['hooks'] })).toEqual({ label: 'light', instructions: false, guides: false, mcp: false, hooks: true, tools: [...LIGHT_TOOLS], rules: null });
  // Any change to a preset, rules on the whole setup included, reads as custom.
  expect(resolveContext({ preset: 'light', tools: ['Read'] })?.label).toBe('custom');
  expect(resolveContext({ rules: '  Be brief.  ' })).toMatchObject({ label: 'custom', instructions: true, rules: 'Be brief.' });
  expect(() => resolveContext({ keep: ['mcp'], drop: ['mcp'] })).toThrow('context.keep: mcp is both kept and dropped');
  expect(() => resolveContext({ tools: [] })).toThrow('context.tools: expected a non-empty list');
  expect(() => resolveContext({ rules: 'x'.repeat(4001) })).toThrow('context.rules: 4001 characters; at most 4000');
  expect(() => resolveContext({ memory: false })).toThrow('context.memory: unknown field');
});

test('each provider starts a preset with what it can leave out and records what stayed', () => {
  const codex = { protocol: 'codex-appserver', name: 'Codex' } as const;
  const pi = { protocol: 'pi', name: 'pi' } as const;
  const opencode = { protocol: 'acp', id: 'opencode', name: 'OpenCode' } as const;
  const opencode2 = { protocol: 'acp', id: 'opencode-v2', name: 'OpenCode' } as const;
  const antigravity = { protocol: 'acp', id: 'antigravity', quirks: ['antigravity'], name: 'Antigravity' } as const;
  const grok = { protocol: 'acp', id: 'grok', quirks: ['grok'], name: 'Grok' } as const;
  const base = { guides: false, rules: null };
  expect(checkContext({ protocol: 'claude-sdk', name: 'Claude' }, 'light')).toEqual({ label: 'light', ...base, instructions: false, mcp: false, hooks: true, tools: [...LIGHT_TOOLS] });
  // pi has no switch for its SYSTEM.md, and loads the extensions its launch arguments name even under --no-extensions.
  expect(checkContext(pi, 'light')).toEqual({ label: 'light', ...base, instructions: false, mcp: false, hooks: true, tools: [...PI_LIGHT_TOOLS], partly: ['instructions'] });
  expect(checkContext(pi, 'neutral')).toEqual({ label: 'neutral', ...base, instructions: false, mcp: false, hooks: false, tools: null, partly: ['instructions'] });
  // A descriptor carries its launch arguments in each system's profile.
  const piWithExtension = { ...pi, profiles: { linux: { launch: { args: ['--extension', './rules.ts'] } } } };
  expect(checkContext(piWithExtension, 'neutral')?.partly).toEqual(['instructions', 'hooks']);
  expect(checkContext(pi, { drop: ['hooks'] })).toMatchObject({ hooks: false });
  expect(() => checkContext(piWithExtension, { drop: ['hooks'] })).toThrow('context.hooks: pi keeps the extensions its launch arguments name; on it, drop only guides, mcp');
  expect(() => checkContext(pi, { drop: ['instructions'] })).toThrow('context.instructions: pi keeps its SYSTEM.md; on it, drop only guides, mcp, hooks');
  // Codex keeps its global AGENTS.md and has no tool list: both read as partly left out, its tools as all of them.
  expect(checkContext(codex, 'light')).toEqual({ label: 'light', ...base, instructions: false, mcp: false, hooks: true, tools: null, partly: ['instructions', 'tools'] });
  expect(checkContext(codex, 'neutral')).toEqual({ label: 'neutral', ...base, instructions: false, mcp: false, hooks: false, tools: null, partly: ['instructions'] });
  expect(() => checkContext(codex, { tools: ['Read'] })).toThrow('context.tools: Codex cannot start with only some of its tools');
  // A part the request names itself and the provider leaves out only in part is refused, naming what stays.
  expect(() => checkContext(codex, { drop: ['instructions'] })).toThrow('context.instructions: Codex keeps the global AGENTS.md of its CODEX_HOME; on it, drop only guides, mcp, hooks');
  expect(() => checkContext(codex, { preset: 'light', drop: ['instructions'] })).toThrow('context.instructions');
  // OpenCode's AGENTS.md files have no switch of their own: dropping them would drop the project's servers and plugins too.
  expect(checkContext(opencode, 'light')).toEqual({ label: 'light', ...base, instructions: false, mcp: false, hooks: true, tools: [...OPENCODE_LIGHT_TOOLS], partly: ['instructions'] });
  expect(() => checkContext(opencode, { drop: ['instructions'] })).toThrow('context.instructions: OpenCode keeps its AGENTS.md files and the instructions its config names; on it, drop only guides, mcp, hooks');
  // Keeping one of edit, write and apply_patch keeps the three: OpenCode asks one permission for them.
  expect(checkContext(opencode, { preset: 'neutral', tools: ['read', 'write'] })?.tools).toEqual(['read', 'write', 'edit', 'apply_patch']);
  expect(() => checkContext(opencode, { tools: ['Read'] })).toThrow('context.tools: Read is not a OpenCode tool; expected some of bash, read');
  expect(checkContext(opencode2, 'light')).toEqual({ label: 'light', ...base, instructions: false, mcp: false, hooks: true, tools: null, partly: ['instructions'] });
  expect(() => checkContext(opencode2, { tools: ['read'] })).toThrow('context.tools');
  // Antigravity always reads its workspace rules and runs its hooks; Boite's MCP servers go, its mcp_config.json stays.
  expect(checkContext(antigravity, 'light')).toEqual({ label: 'light', ...base, instructions: true, mcp: false, hooks: true, tools: [...ANTIGRAVITY_LIGHT_TOOLS], partly: ['mcp'] });
  expect(checkContext(antigravity, 'neutral')).toEqual({ label: 'neutral', ...base, instructions: true, mcp: false, hooks: true, tools: null, partly: ['mcp'] });
  expect(() => checkContext(antigravity, { drop: ['instructions'] })).toThrow('context.instructions: Antigravity always starts with its own instruction files; on it, drop only guides');
  expect(() => checkContext(antigravity, { drop: ['mcp'] })).toThrow('context.mcp: Antigravity keeps the servers of its mcp_config.json; on it, drop only guides');
  expect(() => checkContext(antigravity, { preset: 'neutral', drop: ['hooks'] })).toThrow('context.hooks');
  // Its own subagent tool is off in every session, so no tool list can bring it back.
  expect(() => checkContext(antigravity, { tools: ['view_file', 'invoke_subagent'] })).toThrow('context.tools: invoke_subagent is not a Antigravity tool');
  // An agent that leaves out nothing of its own still drops the guides and takes rules.
  expect(checkContext(grok, 'neutral')).toEqual({ label: 'neutral', ...base, instructions: true, mcp: true, hooks: true, tools: null });
  expect(checkContext(grok, { drop: ['guides'], rules: 'Be neutral.' })).toMatchObject({ guides: false, rules: 'Be neutral.' });
  expect(() => checkContext(grok, { drop: ['mcp'] })).toThrow('context.mcp: Grok always starts with its own MCP servers; on it, drop only guides');
  expect(checkContext(grok, { preset: 'neutral', keep: ['guides'] })).toBeNull();
  expect(contextDropped(checkContext(codex, 'light')!)).toEqual(['guides', 'mcp']);
});

test('a thread moving to another provider takes its mode again as that provider honours it', () => {
  const claude = { protocol: 'claude-sdk', name: 'Claude' } as const;
  const pi = { protocol: 'pi', name: 'pi' } as const;
  const codex = { protocol: 'codex-appserver', name: 'Codex' } as const;
  // light's tools become the new agent's own names, never the previous agent's.
  expect(checkContextOn(pi, checkContext(claude, 'light'), 'Claude')?.tools).toEqual([...PI_LIGHT_TOOLS]);
  expect(checkContextOn(pi, checkContext(claude, { preset: 'light', rules: 'Be brief.' }), 'Claude')).toMatchObject({ label: 'light', rules: 'Be brief.', tools: [...PI_LIGHT_TOOLS] });
  // A custom mode keeps its parts; one the new agent keeps in part reads so, one it cannot drop reads kept.
  const custom = checkContext(claude, { drop: ['instructions', 'hooks'], rules: 'Be brief.' });
  expect(checkContextOn(codex, custom, 'Claude')).toEqual({ label: 'custom', instructions: false, guides: true, mcp: true, hooks: false, tools: null, rules: 'Be brief.', partly: ['instructions'] });
  expect(checkContextOn({ protocol: 'acp', id: 'grok', quirks: ['grok'], name: 'Grok' }, custom, 'Claude')).toMatchObject({ instructions: true, hooks: true, rules: 'Be brief.' });
  // An explicit tool list names the previous agent's tools.
  expect(() => checkContextOn(pi, checkContext(claude, { tools: ['Read'] }), 'Claude')).toThrow("context.tools: this thread's tool list names Claude's tools");
  expect(checkContextOn(pi, null, 'Claude')).toBeNull();
});
