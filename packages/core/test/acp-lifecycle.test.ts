import { expect, test } from 'bun:test';
import { join } from 'node:path';
import type { ClientContext, SessionConfigOption } from '@agentclientprotocol/sdk/unstable';
import type { MessagePart } from '@boite/contracts';
import { SessionControls, type ControlTarget } from '../src/drivers/acp/controls.ts';
import { AcpSession } from '../src/drivers/acp/session.ts';
import { noteCompactionModel, wantedCompactionBuffer } from '../src/drivers/acp/opencode-compaction.ts';
import { AcpTurn } from '../src/drivers/acp/turn.ts';
import type { SessionContext, TurnContext } from '../src/drivers/types.ts';
import { echoThread, startTestCore, waitFor } from './harness.ts';
import { thrown } from './settle.ts';

test('ACP configuration fails when its target disappears during an injected-model retry', async () => {
  let requests = 0;
  const target: ControlTarget = {
    sessionId: 'session',
    agent: { request: async () => {
      requests++;
      target.agent = null;
      target.sessionId = null;
      throw new Error('model provider is still loading');
    } } as unknown as ClientContext,
  };
  const controls = new SessionControls(() => target);
  const option: SessionConfigOption = {
    id: 'model', name: 'Model', category: 'model', type: 'select', currentValue: 'default',
    options: [{ value: 'default', name: 'Default' }],
  };
  controls.noteSession(null, [option], {}, true);
  const ctx = {
    provider: { name: 'Fixture' }, thread: { model: 'gateway/model', effort: null },
    accountEnv: { BOITE_SUBSCRIPTION_PROXY_PREFIX: 'gateway/' }, log() {},
  } as unknown as SessionContext;

  expect(await thrown(controls.applyConfig(ctx))).toThrow('the acp session went away before the prompt');
  expect(requests).toBe(1);
});

test('an OpenCode gateway model at a speed tier runs as the twin the gateway block names, and back without one', async () => {
  const sent: unknown[] = [];
  const optionOn = (value: string): SessionConfigOption => ({
    id: 'model', name: 'Model', category: 'model', type: 'select', currentValue: value,
    options: ['default', 'gateway/a/model', 'gateway/a/model@priority'].map(id => ({ value: id, name: id })),
  });
  const target: ControlTarget = {
    sessionId: 'session',
    agent: { request: async (method: string, params: { value: string }) => {
      sent.push([method, params.value]);
      return { configOptions: [optionOn(params.value)] };
    } } as unknown as ClientContext,
  };
  const controls = new SessionControls(() => target);
  controls.noteSession(null, [optionOn('default')], {}, true);
  const config = { provider: { gateway: { models: { 'a/model': {}, 'a/model@priority': { id: 'a/model', options: { service_tier: 'priority' } } } } } };
  const thread = { model: 'gateway/a/model', effort: null, speed: 'priority' as string | null };
  const ctx = {
    provider: { name: 'Fixture' }, thread,
    accountEnv: { BOITE_SUBSCRIPTION_PROXY_PREFIX: 'gateway/', OPENCODE_CONFIG_CONTENT: JSON.stringify(config) }, log() {},
  } as unknown as SessionContext;

  await controls.applyConfig(ctx);
  await controls.applyConfig(ctx);
  thread.speed = null;
  await controls.applyConfig(ctx);
  // The tier moves the session once each way; an unchanged pick sends nothing again.
  expect(sent).toEqual([['session/set_config_option', 'gateway/a/model@priority'], ['session/set_config_option', 'gateway/a/model']]);
});

test('OpenCode 2 shares the compaction window across speeds of the same gateway model', () => {
  const config = { providers: { gateway: { models: {
    'a/model': {},
    'a/model@priority': { modelID: 'a/model', body: { service_tier: 'priority' } },
    'a/model@flex': { modelID: 'a/model', body: { service_tier: 'flex' } },
  } } } };
  const ctx = {
    provider: { id: 'opencode-v2' }, account: { id: 'account' },
    thread: { id: 'thread', cwd: '/work', model: 'gateway/a/model', speed: 'priority' },
    accountEnv: { BOITE_SUBSCRIPTION_PROXY_PREFIX: 'gateway/', OPENCODE_CONFIG_CONTENT: JSON.stringify(config) },
    autoCompactTokens: () => 100_000,
  } as unknown as SessionContext;
  const caches = { compactionWindows: new Map<string, number>(), resolvedModels: new Map() };
  noteCompactionModel(caches, ctx, 'gateway/a/model@priority', 200_000);
  expect(wantedCompactionBuffer(caches, ctx)).toBe(100_000);
  ctx.thread.speed = 'flex';
  expect(wantedCompactionBuffer(caches, ctx)).toBe(100_000);
  ctx.thread.speed = null;
  expect(wantedCompactionBuffer(caches, ctx)).toBe(100_000);
});

for (const stopped of [false, true]) {
  test(`OpenCode 2 settles its ${stopped ? 'stopped' : 'running'} prompt before releasing the process and session`, async () => {
    const harness = await startTestCore();
    let session: AcpSession | undefined;
    try {
      const owner = await harness.connect();
      const { threadId } = await echoThread(harness, owner);
      const thread = harness.core.threads.require(threadId);
      const provider = structuredClone(harness.core.providers.require('opencode-v2'));
      const profile = {
        executable: [{ kind: 'file' as const, value: process.execPath }], detect: {}, isolation: {},
        launch: { args: [join(import.meta.dir, 'fixtures/opencode2-server.ts'), 'acp'] },
      };
      Object.assign(provider, { auth: { kind: 'none' }, env: {}, profiles: { linux: profile, windows: profile, macos: profile } });
      const parts: MessagePart[] = [];
      const order: string[] = [];
      let turn: AcpTurn;
      const ctx = {
        thread: { ...thread, providerId: provider.id, model: 'default' },
        account: harness.core.accounts.require(thread.accountId), provider,
        accountEnv: {}, sessionId: null, warmProcessMinutes: 5, prompt: '[slow]', attachments: [],
        log() {}, commands() {}, context() {},
        emit: {
          startMessage: () => 'message',
          part: (_id: string, _index: number, part: MessagePart) => parts.push(part),
          complete: () => order.push('message completed'),
        },
        spawnChild: (...args: Parameters<TurnContext['spawnChild']>) => harness.core.procs.spawnChild(threadId, ...args),
        killTree: () => {
          order.push(`process released: ${turn.settled}`);
          harness.core.procs.killTree(threadId);
        },
      } as unknown as TurnContext;
      session = new AcpSession('lifecycle', 300_000, { loadSdk: () => import('@agentclientprotocol/sdk/unstable') },
        { costPerProcess: new Set(), refusedLoads: new Set(), compactionWindows: new Map(), resolvedModels: new Map() }, () => order.push(`session ended: ${turn.settled}`));
      turn = new AcpTurn(ctx);
      session.attach(turn, 300_000);
      await waitFor(() => parts.some(part => part.type === 'tool'), 20_000);

      if (stopped) turn.markStopped();
      session.close(null);
      expect(turn.settled).toBe(true);
      expect(order).toEqual(['message completed', 'process released: true', 'session ended: true']);
      expect(await turn.done).toMatchObject({ status: stopped ? 'stopped' : 'error', error: stopped ? undefined : 'the acp session closed' });
      await waitFor(() => harness.core.procs.liveCount(threadId) === 0);
    } finally {
      session?.close(null);
      await harness.stop();
    }
  }, 30_000);
}
