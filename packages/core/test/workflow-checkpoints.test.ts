import { afterEach, expect, test } from 'bun:test';
import { DEFAULT_DELEGATION_CONFIG, AGENT_ENV } from '@boite/contracts';
import type { DelegationConfig, WorkflowPlan, WorkflowRun } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const cores: TestCore[] = [];
const restores: (() => void)[] = [];
afterEach(async () => { for (const h of cores.splice(0)) await h.stop(); for (const restore of restores.splice(0)) restore(); });

const TASK = /Task, supplied as JSON data:\n([^\n]*)/;
const taskOf = (prompt: string) => { const m = TASK.exec(prompt); return m ? JSON.parse(m[1]!) as string : ''; };

/** Every turn answers at once: the parent notes, a step answers from `reply`. */
function scripted(reply: (task: string) => string) {
  const prompts: { threadId: string; prompt: string }[] = [];
  restores.push(setDriver('echo', { protocol: 'echo', startTurn(ctx: TurnContext) {
    prompts.push({ threadId: ctx.thread.id, prompt: ctx.prompt });
    let resolve!: (value: TurnResult) => void;
    const done = new Promise<TurnResult>(r => { resolve = r; });
    queueMicrotask(() => {
      const id = ctx.emit.startMessage('assistant');
      ctx.emit.part(id, 0, { type: 'text', text: ctx.thread.parentThreadId ? reply(taskOf(ctx.prompt)) : 'noted' });
      ctx.emit.complete(id, 'complete');
      resolve({ status: 'done', sessionId: `session:${ctx.thread.id}`, usage: null });
    });
    return { done, stop() {} };
  } }));
  return prompts;
}

async function setup() {
  const h = await startTestCore(); cores.push(h);
  const owner = await h.connect();
  const { threadId } = await echoThread(h, owner, 'Parent');
  const thread = h.core.threads.require(threadId);
  const config: DelegationConfig = { ...DEFAULT_DELEGATION_CONFIG, enabled: true, profiles: [
    { id: 'fast', name: 'Fast', providerId: 'echo', accountId: thread.accountId, model: thread.model!, effort: null },
  ] };
  await owner.call('delegation.configure', { threadId, config });
  const env = { [AGENT_ENV.coreUrl]: h.url, [AGENT_ENV.token]: h.core.agents.tokenFor(threadId), [AGENT_ENV.threadId]: threadId };
  /** `boite` as the thread's agent runs it: the exit code and what it printed. */
  const cli = async (...args: string[]) => {
    const out: string[] = [];
    const code = await runCli(args, { out: t => out.push(t), err: t => out.push(t), env, cwd: h.dataDir });
    return { code, out: out.join('') };
  };
  return { h, owner, threadId, cli };
}

const node = (run: WorkflowRun, id: string) => run.nodes.find(n => n.id === id)!;

test('a checkpoint wakes the agent with its result and holds what follows while it edits, skips and continues the rest', async () => {
  const prompts = scripted(task => task === 'Scan.' ? '```json\n{"files": ["a.ts", "b.ts"]}\n```' : `did: ${task}`);
  const { h, threadId, cli } = await setup();
  const plan = { name: 'Phases', steps: [
    { id: 'scan', profile: 'fast', task: 'Scan.', output: { files: ['string'] }, checkpoint: true },
    { id: 'side', profile: 'fast', task: 'Side.' },
    { id: 'fix', profile: 'fast', task: 'Fix {{scan.files}}.' },
    { id: 'lint', profile: 'fast', after: ['scan'], task: 'Lint.' },
    { id: 'report', profile: 'fast', after: ['fix', 'lint'], task: 'Report.' },
    { id: 'notes', profile: 'fast', after: ['lint'], task: 'Notes.' },
  ] };
  const started = await cli('workflow', 'run', JSON.stringify(plan));
  expect(started.code).toBe(0);
  const runId = /run: (wfr_\S+)/.exec(started.out)![1]!;
  const get = () => h.core.workflows.get(threadId, runId);

  // The agent hears of the checkpoint once, with the result and what waits on it.
  await waitFor(() => prompts.some(p => p.threadId === threadId && p.prompt.startsWith('Boite workflow checkpoint: scan ended')));
  const notice = prompts.find(p => p.threadId === threadId && p.prompt.startsWith('Boite workflow checkpoint'))!.prompt;
  expect(notice).toContain('"waiting":["fix","lint","report","notes"]');
  expect(notice).toContain('a.ts');
  expect(notice).toContain(`boite workflow continue ${runId} scan`);
  // An independent step goes on; nothing after the checkpoint starts, and the run stays open.
  await waitFor(() => node(get(), 'side').status === 'done');
  const holding = get();
  expect(holding.status).toBe('running');
  expect(['fix', 'lint', 'report'].map(id => [node(holding, id).status, node(holding, id).instances.length])).toEqual([['waiting', 0], ['waiting', 0], ['waiting', 0]]);
  expect((await cli('workflow', 'show', runId)).out).toContain('scan done checkpoint: waiting for boite workflow continue');

  // Changed fields replace the step's, and the result is checked as a new step would be.
  const edited = await cli('workflow', 'edit', runId, '{"id": "fix", "task": "Fix only {{scan.files.0}}.", "title": "Fix one"}');
  expect(edited.code).toBe(0);
  expect(get().plan.steps.find(s => s.id === 'fix')).toMatchObject({ task: 'Fix only {{scan.files.0}}.', title: 'Fix one', profile: 'fast' });
  expect(node(get(), 'fix').title).toBe('Fix one');
  const cycle = await cli('workflow', 'edit', runId, '{"id": "fix", "after": ["report"]}');
  expect([cycle.code, cycle.out]).toEqual([1, expect.stringContaining('cycle fix -> report -> fix')]);
  const badRoute = await cli('workflow', 'edit', runId, '{"id": "fix", "model": "missing-test-model"}');
  expect([badRoute.code, badRoute.out]).toEqual([1, expect.stringContaining('step (fix): model:')]);
  const ended = await cli('workflow', 'edit', runId, '{"id": "scan", "task": "Again."}');
  expect([ended.code, ended.out]).toEqual([1, expect.stringContaining('step scan is done; only a step that has not started changes')]);
  expect((await cli('workflow', 'skip', runId, 'lint')).code).toBe(0);
  expect(node(get(), 'lint')).toMatchObject({ status: 'skipped', error: 'Skipped on request' });
  // Still held: the skip opened nothing after the checkpoint, even a step behind the skipped one.
  expect([node(get(), 'fix').instances.length, node(get(), 'notes').instances.length]).toEqual([0, 0]);

  expect((await cli('workflow', 'continue', runId)).code).toBe(0);
  await waitFor(() => get().status === 'done', 3000);
  const done = get();
  expect(node(done, 'fix').instances[0]!.task).toBe('Fix only a.ts.');
  expect(node(done, 'report').status).toBe('done');
  expect(prompts.filter(p => p.threadId === threadId && p.prompt.startsWith('Boite workflow checkpoint'))).toHaveLength(1);
  const after = await cli('workflow', 'continue', runId);
  expect([after.code, after.out]).toEqual([1, expect.stringContaining('the run is done')]);
});

test('a checkpoint with nothing after it keeps the run open for more steps, and one continued in advance holds nothing', async () => {
  const prompts = scripted(task => `did: ${task}`);
  const { h, owner, threadId } = await setup();
  const run = await owner.call('workflows.start', { threadId, requestId: 'open', plan: { name: 'Open end', steps: [
    { id: 'first', profile: 'fast', task: 'First.', checkpoint: true },
  ] } });
  const get = () => h.core.workflows.get(threadId, run.id);
  await waitFor(() => node(get(), 'first').status === 'done');
  await new Promise(resolve => setTimeout(resolve, 50));
  expect(get().status).toBe('running');
  // The user started it, so the panel continues it: the agent, which may not, is not woken.
  expect(prompts.some(p => p.threadId === threadId && p.prompt.startsWith('Boite workflow checkpoint'))).toBe(false);

  await owner.call('workflows.extend', { threadId, runId: run.id, requestId: 'more', steps: [{ id: 'second', profile: 'fast', after: ['first'], task: 'Second {{first}}.', checkpoint: true }] });
  for (const principal of ['session', 'plugin'] as const) {
    expect(() => h.core.workflows.control({ threadId, runId: run.id, action: 'skip', stepId: 'second' }, principal)).toThrow('skipping a checkpoint is an owner action');
  }
  expect((await owner.call('workflows.control', { threadId, runId: run.id, action: 'continue', stepId: 'second' })).nodes[1]).toMatchObject({ status: 'waiting', continued: true });
  expect(await thrown(owner.call('workflows.control', { threadId, runId: run.id, action: 'continue', stepId: 'second' }))).toThrow('step second was continued already');
  expect(await thrown(owner.call('workflows.control', { threadId, runId: run.id, action: 'skip', stepId: 'first' }))).toThrow('step first is done');
  await owner.call('workflows.control', { threadId, runId: run.id, action: 'continue' });
  await waitFor(() => get().status === 'done', 3000);
  expect(node(get(), 'second').instances[0]!.task).toBe('Second did: First..');
});

test('a failure elsewhere waits for a held checkpoint, so the steps after it still run once it continues', async () => {
  scripted(task => `did: ${task}`);
  const { h, owner, threadId } = await setup();
  const run = await owner.call('workflows.start', { threadId, requestId: 'fails', plan: { name: 'Side fails', steps: [
    { id: 'side', profile: 'fast', task: 'Side.' },
    { id: 'each', profile: 'fast', forEach: 'side', task: 'Each {{item}}.' },
    { id: 'scan', profile: 'fast', task: 'Scan.', checkpoint: true },
    { id: 'report', profile: 'fast', after: ['scan'], task: 'Report.' },
  ] } });
  const get = () => h.core.workflows.get(threadId, run.id);
  await waitFor(() => node(get(), 'each').status === 'failed' && node(get(), 'scan').status === 'done');
  await new Promise(resolve => setTimeout(resolve, 50));
  expect(get().status).toBe('running');
  await owner.call('workflows.control', { threadId, runId: run.id, action: 'continue' });
  await waitFor(() => get().status === 'failed', 3000);
  expect(node(get(), 'report').status).toBe('done');
});

test('a checkpoint holds only outside a loop or on the step that closes it, and a loop step does not change', async () => {
  scripted(task => task === 'Review.' ? '```json\n{"verdict": "APPROVE"}\n```' : 'ok');
  const { h, owner, threadId } = await setup();
  const loop = (checkpoint: 'fix' | 'review'): WorkflowPlan => ({ name: 'Loop', steps: [
    { id: 'scan', profile: 'fast', task: 'Scan.', checkpoint: true },
    { id: 'fix', profile: 'fast', after: ['scan'], task: 'Fix.', ...(checkpoint === 'fix' ? { checkpoint: true } : {}) },
    { id: 'review', profile: 'fast', after: ['fix'], task: 'Review.', output: { verdict: 'string' }, ...(checkpoint === 'review' ? { checkpoint: true } : {}),
      repeat: { from: 'fix', until: { path: 'review.verdict', equals: 'APPROVE' }, max: 3 } },
    { id: 'ship', profile: 'fast', task: 'Ship {{review.verdict}}.' },
  ] });
  expect(await thrown(owner.call('workflows.check', { threadId, plan: loop('fix') }))).toThrow('steps[1].checkpoint: fix runs again in the loop of review; put the checkpoint on review');
  const run = await owner.call('workflows.start', { threadId, requestId: 'loop', plan: loop('review') });
  const get = () => h.core.workflows.get(threadId, run.id);
  await waitFor(() => node(get(), 'scan').status === 'done');
  const refusal = 'step fix runs in the loop of review';
  expect(await thrown(owner.call('workflows.edit', { threadId, runId: run.id, requestId: 'edit', step: { id: 'fix', task: 'Other.' } }))).toThrow(refusal);
  expect(await thrown(owner.call('workflows.control', { threadId, runId: run.id, action: 'skip', stepId: 'fix' }))).toThrow(refusal);
  await owner.call('workflows.control', { threadId, runId: run.id, action: 'continue', stepId: 'scan' });
  await waitFor(() => node(get(), 'review').status === 'done');
  expect(node(get(), 'ship').instances).toHaveLength(0);
  await owner.call('workflows.control', { threadId, runId: run.id, action: 'continue', stepId: 'review' });
  await waitFor(() => get().status === 'done', 3000);
  expect(node(get(), 'ship').instances[0]!.task).toBe('Ship APPROVE.');
});
