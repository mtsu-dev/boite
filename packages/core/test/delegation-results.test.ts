import { expect, mock, spyOn, test } from 'bun:test';
import { connect } from '../src/client.ts';
import { ServerConnection } from '../src/server.ts';
import { runCli } from '../src/cli.ts';
import { refused } from '../src/errors.ts';
import { hasComposerResult } from '../src/delegation/composer-results.ts';
import { childBusy } from '../src/delegation/members.ts';
import { Delegation } from '../src/delegation.ts';
import { DelegationWaits, readAnswers } from '../src/delegation/results.ts';
import { CONVERSATION_PROFILE_ID, DEFAULT_DELEGATION_CONFIG, type AccountQuota, type DelegationResultPage, type DelegationWaitResult, type RpcEvents } from '@boite/contracts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import { QuotaStore } from '../src/quotas.ts';
import { Scheduler } from '../src/scheduler.ts';
import { LIMIT_RESUME, LimitResumes } from '../src/threads/limit-resume.ts';
import { echoThread, startTestCore, waitFor } from './harness.ts';
import { thrown } from './settle.ts';

async function setup() {
  const h = await startTestCore();
  const pending = new Map<string, { ctx: TurnContext; finish: (text: string) => void; limit: (resetsAt: number | null) => void }>();
  const restore = setDriver('echo', { protocol: 'echo', startTurn(ctx) {
    const done = Promise.withResolvers<TurnResult>();
    pending.set(ctx.thread.id, { ctx, limit(resetsAt) {
      done.resolve({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt } });
    }, finish(text) {
      const message = ctx.emit.startMessage('assistant');
      const [first, ...rest] = text.split('\n');
      ctx.emit.part(message, 0, { type: 'text', text: first! });
      ctx.emit.part(message, 1, { type: 'tool', toolId: 'internal-tool', name: 'Bash', input: { command: 'private tool payload' }, output: 'PRIVATE_TOOL_OUTPUT', status: 'done' });
      if (rest.length) ctx.emit.part(message, 2, { type: 'text', text: rest.join('\n') });
      ctx.emit.complete(message, 'complete');
      done.resolve({ status: 'done', sessionId: null, usage: null });
    } });
    return { done: done.promise, stop() { done.resolve({ status: 'stopped', sessionId: null, usage: null }); } };
  } });
  const client = await h.connect();
  const { threadId, accountId } = await echoThread(h, client);
  const model = h.core.threads.require(threadId).model!;
  await client.call('delegation.configure', { threadId, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true, profiles: [{ id: 'worker', name: 'Worker', providerId: 'echo', accountId, model, effort: null }] } });
  const child = await client.call('delegation.spawn', { threadId, profileId: 'worker', task: 'Return text', requestId: 'child-once' });
  await waitFor(() => pending.has(child.thread.id));
  return { h, client, threadId, child, pending, async stop() { await h.stop(); restore(); } };
}

test('a child whose initial turn could not start settles individual and team waits', async () => {
  const h = await startTestCore();
  const client = await h.connect();
  const { threadId } = await echoThread(h, client);
  const start = spyOn(h.core.threads, 'startTurn').mockImplementation(() => { throw refused('fixture startup refused'); });
  try {
    expect(await thrown(client.call('delegation.spawn', { threadId, profileId: CONVERSATION_PROFILE_ID, task: 'Inspect source', requestId: 'failed-start' }))).toThrow('fixture startup refused');
    const view = await client.call('delegation.get', { threadId });
    expect(view.settlement).toBe('settled');
    expect(view.agents).toHaveLength(1);
    const child = view.agents[0]!;
    expect(child).toMatchObject({ lastTurn: null, settlement: 'settled', thread: { status: 'error' } });
    for (const agentId of [child.thread.id, undefined]) {
      const result = await client.call('delegation.wait', { threadId, agentId, timeoutMs: 0 });
      expect(result).toMatchObject({ state: 'settled', timedOut: false, agents: [child] });
      expect(h.core.delegation.waits.size).toBe(0);
    }
  } finally { start.mockRestore(); await h.stop(); }
});

test('a delegated child waits for the quota reset and delivers one final result after resuming', async () => {
  const s = await setup();
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  // A slow machine can take longer to read the view than the quota takes to reset: the resume goes only once it was read.
  let read = false;
  const hold = spyOn(s.h.core.threads.cacheKeepalive, 'yieldTo').mockImplementation(() => !read);
  try {
    const agentId = s.child.thread.id;
    const params = { threadId: s.threadId, agentId, timeoutMs: 5000 };
    const first = s.pending.get(agentId)!;
    const failed = s.client.next('turn.finished', turn => turn.threadId === agentId);
    await s.client.call('threads.subscribe', { threadId: agentId });
    const tool = first.ctx.emit.startMessage('assistant');
    first.ctx.emit.part(tool, 0, { type: 'tool', toolId: 'unfinished', name: 'Agent', input: null, output: null, status: 'running' });
    const observed = Promise.withResolvers<DelegationWaitResult>();
    const off = s.h.core.bus.onCommitted((name, payload) => {
      if (name !== 'message.part') return;
      const event = payload as RpcEvents['message.part'];
      if (event.messageId !== tool || event.part.type !== 'tool' || event.part.status !== 'error') return;
      off();
      observed.resolve(s.h.core.delegation.waits.wait({ ...params, timeoutMs: 0 }));
    });
    const resetsAt = Date.now() + 800;
    first.limit(resetsAt);
    const source = await failed;
    expect(await observed.promise).toMatchObject({ state: 'waiting_for_children', timedOut: true });
    const view = await s.client.call('delegation.wait', { ...params, timeoutMs: 0 });
    expect(view).toMatchObject({ state: 'waiting_for_children', timedOut: true, agents: [{ result: null }] });
    expect(view.agents[0]?.thread.retry).toMatchObject({ kind: 'usage-limit', turnId: source.id, resetsAt });
    read = true;
    const wait = s.client.call('delegation.wait', params);
    await waitFor(() => s.pending.get(agentId) !== first);
    const resumed = s.pending.get(agentId)!;
    expect(resumed.ctx.prompt).toContain('Return text');
    expect(s.h.core.journal.listTurns(agentId)).toHaveLength(2);
    resumed.finish('Result after reset');
    expect(await wait).toMatchObject({ state: 'result_available', agents: [{ result: 'Result after reset' }] });
    await waitFor(() => s.h.core.delegation.get(s.threadId).messages.some(letter => letter.origin === 'result'));
    const letters = s.h.core.delegation.get(s.threadId).messages.filter(letter => letter.origin === 'result');
    expect(letters).toHaveLength(1);
    expect(letters[0]!.text).toContain('Result after reset');
  } finally { hold.mockRestore(); LIMIT_RESUME.marginMs = marginMs; await s.stop(); }
});

test('a delegated child remains unsettled while the quota reset is being read', async () => {
  const s = await setup();
  const reading = Promise.withResolvers<AccountQuota | null>();
  const started = Promise.withResolvers<void>();
  const quota = spyOn(s.h.core.quotas, 'readAccount').mockImplementation(() => {
    started.resolve();
    return reading.promise;
  });
  try {
    const agentId = s.child.thread.id;
    s.pending.get(agentId)!.limit(null);
    await started.promise;
    const view = await s.client.call('delegation.wait', { threadId: s.threadId, agentId, timeoutMs: 0 });
    expect(view).toMatchObject({ state: 'waiting_for_children', agents: [{ result: null }] });
    reading.resolve(null);
    const settled = await s.client.call('delegation.wait', { threadId: s.threadId, agentId, timeoutMs: 5000 });
    expect(settled).toMatchObject({ state: 'result_available', agents: [{ result: 'usage limit' }] });
  } finally { reading.resolve(null); quota.mockRestore(); await s.stop(); }
});

test('a delegated child still resumes after the core restarts during its quota wait', async () => {
  const s = await setup();
  const { marginMs, startDelayMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  let recovered: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    const agentId = s.child.thread.id;
    const first = s.pending.get(agentId)!;
    first.limit(Date.now() + 800);
    await waitFor(() => s.h.core.threads.resumes.planned(agentId));
    s.h.core.journal.close();
    s.client.close();
    await s.h.server.stop();
    await s.h.core.close();
    recovered = await startTestCore({ dataDir: s.h.dataDir });
    const client = await recovered.connect();
    const result = client.call('delegation.wait', { threadId: s.threadId, agentId, timeoutMs: 5000 });
    await waitFor(() => s.pending.get(agentId) !== first);
    s.pending.get(agentId)!.finish('Result after restart');
    expect(await result).toMatchObject({ state: 'result_available', agents: [{ result: 'Result after restart' }] });
    expect(recovered.core.journal.listTurns(agentId)).toHaveLength(2);
    const letters = recovered.core.delegation.get(s.threadId).messages.filter(letter => letter.origin === 'result');
    expect(letters).toHaveLength(1);
    expect(letters[0]!.text).toContain('Result after restart');
  } finally {
    LIMIT_RESUME.marginMs = marginMs;
    LIMIT_RESUME.startDelayMs = startDelayMs;
    await recovered?.stop();
    await s.stop();
  }
});

// A restart cuts the child's quota resume after its seat changed: the next core checks that seat's quota first, as it does for a conversation.
test.each(['with room', 'without room', 'paused while it reads'] as const)('a restart continues a delegated quota resume on a changed seat only after its quota check (%s)', async outcome => {
  const s = await setup();
  const { marginMs, startDelayMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  const quota = Promise.withResolvers<AccountQuota>();
  let reads: ReturnType<typeof spyOn> | undefined;
  let recovered: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    const agentId = s.child.thread.id;
    const first = s.pending.get(agentId)!;
    first.limit(Date.now() + 300);
    await waitFor(() => s.pending.get(agentId) !== first);
    const cut = s.h.core.journal.listTurns(agentId)[1]!;
    expect(s.h.core.journal.turnRequest(agentId, `limit-resume_${s.h.core.journal.listTurns(agentId)[0]!.id}`)?.turn_id).toBe(cut.id);
    await s.h.core.threads.handoff.begin(0);
    expect(s.h.core.journal.getTurn(cut.id)?.status).toBe('stopped');
    const seat = s.h.core.accounts.add({ providerId: 'echo', label: 'Other seat' });
    await s.client.call('threads.update', { threadId: agentId, accountId: seat.id });
    s.client.close();
    await s.h.server.stop();
    await s.h.core.close();

    const window = (usedPercent: number): AccountQuota => ({
      accountId: seat.id, providerId: 'echo', providerName: 'Fixture', label: 'Fixture', enabled: true, status: 'ready', checkedAt: Date.now(), error: null,
      windows: [{ id: 'weekly', label: 'Weekly', usedPercent, resetsAt: Date.now() + 60_000 }],
    });
    reads = spyOn(QuotaStore.prototype, 'readAccount').mockImplementation(() =>
      outcome === 'paused while it reads' ? quota.promise : Promise.resolve(window(outcome === 'with room' ? 25 : 100)));
    recovered = await startTestCore({ dataDir: s.h.dataDir });
    const core = recovered.core;
    if (outcome === 'paused while it reads') {
      await waitFor(() => reads!.mock.calls.length > 0, 5_000);
      core.delegation.configure(s.threadId, { ...core.delegation.config(s.threadId), paused: true });
      quota.resolve(window(25));
    }
    if (outcome === 'with room') {
      await waitFor(() => core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, 5_000);
      expect((reads.mock.calls as unknown[][]).map(call => call[0])).toEqual([seat.id]);
      expect(core.journal.listTurns(agentId).at(-1)!.execution).toMatchObject({ operation: 'resume', accountId: seat.id, quotaResume: true });
      return;
    }
    await waitFor(() => reads!.mock.calls.length > 0 && core.journal.getSetting('delegation-restart-cut') === undefined, 5_000);
    await Bun.sleep(50);
    expect(core.journal.turnRequest(agentId, `restart_${cut.id}`)).toBeNull();
    expect(core.journal.listTurns(agentId)).toHaveLength(2);
    // Without room, the stop is the child's result: its parent is not left waiting.
    if (outcome === 'without room') {
      const client = await recovered.connect();
      expect(await client.call('delegation.wait', { threadId: s.threadId, agentId, timeoutMs: 5000 })).toMatchObject({ state: 'result_available' });
    }
  } finally {
    LIMIT_RESUME.marginMs = marginMs;
    LIMIT_RESUME.startDelayMs = startDelayMs;
    quota.resolve(null as unknown as AccountQuota);
    reads?.mockRestore();
    await recovered?.stop();
    await s.stop();
  }
});

test.each(['stop the child', 'turn off auto-resume'])('the parent gets the quota failure when you %s', async action => {
  const s = await setup();
  try {
    const agentId = s.child.thread.id;
    const source = s.h.core.journal.runningTurn(agentId)!;
    s.pending.get(agentId)!.limit(Date.now() + 60_000);
    await waitFor(() => s.h.core.threads.resumes.planned(agentId));
    const wait = s.client.call('delegation.wait', { threadId: s.threadId, agentId });
    if (action === 'stop the child') await s.client.call('delegation.stop', { threadId: s.threadId, agentId });
    else await s.client.call('settings.set', { autoResumeLimitedThreads: false });
    expect(await wait).toMatchObject({ state: 'result_available', agents: [{ result: 'usage limit', thread: { retry: null } }] });
    const letters = s.h.core.delegation.get(s.threadId).messages.filter(letter => letter.origin === 'result');
    expect(letters).toHaveLength(1);
    expect(letters[0]!.text).toContain('usage limit');
    expect(s.h.core.journal.listTurns(agentId).map(turn => turn.id)).toEqual([source.id]);
  } finally { await s.stop(); }
});

test('full child result pages and concurrent wait do not duplicate bounded automatic mail', async () => {
  const s = await setup();
  try {
    const params = { threadId: s.threadId, agentId: s.child.thread.id, timeoutMs: 5000 };
    const first = s.client.call('delegation.wait', params);
    const second = s.client.call('delegation.wait', params);
    await waitFor(() => s.h.core.delegation.waits.size === 2);
    const answer = 'a'.repeat(17_000) + '😀'.repeat(9_000) + '\nfinal text';
    s.pending.get(s.child.thread.id)!.finish(answer);
    const [one, two] = await Promise.all([first, second]);
    expect(one.state).toBe('result_available');
    expect(two.agents[0]!.resultRef).toEqual(one.agents[0]!.resultRef);
    const ref = one.agents[0]!.resultRef!;
    let recovered = '';
    let offset = 0;
    for (;;) {
      const page = await s.client.call('delegation.result', { threadId: s.threadId, ...ref, offset });
      expect(page.text.length).toBeLessThanOrEqual(16_000);
      recovered += page.text;
      if (page.nextOffset === null) break;
      offset = page.nextOffset;
    }
    expect(recovered).toBe(answer);
    expect(recovered).not.toContain('PRIVATE_TOOL_OUTPUT');
    const retry = await s.client.call('delegation.wait', params);
    expect(retry.agents[0]!.resultRef).toEqual(ref);
    const letters = s.h.core.delegation.get(s.threadId).messages.filter(letter => letter.origin === 'result');
    expect(letters).toHaveLength(1);
    expect(letters[0]!.text.length).toBeLessThanOrEqual(4000);
    // The letter's cut names the command and offset of the rest: what it shows and what that reads make the whole answer.
    const cut = /\n([\s\S]*)\n\[Cut at character (\d+) of (\d+)\. The rest: boite delegate result (\S+) (\S+) (\d+)\]$/.exec(letters[0]!.text)!;
    expect(cut.slice(3, 6)).toEqual([String([...answer].length), ref.agentId, ref.turnId]);
    let rest = '';
    for (let next: number | null = Number(cut[6]); next !== null;) {
      const page: DelegationResultPage = await s.client.call('delegation.result', { threadId: s.threadId, ...ref, offset: next });
      rest += page.text;
      next = page.nextOffset;
    }
    expect(cut[1]! + rest).toBe(answer);
    expect(s.h.core.delegation.waits.size).toBe(0);
  } finally { await s.stop(); }
});

test('wait timeout and disconnected waiter leave the child running and release subscriptions', async () => {
  const s = await setup();
  try {
    const params = { threadId: s.threadId, agentId: s.child.thread.id };
    const expired = await s.client.call('delegation.wait', { ...params, timeoutMs: 1 });
    expect(expired).toMatchObject({ state: 'waiting_for_children', timedOut: true });
    expect(s.h.core.journal.getTurn(s.child.lastTurn!.id)?.status).toBe('running');
    const reader = await s.h.connect();
    const interrupted = reader.call('delegation.wait', { ...params, timeoutMs: 60_000 }).catch(error => error);
    await waitFor(() => s.h.core.delegation.waits.size === 1);
    reader.close();
    await interrupted;
    await waitFor(() => s.h.core.delegation.waits.size === 0);
    expect(s.h.core.journal.getTurn(s.child.lastTurn!.id)?.status).toBe('running');
  } finally { await s.stop(); }
});

test('result ownership and bounds are enforced; child stop settles wait without repeating results', async () => {
  const s = await setup();
  try {
    const other = await echoThread(s.h, s.client, 'Unrelated');
    expect(await thrown(s.client.call('delegation.wait', { threadId: other.threadId, agentId: s.child.thread.id, timeoutMs: 0 }))).toThrow('direct delegated child');
    expect(await thrown(s.client.call('delegation.result', { threadId: s.threadId, agentId: s.child.thread.id, turnId: s.child.lastTurn!.id }))).toThrow('terminal turn');
    const waiting = s.client.call('delegation.wait', { threadId: s.threadId, agentId: s.child.thread.id, timeoutMs: 5000 });
    await s.client.call('delegation.stop', { threadId: s.threadId, agentId: s.child.thread.id });
    const ended = await waiting;
    expect(ended.agents[0]!.lastTurn?.status).toBe('stopped');
    expect(await thrown(s.client.call('delegation.result', { threadId: s.threadId, agentId: s.child.thread.id, turnId: ended.agents[0]!.lastTurn!.id, limit: 16_001 }))).toThrow('limit');
    expect(await thrown(s.client.call('delegation.result', { threadId: other.threadId, agentId: s.child.thread.id, turnId: ended.agents[0]!.lastTurn!.id }))).toThrow('direct delegated child');
  } finally { await s.stop(); }
});

test('core shutdown releases an event-driven waiter', async () => {
  const s = await setup();
  try {
    const held = s.client.call('delegation.wait', { threadId: s.threadId, agentId: s.child.thread.id }).catch(error => error);
    await waitFor(() => s.h.core.delegation.waits.size === 1);
    await s.h.core.drain();
    expect((await held).message).toContain('stopping');
    expect(s.h.core.delegation.waits.size).toBe(0);
  } finally { await s.stop(); }
});


test('team wait includes unfinished children and paired result reads retain exact turn ownership', async () => {
  const s = await setup();
  let phone: Awaited<ReturnType<typeof connect>> | undefined;
  try {
    let finished = false;
    const team = s.client.call('delegation.wait', { threadId: s.threadId, timeoutMs: 5000 }).then(result => { finished = true; return result; });
    await waitFor(() => s.h.core.delegation.waits.size === 1);
    const sibling = await s.client.call('delegation.spawn', { threadId: s.threadId, profileId: 'worker', task: 'Second child', requestId: 'second-child' });
    s.pending.get(s.child.thread.id)!.finish('First result');
    await Bun.sleep(10);
    expect(finished).toBe(false);
    s.pending.get(sibling.thread.id)!.finish('Second result');
    const results = await team;
    expect(results.state).toBe('settled');
    expect(results.agents).toHaveLength(2);
    const { grant } = await s.client.call('pairing.grant', {});
    phone = await connect(s.h.url, '', { grant, client: { name: 'phone', version: 'test' } });
    const ref = results.agents[0]!.resultRef!;
    expect((await phone.call('delegation.result', { threadId: s.threadId, ...ref })).text).toBe('First result');
    expect(await thrown(phone.call('delegation.result', { threadId: s.threadId, agentId: s.child.thread.id, turnId: results.agents[1]!.resultRef!.turnId }))).toThrow('terminal turn');
    expect((await phone.call('delegation.wait', { threadId: s.threadId, timeoutMs: 0 })).state).toBe('settled');
  } finally { phone?.close(); await s.stop(); }
});

test('CLI delegate wait/result returns references and bounded text; closing callbacks cannot block cleanup', async () => {
  const s = await setup();
  try {
    s.pending.get(s.child.thread.id)!.finish('CLI full result');
    await waitFor(() => s.h.core.journal.getTurn(s.child.lastTurn!.id)?.status === 'done');
    const output: string[] = [];
    const io = { cwd: s.h.dataDir, env: { BOITE_THREAD_ID: s.threadId, BOITE_CORE_URL: s.h.url, BOITE_AGENT_TOKEN: s.h.core.agents.tokenFor(s.threadId) }, out: (text: string) => output.push(text), err: (text: string) => output.push(text) };
    expect(await runCli(['--data-dir', s.h.dataDir, '--thread', s.threadId, 'delegate', 'wait', s.child.thread.id, '--timeout', '0', '--json'], io)).toBe(0);
    expect(JSON.parse(output.pop()!).state).toBe('result_available');
    expect(await runCli(['--data-dir', s.h.dataDir, '--thread', s.threadId, 'delegate', 'result', s.child.thread.id, s.child.lastTurn!.id, '--json'], io)).toBe(0);
    expect(JSON.parse(output.pop()!).text).toBe('CLI full result');
    const connection = new ServerConnection(s.h.core);
    let released = 0;
    connection.onClose(() => { throw new Error('unrelated failed cleanup'); });
    connection.onClose(() => released++);
    connection.close(1000);
    connection.onClose(() => released++);
    expect(released).toBe(2);
  } finally { await s.stop(); }
});

const PIXEL = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';

function roomOn(accountId: string, usedPercent = 25): AccountQuota {
  return { accountId, providerId: 'echo', providerName: 'Fixture', label: 'Fixture', enabled: true, status: 'ready', checkedAt: Date.now(), error: null,
    windows: [{ id: 'weekly', label: 'Weekly', usedPercent, resetsAt: Date.now() + 60_000 }] };
}

/** The child's usage limit resume, cut by a restart handoff: the next core continues it unless something decides otherwise. */
async function cutChildResume(s: Awaited<ReturnType<typeof setup>>) {
  const agentId = s.child.thread.id;
  const first = s.pending.get(agentId)!;
  first.limit(Date.now() + 300);
  await waitFor(() => s.pending.get(agentId) !== first);
  const cut = s.h.core.journal.listTurns(agentId)[1]!;
  await s.h.core.threads.handoff.begin(0);
  expect(s.h.core.journal.getSetting('delegation-restart-cut')).toEqual([{ childId: agentId, turnId: cut.id }]);
  return { agentId, first, cut };
}

async function closeSetup(s: Awaited<ReturnType<typeof setup>>): Promise<void> {
  s.client.close();
  await s.h.server.stop();
  await s.h.core.close();
}

// Before, the stop the restart cut was the child's result as soon as the next core started, while its continuation still waited on the quota check.
test('a delegated cut quota resume stays pending for its parent while the restart reads its quota, then delivers the continuation', async () => {
  const s = await setup();
  const { marginMs, startDelayMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  const quota = Promise.withResolvers<AccountQuota>();
  let reads: ReturnType<typeof spyOn> | undefined;
  let recovered: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    const { agentId, cut } = await cutChildResume(s);
    const seat = s.h.core.accounts.add({ providerId: 'echo', label: 'Other seat' });
    await s.client.call('threads.update', { threadId: agentId, accountId: seat.id });
    await closeSetup(s);
    reads = spyOn(QuotaStore.prototype, 'readAccount').mockImplementation(() => quota.promise);
    recovered = await startTestCore({ dataDir: s.h.dataDir });
    const core = recovered.core;
    await waitFor(() => reads!.mock.calls.length > 0, 5_000);
    const client = await recovered.connect();
    const waited = await client.call('delegation.wait', { threadId: s.threadId, agentId, timeoutMs: 0 });
    const view = await client.call('delegation.get', { threadId: s.threadId });
    const busy = childBusy(core, core.threads.require(agentId));
    expect({ state: waited.state, settlement: view.settlement, resultRef: view.agents[0]?.resultRef ?? null, busy, receipt: core.journal.turnRequest(agentId, `restart_${cut.id}`) })
      .toEqual({ state: 'waiting_for_children', settlement: 'waiting_for_children', resultRef: null, busy: true, receipt: null });
    const result = client.call('delegation.wait', { threadId: s.threadId, agentId, timeoutMs: 5000 });
    quota.resolve(roomOn(seat.id));
    await waitFor(() => s.pending.get(agentId)?.ctx.turn.id === core.journal.turnRequest(agentId, `restart_${cut.id}`)?.turn_id, 5_000);
    s.pending.get(agentId)!.finish('Result after the restart');
    expect(await result).toMatchObject({ state: 'result_available', agents: [{ result: 'Result after the restart' }] });
    expect(core.journal.listTurns(agentId)).toHaveLength(3);
  } finally {
    LIMIT_RESUME.marginMs = marginMs;
    LIMIT_RESUME.startDelayMs = startDelayMs;
    quota.resolve(roomOn('none'));
    reads?.mockRestore();
    await recovered?.stop();
    await s.stop();
  }
});

// Before, a continuation admitted but still queued was stopped by the next restart, which then sent a second continuation of it.
test('a delegated quota continuation still queued when another restart comes goes back in line as the same turn', async () => {
  const s = await setup();
  const { marginMs, startDelayMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  let blocked: ReturnType<typeof spyOn> | undefined;
  let rooms: ReturnType<typeof spyOn> | undefined;
  let middle: Awaited<ReturnType<typeof startTestCore>> | undefined;
  let last: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    const { agentId, cut } = await cutChildResume(s);
    await closeSetup(s);
    // The next core admits the continuation, which waits in the scheduler's queue.
    const canRun = Delegation.prototype.canRun;
    blocked = spyOn(Delegation.prototype, 'canRun').mockImplementation(function (this: Delegation, threadId, ...rest) {
      return threadId !== agentId && canRun.call(this, threadId, ...rest);
    });
    middle = await startTestCore({ dataDir: s.h.dataDir });
    const core = middle.core;
    await waitFor(() => core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, 5_000);
    const queued = core.journal.getTurn(core.journal.turnRequest(agentId, `restart_${cut.id}`)!.turn_id)!;
    expect(core.scheduler.state().queued.map(entry => entry.turnId)).toEqual([queued.id]);
    await core.threads.handoff.begin(0);
    const carried = core.threads.handoff.carries(queued.id);
    await middle.server.stop();
    await core.close();
    blocked.mockRestore();

    // Its admission proof stayed in the core that took it. Admitted on its provider's reset, on the selection that hit the limit,
    // the continuation keeps that basis (`quotaBasis`): this core reads no room a provider without a reader could not confirm.
    rooms = spyOn(LimitResumes.prototype, 'roomOn').mockResolvedValue({});
    last = await startTestCore({ dataDir: s.h.dataDir });
    const next = last.core;
    await waitFor(() => s.pending.get(agentId)?.ctx.turn.id === queued.id || next.journal.getTurn(queued.id)?.status !== 'queued', 5_000);
    await Bun.sleep(200);
    expect({ carried, status: next.journal.getTurn(queued.id)?.status, turns: next.journal.listTurns(agentId).length, again: next.journal.turnRequest(agentId, `restart_${queued.id}`), reads: rooms.mock.calls.length })
      .toEqual({ carried: true, status: 'running', turns: 3, again: null, reads: 0 });
    const client = await last.connect();
    const result = client.call('delegation.wait', { threadId: s.threadId, agentId, timeoutMs: 5000 });
    s.pending.get(agentId)!.finish('Result after two restarts');
    expect(await result).toMatchObject({ state: 'result_available', agents: [{ result: 'Result after two restarts' }] });
  } finally {
    LIMIT_RESUME.marginMs = marginMs;
    LIMIT_RESUME.startDelayMs = startDelayMs;
    blocked?.mockRestore();
    rooms?.mockRestore();
    await last?.stop();
    if (!last) await middle?.stop();
    await s.stop();
  }
});

// The second restart reads the request back from the first one's continuation, which carries the task too.
test('a subagent cut by two restarts still has the request the user sent it, and its task once', async () => {
  const s = await setup();
  const cores: Awaited<ReturnType<typeof startTestCore>>[] = [];
  try {
    const agentId = s.child.thread.id;
    let current = s.pending.get(agentId)!;
    const next = async () => {
      await waitFor(() => s.pending.get(agentId) !== current, 5_000);
      current = s.pending.get(agentId)!;
    };
    current.finish('Text');
    await waitFor(() => s.h.core.journal.lastTurn(agentId)?.status === 'done');
    await s.client.call('turns.start', { threadId: agentId, prompt: 'Skip the vendored files' });
    await next();
    await s.h.core.threads.handoff.begin(0);
    await closeSetup(s);
    const asked: string[] = [];
    for (let restart = 1; restart <= 2; restart += 1) {
      const { core, server } = cores[cores.push(await startTestCore({ dataDir: s.h.dataDir })) - 1]!;
      await next();
      const opening = [...core.journal.walkTurnMessages(agentId, current.ctx.turn.id)].find(message => message.role === 'system')?.parts[0];
      asked.push(opening?.type === 'text' ? opening.text : '');
      if (restart === 2) break;
      await core.threads.handoff.begin(0);
      await server.stop();
      await core.close();
    }
    expect(asked[0]).toContain('"Return text"');
    expect(asked[0]).toEndWith('<interrupted-user-messages>\nSkip the vendored files\n</interrupted-user-messages>');
    expect(asked[1]).toBe(asked[0]!);
  } finally {
    await cores.at(-1)?.stop();
    await s.stop();
  }
});

// The continuation goes to a fresh session on a model without images: refused before its receipt, as without room, the stop is the child's result.
test('a restart refuses a delegated cut quota resume whose history has images the new model cannot take, and the parent gets the stop', async () => {
  const s = await setup();
  const { marginMs, startDelayMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  const textOnly = { id: 'echo-text', name: 'Text Echo', images: false as const };
  const quota = Promise.withResolvers<AccountQuota>();
  let reads: ReturnType<typeof spyOn> | undefined;
  let recovered: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    const agentId = s.child.thread.id;
    const first = s.pending.get(agentId)!;
    const shot = first.ctx.emit.startMessage('assistant');
    first.ctx.emit.part(shot, 0, { type: 'image', mimeType: 'image/png', data: PIXEL, alt: 'chart.png' });
    first.ctx.emit.complete(shot, 'complete');
    const { cut } = await cutChildResume(s);
    s.h.core.providers.require('echo').models.push(textOnly);
    const seat = s.h.core.accounts.add({ providerId: 'echo', label: 'Other seat' });
    expect((await s.client.call('threads.update', { threadId: agentId, accountId: seat.id, model: textOnly.id })).sessionId).toBeNull();
    await closeSetup(s);
    reads = spyOn(QuotaStore.prototype, 'readAccount').mockImplementation(() => quota.promise);
    recovered = await startTestCore({ dataDir: s.h.dataDir });
    const core = recovered.core;
    if (!core.providers.require('echo').models.some(model => model.id === textOnly.id)) core.providers.require('echo').models.push(textOnly);
    await waitFor(() => reads!.mock.calls.length > 0, 5_000);
    const ended = spyOn(core.delegation, 'quotaResumeEnded');
    quota.resolve(roomOn(seat.id));
    await waitFor(() => core.journal.getSetting('delegation-restart-cut') === undefined, 5_000);
    await Bun.sleep(50);
    const letters = core.delegation.get(s.threadId).messages.filter(letter => letter.origin === 'result');
    expect({ receipt: core.journal.turnRequest(agentId, `restart_${cut.id}`), turns: core.journal.listTurns(agentId).length, finalizations: ended.mock.calls.length, letters: letters.length })
      .toEqual({ receipt: null, turns: 2, finalizations: 1, letters: 1 });
    const client = await recovered.connect();
    expect(await client.call('delegation.wait', { threadId: s.threadId, agentId, timeoutMs: 0 })).toMatchObject({ state: 'result_available' });
  } finally {
    LIMIT_RESUME.marginMs = marginMs;
    LIMIT_RESUME.startDelayMs = startDelayMs;
    quota.resolve(roomOn('none'));
    reads?.mockRestore();
    await recovered?.stop();
    await s.stop();
  }
});

// Before, the admitted continuation was in no scheduler queue, so the next handoff left it out and the core after it failed it as a crash.
test('a delegated quota continuation whose dispatch failed after its receipt goes on as the same turn after the next restart', async () => {
  const s = await setup();
  const { marginMs, startDelayMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  let failing: ReturnType<typeof spyOn> | undefined;
  let rooms: ReturnType<typeof spyOn> | undefined;
  let middle: Awaited<ReturnType<typeof startTestCore>> | undefined;
  let last: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    const { agentId, cut } = await cutChildResume(s);
    await closeSetup(s);
    // The receipt commits, then the dispatch of the continuation throws once.
    const enqueue = Scheduler.prototype.enqueue;
    let thrownOnce = false;
    failing = spyOn(Scheduler.prototype, 'enqueue').mockImplementation(function (this: Scheduler, turn, ...rest) {
      if (!thrownOnce && turn.threadId === agentId && turn.execution?.operation === 'resume') { thrownOnce = true; throw new Error('injected dispatch failure'); }
      return enqueue.call(this, turn, ...rest);
    });
    middle = await startTestCore({ dataDir: s.h.dataDir });
    const core = middle.core;
    await waitFor(() => thrownOnce && core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, 5_000);
    const admitted = core.journal.getTurn(core.journal.turnRequest(agentId, `restart_${cut.id}`)!.turn_id)!;
    expect({ status: admitted.status, scheduled: core.scheduler.state().queued.some(entry => entry.turnId === admitted.id) }).toEqual({ status: 'queued', scheduled: false });
    failing.mockRestore();
    await core.threads.handoff.begin(0);
    const carried = core.threads.handoff.carries(admitted.id);
    await middle.server.stop();
    await core.close();

    // A continuation of a resume admitted on its provider's reset, on the same selection: the next core reads no room for it.
    rooms = spyOn(LimitResumes.prototype, 'roomOn').mockResolvedValue({});
    last = await startTestCore({ dataDir: s.h.dataDir });
    const next = last.core;
    await waitFor(() => s.pending.get(agentId)?.ctx.turn.id === admitted.id || next.journal.getTurn(admitted.id)?.status !== 'queued', 5_000);
    await Bun.sleep(200);
    expect({ carried, status: next.journal.getTurn(admitted.id)?.status, turns: next.journal.listTurns(agentId).length, again: next.journal.turnRequest(agentId, `restart_${admitted.id}`), reads: rooms.mock.calls.length })
      .toEqual({ carried: true, status: 'running', turns: 3, again: null, reads: 0 });
    const client = await last.connect();
    const result = client.call('delegation.wait', { threadId: s.threadId, agentId, timeoutMs: 5000 });
    s.pending.get(agentId)!.finish('Result after the failed dispatch');
    expect(await result).toMatchObject({ state: 'result_available', agents: [{ result: 'Result after the failed dispatch' }] });
    expect(next.delegation.get(s.threadId).messages.filter(letter => letter.origin === 'result')).toHaveLength(1);
  } finally {
    LIMIT_RESUME.marginMs = marginMs;
    LIMIT_RESUME.startDelayMs = startDelayMs;
    failing?.mockRestore();
    rooms?.mockRestore();
    await last?.stop();
    if (!last) await middle?.stop();
    await s.stop();
  }
});

// Before, a Stop of the child while its cut waited on the quota check counted nothing and its parent never got the stopped turn.
test.each(['the child', 'the team'] as const)('a Stop of %s while a restart reads the cut quota resume ends it once, with the result only for a targeted Stop', async target => {
  const s = await setup();
  const { marginMs, startDelayMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  const quota = Promise.withResolvers<AccountQuota>();
  let reads: ReturnType<typeof spyOn> | undefined;
  let recovered: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    const { agentId, cut } = await cutChildResume(s);
    const seat = s.h.core.accounts.add({ providerId: 'echo', label: 'Other seat' });
    await s.client.call('threads.update', { threadId: agentId, accountId: seat.id });
    await closeSetup(s);
    reads = spyOn(QuotaStore.prototype, 'readAccount').mockImplementation(() => quota.promise);
    recovered = await startTestCore({ dataDir: s.h.dataDir });
    const core = recovered.core;
    await waitFor(() => reads!.mock.calls.length > 0, 5_000);
    const client = await recovered.connect();
    const ended = spyOn(core.delegation, 'quotaResumeEnded');
    const stopped = await client.call('delegation.stop', { threadId: s.threadId, ...(target === 'the child' ? { agentId } : {}) });
    quota.resolve(roomOn(seat.id));
    await waitFor(() => core.journal.getSetting('delegation-restart-cut') === undefined, 5_000);
    await Bun.sleep(200);
    const letters = core.delegation.get(s.threadId).messages.filter(letter => letter.origin === 'result');
    const waited = await client.call('delegation.wait', { threadId: s.threadId, agentId, timeoutMs: 0 });
    expect({ stopped, receipt: core.journal.turnRequest(agentId, `restart_${cut.id}`), turns: core.journal.listTurns(agentId).length, busy: childBusy(core, core.threads.require(agentId)), letters: letters.length, finalizations: ended.mock.calls.length, paused: core.delegation.config(s.threadId).paused })
      .toEqual({ stopped: { stopped: 1 }, receipt: null, turns: 2, busy: false, letters: target === 'the child' ? 1 : 0, finalizations: 0, paused: target === 'the team' });
    if (target === 'the child') expect(waited).toMatchObject({ state: 'result_available' });
  } finally {
    LIMIT_RESUME.marginMs = marginMs;
    LIMIT_RESUME.startDelayMs = startDelayMs;
    quota.resolve(roomOn('none'));
    reads?.mockRestore();
    await recovered?.stop();
    await s.stop();
  }
});

// Before, the Stop found no turn in the scheduler and counted nothing; the next handoff carried the continuation and the core after it ran it.
test('a targeted Stop of a restart continuation whose dispatch failed settles that turn once and no later restart runs it', async () => {
  const s = await setup();
  const { marginMs, startDelayMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  let failing: ReturnType<typeof spyOn> | undefined;
  let middle: Awaited<ReturnType<typeof startTestCore>> | undefined;
  let last: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    const { agentId, cut } = await cutChildResume(s);
    await closeSetup(s);
    const enqueue = Scheduler.prototype.enqueue;
    let thrownOnce = false;
    failing = spyOn(Scheduler.prototype, 'enqueue').mockImplementation(function (this: Scheduler, turn, ...rest) {
      if (!thrownOnce && turn.threadId === agentId && turn.execution?.operation === 'resume') { thrownOnce = true; throw new Error('injected dispatch failure'); }
      return enqueue.call(this, turn, ...rest);
    });
    middle = await startTestCore({ dataDir: s.h.dataDir });
    const core = middle.core;
    await waitFor(() => thrownOnce && core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, 5_000);
    failing.mockRestore();
    const admitted = core.journal.turnRequest(agentId, `restart_${cut.id}`)!.turn_id;
    const client = await middle.connect();
    const finished: string[] = [];
    core.bus.onAny((name, payload) => { if (name === 'turn.finished' && (payload as RpcEvents['turn.finished']).threadId === agentId) finished.push((payload as RpcEvents['turn.finished']).id); });
    const stopped = await client.call('delegation.stop', { threadId: s.threadId, agentId });
    await Bun.sleep(200);
    const letters = (of: typeof core) => of.delegation.get(s.threadId).messages.filter(letter => letter.origin === 'result').length;
    const settled = { stopped, status: core.journal.getTurn(admitted)?.status, finished: [...finished], letters: letters(core) };
    await core.threads.handoff.begin(0);
    const carried = core.threads.handoff.carries(admitted);
    client.close();
    await middle.server.stop();
    await core.close();

    last = await startTestCore({ dataDir: s.h.dataDir });
    const next = last.core;
    await waitFor(() => s.pending.get(agentId)?.ctx.turn.id === admitted || next.journal.getTurn(admitted)?.status !== 'queued', 5_000);
    await Bun.sleep(300);
    expect({ settled, carried, after: { status: next.journal.getTurn(admitted)?.status, ran: s.pending.get(agentId)?.ctx.turn.id === admitted, turns: next.journal.listTurns(agentId).length, letters: letters(next) } })
      .toEqual({ settled: { stopped: { stopped: 1 }, status: 'stopped', finished: [admitted], letters: 1 }, carried: false, after: { status: 'stopped', ran: false, turns: 3, letters: 1 } });
  } finally {
    LIMIT_RESUME.marginMs = marginMs;
    LIMIT_RESUME.startDelayMs = startDelayMs;
    failing?.mockRestore();
    await last?.stop();
    if (!last) await middle?.stop();
    await s.stop();
  }
});

// Before, a Stop whose staged result committed but whose cut clearing then threw left the cut to the quota read, which admitted it anyway.
test.each(['the child', 'the team'] as const)('a committed Stop of %s keeps the delayed quota read of a cut from admitting it even when clearing the cut failed', async target => {
  const s = await setup();
  const { marginMs, startDelayMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  const quota = Promise.withResolvers<AccountQuota>();
  let reads: ReturnType<typeof spyOn> | undefined;
  let recovered: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    const { agentId, cut } = await cutChildResume(s);
    const seat = s.h.core.accounts.add({ providerId: 'echo', label: 'Other seat' });
    await s.client.call('threads.update', { threadId: agentId, accountId: seat.id });
    await closeSetup(s);
    reads = spyOn(QuotaStore.prototype, 'readAccount').mockImplementation(() => quota.promise);
    recovered = await startTestCore({ dataDir: s.h.dataDir });
    const core = recovered.core;
    await waitFor(() => reads!.mock.calls.length > 0, 5_000);
    // Clearing the cut fails once, after the Stop and its result policy committed.
    const clear = core.journal.deleteSetting.bind(core.journal);
    let failed = false;
    core.journal.deleteSetting = ((key: string) => {
      if (!failed && key === 'delegation-restart-cut') { failed = true; throw new Error('injected cut clearing failure'); }
      return clear(key);
    }) as typeof core.journal.deleteSetting;
    const client = await recovered.connect();
    await client.call('delegation.stop', { threadId: s.threadId, ...(target === 'the child' ? { agentId } : {}) }).catch(() => undefined);
    const cutPending = core.journal.getSetting('delegation-restart-cut') !== undefined;
    const owed = hasComposerResult(core, cut.id);
    quota.resolve(roomOn(seat.id));
    await waitFor(() => core.journal.getSetting('delegation-restart-cut') === undefined || core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, 5_000);
    await Bun.sleep(200);
    const letters = core.delegation.get(s.threadId).messages.filter(letter => letter.origin === 'result').length;
    expect({ failed, cutPending, owedBefore: owed, receipt: core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, turns: core.journal.listTurns(agentId).length, owedAfter: hasComposerResult(core, cut.id), letters, cutAfter: core.journal.getSetting('delegation-restart-cut') ?? null })
      // The child's Stop settles its result at once, its failed clearing contained: nothing stays owed for the quota read.
      .toEqual({ failed: true, cutPending: true, owedBefore: false, receipt: false, turns: 2, owedAfter: false, letters: target === 'the child' ? 1 : 0, cutAfter: null });
  } finally {
    LIMIT_RESUME.marginMs = marginMs;
    LIMIT_RESUME.startDelayMs = startDelayMs;
    quota.resolve(roomOn('none'));
    reads?.mockRestore();
    await recovered?.stop();
    await s.stop();
  }
});

// Before, `turns.stop` with the continuation's ID found it in no scheduler queue and stopped nothing; a stale ID must still stop nothing.
test('a Stop of the thread naming a restart continuation whose dispatch failed settles that exact turn and refuses a stale ID', async () => {
  const s = await setup();
  const { marginMs, startDelayMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  let failing: ReturnType<typeof spyOn> | undefined;
  let middle: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    const { agentId, cut } = await cutChildResume(s);
    await closeSetup(s);
    const enqueue = Scheduler.prototype.enqueue;
    let thrownOnce = false;
    failing = spyOn(Scheduler.prototype, 'enqueue').mockImplementation(function (this: Scheduler, turn, ...rest) {
      if (!thrownOnce && turn.threadId === agentId && turn.execution?.operation === 'resume') { thrownOnce = true; throw new Error('injected dispatch failure'); }
      return enqueue.call(this, turn, ...rest);
    });
    middle = await startTestCore({ dataDir: s.h.dataDir });
    const core = middle.core;
    await waitFor(() => thrownOnce && core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, 5_000);
    failing.mockRestore();
    const admitted = core.journal.turnRequest(agentId, `restart_${cut.id}`)!.turn_id;
    const client = await middle.connect();
    const finished: string[] = [];
    core.bus.onAny((name, payload) => { if (name === 'turn.finished' && (payload as RpcEvents['turn.finished']).threadId === agentId) finished.push((payload as RpcEvents['turn.finished']).id); });
    const stale = await client.call('turns.stop', { threadId: agentId, expectedTurnId: cut.id });
    const staleStatus = core.journal.getTurn(admitted)?.status;
    const stopped = await client.call('turns.stop', { threadId: agentId, expectedTurnId: admitted });
    await Bun.sleep(200);
    await core.threads.handoff.begin(0);
    expect({ stale, staleStatus, stopped, status: core.journal.getTurn(admitted)?.status, finished, letters: core.delegation.get(s.threadId).messages.filter(letter => letter.origin === 'result').length, carried: core.threads.handoff.carries(admitted) })
      .toEqual({ stale: { stopped: false }, staleStatus: 'queued', stopped: { stopped: true }, status: 'stopped', finished: [admitted], letters: 1, carried: false });
  } finally {
    LIMIT_RESUME.marginMs = marginMs;
    LIMIT_RESUME.startDelayMs = startDelayMs;
    failing?.mockRestore();
    await middle?.stop();
    await s.stop();
  }
});

// Before, the quota read's wake threw on the same failing clearing: an unhandled rejection, and the stopped turn's result never sent.
test('a Stop and the quota wake both failing to clear a cut leak no rejection and keep the Stop and its result', async () => {
  const s = await setup();
  const { marginMs, startDelayMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  const quota = Promise.withResolvers<AccountQuota>();
  const unhandled: unknown[] = [];
  const onUnhandled = (reason: unknown) => { unhandled.push(reason); };
  process.on('unhandledRejection', onUnhandled);
  let reads: ReturnType<typeof spyOn> | undefined;
  let recovered: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    const { agentId, cut } = await cutChildResume(s);
    const seat = s.h.core.accounts.add({ providerId: 'echo', label: 'Other seat' });
    await s.client.call('threads.update', { threadId: agentId, accountId: seat.id });
    await closeSetup(s);
    reads = spyOn(QuotaStore.prototype, 'readAccount').mockImplementation(() => quota.promise);
    recovered = await startTestCore({ dataDir: s.h.dataDir });
    const core = recovered.core;
    await waitFor(() => reads!.mock.calls.length > 0, 5_000);
    const clear = core.journal.deleteSetting.bind(core.journal);
    let failures = 0;
    core.journal.deleteSetting = ((key: string) => {
      if (failures < 2 && key === 'delegation-restart-cut') { failures++; throw new Error('injected cut clearing failure'); }
      return clear(key);
    }) as typeof core.journal.deleteSetting;
    const client = await recovered.connect();
    await client.call('delegation.stop', { threadId: s.threadId, agentId }).catch(() => undefined);
    quota.resolve(roomOn(seat.id));
    await waitFor(() => failures === 2, 5_000).catch(() => undefined);
    await Bun.sleep(300);
    const waited = await client.call('delegation.wait', { threadId: s.threadId, agentId, timeoutMs: 0 });
    expect({ failures, unhandled: unhandled.length, marker: core.journal.stopRequested(cut.id), receipt: core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, turns: core.journal.listTurns(agentId).length, owed: hasComposerResult(core, cut.id), letters: core.delegation.get(s.threadId).messages.filter(letter => letter.origin === 'result').length, state: waited.state })
      .toEqual({ failures: 2, unhandled: 0, marker: true, receipt: false, turns: 2, owed: false, letters: 1, state: 'result_available' });
  } finally {
    process.off('unhandledRejection', onUnhandled);
    LIMIT_RESUME.marginMs = marginMs;
    LIMIT_RESUME.startDelayMs = startDelayMs;
    quota.resolve(roomOn('none'));
    reads?.mockRestore();
    await recovered?.stop();
    await s.stop();
  }
});

// A failed refusal commit leaves the cut undecided and owes no result until a later decision commits.
test.each(['quota stays exhausted', 'quota becomes available'] as const)('a delegated cut retries a failed refusal commit when %s', async outcome => {
  const s = await setup();
  const { marginMs, startDelayMs, maxStepMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  LIMIT_RESUME.maxStepMs = 500;
  const quota = Promise.withResolvers<AccountQuota>();
  let reads: ReturnType<typeof spyOn> | undefined;
  let recovered: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    const { agentId, cut } = await cutChildResume(s);
    const seat = s.h.core.accounts.add({ providerId: 'echo', label: 'Other seat' });
    await s.client.call('threads.update', { threadId: agentId, accountId: seat.id });
    await closeSetup(s);
    reads = spyOn(QuotaStore.prototype, 'readAccount').mockImplementation(() => quota.promise);
    recovered = await startTestCore({ dataDir: s.h.dataDir });
    const core = recovered.core;
    await waitFor(() => reads!.mock.calls.length > 0, 5_000);
    const clear = core.journal.deleteSetting.bind(core.journal);
    let failed = 0;
    core.journal.deleteSetting = ((key: string) => {
      if (key === 'delegation-restart-cut' && failed === 0) { failed++; throw new Error('injected cut clearing failure'); }
      return clear(key);
    }) as typeof core.journal.deleteSetting;
    const first = s.pending.get(agentId);
    quota.resolve(roomOn(seat.id, 100));
    const letters = (of: typeof core) => of.delegation.get(s.threadId).messages.filter(letter => letter.origin === 'result').length;
    const recorded = () => core.journal.getSetting('delegation-restart-cut') !== undefined;
    await waitFor(() => failed === 1, 5_000);
    expect({ letters: letters(core), owed: hasComposerResult(core, cut.id), cut: recorded() })
      .toEqual({ letters: 0, owed: false, cut: true });
    const receipt = () => core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null;
    const hasRoom = outcome === 'quota becomes available';
    if (hasRoom) reads.mockImplementation(async () => roomOn(seat.id));
    await waitFor(() => !recorded() && (hasRoom ? s.pending.get(agentId) !== first : letters(core) === 1), 2_500).catch(() => undefined);
    core.delegation.resumeAfterRestart();
    expect({ cut: recorded(), receipt: receipt(), dispatched: s.pending.get(agentId) !== first, letters: letters(core) })
      .toEqual({ cut: false, receipt: hasRoom, dispatched: hasRoom, letters: hasRoom ? 0 : 1 });
  } finally {
    LIMIT_RESUME.marginMs = marginMs;
    LIMIT_RESUME.startDelayMs = startDelayMs;
    LIMIT_RESUME.maxStepMs = maxStepMs;
    quota.resolve(roomOn('none'));
    reads?.mockRestore();
    await recovered?.stop();
    await s.stop();
  }
});

test('a team view reads each finished answer once, and again only after its thread changed', async () => {
  const s = await setup();
  try {
    const agentId = s.child.thread.id;
    const { journal } = s.h.core;
    const finished = s.client.next('turn.finished', turn => turn.threadId === agentId);
    s.pending.get(agentId)!.finish('First line.\nThe answer.');
    await finished;
    const view = async () => (await s.client.call('delegation.get', { threadId: s.threadId })).agents[0]!.result;
    expect(await view()).toBe('First line.\nThe answer.');
    const prepare = spyOn(journal.db, 'prepare');
    const reads = () => prepare.mock.calls.filter(([sql]) => sql.includes('AS head')).length;
    try {
      for (let n = 0; n < 3; n++) expect(await view()).toBe('First line.\nThe answer.');
      // A write to another thread leaves it alone.
      journal.putMessage({ id: 'msg_parent', threadId: s.threadId, turnId: 'trn_x', role: 'assistant', state: 'complete', createdAt: 1, parts: [{ type: 'text', text: 'parent' }] });
      expect(await view()).toBe('First line.\nThe answer.');
      expect(reads()).toBe(0);
      const answer = journal.listMessages(agentId).findLast(message => message.role === 'assistant')!;
      journal.setMessagePart(answer.id, 2, { type: 'text', text: 'Another answer.' });
      expect(await view()).toBe('First line.\nAnother answer.');
      expect(reads()).toBe(1);
    } finally { prepare.mockRestore(); }
  } finally { await s.stop(); }
});

test('an answer read inside a transaction that rolls back is not given again', async () => {
  const s = await setup();
  try {
    const agentId = s.child.thread.id;
    const { journal, delegation } = s.h.core;
    const finished = s.client.next('turn.finished', turn => turn.threadId === agentId);
    s.pending.get(agentId)!.finish('First line.\nThe answer.');
    await finished;
    const view = () => delegation.get(s.threadId).agents[0]!.result;
    expect(view()).toBe('First line.\nThe answer.');
    const answer = journal.listMessages(agentId).findLast(message => message.role === 'assistant')!;
    const undone = new Error('undone');
    expect(() => journal.db.transaction(() => {
      journal.setMessagePart(answer.id, 2, { type: 'text', text: 'Never written.' });
      expect(view()).toBe('First line.\nNever written.');
      throw undone;
    })()).toThrow(undone);
    // This write gets the revision the one undone had.
    journal.setMessagePart(answer.id, 2, { type: 'text', text: 'Another answer.' });
    expect(view()).toBe('First line.\nAnother answer.');
  } finally { await s.stop(); }
});

/** A wait whose answers are read only once the test says so. */
function heldWait(s: Awaited<ReturnType<typeof setup>>) {
  const reads: ReturnType<typeof Promise.withResolvers<void>>[] = [];
  const waits = new DelegationWaits(s.h.core, (threadId, results) => s.h.core.delegation.members(threadId, results), undefined, () => {
    const read = Promise.withResolvers<void>();
    reads.push(read);
    return read.promise;
  });
  return { reads, waits };
}

test('a wait goes on when its child starts again while the answer is read', async () => {
  const s = await setup();
  try {
    const agentId = s.child.thread.id;
    const { reads, waits } = heldWait(s);
    let ended = false;
    const result = waits.wait({ threadId: s.threadId, timeoutMs: 5_000 }).finally(() => { ended = true; });
    s.pending.get(agentId)!.finish('First answer.');
    await waitFor(() => reads.length === 1);
    s.pending.delete(agentId);
    await s.client.call('delegation.send', { threadId: s.threadId, toThreadId: agentId, text: 'One more file', requestId: 'more' });
    await waitFor(() => s.pending.has(agentId));
    reads[0]!.resolve();
    await Bun.sleep(10);
    expect(ended).toBe(false);
    s.pending.get(agentId)!.finish('Second answer.');
    await waitFor(() => reads.length === 2);
    reads[1]!.resolve();
    expect(await result).toMatchObject({ state: 'settled', timedOut: false, agents: [{ result: 'Second answer.' }] });
    expect(waits.size).toBe(0);
  } finally { await s.stop(); }
});

test('a team that is done before the deadline did not time out, however long its answers take to read', async () => {
  const s = await setup();
  try {
    const { reads, waits } = heldWait(s);
    s.pending.get(s.child.thread.id)!.finish('The answer.');
    await waitFor(() => s.h.core.journal.getTurn(s.child.lastTurn!.id)?.status === 'done');
    const result = waits.wait({ threadId: s.threadId, timeoutMs: 0 });
    await Bun.sleep(20);
    reads[0]!.resolve();
    expect(await result).toMatchObject({ state: 'settled', timedOut: false, agents: [{ result: 'The answer.' }] });
  } finally { await s.stop(); }
});

test('a core that stops while a wait reads its answers ends the wait, and a failed read is its error', async () => {
  const s = await setup();
  try {
    const { reads, waits } = heldWait(s);
    s.pending.get(s.child.thread.id)!.finish('The answer.');
    const failing = waits.wait({ threadId: s.threadId, timeoutMs: 5_000 }).catch((error: unknown) => error as Error);
    await waitFor(() => reads.length === 1);
    reads[0]!.reject(new Error('disk I/O error'));
    expect((await failing as Error).message).toBe('disk I/O error');
    const stopping = waits.wait({ threadId: s.threadId, timeoutMs: 5_000 }).catch((error: unknown) => error as Error);
    await waitFor(() => reads.length === 2);
    waits.close();
    expect((await stopping as Error).message).toContain('stopping');
    reads[1]!.resolve();
    await Bun.sleep(0);
    expect(waits.size).toBe(0);
  } finally { await s.stop(); }
});

test('a wait looks at its team only when one of its agents changed, and reads their answers once it ends', async () => {
  const s = await setup();
  try {
    const agentId = s.child.thread.id;
    const { core } = s.h;
    const agents = mock((threadId: string, _results: boolean) => core.delegation.get(threadId).agents);
    const ready = mock(async () => { expect(agents.mock.calls.some(call => call[1])).toBe(false); });
    const waits = new DelegationWaits(core, agents, undefined, ready);
    const result = waits.wait({ threadId: s.threadId, timeoutMs: 5_000 });
    expect(agents.mock.calls.map(call => call[1])).toEqual([false]);
    // Ten turns of other conversations end, as they do all day on a busy machine.
    const turn = core.journal.listTurns(agentId).at(-1)!;
    for (let n = 0; n < 10; n++) core.bus.emit('turn.finished', { ...turn, id: `trn_other_${n}`, threadId: `thr_other_${n}` });
    await Bun.sleep(0);
    expect(agents).toHaveBeenCalledTimes(1);
    s.pending.get(agentId)!.finish('The answer.');
    expect(await result).toMatchObject({ state: 'settled', timedOut: false, agents: [{ result: 'The answer.' }] });
    const asked = agents.mock.calls.map(call => call[1]);
    expect(asked.filter(Boolean)).toHaveLength(1);
    expect(asked.at(-1)).toBe(true);
    expect(ready).toHaveBeenCalledTimes(1);
    expect(waits.size).toBe(0);
  } finally { await s.stop(); }
});

test('the answers of a team are read a few at a time, and the loop runs in between', async () => {
  const s = await setup();
  try {
    const { core } = s.h;
    const turn = core.journal.listTurns(s.child.thread.id).at(-1)!;
    const turns = Array.from({ length: 6 }, (_, n) => ({ ...turn, id: `trn_${n}`, threadId: `thr_${n}`, status: 'done' as const }));
    const prepare = spyOn(core.journal.db, 'prepare');
    const reads = () => prepare.mock.calls.filter(([sql]) => sql.includes('AS head')).length;
    let clock = 0;
    const now = spyOn(performance, 'now').mockImplementation(() => clock += 10);
    try {
      const seen = new Set<number>();
      let reading = true;
      const watch = () => { seen.add(reads()); if (reading) setImmediate(watch); };
      setImmediate(watch);
      await readAnswers(core, turns);
      reading = false;
      expect(reads()).toBe(6);
      expect([...seen].filter(count => count > 0 && count < 6).length).toBeGreaterThan(1);
      // Read once: the second time none is left to read.
      await readAnswers(core, turns);
      expect(reads()).toBe(6);
    } finally { now.mockRestore(); prepare.mockRestore(); }
  } finally { await s.stop(); }
});
