import { afterEach, beforeEach, expect, test } from 'bun:test';
import { DEFAULT_DELEGATION_CONFIG, type AgentProfile, type AgentRuntimeConfig, type ModelInfo } from '@boite/contracts';
import { checkConfig } from '../src/delegation/children.ts';
import { scripted } from './agent-fixture.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';

let h: TestCore;
let client: Awaited<ReturnType<TestCore['connect']>>;
let agent: AgentProfile;
let config: AgentRuntimeConfig;
let approvedModels: ModelInfo[];

beforeEach(async () => {
  h = await startTestCore();
  client = await h.connect();
  h.core.workforce.setLimits({ paused: true });
  const provider = h.core.providers.require('echo');
  const original = provider.models[0]!;
  provider.models = [
    { ...original, effort: { levels: [{ id: 'high', label: 'High' }] } },
    { id: 'old-helper', name: 'Old helper' },
  ];
  const account = (await client.call('accounts.list', {})).find(a => a.providerId === 'echo')!;
  agent = await client.call('agents.profile.save', { value: {
    name: 'Ada', domain: '', instructions: '', avatar: '', status: 'active',
    selection: { providerId: 'echo', accountId: account.id, model: 'echo', effort: 'high', permissionMode: 'default' },
  } });
  config = {
    defaultRoute: agent.selection,
    allowedRoutes: [{ ...agent.selection, model: 'echo', id: 'main', name: 'Main' }],
    subagents: { enabled: true, paused: false, profiles: [{
      providerId: 'echo', accountId: account.id, model: 'old-helper', effort: null, id: 'helper', name: 'Helper',
    }] },
    autoMemory: false, dailyBudgetUsd: null,
  };
  agent = await client.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: agent.revision, config });
  approvedModels = provider.models;
  // The provider's next catalog replaces both previously approved model IDs.
  provider.models = [{ id: 'current', name: 'Current', default: true }];
});
afterEach(async () => { await h?.stop(); });

const save = (value: AgentRuntimeConfig) => client.call('agents.runtime.configure', {
  agentId: agent.id, expectedRevision: agent.revision, config: value,
});

test('a reordered selection allows renaming a mochi whose old model policy now excludes it', async () => {
  h.core.journal.setSetting(`agents:runtime:${agent.id}`, { ...config, allowedRoutes: [] });
  const selection = { permissionMode: agent.selection.permissionMode, effort: agent.selection.effort,
    model: agent.selection.model, accountId: agent.selection.accountId, providerId: agent.selection.providerId };
  const edit = (value: AgentProfile['selection']) => client.call('agents.profile.save', {
    id: agent.id, expectedRevision: agent.revision, value: { ...agent, name: 'Renamed', selection: value },
  });
  agent = await edit(selection);
  expect(agent.name).toBe('Renamed');
  expect(agent.selection).toEqual(selection);
  expect((await edit({ ...selection, model: 'current', effort: null }).catch(error => error)).message).toContain('must be allowed');
});

test('runtime settings keep approved models and effort after the provider replaces its catalog', async () => {
  const provider = h.core.providers.require('echo');
  const currentModels = provider.models;
  provider.models = approvedModels;
  const threadId = h.core.workforce.sessionOf(agent.id)!.threadId;
  // Echo would stream the whole mochi context back, 100 pieces on as many timers: over a second on a Windows runner.
  const driver = scripted(() => ({ text: 'Hello' }));
  try {
    await client.call('turns.start', { threadId, prompt: 'Hello' });
    await waitFor(() => h.core.journal.listTurns(threadId).some(turn => turn.status === 'done'));
  } finally {
    driver.restore();
  }
  provider.models = currentModels;
  config.defaultRoute = { ...agent.selection, permissionMode: 'yolo' };
  agent = await save(config);
  expect(agent.selection).toMatchObject({ model: 'echo', effort: 'high', permissionMode: 'yolo' });
  let stored = await client.call('agents.runtime.get', { agentId: agent.id });
  expect(stored.allowedRoutes[0]).toMatchObject({ id: 'main', model: 'echo', effort: 'high' });
  expect(stored.subagents.profiles).toEqual(config.subagents.profiles);

  // Picking a listed replacement keeps the other approved routes intact.
  config = { ...stored, defaultRoute: { ...agent.selection, model: 'current', effort: null } };
  config.allowedRoutes.push({ ...config.defaultRoute, model: 'current', id: 'current', name: 'Current' });
  agent = await save(config);
  stored = await client.call('agents.runtime.get', { agentId: agent.id });
  expect(stored.defaultRoute).toMatchObject({ model: 'current', effort: null });
  expect(stored.allowedRoutes.map(route => route.model)).toEqual(['echo', 'current']);
  expect(stored.subagents.profiles[0]?.model).toBe('old-helper');
});

test('changed models, efforts and newly added routes still require the current catalog', async () => {
  const attempts: AgentRuntimeConfig[] = [
    { ...config, defaultRoute: { ...agent.selection, model: 'unknown' } },
    { ...config, defaultRoute: { ...agent.selection, effort: 'max' } },
    { ...config, allowedRoutes: [{ ...config.allowedRoutes[0]!, model: 'unknown' }] },
    { ...config, allowedRoutes: [...config.allowedRoutes, { ...config.allowedRoutes[0]!, id: 'added' }] },
    { ...config, subagents: { ...config.subagents, profiles: [{ ...config.subagents.profiles[0]!, model: 'unknown' }] } },
    { ...config, subagents: { ...config.subagents, profiles: [{ ...config.subagents.profiles[0]!, effort: 'max' }] } },
  ];
  for (const attempt of attempts) {
    const error = await save(attempt).catch(error => error);
    expect(error.message).toMatch(/does not offer this (model|reasoning effort)/);
    expect((await client.call('agents.runtime.get', { agentId: agent.id })).defaultRoute).toEqual(agent.selection);
  }
  // A previously approved choice never bypasses a withdrawn account grant.
  await client.call('agents.accounts.set', { grants: [{ accountId: agent.selection.accountId, agentIds: [] }] });
  const error = await save(config).catch(error => error);
  expect(error.message).toContain('account is not granted');
});

test("a pick outside a mochi's routes is refused by name, and a turn on one says why it failed", async () => {
  h.core.providers.require('echo').models = approvedModels;
  const threadId = h.core.workforce.sessionOf(agent.id)!.threadId;
  const error = await client.call('threads.update', { threadId, model: 'old-helper' }).catch(error => error);
  expect(error.message).toContain('Ada runs only on the models its settings allow');
  expect(h.core.journal.getThread(threadId)!.model).toBe('echo');

  // A route the owner withdrew under a thread: the turn fails before its agent starts, and the chat holds the reason.
  h.core.threads.update({ threadId, model: 'old-helper' });
  const turn = await client.call('turns.start', { threadId, prompt: 'Hello' });
  await waitFor(() => h.core.journal.getTurn(turn.id)?.status === 'error');
  const parts = [...h.core.journal.walkTurnMessages(threadId, turn.id, { blobs: false })].flatMap(message => message.parts);
  expect(parts).toContainEqual({ type: 'error', message: 'Ada is not allowed to use echo/old-helper; its owner chooses its models and accounts in its settings' });

  // The same for a failure inside the attempt, before its driver streamed anything.
  h.core.threads.update({ threadId, model: 'echo' });
  const checkpoints = h.core.threads.codeCheckpoints;
  const begin = checkpoints.begin;
  checkpoints.begin = () => { throw new Error('checkpoint preparation failed'); };
  try {
    const failed = await client.call('turns.start', { threadId, prompt: 'Again' });
    await waitFor(() => h.core.journal.getTurn(failed.id)?.status === 'error');
    const said = [...h.core.journal.walkTurnMessages(threadId, failed.id, { blobs: false })].flatMap(message => message.parts);
    expect(said.filter(part => part.type === 'error')).toEqual([{ type: 'error', message: 'checkpoint preparation failed' }]);
  } finally {
    checkpoints.begin = begin;
  }
});

test("a mochi's child inherits the conversation even with an old saved subagent override", async () => {
  const threadId = h.core.workforce.sessionOf(agent.id)!.threadId;
  const accountId = agent.selection.accountId;
  h.core.journal.setSetting('delegation-default-route', { providerId: 'echo', accountId, model: 'old-helper', effort: null });
  expect(h.core.delegation.resolve(threadId, { profileId: null })).toMatchObject({ id: 'conversation', model: 'echo' });
  expect(h.core.delegation.get(threadId)).not.toHaveProperty('defaultRoute');
  // The built-in id cannot name a profile, whose source would read as the owner's default.
  const profile = { id: 'owner-default', name: 'Mine', providerId: 'echo', accountId, model: 'old-helper', effort: null };
  expect(() => checkConfig(h.core, { ...DEFAULT_DELEGATION_CONFIG, enabled: true, profiles: [profile] })).toThrow('profile.id: owner-default');
});
