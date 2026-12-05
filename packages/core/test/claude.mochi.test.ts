import { expect, test } from 'bun:test';
import type { Options } from '@anthropic-ai/claude-agent-sdk';
import { OWN_ROUTE } from '../src/agent-guide.ts';
import { makeAgent } from './agent-fixture.ts';
import { waitFor } from './harness.ts';
import { answerEach, calls, claudeThread, harness, runTurn, scripted, useClaudeHarness } from './fixtures/claude-query.ts';

useClaudeHarness();

function appended(options: Options): string {
  const prompt = options.systemPrompt;
  return typeof prompt === 'object' && prompt !== null && !Array.isArray(prompt) && 'append' in prompt ? prompt.append ?? '' : '';
}

/** What a mochi's turn leaves out of the user's own setup (`docs/internals/mochis.md#its-brain-and-nothing-else`). */
const LEFT_OUT = { claudeMdExcludes: ['**'], disableAllHooks: true, outputStyle: 'default' };

function keepsTheUsersSetup(options: Options): void {
  for (const key of Object.keys(LEFT_OUT)) expect(options.settings).not.toHaveProperty(key);
  expect(options).not.toHaveProperty('skills');
}

test('a mochi\'s Claude turn reads no CLAUDE.md, hook, skill or output style of the user\'s and keeps its account and permissions; a thread and the mochi\'s own child keep them all', async () => {
  harness.core.journal.setSetting('brain', { path: null, enabled: false, boiteGuide: true });
  const client = await harness.connect();
  const threadId = await claudeThread(client);
  const { accountId } = harness.core.threads.require(threadId);
  scripted(() => {}, answerEach('sess-mochi'));
  expect(await runTurn(client, threadId, 'hello')).toBe('done');
  const plain = calls[0]!.options;
  keepsTheUsersSetup(plain);
  expect(appended(plain)).toContain('boite where');

  const mochi = async (name: string) => {
    const before = calls.length;
    const made = await makeAgent(harness, client, { name, selection: { providerId: 'claude', accountId, model: null, effort: null, permissionMode: 'default' } });
    const own = () => calls.slice(before).find(call => call.prompts[0]?.includes('Boite: who you are, as a mochi.'));
    await waitFor(() => own() !== undefined, 10000);
    return { ...made, options: own()!.options };
  };
  const ada = await mochi('Ada');
  expect(ada.options.settings).toMatchObject({ ...LEFT_OUT, autoMemoryEnabled: false });
  expect(ada.options.skills).toEqual([]);
  // The settings files still load for what is not instructions: permissions, deny rules, environment, sandbox.
  expect(ada.options.settingSources).toEqual(['user', 'project', 'local']);
  expect(ada.options.permissionMode).toBe('default');
  expect(ada.options).not.toHaveProperty('strictMcpConfig');
  // The same account: its login and configuration folder.
  expect(ada.options.env?.['CLAUDE_CONFIG_DIR']).toBeDefined();
  expect(ada.options.env?.['CLAUDE_CONFIG_DIR']).toBe(plain.env?.['CLAUDE_CONFIG_DIR']);
  // Boite's own guards still run.
  expect(ada.options.canUseTool).toBeFunction();
  expect(Object.keys(ada.options.hooks ?? {})).toEqual(expect.arrayContaining(['PreToolUse', 'PostToolUse', 'Stop']));
  // Its own prompt on Claude Code's, the same for every mochi.
  expect(ada.options.systemPrompt).toMatchObject({ type: 'preset', preset: 'claude_code', excludeDynamicSections: true });
  expect(appended(ada.options)).toStartWith('# Mochi\n');
  expect(appended(ada.options)).toContain(OWN_ROUTE);
  expect(appended(ada.options)).not.toContain('boite where');
  const bea = await mochi('Bea');
  expect(appended(bea.options)).toBe(appended(ada.options));
  expect(bea.options.settings).toMatchObject(LEFT_OUT);

  // A child the mochi delegates to is an ordinary thread.
  const runtime = await client.call('agents.runtime.get', { agentId: ada.agent.id });
  await client.call('agents.runtime.configure', { agentId: ada.agent.id, expectedRevision: ada.agent.revision, config: { ...runtime, subagents: { ...runtime.subagents, enabled: true } } });
  const parent = harness.core.threads.require(ada.threadId);
  const child = harness.core.delegation.createChild(parent, { id: 'child', name: 'Child', providerId: 'claude', accountId, model: parent.model, effort: null }, 'Child', () => {});
  const before = calls.length;
  harness.core.threads.startTurn(child, 'Count the lines of README.md');
  const own = () => calls.slice(before).find(call => call.prompts[0]?.includes('Count the lines of README.md'));
  await waitFor(() => own() !== undefined, 10000);
  keepsTheUsersSetup(own()!.options);
});
