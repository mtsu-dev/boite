import { expect, test } from 'bun:test';
import { ANTIGRAVITY_LIGHT_TOOLS, contextDropped, LIGHT_TOOLS, OPENCODE_LIGHT_TOOLS, PI_LIGHT_TOOLS, resolveContext } from '@boite/contracts';
import { checkContext } from '../src/context-mode.ts';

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
  expect(checkContext(pi, 'light')).toEqual({ label: 'light', ...base, instructions: false, mcp: false, hooks: true, tools: [...PI_LIGHT_TOOLS] });
  expect(checkContext(pi, 'neutral')).toEqual({ label: 'neutral', ...base, instructions: false, mcp: false, hooks: false, tools: null });
  // Codex keeps its global AGENTS.md and has no tool list: both read as partly left out, its tools as all of them.
  expect(checkContext(codex, 'light')).toEqual({ label: 'light', ...base, instructions: false, mcp: false, hooks: true, tools: null, partly: ['instructions', 'tools'] });
  expect(checkContext(codex, 'neutral')).toEqual({ label: 'neutral', ...base, instructions: false, mcp: false, hooks: false, tools: null, partly: ['instructions'] });
  expect(() => checkContext(codex, { tools: ['Read'] })).toThrow('context.tools: Codex cannot start with only some of its tools');
  expect(checkContext(opencode, 'light')).toEqual({ label: 'light', ...base, instructions: false, mcp: false, hooks: true, tools: [...OPENCODE_LIGHT_TOOLS] });
  // Keeping one of edit, write and apply_patch keeps the three: OpenCode asks one permission for them.
  expect(checkContext(opencode, { preset: 'neutral', tools: ['read', 'write'] })?.tools).toEqual(['read', 'write', 'edit', 'apply_patch']);
  expect(() => checkContext(opencode, { tools: ['Read'] })).toThrow('context.tools: Read is not a OpenCode tool; expected some of bash, read');
  expect(checkContext(opencode2, 'light')).toEqual({ label: 'light', ...base, instructions: false, mcp: false, hooks: true, tools: null });
  expect(() => checkContext(opencode2, { tools: ['read'] })).toThrow('context.tools');
  // Antigravity always reads its workspace rules and runs its hooks; Boite's MCP servers go, its mcp_config.json stays.
  expect(checkContext(antigravity, 'light')).toEqual({ label: 'light', ...base, instructions: true, mcp: false, hooks: true, tools: [...ANTIGRAVITY_LIGHT_TOOLS], partly: ['mcp'] });
  expect(checkContext(antigravity, 'neutral')).toEqual({ label: 'neutral', ...base, instructions: true, mcp: false, hooks: true, tools: null, partly: ['mcp'] });
  expect(() => checkContext(antigravity, { drop: ['instructions'] })).toThrow('context.instructions: Antigravity always starts with its own instruction files; on it, drop only guides, mcp');
  expect(() => checkContext(antigravity, { preset: 'neutral', drop: ['hooks'] })).toThrow('context.hooks');
  // An agent that leaves out nothing of its own still drops the guides and takes rules.
  expect(checkContext(grok, 'neutral')).toEqual({ label: 'neutral', ...base, instructions: true, mcp: true, hooks: true, tools: null });
  expect(checkContext(grok, { drop: ['guides'], rules: 'Be neutral.' })).toMatchObject({ guides: false, rules: 'Be neutral.' });
  expect(() => checkContext(grok, { drop: ['mcp'] })).toThrow('context.mcp: Grok always starts with its own MCP servers; on it, drop only guides');
  expect(checkContext(grok, { preset: 'neutral', keep: ['guides'] })).toBeNull();
  expect(contextDropped(checkContext(codex, 'light')!)).toEqual(['guides', 'mcp']);
});
