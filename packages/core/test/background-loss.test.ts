import { afterEach, expect, test } from 'bun:test';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnHandle, TurnResult } from '../src/drivers/types.ts';
import { newId } from '../src/ids.ts';
import { BACKGROUND_RECOVERY } from '../src/threads/background-loss.ts';
import { CAPACITY_RETRY } from '../src/threads/turn-attempts.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';

let h: TestCore;
let restore: (() => void) | undefined;
const RECOVERY_DELAY_MS = BACKGROUND_RECOVERY.delayMs;
afterEach(async () => { await h?.stop(); restore?.(); restore = undefined; BACKGROUND_RECOVERY.delayMs = RECOVERY_DELAY_MS; });

/**
 * For a test whose prompt or rewind must reach the loss before its automatic recovery does: a loaded runner
 * can spend the 250 ms between the report and the next call, and the recovery would then take the notice.
 */
function promptFirst(): void { BACKGROUND_RECOVERY.delayMs = 60_000; }

const LINE = 'Background work did not finish before the agent process exited: "watch CI".';
type Step = (ctx: TurnContext, done: { resolve(result: TurnResult): void }) => void;

/** An echo thread whose turns follow `steps` in order, then answer done. A null step holds a regular turn until Stop. */
async function open(steps: (Step | null | undefined)[] = []) {
  h = await startTestCore();
  const prompts: string[] = [];
  const contexts: TurnContext[] = [];
  restore = setDriver('echo', { protocol: 'echo', startTurn(ctx): TurnHandle {
    prompts.push(ctx.prompt);
    contexts.push(ctx);
    const done = Promise.withResolvers<TurnResult>();
    const step = steps.shift();
    if (step) step(ctx, done);
    else if (step === undefined || ctx.turn.execution?.operation) done.resolve({ status: 'done', sessionId: 'native-1', usage: null });
    return { done: done.promise, stop() { done.resolve({ status: 'stopped', sessionId: 'native-1', usage: null }); } };
  } });
  const client = await h.connect();
  await client.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
  const { threadId } = await echoThread(h, client);
  await client.call('threads.subscribe', { threadId });
  const run = async (prompt: string) => {
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 5000);
    await client.call('turns.start', { threadId, prompt });
    return finished;
  };
  const lose = (work = ['watch CI']) => h.core.threads.backgroundLosses.report(threadId, { providerId: 'echo', sessionGeneration: 0, parentTurnId: null }, work);
  const owed = () => h.core.threads.backgroundLosses.owed(threadId);
  const recovered = () => client.next('turn.finished', turn => turn.threadId === threadId && turn.execution?.backgroundRecovery === true);
  return { client, threadId, prompts, contexts, run, lose, owed, recovered };
}

test('a Stop that lands after the agent answered keeps the notice for the next prompt', async () => {
  promptFirst();
  const t = await open([undefined, (ctx, done) => {
    h.core.journal.requestStop(ctx.turn.id);
    done.resolve({ status: 'done', sessionId: 'native-1', usage: null });
  }]);
  expect((await t.run('first')).status).toBe('done');
  t.lose();
  expect((await t.run('second')).status).toBe('stopped');
  expect(t.prompts[1]).toContain(LINE);
  expect(t.owed()).toBe(true);
  expect((await t.run('third')).status).toBe('done');
  expect(t.prompts[2]).toContain(LINE);
  expect(t.owed()).toBe(false);
});

test('a result whose turn another execution took over leaves the notice owed', async () => {
  promptFirst();
  const t = await open([undefined, (ctx, done) => {
    h.core.journal.putTurn({ ...h.core.journal.getTurn(ctx.turn.id)!, startedAt: 1 });
    done.resolve({ status: 'done', sessionId: 'native-1', usage: null });
  }]);
  expect((await t.run('first')).status).toBe('done');
  t.lose();
  await t.client.call('turns.start', { threadId: t.threadId, prompt: 'second' });
  const abandoned = async () => (await h.core.logs.query({ source: 'turns', threadId: t.threadId })).some(entry => entry.event === 'turn.settlement.abandoned');
  for (let tries = 0; !(await abandoned()) && tries < 100; tries++) await Bun.sleep(20);
  expect(await abandoned()).toBe(true);
  expect(t.prompts[1]).toContain(LINE);
  expect(t.owed()).toBe(true);
});

test('a capacity retry that continues the same session acknowledges what the first attempt sent', async () => {
  const delays = CAPACITY_RETRY.delaysMs;
  CAPACITY_RETRY.delaysMs = [5];
  promptFirst();
  try {
    const t = await open([undefined, (ctx, done) => {
      const message = ctx.emit.startMessage('assistant');
      ctx.emit.part(message, 0, { type: 'text', text: 'checking the lost job' });
      done.resolve({ status: 'error', sessionId: 'native-1', usage: null, error: 'overloaded', refusal: { kind: 'capacity' } });
    }]);
    expect((await t.run('first')).status).toBe('done');
    t.lose();
    expect((await t.run('second')).status).toBe('done');
    expect(t.prompts[1]).toContain(LINE);
    expect(t.prompts[2]).not.toContain(LINE);
    expect(t.owed()).toBe(false);
  } finally { CAPACITY_RETRY.delaysMs = delays; }
});

test('the automatic recovery gets one attempt and keeps the notice when it fails', async () => {
  const delays = CAPACITY_RETRY.delaysMs;
  CAPACITY_RETRY.delaysMs = [5];
  try {
    const t = await open([undefined, (_ctx, done) => {
      done.resolve({ status: 'error', sessionId: 'native-1', usage: null, error: 'overloaded', refusal: { kind: 'capacity' } });
    }]);
    expect((await t.run('first')).status).toBe('done');
    const recovered = t.recovered();
    t.lose();
    expect((await recovered).status).toBe('error');
    await Bun.sleep(400);
    expect(t.prompts).toHaveLength(2);
    expect(t.prompts[1]).toContain(LINE);
    expect(t.owed()).toBe(true);
    // Its own failure is no new loss: the recovery does not start itself again.
    t.lose();
    await Bun.sleep(400);
    expect(t.prompts).toHaveLength(2);
  } finally { CAPACITY_RETRY.delaysMs = delays; }
});

test('a scheduled wake does not consume the notice; the next regular prompt carries it', async () => {
  promptFirst();
  const t = await open();
  expect((await t.run('first')).status).toBe('done');
  t.lose();
  const finished = t.client.next('turn.finished', turn => turn.threadId === t.threadId, 5000);
  h.core.threads.startTurn(t.threadId, { prompt: 'wake up and check', display: 'Wake' }, { kind: 'resume', reason: 'wake' });
  expect((await finished).status).toBe('done');
  expect(t.prompts[1]).not.toContain(LINE);
  expect(t.owed()).toBe(true);
  expect((await t.run('regular')).status).toBe('done');
  expect(t.prompts[2]).toContain(LINE);
  expect(t.owed()).toBe(false);
});

test.each(['pending notice', 'idle work', 'scheduled wake'])('Stop holds later losses through a routine when coordination is off (%s)', async (beforeStop) => {
  const scheduleWake: Step = (ctx, done) => {
    const message = ctx.emit.startMessage('assistant');
    ctx.emit.part(message, 0, {
      type: 'tool', toolId: 'schedule', name: 'ScheduleWakeup', status: 'done',
      input: { prompt: 'check CI again', delaySeconds: 60 }, output: 'Next wakeup scheduled (in 60s).',
    });
    done.resolve({ status: 'done', sessionId: 'native-1', usage: null });
  };
  const t = await open(beforeStop === 'scheduled wake' ? [scheduleWake] : []);
  h.core.coordination.configure(t.threadId, { mode: 'off', resources: '', remote: false, paused: false });
  await t.run('first');
  if (beforeStop === 'pending notice') t.lose();
  else if (beforeStop === 'idle work') h.core.threads.agentState.noteBackground(t.threadId, [
    { id: 'bg-ci', kind: 'shell', description: 'watch CI', toolId: null, startedAt: Date.now() },
  ]);
  else expect(h.core.wakes.of(t.threadId)?.prompt).toBe('check CI again');
  expect((await t.client.call('turns.stop', { threadId: t.threadId })).stopped).toBe(true);
  expect(h.core.wakes.of(t.threadId)).toBeNull();
  const routine = t.client.next('turn.finished', turn => turn.threadId === t.threadId, 5000);
  h.core.threads.startTurn(t.threadId, { prompt: 'Check the calendar' }, { kind: 'routine' });
  expect((await routine).status).toBe('done');
  t.lose(['nightly build']);
  await Bun.sleep(400);
  expect(t.prompts).toHaveLength(2);
  expect(t.owed()).toBe(true);
  await t.run('continue');
  if (beforeStop === 'pending notice') expect(t.prompts.at(-1)).toContain(LINE);
  expect(t.prompts.at(-1)).toContain('"nightly build"');
  expect(t.owed()).toBe(false);
  const recovered = t.recovered();
  t.lose(['release build']);
  expect((await recovered).status).toBe('done');
});

test('a native command does not allow another automatic recovery', async () => {
  const t = await open();
  await t.run('first');
  const recovered = t.recovered();
  t.lose();
  expect((await recovered).status).toBe('done');
  await t.run('  /status');
  t.lose(['nightly build']);
  await Bun.sleep(400);
  expect(t.prompts).toHaveLength(3);
  expect(t.owed()).toBe(true);
  await t.run('continue');
  expect(t.prompts.at(-1)).toContain('"nightly build"');
  expect(t.owed()).toBe(false);
});

test('a crash after an explicit Stop still reports work that survived it, and only an ordinary prompt allows the next recovery', async () => {
  const t = await open([undefined, () => undefined]);
  expect((await t.run('first')).status).toBe('done');
  const stopping = t.client.next('turn.finished', turn => turn.threadId === t.threadId, 5000);
  await t.client.call('turns.start', { threadId: t.threadId, prompt: 'long work' });
  await waitFor(() => t.prompts.length === 2);
  await t.client.call('turns.stop', { threadId: t.threadId });
  expect((await stopping).status).toBe('stopped');
  t.lose();
  expect(t.owed()).toBe(true);
  // The Stop holds the thread for its user: no recovery starts by itself, the next prompt carries the line.
  await Bun.sleep(400);
  expect(t.prompts).toHaveLength(2);
  expect((await t.run('regular')).status).toBe('done');
  expect(t.prompts[2]).toContain(LINE);
  expect(t.owed()).toBe(false);
  const first = t.recovered();
  t.lose();
  expect((await first).status).toBe('done');
  expect(t.owed()).toBe(false);
  // The recovery relaunched work that crashes again: its own line, no second recovery.
  const recoveries = t.prompts.length;
  t.lose(['nightly build']);
  expect(t.owed()).toBe(true);
  await Bun.sleep(400);
  expect(t.prompts).toHaveLength(recoveries);
  // A wake the agent scheduled is no ordinary prompt either: a crash under it starts nothing.
  const woke = t.client.next('turn.finished', turn => turn.threadId === t.threadId, 5000);
  h.core.threads.startTurn(t.threadId, { prompt: 'wake up and check', display: 'Wake' }, { kind: 'resume', reason: 'wake' });
  const wake = await woke;
  expect(wake.status).toBe('done');
  // A long run of scheduled wakes must not erase the recovery from consideration.
  for (let offset = 1; offset <= 50; offset += 1) {
    h.core.journal.putTurn({
      ...wake, id: newId('trn_'), queuedAt: wake.queuedAt + offset,
      startedAt: wake.startedAt! + offset, finishedAt: wake.finishedAt! + offset,
    });
  }
  t.lose(['nightly build']);
  await Bun.sleep(400);
  expect(t.prompts).toHaveLength(recoveries + 1);
  // The user's next prompt carries both lines, and a later crash may start a recovery again.
  expect((await t.run('regular again')).status).toBe('done');
  expect(t.prompts.at(-1)).toContain('"nightly build"');
  expect(t.owed()).toBe(false);
  const second = t.recovered();
  t.lose(['release build']);
  expect((await second).status).toBe('done');
  expect(t.prompts.at(-1)).toContain('"release build"');
});

test('a new session carries a lost-work line once, and not at all once acknowledged', async () => {
  const t = await open();
  expect((await t.run('first')).status).toBe('done');
  const fresh = () => {
    const thread = h.core.journal.getThread(t.threadId)!;
    h.core.journal.putThread({ ...thread, sessionId: null, sessionGeneration: (thread.sessionGeneration ?? 0) + 1 });
  };
  fresh();
  const recovered = t.recovered();
  h.core.threads.backgroundLosses.report(t.threadId, { providerId: 'echo', sessionGeneration: 1, parentTurnId: null }, ['watch CI']);
  expect((await recovered).status).toBe('done');
  const recovery = t.prompts.at(-1)!;
  expect(recovery).toContain('<conversation-history>');
  expect(recovery.split(LINE).length - 1).toBe(1);
  expect(t.owed()).toBe(false);
  fresh();
  expect((await t.run('later')).status).toBe('done');
  expect(t.prompts.at(-1)).toContain('<conversation-history>');
  expect(t.prompts.at(-1)).not.toContain(LINE);
  // The transcript still shows it.
  const { messages } = await t.client.call('threads.get', { threadId: t.threadId });
  expect(messages.some(message => message.role === 'system' && message.parts.some(part => part.type === 'text' && part.displayText === LINE))).toBe(true);
});

test('Stop suppresses the active process exit, and draining suppresses all loss reports', async () => {
  const t = await open([undefined, () => undefined]);
  expect((await t.run('first')).status).toBe('done');
  await t.client.call('turns.start', { threadId: t.threadId, prompt: 'long work' });
  await waitFor(() => t.prompts.length === 2);
  const running = h.core.journal.lastTurn(t.threadId)!;
  h.core.journal.requestStop(running.id);
  t.contexts[1]!.backgroundLost?.(['work stopped with the active CLI']);
  expect(t.owed()).toBe(false);
  // The earlier process already exited and is finishing its report while the next prompt waits.
  t.contexts[0]!.backgroundLost?.(['work lost before Stop']);
  const notice = h.core.threads.backgroundLosses.notice(t.threadId, running.id, false);
  expect(notice?.text).toContain('work lost before Stop');
  void h.core.drain(1000);
  t.lose();
  expect(h.core.threads.backgroundLosses.notice(t.threadId, running.id, false)).toEqual(notice);
});

test('a keepalive ping does not take the line, and a delegated child gets no automatic recovery', async () => {
  const t = await open();
  expect((await t.run('first')).status).toBe('done');
  const conversation = h.core.journal.lastTurn(t.threadId)!;
  const ping = t.client.next('turn.finished', turn => turn.threadId === t.threadId, 5000);
  h.core.threads.startTurn(t.threadId, { prompt: 'ok', display: 'ping' }, { kind: 'keepalive' });
  expect((await ping).execution?.operation).toBe('keepalive');
  const thread = h.core.journal.getThread(t.threadId)!;
  h.core.journal.putThread({ ...thread, parentThreadId: 'thr_parent' });
  t.lose();
  const { messages } = await t.client.call('threads.get', { threadId: t.threadId });
  expect(messages.find(message => message.role === 'system' && message.parts.some(part => part.type === 'text' && part.text === LINE))?.turnId).toBe(conversation.id);
  await Bun.sleep(400);
  expect(t.prompts).toHaveLength(2);
  expect(t.owed()).toBe(true);
});

test('a raw prompt standing in for a task name is cut, and every name stays', async () => {
  const t = await open();
  expect((await t.run('first')).status).toBe('done');
  t.lose(['watch CI', `rerun ${'the flaky suite '.repeat(200)}`]);
  const { messages } = await t.client.call('threads.get', { threadId: t.threadId });
  const line = messages.flatMap(message => message.parts).find(part => part.type === 'text' && part.text.startsWith('Background work did not finish'));
  const text = line?.type === 'text' ? line.text : '';
  expect(text).toContain('"watch CI"');
  expect(text).toContain('more characters)');
  expect(text.length).toBeLessThan(1400);
});

test('a rewind into earlier history drops the owed line and its recovery wake', async () => {
  promptFirst();
  const t = await open();
  expect((await t.run('first')).status).toBe('done');
  expect((await t.run('second')).status).toBe('done');
  t.lose();
  expect(t.owed()).toBe(true);
  const target = h.core.journal.listMessages(t.threadId).filter(message => message.role === 'user').at(-1)!;
  await t.client.call('threads.rewind', { threadId: t.threadId, messageId: target.id });
  expect(t.owed()).toBe(false);
  // The rewind cancelled the wake: none is left to cancel.
  expect(h.core.threads.backgroundLosses.cancelWake(t.threadId)).toBe(false);
  expect(t.prompts).toHaveLength(2);
  expect((await t.run('edited second')).status).toBe('done');
  expect(t.prompts.at(-1)).not.toContain(LINE);
});

test('a fault while recording a loss stays in the exit callback, logged without the task names', async () => {
  const t = await open();
  expect((await t.run('first')).status).toBe('done');
  const logs: string[] = [];
  const log = h.core.log.bind(h.core);
  h.core.log = (level, message, context) => { logs.push(message); log(level, message, context); };
  const noteSystem = h.core.threads.noteSystem;
  h.core.threads.noteSystem = () => { throw new Error('disk full while writing "watch CI"'); };
  try {
    expect(() => t.contexts[0]!.backgroundLost?.(['watch CI'])).not.toThrow();
  } finally { h.core.threads.noteSystem = noteSystem; }
  // The receipt and the transcript line are written together or not at all.
  expect(t.owed()).toBe(false);
  const { messages } = await t.client.call('threads.get', { threadId: t.threadId });
  expect(messages.some(message => message.role === 'system' && message.parts.some(part => part.type === 'text' && part.text === LINE))).toBe(false);
  const failed = logs.filter(line => line.includes('background work loss'));
  expect(failed).toHaveLength(1);
  expect(failed[0]).not.toContain('watch CI');
  await Bun.sleep(400);
  expect(t.prompts).toHaveLength(1);
  // The next exit still reports.
  const recovered = t.recovered();
  t.contexts[0]!.backgroundLost?.(['watch CI']);
  expect(t.owed()).toBe(true);
  expect((await recovered).status).toBe('done');
});

test('with coordination off, a Stop of the waiting prompt still holds the earlier process\'s recovery', async () => {
  const t = await open([undefined, null]);
  expect((await t.run('first')).status).toBe('done');
  h.core.coordination.configure(t.threadId, { mode: 'off', resources: '', remote: false, paused: false });
  const stopping = t.client.next('turn.finished', turn => turn.threadId === t.threadId, 5000);
  await t.client.call('turns.start', { threadId: t.threadId, prompt: 'waits for the exit' });
  await waitFor(() => t.prompts.length === 2);
  await t.client.call('turns.stop', { threadId: t.threadId });
  expect((await stopping).status).toBe('stopped');
  // The process of the first turn finishes its exit report only now.
  t.contexts[0]!.backgroundLost?.(['watch CI']);
  expect(t.owed()).toBe(true);
  const { messages } = await t.client.call('threads.get', { threadId: t.threadId });
  expect(messages.some(message => message.role === 'system' && message.parts.some(part => part.type === 'text' && part.text === LINE))).toBe(true);
  await Bun.sleep(400);
  expect(t.prompts).toHaveLength(2);
  expect((await t.run('regular')).status).toBe('done');
  expect(t.prompts[2]).toContain(LINE);
  expect(t.owed()).toBe(false);
  // That prompt opens a fresh chance at automatic recovery.
  const recovered = t.recovered();
  t.lose(['release build']);
  expect((await recovered).status).toBe('done');
});

test('a coordination letter turn after a failed recovery leaves the notice to the next ordinary prompt', async () => {
  const delays = CAPACITY_RETRY.delaysMs;
  CAPACITY_RETRY.delaysMs = [5];
  try {
    const t = await open([undefined, (_ctx, done) => {
      done.resolve({ status: 'error', sessionId: 'native-1', usage: null, error: 'overloaded', refusal: { kind: 'capacity' } });
    }]);
    expect((await t.run('first')).status).toBe('done');
    const recovered = t.recovered();
    t.lose();
    expect((await recovered).status).toBe('error');
    expect(t.owed()).toBe(true);
    const brief = { mode: 'brief', resources: '', remote: false, paused: false } as const;
    const from = (await echoThread(h, t.client, 'Sender')).threadId;
    h.core.coordination.configure(from, brief);
    h.core.coordination.configure(t.threadId, brief);
    const letter = t.client.next('turn.finished', turn => turn.threadId === t.threadId && turn.execution?.operation === 'coordination', 5000);
    await h.core.coordination.send({ threadId: from, to: h.core.coordination.get(t.threadId).self, text: 'Status of the release?', requestId: crypto.randomUUID() });
    expect((await letter).status).toBe('done');
    expect(t.prompts[2]).toContain('Status of the release?');
    expect(t.prompts[2]).not.toContain(LINE);
    expect(t.owed()).toBe(true);
    expect((await t.run('regular')).status).toBe('done');
    expect(t.prompts[3]).toContain(LINE);
    expect(t.owed()).toBe(false);
  } finally { CAPACITY_RETRY.delaysMs = delays; }
});

test('a rewind of a failed prompt keeps a loss whose line stays in the kept history, and drops the one it cuts', async () => {
  const t = await open([undefined, (_ctx, done) => {
    done.resolve({ status: 'error', sessionId: 'native-1', usage: null, error: 'boom' });
  }]);
  // No automatic recovery here: the prompts are the ones that receive the lines.
  const loseQuietly = (work?: string[]) => { t.lose(work); h.core.threads.backgroundLosses.cancelWake(t.threadId); };
  expect((await t.run('first')).status).toBe('done');
  loseQuietly();
  expect((await t.run('second')).status).toBe('error');
  expect(t.prompts[1]).toContain(LINE);
  expect(t.owed()).toBe(true);
  // A second batch whose line lands on the failed turn, which the rewind cuts.
  loseQuietly(['nightly build']);
  const failed = h.core.journal.listMessages(t.threadId).filter(message => message.role === 'user').at(-1)!;
  await t.client.call('threads.rewind', { threadId: t.threadId, messageId: failed.id });
  expect(t.owed()).toBe(true);
  expect((await t.run('/status')).status).toBe('done');
  expect(t.prompts.at(-1)).not.toContain(LINE);
  expect(t.owed()).toBe(true);
  expect((await t.run('second again')).status).toBe('done');
  expect(t.prompts.at(-1)).toContain(LINE);
  expect(t.prompts.at(-1)).not.toContain('"nightly build"');
  expect(t.owed()).toBe(false);
});

test('retrying the latest prompt that crashed carries its lost work into the retry', async () => {
  const t = await open([undefined, (ctx, done) => {
    ctx.backgroundLost?.(['watch CI']);
    done.resolve({ status: 'error', sessionId: 'native-1', usage: null, error: 'process exited' });
  }]);
  expect((await t.run('start the build monitor')).status).toBe('done');
  const failed = await t.run('check test results');
  expect(failed.status).toBe('error');
  const prompt = h.core.journal.listMessages(t.threadId).find(message => message.turnId === failed.id && message.role === 'user')!;
  const truncated = t.client.next('message.truncated', event => event.messageId === prompt.id, 2500);
  const observed: string[] = [];
  t.client.on('message.truncated', event => { if (event.messageId === prompt.id) observed.push('cut'); });
  t.client.on('message.started', message => {
    if (message.role === 'system' && message.parts.some(part => part.type === 'text' && part.text === LINE)) observed.push('notice');
  });
  await t.client.call('threads.rewind', { threadId: t.threadId, messageId: prompt.id });
  await truncated;
  expect(t.owed()).toBe(true);
  expect(observed).toEqual(['cut']);
  const retried = await t.run('check test results');
  expect(retried.status).toBe('done');
  expect(observed).toEqual(['cut', 'notice']);
  const history = h.core.journal.listMessages(t.threadId).filter(message =>
    message.role === 'system' && message.parts.some(part => part.type === 'text' && part.text === LINE));
  expect(history).toHaveLength(1);
  expect(history[0]?.turnId).toBe(retried.id);
  expect(t.prompts.at(-1)).toContain(LINE);
  expect(t.owed()).toBe(false);
});

test('retrying the first prompt that crashed carries its lost work once', async () => {
  const t = await open([(ctx, done) => {
    ctx.backgroundLost?.(['watch CI']);
    done.resolve({ status: 'error', sessionId: 'native-1', usage: null, error: 'process exited' });
  }]);
  expect((await t.run('start the build monitor')).status).toBe('error');
  const prompt = h.core.journal.listMessages(t.threadId).find(message => message.role === 'user')!;
  await t.client.call('threads.rewind', { threadId: t.threadId, messageId: prompt.id });
  expect(t.owed()).toBe(true);
  expect((await t.run('start the build monitor')).status).toBe('done');
  expect(t.prompts.at(-1)?.split(LINE)).toHaveLength(2);
  const notices = h.core.journal.listMessages(t.threadId).filter(message =>
    message.parts.some(part => part.type === 'text' && part.text === LINE));
  expect(notices).toHaveLength(1);
  expect(t.owed()).toBe(false);
});

test.each([false, true])('editing a prompt that crashed drops its lost work (earlier turn: %s)', async (earlierTurn) => {
  const crash: Step = (ctx, done) => {
    ctx.backgroundLost?.(['watch CI']);
    done.resolve({ status: 'error', sessionId: 'native-1', usage: null, error: 'process exited' });
  };
  const t = await open(earlierTurn ? [undefined, crash] : [crash]);
  if (earlierTurn) expect((await t.run('check the build queue')).status).toBe('done');
  const failed = await t.run('start the build monitor');
  expect(failed.status).toBe('error');
  const prompt = h.core.journal.listMessages(t.threadId).find(message => message.turnId === failed.id && message.role === 'user')!;
  await t.client.call('threads.rewind', { threadId: t.threadId, messageId: prompt.id });
  expect((await t.run('write the release notes')).status).toBe('done');
  expect(t.prompts.at(-1)).not.toContain(LINE);
  expect(t.owed()).toBe(false);
  expect(h.core.journal.listMessages(t.threadId).some(message =>
    message.parts.some(part => part.type === 'text' && part.text === LINE))).toBe(false);
});
