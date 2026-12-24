import { afterEach, expect, spyOn, test } from 'bun:test';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { DEFAULT_DELEGATION_CONFIG, type Message, type Turn } from '@boite/contracts';
import { connect } from '../src/client.ts';
import { Core } from '../src/core.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnResult } from '../src/drivers/types.ts';
import { profileFor } from '../src/providers/resolve.ts';
import { startServer, type RunningServer } from '../src/server.ts';
import { AUTO_CONTINUE } from '../src/threads/auto-continue.ts';
import { HANDOFF } from '../src/threads/handoff.ts';
import { LIMIT_RESUME } from '../src/threads/limit-resume.ts';
import { RESUME_TEXT } from '../src/threads/resume-text.ts';
import { echoThread, holdAccountTurns, letterTurn, removeDir, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const DEFAULTS = { ...HANDOFF }, CARRY_ON_DEFAULTS = { ...AUTO_CONTINUE }, LIMIT_DEFAULTS = { ...LIMIT_RESUME };
afterEach(() => {
  Object.assign(HANDOFF, DEFAULTS);
  Object.assign(AUTO_CONTINUE, CARRY_ON_DEFAULTS);
  Object.assign(LIMIT_RESUME, LIMIT_DEFAULTS);
});

test('a committed async answer is delivered once after its scheduler admission fails', async () => {
  const h = await startTestCore();
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const { journal, scheduler, threads } = h.core;
    const initial = await client.call('turns.start', { threadId, prompt: 'Plan the migration' });
    await waitFor(() => journal.getTurn(initial.id)?.status === 'done');
    const { questionId } = await client.call('questions.ask', { threadId, text: 'Which database?', options: ['SQLite'] });
    const enqueue = spyOn(scheduler, 'enqueue').mockImplementation(() => { throw new Error('synthetic failure after durable admission'); });
    try {
      await client.call('questions.answer', { threadId, questionId, optionIds: ['1'] });
    } finally { enqueue.mockRestore(); }
    const accepted = journal.lastTurn(threadId)!;
    expect(accepted.status).toBe('queued');
    scheduler.enqueue(accepted, threads.require(threadId).accountId);
    await waitFor(() => journal.getTurn(accepted.id)?.status === 'done');
    expect(journal.listMessages(threadId).filter(message => message.role === 'user').map(textOf)).toEqual(['Plan the migration', '> Which database?\n\nSQLite']);
  } finally { await h.stop(); }
});

function ask(h: TestCore): Promise<Response> {
  return fetch(`${h.url}/shutdown-for-update?pid=${process.pid}`, { method: 'POST', headers: { authorization: `Bearer ${h.token}` } });
}

interface Next { core: Core; server: RunningServer; stop(): Promise<void> }

/** The same data directory under a new core and server, the way the next process finds it. */
function startNext(h: TestCore, beforeListen?: (core: Core) => void): Next {
  const core = new Core({ dataDir: h.dataDir, token: h.token });
  beforeListen?.(core);
  const server = startServer({ core, host: '127.0.0.1', port: 0 });
  return {
    core,
    server,
    async stop() {
      await server.stop();
      await core.close();
      delete process.env.BOITE_DATA_DIR;
      await removeDir(h.dataDir);
    },
  };
}

/** What `main` does once the handoff asked for the stop. */
async function exit(h: TestCore): Promise<void> {
  await h.core.drain();
  await h.server.stop();
  await h.core.close();
}

function messagesOf(core: Core, turn: Turn): Message[] {
  return Array.from(core.journal.walkTurnMessages(turn.threadId, turn.id));
}

function textOf(message: Message | undefined): string {
  return (message?.parts ?? []).map(part => part.type === 'text' ? part.text : '').join('');
}

async function stoppedHandoff(count = 1, queuedInputSession?: string) {
  const h = await startTestCore();
  const client = await h.connect();
  const turns: Turn[] = [];
  holdAccountTurns(h);
  for (let index = 0; index < count; index += 1) {
    const { threadId } = await echoThread(h, client, `Interrupted ${index}`);
    const turn = h.core.threads.startTurn(threadId, `Continue request ${index}`);
    h.core.scheduler.stop(threadId);
    turns.push(h.core.journal.getTurn(turn.id)!);
  }
  h.core.journal.setSetting('restart-handoff', { at: Date.now(), turns: turns.map(turn => ({ turnId: turn.id, threadId: turn.threadId, was: 'running' })) });
  if (queuedInputSession !== undefined) {
    // The planned turn settled after the snapshot, while the queued input was still waiting.
    for (const turn of turns) {
      h.core.journal.putTurn({ ...turn, execution: { ...turn.execution!, queuedInputSession } });
      h.core.composer.storage.save('inputs', turn.threadId, {
        input: { text: '', attachments: [], paused: false, queued: [{ id: `cli_${turn.id}`, text: 'Queued follow-up', attachments: [] }] },
      });
    }
  }
  await exit(h);
  return { h, turns };
}

test('a handoff delivers queued input once after the planned turn acknowledged cancellation', async () => {
  const { h, turns: [source] } = await stoppedHandoff(1, 'acp-saved-session');
  const next = startNext(h);
  try {
    const { core } = next;
    const { id, threadId } = source!;
    await waitFor(() => core.journal.lastTurn(threadId)?.status === 'done');
    expect(core.journal.getTurn(id)?.execution?.queuedInputSession).toBe('acp-saved-session');
    expect(core.journal.listTurns(threadId).map(turn => [turn.status, turn.execution?.operation])).toEqual([['stopped', undefined], ['done', undefined]]);
    expect(core.journal.listMessages(threadId).filter(message => message.role === 'user').map(textOf)).toEqual(['Continue request 0', 'Queued follow-up']);
    expect(core.composer.storage.get('inputs', threadId).value?.input.queued).toEqual([]);
    expect(core.journal.getSetting('restart-handoff')).toBeFalsy();
  } finally { await next.stop(); await h.stop().catch(() => undefined); }
});

test('constructing and losing a replacement core before listening keeps the handoff durable', async () => {
  const { h, turns } = await stoppedHandoff();
  let first: Core | undefined;
  let next: Next | undefined;
  try {
    first = new Core({ dataDir: h.dataDir, token: h.token });
    expect(first.threads.handoff.inheritedTurns().size).toBe(1);
    expect(first.journal.getSetting('restart-handoff')).toBeTruthy();
    await first.close();
    first = undefined;
    next = startNext(h);
    await waitFor(() => next!.core.journal.listTurns(turns[0]!.threadId).length === 2);
    expect(next.core.journal.listTurns(turns[0]!.threadId)[1]!.execution?.operation).toBe('resume');
  } finally { await first?.close(); await next?.stop(); await h.stop().catch(() => undefined); }
});

test.each([
  { stage: 'planned', action: 'resume' },
  { stage: 'admitted', action: 'resume' },
  { stage: 'planned', action: 'stop' },
  { stage: 'planned', action: 'replace' },
])('a $stage update handoff waits past the provider-list deadline ($action)', async ({ stage, action }) => {
  const { h, turns: [source] } = await stoppedHandoff();
  const threadId = source!.threadId;
  let admitted: string | undefined;
  if (stage === 'admitted') {
    const preflight = new Core({ dataDir: h.dataDir, token: h.token });
    preflight.plugins.blocksAccount = () => true;
    try {
      expect(preflight.threads.handoff.resume()).toBe(1);
      admitted = preflight.scheduler.state().queued[0]!.turnId;
    } finally { await preflight.close(); }
  }
  const release = Promise.withResolvers<string>();
  let listSettled = false;
  const next = startNext(h, core => {
    const program = join(h.dataDir, 'handoff-probe.exe');
    writeFileSync(program, '', { mode: 0o755 });
    profileFor(core.providers.require('echo'))!.executable = [{ kind: 'file', value: program, major: 2 }];
    core.providers.attachVersions(() => release.promise, () => {});
    const settle = core.providers.settle.bind(core.providers);
    spyOn(core.providers, 'settle').mockImplementation(async () => { await settle(40); listSettled = true; });
  });
  try {
    await waitFor(() => listSettled);
    expect(next.core.journal.getSetting('restart-handoff')).toBeTruthy();
    if (admitted) expect(next.core.journal.getTurn(admitted)?.status).toBe('queued');
    else expect(next.core.journal.listTurns(threadId)).toHaveLength(1);
    if (action === 'stop') expect(next.core.threads.stopTurn(threadId)).toBe(true);
    if (action === 'replace') {
      // The profile can resolve again while the earlier probe is still in flight.
      profileFor(next.core.providers.require('echo'))!.executable = [];
      const ping = next.core.threads.startTurn(threadId, 'keep the cache warm', { kind: 'keepalive' });
      await waitFor(() => next.core.journal.getTurn(ping.id)?.status === 'done' && !next.core.threads.isBusy(threadId));
      expect(next.core.journal.getSetting('restart-handoff')).toBeTruthy();

      const client = await connect(next.server.url, h.token);
      try {
        const fresh = await client.call('turns.start', { threadId, prompt: 'Replace the previous request' });
        await waitFor(() => next.core.journal.getTurn(fresh.id)?.status === 'done');
        const pendingAfterFresh = next.core.journal.getSetting('restart-handoff');
        release.resolve('handoff-probe 2.0.0');
        await next.core.providers.settle();
        expect(next.core.journal.listTurns(threadId).map(turn => turn.id)).toEqual([source!.id, ping.id, fresh.id]);
        expect(pendingAfterFresh).toBeFalsy();
        expect(next.core.journal.getSetting('restart-handoff')).toBeFalsy();
      } finally { client.close(); }
      return;
    }
    release.resolve('handoff-probe 2.0.0');
    if (action === 'stop') {
      await waitFor(() => next.core.providers.summary('echo')?.available === true);
      expect(next.core.journal.listTurns(threadId)).toHaveLength(1);
      expect(next.core.journal.getSetting('restart-handoff')).toBeFalsy();
      return;
    }
    await waitFor(() => next.core.journal.listTurns(threadId)[1]?.status === 'done');
    const turns = next.core.journal.listTurns(threadId);
    expect(turns).toHaveLength(2);
    if (admitted) expect(turns[1]!.id).toBe(admitted);
    expect(next.core.journal.getSetting('restart-handoff')).toBeFalsy();
  } finally { release.resolve('handoff-probe 2.0.0'); await next.stop(); }
});

test('a stale handoff record cannot resume a thread with a newer turn in the journal', async () => {
  const { h, turns: [source] } = await stoppedHandoff();
  const threadId = source!.threadId;
  let core = new Core({ dataDir: h.dataDir, token: h.token });
  try {
    const stale = core.journal.getSetting('restart-handoff');
    expect(stale).toBeTruthy();
    const fresh = core.threads.startTurn(threadId, 'Answer this request instead');
    await waitFor(() => core.journal.getTurn(fresh.id)?.status === 'done');
    // Simulate an older core that committed the replacement without clearing the plan.
    core.journal.setSetting('restart-handoff', stale);
    await core.close();

    core = new Core({ dataDir: h.dataDir, token: h.token });
    expect(core.threads.handoff.resume()).toBe(0);
    expect(core.journal.listTurns(threadId).map(turn => turn.id)).toEqual([source!.id, fresh.id]);
    expect(core.journal.getSetting('restart-handoff')).toBeFalsy();
  } finally { await core.close(); await h.stop().catch(() => undefined); }
});

test('partial resume keeps failed admissions and reuses a durably accepted queued continuation after another restart', async () => {
  const { h, turns } = await stoppedHandoff(2);
  let first: Core | undefined;
  let next: Next | undefined;
  try {
    first = new Core({ dataDir: h.dataDir, token: h.token });
    first.plugins.blocksAccount = () => true;
    const enqueue = first.scheduler.enqueue.bind(first.scheduler);
    const interrupted = spyOn(first.scheduler, 'enqueue').mockImplementation((turn, accountId) => {
      if (turn.threadId === turns[0]!.threadId) throw new Error('synthetic crash after durable admission');
      enqueue(turn, accountId);
    });
    try {
      first.threads.handoff.resume();
      expect(first.journal.listTurns(turns[0]!.threadId)).toHaveLength(2);
      expect(first.journal.listTurns(turns[1]!.threadId)).toHaveLength(2);
      const progress = first.journal.getSetting('restart-handoff') as { at: number; turns: { turnId: string; admittedTurnId?: string }[] };
      expect(progress.turns).toHaveLength(2);
      expect(progress.turns.map(entry => entry.admittedTurnId)).toEqual(turns.map(turn => first!.journal.listTurns(turn.threadId)[1]!.id));
      // A process can die after admission commits but before the progress write.
      // Its durable request identity must recover that narrower window too.
      delete progress.turns[0]!.admittedTurnId;
      first.journal.setSetting('restart-handoff', progress);
      // A repeated resume cannot duplicate a queued continuation or its scheduler entry.
      first.threads.handoff.resume();
      expect(first.journal.listTurns(turns[0]!.threadId)).toHaveLength(2);
      expect(first.journal.listTurns(turns[1]!.threadId)).toHaveLength(2);
      expect(first.scheduler.state().queued).toHaveLength(1);
    } finally { interrupted.mockRestore(); }
    await first.close();
    first = undefined;
    next = startNext(h);
    for (const turn of turns) {
      await waitFor(() => next!.core.journal.listTurns(turn.threadId)[1]?.status === 'done');
      expect(next.core.journal.listTurns(turn.threadId)).toHaveLength(2);
    }
    expect(next.core.journal.getSetting('restart-handoff')).toBeFalsy();
    expect(next.core.threads.handoff.resume()).toBe(0);
  } finally { await first?.close(); await next?.stop(); await h.stop().catch(() => undefined); }
});

// Before, `turns.stop` matched a top-level continuation whose dispatch failed by its ID but neither marked nor settled it, and the next core ran it.
test('the owner stops a top-level restart continuation whose dispatch failed by its exact ID, and the next core does not run it', async () => {
  const { h, turns } = await stoppedHandoff();
  const threadId = turns[0]!.threadId;
  const first = new Core({ dataDir: h.dataDir, token: h.token });
  let server: RunningServer | undefined;
  let next: Next | undefined;
  const enqueue = first.scheduler.enqueue.bind(first.scheduler);
  const interrupted = spyOn(first.scheduler, 'enqueue').mockImplementation((turn, accountId) => {
    if (turn.threadId === threadId) throw new Error('synthetic crash after durable admission');
    enqueue(turn, accountId);
  });
  try {
    first.threads.handoff.resume();
    const admitted = first.journal.listTurns(threadId)[1]!.id;
    expect(first.scheduler.stopTarget(threadId)).toBeUndefined();
    const finished: string[] = [];
    first.bus.onAny((name, payload) => { if (name === 'turn.finished' && (payload as Turn).threadId === threadId) finished.push((payload as Turn).id); });
    server = startServer({ core: first, host: '127.0.0.1', port: 0 });
    const client = await connect(server.url, h.token);
    const stale = await client.call('turns.stop', { threadId, expectedTurnId: turns[0]!.id });
    const staleStatus = first.journal.getTurn(admitted)?.status;
    const stopped = await client.call('turns.stop', { threadId, expectedTurnId: admitted });
    const settled = { status: first.journal.getTurn(admitted)?.status, finished: [...finished] };
    interrupted.mockRestore();
    client.close();
    await first.threads.handoff.begin(0);
    await server.stop();
    server = undefined;
    await first.close();
    next = startNext(h);
    await Bun.sleep(300);
    expect({ stale, staleStatus, stopped, settled, turns: next.core.journal.listTurns(threadId).map(turn => turn.status), resumed: next.core.threads.handoff.resume() })
      .toEqual({ stale: { stopped: false }, staleStatus: 'queued', stopped: { stopped: true }, settled: { status: 'stopped', finished: [admitted] }, turns: ['stopped', 'stopped'], resumed: 0 });
  } finally { interrupted.mockRestore(); await server?.stop(); if (!first.journal.isClosed()) await first.close(); await next?.stop(); await h.stop().catch(() => undefined); }
});

// Before, no Stop and no restart took up the queued turn of a resume after an error whose dispatch failed: its receipt was not among those they read.
test.each(['a Stop', 'a restart'] as const)('%s takes the resume after an error whose dispatch failed, by its exact ID', async by => {
  AUTO_CONTINUE.startDelayMs = 0;
  AUTO_CONTINUE.delaysMs = [30, 30];
  const h = await startTestCore();
  let result: TurnResult = { status: 'error', sessionId: 'native', usage: null, error: 'API Error: 503 upstream connect error' };
  const asked: string[] = [];
  const restore = setDriver('echo', { protocol: 'echo', startTurn(ctx) {
    asked.push(ctx.turn.id);
    return { stop() {}, async steer() { return true; }, done: Promise.resolve(result) };
  } });
  const enqueue = h.core.scheduler.enqueue.bind(h.core.scheduler);
  const dispatch = spyOn(h.core.scheduler, 'enqueue').mockImplementation((turn, accountId) => {
    if (turn.execution?.operation === 'resume') throw new Error('synthetic failure after durable admission');
    enqueue(turn, accountId);
  });
  let next: Next | undefined;
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    const source = await client.call('turns.start', { threadId, prompt: 'index the docs' });
    const receipt = () => h.core.journal.turnRequest(threadId, `auto-continue_${source.id}`);
    await waitFor(() => receipt() !== null);
    const admitted = receipt()!.turn_id;
    expect({ status: h.core.journal.getTurn(admitted)?.status, scheduled: h.core.scheduler.stopTarget(threadId) }).toEqual({ status: 'queued', scheduled: undefined });
    dispatch.mockRestore();
    result = { status: 'done', sessionId: 'native', usage: null };
    const stopped = by === 'a Stop' && (await client.call('turns.stop', { threadId, expectedTurnId: admitted })).stopped;
    await h.core.threads.handoff.begin(0);
    const carried = h.core.threads.handoff.carries(admitted);
    client.close();
    await exit(h);
    next = startNext(h);
    await waitFor(() => next!.core.journal.getTurn(admitted)?.status !== 'queued', 3_000);
    await waitFor(() => next!.core.journal.runningTurn(threadId) === null, 3_000);
    expect({ stopped, carried, turns: next.core.journal.listTurns(threadId).map(turn => [turn.id, turn.status]), asked })
      .toEqual(by === 'a Stop'
        ? { stopped: true, carried: false, turns: [[source.id, 'error'], [admitted, 'stopped']], asked: [source.id] }
        : { stopped: false, carried: true, turns: [[source.id, 'error'], [admitted, 'done']], asked: [source.id, admitted] });
  } finally { dispatch.mockRestore(); restore(); if (next) await next.stop(); else await h.stop().catch(() => undefined); }
});

// Before, a Stop whose handoff clearing failed left the continuation it named unmarked in the queue, which then ran it.
test('a Stop naming a queued restart continuation holds when clearing the handoff fails', async () => {
  const { h, turns } = await stoppedHandoff();
  const threadId = turns[0]!.threadId;
  const first = new Core({ dataDir: h.dataDir, token: h.token });
  let server: RunningServer | undefined;
  const blocksAccount = first.plugins.blocksAccount;
  first.plugins.blocksAccount = () => true;
  const clear = first.journal.deleteSetting.bind(first.journal);
  try {
    expect(first.threads.handoff.resume()).toBe(1);
    const admitted = first.journal.listTurns(threadId)[1]!.id;
    expect(first.scheduler.stopTarget(threadId)).toBe(admitted);
    server = startServer({ core: first, host: '127.0.0.1', port: 0 });
    const client = await connect(server.url, h.token);
    const stale = await client.call('turns.stop', { threadId, expectedTurnId: turns[0]!.id });
    first.journal.deleteSetting = ((key: string) => {
      if (key === 'restart-handoff') throw new Error('injected handoff clearing failure');
      return clear(key);
    }) as typeof first.journal.deleteSetting;
    const failure = await client.call('turns.stop', { threadId, expectedTurnId: admitted }).then(() => 'stopped', () => 'failed');
    first.journal.deleteSetting = clear;
    const marker = first.journal.stopRequested(admitted);
    first.plugins.blocksAccount = blocksAccount;
    first.scheduler.onSettingsChanged();
    await waitFor(() => first.journal.getTurn(admitted)?.status !== 'queued', 3_000).catch(() => undefined);
    await Bun.sleep(100);
    expect({ stale, failure, marker, status: first.journal.getTurn(admitted)?.status, turns: first.journal.listTurns(threadId).length })
      .toEqual({ stale: { stopped: false }, failure: 'failed', marker: true, status: 'stopped', turns: 2 });
    client.close();
  } finally { first.journal.deleteSetting = clear; await server?.stop(); if (!first.journal.isClosed()) await first.close(); await h.stop().catch(() => undefined); }
});

// Before, a Stop of a conversation whose cut waited for its quota read recorded nothing when clearing the handoff failed: the next core admitted it.
test('a Stop of a conversation whose quota continuation waits for its room read holds through a failed clearing and a restart', async () => {
  const { h, turns } = await stoppedHandoff();
  const cut = turns[0]!;
  const threadId = cut.threadId;
  // A cut usage limit resume, on a selection other than the one it ran: its room is read before it goes.
  const opened = new Core({ dataDir: h.dataDir, token: h.token });
  opened.journal.putTurn({ ...cut, status: 'stopped', execution: { ...cut.execution!, operation: 'resume', quotaResume: true, accountId: 'acct_before_switch' } });
  await opened.close();
  const first = new Core({ dataDir: h.dataDir, token: h.token });
  const read = Promise.withResolvers<{ model?: string } | null>();
  const reads = spyOn(first.threads.limitResumes, 'roomOn').mockImplementation(() => read.promise);
  let server: RunningServer | undefined;
  let next: Next | undefined;
  const clear = first.journal.deleteSetting.bind(first.journal);
  try {
    expect(first.threads.handoff.resume()).toBe(0);
    expect(reads).toHaveBeenCalledTimes(1);
    server = startServer({ core: first, host: '127.0.0.1', port: 0 });
    const client = await connect(server.url, h.token);
    const stale = await client.call('turns.stop', { threadId, expectedTurnId: cut.id });
    first.journal.deleteSetting = ((key: string) => {
      if (key === 'restart-handoff') throw new Error('injected handoff clearing failure');
      return clear(key);
    }) as typeof first.journal.deleteSetting;
    const failure = await client.call('turns.stop', { threadId }).then(() => 'stopped', () => 'failed');
    first.journal.deleteSetting = clear;
    read.resolve({});
    await Bun.sleep(100);
    client.close();
    await server.stop();
    server = undefined;
    await first.close();
    next = startNext(h, core => { spyOn(core.threads.limitResumes, 'roomOn').mockResolvedValue({}); });
    await Bun.sleep(300);
    const decided = () => ({ marker: next!.core.journal.stopRequested(cut.id), receipt: next!.core.journal.turnRequest(threadId, `restart_${cut.id}`) !== null, turns: next!.core.journal.listTurns(threadId).length });
    expect({ stale, failure, ...decided() }).toEqual({ stale: { stopped: false }, failure: 'failed', marker: true, receipt: false, turns: 1 });
    // The decision is on the cut turn, which settled long ago: a later restart, with a record a failure might still leave, continues nothing either.
    // Closed without `stop()`, which removes the data directory.
    await next.server.stop();
    await next.core.close();
    const left = new Core({ dataDir: h.dataDir, token: h.token });
    left.journal.setSetting('restart-handoff', { at: Date.now(), turns: [{ turnId: cut.id, threadId, was: 'running' }] });
    await left.close();
    next = startNext(h, core => { spyOn(core.threads.limitResumes, 'roomOn').mockResolvedValue({}); });
    await Bun.sleep(300);
    expect(decided()).toEqual({ marker: true, receipt: false, turns: 1 });
  } finally { first.journal.deleteSetting = clear; read.resolve(null); await server?.stop(); if (!first.journal.isClosed()) await first.close(); await next?.stop(); await h.stop().catch(() => undefined); }
});

test('a failed continuation remains pending while an already started entry is consumed once', async () => {
  const { h, turns } = await stoppedHandoff(2);
  const first = new Core({ dataDir: h.dataDir, token: h.token });
  const start = first.threads.startTurn.bind(first.threads);
  const interrupted = spyOn(first.threads, 'startTurn').mockImplementation((...args) => {
    if (args[0] === turns[1]!.threadId) throw new Error('synthetic admission refusal');
    return start(...args);
  });
  try {
    expect(first.threads.handoff.resume()).toBe(1);
    await waitFor(() => first.journal.listTurns(turns[0]!.threadId)[1]?.status === 'done');
    expect((first.journal.getSetting('restart-handoff') as { turns: { turnId: string }[] }).turns).toEqual([expect.objectContaining({ turnId: turns[1]!.id })]);
    expect(first.journal.listTurns(turns[1]!.threadId)).toHaveLength(1);
    interrupted.mockRestore();
    expect(first.threads.handoff.resume()).toBe(1);
    await waitFor(() => first.journal.listTurns(turns[1]!.threadId)[1]?.status === 'done');
    expect(first.threads.handoff.resume()).toBe(0);
    expect(first.journal.listTurns(turns[0]!.threadId)).toHaveLength(2);
    expect(first.journal.listTurns(turns[1]!.threadId)).toHaveLength(2);
    expect(first.journal.getSetting('restart-handoff')).toBeFalsy();
  } finally { interrupted.mockRestore(); await first.close(); await h.stop().catch(() => undefined); }
});

test('the owner can stop a recovered queued continuation without a later automatic resume', async () => {
  const { h, turns } = await stoppedHandoff();
  const first = new Core({ dataDir: h.dataDir, token: h.token });
  let next: Next | undefined;
  try {
    first.plugins.blocksAccount = () => true;
    expect(first.threads.handoff.resume()).toBe(1);
    expect(first.scheduler.state().queued).toHaveLength(1);
    expect(first.threads.stopTurn(turns[0]!.threadId)).toBe(true);
    expect(first.journal.getSetting('restart-handoff')).toBeFalsy();
    await first.close();
    next = startNext(h);
    await Bun.sleep(20);
    expect(next.core.journal.listTurns(turns[0]!.threadId)).toHaveLength(2);
    expect(next.core.journal.listTurns(turns[0]!.threadId)[1]!.status).toBe('stopped');
    expect(next.core.threads.handoff.resume()).toBe(0);
  } finally { if (!first.journal.isClosed()) await first.close(); await next?.stop(); await h.stop().catch(() => undefined); }
});

test('Stop during an earlier continuation admission prevents a later inherited entry from starting', async () => {
  const { h, turns } = await stoppedHandoff(2);
  const first = new Core({ dataDir: h.dataDir, token: h.token });
  const off = first.bus.onAny((name, payload) => {
    if (name === 'turn.started' && (payload as Turn).threadId === turns[0]!.threadId) first.threads.stopTurn(turns[1]!.threadId);
  });
  try {
    expect(first.threads.handoff.resume()).toBe(1);
    await waitFor(() => first.journal.listTurns(turns[0]!.threadId)[1]?.status === 'done');
    expect(first.journal.listTurns(turns[1]!.threadId)).toHaveLength(1);
    expect(first.journal.getSetting('restart-handoff')).toBeFalsy();
  } finally { off(); await first.close(); await h.stop().catch(() => undefined); }
});

test('another graceful handoff retains an earlier failed admission alongside the queued continuation', async () => {
  const { h, turns } = await stoppedHandoff(2);
  const first = new Core({ dataDir: h.dataDir, token: h.token });
  let next: Next | undefined;
  first.plugins.blocksAccount = () => true;
  const start = first.threads.startTurn.bind(first.threads);
  const interrupted = spyOn(first.threads, 'startTurn').mockImplementation((...args) => {
    if (args[0] === turns[1]!.threadId) throw new Error('synthetic admission refusal');
    return start(...args);
  });
  try {
    expect(first.threads.handoff.resume()).toBe(1);
    interrupted.mockRestore();
    await first.threads.handoff.begin();
    expect((first.journal.getSetting('restart-handoff') as { turns: unknown[] }).turns).toHaveLength(2);
    await first.close();
    next = startNext(h);
    for (const turn of turns) {
      await waitFor(() => next!.core.journal.listTurns(turn.threadId)[1]?.status === 'done');
      expect(next.core.journal.listTurns(turn.threadId)).toHaveLength(2);
    }
    expect(next.core.journal.getSetting('restart-handoff')).toBeFalsy();
  } finally { interrupted.mockRestore(); if (!first.journal.isClosed()) await first.close(); await next?.stop(); await h.stop().catch(() => undefined); }
});

test('a restart lets the running tool call finish, stops the turn and resumes the thread on the next core', async () => {
  let stops = 0;
  const h = await startTestCore({ onShutdown: () => { stops += 1; } });
  let next: Next | undefined;
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    await client.call('threads.subscribe', { threadId });
    const running = client.next('message.part', event => event.threadId === threadId && event.part.type === 'tool' && event.part.status === 'running');
    const turn = await client.call('turns.start', { threadId, prompt: 'build it [tool:300] [sleep:60000] never written' });
    await running;

    const asked = Date.now();
    expect((await ask(h)).status).toBe(202);
    expect((await ask(h)).status).toBe(202);
    expect(h.core.stopping).toBe(true);
    expect(await thrown(client.call('turns.start', { threadId, prompt: 'too late' }))).toThrow('stopping');
    await waitFor(() => stops === 1);
    // The tool call ended by itself; the sleep after it never got its minute.
    expect(Date.now() - asked).toBeLessThan(5_000);
    const stopped = h.core.journal.getTurn(turn.id)!;
    expect(stopped.status).toBe('stopped');
    const tool = messagesOf(h.core, stopped).flatMap(message => message.parts).find(part => part.type === 'tool');
    expect(tool?.type === 'tool' && tool.status).toBe('done');
    client.close();
    await exit(h);

    next = startNext(h);
    const core = next.core;
    await waitFor(() => core.journal.listTurns(threadId)[1]?.status === 'done');
    const resumed = core.journal.listTurns(threadId)[1]!;
    expect(resumed.execution?.operation).toBe('resume');
    const opening = messagesOf(core, resumed).find(message => message.role === 'system');
    expect(opening?.parts[0]).toMatchObject({ type: 'text', displayText: 'Resumed after a restart' });
    expect(textOf(opening)).toContain('<interrupted-user-messages>\nbuild it [tool:300] [sleep:60000] never written');
    expect(messagesOf(core, resumed).flatMap(message => message.parts).some(part => part.type === 'tool')).toBe(false);
    expect(core.journal.getSetting('restart-handoff')).toBeFalsy();
    // Once: a later start has nothing to resume.
    expect(core.threads.handoff.resume()).toBe(0);
  } finally { await (next ?? h).stop(); if (next) await h.stop().catch(() => undefined); }
});

test('a restart resumes a turn whoever opened it, without passing their words off as the user\'s; a cache ping stays behind', async () => {
  let stops = 0;
  const h = await startTestCore({ onShutdown: () => { stops += 1; } });
  // At work until it is stopped, whatever a letter's wording means to the echo agent.
  const restore = setDriver('echo', { protocol: 'echo', startTurn() {
    const { promise, resolve } = Promise.withResolvers<TurnResult>();
    return { done: promise, stop: () => resolve({ status: 'stopped', sessionId: 'native', usage: null }) };
  } });
  let next: Next | undefined;
  try {
    const client = await h.connect();
    const thread = async () => (await echoThread(h, client)).threadId;
    const cut = new Map([['coordination', await letterTurn(h, await thread(), await thread(), 'news from elsewhere')]]);
    for (const kind of ['delegation', 'routine', 'event', 'pull-request', 'keepalive'] as const) cut.set(kind, h.core.threads.startTurn(await thread(), 'news from elsewhere', { kind }));
    await waitFor(() => [...cut.values()].every(turn => h.core.journal.getTurn(turn.id)?.status === 'running'));
    expect((await ask(h)).status).toBe(202);
    await waitFor(() => stops === 1);
    client.close();
    await exit(h);
    restore();

    next = startNext(h);
    const core = next.core;
    await waitFor(() => !core.journal.getSetting('restart-handoff') && core.scheduler.state().running.length + core.scheduler.state().queued.length === 0);
    const after = Object.fromEntries([...cut].map(([kind, turn]) => [kind, core.journal.listTurns(turn.threadId).slice(1).map(resumed => ({
      operation: resumed.execution?.operation,
      status: resumed.status,
      asked: textOf(messagesOf(core, resumed).find(message => message.role === 'system')),
      // Cut again, the note is not taken for a request either.
      again: core.threads.handoff.continuation({ ...resumed, status: 'stopped' }).prompt,
    }))]));
    const note = RESUME_TEXT.handoff.prompt;
    const resumed = [{ operation: 'resume' as const, status: 'done' as const, asked: note, again: note }];
    expect(after).toEqual({ coordination: resumed, delegation: resumed, routine: resumed, event: resumed, 'pull-request': resumed, keepalive: [] });
  } finally { restore(); await (next ?? h).stop(); if (next) await h.stop().catch(() => undefined); }
});

test.each(['this core', 'an older core'])('a compaction cut by a restart of %s leaves its agent able to write once a routine wakes it, and a Stop still holds', async restarted => {
  const older = restarted === 'an older core';
  let stops = 0;
  const h = await startTestCore({ onShutdown: () => { stops += 1; } });
  const restore = setDriver('echo', { protocol: 'echo', startTurn() {
    const { promise, resolve } = Promise.withResolvers<TurnResult>();
    return { done: promise, stop: () => resolve({ status: 'stopped', sessionId: 'native', usage: null }) };
  } });
  let next: Next | undefined;
  try {
    const client = await h.connect();
    const thread = async () => (await echoThread(h, client)).threadId;
    const [compacting, resting, stopped, other] = [await thread(), await thread(), await thread(), await thread()] as const;
    const turns = [compacting, resting, stopped].map(threadId => h.core.threads.startTurn(threadId, '[compact]', { kind: 'compact', automatic: true }));
    await waitFor(() => turns.every(turn => h.core.journal.getTurn(turn.id)?.status === 'running'));
    h.core.threads.stopTurn(stopped);
    await waitFor(() => h.core.journal.getTurn(turns[2]!.id)?.status === 'stopped');
    expect((await ask(h)).status).toBe(202);
    await waitFor(() => stops === 1);
    expect(h.core.journal.getTurn(turns[0]!.id)?.status).toBe('stopped');
    expect(h.core.coordination.get(compacting).config.paused).toBe(false);
    // From this core, a Stop pressed on the conversation once the restart had cut it. An older core wrote the same for its own cut.
    h.core.coordination.pause(resting);
    const { stopsAreUsers, ...unmarked } = h.core.journal.getSetting('restart-handoff') as { at: number; stopsAreUsers?: true };
    expect(stopsAreUsers).toBe(true);
    // Hours can pass before the next core starts.
    if (older) h.core.journal.setSetting('restart-handoff', { ...unmarked, at: unmarked.at - 2 * HANDOFF.maxAgeMs });
    if (older) h.core.journal.db.query('UPDATE turns SET finished_at = finished_at - ?').run(2 * HANDOFF.maxAgeMs);
    client.close();
    await exit(h);
    restore();

    next = startNext(h);
    const { core } = next;
    const send = (threadId: string) => core.coordination.send({ threadId, to: core.coordination.get(other).self, text: 'Is a replay running?', requestId: crypto.randomUUID() });
    for (const threadId of [compacting, resting, stopped]) {
      const routine = core.threads.startTurn(threadId, 'Check the replay', { kind: 'routine' });
      await waitFor(() => core.journal.getTurn(routine.id)?.status === 'done');
    }
    for (const threadId of older ? [compacting, resting] : [compacting]) expect((await send(threadId)).error).toBeNull();
    for (const threadId of older ? [stopped] : [stopped, resting]) expect(await thrown(send(threadId))).toThrow('coordination paused: this conversation was stopped');
  } finally { restore(); await (next ?? h).stop(); if (next) await h.stop().catch(() => undefined); }
});

test('cut again, a resume quotes a wake its agent scheduled, and never a note of Boite\'s', async () => {
  const h = await startTestCore();
  try {
    const client = await h.connect();
    holdAccountTurns(h);
    const again = async (display?: string) => {
      const { threadId } = await echoThread(h, client);
      const turn = h.core.threads.startTurn(threadId, { prompt: 'Look at the build again.', display }, { kind: 'resume', reason: 'carry-on' });
      return h.core.threads.handoff.continuation(turn).prompt;
    };
    const { wake, ...notes } = RESUME_TEXT;
    const labels = Object.values(notes).flatMap(note => 'label' in note ? [note.label] : []);
    expect(labels.length).toBeGreaterThan(5);
    for (const label of [undefined, 'Resumed interrupted work', ...labels]) expect([label, await again(label)]).toEqual([label, RESUME_TEXT.handoff.prompt]);
    expect(await again(wake.label)).toEndWith('<interrupted-user-messages>\nLook at the build again.\n</interrupted-user-messages>');
  } finally { await h.stop(); }
});

test('a tool call still running after the grace is stopped, and its thread resumes', async () => {
  HANDOFF.graceMs = 150;
  let stops = 0;
  const h = await startTestCore({ onShutdown: () => { stops += 1; } });
  let next: Next | undefined;
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    await client.call('threads.subscribe', { threadId });
    const running = client.next('message.part', event => event.threadId === threadId && event.part.type === 'tool');
    const turn = await client.call('turns.start', { threadId, prompt: '[tool:60000] long command' });
    await running;
    const asked = Date.now();
    expect((await ask(h)).status).toBe(202);
    await waitFor(() => stops === 1);
    expect(Date.now() - asked).toBeGreaterThanOrEqual(140);
    expect(h.core.journal.getTurn(turn.id)?.status).toBe('stopped');
    client.close();
    await exit(h);

    next = startNext(h);
    const core = next.core;
    await waitFor(() => core.journal.listTurns(threadId).length === 2);
    expect(core.journal.listTurns(threadId)[1]!.execution?.operation).toBe('resume');
  } finally { await (next ?? h).stop(); if (next) await h.stop().catch(() => undefined); }
});

test('a tool call already running longer than the grace when the restart starts is not waited for', async () => {
  // An update waited its whole 30 seconds on a nine minute script (2026-10-23).
  HANDOFF.graceMs = 10_000;
  HANDOFF.longToolMs = 200;
  let stops = 0;
  const h = await startTestCore({ onShutdown: () => { stops += 1; } });
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    await client.call('threads.subscribe', { threadId });
    const running = client.next('message.part', event => event.threadId === threadId && event.part.type === 'tool' && event.part.status === 'running');
    const turn = await client.call('turns.start', { threadId, prompt: '[tool:60000] long command' });
    await running;
    await Bun.sleep(300);
    const asked = Date.now();
    expect((await ask(h)).status).toBe(202);
    await waitFor(() => stops === 1);
    expect(Date.now() - asked).toBeLessThan(5_000);
    expect(h.core.journal.getTurn(turn.id)?.status).toBe('stopped');
    expect(h.core.journal.getSetting('restart-handoff')).toMatchObject({ turns: [{ turnId: turn.id, was: 'running' }] });
    client.close();
  } finally { await h.stop(); }
});

// About five seconds by design: an aged call, then the whole grace.
test('a turn that also runs a fresh tool call still waits for it, even beside an old one', async () => {
  // The old call is aged well past the threshold, the fresh one far below it however slow the runner.
  HANDOFF.graceMs = 3_000;
  HANDOFF.longToolMs = 1_500;
  let stops = 0;
  const h = await startTestCore({ onShutdown: () => { stops += 1; } });
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    await client.call('threads.subscribe', { threadId });
    const running = client.next('message.part', event => event.threadId === threadId && event.part.type === 'tool' && event.part.status === 'running');
    const turn = await client.call('turns.start', { threadId, prompt: '[tool:60000] long command' });
    const old = await running;
    await Bun.sleep(1_700);
    // A second call of the same turn, started just now: the one a polling loop runs beside.
    h.core.bus.emit('message.part', { threadId, messageId: old.messageId, partIndex: old.partIndex + 1,
      part: { type: 'tool', toolId: 'fresh', name: 'Bash', input: {}, output: null, status: 'running', startedAt: Date.now() } });
    const asked = Date.now();
    expect((await ask(h)).status).toBe(202);
    await waitFor(() => stops === 1);
    expect(Date.now() - asked).toBeGreaterThanOrEqual(2_900);
    expect(h.core.journal.getTurn(turn.id)?.status).toBe('stopped');
    client.close();
  } finally { await h.stop(); }
}, 15_000);

test('an agent that dies in its tool call during the grace is stopped without an error, and its thread resumes', async () => {
  // 2026-10-29: the service stop reached every agent scope at once; claude exited 143 mid-call and two workflow steps failed.
  HANDOFF.graceMs = 10_000;
  let stops = 0;
  const h = await startTestCore({ onShutdown: () => { stops += 1; } });
  let next: Next | undefined;
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    await client.call('threads.subscribe', { threadId });
    const opened = client.next('message.part', event => event.threadId === threadId);
    const turn = await client.call('turns.start', { threadId, prompt: 'build it [sleep:300] [notice] going on [sleep:100] [error]' });
    const first = await opened;
    // The call the agent is in when its process is killed.
    h.core.bus.emit('message.part', { threadId, messageId: first.messageId, partIndex: first.partIndex + 20,
      part: { type: 'tool', toolId: 'cut', name: 'Bash', input: {}, output: null, status: 'running', startedAt: Date.now() } });
    expect((await ask(h)).status).toBe(202);
    await waitFor(() => stops === 1);
    const left = h.core.journal.getTurn(turn.id)!;
    expect(left.status).toBe('stopped');
    expect(left.error).toBeNull();
    const messages = messagesOf(h.core, left);
    expect(messages.every(message => message.state !== 'error')).toBe(true);
    // A notice the agent went on after still shows; only the death that cut the call is dropped.
    expect(messages.flatMap(message => message.parts).filter(part => part.type === 'error').map(part => part.type === 'error' && part.message)).toEqual(['echo notice requested']);
    client.close();
    await exit(h);

    next = startNext(h);
    const core = next.core;
    await waitFor(() => core.journal.listTurns(threadId).length === 2);
    expect(core.journal.listTurns(threadId)[1]!.execution?.operation).toBe('resume');
  } finally { await (next ?? h).stop(); if (next) await h.stop().catch(() => undefined); }
});

test('a queued turn runs once on the next core, and a turn the user stopped, by its thread or its team, does not resume', async () => {
  let stops = 0;
  const h = await startTestCore({ onShutdown: () => { stops += 1; } });
  let next: Next | undefined;
  try {
    const client = await h.connect();
    const busy = await echoThread(h, client, 'stopped by the user');
    const waiting = await echoThread(h, client, 'queued');
    await client.call('threads.subscribe', { threadId: busy.threadId });
    const running = client.next('message.part', event => event.threadId === busy.threadId && event.part.type === 'tool');
    await client.call('turns.start', { threadId: busy.threadId, prompt: '[tool:60000] mine to stop' });
    await running;
    const lead = async (title: string, prompt: string, at: Message['parts'][number]['type']) => {
      const { threadId } = await echoThread(h, client, title);
      await client.call('delegation.configure', { threadId, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true } });
      await client.call('delegation.spawn', { threadId, task: '[tool:60000] a part of the work', requestId: 'worker' });
      await client.call('threads.subscribe', { threadId });
      const woken = client.next('message.part', event => event.threadId === threadId && event.part.type === at);
      h.core.threads.startTurn(threadId, prompt, { kind: 'delegation' });
      await woken;
      return { threadId };
    };
    const held = await lead('its team stopped by the user', '[tool:60000] a result of the team', 'tool');
    const cut = await lead('its team stopped once the restart had cut its turn', 'a result of the team [sleep:60000]', 'text');
    holdAccountTurns(h, waiting.accountId);
    const queued = await client.call('turns.start', { threadId: waiting.threadId, prompt: 'runs after the restart' });

    expect((await ask(h)).status).toBe(202);
    await client.call('turns.stop', { threadId: busy.threadId });
    await waitFor(() => h.core.journal.lastTurn(cut.threadId)?.status === 'stopped');
    for (const { threadId } of [held, cut]) await client.call('delegation.stop', { threadId });
    await waitFor(() => stops === 1);
    client.close();
    await exit(h);

    next = startNext(h);
    const core = next.core;
    expect(core.journal.getThread(waiting.threadId)?.status).toBe('queued');
    await waitFor(() => core.journal.getTurn(queued.id)?.status === 'done');
    expect(core.journal.listTurns(waiting.threadId)).toHaveLength(1);
    expect(textOf(messagesOf(core, core.journal.getTurn(queued.id)!).find(message => message.role === 'assistant'))).toContain('runs after the restart');
    // Stopped by the user during the grace: his to send again.
    expect([busy, held, cut].map(({ threadId }) => core.journal.listTurns(threadId).map(turn => turn.status))).toEqual([['stopped'], ['stopped'], ['stopped']]);
  } finally { await (next ?? h).stop(); if (next) await h.stop().catch(() => undefined); }
});

/** An agent at work until it is stopped or `end` settles its turn, whatever its prompt means to the echo agent. */
function heldAgent() {
  let settle: ((result: TurnResult) => void) | undefined;
  const restore = setDriver('echo', { protocol: 'echo', startTurn() {
    const { promise, resolve } = Promise.withResolvers<TurnResult>();
    settle = resolve;
    return { done: promise, stop: () => resolve({ status: 'stopped', sessionId: 'native', usage: null }) };
  } });
  return { restore, end: (result: Partial<TurnResult>) => settle!({ status: 'error', sessionId: 'native', usage: null, ...result }) };
}

/** A conversation at work on the end of its one subagent, nothing else of the team left. */
async function readingMail(h: TestCore) {
  const client = await h.connect();
  const { threadId } = await echoThread(h, client, 'leads a team');
  await client.call('delegation.configure', { threadId, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true } });
  const child = (await client.call('delegation.spawn', { threadId, task: 'a part of the work', requestId: 'worker' })).thread.id;
  await waitFor(() => h.core.journal.lastTurn(child)?.status === 'running');
  await client.call('delegation.stop', { threadId, agentId: child });
  await waitFor(() => h.core.journal.lastTurn(threadId)?.status === 'running');
  return { client, threadId };
}

test.each(['restart', 'restart, restart', 'crash', 'crash, limit', 'crash, limit, restart'])('stopping a team ends the turn that goes on with its mail after a %s, and pauses the team', async cuts => {
  AUTO_CONTINUE.startDelayMs = LIMIT_RESUME.marginMs = LIMIT_RESUME.startDelayMs = 0;
  const h = await startTestCore({ settings: { autoResumeLimitedThreads: true } });
  const agent = heldAgent();
  let next: Next | undefined;
  try {
    const { client, threadId } = await readingMail(h);
    client.close();
    const ended: string[] = [];
    for (const cut of cuts.split(', ')) {
      const { core, server } = next ?? h;
      if (cut === 'limit') agent.end({ refusal: { kind: 'usage-limit', resetsAt: Date.now() + 200 } });
      else {
        if (cut === 'restart') { await core.threads.handoff.begin(0); await core.drain(); }
        // Dead at once: nothing more is written.
        else core.journal.close();
        await server.stop();
        await core.close();
        next = startNext(h);
      }
      ended.push(cut === 'restart' ? 'stopped' : 'error');
      const { journal } = (next ?? h).core;
      await waitFor(() => journal.listTurns(threadId)[ended.length]?.status === 'running');
    }
    const { core, server } = next!;
    const continued = core.journal.lastTurn(threadId)!;
    const owner = await connect(server.url, h.token);
    await owner.call('delegation.stop', { threadId });
    await waitFor(() => core.journal.getTurn(continued.id)?.status !== 'running');
    owner.close();
    expect(core.journal.listTurns(threadId).map(turn => `${turn.execution?.operation} ${turn.status}`))
      .toEqual([...ended, 'stopped'].map((status, index) => `${index === 0 ? 'delegation' : 'resume'} ${status}`));
    expect({ paused: core.delegation.config(threadId).paused, final: core.journal.stopRequested(continued.id) }).toEqual({ paused: true, final: true });
  } finally { agent.restore(); await (next ?? h).stop(); if (next) await h.stop().catch(() => undefined); }
});

test('stopping a team cancels the resume planned for the turn its mail opened, and pauses the team', async () => {
  const h = await startTestCore();
  const agent = heldAgent();
  try {
    const { client, threadId } = await readingMail(h);
    agent.end({ error: 'API Error: 529 overloaded' });
    await waitFor(() => h.core.threads.resumes.planned(threadId));
    await client.call('delegation.stop', { threadId });
    expect({ planned: h.core.threads.resumes.planned(threadId), paused: h.core.delegation.config(threadId).paused }).toEqual({ planned: false, paused: true });
  } finally { agent.restore(); await h.stop(); }
});

test('a core killed during the grace still hands its turn over, closed without an error', async () => {
  const h = await startTestCore({ onShutdown: () => undefined });
  let next: Next | undefined;
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client);
    await client.call('threads.subscribe', { threadId });
    const running = client.next('message.part', event => event.threadId === threadId && event.part.type === 'tool');
    const turn = await client.call('turns.start', { threadId, prompt: '[tool:60000] killed with the core' });
    await running;
    expect((await ask(h)).status).toBe(202);
    // SIGKILL: nothing more is written.
    h.core.journal.close();
    client.close();
    await h.server.stop();
    await h.core.close();

    next = startNext(h);
    const core = next.core;
    const left = core.journal.getTurn(turn.id)!;
    expect(left.status).toBe('stopped');
    expect(left.error).toBeNull();
    expect(messagesOf(core, left).every(message => message.state !== 'streaming' && !message.parts.some(part => part.type === 'error'))).toBe(true);
    // Nothing answers the cut call any more: it closes like one a live stop cut.
    expect(messagesOf(core, left).flatMap(message => message.parts).flatMap(part => part.type === 'tool' ? [part.status] : [])).toEqual(['error']);
    await waitFor(() => core.journal.listTurns(threadId).length === 2);
    expect(core.journal.listTurns(threadId)[1]!.execution?.operation).toBe('resume');
  } finally { await (next ?? h).stop(); if (next) await h.stop().catch(() => undefined); }
});

test('a handoff older than an hour resumes nothing', async () => {
  let stops = 0;
  const h = await startTestCore({ onShutdown: () => { stops += 1; } });
  let next: Next | undefined;
  try {
    const client = await h.connect();
    const busy = await echoThread(h, client, 'cut');
    const waiting = await echoThread(h, client, 'queued');
    await client.call('threads.subscribe', { threadId: busy.threadId });
    const running = client.next('message.part', event => event.threadId === busy.threadId && event.part.type === 'tool');
    await client.call('turns.start', { threadId: busy.threadId, prompt: '[tool:20] [sleep:60000]' });
    await running;
    holdAccountTurns(h, waiting.accountId);
    const queued = await client.call('turns.start', { threadId: waiting.threadId, prompt: 'held' });
    expect((await ask(h)).status).toBe(202);
    await waitFor(() => stops === 1);
    client.close();
    await exit(h);

    HANDOFF.maxAgeMs = -1;
    next = startNext(h);
    const core = next.core;
    expect(core.journal.getTurn(queued.id)).toMatchObject({ status: 'queued', queueHold: { reason: 'core-restarted' } });
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(core.journal.listTurns(busy.threadId)).toHaveLength(1);
  } finally { await (next ?? h).stop(); if (next) await h.stop().catch(() => undefined); }
});

test('a restart that cuts a loop turn pauses the loop and leaves the turn for its resume', async () => {
  let stops = 0;
  const h = await startTestCore({ onShutdown: () => { stops += 1; } });
  let next: Next | undefined;
  try {
    const client = await h.connect();
    const { threadId } = await echoThread(h, client, 'loop');
    await client.call('threads.subscribe', { threadId });
    const running = client.next('message.part', event => event.threadId === threadId && event.part.type === 'tool');
    await client.call('threads.activity.set', { threadId, loop: { prompt: 'tick [tool:20] [sleep:60000]', intervalMs: 1000, maxIterations: 40 } });
    await running;
    expect((await ask(h)).status).toBe(202);
    await waitFor(() => stops === 1);
    client.close();
    await exit(h);

    next = startNext(h);
    const core = next.core;
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(core.activity.get(threadId).loop).toMatchObject({ status: 'paused', iterations: 1, error: 'Core restarted. Resume to continue.' });
    // No resume turn ends unread under a paused loop: the row does not read as done.
    expect(core.journal.listTurns(threadId).map(turn => turn.status)).toEqual(['stopped']);
    expect(core.journal.getThread(threadId)?.unread).toBe(false);
    expect(core.journal.getSetting('restart-handoff')).toBeFalsy();
  } finally { await (next ?? h).stop(); if (next) await h.stop().catch(() => undefined); }
});

test('with nothing running the stop is immediate, and a wrong pid is refused', async () => {
  let stops = 0;
  const h = await startTestCore({ onShutdown: () => { stops += 1; } });
  try {
    const wrong = await fetch(`${h.url}/shutdown-for-update?pid=1`, { method: 'POST', headers: { authorization: `Bearer ${h.token}` } });
    expect(wrong.status).toBe(412);
    const accepted = await ask(h);
    expect(accepted.status).toBe(202);
    expect(await accepted.json()).toEqual({ ok: true, pid: process.pid });
    await waitFor(() => stops === 1);
  } finally { await h.stop(); }
});

test('core.restart is that same restart for the owner, and a paired phone is refused it', async () => {
  let stops = 0;
  const h = await startTestCore({ onShutdown: () => { stops += 1; } });
  try {
    const owner = await h.connect();
    const { grant } = await owner.call('pairing.grant', {});
    const phone = await connect(h.url, '', { grant });
    expect(await thrown(phone.call('core.restart', {}))).toThrow('core.restart is for the owner only');
    expect(stops).toBe(0);
    expect(await owner.call('core.restart', {})).toEqual({ ok: true });
    expect(h.core.stopping).toBe(true);
    await waitFor(() => stops === 1);
  } finally { await h.stop().catch(() => undefined); }
});
