import { afterEach, beforeEach, expect, spyOn, test } from 'bun:test';
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { ATTACHMENTS_PER_TURN, effectiveSetting, LIMIT_SWITCH_NO_QUOTA, type AccountQuota, type Attachment, type Message, type QuotaReading, type ThreadRetry } from '@boite/contracts';
import { Core } from '../src/core.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import { codexQuotaReading } from '../src/quota-details.ts';
import { openCodeQuotaWindows } from '../src/quota-readers.ts';
import { QuotaStore } from '../src/quotas.ts';
import { CAPACITY_CONTINUE_PROMPT, CAPACITY_RETRY } from '../src/threads/turn-attempts.ts';
import { LIMIT_RESUME } from '../src/threads/limit-resume.ts';
import { RESUME_TEXT } from '../src/threads/resume-text.ts';
import { echoThread, removeDir, rolledBackArchive, scriptedClaude, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';
import * as threadCwd from '../src/threads/cwd.ts';

const delays = [...CAPACITY_RETRY.delaysMs];
const limits = { ...LIMIT_RESUME };
const now = Date.now;
beforeEach(() => {
  CAPACITY_RETRY.delaysMs = [40, 40, 40];
  LIMIT_RESUME.marginMs = 0;
  LIMIT_RESUME.startDelayMs = 0;
  LIMIT_RESUME.maxStepMs = 40;
});
afterEach(() => {
  CAPACITY_RETRY.delaysMs = delays;
  Object.assign(LIMIT_RESUME, limits);
  Date.now = now;
});

/** A reset no test reaches by waiting, however slow the machine: `passReset` moves the clock over it. */
const RESET_MS = 60_000;
const LIMITED = `[usage-limit:${RESET_MS}]`;
/** Moves the core's clock past a reset planned `RESET_MS` ahead. Its timer reads the clock again within `maxStepMs`. */
function passReset(): void {
  Date.now = () => now() + RESET_MS;
}

function text(messages: Message[]): string {
  return messages.filter(message => message.role === 'assistant').flatMap(message => message.parts).map(part => part.type === 'text' ? part.text : '').join('');
}

function retryOf(h: TestCore, threadId: string): ThreadRetry | null {
  return h.core.threads.list({ includeArchived: true }).find(thread => thread.id === threadId)?.retry ?? null;
}

test.each(['explicit effort', 'legacy alias', 'overridden alias effort'])('a usage limit resumes on a model chosen by the owner with %s and reuses its receipt', async mode => {
  const h = await startTestCore({ settings: { autoResumeLimitedThreads: false } });
  const contexts: TurnContext[] = [];
  const resetsAt = Date.now() + 60_000;
  const restore = setDriver('echo', {
    protocol: 'echo',
    startTurn(ctx) {
      contexts.push(ctx);
      return { stop() {}, done: Promise.resolve(contexts.length === 1
        ? { status: 'error', sessionId: 'native', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt } }
        : { status: 'done', sessionId: 'native', usage: null }) };
    },
  });
  try {
    const client = await h.connect();
    const { threadId, accountId } = await echoThread(h, client);
    const first = await client.call('turns.start', { threadId, prompt: 'Finish the report with all attachments' });
    await waitFor(() => h.core.journal.getTurn(first.id)?.status === 'error');
    const thread = await client.call('threads.get', { threadId });
    expect(thread.retry).toBeNull();
    expect(thread.recovery).toMatchObject({ kind: 'usage-limit', turnId: first.id, resetsAt });
    const selection = { threadId, turnId: first.id, expectedSelectionVersion: thread.selectionVersion ?? 0 };
    const model = 'echo-alternate';
    const alias = 'echo-alternate-high';
    h.core.providers.require('echo').models.push({
      id: model, name: 'Alternate Echo', aliases: [{ id: alias, effort: 'high' }],
      effort: { default: 'low', levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }] },
    });
    expect(await thrown(client.call('turns.resume', { ...selection, model: 'unavailable-model' }))).toThrow('the provider does not offer this model');
    const expectedEffort = mode === 'overridden alias effort' ? 'low' : 'high';
    const requested = mode === 'legacy alias' ? { model: alias } : { model: mode === 'explicit effort' ? model : alias, effort: expectedEffort };
    const resumed = await client.call('turns.resume', { ...selection, ...requested });
    expect(resumed.execution).toMatchObject({ model, effort: expectedEffort });
    expect((await client.call('turns.resume', { ...selection, ...requested })).id).toBe(resumed.id);
    if (mode === 'overridden alias effort') {
      expect(await thrown(client.call('turns.resume', { ...selection, model: alias }))).toThrow('already resumed with another reasoning effort');
    } else {
      expect((await client.call('turns.resume', { ...selection, model: alias })).id).toBe(resumed.id);
    }
    const otherEffort = expectedEffort === 'high' ? 'low' : 'high';
    expect(await thrown(client.call('turns.resume', { ...selection, model: alias, effort: otherEffort }))).toThrow('already resumed');
    const catalog = h.core.providers.require('echo').models;
    catalog.splice(catalog.findIndex(entry => entry.id === model), 1, {
      id: model, name: 'Alternate Echo',
      effort: { default: 'low', levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }] },
    });
    expect((await client.call('turns.resume', { ...selection, ...requested })).id).toBe(resumed.id);
    if (mode === 'overridden alias effort') {
      expect(await thrown(client.call('turns.resume', { ...selection, model: alias }))).toThrow('already resumed with another reasoning effort');
    }
    expect(await thrown(client.call('turns.resume', { ...selection, model: 'echo-alternate-low' }))).toThrow('already resumed');
    expect(await thrown(client.call('turns.resume', { ...selection, ...requested, effort: otherEffort }))).toThrow('already resumed');
    await waitFor(() => h.core.journal.getTurn(resumed.id)?.status === 'done');
    expect(contexts).toHaveLength(2);
    expect(contexts[1]!.thread).toMatchObject({ accountId, model, effort: expectedEffort, sessionId: 'native' });
    expect(contexts[1]!.prompt).toContain('Finish the report with all attachments');
    expect(await client.call('threads.get', { threadId })).toMatchObject({ recovery: null, model: thread.model });
  } finally { restore(); await h.stop(); }
});

test.each(['preparation', 'attempt', 'retry'] as const)('an account signed out during %s cannot prepare or start another attempt', async phase => {
  const h = await startTestCore();
  const workspace = mkdtempSync(join(tmpdir(), 'boite-account-attempt-'));
  const entered = Promise.withResolvers<void>(), ready = Promise.withResolvers<void>();
  const prepared: string[] = [], started: TurnContext[] = [];
  const restore = setDriver('echo', {
    protocol: 'echo',
    async prepare(ctx) { prepared.push(ctx.account.status); },
    startTurn(ctx) {
      started.push(ctx);
      return { stop() {}, done: Promise.resolve(phase === 'retry' && started.length === 1
        ? { status: 'error', sessionId: null, usage: null, error: 'at capacity', refusal: { kind: 'capacity' } }
        : { status: 'done', sessionId: null, usage: null }) };
    },
  });
  const execution = h.core.sharedAccess.execution, prepare = execution.prepare.bind(execution);
  const held = spyOn(execution, 'prepare');
  try {
    const client = await h.connect();
    const project = await client.call('projects.add', { path: workspace, name: 'Account attempt' });
    const account = h.core.accounts.list().find(account => account.providerId === 'echo')!;
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id });
    let calls = 0;
    held.mockImplementation(id => {
      if (id === thread.id && ++calls === ({ preparation: 1, attempt: 2, retry: 3 })[phase]) {
        entered.resolve();
        return ready.promise;
      }
      return prepare(id);
    });
    const finished = client.next('turn.finished', turn => turn.threadId === thread.id);
    await client.call('turns.start', { threadId: thread.id, prompt: 'do not run with a signed-out account' });
    await entered.promise;
    expect(h.core.accounts.require(account.id).status).toBe('ok');
    h.core.accounts.authenticationFailed(account.id);
    ready.resolve();
    expect(await finished).toMatchObject({ status: 'error', error: expect.stringContaining('not logged in') });
    expect(prepared).toEqual(phase === 'preparation' ? [] : ['ok']);
    expect(started).toHaveLength(phase === 'retry' ? 1 : 0);
    expect(retryOf(h, thread.id)?.kind).not.toBe('capacity');
  } finally {
    ready.resolve();
    held.mockRestore();
    await h.stop();
    restore();
    await removeDir(workspace);
  }
});

test.each([1, 2])('Stop during protection preparation %i frees the scheduler slot without starting the provider', async preparation => {
  const h = await startTestCore();
  const entered = Promise.withResolvers<void>(), ready = Promise.withResolvers<void>();
  const started: TurnContext[] = [];
  const restore = setDriver('echo', {
    protocol: 'echo',
    startTurn(ctx) {
      started.push(ctx);
      return { stop() {}, done: Promise.resolve({ status: 'done', sessionId: null, usage: null }) };
    },
  });
  let calls = 0;
  const held = spyOn(h.core.sharedAccess.execution, 'prepare').mockImplementation(() => {
    if (++calls === preparation) { entered.resolve(); return ready.promise; }
  });
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const turn = await client.call('turns.start', { threadId, prompt: 'Stop before native startup' });
    await entered.promise;
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    await waitFor(() => h.core.scheduler.stopTarget(threadId) === undefined, 1200);
    expect(h.core.journal.getTurn(turn.id)?.status).toBe('stopped');
    expect(started).toHaveLength(0);
  } finally {
    ready.resolve();
    held.mockRestore();
    await h.stop();
    restore();
  }
});

test('Stop for a previous turn leaves its successor and the thread activity alone', async () => {
  const h = await startTestCore();
  const pause = spyOn(h.core.activity, 'pauseAll');
  const unwatch = spyOn(h.core.pullRequestWatches, 'endThread');
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const previous = await client.call('turns.start', { threadId, prompt: 'first' });
    await waitFor(() => h.core.journal.getTurn(previous.id)?.status === 'done');
    const active = await client.call('turns.start', { threadId, prompt: '[sleep:60000]' });
    await waitFor(() => h.core.threads.runner.handles.has(threadId));
    expect(await client.call('turns.stop', { threadId, expectedTurnId: previous.id })).toEqual({ stopped: false });
    expect(pause).not.toHaveBeenCalled();
    expect(unwatch).not.toHaveBeenCalled();
    expect(h.core.journal.getTurn(active.id)?.status).toBe('running');
    expect(await client.call('turns.stop', { threadId, expectedTurnId: active.id })).toEqual({ stopped: true });
    await waitFor(() => h.core.journal.getTurn(active.id)?.status === 'stopped');
  } finally { pause.mockRestore(); unwatch.mockRestore(); await h.stop(); }
});

test('a turn refused at capacity before writing anything tries again with the same input until it answers', async () => {
  const h = await startTestCore();
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const seen: ThreadRetry[] = [];
    client.on('thread.updated', thread => { if (thread.id === threadId && thread.retry) seen.push(thread.retry); });
    const turn = await client.call('turns.start', { threadId, prompt: '[capacity:2]hi there' });
    await waitFor(() => h.core.journal.getTurn(turn.id)?.status === 'done');
    const thread = await client.call('threads.get', { threadId });
    expect(thread.turns).toHaveLength(1);
    expect(text(thread.messages)).toContain('hi there');
    expect(text(thread.messages)).not.toContain(CAPACITY_CONTINUE_PROMPT);
    expect(seen.map(retry => [retry.kind, retry.attempt, retry.attempts])).toEqual([['capacity', 1, 3], ['capacity', 2, 3]]);
    expect(thread.retry).toBeNull();
  } finally { await h.stop(); }
});

test('a retry after a refusal that wrote nothing resumes from the totals the refused attempt left', async () => {
  const h = await startTestCore();
  const attempts: TurnContext[] = [];
  const restore = setDriver('echo', {
    protocol: 'echo',
    startTurn(ctx) {
      attempts.push(ctx);
      return { stop() {}, done: Promise.resolve(attempts.length === 1
        ? { status: 'error', sessionId: 'native-session', usage: null, error: 'at capacity', refusal: { kind: 'capacity' }, agentTotals: { costUsd: 0.1, tokens: 60 } }
        : { status: 'done', sessionId: 'native-session', usage: null }) };
    },
  });
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const turn = await client.call('turns.start', { threadId, prompt: 'hi' });
    await waitFor(() => h.core.journal.getTurn(turn.id)?.status === 'done');
    expect(attempts).toHaveLength(2);
    expect(attempts[1]!.sessionBefore).toEqual({ costUsd: 0.1, tokens: 60 });
    expect(h.core.journal.getTurn(turn.id)?.agentTotals).toEqual({ costUsd: 0.1, tokens: 60 });
  } finally { await h.stop(); restore(); }
});

test('a turn refused at capacity after writing continues with a short prompt instead of resending the request', async () => {
  const h = await startTestCore();
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const turn = await client.call('turns.start', { threadId, prompt: 'first half [capacity:1] second half' });
    await waitFor(() => h.core.journal.getTurn(turn.id)?.status === 'done');
    const answer = text((await client.call('threads.get', { threadId })).messages);
    // The echo agent writes back the prompt it gets: the second try got the continue prompt, not the request.
    expect(answer).toContain('first half');
    expect(answer).toContain(CAPACITY_CONTINUE_PROMPT);
    expect(answer).not.toContain('second half');
  } finally { await h.stop(); }
});

test('after three tries at capacity the turn fails with the refusal', async () => {
  const h = await startTestCore();
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const turn = await client.call('turns.start', { threadId, prompt: '[capacity:9]never' });
    await waitFor(() => h.core.journal.getTurn(turn.id)?.status === 'error');
    expect(h.core.journal.getTurn(turn.id)?.error).toContain('at capacity');
    expect(retryOf(h, threadId)).toBeNull();
    await h.core.logs.flush();
    const attempts = (await h.core.logs.query({ limit: 500 })).filter(record => record.threadId === threadId && record.event === 'turn.attempt.started');
    expect(attempts.length).toBe(4);
  } finally { await h.stop(); }
});

test('Stop ends a capacity wait at once and Cancel fails the turn with the refusal', async () => {
  const h = await startTestCore();
  try {
    CAPACITY_RETRY.delaysMs = [60_000, 60_000, 60_000];
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const stopped = await client.call('turns.start', { threadId, prompt: '[capacity:9]stop me' });
    await waitFor(() => retryOf(h, threadId)?.kind === 'capacity');
    expect(retryOf(h, threadId)?.at).toBeGreaterThan(Date.now() + 50_000);
    expect(h.core.journal.getThread(threadId)?.status).toBe('running');
    await client.call('turns.stop', { threadId });
    await waitFor(() => h.core.journal.getTurn(stopped.id)?.status === 'stopped');
    expect(retryOf(h, threadId)).toBeNull();

    const cancelled = await client.call('turns.start', { threadId, prompt: '[capacity:9]cancel me' });
    await waitFor(() => retryOf(h, threadId)?.turnId === cancelled.id);
    expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });
    await waitFor(() => h.core.journal.getTurn(cancelled.id)?.status === 'error');
    expect(h.core.journal.getTurn(cancelled.id)?.error).toContain('at capacity');
    expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: false });
  } finally { await h.stop(); }
});

test('a fresh core without autoResumeLimitedThreads set plans the resume by default', async () => {
  const h = await startTestCore();
  try {
    expect(h.core.settings.get().autoResumeLimitedThreads).toBeUndefined();
    expect(effectiveSetting(h.core.settings.get(), 'autoResumeLimitedThreads')).toBe(true);
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const turn = await client.call('turns.start', { threadId, prompt: LIMITED });
    await waitFor(() => retryOf(h, threadId)?.kind === 'usage-limit');
    expect(retryOf(h, threadId)?.turnId).toBe(turn.id);
    passReset();
    await waitFor(() => h.core.journal.listTurns(threadId).length === 2);
    expect(h.core.journal.listTurns(threadId)[1]!.execution?.operation).toBe('resume');
  } finally { await h.stop(); }
});

test('a usage limit failure plans nothing while automatic resume is explicitly off', async () => {
  const h = await startTestCore({ settings: { autoResumeLimitedThreads: false } });
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const turn = await client.call('turns.start', { threadId, prompt: '[usage-limit:60000]' });
    await waitFor(() => h.core.journal.getTurn(turn.id)?.status === 'error');
    await Bun.sleep(50);
    expect(retryOf(h, threadId)).toBeNull();
  } finally { await h.stop(); }
});

test('a thread stopped by a usage limit resumes once at the reset, never for a window already reset or twice for one window', async () => {
  const h = await startTestCore({ settings: { autoResumeLimitedThreads: true } });
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);

    const expired = await client.call('turns.start', { threadId, prompt: '[usage-limit:-1000]' });
    await waitFor(() => h.core.journal.getTurn(expired.id)?.status === 'error');
    await Bun.sleep(50);
    expect(retryOf(h, threadId)).toBeNull();

    const limited = await client.call('turns.start', { threadId, prompt: LIMITED });
    await waitFor(() => retryOf(h, threadId)?.kind === 'usage-limit');
    const planned = retryOf(h, threadId)!;
    expect(planned.turnId).toBe(limited.id);
    expect(planned.resetsAt).toBeGreaterThan(Date.now());
    passReset();
    await waitFor(() => h.core.journal.listTurns(threadId).length === 3);
    const resumed = h.core.journal.listTurns(threadId)[2]!;
    expect(resumed.execution?.operation).toBe('resume');
    await waitFor(() => h.core.journal.getTurn(resumed.id)?.status === 'done');
    const opening = (await client.call('threads.get', { threadId })).messages.find(message => message.turnId === resumed.id && message.role === 'system');
    expect(opening?.parts[0]?.type === 'text' ? opening.parts[0].displayText : null).toBe(RESUME_TEXT.limit.label);

    // Within two minutes of the window it already resumed after: no second resume.
    const again = await client.call('turns.start', { threadId, prompt: '[usage-limit:600]' });
    await waitFor(() => h.core.journal.getTurn(again.id)?.status === 'error');
    await Bun.sleep(900);
    expect(retryOf(h, threadId)).toBeNull();
    expect(h.core.journal.listTurns(threadId)).toHaveLength(4);
  } finally { await h.stop(); }
});

// Before, the reset was compared with the end of the failed turn's settlement: one that passed while its file
// checkpoint ran counted as a window already reset when the limit was reported, and the thread never resumed.
test('a usage limit whose reset passes while the failed turn settles still resumes the thread', async () => {
  const h = await startTestCore();
  let resetsAt = 0;
  const restoreEcho = setDriver('echo', { protocol: 'echo', startTurn() {
    if (resetsAt !== 0) return { stop() {}, done: Promise.resolve({ status: 'done' as const, sessionId: 'native', usage: null }) };
    resetsAt = Date.now() + 200;
    return { stop() {}, done: Promise.resolve({ status: 'error' as const, sessionId: 'native', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit' as const, resetsAt } }) };
  } });
  // The failed turn's file checkpoint ends only once its reset passed.
  const checkpoints = h.core.threads.codeCheckpoints;
  const end = checkpoints.end.bind(checkpoints);
  const held = spyOn(checkpoints, 'end').mockImplementationOnce((turnId, signal) => (async () => {
    await end(turnId, signal);
    while (Date.now() <= resetsAt) await Bun.sleep(resetsAt + 1 - Date.now());
  })());
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const limited = await client.call('turns.start', { threadId, prompt: 'Outline the report' });
    await waitFor(() => h.core.journal.listTurns(threadId).length === 2, 5_000);
    const resumed = h.core.journal.listTurns(threadId)[1]!;
    await waitFor(() => h.core.journal.getTurn(resumed.id)?.status === 'done');
    expect({ settledAfterReset: h.core.journal.getTurn(limited.id)!.finishedAt! > resetsAt, operation: resumed.execution?.operation, receipt: h.core.journal.turnRequest(threadId, `limit-resume_${limited.id}`)?.turn_id })
      .toEqual({ settledAfterReset: true, operation: 'resume', receipt: resumed.id });
  } finally {
    held.mockRestore();
    restoreEcho();
    await h.stop();
  }
}, 15_000);

test('a cache ping neither cancels a planned usage limit resume nor stands for the turn it resumes', async () => {
  const h = await startTestCore({ settings: { autoResumeLimitedThreads: true } });
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const limited = await client.call('turns.start', { threadId, prompt: LIMITED });
    await waitFor(() => retryOf(h, threadId)?.turnId === limited.id);
    const ping = h.core.threads.startTurn(threadId, 'ping', { kind: 'keepalive' });
    await waitFor(() => h.core.journal.getTurn(ping.id)?.status === 'done');
    expect(retryOf(h, threadId)).toMatchObject({ kind: 'usage-limit', turnId: limited.id });
    passReset();
    await waitFor(() => h.core.journal.listTurns(threadId).length === 3);
    expect(h.core.journal.listTurns(threadId)[2]!.execution?.operation).toBe('resume');
  } finally { await h.stop(); }
});

test('a planned resume is cancelled by a new message, by Stop and by Cancel', async () => {
  const h = await startTestCore({ settings: { autoResumeLimitedThreads: true } });
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const plan = async (prompt: string) => {
      const turn = await client.call('turns.start', { threadId, prompt });
      await waitFor(() => retryOf(h, threadId)?.turnId === turn.id);
    };

    await plan('[usage-limit:600000]');
    const answered = await client.call('turns.start', { threadId, prompt: 'never mind' });
    await waitFor(() => h.core.journal.getTurn(answered.id)?.status === 'done');
    expect(retryOf(h, threadId)).toBeNull();

    await plan('[usage-limit:700000]');
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    expect(retryOf(h, threadId)).toBeNull();

    await plan('[usage-limit:800000]');
    expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });
    expect(retryOf(h, threadId)).toBeNull();
    expect(h.core.journal.listTurns(threadId)).toHaveLength(4);
  } finally { await h.stop(); }
});

test('a resume refuses a thread whose model changed since the limit', async () => {
  const h = await startTestCore({ settings: { autoResumeLimitedThreads: true } });
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const turn = await client.call('turns.start', { threadId, prompt: LIMITED });
    await waitFor(() => retryOf(h, threadId)?.turnId === turn.id);
    const thread = h.core.journal.getThread(threadId)!;
    h.core.journal.putThread({ ...thread, model: 'another-model' });
    passReset();
    await waitFor(() => retryOf(h, threadId) === null);
    await Bun.sleep(100);
    expect(h.core.journal.listTurns(threadId)).toHaveLength(1);
    await h.core.logs.flush();
    const cancelled = (await h.core.logs.query({ limit: 500 })).filter(record => record.threadId === threadId && record.event === 'limit-resume.cancelled');
    expect(cancelled[0]?.message).toContain('model changed');
  } finally { await h.stop(); }
});

test.each(['account', 'model', 'provider', 'account without a reset time'])('changing the %s resumes a quota-cut turn once when the new target has room', async target => {
  const h = await startTestCore();
  const contexts: TurnContext[] = [];
  const resetsAt = Date.now() + 60_000;
  const unknownReset = target === 'account without a reset time';
  const finish = (ctx: TurnContext) => {
    contexts.push(ctx);
    return { stop() {}, done: Promise.resolve({ status: 'done' as const, sessionId: 'resumed', usage: null }) };
  };
  const restore = setDriver('echo', {
    protocol: 'echo',
    startTurn(ctx) {
      if (contexts.length > 0) return finish(ctx);
      contexts.push(ctx);
      return { stop() {}, done: Promise.resolve({ status: 'error', sessionId: 'native', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: unknownReset ? null : resetsAt } }) };
    },
  });
  const restoreClaude = setDriver('claude-sdk', { protocol: 'claude-sdk', startTurn: finish });
  try {
    const client = await h.connect();
    const { threadId, accountId } = await echoThread(h, client);
    h.core.providers.require('echo').models.push({ id: 'alternate-sonnet', name: 'Alternate' });
    if (target === 'provider') scriptedClaude(h);
    const next = target === 'model' ? { accountId, model: 'alternate-sonnet' }
      : { accountId: h.core.accounts.add({ providerId: target === 'provider' ? 'claude' : 'echo', label: 'New target' }).id };
    if (target === 'provider') {
      const dir = h.core.accounts.accountEnv(h.core.accounts.require(next.accountId), h.core.providers.require('claude'))['CLAUDE_CONFIG_DIR']!;
      mkdirSync(dir, { recursive: true });
      writeFileSync(join(dir, '.credentials.json'), JSON.stringify({ claudeAiOauth: { accessToken: 'fixture-token' } }));
      h.core.accounts.check(next.accountId);
    }
    const quota = spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => {
      if (unknownReset && id === accountId) return null;
      const row = availableQuota(id, resetsAt, target === 'provider' ? 'claude' : 'echo');
      if (target === 'model') row.windows.push({ id: 'model:Opus', label: 'Weekly · Opus', usedPercent: 100, resetsAt });
      return row;
    });
    const first = await client.call('turns.start', { threadId, prompt: 'Finish the report with all attachments' });
    if (unknownReset) {
      await waitFor(() => h.core.threads.resumes.entry(threadId)?.recovery?.detail === 'the quota reset time is unknown');
      expect(retryOf(h, threadId)).toBeNull();
    } else await waitFor(() => retryOf(h, threadId)?.turnId === first.id);

    const selected = await client.call('threads.update', { threadId, ...next });
    expect(selected.retry).toMatchObject({ kind: 'usage-limit', turnId: first.id, resetsAt: null });
    await waitFor(() => contexts.length === 2, 1_000);
    const resumed = h.core.journal.listTurns(threadId)[1]!;
    await waitFor(() => h.core.journal.getTurn(resumed.id)?.status === 'done');
    expect(resumed.execution).toMatchObject({ operation: 'resume', accountId: next.accountId, providerId: selected.providerId, model: selected.model });
    expect(contexts[1]!.prompt).toContain('Finish the report with all attachments');
    expect(quota.mock.calls.map(([id]) => id)).toEqual(unknownReset ? [accountId, next.accountId] : [next.accountId]);
    expect(retryOf(h, threadId)).toBeNull();
    await client.call('threads.update', { threadId, ...next });
    expect(h.core.journal.listTurns(threadId)).toHaveLength(2);
  } finally { restoreClaude(); restore(); await h.stop(); }
});

function availableQuota(accountId: string, resetsAt: number, providerId = 'echo'): AccountQuota {
  return {
    accountId, providerId, providerName: 'Fixture', label: 'Fixture', enabled: true,
    status: 'ready', checkedAt: Date.now(), error: null,
    windows: [{ id: 'weekly', label: 'Weekly', usedPercent: 25, resetsAt }],
  };
}

test('a Douane reading only confirms capacity for the selected model and only while fresh', async () => {
  let readError: string | null = null;
  const reset = new Date(Date.now() + 60_000).toISOString();
  const gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    // A Douane that serves Muse's native routes reports that subscription as its Meta pool.
    if (path === '/muse-code/models') return Response.json({ data: [{ id: 'muse-spark-1.3', metadata: { 'muse-code': { name: 'Muse Spark 1.3' } } }] });
    if (path === '/muse-code/responses') return new Response(null, { status: 405, headers: { Allow: 'POST' } });
    if (path !== '/v1/quotas' && path !== '/spent/v1/quotas') return new Response(null, { status: 404 });
    const available = { id: 'five-hour', used_percent: path === '/spent/v1/quotas' ? 100 : 25, reset_at: reset };
    return Response.json({ providers: [{ provider: 'claude', display: 'accounts', entries: [{
      id: 'seat', label: 'Seat', accounts: 1, status: 'ready', read_error: readError,
      windows: readError ? [] : [available, { id: 'seven-day-opus', used_percent: 100, reset_at: reset }],
    }] }, { provider: 'codex', display: 'accounts', entries: [{
      id: 'seat', label: 'Seat', accounts: 1, status: 'ready', windows: [available],
    }] }, { provider: 'meta', display: 'accounts', entries: [{
      id: 'seat', label: 'Seat', accounts: 1, status: 'ready', windows: [available],
    }] }] });
  } });
  const h = await startTestCore();
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const baseUrl = `http://127.0.0.1:${gateway.port}`;
    await client.call('subscriptionProxy.configure', {
      subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: `${baseUrl}/v1`, dashboardUrl: `${baseUrl}/admin/#quotas` },
      key: 'quota-fixture-key',
    });
    const thread = { ...h.core.threads.require(threadId), providerId: 'claude', model: 'claude-sonnet-5' };
    const quotas = h.core.threads.limitResumes;
    expect(await quotas.hasQuota({ ...thread, model: 'claude-opus-5' })).toBe(false);
    expect(await quotas.hasQuota(thread)).toBe(true);
    const openCode = { ...thread, providerId: 'opencode-v2' };
    expect(await quotas.hasQuota({ ...openCode, model: 'openai/gpt-5.3-codex' })).toBe(false);
    expect(await quotas.hasQuota({ ...openCode, model: 'douane/openai/gpt-5.3-codex' })).toBe(true);
    expect(await quotas.hasQuota({ ...thread, providerId: 'muse', model: 'muse-spark-1.3' })).toBe(true);
    readError = 'upstream quota read timed out';
    expect(await quotas.hasQuota(thread)).toBe(false);
    expect(h.core.quotas.gateway.rows()[0]?.windows[0]?.usedPercent).toBe(25);
    readError = null;
    expect(await quotas.hasQuota(thread)).toBe(true);
    const confirmedRoute = quotas.snapshot(thread);
    await client.call('subscriptionProxy.configure', {
      subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: `${baseUrl}/spent/v1`, dashboardUrl: `${baseUrl}/admin/#quotas` },
    });
    expect(await quotas.hasQuota(thread)).toBe(false);
    expect(quotas.snapshot(thread)).not.toBe(confirmedRoute);
  } finally { gateway.stop(true); await h.stop(); }
});

test('a Muse check reads the route a Douane refresh starts serving natively, with that route\'s quota', async () => {
  let native = false;
  const reset = new Date(Date.now() + 60_000).toISOString();
  const gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/muse-code/models') return native ? Response.json({ data: [{ id: 'muse-spark-1.3', metadata: { 'muse-code': { name: 'Muse Spark 1.3' } } }] }) : new Response(null, { status: 404 });
    if (path === '/muse-code/responses') return new Response(null, { status: 405, headers: { Allow: 'POST' } });
    if (path !== '/v1/quotas') return new Response(null, { status: 404 });
    return Response.json({ providers: [{ provider: 'meta', display: 'accounts', entries: [{
      id: 'seat', label: 'Seat', accounts: 1, status: 'ready', windows: [{ id: 'five-hour', used_percent: 100, reset_at: reset }],
    }] }] });
  } });
  const h = await startTestCore();
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const baseUrl = `http://127.0.0.1:${gateway.port}`;
    await client.call('subscriptionProxy.configure', {
      subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: `${baseUrl}/v1`, dashboardUrl: `${baseUrl}/admin/#quotas` },
      key: 'quota-fixture-key',
    });
    await h.core.quotas.gateway.read(true);
    const account = h.core.accounts.add({ providerId: 'muse', label: 'Muse' });
    // Muse's own CLI reported room while Douane did not serve it.
    h.core.quotas.observe(account.id, { windows: [{ id: 'five-hour', label: '5 hours', usedPercent: 20, resetsAt: Date.now() + 60_000 }] }, Date.now());
    const thread = { ...h.core.threads.require(threadId), providerId: 'muse', accountId: account.id, model: 'muse-spark-1.3' };
    expect(await h.core.threads.limitResumes.hasQuota(thread)).toBe(true);
    // Douane now serves Muse natively, from a spent Meta pool: the refresh decides the route.
    native = true;
    expect(await h.core.threads.limitResumes.hasQuota(thread)).toBe(false);
    expect(h.core.quotas.gateway.state().nativeMuse).toBe(true);
  } finally { gateway.stop(true); await h.stop(); }
});

test('a Muse check that stays on its own route reads the quota of a reconnect made during a slow Douane refresh', async () => {
  let hold: ReturnType<typeof Promise.withResolvers<void>> | null = null;
  const refreshing = Promise.withResolvers<void>();
  const reset = new Date(Date.now() + 60_000).toISOString();
  const gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/muse-code/models') return new Response(null, { status: 404 });
    if (path !== '/v1/quotas') return new Response(null, { status: 404 });
    if (hold) { refreshing.resolve(); await hold.promise; }
    return Response.json({ providers: [{ provider: 'meta', display: 'accounts', entries: [{
      id: 'seat', label: 'Seat', accounts: 1, status: 'ready', windows: [{ id: 'five-hour', used_percent: 0, reset_at: reset }],
    }] }] });
  } });
  const h = await startTestCore();
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const baseUrl = `http://127.0.0.1:${gateway.port}`;
    await client.call('subscriptionProxy.configure', {
      subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: `${baseUrl}/v1`, dashboardUrl: `${baseUrl}/admin/#quotas` },
      key: 'quota-fixture-key',
    });
    await h.core.quotas.gateway.read(true);
    const account = h.core.accounts.add({ providerId: 'muse', label: 'Muse' });
    const signedIn = { ...h.core.accounts.require(account.id), identity: 'muse@example.com' };
    h.core.journal.putAccount(signedIn);
    // The old credentials have room, the reconnected ones none.
    let used = 20;
    const reads = spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => {
      const row = availableQuota(id, Date.now() + 60_000, 'muse');
      row.windows = [{ id: 'five-hour', label: '5 hours', usedPercent: used, resetsAt: Date.now() + 60_000 }];
      return row;
    });
    hold = Promise.withResolvers<void>();
    const thread = { ...h.core.threads.require(threadId), providerId: 'muse', accountId: account.id, model: 'muse-spark-1.3' };
    const checked = h.core.threads.limitResumes.hasQuota(thread);
    await refreshing.promise;
    await Bun.sleep(20);
    // A reconnect under the same login while Douane is still answering, and Muse stays on its own route.
    used = 100;
    h.core.journal.putAccount(signedIn);
    h.core.bus.emit('accounts.updated', signedIn);
    hold.resolve();
    expect(await checked).toBe(false);
    expect(h.core.quotas.gateway.state().nativeMuse).not.toBe(true);
    expect(reads.mock.calls.length).toBeGreaterThan(0);
  } finally { hold?.resolve(); gateway.stop(true); await h.stop(); }
});

test('a separate model route needs its own quota reading', async () => {
  const h = await startTestCore();
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const thread = h.core.threads.require(threadId);
    const codex = h.core.accounts.add({ providerId: 'codex', label: 'Codex fixture' });
    const openCode = h.core.accounts.add({ providerId: 'opencode-v2', label: 'OpenCode fixture' });
    const resetsAt = Math.floor(Date.now() / 1000) + 3600;
    const sparkResetsAt = resetsAt + 1800;
    let sparkUsed = 100;
    let goUsed = 25;
    // The shape codex-cli answers to account/rateLimits/read, with its Spark bucket (openai/codex#23150).
    const window = (usedPercent: number, windowDurationMins: number, at: number) => ({ usedPercent, windowDurationMins, resetsAt: at });
    const fixture = new QuotaStore(h.core, async account => account.id === codex.id ? codexQuotaReading({
      rateLimits: { limitId: 'codex', limitName: null, primary: window(25, 300, resetsAt), secondary: window(9, 10080, resetsAt), credits: null, planType: 'pro' },
      rateLimitsByLimitId: {
        codex: { limitId: 'codex', limitName: null, primary: window(25, 300, resetsAt), secondary: window(9, 10080, resetsAt), credits: null, planType: 'pro' },
        codex_bengalfox: { limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: window(sparkUsed, 300, sparkResetsAt), secondary: window(0, 10080, resetsAt), credits: null, planType: 'pro' },
      },
    }) : openCodeQuotaWindows({ usage: { weekly: { percent: goUsed, resetInSec: 3600 } } }));
    h.core.quotas.readAccount = fixture.readAccount.bind(fixture);
    const quotas = h.core.threads.limitResumes;
    const reset = (providerId: string, accountId: string, model: string) => quotas['spentWindowReset'](providerId, accountId, model, Date.now());
    const codexThread = { ...thread, providerId: codex.providerId, accountId: codex.id, model: 'gpt-5.3-codex-spark' };
    expect(await quotas.hasQuota(codexThread)).toBe(false);
    expect(await quotas.hasQuota({ ...codexThread, model: 'gpt-5.3-codex' })).toBe(true);
    expect(await reset(codex.providerId, codex.id, 'gpt-5.3-codex-spark')).toBe(sparkResetsAt * 1000);
    expect(await reset(codex.providerId, codex.id, 'gpt-5.3-codex')).toBeNull();
    sparkUsed = 20;
    expect(await quotas.hasQuota(codexThread)).toBe(true);
    const openCodeThread = { ...thread, providerId: openCode.providerId, accountId: openCode.id };
    // OpenCode keeps its Go login beside either gateway; its other providers never borrow that quota.
    for (const kind of [null, 'cliproxyapi', 'douane'] as const) {
      h.core.settings.set({ subscriptionProxy: kind === null ? null : { enabled: true, kind, baseUrl: 'http://127.0.0.1:9/v1', dashboardUrl: 'http://127.0.0.1:9/admin/#quotas' } });
      goUsed = 25;
      expect(await quotas.hasQuota({ ...openCodeThread, model: 'openrouter/deepseek-v4' })).toBe(false);
      expect(await quotas.hasQuota({ ...openCodeThread, model: 'opencode-go/deepseek-v4' })).toBe(true);
      goUsed = 100;
      expect(await quotas.hasQuota({ ...openCodeThread, model: 'opencode-go/deepseek-v4' })).toBe(false);
      expect(await reset(openCode.providerId, openCode.id, 'opencode-go/deepseek-v4')).toBeGreaterThan(Date.now());
      expect(await reset(openCode.providerId, openCode.id, 'openrouter/deepseek-v4')).toBeNull();
    }
  } finally { await h.stop(); }
});

test.each(['stop', 'cancel', 'answer', 'archive', 'pause', 'approval', 'switch again'])('a quota check cannot resume work after %s', async action => {
  const h = await startTestCore();
  const held = Promise.withResolvers<AccountQuota>();
  const entered = Promise.withResolvers<void>();
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const account = h.core.accounts.add({ providerId: 'echo', label: 'Held quota' });
    const other = h.core.accounts.add({ providerId: 'echo', label: 'Spent quota' });
    const first = await client.call('turns.start', { threadId, prompt: '[usage-limit:60000]' });
    await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
    const resetsAt = retryOf(h, threadId)!.resetsAt!;
    const quota = spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => {
      if (id === account.id) {
        entered.resolve();
        return held.promise;
      }
      const row = availableQuota(id, resetsAt);
      row.windows[0]!.usedPercent = 100;
      row.windows[0]!.resetsAt = null;
      return row;
    });
    await client.call('threads.update', { threadId, accountId: account.id });
    await entered.promise;
    let approval: ReturnType<typeof h.core.threads.cards.requestPermission> | undefined;
    switch (action) {
      case 'stop': expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true }); break;
      case 'cancel': expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true }); break;
      case 'answer': await client.call('turns.start', { threadId, prompt: 'The task has changed' }); break;
      case 'archive': await client.call('threads.archive', { threadId }); break;
      case 'pause': h.core.delegation.configure(threadId, { ...h.core.delegation.config(threadId), paused: true }); break;
      case 'approval': approval = h.core.threads.cards.requestPermission(h.core.threads.require(threadId), first, 'fixture', {}, null); break;
      case 'switch again': await client.call('threads.update', { threadId, accountId: other.id }); break;
    }

    held.resolve(availableQuota(account.id, resetsAt));
    await waitFor(() => retryOf(h, threadId) === null);
    approval?.withdraw();
    const switchedAgain = action === 'switch again';
    const turns = h.core.journal.listTurns(threadId);
    expect(turns).toHaveLength(action === 'answer' ? 2 : 1);
    expect(turns.some(turn => turn.execution?.operation === 'resume')).toBe(false);
    expect(quota.mock.calls.map(([id]) => id)).toEqual(switchedAgain ? [account.id, other.id] : [account.id]);
    if (action === 'stop' || action === 'cancel') {
      await client.call('threads.update', { threadId, accountId: other.id });
      expect(retryOf(h, threadId)).toBeNull();
    }
    if (switchedAgain) {
      // The spent selection drops the plan, and the old reset with it.
      expect(h.core.threads.resumes.entry(threadId)?.recovery).toMatchObject({ resetsAt: null, detail: 'the selected account or model has no confirmed quota left' });
      await client.call('threads.update', { threadId, accountId: account.id });
      await waitFor(() => h.core.journal.listTurns(threadId)[1]?.status === 'done');
      expect(h.core.journal.listTurns(threadId)[1]?.execution).toMatchObject({ operation: 'resume', accountId: account.id });
    }
  } finally { held.resolve(availableQuota('unused', Date.now())); await h.stop(); }
});

const PIXEL = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';

/** The echo driver fails the first turn whose prompt has `marker` on a usage limit, and answers every other. */
function limitedOnce(resetsAt: number | null, marker = ''): { contexts: TurnContext[]; restore: () => void } {
  const contexts: TurnContext[] = [];
  let limited = false;
  const restore = setDriver('echo', {
    protocol: 'echo',
    startTurn(ctx) {
      contexts.push(ctx);
      const limit = !limited && ctx.prompt.includes(marker);
      limited ||= limit;
      return { stop() {}, done: Promise.resolve(limit
        ? { status: 'error', sessionId: 'native', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt } }
        : { status: 'done', sessionId: 'native', usage: null }) };
    },
  });
  return { contexts, restore };
}

for (const moment of ['idle', 'reset read'] as const) {
  test(`Stop on a limited thread with no resume planned (${moment}) stops no turn and still ends its eligibility`, async () => {
    const h = await startTestCore();
    const { contexts, restore } = limitedOnce(null);
    try {
      const client = await h.connect();
      const { threadId } = await echoThread(h, client);
      const other = h.core.accounts.add({ providerId: 'echo', label: 'Other seat' });
      const entered = Promise.withResolvers<void>();
      const held = Promise.withResolvers<AccountQuota | null>();
      spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => {
        if (id !== other.id) { entered.resolve(); return moment === 'idle' ? null : held.promise; }
        return availableQuota(id, Date.now() + 60_000);
      });
      const first = await client.call('turns.start', { threadId, prompt: 'Finish the report' });
      if (moment === 'idle') await waitFor(() => h.core.threads.resumes.entry(threadId)?.recovery?.detail === 'the quota reset time is unknown');
      else await entered.promise;
      expect(h.core.threads.resumes.entry(threadId)?.plan).toBeUndefined();
      expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: false });
      // A reset read only after the Stop plans nothing.
      held.resolve({ ...availableQuota(h.core.threads.require(threadId).accountId, Date.now() + 60_000), windows: [{ id: 'five-hour', label: '5 hours', usedPercent: 100, resetsAt: Date.now() + 60_000 }] });
      await Bun.sleep(20);
      expect(retryOf(h, threadId)).toBeNull();
      await client.call('threads.update', { threadId, accountId: other.id });
      await Bun.sleep(50);
      expect(retryOf(h, threadId)).toBeNull();
      expect(h.core.journal.listTurns(threadId).map(turn => turn.id)).toEqual([first.id]);
      expect(contexts).toHaveLength(1);
    } finally { restore(); await h.stop(); }
  });
}

test('a switch while the first reset is read owns the resume, which the late reading does not replace', async () => {
  const h = await startTestCore();
  const { contexts, restore } = limitedOnce(null);
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const other = h.core.accounts.add({ providerId: 'echo', label: 'Other seat' });
    const entered = Promise.withResolvers<void>();
    const held = Promise.withResolvers<AccountQuota | null>();
    spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => {
      if (id !== other.id) { entered.resolve(); return held.promise; }
      return availableQuota(id, Date.now() + 60_000);
    });
    const first = await client.call('turns.start', { threadId, prompt: 'Finish the report' });
    const accountId = h.core.threads.require(threadId).accountId;
    await entered.promise;
    await client.call('threads.update', { threadId, accountId: other.id });
    await waitFor(() => contexts.length === 2, 1_000);
    held.resolve({ ...availableQuota(accountId, Date.now() + 60_000), windows: [{ id: 'five-hour', label: '5 hours', usedPercent: 100, resetsAt: Date.now() + 60_000 }] });
    const resumed = h.core.journal.listTurns(threadId)[1]!;
    await waitFor(() => h.core.journal.getTurn(resumed.id)?.status === 'done');
    await Bun.sleep(20);
    expect(resumed.execution).toMatchObject({ operation: 'resume', accountId: other.id });
    expect(h.core.journal.turnRequest(threadId, `limit-resume_${first.id}`)?.turn_id).toBe(resumed.id);
    expect(retryOf(h, threadId)).toBeNull();
    expect(h.core.journal.listTurns(threadId)).toHaveLength(2);
  } finally { restore(); await h.stop(); }
});

for (const ingress of ['desktop send', 'terminal send', 'direct start', 'draft'] as const) {
  test(`a user prompt in the outbox during its folder check takes precedence over a switched resume (${ingress})`, async () => {
    const h = await startTestCore();
    const { contexts, restore } = limitedOnce(Date.now() + 60_000);
    const folder = Promise.withResolvers<boolean>();
    const quota = Promise.withResolvers<AccountQuota>();
    const entered = Promise.withResolvers<void>();
    let check: ReturnType<typeof spyOn> | undefined;
    let direct: Promise<unknown> | undefined;
    try {
      const client = await h.connect();
      const { threadId } = await echoThread(h, client);
      const other = h.core.accounts.add({ providerId: 'echo', label: 'Other seat' });
      const first = await client.call('turns.start', { threadId, prompt: 'Finish the report' });
      await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
      spyOn(h.core.quotas, 'readAccount').mockImplementation(() => { entered.resolve(); return quota.promise; });
      await client.call('threads.update', { threadId, accountId: other.id });
      await entered.promise;
      check = spyOn(threadCwd, 'folderPresent').mockImplementationOnce(() => folder.promise);
      if (ingress === 'desktop send') {
        const put = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0,
          value: { input: { text: '', attachments: [], paused: false, queued: [{ id: 'user-follow-up', text: 'Use the new figures instead', attachments: [] }] } } });
        expect(put.accepted).toBe(true);
      } else if (ingress === 'terminal send') {
        expect(await client.call('composer.enqueue', { threadId, prompt: 'Use the new figures instead', clientRequestId: 'terminal-follow-up' })).toMatchObject({ status: 'queued' });
      } else if (ingress === 'direct start') {
        // A client that starts the turn itself, with no outbox: its folder check is the wait.
        direct = client.call('turns.start', { threadId, prompt: 'Use the new figures instead' });
        direct.catch(() => undefined);
      } else {
        // Text the user is still typing is no send.
        const put = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0,
          value: { input: { text: 'Use the new figures', attachments: [], paused: false, queued: [] } } });
        expect(put.accepted).toBe(true);
      }
      if (ingress !== 'draft') await waitFor(() => check!.mock.calls.length === 1);
      quota.resolve(availableQuota(other.id, Date.now() + 60_000));
      if (ingress === 'draft') {
        await waitFor(() => contexts.length === 2, 1_000);
        expect(h.core.journal.listTurns(threadId)[1]?.execution).toMatchObject({ operation: 'resume', accountId: other.id });
        return;
      }
      // An outbox send cancels the resume at once; a direct start, which may still be refused, holds it until it is admitted.
      if (ingress === 'direct start') {
        await Bun.sleep(50);
        expect(retryOf(h, threadId)?.turnId).toBe(first.id);
      } else await waitFor(() => retryOf(h, threadId) === null);
      await Bun.sleep(20);
      expect(h.core.journal.turnRequest(threadId, `limit-resume_${first.id}`)).toBeNull();
      expect(h.core.journal.listTurns(threadId)).toHaveLength(1);
      folder.resolve(true);
      await direct;
      await waitFor(() => h.core.journal.listTurns(threadId)[1]?.status === 'done');
      const turns = h.core.journal.listTurns(threadId);
      expect(turns).toHaveLength(2);
      expect(turns[1]!.execution?.operation).toBeUndefined();
      expect(contexts.map(ctx => ctx.prompt.includes('Use the new figures instead'))).toEqual([false, true]);
      expect(h.core.threads.resumes.entry(threadId)?.plan).toBeUndefined();
      await Bun.sleep(20);
      expect(h.core.journal.turnRequest(threadId, `limit-resume_${first.id}`)).toBeNull();
      expect(h.core.journal.listTurns(threadId)).toHaveLength(2);
    } finally { folder.resolve(true); quota.resolve(availableQuota('none', 0)); check?.mockRestore(); restore(); await h.stop(); }
  });
}

test('a direct start refused while it prepares its uploads leaves a later switched resume free', async () => {
  const h = await startTestCore();
  const { contexts, restore } = limitedOnce(Date.now() + 60_000);
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const other = h.core.accounts.add({ providerId: 'echo', label: 'Other seat' });
    const first = await client.call('turns.start', { threadId, prompt: 'Finish the report' });
    await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
    const refusal = await client.call('turns.start', { threadId, prompt: 'Use the new figures instead', attachments: [], attachmentIds: ['upl_unknown'] }).catch(error => error);
    expect(String(refusal)).toContain('attachment upload IDs must align');
    spyOn(h.core.quotas, 'readAccount').mockResolvedValue(availableQuota(other.id, Date.now() + 60_000));
    await client.call('threads.update', { threadId, accountId: other.id });
    await waitFor(() => contexts.length === 2, 1_000);
    expect(h.core.journal.listTurns(threadId)[1]?.execution).toMatchObject({ operation: 'resume', accountId: other.id });
  } finally { restore(); await h.stop(); }
});

// A start may fail on its upload after the switch's check confirmed room, or found none, or before that check could begin.
for (const order of ['quota read first', 'no room read first, then room', 'start first', 'Stop while it waits'] as const) {
  test(`a direct start whose upload fails while a switched resume is due leaves that same resume to go out (${order})`, async () => {
    const h = await startTestCore();
    const { contexts, restore } = limitedOnce(Date.now() + 60_000);
    const upload = Promise.withResolvers<void>();
    const uploading = Promise.withResolvers<void>();
    const quota = Promise.withResolvers<AccountQuota>();
    const reading = Promise.withResolvers<void>();
    try {
      const client = await h.connect();
      const { threadId } = await echoThread(h, client);
      const other = h.core.accounts.add({ providerId: 'echo', label: 'Other seat' });
      const first = await client.call('turns.start', { threadId, prompt: 'Finish the report' });
      await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
      // The read that found no room is the first one: the next finds room.
      const reads = spyOn(h.core.quotas, 'readAccount').mockImplementation(() => {
        reading.resolve();
        return order === 'no room read first, then room' && reads.mock.calls.length > 1 ? Promise.resolve(availableQuota(other.id, Date.now() + 60_000)) : quota.promise;
      });
      const uploads = h.core.attachmentUploads;
      const resolve = uploads.resolve.bind(uploads);
      spyOn(uploads, 'resolve').mockImplementationOnce(async (...args) => { uploading.resolve(); await upload.promise; return await resolve(...args); });
      // A client starts a turn itself, with an upload that turns out unknown.
      const start = async () => {
        const direct = client.call('turns.start', { threadId, prompt: 'Use the new figures instead', attachments: [], attachmentIds: ['upl_unknown'] }).catch(error => error);
        await uploading.promise;
        return { direct };
      };
      let direct: Promise<unknown>;
      if (order === 'quota read first' || order === 'no room read first, then room') {
        await client.call('threads.update', { threadId, accountId: other.id });
        await reading.promise;
        ({ direct } = await start());
        const read = availableQuota(other.id, Date.now() + 60_000);
        quota.resolve(order === 'quota read first' ? read : { ...read, windows: read.windows.map(window => ({ ...window, usedPercent: 100 })) });
      } else {
        ({ direct } = await start());
        quota.resolve(availableQuota(other.id, Date.now() + 60_000));
        await client.call('threads.update', { threadId, accountId: other.id });
      }
      await Bun.sleep(50);
      // The resume waits for the start rather than giving way to a prompt that may never be admitted.
      expect(retryOf(h, threadId)?.turnId).toBe(first.id);
      expect(contexts).toHaveLength(1);
      const confirmed = reads.mock.calls.length;
      // A Stop meanwhile still ends it.
      if (order === 'Stop while it waits') await client.call('turns.stop', { threadId });
      upload.resolve();
      expect(String(await direct)).toContain('attachment upload IDs must align');
      if (order === 'Stop while it waits') {
        await Bun.sleep(50);
        expect(retryOf(h, threadId)).toBeNull();
        expect(contexts).toHaveLength(1);
        expect(h.core.journal.turnRequest(threadId, `limit-resume_${first.id}`)).toBeNull();
        return;
      }
      await waitFor(() => contexts.length === 2, 1_000);
      const turns = h.core.journal.listTurns(threadId);
      expect(turns).toHaveLength(2);
      expect(turns[1]!.execution).toMatchObject({ operation: 'resume', accountId: other.id });
      expect(h.core.journal.turnRequest(threadId, `limit-resume_${first.id}`)?.turn_id).toBe(turns[1]!.id);
      // Room found before the wait is read again before the resume goes.
      expect(reads.mock.calls.length).toBeGreaterThan(confirmed);
    } finally { upload.resolve(); quota.resolve(availableQuota('none', 0)); restore(); await h.stop(); }
  });
}

test('a quota read that a sign-in as someone else overtook is read again before it confirms room', async () => {
  const h = await startTestCore();
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const account = h.core.accounts.add({ providerId: 'codex', label: 'Changing login' });
    const signIn = (identity: string) => {
      const next = { ...h.core.accounts.require(account.id), identity };
      h.core.journal.putAccount(next);
      h.core.bus.emit('accounts.updated', next);
    };
    signIn('old@example.com');
    const held = Promise.withResolvers<QuotaReading>();
    const entered = Promise.withResolvers<void>();
    const reads: (string | null)[] = [];
    const store = new QuotaStore(h.core, async row => {
      reads.push(row.identity);
      if (reads.length === 1) { entered.resolve(); return held.promise; }
      return { windows: [{ id: 'primary', label: '5 hours', usedPercent: 100, resetsAt: Date.now() + 60_000 }] };
    });
    h.core.quotas.readCurrent = store.readCurrent.bind(store);
    const thread = { ...h.core.threads.require(threadId), providerId: 'codex', accountId: account.id, model: 'gpt-5.3-codex' };
    const checking = h.core.threads.limitResumes.hasQuota(thread);
    await entered.promise;
    signIn('new@example.com');
    // A check that starts after the sign-in never joins the old login's read.
    const later = h.core.threads.limitResumes.hasQuota(thread);
    held.resolve({ windows: [{ id: 'primary', label: '5 hours', usedPercent: 10, resetsAt: Date.now() + 60_000 }] });
    expect([await checking, await later]).toEqual([false, false]);
    expect(reads[0]).toBe('old@example.com');
    expect(reads.slice(1).length).toBeGreaterThan(0);
    expect(reads.slice(1).every(identity => identity === 'new@example.com')).toBe(true);
  } finally { await h.stop(); }
});

test('an owner route change on a mochi resumes its quota-cut turn once and drops the old timer', async () => {
  const h = await startTestCore();
  const resetsAt = Date.now() + RESET_MS;
  const { contexts, restore } = limitedOnce(resetsAt, 'Draft the weekly note');
  try {
    const client = await h.connect();
    h.core.providers.require('echo').models.push({ id: 'alternate-sonnet', name: 'Alternate' });
    const account = (await client.call('accounts.list', {})).find(row => row.providerId === 'echo')!;
    let agent = await client.call('agents.profile.save', { value: {
      name: 'Ada', domain: '', instructions: '', avatar: '', status: 'active',
      selection: { providerId: 'echo', accountId: account.id, model: 'echo', effort: null, permissionMode: 'default' },
    } });
    const threadId = h.core.workforce.sessionOf(agent.id)!.threadId;
    // Its introduction answers first.
    await waitFor(() => h.core.journal.listTurns(threadId).some(turn => turn.status === 'done') && !h.core.threads.isBusy(threadId));
    const first = await client.call('turns.start', { threadId, prompt: 'Draft the weekly note' });
    // A mochi's thread is not in the thread list: its row is read from the planner.
    await waitFor(() => h.core.threads.resumes.retryOf(threadId)?.turnId === first.id);
    spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000));
    const runtime = await client.call('agents.runtime.get', { agentId: agent.id });
    const route = { ...agent.selection, model: 'alternate-sonnet' };
    const asked = contexts.length;
    agent = await client.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: agent.revision, config: {
      ...runtime, defaultRoute: route, allowedRoutes: [...runtime.allowedRoutes, { ...route, id: 'alternate', name: 'Alternate' }],
    } });
    // The old reset is still a minute ahead: only the new route can resume it.
    await waitFor(() => contexts.length === asked + 1);
    // The old reset passes without a second resume.
    passReset();
    await Bun.sleep(300);
    const resumes = h.core.journal.listTurns(threadId).filter(turn => turn.execution?.operation === 'resume');
    expect(contexts).toHaveLength(asked + 1);
    expect(resumes).toHaveLength(1);
    expect(resumes[0]!.execution).toMatchObject({ model: 'alternate-sonnet' });
    expect(contexts.at(-1)!.prompt).toContain('Draft the weekly note');
    expect(h.core.threads.resumes.retryOf(threadId)).toBeNull();
  } finally { restore(); await h.stop(); }
});

test('a switch keeps the routine that opened the turn and forgets the old reset', async () => {
  const h = await startTestCore();
  const { contexts, restore } = limitedOnce(Date.now() + 60_000);
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    h.core.providers.require('echo').models.push({ id: 'alternate-sonnet', name: 'Alternate' });
    spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000));
    const first = h.core.threads.startTurn(threadId, { prompt: 'Routine: summarise the inbox', display: 'Routine' }, { kind: 'routine', requestId: 'routine-fixture' });
    await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
    const selected = await client.call('threads.update', { threadId, model: 'alternate-sonnet' });
    expect(selected.recovery).toMatchObject({ kind: 'usage-limit', turnId: first.id, resetsAt: null });
    await waitFor(() => contexts.length === 2, 1_000);
    expect(contexts[1]!.prompt).toContain('Routine: summarise the inbox');
  } finally { restore(); await h.stop(); }
});

for (const target of ['model', 'provider'] as const) {
  test(`a resume refused before admission leaves a later compatible switch eligible (${target} without images)`, async () => {
    const h = await startTestCore();
    const { contexts, restore } = limitedOnce(Date.now() + 60_000);
    const restoreClaude = setDriver('claude-sdk', { protocol: 'claude-sdk', startTurn(ctx) {
      contexts.push(ctx);
      return { stop() {}, done: Promise.resolve({ status: 'done' as const, sessionId: 'claude-native', usage: null }) };
    } });
    try {
      const client = await h.connect();
      const { threadId, accountId } = await echoThread(h, client);
      h.core.providers.require('echo').models.push({ id: 'text-only', name: 'Text only', images: false }, { id: 'alternate-sonnet', name: 'Alternate' });
      spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000, h.core.accounts.require(id).providerId));
      const first = await client.call('turns.start', { threadId, prompt: 'Describe the chart', attachments: [{ kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart.png' }] });
      await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
      if (target === 'model') await client.call('threads.update', { threadId, model: 'text-only' });
      else {
        // Another provider starts a fresh session: the chart reaches it only through the conversation's history.
        const moved = await client.call('threads.update', { threadId, accountId: textOnlyClaude(h) });
        expect([moved.providerId, moved.sessionId]).toEqual(['claude', null]);
      }
      await waitFor(() => retryOf(h, threadId) === null && /takes no images|historical images/.test(h.core.threads.resumes.entry(threadId)?.recovery?.detail ?? ''));
      expect(h.core.journal.listTurns(threadId)).toHaveLength(1);
      expect(h.core.journal.turnRequest(threadId, `limit-resume_${first.id}`)).toBeNull();
      await client.call('threads.update', { threadId, accountId, model: 'alternate-sonnet' });
      await waitFor(() => contexts.length === 2, 1_000);
      expect(contexts[1]!.provider.id).toBe('echo');
      expect(contexts[1]!.attachments.map(attachment => attachment.name)).toEqual(['chart.png']);
      expect(h.core.journal.listTurns(threadId)).toHaveLength(2);
    } finally { restoreClaude(); restore(); await h.stop(); }
  });
}

/** A Claude seat that takes no images, signed in with a fixture token. */
function textOnlyClaude(h: TestCore, images = false): string {
  scriptedClaude(h);
  const claude = h.core.providers.require('claude');
  claude.capabilities = { ...claude.capabilities, images };
  const seat = h.core.accounts.add({ providerId: 'claude', label: images ? 'Claude seat' : 'Text-only seat' });
  const dir = h.core.accounts.accountEnv(seat, claude)['CLAUDE_CONFIG_DIR']!;
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, '.credentials.json'), JSON.stringify({ claudeAiOauth: { accessToken: 'fixture-token' } }));
  h.core.accounts.check(seat.id);
  return seat.id;
}

test('a resume on a restored session that takes images sends the request and each of its images once', async () => {
  const h = await startTestCore();
  const { restore } = limitedOnce(Date.now() + 60_000, 'Describe the chart');
  const claudeContexts: TurnContext[] = [];
  const restoreClaude = setDriver('claude-sdk', { protocol: 'claude-sdk', startTurn(ctx) {
    claudeContexts.push(ctx);
    return { stop() {}, done: Promise.resolve({ status: 'done' as const, sessionId: 'claude-native', usage: null }) };
  } });
  try {
    const client = await h.connect();
    const { threadId, accountId } = await echoThread(h, client);
    spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000, h.core.accounts.require(id).providerId));
    const seat = textOnlyClaude(h, true);
    await client.call('threads.update', { threadId, accountId: seat });
    const outline = await client.call('turns.start', { threadId, prompt: 'Outline the report' });
    await waitFor(() => h.core.journal.getTurn(outline.id)?.status === 'done');
    await client.call('threads.update', { threadId, accountId });
    // An earlier exchange the session missed carries an image of its own.
    const sketch = await client.call('turns.start', { threadId, prompt: 'Keep this sketch in mind', attachments: [{ kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'sketch.png' }] });
    await waitFor(() => h.core.journal.getTurn(sketch.id)?.status === 'done');
    const first = await client.call('turns.start', { threadId, prompt: 'Describe the chart', attachments: [{ kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart.png' }] });
    await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
    const back = await client.call('threads.update', { threadId, accountId: seat });
    expect([back.providerId, back.sessionId]).toEqual(['claude', 'claude-native']);
    await waitFor(() => claudeContexts.length === 2, 1_000);
    const resumed = claudeContexts[1]!;
    expect(resumed.prompt).toContain('Describe the chart');
    expect(resumed.prompt).toContain('Keep this sketch in mind');
    expect(resumed.attachments.map(attachment => attachment.name).sort()).toEqual(['chart.png', 'sketch.png']);
  } finally { restoreClaude(); restore(); await h.stop(); }
});

// A fresh session, and a restored one whose native load fails, read the request from history: it goes first there too.
for (const session of ['restored', 'fresh', 'restored, native load failed'] as const) test(`a resume on a ${session} session keeps its request's image when newer missed images fill the turn`, async () => {
  const h = await startTestCore();
  let limited = false;
  // The limited turn took screenshots before the limit: as many images as one turn carries, newer than the request.
  const restoreEcho = setDriver('echo', { protocol: 'echo', startTurn(ctx) {
    const limit = !limited && ctx.prompt.includes('Describe the chart');
    limited ||= limit;
    if (limit) {
      const id = ctx.emit.startMessage('assistant');
      for (let index = 0; index < ATTACHMENTS_PER_TURN; index++) ctx.emit.part(id, index, { type: 'image', mimeType: 'image/png', data: PIXEL, alt: `shot-${index}.png` });
      ctx.emit.complete(id, 'complete');
    }
    return { stop() {}, done: Promise.resolve(limit
      ? { status: 'error' as const, sessionId: 'native', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit' as const, resetsAt: Date.now() + 60_000 } }
      : { status: 'done' as const, sessionId: 'native', usage: null }) };
  } });
  const sent: Promise<{ prompt: string; attachments: { name?: string | null | undefined }[] }>[] = [];
  const restoreClaude = setDriver('claude-sdk', { protocol: 'claude-sdk', startTurn(ctx) {
    const fallback = session === 'restored, native load failed' && ctx.prompt.includes('Describe the chart');
    sent.push(Promise.resolve(fallback ? ctx.continuation!() : ctx));
    return { stop() {}, done: Promise.resolve({ status: 'done' as const, sessionId: 'claude-native', usage: null }) };
  } });
  try {
    const client = await h.connect();
    const { threadId, accountId } = await echoThread(h, client);
    spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000, h.core.accounts.require(id).providerId));
    const seat = textOnlyClaude(h, true);
    if (session !== 'fresh') {
      await client.call('threads.update', { threadId, accountId: seat });
      const outline = await client.call('turns.start', { threadId, prompt: 'Outline the report' });
      await waitFor(() => h.core.journal.getTurn(outline.id)?.status === 'done');
      await client.call('threads.update', { threadId, accountId });
    }
    const first = await client.call('turns.start', { threadId, prompt: 'Describe the chart', attachments: [{ kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart.png' }] });
    await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
    const back = await client.call('threads.update', { threadId, accountId: seat });
    expect(back.sessionId).toBe(session === 'fresh' ? null : 'claude-native');
    const turns = session === 'fresh' ? 1 : 2;
    await waitFor(() => sent.length === turns, 1_000);
    const resumed = await sent[turns - 1]!;
    expect(resumed.prompt).toContain('Describe the chart');
    if (session !== 'restored') expect(resumed.prompt).toContain('<conversation-history>');
    if (session === 'restored, native load failed') expect(resumed.prompt).toContain('Outline the report');
    const names = resumed.attachments.map(attachment => attachment.name);
    expect(names.filter(name => name === 'chart.png')).toEqual(['chart.png']);
    expect(names).toHaveLength(ATTACHMENTS_PER_TURN);
  } finally { restoreClaude(); restoreEcho(); await h.stop(); }
});

// The first resume opened a fresh session, so its own note carries no image: a second resume still finds the request's.
for (const session of ['restored', 'fresh'] as const) test(`a second resume, on a ${session} session after a first one that hit the limit too, keeps the request's image once when newer images fill the turn`, async () => {
  const h = await startTestCore();
  let limited = false;
  const echoContexts: TurnContext[] = [];
  // The limited turn took screenshots before the limit: as many images as one turn carries, newer than the request.
  const restoreEcho = setDriver('echo', { protocol: 'echo', startTurn(ctx) {
    echoContexts.push(ctx);
    const limit = !limited && ctx.prompt.includes('Describe the chart');
    limited ||= limit;
    if (limit) {
      const id = ctx.emit.startMessage('assistant');
      for (let index = 0; index < ATTACHMENTS_PER_TURN; index++) ctx.emit.part(id, index, { type: 'image', mimeType: 'image/png', data: PIXEL, alt: `shot-${index}.png` });
      ctx.emit.complete(id, 'complete');
    }
    return { stop() {}, done: Promise.resolve(limit
      ? { status: 'error' as const, sessionId: 'native', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit' as const, resetsAt: Date.now() + 60_000 } }
      : { status: 'done' as const, sessionId: 'native', usage: null }) };
  } });
  // The first resume, on a Claude seat that never ran the thread, hits a limit of its own.
  const claudeContexts: TurnContext[] = [];
  const restoreClaude = setDriver('claude-sdk', { protocol: 'claude-sdk', startTurn(ctx) {
    claudeContexts.push(ctx);
    const limit = claudeContexts.length === 1;
    return { stop() {}, done: Promise.resolve(limit
      ? { status: 'error' as const, sessionId: 'claude-native', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit' as const, resetsAt: Date.now() + 120_000 } }
      : { status: 'done' as const, sessionId: 'claude-native', usage: null }) };
  } });
  try {
    const client = await h.connect();
    const { threadId, accountId } = await echoThread(h, client);
    spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000, h.core.accounts.require(id).providerId));
    const seat = textOnlyClaude(h, true);
    const spare = h.core.accounts.add({ providerId: 'echo', label: 'Spare seat' });
    const outline = await client.call('turns.start', { threadId, prompt: 'Outline the report' });
    await waitFor(() => h.core.journal.getTurn(outline.id)?.status === 'done');
    const first = await client.call('turns.start', { threadId, prompt: 'Describe the chart', attachments: [{ kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart.png' }] });
    await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
    expect((await client.call('threads.update', { threadId, accountId: seat })).sessionId).toBeNull();
    await waitFor(() => claudeContexts.length === 1 && h.core.journal.listTurns(threadId)[2]?.status === 'error', 1_000);
    const second = h.core.journal.listTurns(threadId)[2]!;
    expect(second.execution?.operation).toBe('resume');
    expect(claudeContexts[0]!.attachments.filter(attachment => attachment.name === 'chart.png')).toHaveLength(1);
    await waitFor(() => retryOf(h, threadId)?.turnId === second.id);
    const back = await client.call('threads.update', { threadId, accountId: session === 'restored' ? accountId : spare.id });
    expect(back.sessionId).toBe(session === 'restored' ? 'native' : null);
    await waitFor(() => echoContexts.length === 3, 1_000);
    const resumed = echoContexts[2]!;
    expect(h.core.journal.turnRequest(threadId, `limit-resume_${second.id}`)).not.toBeNull();
    expect(resumed.prompt).toContain('Describe the chart');
    const names = resumed.attachments.map(attachment => attachment.name);
    expect(names.filter(name => name === 'chart.png')).toEqual(['chart.png']);
    expect(names).toHaveLength(ATTACHMENTS_PER_TURN);
  } finally { restoreClaude(); restoreEcho(); await h.stop(); }
});

// A restart cuts the first resume, which opened a fresh session: the handoff that continues it still sends the request's image, once.
test('a restart handoff of a resume that opened a fresh session sends the request\'s image once', async () => {
  const h = await startTestCore();
  // The limited turn took screenshots before the limit; the resume on the spare seat runs until the restart stops it.
  const contexts: TurnContext[] = [];
  const restoreEcho = setDriver('echo', { protocol: 'echo', startTurn(ctx) {
    contexts.push(ctx);
    if (contexts.length === 1) {
      const id = ctx.emit.startMessage('assistant');
      for (let index = 0; index < ATTACHMENTS_PER_TURN; index++) ctx.emit.part(id, index, { type: 'image', mimeType: 'image/png', data: PIXEL, alt: `shot-${index}.png` });
      ctx.emit.complete(id, 'complete');
      return { stop() {}, done: Promise.resolve({ status: 'error' as const, sessionId: 'native', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit' as const, resetsAt: Date.now() + 60_000 } }) };
    }
    if (contexts.length > 2) return { stop() {}, done: Promise.resolve({ status: 'done' as const, sessionId: 'spare-native', usage: null }) };
    const stopped = Promise.withResolvers<TurnResult>();
    return { stop() { stopped.resolve({ status: 'stopped', sessionId: 'spare-native', usage: null }); }, done: stopped.promise };
  } });
  let next: Core | undefined;
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000));
    const spare = h.core.accounts.add({ providerId: 'echo', label: 'Spare seat' });
    const first = await client.call('turns.start', { threadId, prompt: 'Describe the chart', attachments: [{ kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart.png' }] });
    await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
    expect((await client.call('threads.update', { threadId, accountId: spare.id })).sessionId).toBeNull();
    await waitFor(() => contexts.length === 2, 1_000);
    const cut = h.core.journal.listTurns(threadId)[1]!;
    expect(cut.execution?.operation).toBe('resume');
    // What the restart does to a running turn: stop it, and hand it to the next core.
    h.core.scheduler.stop(threadId);
    await waitFor(() => h.core.journal.getTurn(cut.id)?.status === 'stopped');
    h.core.journal.setSetting('restart-handoff', { at: Date.now(), turns: [{ turnId: cut.id, threadId, was: 'running' }] });
    client.close();
    await h.server.stop();
    await h.core.close();

    next = new Core({ dataDir: h.dataDir, token: h.token });
    // As the server does once it listens.
    next.threads.handoff.resume();
    await waitFor(() => contexts.length === 3, 5_000);
    const resumed = contexts[2]!;
    expect(resumed.turn.execution?.operation).toBe('resume');
    expect(resumed.prompt).toContain('Describe the chart');
    const names = resumed.attachments.map(attachment => attachment.name);
    expect(names.filter(name => name === 'chart.png')).toEqual(['chart.png']);
  } finally {
    restoreEcho();
    if (next) { await next.close(); await removeDir(h.dataDir); } else await h.stop();
  }
});

// The resume at the reset, on the session that ran the request, carries a copy of the request's image in its note. A restart
// cuts it, and the handoff's native load fails: the fresh session reads both the request and that copy from history.
test('a restart handoff whose native load fails sends once the request\'s image a cut resume copied into its note', async () => {
  const h = await startTestCore();
  const contexts: TurnContext[] = [];
  const sent: Promise<{ prompt: string; attachments: { name?: string | null | undefined }[] }>[] = [];
  const restoreEcho = setDriver('echo', { protocol: 'echo', startTurn(ctx) {
    contexts.push(ctx);
    // The limited turn took two screenshots before the limit, the same bytes as the chart: separate images all the same.
    if (contexts.length === 2) {
      const id = ctx.emit.startMessage('assistant');
      for (let index = 0; index < 2; index++) ctx.emit.part(id, index, { type: 'image', mimeType: 'image/png', data: PIXEL, alt: `shot-${index}.png` });
      ctx.emit.complete(id, 'complete');
      return { stop() {}, done: Promise.resolve({ status: 'error' as const, sessionId: 'native', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit' as const, resetsAt: Date.now() + 200 } }) };
    }
    // The resume at the reset runs until the restart stops it.
    if (contexts.length === 3) {
      const stopped = Promise.withResolvers<TurnResult>();
      return { stop() { stopped.resolve({ status: 'stopped', sessionId: 'native', usage: null }); }, done: stopped.promise };
    }
    // The handoff's native load fails: the agent gets the fresh session's input.
    sent.push(Promise.resolve(contexts.length === 4 ? ctx.continuation!() : ctx));
    return { stop() {}, done: Promise.resolve({ status: 'done' as const, sessionId: 'native', usage: null }) };
  } });
  let next: Core | undefined;
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const outline = await client.call('turns.start', { threadId, prompt: 'Outline the report' });
    await waitFor(() => h.core.journal.getTurn(outline.id)?.status === 'done');
    const first = await client.call('turns.start', { threadId, prompt: 'Describe the chart', attachments: [{ kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart.png' }] });
    await waitFor(() => contexts.length === 3, 5_000);
    const cut = h.core.journal.listTurns(threadId).at(-1)!;
    expect(cut.execution?.operation).toBe('resume');
    expect(h.core.journal.turnRequest(threadId, `limit-resume_${first.id}`)?.turn_id).toBe(cut.id);
    // The saved session's resume carries the request's image itself, and its note keeps the copy.
    expect(contexts[2]!.attachments.map(attachment => attachment.name)).toEqual(['chart.png']);
    const note = h.core.journal.listMessages(threadId).find(message => message.turnId === cut.id && message.role === 'system')!;
    expect(note.parts.filter(part => part.type === 'image').map(part => part.type === 'image' ? part.alt : null)).toEqual(['chart.png']);
    h.core.scheduler.stop(threadId);
    await waitFor(() => h.core.journal.getTurn(cut.id)?.status === 'stopped');
    h.core.journal.setSetting('restart-handoff', { at: Date.now(), turns: [{ turnId: cut.id, threadId, was: 'running' }] });
    client.close();
    await h.server.stop();
    await h.core.close();

    next = new Core({ dataDir: h.dataDir, token: h.token });
    next.threads.handoff.resume();
    await waitFor(() => sent.length === 2, 5_000);
    const resumed = await sent[1]!;
    expect(resumed.prompt).toContain('<conversation-history>');
    expect(resumed.prompt).toContain('Describe the chart');
    // The request's image once, then the screenshots: none dropped for having the same bytes.
    expect(resumed.attachments.map(attachment => attachment.name)).toEqual(['chart.png', 'shot-0.png', 'shot-1.png']);
  } finally {
    restoreEcho();
    if (next) { await next.close(); await removeDir(h.dataDir); } else await h.stop();
  }
});

// Two images the user sent with the request have the same bytes under two names; the limited turn then took a turn's worth of screenshots.
test('a restart handoff whose native load fails keeps two request images with the same bytes when newer images fill the turn', async () => {
  const h = await startTestCore();
  const contexts: TurnContext[] = [];
  const sent: Promise<{ attachments: { name?: string | null | undefined }[] }>[] = [];
  const restoreEcho = setDriver('echo', { protocol: 'echo', startTurn(ctx) {
    contexts.push(ctx);
    if (contexts.length === 1) {
      const id = ctx.emit.startMessage('assistant');
      for (let index = 0; index < ATTACHMENTS_PER_TURN; index++) ctx.emit.part(id, index, { type: 'image', mimeType: 'image/png', data: PIXEL, alt: `shot-${index}.png` });
      ctx.emit.complete(id, 'complete');
      return { stop() {}, done: Promise.resolve({ status: 'error' as const, sessionId: 'native', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit' as const, resetsAt: Date.now() + 200 } }) };
    }
    if (contexts.length === 2) {
      const stopped = Promise.withResolvers<TurnResult>();
      return { stop() { stopped.resolve({ status: 'stopped', sessionId: 'native', usage: null }); }, done: stopped.promise };
    }
    sent.push(Promise.resolve(contexts.length === 3 ? ctx.continuation!() : ctx));
    return { stop() {}, done: Promise.resolve({ status: 'done' as const, sessionId: 'native', usage: null }) };
  } });
  let next: Core | undefined;
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    await client.call('turns.start', { threadId, prompt: 'Compare the charts', attachments: [
      { kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart.png' },
      { kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart-copy.png' },
    ] });
    await waitFor(() => contexts.length === 2, 5_000);
    const cut = h.core.journal.listTurns(threadId).at(-1)!;
    expect(contexts[1]!.attachments.map(attachment => attachment.name)).toEqual(['chart.png', 'chart-copy.png']);
    h.core.scheduler.stop(threadId);
    await waitFor(() => h.core.journal.getTurn(cut.id)?.status === 'stopped');
    h.core.journal.setSetting('restart-handoff', { at: Date.now(), turns: [{ turnId: cut.id, threadId, was: 'running' }] });
    client.close();
    await h.server.stop();
    await h.core.close();

    next = new Core({ dataDir: h.dataDir, token: h.token });
    next.threads.handoff.resume();
    await waitFor(() => sent.length === 1, 5_000);
    const names = (await sent[0]!).attachments.map(attachment => attachment.name);
    expect(names.filter(name => name === 'chart.png' || name === 'chart-copy.png')).toEqual(['chart.png', 'chart-copy.png']);
    expect(names).toHaveLength(ATTACHMENTS_PER_TURN);
  } finally {
    restoreEcho();
    if (next) { await next.close(); await removeDir(h.dataDir); } else await h.stop();
  }
});

/**
 * A usage limit resume on a second seat, cut by a restart: the request hits the limit on the thread's own seat, the
 * switch to the second resumes it there until the restart stops it, and the handoff record carries it. A resume
 * runs until stopped; a prompt of the user's answers at once.
 */
async function cutQuotaResume(h: TestCore, images: Attachment[] = []) {
  const contexts: TurnContext[] = [];
  const restore = setDriver('echo', { protocol: 'echo', startTurn(ctx) {
    contexts.push(ctx);
    if (contexts.length === 1) return { stop() {}, done: Promise.resolve({ status: 'error' as const, sessionId: 'native', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit' as const, resetsAt: Date.now() + 60_000 } }) };
    if (ctx.turn.execution?.operation === undefined) return { stop() {}, done: Promise.resolve({ status: 'done' as const, sessionId: 'native', usage: null }) };
    const stopped = Promise.withResolvers<TurnResult>();
    return { stop() { stopped.resolve({ status: 'stopped', sessionId: 'native', usage: null }); }, done: stopped.promise };
  } });
  const client = await h.connect();
  const { threadId } = await echoThread(h, client);
  const seat = h.core.accounts.add({ providerId: 'echo', label: 'Second seat' });
  const room = spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000));
  const first = await client.call('turns.start', { threadId, prompt: 'Finish the report', attachments: images });
  await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
  await client.call('threads.update', { threadId, accountId: seat.id });
  await waitFor(() => contexts.length === 2 && h.core.journal.listTurns(threadId)[1]?.status === 'running', 1_000);
  room.mockRestore();
  const cut = h.core.journal.listTurns(threadId)[1]!;
  expect(h.core.journal.turnRequest(threadId, `limit-resume_${first.id}`)?.turn_id).toBe(cut.id);
  h.core.scheduler.stop(threadId);
  await waitFor(() => h.core.journal.getTurn(cut.id)?.status === 'stopped');
  h.core.journal.setSetting('restart-handoff', { at: Date.now(), turns: [{ turnId: cut.id, threadId, was: 'running' }] });
  return { client, contexts, restore, threadId, seat, first, cut };
}

async function closeCore(h: TestCore, client: { close(): void }): Promise<void> {
  client.close();
  await h.server.stop();
  await h.core.close();
}

function spentQuota(accountId: string): AccountQuota {
  const row = availableQuota(accountId, Date.now() + 60_000);
  row.windows[0]!.usedPercent = 100;
  return row;
}

// The first handoff continues the quota resume on the selection it ran: a later one still knows it as one.
for (const record of ['recorded', 'older'] as const) test(`a second restart handoff of a quota resume checks the quota of the selection the thread moved to (origin ${record})`, async () => {
  const h = await startTestCore();
  const { client, restore, threadId, cut } = await cutQuotaResume(h);
  const spent = h.core.accounts.add({ providerId: 'echo', label: 'Spent seat' });
  const reads = spyOn(QuotaStore.prototype, 'readAccount').mockImplementation(async id => id === spent.id ? spentQuota(id) : availableQuota(id, Date.now() + 60_000));
  let middle: TestCore | undefined;
  let last: Core | undefined;
  try {
    await closeCore(h, client);
    // The next core continues it on the same seat, and that continuation is cut again.
    middle = await startTestCore({ dataDir: h.dataDir });
    const core = middle.core;
    await waitFor(() => core.journal.listTurns(threadId)[2]?.status === 'running', 5_000);
    const handed = core.journal.listTurns(threadId)[2]!;
    expect(core.journal.turnRequest(threadId, `restart_${cut.id}`)?.turn_id).toBe(handed.id);
    expect(handed.execution?.effectiveModel).toBeUndefined();
    expect(reads).not.toHaveBeenCalled();
    core.scheduler.stop(threadId);
    await waitFor(() => core.journal.getTurn(handed.id)?.status === 'stopped');
    const second = await middle.connect();
    await second.call('threads.update', { threadId, accountId: spent.id });
    // A core from before quota origins were recorded left the continuation without one.
    if (record === 'older') {
      const { quotaResume: _, ...execution } = core.journal.getTurn(handed.id)!.execution!;
      core.journal.putTurn({ ...core.journal.getTurn(handed.id)!, execution });
    } else expect(core.journal.getTurn(handed.id)!.execution?.quotaResume).toBe(true);
    core.journal.setSetting('restart-handoff', { at: Date.now(), turns: [{ turnId: handed.id, threadId, was: 'running' }] });
    await closeCore(middle, second);

    last = new Core({ dataDir: h.dataDir, token: h.token });
    const reopened = last;
    reopened.threads.handoff.resume();
    await waitFor(() => reopened.threads.resumes.entry(threadId)?.recovery?.detail === LIMIT_SWITCH_NO_QUOTA, 5_000);
    expect(reads.mock.calls.map(([id]) => id)).toContain(spent.id);
    expect(reopened.journal.turnRequest(threadId, `restart_${handed.id}`)).toBeNull();
    expect(reopened.journal.listTurns(threadId)).toHaveLength(3);
  } finally {
    reads.mockRestore();
    restore();
    if (last) { await last.close(); await removeDir(h.dataDir); } else if (middle) await middle.stop(); else await h.stop();
  }
});

// The user's prompt, still checking its folder when the restart's quota check confirms room, goes first; refused, it leaves the continuation to go.
for (const outcome of ['admitted', 'refused', 'outbox'] as const) test(`a user send preparing while a restart's quota check reads takes precedence over a cut quota resume (${outcome})`, async () => {
  const h = await startTestCore();
  const { client, contexts, restore, threadId, cut } = await cutQuotaResume(h);
  const target = h.core.accounts.add({ providerId: 'echo', label: 'Third seat' });
  await client.call('threads.update', { threadId, accountId: target.id });
  const quota = Promise.withResolvers<AccountQuota>();
  const reading = Promise.withResolvers<void>();
  const reads = spyOn(QuotaStore.prototype, 'readAccount').mockImplementation(id => {
    reading.resolve();
    return reads.mock.calls.length > 1 ? Promise.resolve(availableQuota(id, Date.now() + 60_000)) : quota.promise;
  });
  const folder = Promise.withResolvers<boolean>();
  let check: ReturnType<typeof spyOn> | undefined;
  let next: TestCore | undefined;
  try {
    await closeCore(h, client);
    next = await startTestCore({ dataDir: h.dataDir });
    const core = next.core;
    const user = await next.connect();
    await reading.promise;
    check = spyOn(threadCwd, 'folderPresent').mockImplementationOnce(() => folder.promise);
    const prompt = 'Use the new figures instead';
    const direct = outcome === 'outbox' ? undefined : user.call('turns.start', outcome === 'admitted'
      ? { threadId, prompt }
      : { threadId, prompt, attachments: [], attachmentIds: ['upl_unknown'] }).catch(error => error);
    if (outcome === 'outbox') {
      expect(await user.call('composer.enqueue', { threadId, prompt, clientRequestId: 'restart-follow-up' })).toMatchObject({ status: 'queued' });
    }
    await waitFor(() => check!.mock.calls.length === 1);
    quota.resolve(availableQuota(target.id, Date.now() + 60_000));
    await Bun.sleep(50);
    expect(core.journal.turnRequest(threadId, `restart_${cut.id}`)).toBeNull();
    expect(core.journal.listTurns(threadId)).toHaveLength(2);
    folder.resolve(true);
    const answer = await direct;
    if (outcome !== 'refused') {
      await waitFor(() => core.journal.listTurns(threadId)[2]?.status === 'done');
      await Bun.sleep(50);
      expect(core.journal.listTurns(threadId).map(turn => turn.execution?.operation)).toEqual([undefined, 'resume', undefined]);
      expect(core.journal.turnRequest(threadId, `restart_${cut.id}`)).toBeNull();
      expect(core.journal.getSetting('restart-handoff')).toBeFalsy();
      return;
    }
    expect(String(answer)).toContain('attachment upload IDs must align');
    await waitFor(() => core.journal.turnRequest(threadId, `restart_${cut.id}`) !== null, 2_000);
    expect(core.journal.listTurns(threadId).at(-1)!.execution).toMatchObject({ operation: 'resume', accountId: target.id });
    // Room read before the wait is read again before the continuation goes.
    expect(reads.mock.calls.length).toBe(2);
    expect(contexts).toHaveLength(3);
  } finally {
    folder.resolve(true);
    quota.resolve(availableQuota('none', 0));
    check?.mockRestore();
    reads.mockRestore();
    restore();
    if (next) await next.stop(); else await h.stop();
  }
});

test('an owner pause of the team while a restart\'s quota check reads holds the continuation of a cut quota resume', async () => {
  const h = await startTestCore();
  const { client, restore, threadId, cut } = await cutQuotaResume(h);
  const target = h.core.accounts.add({ providerId: 'echo', label: 'Third seat' });
  await client.call('threads.update', { threadId, accountId: target.id });
  const quota = Promise.withResolvers<AccountQuota>();
  const reading = Promise.withResolvers<void>();
  const reads = spyOn(QuotaStore.prototype, 'readAccount').mockImplementation(() => { reading.resolve(); return quota.promise; });
  let next: Core | undefined;
  try {
    await closeCore(h, client);
    next = new Core({ dataDir: h.dataDir, token: h.token });
    const core = next;
    core.threads.handoff.resume();
    await reading.promise;
    core.delegation.configure(threadId, { ...core.delegation.config(threadId), paused: true });
    quota.resolve(availableQuota(target.id, Date.now() + 60_000));
    await waitFor(() => core.threads.resumes.entry(threadId)?.recovery?.detail === 'the user paused its subagent team', 2_000);
    expect(core.journal.turnRequest(threadId, `restart_${cut.id}`)).toBeNull();
    expect(core.journal.listTurns(threadId)).toHaveLength(2);
    expect(core.journal.getSetting('restart-handoff')).toBeFalsy();
  } finally {
    quota.resolve(availableQuota('none', 0));
    reads.mockRestore();
    restore();
    if (next) { await next.close(); await removeDir(h.dataDir); } else await h.stop();
  }
});

// The continuation goes to a fresh session on a model without images: the history's images would refuse it once it ran.
test('a restart handoff of a quota resume onto a fresh text-only model refuses the historical images before its receipt', async () => {
  const h = await startTestCore();
  const textOnly = { id: 'echo-text', name: 'Text Echo', images: false as const };
  h.core.providers.require('echo').models.push(textOnly);
  const { client, restore, threadId, cut } = await cutQuotaResume(h, [{ kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart.png' }]);
  const target = h.core.accounts.add({ providerId: 'echo', label: 'Third seat' });
  expect((await client.call('threads.update', { threadId, accountId: target.id, model: textOnly.id })).sessionId).toBeNull();
  const reads = spyOn(QuotaStore.prototype, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000));
  let next: Core | undefined;
  try {
    await closeCore(h, client);
    next = new Core({ dataDir: h.dataDir, token: h.token });
    const core = next;
    core.providers.require('echo').models.push(textOnly);
    core.threads.handoff.resume();
    await waitFor(() => core.threads.resumes.entry(threadId)?.recovery?.detail?.includes('historical images') === true, 2_000);
    expect(reads.mock.calls.map(([id]) => id)).toEqual([target.id]);
    expect(core.journal.turnRequest(threadId, `restart_${cut.id}`)).toBeNull();
    expect(core.journal.listTurns(threadId)).toHaveLength(2);
  } finally {
    reads.mockRestore();
    restore();
    if (next) { await next.close(); await removeDir(h.dataDir); } else await h.stop();
  }
});

// The continuation runs on the seat the quota resume ran on, with no check of its own: gone or signed out, that seat
// is no reason to run it on another one whose room nobody read.
test.each(['signed out', 'removed'] as const)('a restart handoff of a quota resume whose seat was %s refuses it rather than running it on another account', async how => {
  const h = await startTestCore();
  const { client, contexts, restore, threadId, seat, cut } = await cutQuotaResume(h);
  if (how === 'removed') await h.core.accounts.remove(seat.id);
  const reads = spyOn(QuotaStore.prototype, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000));
  let next: Core | undefined;
  try {
    await closeCore(h, client);
    next = new Core({ dataDir: h.dataDir, token: h.token });
    const core = next;
    if (how === 'signed out') core.accounts.authenticationFailed(seat.id);
    core.threads.handoff.resume();
    await waitFor(() => core.threads.resumes.entry(threadId)?.recovery !== undefined || core.journal.turnRequest(threadId, `restart_${cut.id}`) !== null, 2_000);
    await Bun.sleep(50);
    expect({
      receipt: core.journal.turnRequest(threadId, `restart_${cut.id}`) !== null, reads: reads.mock.calls.length, dispatched: contexts.length - 2,
      accountId: core.journal.getThread(threadId)!.accountId, detail: core.threads.resumes.entry(threadId)?.recovery?.detail,
    }).toEqual({ receipt: false, reads: 0, dispatched: 0, accountId: seat.id, detail: 'the selected account is no longer available' });
  } finally {
    reads.mockRestore();
    restore();
    if (next) { await next.close(); await removeDir(h.dataDir); } else await h.stop();
  }
});

test('a restored session receives a steered image once when it uses room needed by an earlier file', async () => {
  const h = await startTestCore();
  const started = Promise.withResolvers<void>();
  const finish = Promise.withResolvers<TurnResult>();
  const restoreEcho = setDriver('echo', { protocol: 'echo', startTurn() {
    started.resolve();
    return { stop() {}, async steer() { return true; }, done: finish.promise };
  } });
  const claudeContexts: TurnContext[] = [];
  const restoreClaude = setDriver('claude-sdk', { protocol: 'claude-sdk', startTurn(ctx) {
    claudeContexts.push(ctx);
    return { stop() {}, done: Promise.resolve({ status: 'done' as const, sessionId: 'claude-native', usage: null }) };
  } });
  const result: TurnResult = { status: 'error', sessionId: 'native', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 60_000 } };
  try {
    const client = await h.connect();
    const { threadId, accountId } = await echoThread(h, client);
    spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000, h.core.accounts.require(id).providerId));
    const seat = textOnlyClaude(h, true);
    await client.call('threads.update', { threadId, accountId: seat });
    const earlier = await client.call('turns.start', { threadId, prompt: 'Outline the report' });
    await waitFor(() => h.core.journal.getTurn(earlier.id)?.status === 'done');
    await client.call('threads.update', { threadId, accountId });
    const data = Buffer.alloc(9 * 512 * 1024).toString('base64');
    const attachments = ['figures.csv', 'sources.csv'].map(name => ({ kind: 'file' as const, mimeType: 'text/csv', name, data }));
    const first = await client.call('turns.start', { threadId, prompt: 'Describe the figures', attachments });
    await started.promise;
    const paddedImage = Buffer.concat([Buffer.from(PIXEL, 'base64'), Buffer.alloc(2 * 1024 * 1024)]).toString('base64');
    expect(await client.call('turns.steer', { threadId, turnId: first.id, prompt: 'Use this chart too', clientRequestId: 'steered-chart',
      attachments: [{ kind: 'image', mimeType: 'image/png', data: paddedImage, name: 'chart.png' }] })).toEqual({ accepted: true });
    finish.resolve(result);
    await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
    await client.call('threads.update', { threadId, accountId: seat });
    await waitFor(() => claudeContexts.length === 2);
    expect(claudeContexts[1]!.prompt).toContain('Use this chart too');
    expect(claudeContexts[1]!.attachments.map(attachment => attachment.name)).toEqual(['chart.png']);
  } finally { finish.resolve(result); restoreClaude(); restoreEcho(); await h.stop(); }
});

test('a switch back to a saved session that takes no images refuses the missed image before the resume\'s receipt', async () => {
  const h = await startTestCore();
  const { contexts, restore } = limitedOnce(Date.now() + 60_000);
  const claudeContexts: TurnContext[] = [];
  const restoreClaude = setDriver('claude-sdk', { protocol: 'claude-sdk', startTurn(ctx) {
    claudeContexts.push(ctx);
    return { stop() {}, done: Promise.resolve({ status: 'done' as const, sessionId: 'claude-native', usage: null }) };
  } });
  try {
    const client = await h.connect();
    const { threadId, accountId } = await echoThread(h, client);
    h.core.providers.require('echo').models.push({ id: 'alternate-sonnet', name: 'Alternate' });
    spyOn(h.core.quotas, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000, h.core.accounts.require(id).providerId));
    // The text-only seat keeps a session of its own, then the thread goes on elsewhere with a chart.
    const seat = textOnlyClaude(h);
    await client.call('threads.update', { threadId, accountId: seat });
    const outline = await client.call('turns.start', { threadId, prompt: 'Outline the report' });
    await waitFor(() => h.core.journal.getTurn(outline.id)?.status === 'done');
    await client.call('threads.update', { threadId, accountId });
    const first = await client.call('turns.start', { threadId, prompt: 'Describe the chart', attachments: [{ kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart.png' }] });
    await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
    const back = await client.call('threads.update', { threadId, accountId: seat });
    expect([back.providerId, back.sessionId]).toEqual(['claude', 'claude-native']);
    await waitFor(() => retryOf(h, threadId) === null && /historical images/.test(h.core.threads.resumes.entry(threadId)?.recovery?.detail ?? ''));
    expect(h.core.journal.listTurns(threadId)).toHaveLength(2);
    expect(h.core.journal.turnRequest(threadId, `limit-resume_${first.id}`)).toBeNull();
    expect(claudeContexts).toHaveLength(1);
    await client.call('threads.update', { threadId, accountId, model: 'alternate-sonnet' });
    await waitFor(() => contexts.length === 2, 1_000);
    expect(contexts[1]!.provider.id).toBe('echo');
    expect(contexts[1]!.prompt).toContain('Describe the chart');
    expect(contexts[1]!.attachments.map(attachment => attachment.name)).toEqual(['chart.png']);
    expect(h.core.journal.listTurns(threadId)).toHaveLength(3);
  } finally { restoreClaude(); restore(); await h.stop(); }
});

test('a switch planned before a restart checks quota once and sends the request and its image', async () => {
  const h = await startTestCore();
  const { contexts, restore } = limitedOnce(Date.now() + 60_000);
  const client = await h.connect();
  const { threadId } = await echoThread(h, client);
  const alternate = { id: 'alternate-sonnet', name: 'Alternate' };
  h.core.providers.require('echo').models.push(alternate);
  const first = await client.call('turns.start', { threadId, prompt: 'Describe the chart', attachments: [{ kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart.png' }] });
  await waitFor(() => retryOf(h, threadId)?.turnId === first.id);
  const entered = Promise.withResolvers<void>();
  spyOn(h.core.quotas, 'readAccount').mockImplementation(() => { entered.resolve(); return new Promise(() => {}); });
  await client.call('threads.update', { threadId, model: alternate.id });
  await entered.promise;
  expect(h.core.threads.resumes.entry(threadId)?.plan).toMatchObject({ afterSwitch: true, turnId: first.id });
  client.close();
  await h.server.stop();
  await h.core.close();

  const next = new Core({ dataDir: h.dataDir, token: h.token });
  next.providers.require('echo').models.push(alternate);
  const quota = spyOn(next.quotas, 'readAccount').mockImplementation(async id => availableQuota(id, Date.now() + 60_000));
  try {
    await waitFor(() => next.journal.listTurns(threadId).length === 2, 5_000);
    const resumed = next.journal.listTurns(threadId)[1]!;
    await waitFor(() => next.journal.getTurn(resumed.id)?.status === 'done');
    expect(contexts).toHaveLength(2);
    expect(contexts[1]!.prompt).toContain('Describe the chart');
    expect(contexts[1]!.attachments.map(attachment => attachment.name)).toEqual(['chart.png']);
    expect(quota).toHaveBeenCalledTimes(1);
    expect(next.journal.turnRequest(threadId, `limit-resume_${first.id}`)?.turn_id).toBe(resumed.id);
    expect(resumed.execution).toMatchObject({ operation: 'resume', model: alternate.id });
  } finally {
    restore();
    await next.close();
    await removeDir(h.dataDir);
  }
});

test('an archive that rolls back keeps the planned resume, which still fires', async () => {
  const h = await startTestCore({ settings: { autoResumeLimitedThreads: true } });
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const turn = await client.call('turns.start', { threadId, prompt: LIMITED });
    await waitFor(() => retryOf(h, threadId)?.turnId === turn.id);
    rolledBackArchive(h, threadId);
    expect([h.core.threads.require(threadId).archived, retryOf(h, threadId)?.turnId]).toEqual([false, turn.id]);
    passReset();
    await waitFor(() => h.core.journal.listTurns(threadId)[1]?.execution?.operation === 'resume', 5000);
  } finally { await h.stop(); }
});

test('an archived thread keeps the usage window it resumed after across a restart', async () => {
  // The test owns the directory, so it outlives the first core's stop.
  const dataDir = mkdtempSync(join(tmpdir(), 'boite-resume-archived-'));
  let h: TestCore | undefined, next: Core | undefined;
  try {
    h = await startTestCore({ dataDir, settings: { autoResumeLimitedThreads: true } });
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    await client.call('threads.archive', { threadId });
    // Unarchived later, a failure in the same window must not resume a second time.
    h.core.journal.setSetting('resumes', { [threadId]: { handled: 'trn_old', resumedWindow: 1_234 } });
    await h.stop();

    next = new Core({ dataDir, token: h.token });
    expect((next.journal.getSetting('resumes') as Record<string, unknown>)[threadId]).toEqual({ resumedWindow: 1_234 });
  } finally {
    await next?.close();
    await h?.stop();
    await removeDir(dataDir);
  }
});

test('a planned quota resume from an older core offers recovery and still fires', async () => {
  const h = await startTestCore({ settings: { autoResumeLimitedThreads: true } });
  const client = await h.connect();
  const { threadId } = await echoThread(h, client);
  const turn = await client.call('turns.start', { threadId, prompt: LIMITED });
  await waitFor(() => retryOf(h, threadId)?.turnId === turn.id);
  const { recovery: _, ...oldEntry } = h.core.threads.resumes.entry(threadId)!;
  h.core.journal.setSetting('resumes', { [threadId]: oldEntry });
  client.close();
  await h.server.stop();
  await h.core.close();

  const next = new Core({ dataDir: h.dataDir, token: h.token });
  try {
    expect(next.threads.list({}).find(thread => thread.id === threadId)?.retry?.kind).toBe('usage-limit');
    expect(next.threads.get(threadId).recovery).toEqual({ kind: 'usage-limit', turnId: turn.id, resetsAt: oldEntry.plan!.resetsAt });
    passReset();
    await waitFor(() => next.journal.listTurns(threadId).length === 2, 5000);
    const resumed = next.journal.listTurns(threadId)[1]!;
    await waitFor(() => next.journal.getTurn(resumed.id)?.status === 'done');
    expect(resumed.execution?.operation).toBe('resume');
  } finally {
    await next.close();
    await removeDir(h.dataDir);
  }
});

test('a usage limit through Douane reads the gateway pool reset when the driver reports none', async () => {
  const resetsSoon = Date.now() + 2 * 3600 * 1000;
  const resetsLater = Date.now() + 5 * 3600 * 1000;
  const resetsDisabled = Date.now() + 10 * 60 * 1000;
  const server = Bun.serve({
    port: 0,
    fetch(req) {
      if (new URL(req.url).pathname === '/v1/quotas') {
        return Response.json({
          updated_at: new Date().toISOString(),
          providers: [{
            provider: 'claude',
            name: 'Claude',
            display: 'accounts',
            entries: [
              { id: 'disabled-1', label: 'Disabled', status: 'disabled', accounts: 1, windows: [{ id: 'five_hour', label: '5h', used_percent: 100, reset_at: new Date(resetsDisabled).toISOString() }] },
              { id: 'acct-b', label: 'Account B', status: 'cooldown', accounts: 1, windows: [{ id: 'five_hour', label: '5h', used_percent: 100, reset_at: new Date(resetsLater).toISOString() }] },
              { id: 'acct-a', label: 'Account A', status: 'cooldown', accounts: 1, windows: [{ id: 'five_hour', label: '5h', used_percent: 100, reset_at: new Date(resetsSoon).toISOString() }] },
            ],
          }],
        });
      }
      return new Response('not found', { status: 404 });
    },
  });
  const restore = setDriver('claude-sdk', {
    protocol: 'claude-sdk',
    startTurn() {
      return { stop() {}, done: Promise.resolve({ status: 'error', sessionId: 's-douane', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: null } }) };
    },
  });
  const h = await startTestCore({ settings: { autoResumeLimitedThreads: true } });
  try {
    scriptedClaude(h);
    h.core.accounts.ensureDefaults();
    const client = await h.connect();
    await client.call('subscriptionProxy.configure', {
      subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: `http://127.0.0.1:${server.port}/v1`, dashboardUrl: `http://127.0.0.1:${server.port}/admin/#quotas` },
      key: 'douane-test-key',
    });
    const project = await client.call('projects.add', { path: h.dataDir, name: 'Douane' });
    const account = h.core.accounts.list().find(entry => entry.providerId === 'claude')!;
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'claude', accountId: account.id });
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'go' });
    await waitFor(() => h.core.journal.getTurn(turn.id)?.status === 'error');
    await waitFor(() => retryOf(h, thread.id)?.resetsAt === resetsSoon, 2000);
    expect(await client.call('turns.cancelRetry', { threadId: thread.id })).toEqual({ cancelled: true });
  } finally {
    restore();
    await h.stop();
    await server.stop(true);
  }
});

test('a usage limit bypasses the 10s fresh quota cache and ignores expired quota windows', async () => {
  const futureReset = Math.floor((Date.now() + 3 * 3600 * 1000) / 1000) * 1000;
  const expiredReset = Math.floor((Date.now() - 60_000) / 1000) * 1000;
  let driverResetsAt: number | null = null;
  let fetchCount = 0;
  const restore = setDriver('claude-sdk', {
    protocol: 'claude-sdk',
    startTurn() {
      return { stop() {}, done: Promise.resolve({ status: 'error', sessionId: 's-quota', usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: driverResetsAt } }) };
    },
  });
  const h = await startTestCore({ settings: { autoResumeLimitedThreads: true } });
  const fetcher = spyOn(globalThis, 'fetch').mockImplementation((async () => {
    fetchCount += 1;
    // First read primes the 10s cache at 95%; later reads reflect the 100% five-hour window alongside an expired window.
    if (fetchCount === 1) {
      return Response.json({ five_hour: { utilization: 95, resets_at: new Date(futureReset).toISOString() } });
    }
    return Response.json({
      five_hour: { utilization: 100, resets_at: new Date(futureReset).toISOString() },
      seven_day: { utilization: 100, resets_at: new Date(expiredReset).toISOString() },
    });
  }) as unknown as typeof fetch);
  try {
    scriptedClaude(h);
    const account = h.core.accounts.add({ providerId: 'claude', label: 'QuotaFixture' });
    const dir = h.core.accounts.accountEnv(account, h.core.providers.require('claude'))['CLAUDE_CONFIG_DIR']!;
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, '.credentials.json'), JSON.stringify({ claudeAiOauth: { accessToken: 'fixture-token' } }));
    // Linux requires .credentials.json in claude.json (Windows overrides session: []), so re-check after writing it.
    h.core.accounts.check(account.id);
    const client = await h.connect();
    const project = await client.call('projects.add', { path: h.dataDir, name: 'QuotaCache' });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'claude', accountId: account.id });

    // Prime the 10s ready cache with 95%.
    const primed = await h.core.quotas.readAccount(account.id);
    expect(primed?.status).toBe('ready');
    expect(primed?.windows[0]?.usedPercent).toBe(95);
    expect(fetchCount).toBe(1);

    // 1) Immediately hit a usage limit with resetsAt: null -> must bypass the 10s ready cache and plan at futureReset.
    driverResetsAt = null;
    const t1 = await client.call('turns.start', { threadId: thread.id, prompt: 'first' });
    await waitFor(() => h.core.journal.getTurn(t1.id)?.status === 'error');
    await waitFor(() => retryOf(h, thread.id)?.resetsAt === futureReset, 2000);
    expect(fetchCount).toBeGreaterThanOrEqual(2);
    expect(await client.call('turns.cancelRetry', { threadId: thread.id })).toEqual({ cancelled: true });

    // 2) Driver reports an already-expired reset -> must fall back to quotas and plan at futureReset instead of skipping.
    driverResetsAt = expiredReset;
    const t2 = await client.call('turns.start', { threadId: thread.id, prompt: 'second' });
    await waitFor(() => h.core.journal.getTurn(t2.id)?.status === 'error');
    await waitFor(() => retryOf(h, thread.id)?.resetsAt === futureReset, 2000);
    expect(await client.call('turns.cancelRetry', { threadId: thread.id })).toEqual({ cancelled: true });
  } finally {
    fetcher.mockRestore();
    restore();
    await h.stop();
  }
});

test('a planned usage limit resume fires promptly after a wall-clock jump (OS sleep / hibernation)', async () => {
  const h = await startTestCore({ settings: { autoResumeLimitedThreads: true } });
  const realNow = Date.now;
  let offset = 0;
  try {
    (LIMIT_RESUME as { maxStepMs?: number }).maxStepMs = 40;
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const turn = await client.call('turns.start', { threadId, prompt: '[usage-limit:15000]' });
    await waitFor(() => retryOf(h, threadId)?.turnId === turn.id);
    // Simulate PC sleeping 20s past the reset while monotonic timers paused.
    Date.now = () => realNow() + offset;
    offset = 20_000;
    await waitFor(() => h.core.journal.listTurns(threadId).length === 2, 1500);
    expect(h.core.journal.listTurns(threadId)[1]!.execution?.operation).toBe('resume');
  } finally {
    Date.now = realNow;
    await h.stop();
  }
});

