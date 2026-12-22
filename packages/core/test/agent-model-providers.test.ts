import { afterEach, beforeEach, expect, test } from 'bun:test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { connect, type CoreClient } from '../src/client.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnResult } from '../src/drivers/types.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

let h: TestCore, owner: CoreClient, agent: CoreClient, threadId: string, echoAccount: string, restore: () => void;
const held = new Map<string, (status: TurnResult['status']) => void>();
const read = (id = threadId) => h.core.threads.require(id);
const card = () => h.core.threads.listQuestions(threadId).find(q => q.modelSwitch);
const answer = (choice: string) => owner.call('questions.answer', { threadId, questionId: card()!.id, optionIds: [choice] });

async function start(id = threadId) {
  const turn = await owner.call('turns.start', { threadId: id, prompt: 'Review' });
  await waitFor(() => held.has(id) && h.core.threads.runner.handles.has(id));
  return turn;
}

async function finish(id = threadId) {
  const ended = owner.next('turn.finished', t => t.threadId === id);
  held.get(id)!('done');
  await ended;
}

/** A second provider on the echo protocol, with no account until the test adds one. */
async function addProvider(id: string, auth: 'none' | 'api-key' = 'none') {
  const dir = join(h.dataDir, 'providers');
  mkdirSync(dir, { recursive: true });
  const profile = { detect: {}, executable: [], isolation: { BOITE_ECHO_CONFIG_DIR: '{isolationDir}' } };
  writeFileSync(join(dir, `${id}.json`), JSON.stringify({
    id, schemaVersion: 1, name: `Echo ${id}`, shortName: id, protocol: 'echo', roots: ['{isolationDir}'],
    profiles: { windows: profile, linux: profile, macos: profile },
    auth: { kind: auth },
    models: [{ id: 'beta', name: 'Beta', default: true }],
    capabilities: { approvals: true, hooks: false, checkpoint: false, images: false, planMode: false, resume: true },
  }), 'utf8');
  const loaded = await owner.call('providers.reload', {});
  expect(loaded.rejected).toEqual([]);
  echoModels();
}
/** A reload reads the echo descriptor again. */
const echoModels = () => { h.core.providers.require('echo').models = [{ id: 'echo', name: 'Echo' }, { id: 'vendor/next', name: 'Next' }]; };

const accountsOf = async (providerId: string) => (await owner.call('accounts.list', {})).filter(a => a.providerId === providerId);
/** The provider's only account: its default one when the core made it, else a new one. */
async function onlyAccount(providerId: string) {
  const [existing, ...more] = await accountsOf(providerId);
  expect(more).toEqual([]);
  return existing ?? await owner.call('accounts.add', { providerId, label: 'Only' });
}
const accountOf = (providerId: string, label: string) => owner.call('accounts.add', { providerId, label });

beforeEach(async () => {
  h = await startTestCore();
  owner = await h.connect();
  echoModels();
  ({ threadId, accountId: echoAccount } = await echoThread(h, owner));
  agent = await connect(h.url, h.core.agents.tokenFor(threadId));
  restore = setDriver('echo', {
    protocol: 'echo',
    startTurn(ctx) {
      const id = ctx.thread.id;
      const done = new Promise<TurnResult>(resolve => held.set(id, status => {
        held.delete(id);
        resolve({ status, sessionId: 'native', usage: null });
      }));
      return { done, stop: () => held.get(id)?.('stopped'), steer: async () => true };
    },
  });
});

afterEach(async () => {
  agent.close();
  for (const resolve of held.values()) resolve('stopped');
  await h.stop();
  restore();
});

test('another provider switches on its only connected account after an approval that is never reusable', async () => {
  await addProvider('echo-b');
  const target = await onlyAccount('echo-b');
  // An older model there is not the one this conversation is on, whatever its id.
  h.core.providers.require('echo-b').models.push({ id: read().model!, name: 'Older', legacy: true });
  await start();
  expect(await thrown(agent.call('agent.model', { threadId, model: `echo-b/${read().model}` }))).toThrow('provider/model');
  expect(await agent.call('agent.model', { threadId, model: 'echo-b/beta' }))
    .toMatchObject({ when: 'turn-end', providerId: 'echo-b', accountId: target.id, model: 'beta' });
  await finish();
  expect(card()?.options.map(o => o.id)).toEqual(['refuse', 'once']);
  expect(card()?.text).toContain('echo-b/beta');
  expect(card()?.text).toContain('new session');
  expect(read()).toMatchObject({ providerId: 'echo', accountId: echoAccount });
  await answer('once');
  expect(read()).toMatchObject({ providerId: 'echo-b', accountId: target.id, model: 'beta', sessionId: null });
});

test('an approval of every future change ends with the account it was given on', async () => {
  await addProvider('echo-k', 'api-key');
  const keyed = await onlyAccount('echo-k');
  h.core.journal.putAccount({ ...h.core.accounts.require(keyed.id), status: 'ok' });
  h.core.providers.require('echo-k').models.push({ id: 'gamma', name: 'Gamma' });
  const ask = async (model: string) => {
    await start();
    await agent.call('agent.model', { threadId, model });
    await finish();
  };
  await ask('echo/vendor/next');
  await answer('allow');
  await ask('echo/echo');
  expect(card()).toBeUndefined();
  expect(read()).toMatchObject({ accountId: echoAccount, model: 'echo' });

  // Approved once, on an account billed per token: the next model there is a new question.
  await ask('echo-k/beta');
  await answer('once');
  expect(read()).toMatchObject({ accountId: keyed.id, model: 'beta' });
  await ask('echo-k/gamma');
  expect(card()?.options.map(o => o.id)).toEqual(['refuse', 'once', 'allow']);
  expect(read()).toMatchObject({ accountId: keyed.id, model: 'beta' });

  await answer('allow');
  await ask('echo-k/beta');
  expect(card()).toBeUndefined();
  expect(read()).toMatchObject({ accountId: keyed.id, model: 'beta' });
});

test('a provider with several connected accounts needs an explicit one, and the current provider keeps its account', async () => {
  await addProvider('echo-b');
  const first = await accountOf('echo-b', 'B one');
  const second = await accountOf('echo-b', 'B two');
  const otherEcho = await owner.call('accounts.add', { providerId: 'echo', label: 'Echo two' });
  await start();
  const ambiguous = await thrown(agent.call('agent.model', { threadId, model: 'echo-b/beta' }));
  expect(ambiguous).toThrow('account:');
  expect(ambiguous).toThrow(first.id);
  expect(await thrown(agent.call('agent.model', { threadId, model: 'echo/vendor/next', account: otherEcho.id }))).toThrow('account:');
  expect(await thrown(agent.call('agent.model', { threadId, model: 'echo-b/beta', account: echoAccount }))).toThrow('account:');
  expect(await agent.call('agent.model', { threadId, model: 'echo/vendor/next' })).toMatchObject({ providerId: 'echo', accountId: echoAccount });
  expect(await agent.call('agent.model', { threadId, model: 'echo-b/beta', account: second.id }))
    .toMatchObject({ providerId: 'echo-b', accountId: second.id });
  await finish();
  await answer('once');
  expect(read()).toMatchObject({ providerId: 'echo-b', accountId: second.id, model: 'beta' });
});

test('an unknown provider or a signed-out account is refused, and a per-token account says so on the card', async () => {
  await start();
  expect(await thrown(agent.call('agent.model', { threadId, model: 'nowhere/beta' }))).toThrow('provider/model');
  await addProvider('echo-k', 'api-key');
  const keyed = await onlyAccount('echo-k');
  h.core.journal.putAccount({ ...h.core.accounts.require(keyed.id), status: 'unauthenticated' });
  expect(await thrown(agent.call('agent.model', { threadId, model: 'echo-k/beta' }))).toThrow('account:');
  h.core.journal.putAccount({ ...h.core.accounts.require(keyed.id), status: 'ok' });
  await agent.call('agent.model', { threadId, model: 'echo-k/beta' });
  await finish();
  expect(card()?.text).toContain('billed per token');
  await answer('refuse');
  expect(read()).toMatchObject({ providerId: 'echo', accountId: echoAccount });
});

test('a disabled provider is not offered before approval or applied if disabled after the card appears', async () => {
  await addProvider('echo-b');
  await onlyAccount('echo-b');
  await start();
  const ask = () => agent.call('agent.model', { threadId, model: 'echo-b/beta' });
  h.core.providers.setSwitch('echo-b', false);
  expect(await thrown(ask())).toThrow('provider');
  h.core.providers.setSwitch('echo-b', true);
  await ask();
  await finish();
  expect(card()).toBeDefined();
  h.core.providers.setSwitch('echo-b', false);
  await answer('once');
  expect(read().accountId).toBe(echoAccount);
});

test('a manual account change before settlement drops the cross-provider request', async () => {
  await addProvider('echo-b');
  await onlyAccount('echo-b');
  const otherEcho = await owner.call('accounts.add', { providerId: 'echo', label: 'Echo two' });
  await start();
  await agent.call('agent.model', { threadId, model: 'echo-b/beta' });
  await owner.call('threads.update', { threadId, accountId: otherEcho.id });
  await finish();
  expect(card()).toBeUndefined();
  expect(read()).toMatchObject({ providerId: 'echo', accountId: otherEcho.id });
});
