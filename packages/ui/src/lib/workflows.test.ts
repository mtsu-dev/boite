import { expect } from 'vitest';
import { test } from '../test/fake-client';
import { RpcErrorCode, type WorkflowPlan, type WorkflowRun } from '@boite/contracts';
import { STEP_GAP, STEP_MIN, edgesOf, fitsPhase, loopsOf, nodeProgress, phasesOf, retryable, roundLabel, routeOf, runProgress, shown } from './workflow-view';
import { FakeContext } from './fake-client/context';
import { seed } from './fake-client/seed';
import { fakeCore, registerCore, unregisterCore } from './fake-client/coordination';
import type { FakeClient, FakeClientOptions } from './fake-client';

const plan: WorkflowPlan = {
  name: 'Check the lexer',
  steps: [
    { id: 'scan', profile: 'implementer', task: 'List the lexer files.', output: { files: ['string'] } },
    { id: 'review', profile: 'reviewer', forEach: 'scan.files', task: 'Review {{item}}.' },
    { id: 'report', profile: 'reviewer', after: ['review'], task: 'Summarize {{review}}.' }
  ]
};

test('the simulated run reports the value that could not be used for a fan-out', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0, coreId: 'workflow-non-list' });
  const { workflows } = fakeCore('workflow-non-list')!;
  let run!: WorkflowRun;
  workflows.hold(() => {
    run = workflows.start('t-trace', { name: 'Fan-out', steps: [
      { id: 'scan', task: 'Read the count', output: { count: 'number' } },
      { id: 'each', task: 'Read {{item}}', forEach: 'scan.count' },
    ] }, 'non-list', undefined, 'user');
    workflows.finish(run.id, 'scan');
  });
  const settled = await client.call('workflows.get', { threadId: 't-trace', runId: run.id });
  expect(settled.nodes[1]).toMatchObject({ status: 'failed', error: 'forEach: scan.count is the number 1, not a list', instances: [] });
});

test('fake local and remote workflow questions update the parent summary without delegated-agent rows', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0, coreId: 'workflow-question' });
  const pc = await createClient({ delayMs: 0, coreId: 'workflow-question-pc', coreName: 'PC' });
  await client.call('group.create', { name: 'Home' });
  await pc.call('group.join', { invite: (await client.call('group.invite', {})).invite });
  await pc.call('settings.set', { groupThreads: true });
  const ctx = fakeCore('workflow-question')!;
  let run!: WorkflowRun;
  ctx.workflows.hold(() => { run = ctx.workflows.start('t-trace', { name: 'Review', steps: [
    { id: 'scan', task: 'Inspect the parser' },
    { id: 'remote', machine: 'PC', project: 'notes', task: 'Inspect the lexer' },
  ] }, 'question-alert', undefined, 'user'); });
  const childId = run.nodes[0]!.instances[0]!.threadId!;
  const remoteId = run.nodes[1]!.instances[0]!.machine!.childId!;
  const question = await client.call('questions.ask', { threadId: childId, text: 'Which parser?', options: [] });
  const remote = await pc.call('questions.ask', { threadId: remoteId, text: 'Which lexer?', options: [] });
  const links = async () => (await client.call('threads.list', {})).find(thread => thread.id === 't-trace')!.subagentQuestions;
  expect(await links()).toEqual([
    { threadId: childId, title: ctx.thread(childId).title },
    { threadId: remoteId, title: fakeCore('workflow-question-pc')!.thread(remoteId).title, machine: { coreId: 'workflow-question-pc', name: 'PC' } },
  ]);
  ctx.workflows.finish(run.id, 'scan');
  ctx.workflows.finish(run.id, 'remote');
  const machine = fakeCore('workflow-question-pc')!;
  unregisterCore(machine);
  try {
    // An unreachable workflow step must not leave the answered local question's link stale.
    await client.call('questions.answer', { threadId: childId, questionId: question.questionId, optionIds: [], text: 'Custom' });
    expect(await links()).toEqual([]);
  } finally { registerCore(machine); }
  expect(await links()).toEqual([
    { threadId: remoteId, title: machine.thread(remoteId).title, machine: { coreId: 'workflow-question-pc', name: 'PC' } },
  ]);
  await pc.call('questions.answer', { threadId: remoteId, questionId: remote.questionId, optionIds: [], text: 'Built-in' });
  expect(await links()).toEqual([]);
});

test.each([undefined, {maxSteps: 24}])('a mixed fake workflow retains ordinary slots without blocking shared work with limits %j', limits => {
  const ctx = new FakeContext({delayMs: 0}); seed(ctx);
  try {
    let run!: WorkflowRun;
    ctx.workflows.hold(() => {run = ctx.workflows.start('t-trace', {name: 'Mixed slots', ...(limits ? {limits} : {}), steps: [
      ...Array.from({length: 5}, (_, i) => ({id: `local${i}`, task: 'Ordinary work'})),
      {id: 'remote', task: 'Shared work', compute: {sharedProjectId: 'shared', host: {ownerCoreId: 'a'.repeat(64), coreId: 'b'.repeat(64), projectId: 'project'}, profileId: 'conversation', baseCommit: 'c'.repeat(40)}},
    ]}, 'mixed-slots', undefined, 'user');});
    expect(run.nodes.filter(n => n.id.startsWith('local')).flatMap(n => n.instances).filter(i => i.status === 'running')).toHaveLength(3);
    expect(run.nodes.find(n => n.id === 'remote')!.instances[0]!.status).toBe('running');
  } finally {ctx.workflows.close();}
});

async function until<T>(read: () => Promise<T>, done: (value: T) => boolean): Promise<T> {
  for (let i = 0; i < 400; i++) {
    const value = await read();
    if (done(value)) return value;
    await new Promise(resolve => setTimeout(resolve, 2));
  }
  throw new Error('the workflow never reached the expected state');
}

test('the seeded run lays out as four phases with an arrow per dependency', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0, delegationDemo: true });
  const [run] = await client.call('workflows.list', { threadId: 't-trace' });
  expect(run!.name).toBe('Review the parser');
  expect(phasesOf(run!).map(phase => phase.map(node => node.id))).toEqual([['scan'], ['review'], ['fix', 'tests'], ['report']]);
  expect(edgesOf(run!)).toEqual([
    { from: 'scan', to: 'review' },
    { from: 'review', to: 'fix' },
    { from: 'review', to: 'tests' },
    { from: 'fix', to: 'report' },
    { from: 'tests', to: 'report' }
  ]);
  const review = run!.nodes.find(node => node.id === 'review')!;
  expect(nodeProgress(review)).toMatchObject({ done: 1, total: 3, running: 2 });
  expect(runProgress(run!)).toEqual({ done: 1, total: 5 });
  expect(routeOf(review, [])).toMatchObject({ providerId: review.instances[0]!.providerId });
  expect(routeOf(review, [])?.effort).toBe('high');
  expect(run!.usage.inputTokens).toBe(2800);
  expect(review.instances[0]!.usage?.inputTokens).toBe(1400);
  expect(review.instances[1]!.usage).toBeNull();
  expect(shown(review.instances[0]!.output)).toContain('"bugs"');
});

test('the steps of a phase sit side by side only with room for each and the gaps between', () => {
  expect(fitsPhase(0, 1)).toBe(true);
  expect(fitsPhase(3 * STEP_MIN + 2 * STEP_GAP, 3)).toBe(true);
  expect(fitsPhase(3 * STEP_MIN + 2 * STEP_GAP - 1, 3)).toBe(false);
});

test('a started plan fans out over the first step output, ends and delivers', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0, delegationDemo: true });
  const started = await client.call('workflows.start', { threadId: 't-scheduler', plan, requestId: 'lexer' }).catch(() => null);
  // t-scheduler has no team: a plan needs the owner's delegation profiles.
  expect(started).toBeNull();
  const run = await client.call('workflows.start', { threadId: 't-trace', plan, requestId: 'lexer' });
  expect(run.launchedBy).toBe('user');
  const again = await client.call('workflows.start', { threadId: 't-trace', plan, requestId: 'lexer' });
  expect(again.id).toBe(run.id);
  const done = await until(() => client.call('workflows.get', { threadId: 't-trace', runId: run.id }), value => value.status !== 'running');
  expect(done.status).toBe('done');
  expect(done.delivered).toBe(true);
  const review = done.nodes.find(node => node.id === 'review')!;
  expect(review.instances.map(inst => inst.label)).toHaveLength(3);
  expect(review.instances.every(inst => inst.threadId && inst.status === 'done')).toBe(true);
  expect(done.nodes.find(node => node.id === 'report')!.instances[0]!.task).toContain('Summarize');
});

test('a failed step fails the run and only the owner retries it', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0, delegationDemo: true });
  const failing: WorkflowPlan = { name: 'Doomed', steps: [{ id: 'try', profile: 'implementer', task: 'Please fail now.' }, { id: 'next', profile: 'reviewer', after: ['try'], task: 'Never runs.' }] };
  const run = await client.call('workflows.start', { threadId: 't-trace', plan: failing, requestId: 'doomed' });
  const failed = await until(() => client.call('workflows.get', { threadId: 't-trace', runId: run.id }), value => value.status !== 'running');
  expect(failed.status).toBe('failed');
  expect(failed.nodes.map(node => node.status)).toEqual(['failed', 'waiting']);
  expect(retryable(failed)).toBe(true);
  client.becomes('session');
  await expect(client.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'retry', stepId: 'try' })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  client.becomes('owner');
  const retried = await client.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'retry', stepId: 'try' });
  expect(retried.status).toBe('running');
  await until(() => client.call('workflows.get', { threadId: 't-trace', runId: run.id }), value => value.status === 'failed');
});

test('retry past an archived fake child retains its reported tokens without accepting its output', async () => {
  const ctx = new FakeContext({ delayMs: 0 });
  seed(ctx);
  const workflows = ctx.workflows;
  try {
    let run!: WorkflowRun;
    workflows.hold(() => { run = workflows.start('t-trace', { name: 'Retry usage', steps: [{ id: 'check', task: 'Check.' }] }, 'retry-usage', undefined, 'user'); });
    await workflows.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'stop' });
    const oldId = run.nodes[0]!.instances[0]!.threadId!;
    const old = ctx.thread(oldId);
    old.archived = true;
    old.turns[0]!.usage = { inputTokens: 100, outputTokens: 50, cacheReadTokens: 200, cacheWriteTokens: 25, costUsdEquivalent: 0.01 };
    let retried!: Promise<unknown>;
    workflows.hold(() => { retried = workflows.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'retry' }); });
    const running = await retried as WorkflowRun;
    expect(running.nodes[0]!.instances[0]!.threadId).not.toBe(oldId);
    expect(running.usage).toEqual(old.turns[0]!.usage);
    expect(running.nodes[0]!.instances[0]!.usage).toEqual(old.turns[0]!.usage);
    await expect(workflows.call('workflows.output', { threadId: oldId, value: 'stale' })).rejects.toThrow('is not running');
    workflows.finish(run.id, 'check');
    const done = await workflows.call('workflows.get', { threadId: 't-trace', runId: run.id }) as WorkflowRun;
    expect(done.status).toBe('done');
    expect(done.usage).toEqual({ inputTokens: 1500, outputTokens: 370, cacheReadTokens: 2800, cacheWriteTokens: 25, costUsdEquivalent: 0.01 + 0.018 });
    expect(done.nodes[0]!.instances[0]!.usage).toEqual(done.usage);
  } finally { workflows.close(); ctx.agents.close(); ctx.plugins.close(); }
});

test('retrying one of two failed steps opens only that step in a new conversation', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0, delegationDemo: true });
  const pair: WorkflowPlan = { name: 'Pair', limits: { maxConcurrent: 2 }, steps: [{ id: 'left', profile: 'implementer', task: 'Please fail now.' }, { id: 'right', profile: 'implementer', task: 'Please fail now.' }] };
  const run = await client.call('workflows.start', { threadId: 't-trace', plan: pair, requestId: 'pair' });
  const failed = await until(() => client.call('workflows.get', { threadId: 't-trace', runId: run.id }), value => value.status !== 'running');
  expect(failed.nodes.map(node => node.status)).toEqual(['failed', 'failed']);
  const old = failed.nodes[0]!.instances[0]!.threadId!;
  const retried = await client.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'retry', stepId: 'left' });
  expect(retried.status).toBe('running');
  expect(retried.nodes.map(node => node.status)).toEqual(['running', 'failed']);
  expect(retried.nodes[0]!.instances[0]!.threadId).not.toBe(old);
  expect(retried.nodes[0]!.instances[0]!.previousAttempts).toEqual([expect.objectContaining({ threadId: old })]);
});

test('a failed step lets an independent step launch, and a paused run still ends its running steps', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0, delegationDemo: true });
  const narrow: WorkflowPlan = { name: 'Narrow', limits: { maxConcurrent: 1 }, steps: [{ id: 'try', profile: 'implementer', task: 'Please fail now.' }, { id: 'side', profile: 'reviewer', task: 'Waits its turn.' }] };
  const run = await client.call('workflows.start', { threadId: 't-trace', plan: narrow, requestId: 'narrow' });
  const failed = await until(() => client.call('workflows.get', { threadId: 't-trace', runId: run.id }), value => value.status !== 'running');
  expect([failed.status, failed.error]).toEqual(['failed', 'try: The turn failed']);
  expect(failed.nodes.map(node => node.status)).toEqual(['failed', 'done']);
  const side = failed.nodes[1]!.instances[0]!.threadId;
  const retried = await client.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'retry', stepId: 'try' });
  expect(retried.status).toBe('running');
  expect(retried.nodes[1]!.instances[0]!.threadId).toBe(side);
  expect(retried.nodes[1]!.status).toBe('done');
  await until(() => client.call('workflows.get', { threadId: 't-trace', runId: run.id }), value => value.status === 'failed');

  const one = await client.call('workflows.start', { threadId: 't-trace', plan: { name: 'One', steps: [{ id: 'a', task: 'Quick.' }] }, requestId: 'one' });
  await client.call('workflows.control', { threadId: 't-trace', runId: one.id, action: 'pause' });
  const done = await until(() => client.call('workflows.get', { threadId: 't-trace', runId: one.id }), value => value.status !== 'paused');
  expect(done.status).toBe('done');
});

test('Mark done stops a paused run, as the core does', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0, delegationDemo: true });
  const source = await client.call('threads.get', { threadId: 't-trace' });
  const { id: threadId } = await client.call('threads.create', { projectId: source.projectId!, providerId: source.providerId, accountId: source.accountId, model: source.model ?? undefined });
  const two = await client.call('workflows.start', { threadId, plan: { name: 'Two', steps: [{ id: 'a', task: 'Quick.' }, { id: 'b', task: 'Then {{a}}' }] }, requestId: 'two' });
  await client.call('workflows.control', { threadId, runId: two.id, action: 'pause' });
  await until(() => client.call('workflows.get', { threadId, runId: two.id }), value => value.nodes[0]!.status === 'done');
  expect((await client.call('threads.archive', { threadId, onlyIfIdle: true })).archived).toBe(true);
  expect((await client.call('workflows.get', { threadId, runId: two.id })).status).toBe('stopped');
});

test('an agent saves new templates but never replaces a saved one', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0, delegationDemo: true });
  const saved = await client.call('workflows.templates.save', { threadId: 't-trace', name: 'Lexer', plan });
  client.becomes('agent', 't-trace');
  await expect(client.call('workflows.templates.save', { threadId: 't-trace', name: 'Lexer', plan })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  await expect(client.call('workflows.templates.save', { threadId: 't-trace', name: 'Other', plan, templateId: saved.id })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  expect((await client.call('workflows.templates.save', { threadId: 't-trace', name: 'Other', plan })).id).not.toBe(saved.id);
});

test('a paired device follows, pauses and stops a run but cannot start or resume one', async ({ createClient }) => {
  const phone = await createClient({ delayMs: 0, principal: 'session', delegationDemo: true });
  const [run] = await phone.call('workflows.list', { threadId: 't-trace' });
  await expect(phone.call('workflows.start', { threadId: 't-trace', plan, requestId: 'phone' })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  await expect(phone.call('workflows.control', { threadId: 't-trace', runId: run!.id, action: 'pause' })).resolves.toMatchObject({ status: 'paused' });
  await expect(phone.call('workflows.control', { threadId: 't-trace', runId: run!.id, action: 'resume' })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  const stopped = await phone.call('workflows.control', { threadId: 't-trace', runId: run!.id, action: 'stop' });
  expect(stopped.status).toBe('stopped');
  expect(stopped.nodes.find(node => node.id === 'review')!.instances.filter(inst => inst.status === 'stopped')).toHaveLength(2);
});

test('a paired device skips a step that has not started but leaves continuing past a checkpoint to the owner', async ({ createClient }) => {
  const desk = await createClient({ delayMs: 0, coreId: 'checkpoint-desk' });
  const run = await desk.call('workflows.start', { threadId: 't-trace', requestId: 'checkpoint', plan: { name: 'Checkpoint', steps: [
    { id: 'scan', task: 'Scan.', checkpoint: true },
    { id: 'fix', after: ['scan'], task: 'Fix.', checkpoint: true },
    { id: 'lint', after: ['scan'], task: 'Lint.' },
  ] } });
  fakeCore('checkpoint-desk')!.workflows.finish(run.id, 'scan');
  const held = await desk.call('workflows.get', { threadId: 't-trace', runId: run.id });
  expect(held).toMatchObject({ status: 'running' });
  expect(held.nodes.map(node => [node.id, node.status, node.instances.length])).toEqual([['scan', 'done', 1], ['fix', 'waiting', 0], ['lint', 'waiting', 0]]);
  // The same core seen from a phone: it may skip, as it may stop, but continuing spends budget and changing a step is the owner's.
  desk.becomes('session');
  await expect(desk.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'continue' })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  await expect(desk.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'skip', stepId: 'fix' })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  await expect(desk.call('workflows.edit', { threadId: 't-trace', runId: run.id, requestId: 'phone', step: { id: 'fix', task: 'Phone.' } })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  const skipped = await desk.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'skip', stepId: 'lint' });
  expect(skipped.nodes.find(node => node.id === 'lint')).toMatchObject({ status: 'skipped', error: 'Skipped on request' });
  desk.becomes('owner');
  const edited = await desk.call('workflows.edit', { threadId: 't-trace', runId: run.id, requestId: 'edit', step: { id: 'fix', task: 'Fix only a.ts.', title: 'Fix a.ts' } });
  expect(edited.nodes.find(node => node.id === 'fix')).toMatchObject({ title: 'Fix a.ts', status: 'waiting' });
  const continued = await desk.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'continue' });
  expect(continued.nodes.find(node => node.id === 'fix')!.instances[0]).toMatchObject({ task: 'Fix only a.ts.' });
});

/** Two in-memory machines of one group; `delayMs` paces the first one's steps. */
async function pair(createClient: (options: FakeClientOptions) => Promise<FakeClient>, delayMs = 0) {
  const desk = await createClient({ delayMs, coreId: 'desk', coreName: 'desk', publicUrl: 'https://desk.test' });
  const pc = await createClient({ delayMs: 0, coreId: 'pc', coreName: 'pc', publicUrl: 'https://pc.test' });
  await desk.call('group.create', { name: 'Home' });
  await pc.call('group.join', { invite: (await desk.call('group.invite', {})).invite });
  return { desk, pc };
}

test('a step on another machine names a member of the group at check, start and extend, as the core does', async ({ createClient }) => {
  const { desk } = await pair(createClient, 10);
  const far = (machine: string): WorkflowPlan => ({ name: 'Far', steps: [{ id: 'far', machine, task: 'Read.' }] });
  await expect(desk.call('workflows.check', { threadId: 't-trace', plan: far('nowhere') })).rejects.toMatchObject({ code: RpcErrorCode.Refused, message: 'steps[0].machine: no machine nowhere in this group; the others are pc' });
  await expect(desk.call('workflows.start', { threadId: 't-trace', plan: far('desk'), requestId: 'self' })).rejects.toThrow('steps[0].machine: desk is this machine; leave --machine out');
  expect(await desk.call('workflows.list', { threadId: 't-trace' })).toEqual([]);
  // Known, the member is asked about its switch and models only when the step starts.
  await expect(desk.call('workflows.check', { threadId: 't-trace', plan: far('pc') })).resolves.toEqual({ levels: [['far']] });
  const run = await desk.call('workflows.start', { threadId: 't-trace', plan: { name: 'Here', steps: [{ id: 'here', task: 'Quick.' }] }, requestId: 'here' });
  await expect(desk.call('workflows.extend', { threadId: 't-trace', runId: run.id, requestId: 'more', steps: [{ id: 'far', machine: 'nowhere', task: 'Read.' }] })).rejects.toThrow('steps[0].machine: no machine nowhere in this group');
  await desk.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'stop' });
});

test('a step on another machine runs there as a subagent: the run names that machine and child, never a local thread, and mails nothing', async ({ createClient }) => {
  const { desk, pc } = await pair(createClient);
  await pc.call('settings.set', { groupThreads: true });
  const mail = (await desk.call('delegation.get', { threadId: 't-trace' })).messages.length;
  const plan: WorkflowPlan = { name: 'There', steps: [
    { id: 'far', machine: 'pc', task: 'List the lexer files.', output: { files: ['string'] } },
    { id: 'near', after: ['far'], task: 'Summarize {{far.files}}.' },
  ] };
  const run = await desk.call('workflows.start', { threadId: 't-trace', plan, requestId: 'there' });
  const far = run.nodes[0]!.instances[0]!;
  expect(far).toMatchObject({ status: 'running', threadId: null, machine: { name: 'pc', coreId: 'pc', turnId: null, corrections: 0 } });
  const childId = far.machine!.childId!;
  const child = await pc.call('threads.get', { threadId: childId });
  expect([child.title, child.parentThreadId, far.providerId, far.model]).toEqual(['There · far', undefined, child.providerId, child.model]);
  expect(child.messages[0]!.parts).toMatchObject([{ type: 'text', text: 'List the lexer files.' }]);
  // A step of the run, not a member of the conversation's team.
  expect((await desk.call('delegation.get', { threadId: 't-trace' })).agents.map(agent => agent.thread.id)).not.toContain(childId);

  const done = await until(() => desk.call('workflows.get', { threadId: 't-trace', runId: run.id }), value => value.status !== 'running');
  expect(done.status).toBe('done');
  expect(done.nodes[0]!.instances[0]!.machine!.turnId).toBe((await pc.call('threads.get', { threadId: childId })).turns.at(-1)!.id);
  expect((await pc.call('threads.get', { threadId: childId })).status).toBe('idle');
  const near = done.nodes[1]!.instances[0]!;
  expect([near.machine, near.threadId === null]).toEqual([undefined, false]);
  expect(near.task).toContain('src/parser/lexer.ts');
  expect((await desk.call('delegation.get', { threadId: 't-trace' })).messages).toHaveLength(mail);

  // A failed remote attempt is replaced on retry, but both children still belong to this root.
  const failedRun = await desk.call('workflows.start', { threadId: 't-trace', requestId: 'retry-there', plan: { name: 'Retry there', steps: [{ id: 'far', machine: 'pc', task: 'fail this attempt' }] } });
  const failed = await until(() => desk.call('workflows.get', { threadId: 't-trace', runId: failedRun.id }), value => value.status === 'failed');
  const firstId = failed.nodes[0]!.instances[0]!.machine!.childId!;
  const retried = await desk.call('workflows.control', { threadId: 't-trace', runId: failedRun.id, action: 'retry' });
  const nextId = retried.nodes[0]!.instances[0]!.machine!.childId!;
  expect(nextId).not.toBe(firstId);
  // The conversation archived here, every attempt there is archived as well.
  await desk.call('threads.archive', { threadId: 't-trace' });
  for (const id of [childId, firstId, nextId]) expect((await pc.call('threads.get', { threadId: id })).archived).toBe(true);
});

test('a step on another machine fails at launch while it keeps group threads off, and stops there with its run', async ({ createClient }) => {
  const { desk, pc } = await pair(createClient, 10);
  const plan: WorkflowPlan = { name: 'There', steps: [{ id: 'far', machine: 'pc', task: 'Build it.' }] };
  const run = await desk.call('workflows.start', { threadId: 't-trace', plan, requestId: 'off' });
  const failed = await until(() => desk.call('workflows.get', { threadId: 't-trace', runId: run.id }), value => value.status !== 'running');
  expect(failed.status).toBe('failed');
  expect(failed.nodes[0]!.instances[0]!.error).toContain('pc does not let the other machines of its group start threads there; propose the switch to the user with boite settings request groupThreads true --machine pc');
  expect(failed.nodes[0]!.instances[0]!.machine?.childId ?? null).toBeNull();

  await pc.call('settings.set', { groupThreads: true });
  const retried = await desk.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'retry' });
  const childId = retried.nodes[0]!.instances[0]!.machine!.childId!;
  expect((await pc.call('threads.get', { threadId: childId })).status).toBe('running');
  const stopped = await desk.call('workflows.control', { threadId: 't-trace', runId: run.id, action: 'stop' });
  expect(stopped.nodes[0]!.instances[0]!.status).toBe('stopped');
  const there = await pc.call('threads.get', { threadId: childId });
  expect([there.status, there.turns.at(-1)!.status]).toEqual(['idle', 'error']);
});

test('a step on another machine out of reach when it would end settles once that machine is back, and a stopped run stays stopped', async ({ createClient }) => {
  const { desk, pc } = await pair(createClient, 5);
  await pc.call('settings.set', { groupThreads: true });
  const machine = fakeCore('pc')!;
  const plan: WorkflowPlan = { name: 'There', steps: [{ id: 'far', machine: 'pc', task: 'Read the notes.' }] };
  const read = (runId: string) => desk.call('workflows.get', { threadId: 't-trace', runId });
  const pause = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));

  const run = await desk.call('workflows.start', { threadId: 't-trace', plan, requestId: 'away' });
  unregisterCore(machine);
  // Past the step's own time (60 ticks of 5 ms), nothing came back from there.
  await pause(450);
  expect((await read(run.id)).status).toBe('running');
  registerCore(machine);
  const done = await until(() => read(run.id), value => value.status !== 'running');
  expect(done.status).toBe('done');
  expect(done.nodes[0]!.instances[0]!.machine!.turnId).toBe((await pc.call('threads.get', { threadId: done.nodes[0]!.instances[0]!.machine!.childId! })).turns.at(-1)!.id);

  const held = await desk.call('workflows.start', { threadId: 't-trace', plan, requestId: 'stopped' });
  unregisterCore(machine);
  await pause(450);
  expect((await desk.call('workflows.control', { threadId: 't-trace', runId: held.id, action: 'stop' })).status).toBe('stopped');
  registerCore(machine);
  // Its waiting timer fires again once that machine is back, and revives nothing.
  await pause(450);
  const stopped = await read(held.id);
  expect([stopped.status, stopped.nodes[0]!.instances[0]!.status, stopped.nodes[0]!.instances[0]!.machine!.turnId]).toEqual(['stopped', 'stopped', null]);
});

test('the store follows the runs of the open thread and of its parent from a step', async ({ createStore }) => {
  const { store, client } = createStore({ delayMs: 0, delegationDemo: true });
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  await store.loadWorkflows('t-trace');
  const [seeded] = store.workflowsOf('t-trace');
  expect(seeded?.status).toBe('running');
  const step = seeded!.nodes.find(node => node.id === 'review')!.instances[1]!.threadId!;
  expect(store.isWorkflowStep(step)).toBe(true);

  await store.controlWorkflow(seeded!, 'pause');
  await until(async () => store.workflowsOf('t-trace')[0] as WorkflowRun, value => value.status === 'paused');

  const saved = await store.saveWorkflowTemplate(seeded!, 'Parser review');
  expect(saved?.name).toBe('Parser review');
  expect(store.workflowTemplates.map(template => template.name)).toEqual(['Parser review']);

  await store.open(step);
  await store.loadWorkflows(step);
  expect(store.workflowsOf(step).map(run => run.id)).toContain(seeded!.id);
});

test('a fake loop runs its fix again in the same conversation, and its reviewer approves the second round', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0, delegationDemo: true });
  const plan: WorkflowPlan = { name: 'Loop', steps: [
    { id: 'fix', profile: 'implementer', task: 'Fix it.' },
    { id: 'review', profile: 'reviewer', after: ['fix'], task: 'Review.', output: { verdict: 'string' }, repeat: { from: 'fix', until: { path: 'review.verdict', equals: 'APPROVE' }, max: 3 } }
  ] };
  const run = await client.call('workflows.start', { threadId: 't-trace', plan, requestId: 'loop' });
  const done = await until(() => client.call('workflows.get', { threadId: 't-trace', runId: run.id }), value => value.status !== 'running');
  expect(done.status).toBe('done');
  const fix = done.nodes.find(node => node.id === 'fix')!, review = done.nodes.find(node => node.id === 'review')!;
  expect([fix.round, fix.spent, review.round, review.instances[0]!.output]).toEqual([2, 1, 2, { verdict: 'APPROVE' }]);
  expect(fix.instances[0]!.threadId).toBe(fix.previous![0]!.threadId);
  expect(loopsOf(done)).toEqual([{ from: 'fix', to: 'review', body: ['fix', 'review'], round: 2, max: 3, until: { path: 'review.verdict', equals: 'APPROVE' }, state: 'over' }]);
  expect([roundLabel({ round: 2, max: 3 }), roundLabel({ round: 4, max: 3 })]).toEqual(['2/3', '4']);
});

test('the loop demo holds its fix in a live second round, the review waiting on it', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0, delegationDemo: true, loopDemo: true });
  const [run] = await client.call('workflows.list', { threadId: 't-trace' });
  expect(run!.nodes.map(node => [node.id, node.status, node.round ?? 1])).toEqual([['plan', 'done', 1], ['tests', 'done', 1], ['fix', 'running', 2], ['review', 'waiting', 2], ['report', 'waiting', 1]]);
  expect(loopsOf(run!)[0]).toMatchObject({ from: 'fix', to: 'review', state: 'live', round: 2 });
});
