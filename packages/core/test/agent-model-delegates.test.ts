import { afterEach, beforeEach, expect, test } from 'bun:test';
import { AGENT_ENV, DEFAULT_DELEGATION_CONFIG } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { connect, type CoreClient } from '../src/client.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnResult } from '../src/drivers/types.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';

/** A parent's agent changing the model of its own delegate: `--now`, and a change kept across a stop for `delegate resume`. */
let h: TestCore, owner: CoreClient, agent: CoreClient, threadId: string, restore: () => void;
const held = new Map<string, (status: TurnResult['status']) => void>();
const prompts = new Map<string, string>();
const read = (id = threadId) => h.core.threads.require(id);
const card = () => h.core.threads.listQuestions(threadId).find(q => q.modelSwitch);
const answer = (choice: string) => owner.call('questions.answer', { threadId, questionId: card()!.id, optionIds: [choice] });
const letters = (to: string) => h.core.delegation.get(threadId).messages.filter(letter => letter.to.threadId === to);
const running = (id: string) => held.has(id) && h.core.threads.runner.handles.has(id);
/** Turns whose Stop the driver has not honored yet: the test ends them. */
let slowStop = false;

async function startParent() {
  await owner.call('turns.start', { threadId, prompt: 'Review' });
  await waitFor(() => running(threadId));
}

async function spawn(): Promise<string> {
  const child = await owner.call('delegation.spawn', { threadId, task: 'Port the parser', requestId: 'port' });
  await waitFor(() => running(child.thread.id));
  return child.thread.id;
}

async function cli(args: string[]): Promise<{ code: number; output: string }> {
  let output = '';
  const code = await runCli(args, {
    env: { [AGENT_ENV.threadId]: threadId, [AGENT_ENV.coreUrl]: h.url, [AGENT_ENV.token]: h.core.agents.tokenFor(threadId) },
    cwd: read().cwd, out: text => { output += text; }, err: text => { output += text; },
  });
  return { code, output };
}

beforeEach(async () => {
  h = await startTestCore();
  owner = await h.connect();
  const provider = h.core.providers.require('echo');
  provider.models = [
    { id: 'echo', name: 'Echo' },
    { id: 'vendor/next', name: 'Next', effort: { levels: [{ id: 'high', label: 'High' }] } },
    { id: 'vendor/other', name: 'Other' },
  ];
  threadId = (await echoThread(h, owner)).threadId;
  await owner.call('delegation.configure', { threadId, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true } });
  agent = await connect(h.url, h.core.agents.tokenFor(threadId));
  restore = setDriver('echo', {
    protocol: 'echo',
    startTurn(ctx) {
      const id = ctx.thread.id;
      prompts.set(id, ctx.prompt);
      const done = new Promise<TurnResult>(resolve => held.set(id, status => {
        held.delete(id);
        resolve({ status, sessionId: 'native', usage: null });
      }));
      return { done, stop: () => { if (!slowStop) held.get(id)?.('stopped'); }, steer: async () => true };
    },
  });
});

afterEach(async () => {
  agent.close();
  for (const resolve of held.values()) resolve('stopped');
  held.clear();
  prompts.clear();
  slowStop = false;
  await h.stop();
  restore();
});

test('--now stops a running delegate once approved and continues the same conversation on the new model', async () => {
  const child = await spawn();
  await startParent();
  const cut = h.core.journal.lastTurn(child)!;
  const asked = await cli(['thread', 'model', 'echo/vendor/next', '--effort', 'high', '--thread', child, '--now']);
  expect(asked.code).toBe(0);
  expect(asked.output).toContain("Waiting for the owner's approval in this conversation; then its running turn stops (it runs on echo/echo");
  expect(card()?.text).toContain('now, stopping its running turn and continuing it on the new model');
  // Nothing moves before the owner answers: the delegate keeps working on its model.
  expect(running(child)).toBe(true);
  expect(read(child).model).toBe('echo');
  await answer('once');
  await waitFor(() => running(child) && h.core.journal.lastTurn(child)?.id !== cut.id);
  expect(h.core.journal.getTurn(cut.id)?.status).toBe('stopped');
  expect(read(child)).toMatchObject({ model: 'vendor/next', effort: 'high', sessionId: 'native' });
  const next = h.core.journal.lastTurn(child)!;
  expect(next.switched?.to.model).toBe('vendor/next');
  expect(prompts.get(child)).toContain('Your parent switched your model to echo/vendor/next (high effort)');
  // The stop was the switch's own: the parent got no result for it, and the delegate is not stopped.
  expect(letters(threadId).filter(letter => letter.origin === 'result')).toHaveLength(0);
  expect(h.core.delegation.childStopped(child)).toBe(false);
  expect(letters(child).filter(letter => letter.text.includes('switched your model'))).toHaveLength(1);
});

test('--now on an idle delegate switches at once, and is refused on this thread itself', async () => {
  const child = await spawn();
  held.get(child)!('done');
  // Its result wakes the parent: the request comes from that turn.
  await waitFor(() => h.core.journal.lastTurn(child)?.status === 'done' && running(threadId));
  const own = await agent.call('agent.model', { threadId, target: child, model: 'echo/vendor/next', effort: 'high', now: true }).catch((error: Error) => error);
  expect(own).toMatchObject({ when: 'now', asked: true });
  await answer('once');
  expect(read(child).model).toBe('vendor/next');
  expect(h.core.journal.lastTurn(child)?.status).toBe('done');
  const self = await agent.call('agent.model', { threadId, model: 'echo/vendor/next', now: true }).catch((error: Error) => error);
  expect(String(self)).toContain('now: expected a direct delegate');
});

test('a delegate stopping or stopped after a request keeps it, and delegate resume continues it on the new model', async () => {
  const child = await spawn();
  await startParent();
  const cut = h.core.journal.lastTurn(child)!;
  // A Stop that is still on its way: the request is accepted for the turn after it.
  h.core.journal.requestStop(cut.id);
  const requested = await cli(['thread', 'model', 'echo/vendor/next', '--effort', 'high', '--thread', child]);
  expect(requested.code).toBe(0);
  expect(requested.output).toContain('Applies once this turn ends successfully');
  expect(requested.output).toContain('switches before boite delegate resume continues it');
  await agent.call('delegation.stop', { threadId, agentId: child });
  await waitFor(() => h.core.journal.getTurn(cut.id)?.status === 'stopped');
  await waitFor(() => card() !== undefined);
  expect(card()?.text).toContain(' now?');
  expect(read(child).model).toBe('echo');
  const resumed = await agent.call('delegation.resume', { threadId, agentId: child });
  expect(resumed.agents).toEqual([child]);
  // The continuation waits for the owner's answer instead of going on the old model.
  expect(running(child)).toBe(false);
  await answer('once');
  await waitFor(() => running(child));
  expect(read(child).model).toBe('vendor/next');
  expect(h.core.journal.lastTurn(child)?.switched?.to.model).toBe('vendor/next');
  expect(prompts.get(child)).toContain('Continue your task from where your last turn stopped');
});

test('a --now switch dropped while its stop is under way still continues the delegate on the model it keeps', async () => {
  const child = await spawn();
  await startParent();
  const cut = h.core.journal.lastTurn(child)!;
  slowStop = true;
  await cli(['thread', 'model', 'echo/vendor/next', '--effort', 'high', '--thread', child, '--now']);
  await answer('once');
  await waitFor(() => h.core.threads.runner.handles.get(child) !== undefined && h.core.journal.getTurn(cut.id)?.status === 'running');
  // The owner picks another model for the delegate before its stopped turn ends: the switch is dropped.
  await owner.call('threads.update', { threadId: child, expectedSelectionVersion: read(child).selectionVersion ?? 0, model: 'vendor/next', effort: 'high' });
  held.get(child)!('stopped');
  await waitFor(() => running(child) && h.core.journal.lastTurn(child)?.id !== cut.id);
  expect(prompts.get(child)).toContain('the switch did not happen: you still run on echo/vendor/next (high effort)');
  expect(letters(threadId).filter(letter => letter.origin === 'result')).toHaveLength(0);
});

test('--now on a delegate whose turn is stopping waits for that stop, and a Stop after delegate resume stays final', async () => {
  const child = await spawn();
  await startParent();
  const cut = h.core.journal.lastTurn(child)!;
  h.core.journal.requestStop(cut.id);
  const asked = await cli(['thread', 'model', 'echo/vendor/next', '--effort', 'high', '--thread', child, '--now']);
  expect(asked.output).toContain('Its turn is already stopping: the change applies once it ends');
  expect(card()?.text).toContain('once its stopping turn ends');
  await agent.call('delegation.stop', { threadId, agentId: child });
  await waitFor(() => h.core.journal.getTurn(cut.id)?.status === 'stopped');
  await agent.call('delegation.resume', { threadId, agentId: child });
  // Stopped again while the resume waits for the owner's answer: approving the model does not restart it.
  await owner.call('delegation.stop', { threadId, agentId: child });
  const before = letters(child).length;
  await answer('once');
  await waitFor(() => read(child).model === 'vendor/next');
  expect(letters(child)).toHaveLength(before);
  expect(running(child)).toBe(false);
  expect(h.core.delegation.childStopped(child)).toBe(true);
});

/** A delegate the owner lets its parent switch freely, whose `--now` switch to echo/echo is stopping its turn. */
async function stopping(): Promise<{ child: string; cut: string }> {
  const child = await spawn();
  await startParent();
  await cli(['thread', 'model', 'echo/vendor/next', '--effort', 'high', '--thread', child, '--now']);
  await answer('allow');
  await waitFor(() => running(child) && read(child).model === 'vendor/next');
  const cut = h.core.journal.lastTurn(child)!.id;
  slowStop = true;
  const asked = await cli(['thread', 'model', 'echo/echo', '--thread', child, '--now']);
  expect(asked.code).toBe(0);
  expect(card()).toBeUndefined();
  return { child, cut };
}

test('refusing a --now switch asked again while its stop is ending still continues the delegate', async () => {
  const { child, cut } = await stopping();
  // The cache grew meanwhile: when the parent's turn ends, the switch asks the owner again.
  h.core.journal.putThread({ ...read(child), context: { tokens: 110_000, window: 200_000, at: Date.now() } });
  held.get(threadId)!('done');
  await waitFor(() => card() !== undefined);
  await answer('refuse');
  held.get(child)!('stopped');
  await waitFor(() => running(child) && h.core.journal.lastTurn(child)?.id !== cut);
  expect(prompts.get(child)).toContain('the switch did not happen: you still run on echo/vendor/next (high effort)');
  expect(letters(threadId).filter(letter => letter.origin === 'result')).toHaveLength(0);
});

test('a request replacing a --now switch whose stop is ending applies before the delegate goes on', async () => {
  const { child, cut } = await stopping();
  const replaced = await cli(['thread', 'model', 'echo/vendor/other', '--thread', child]);
  expect(replaced.code).toBe(0);
  held.get(child)!('stopped');
  await waitFor(() => running(child) && h.core.journal.lastTurn(child)?.id !== cut);
  expect(read(child).model).toBe('vendor/other');
  expect(prompts.get(child)).toContain('Your parent switched your model to echo/vendor/other');
  expect(letters(child).filter(letter => letter.text.includes('your model'))).toHaveLength(2);
});

test('a --now stop that could not go yet is tried again instead of being reported as sent', async () => {
  const child = await spawn();
  await startParent();
  const cut = h.core.journal.lastTurn(child)!;
  const stop = h.core.scheduler.stop.bind(h.core.scheduler);
  h.core.scheduler.stop = () => false;
  await cli(['thread', 'model', 'echo/vendor/next', '--effort', 'high', '--thread', child, '--now']);
  await answer('once');
  expect(h.core.journal.getTurn(cut.id)?.status).toBe('running');
  h.core.scheduler.stop = stop;
  // The parent's turn ends: the switch settles again and now stops the delegate.
  held.get(threadId)!('done');
  await waitFor(() => running(child) && h.core.journal.lastTurn(child)?.id !== cut.id);
  expect(h.core.journal.getTurn(cut.id)?.status).toBe('stopped');
  expect(prompts.get(child)).toContain('Your parent switched your model to echo/vendor/next (high effort)');
});
