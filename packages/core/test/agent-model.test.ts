import { afterEach, beforeEach, expect, test } from 'bun:test';
import { AGENT_ENV, type ThreadSummary } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { connect, type CoreClient } from '../src/client.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnResult } from '../src/drivers/types.ts';
import { newId } from '../src/ids.ts';
import { dispatchMcpTool } from '../src/mcp/tools.ts';
import { KEEPALIVE_LABEL, KEEPALIVE_PROMPT } from '../src/threads/cache-keepalive.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

let h: TestCore, owner: CoreClient, agent: CoreClient, threadId: string, restore: () => void;
const held = new Map<string, (status: TurnResult['status']) => void>();
const read = (id = threadId) => h.core.threads.require(id);
const card = () => h.core.threads.listQuestions(threadId).find(q => q.modelSwitch);
const request = (target = threadId) => agent.call('agent.model', { threadId, target, model: 'echo/vendor/next', effort: 'high' });
const answer = (choice: string) => owner.call('questions.answer', { threadId, questionId: card()!.id, optionIds: [choice] });

async function start(id = threadId) {
  const turn = await owner.call('turns.start', { threadId: id, prompt: 'Review' });
  await waitFor(() => held.has(id) && h.core.threads.runner.handles.has(id));
  return turn;
}

async function finish(id = threadId, status: TurnResult['status'] = 'done') {
  const ended = owner.next('turn.finished', t => t.threadId === id);
  held.get(id)!(status);
  await ended;
}

beforeEach(async () => {
  h = await startTestCore();
  owner = await h.connect();
  const provider = h.core.providers.require('echo');
  const speeds = [{ id: 'fast', label: 'Fast' }];
  provider.models = [
    { id: 'echo', name: 'Echo', speeds },
    { id: 'vendor/next', name: 'Next', speeds, effort: { levels: [{ id: 'high', label: 'High' }] } },
    { id: 'slow', name: 'Slow' },
  ];
  threadId = (await echoThread(h, owner)).threadId;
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

test('one approval after settlement, no wake, native session and fast tier retained, next turn records switch', async () => {
  const initial = await owner.call('threads.update', { threadId, speed: 'fast' });
  await start();
  expect(await request()).toMatchObject({ when: 'turn-end', speed: 'fast' });
  expect(await request()).toMatchObject({ when: 'turn-end' });
  expect(card()).toBeUndefined();
  expect(read().selectionVersion).toBe(initial.selectionVersion);
  await finish();
  expect(h.core.threads.listQuestions(threadId)).toHaveLength(1);
  expect(read().model).toBe('echo');
  expect(() => h.core.threads.cards.answerQuestion({ threadId, questionId: card()!.id, optionIds: ['allow'] }, 'another agent')).toThrow('only the owner');
  await answer('allow');
  expect(read()).toMatchObject({ model: 'vendor/next', effort: 'high', speed: 'fast', status: 'idle', sessionId: 'native', permissionMode: initial.permissionMode });
  expect(h.core.journal.listTurns(threadId)).toHaveLength(1);
  const next = await start();
  expect(h.core.journal.getTurn(next.id)?.switched?.to.model).toBe('vendor/next');
  await agent.call('agent.model', { threadId, model: 'echo/echo' });
  await finish();
  expect(card()).toBeUndefined();
  expect(read()).toMatchObject({ model: 'echo', effort: null, speed: 'fast' });
  await start();
  await agent.call('agent.model', { threadId, model: 'echo/slow' });
  await finish();
  expect(card()?.text).toContain('cannot keep');
  await answer('refuse');
  expect(read().speed).toBe('fast');
});

test('a conversation on an older model changes its level, and no request moves to one', async () => {
  const effort = { levels: ['low', 'high'].map(id => ({ id, label: id })) };
  h.core.providers.require('echo').models.push({ id: 'former', name: 'Former', legacy: true, effort }, { id: 'older', name: 'Older', legacy: true, effort });
  // A part of a name finds an older model only when no current one has it.
  h.core.providers.require('echo').models.push({ id: 'slow-older', name: 'Slow older', legacy: true, effort });
  expect(['slo', 'forme'].map(model => h.core.delegation.resolve(threadId, { model }).model)).toEqual(['slow', 'former']);
  await owner.call('threads.update', { threadId, model: 'former', effort: 'high' });
  await start();
  expect(await thrown(agent.call('agent.model', { threadId, model: 'echo/older', effort: 'low' }))).toThrow('provider/model');
  expect(await agent.call('agent.model', { threadId, effort: 'low' })).toMatchObject({ when: 'turn-end', effort: 'low' });
  await finish();
  await answer('allow');
  expect(read()).toMatchObject({ model: 'former', effort: 'low' });
});

test('CLI and MCP keep the source identity, require explicit approval for each unrelated target and reject unsupported picks', async () => {
  const target = (await echoThread(h, owner, 'Other')).threadId;
  await start();
  expect(await thrown(agent.call('agent.model', { threadId: target }))).toThrow('is for thread');
  expect(await thrown(agent.call('threads.update', { threadId, model: 'slow' }))).toThrow('agent');
  expect(await thrown(agent.call('agent.model', { threadId, model: 'other/slow' }))).toThrow('provider/model');
  expect(await thrown(agent.call('agent.model', { threadId, effort: 'high' }))).toThrow('effort');
  expect(await thrown(dispatchMcpTool(agent, threadId, 'boite_thread_model', { threadId: target }))).toThrow();
  let output = '';
  const code = await runCli(['thread', 'model', 'echo/vendor/next', '--thread', target, '--account', read(target).accountId, '--effort', 'high'], {
    env: { [AGENT_ENV.threadId]: threadId, [AGENT_ENV.coreUrl]: h.url, [AGENT_ENV.token]: h.core.agents.tokenFor(threadId) },
    cwd: read().cwd, out: text => { output += text; }, err: text => { output += text; },
  });
  expect({ code, output }).toMatchObject({ code: 0, output: expect.stringContaining(target) });
  expect(output).toContain(`account=${read(target).accountId}`);
  const result = await dispatchMcpTool(agent, threadId, 'boite_thread_model', { target, account: read(target).accountId, model: 'echo/vendor/next', effort: 'high' });
  expect(result.structuredContent).toMatchObject({ result: { threadId: target, when: 'turn-end' } });
  await finish();
  expect(card()?.options.map(o => o.id)).toEqual(['refuse', 'once']);
  await answer('once');
  expect(read(target).model).toBe('vendor/next');
  expect(read().model).toBe('echo');
  expect(h.core.journal.lastTurn(target)).toBeNull();
});

test('a same-turn correction still reaches the running model and cancels its request', async () => {
  const turn = await start();
  await request();
  expect(await owner.call('turns.steer', { threadId, turnId: turn.id, prompt: 'Keep this model', clientRequestId: 'correction_1', expectedSelectionVersion: 0 })).toEqual({ accepted: true });
  await finish();
  expect(card()).toBeUndefined();
  expect(read().model).toBe('echo');
});

test('the owner can override a pending choice and a fresh cache warning is decided at settlement', async () => {
  await start();
  await request();
  await finish();
  await answer('allow');
  await start();
  await agent.call('agent.model', { threadId, model: 'echo/echo' });
  const thread: ThreadSummary = read();
  h.core.journal.putThread({ ...thread, context: { tokens: 110_000, window: 200_000, at: Date.now() } });
  await finish();
  expect(card()?.text).toContain('prompt cache');
  await owner.call('threads.update', { threadId, model: 'slow' });
  expect(card()).toBeUndefined();
  expect(read().model).toBe('slow');
});

test('both turns must succeed, and a stopped turn leaves no request for a later turn', async () => {
  const target = (await echoThread(h, owner, 'Other')).threadId;
  await start(target);
  await start();
  await request(target);
  await finish();
  expect(card()).toBeUndefined();
  await finish(target, 'stopped');
  expect(card()).toBeUndefined();
  await start();
  await request();
  await start(target);
  await request(target);
  const own = () => owner.call('agent.model', { threadId: target, model: 'echo/slow' });
  expect(await thrown(own())).toThrow('another model request is pending');
  await finish(threadId, 'error');
  expect(card()).toBeUndefined();
  expect((await own()).when).toBe('turn-end');
  await finish(target);
  expect(h.core.threads.listQuestions(target).some(q => q.modelSwitch)).toBe(true);
  expect(read().model).toBe('echo');
});

test('a direct child grant is scoped to the target, and a manual selection revokes it', async () => {
  const parent = read();
  const child = h.core.threads.create({ projectId: parent.projectId!, providerId: 'echo', accountId: parent.accountId, title: 'Child', cwd: parent.cwd },
    { id: newId('thr_'), branch: null, parentThreadId: threadId });
  await start();
  await request(child.id);
  await finish();
  expect(card()?.options.some(o => o.id === 'allow')).toBe(true);
  await answer('allow');
  expect(read(child.id).model).toBe('vendor/next');
  await owner.call('threads.update', { threadId, model: 'slow' });
  await start();
  await agent.call('agent.model', { threadId, target: child.id, model: 'echo/echo' });
  await finish();
  expect(read(child.id).model).toBe('vendor/next');
  expect(card()?.text).toContain(child.id);
  await answer('allow');
  await owner.call('threads.update', { threadId: child.id, model: 'slow' });
  await start();
  await request(child.id);
  await finish();
  expect(card()?.text).toContain(child.id);
  expect(read(child.id).model).toBe('slow');
  await start();
  expect(card()).toBeUndefined();
  await finish();
  expect(read(child.id).model).toBe('slow');
});

test('coordination access withdrawn before approval leaves the target unchanged', async () => {
  const target = (await echoThread(h, owner, 'Other')).threadId;
  await start();
  await request(target);
  await finish();
  h.core.coordination.configure(target, { ...h.core.coordination.config(target), mode: 'off' });
  await answer('once');
  expect(read(target).model).toBe('echo');
  expect(await thrown(agent.call('agent.model', { threadId, target }))).toThrow('reachable local thread');
});

test('an already stopped or failed target can change models without restarting', async () => {
  const target = (await echoThread(h, owner, 'Retry later')).threadId;
  for (const status of ['stopped', 'error'] as const) {
    await start(target);
    await finish(target, status);
    await start();
    const model = status === 'stopped' ? 'slow' : 'echo';
    await agent.call('agent.model', { threadId, target, model: 'echo/' + model });
    await finish();
    expect(card()?.text).toContain('Retry later');
    await answer('once');
    expect(read(target).model).toBe(model);
    expect(h.core.journal.lastTurn(target)?.status).toBe(status);
  }
});

test('the requester can revise or withdraw its own pick before the turn ends', async () => {
  await start();
  await request();
  await agent.call('agent.model', { threadId, model: 'echo/slow' });
  await finish();
  expect(card()?.text).toContain('echo/slow');
  await answer('refuse');
  await owner.call('threads.update', { threadId, speed: 'fast' });
  await start();
  await request();
  h.core.providers.require('echo').models[0]!.speeds = [{ id: 'priority', label: 'Fast' }];
  expect(read().speed).toBe('fast');
  expect((await agent.call('agent.model', { threadId, model: 'echo/echo' })).when).toBe('unchanged');
  await finish();
  expect(card()).toBeUndefined();
  expect(read().model).toBe('echo');
});

test('pinning the automatic effort names the change even when both levels are high', async () => {
  h.core.providers.require('echo').models[0]!.effort = { default: 'high', levels: [{ id: 'high', label: 'High' }] };
  await start();
  await agent.call('agent.model', { threadId, effort: 'high' });
  await finish();
  expect(card()?.text).toContain('high instead of following the model default');
  await answer('once');
  expect(read().effort).toBe('high');
});

test('a queued target remains readable but cannot receive a model change', async () => {
  const target = (await echoThread(h, owner, 'Queued')).threadId;
  await start(target);
  await finish(target);
  h.core.journal.putTurn({ ...h.core.journal.lastTurn(target)!, status: 'queued' });
  await start();
  expect(await agent.call('agent.model', { threadId, target })).toMatchObject({ when: 'current', model: 'echo' });
  expect(await thrown(request(target))).toThrow('regular turn');
  await finish();
  expect(card()).toBeUndefined();
});

async function ping(id = threadId) {
  h.core.threads.startTurn(id, { prompt: KEEPALIVE_PROMPT, display: KEEPALIVE_LABEL }, { kind: 'keepalive' });
  await waitFor(() => held.has(id) && h.core.threads.runner.handles.has(id));
}

for (const outcome of ['stopped', 'error', 'yield'] as const) {
  test(`an interrupted cache ping cancels only the outstanding approval (${outcome})`, async () => {
    const other = (await echoThread(h, owner, 'Other')).threadId;
    await start();
    await request();
    await finish();
    await ping();
    await answer('allow');
    if (outcome === 'error') await finish(threadId, 'error');
    else {
      const ended = owner.next('turn.finished', t => t.threadId === threadId);
      if (outcome === 'yield') expect(h.core.threads.cacheKeepalive.yieldTo(threadId)).toBe(true);
      else await owner.call('turns.stop', { threadId });
      expect((await ended).status).toBe('stopped');
    }
    expect(read().model).toBe('echo');
    // A turn in the original conversation would clear a stale request and hide the bug.
    await start(other);
    expect((await owner.call('agent.model', { threadId: other, target: threadId, model: 'echo/slow' })).when).toBe('turn-end');
    await finish(other);
    const question = h.core.threads.listQuestions(other)[0]!;
    await owner.call('questions.answer', { threadId: other, questionId: question.id, optionIds: ['refuse'] });
    await start();
    await request();
    await finish();
    expect(card()?.modelSwitch).toBe(true);
    await answer('once');
    expect(read().model).toBe('vendor/next');
  });
}

test('cache pings preserve one card and defer an answer until the ping finishes', async () => {
  await start();
  await request();
  await finish();
  const id = card()!.id;
  await ping();
  expect(card()?.id).toBe(id);
  await finish();
  expect(h.core.threads.listQuestions(threadId).map(q => q.id)).toEqual([id]);
  await ping();
  await answer('once');
  expect(read().model).toBe('echo');
  await finish();
  expect(read().model).toBe('vendor/next');
  expect(card()).toBeUndefined();
});

test('a child and its parent keep independent grants until the owner picks for the child', async () => {
  const parent = read();
  const child = h.core.threads.create({ projectId: parent.projectId!, providerId: 'echo', accountId: parent.accountId, title: 'Child', cwd: parent.cwd },
    { id: newId('thr_'), branch: null, parentThreadId: threadId });
  async function pick(source: string, choice?: 'allow' | 'refuse') {
    // The child's result starts the parent's next turn.
    if (source === threadId && h.core.journal.lastTurn(child.id)) await waitFor(() => held.has(source));
    else await start(source);
    const model = source === threadId ? 'vendor/next' : 'echo';
    await owner.call('agent.model', { threadId: source, target: child.id, model: 'echo/' + model });
    await finish(source);
    const questions = h.core.threads.listQuestions(source);
    expect(questions).toHaveLength(choice ? 1 : 0);
    if (choice) await owner.call('questions.answer', { threadId: source, questionId: questions[0]!.id, optionIds: [choice] });
    expect(read(child.id).model).toBe(choice === 'refuse' ? 'slow' : model);
  }
  await pick(threadId, 'allow');
  await pick(child.id, 'allow');
  await pick(threadId);
  await pick(child.id);
  await owner.call('threads.update', { threadId: child.id, model: 'slow' });
  await pick(threadId, 'refuse');
  await pick(child.id, 'refuse');
});
