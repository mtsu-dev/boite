import { afterEach, expect, spyOn, test } from 'bun:test';
import { mkdirSync } from 'node:fs';
import { basename, join } from 'node:path';
import type { DelegatedAgent, Turn } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import { LIMIT_RESUME, LimitResumes } from '../src/threads/limit-resume.ts';
import { holdAccountTurns, startTestCore, waitFor, echoThread, type TestCore } from './harness.ts';

/* The last guard before a subagent's admitted usage-limit resume reaches its agent: a parent here, the child on another machine of the group. */

const cores: TestCore[] = [];
const restores: (() => void)[] = [];
afterEach(async () => { for (const h of cores.splice(0)) await h.stop(); for (const restore of restores.splice(0)) restore(); });

/** An echo driver that records every prompt; a prompt with HOLD-ON waits until released, and with `holdSecond` a quota resume as the second prompt too. */
function answering(holdSecond = false) {
  const prompts = new Map<string, string[]>();
  // A result given as a function is read once the answer is written, when the agent reports it.
  const held = new Map<string, (result?: TurnResult | (() => TurnResult)) => void>();
  restores.push(setDriver('echo', { protocol: 'echo', startTurn(ctx: TurnContext) {
    prompts.set(ctx.thread.id, [...(prompts.get(ctx.thread.id) ?? []), ctx.prompt]);
    const answer = () => {
      const id = ctx.emit.startMessage('assistant');
      ctx.emit.part(id, 0, { type: 'text', text: `Done in ${basename(ctx.thread.cwd)}` });
      ctx.emit.complete(id, 'complete');
    };
    const done: TurnResult = { status: 'done', sessionId: `session:${ctx.thread.id}`, usage: null };
    const count = prompts.get(ctx.thread.id)!.length;
    if (!(ctx.prompt.includes('HOLD-ON') && count === 1) && !(holdSecond && ctx.turn.execution?.quotaResume && count === 2)) { answer(); return { done: Promise.resolve(done), stop() {} }; }
    const finished = Promise.withResolvers<TurnResult>();
    held.set(ctx.thread.id, result => { held.delete(ctx.thread.id); answer(); finished.resolve(typeof result === 'function' ? result() : result ?? done); });
    return { done: finished.promise, stop() { held.delete(ctx.thread.id); finished.resolve({ status: 'stopped', sessionId: null, usage: null }); } };
  } }));
  return { prompts, held };
}

async function restartCore(pc: TestCore): Promise<TestCore> {
  await pc.server.stop();
  await pc.core.close();
  const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
  cores.unshift(next);
  return next;
}

/**
 * A child on `pc` of a parent on `desk` failed on a usage limit; its owner
 * switches it to a new account, which holds its turns until `release`. Room
 * reads answer `room()`. Resolves once the resume is admitted.
 */
async function admittedResume(room: () => Promise<{} | null> = async () => ({}), hold = true, beforeSwitch?: (pc: TestCore) => void, providerId = 'echo') {
  const { held, prompts } = answering();
  const desk = await startTestCore();
  const pc = await startTestCore({ onShutdown: () => undefined });
  cores.push(desk, pc);
  const owner = await desk.connect();
  const pcOwner = await pc.connect();
  await desk.core.group.create('Home');
  await pc.core.group.join((await desk.core.group.invite()).invite);
  const pcId = pc.core.coordination.card().coreId, deskId = desk.core.coordination.card().coreId;
  await waitFor(() => desk.core.group.peers().some(peer => peer.coreId === pcId) && pc.core.group.peers().some(peer => peer.coreId === deskId));
  const { threadId } = await echoThread(desk, owner, 'Family helper');
  const notesPath = join(pc.dataDir, 'notes');
  mkdirSync(notesPath, { recursive: true });
  await pcOwner.call('projects.add', { path: notesPath, name: 'Notes' });
  await pc.core.settings.set({ groupThreads: true });
  let out = '', err = '';
  await runCli(['delegate', 'spawn', 'Review the index HOLD-ON', '--machine', pcId.slice(0, 8), '--project', 'notes', '--json'], { out: s => { out += s; }, err: s => { err += s; },
    env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: desk.url, BOITE_AGENT_TOKEN: desk.core.agents.tokenFor(threadId) }, cwd: desk.dataDir });
  expect(err).toBe('');
  const id = (JSON.parse(out) as DelegatedAgent).thread.id;
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
  await waitFor(() => pc.core.threads.resumes.planned(id));
  const account = pc.core.accounts.add({ providerId, label: 'Switched' });
  const release = hold ? holdAccountTurns(pc, account.id) : () => {};
  let checks = 0, asks = 0;
  const reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => { checks++; return room(); });
  restores.push(() => reads.mockRestore(), release);
  const send = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = (async (peer, op, payload) => {
    if (op === 'delegation.resume') asks++;
    return send(peer, op, payload);
  }) as typeof pc.core.coordination.request;
  beforeSwitch?.(pc);
  const requestId = `limit-resume_${failed.id}`;
  const receipt = (on: TestCore = pc) => on.core.journal.turnRequest(id, requestId)?.turn_id ?? null;
  await pcOwner.call('threads.update', { threadId: id, accountId: account.id, ...(providerId === 'echo' ? {} : { providerId, model: 'muse-spark-1.3' }) });
  await waitFor(() => receipt() !== null);
  const admitted = receipt()!;
  /** Results the parent received from the child, and the turn its last one names. */
  const received = () => desk.core.delegation.get(threadId).messages.filter(mail => mail.from.threadId === id && mail.origin === 'result').length;
  const results = async () => ({ count: received(), turn: (await owner.call('delegation.get', { threadId })).agents.find(agent => agent.thread.id === id)?.resultRef?.turnId });
  /** Prompts the child's agent received after the failed one. */
  const dispatched = () => (prompts.get(id) ?? []).length - 1;
  return { desk, pc, owner, pcOwner, threadId, id, failed, account, release, admitted, receipt, received, results, dispatched, counts: () => ({ checks, asks }) };
}

const settled = (h: TestCore, turnId: string) => ['done', 'error', 'stopped'].includes(h.core.journal.getTurn(turnId)?.status ?? '');

// Before, an admitted resume held in the queue ran on its unchanged proof after this machine or its parent's team stopped accepting it.
test.each(['group threads off', 'automatic resume off', 'the parent team paused', 'its room is spent'] as const)('an admitted quota resume held in the queue does not run when, before its release, %s', async change => {
  let spent = false;
  const s = await admittedResume(async () => spent ? null : {});
  if (change === 'group threads off') await s.pcOwner.call('settings.set', { groupThreads: false });
  if (change === 'automatic resume off') await s.pcOwner.call('settings.set', { autoResumeLimitedThreads: false });
  if (change === 'its room is spent') spent = true;
  if (change === 'the parent team paused') {
    const request = s.desk.core.coordination.request.bind(s.desk.core.coordination);
    s.desk.core.coordination.request = (async (peer, op, payload) => {
      if (op === 'delegation.stop') throw new Error('child not reachable for Stop yet');
      return request(peer, op, payload);
    }) as typeof s.desk.core.coordination.request;
    s.desk.core.delegation.configure(s.threadId, { ...s.desk.core.delegation.config(s.threadId), paused: true });
  }
  s.release();
  await waitFor(() => settled(s.pc, s.admitted), 3_000);
  await Bun.sleep(100);
  expect({ dispatched: s.dispatched(), status: s.pc.core.journal.getTurn(s.admitted)?.status, receipt: s.receipt() })
    .toEqual({ dispatched: 0, status: 'error', receipt: s.admitted });
}, 15_000);

// The admission's own read and answer stand when nothing could stale them: one of each.
test('an admitted quota resume that starts at once reads and asks once', async () => {
  const s = await admittedResume(async () => ({}), false, pc => { pc.core.threads.codeCheckpoints.begin = () => undefined; });
  await waitFor(() => settled(s.pc, s.admitted), 3_000);
  expect({ ...s.counts(), dispatched: s.dispatched(), status: s.pc.core.journal.getTurn(s.admitted)?.status }).toEqual({ checks: 1, asks: 1, dispatched: 1, status: 'done' });
}, 15_000);

// A preparation that waited (here its file checkpoint) postdates the parent's answer: the launch guard asks again, on the room its unchanged proof keeps.
test('an admitted quota resume whose checkpoint waits asks its parent again after it', async () => {
  const s = await admittedResume(async () => ({}), false);
  await waitFor(() => settled(s.pc, s.admitted), 3_000);
  expect({ ...s.counts(), dispatched: s.dispatched(), status: s.pc.core.journal.getTurn(s.admitted)?.status }).toEqual({ checks: 1, asks: 2, dispatched: 1, status: 'done' });
}, 15_000);

// Before, the room was read before the checkpoint: a login changed while it was taken left the turn running on a stale proof.
test('a quota resume whose login changes while its checkpoint is taken does not run on the old proof', async () => {
  let spent = false;
  const s = await admittedResume(async () => spent ? null : {});
  const prepare = Promise.withResolvers<void>(), preparing = Promise.withResolvers<void>();
  const checkpoint = s.pc.core.threads.codeCheckpoints.begin.bind(s.pc.core.threads.codeCheckpoints);
  s.pc.core.threads.codeCheckpoints.begin = (...args) => {
    if (args[1] !== s.admitted) return checkpoint(...args);
    preparing.resolve();
    return prepare.promise as ReturnType<typeof checkpoint>;
  };
  s.release();
  await preparing.promise;
  spent = true;
  const login = s.pc.core.accounts.require(s.account.id);
  s.pc.core.journal.putAccount(login);
  s.pc.core.bus.emit('accounts.updated', login);
  prepare.resolve();
  await waitFor(() => settled(s.pc, s.admitted), 3_000);
  expect({ dispatched: s.dispatched(), status: s.pc.core.journal.getTurn(s.admitted)?.status }).toEqual({ dispatched: 0, status: 'error' });
}, 15_000);

// Before, an older queued resume without `quotaResume` skipped the dispatch check after a restart and ran on a spent account.
test('a legacy queued quota resume carried by a restart is checked before it runs', async () => {
  let spent = false;
  const s = await admittedResume(async () => spent ? null : {});
  const queued = s.pc.core.journal.getTurn(s.admitted)!;
  const { quotaResume: _, ...execution } = queued.execution!;
  s.pc.core.journal.putTurn({ ...queued, execution });
  spent = true;
  await s.pc.core.threads.handoff.begin(0);
  s.release();
  const next = await restartCore(s.pc);
  await waitFor(() => settled(next, s.admitted), 3_000);
  expect({ dispatched: s.dispatched(), status: next.core.journal.getTurn(s.admitted)?.status, receipt: s.receipt(next) }).toEqual({ dispatched: 0, status: 'error', receipt: s.admitted });
}, 15_000);

// Before, a resume whose enqueue failed after its receipt committed was no Stop target: `turns.stop` by its id answered stopped: false.
test.each(['stopped by its exact id', 'carried by a restart'] as const)('an admitted quota resume whose enqueue failed is %s', async outcome => {
  let failing = true;
  const s = await admittedResume(async () => ({}), true, pc => {
    const enqueue = pc.core.scheduler.enqueue.bind(pc.core.scheduler);
    pc.core.scheduler.enqueue = (turn, accountId, options) => {
      if (failing && turn.execution?.operation === 'resume') throw new Error('injected enqueue failure');
      return enqueue(turn, accountId, options);
    };
  });
  failing = false;
  s.release();
  expect(s.pc.core.journal.getTurn(s.admitted)?.status).toBe('queued');
  if (outcome === 'stopped by its exact id') {
    expect(await s.pcOwner.call('turns.stop', { threadId: s.id, expectedTurnId: s.failed.id })).toEqual({ stopped: false });
    expect(s.pc.core.journal.getTurn(s.admitted)?.status).toBe('queued');
    expect(await s.pcOwner.call('turns.stop', { threadId: s.id, expectedTurnId: s.admitted })).toEqual({ stopped: true });
    await waitFor(() => settled(s.pc, s.admitted), 3_000);
    await waitFor(() => s.received() > 0, 3_000);
    expect(await s.results()).toEqual({ count: 1, turn: s.admitted });
    expect({ dispatched: s.dispatched(), status: s.pc.core.journal.getTurn(s.admitted)?.status }).toEqual({ dispatched: 0, status: 'stopped' });
  } else {
    await s.pc.core.threads.handoff.begin(0);
    const next = await restartCore(s.pc);
    await waitFor(() => settled(next, s.admitted), 3_000);
    expect({ dispatched: s.dispatched(), status: next.core.journal.getTurn(s.admitted)?.status, receipt: s.receipt(next), restarted: next.core.journal.turnRequest(s.id, `restart_${s.admitted}`) })
      .toEqual({ dispatched: 1, status: 'done', receipt: s.admitted, restarted: null });
  }
}, 15_000);

// Before, the resume reached its agent while its guard read the room, and a restart then cut it and admitted it again under a new receipt.
test.each(['Send now', 'a restart'] as const)('%s during the dispatch guard of a quota resume finds it still queued', async during => {
  let checks = 0;
  const reading = Promise.withResolvers<void>(), finish = Promise.withResolvers<{} | null>();
  const s = await admittedResume(async () => {
    if (++checks === 1) return {};
    if (checks > 2) return null;
    reading.resolve();
    return finish.promise;
  });
  restores.push(() => finish.resolve(null));
  s.release();
  await reading.promise;
  expect(s.pc.core.journal.getTurn(s.admitted)?.status).toBe('queued');
  let on = s.pc;
  if (during === 'Send now') {
    await s.pcOwner.call('composer.put', { section: 'inputs', id: s.id, expectedRevision: 0, sendNow: true,
      value: { input: { text: '', attachments: [], paused: false, queued: [{ id: 'urgent-during-quota-read', text: 'Handle this request instead', attachments: [] }] } } });
    await waitFor(() => s.dispatched() > 0, 3_000);
    finish.resolve({});
    await waitFor(() => settled(on, s.admitted), 3_000);
  } else {
    await s.pc.core.threads.handoff.begin(0);
    finish.resolve({});
    on = await restartCore(s.pc);
    await waitFor(() => settled(on, s.admitted), 3_000);
  }
  await Bun.sleep(100);
  expect({ checks: Math.min(checks, 3), dispatched: s.dispatched(), status: on.core.journal.getTurn(s.admitted)?.status, receipt: s.receipt(on), restarted: on.core.journal.turnRequest(s.id, `restart_${s.admitted}`) })
    .toEqual(during === 'Send now' ? { checks: 2, dispatched: 1, status: 'stopped', receipt: s.admitted, restarted: null } : { checks: 3, dispatched: 0, status: 'error', receipt: s.admitted, restarted: null });
}, 15_000);

// Before, a refused resume's result was sent from memory only: a failed send lost it, and the next core owed the parent nothing.
test('the result of a resume refused at dispatch survives a failed send and goes once after a restart', async () => {
  let spent = false, missed = false;
  const s = await admittedResume(async () => spent ? null : {});
  const remote = s.pc.core.delegation.remote;
  const letter = remote.letter.bind(remote);
  spyOn(remote, 'letter').mockImplementation((thread, mail) => {
    if (!missed && thread === s.id && mail.requestId === `result:${s.admitted}`) { missed = true; throw new Error('injected result send failure'); }
    return letter(thread, mail);
  });
  spent = true;
  s.release();
  await waitFor(() => missed, 3_000);
  const next = await restartCore(s.pc);
  await waitFor(() => s.received() > 0, 3_000);
  await Bun.sleep(200);
  expect({ dispatched: s.dispatched(), status: next.core.journal.getTurn(s.admitted)?.status, ...await s.results() }).toEqual({ dispatched: 0, status: 'error', count: 1, turn: s.admitted });
}, 15_000);

// Before, a refusal whose result could not be staged threw out of the planner's timer: the plan stayed, never decided again, and its parent never heard.
test('a planner refusal whose result write fails once is decided again, and its parent gets one result', async () => {
  const { held, prompts } = answering();
  const desk = await startTestCore();
  const pc = await startTestCore({ onShutdown: () => undefined });
  cores.push(desk, pc);
  const owner = await desk.connect();
  const pcOwner = await pc.connect();
  await desk.core.group.create('Home');
  await pc.core.group.join((await desk.core.group.invite()).invite);
  const pcId = pc.core.coordination.card().coreId;
  await waitFor(() => desk.core.group.peers().some(peer => peer.coreId === pcId) && pc.core.group.peers().length > 0);
  const { threadId } = await echoThread(desk, owner, 'Family helper');
  mkdirSync(join(pc.dataDir, 'notes'), { recursive: true });
  await pcOwner.call('projects.add', { path: join(pc.dataDir, 'notes'), name: 'Notes' });
  await pc.core.settings.set({ groupThreads: true });
  let out = '';
  await runCli(['delegate', 'spawn', 'Review the index HOLD-ON', '--machine', pcId.slice(0, 8), '--project', 'notes', '--json'], { out: s => { out += s; }, err: () => {},
    env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: desk.url, BOITE_AGENT_TOKEN: desk.core.agents.tokenFor(threadId) }, cwd: desk.dataDir });
  const id = (JSON.parse(out) as DelegatedAgent).thread.id;
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
  await waitFor(() => pc.core.threads.resumes.planned(id));
  const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
  let writes = 0;
  const reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => null);
  const setSetting = pc.core.journal.setSetting.bind(pc.core.journal);
  pc.core.journal.setSetting = (key, value) => {
    if (key === `delegation-composer-result:${failed.id}` && ++writes === 1) throw new Error('injected transient result write failure');
    return setSetting(key, value);
  };
  const maxStepMs = LIMIT_RESUME.maxStepMs;
  LIMIT_RESUME.maxStepMs = 100;
  restores.push(() => { LIMIT_RESUME.maxStepMs = maxStepMs; reads.mockRestore(); });
  await pcOwner.call('threads.update', { threadId: id, accountId: account.id });
  await waitFor(() => !pc.core.threads.resumes.planned(id), 3_000);
  const received = () => desk.core.delegation.get(threadId).messages.filter(mail => mail.from.threadId === id && mail.origin === 'result').length;
  await waitFor(() => received() > 0, 3_000);
  await Bun.sleep(300);
  const resultRef = (await owner.call('delegation.get', { threadId })).agents.find(agent => agent.thread.id === id)?.resultRef;
  expect({ writes: Math.min(writes, 2), dispatched: prompts.get(id)!.length - 1, received: received(), turn: resultRef?.turnId, receipt: pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`) })
    .toEqual({ writes: 2, dispatched: 0, received: 1, turn: failed.id, receipt: null });
}, 15_000);

// Before, a newer Muse reading at 100% changed no proof: the resume ran on the room read before it.
test('a quota resume does not start once a newer reading of its account leaves no room', async () => {
  const executed: string[] = [];
  let observe = (_used: number) => {};
  const s = await admittedResume(async () => ({}), true, pc => {
    pc.core.providers.require('muse').models = [{ id: 'muse-spark-1.3', name: 'Scripted Muse', default: true }];
    const summary = pc.core.providers.summary.bind(pc.core.providers);
    spyOn(pc.core.providers, 'summary').mockImplementation(id => { const row = summary(id); return id === 'muse' && row ? { ...row, enabled: true, available: true } : row; });
    restores.push(setDriver('muse', { protocol: 'muse', startTurn(ctx) {
      executed.push(ctx.thread.id);
      return { done: Promise.resolve({ status: 'done' as const, usage: null, sessionId: null }), stop() {} };
    } }));
    const account = pc.core.accounts.list().find(row => row.providerId === 'muse')!;
    const ready = { ...account, status: 'ok' as const, identity: 'fixture@example.test' };
    pc.core.journal.putAccount(ready);
    pc.core.bus.emit('accounts.updated', ready);
    observe = used => pc.core.quotas.observe(account.id, { windows: [{ id: 'five-hour', label: '5 hours', usedPercent: used, resetsAt: Date.now() + 60_000 }] }, Date.now());
    observe(20);
  }, 'muse');
  const prepare = Promise.withResolvers<void>(), preparing = Promise.withResolvers<void>();
  const checkpoint = s.pc.core.threads.codeCheckpoints.begin.bind(s.pc.core.threads.codeCheckpoints);
  s.pc.core.threads.codeCheckpoints.begin = (...args) => {
    if (args[1] !== s.admitted) return checkpoint(...args);
    preparing.resolve();
    return prepare.promise as ReturnType<typeof checkpoint>;
  };
  s.release();
  await preparing.promise;
  observe(100);
  prepare.resolve();
  await waitFor(() => settled(s.pc, s.admitted), 3_000);
  expect({ executed, status: s.pc.core.journal.getTurn(s.admitted)?.status }).toEqual({ executed: [], status: 'error' });
}, 15_000);

/** Holds the checkpoint of `turnId` until the returned release; resolves `preparing` once it is taken. */
function holdCheckpoint(h: TestCore, turnId: string) {
  const prepare = Promise.withResolvers<void>(), preparing = Promise.withResolvers<void>();
  const checkpoint = h.core.threads.codeCheckpoints.begin.bind(h.core.threads.codeCheckpoints);
  h.core.threads.codeCheckpoints.begin = (...args) => {
    if (args[1] !== turnId) return checkpoint(...args);
    preparing.resolve();
    return prepare.promise as ReturnType<typeof checkpoint>;
  };
  restores.push(() => prepare.resolve());
  return { preparing: preparing.promise, release: () => prepare.resolve() };
}

// Before, the turn was committed running before its preparation: Send now waited on a running turn with no handle, and a restart cut it and admitted it again under a new receipt.
test.each(['Send now', 'a restart'] as const)('%s while a validated quota resume takes its checkpoint finds it still queued', async during => {
  const s = await admittedResume(async () => ({}));
  const hold = holdCheckpoint(s.pc, s.admitted);
  s.release();
  await hold.preparing;
  expect(s.pc.core.journal.getTurn(s.admitted)?.status).toBe('queued');
  let on = s.pc;
  if (during === 'Send now') {
    await s.pcOwner.call('composer.put', { section: 'inputs', id: s.id, expectedRevision: 0, sendNow: true,
      value: { input: { text: '', attachments: [], paused: false, queued: [{ id: 'urgent-during-checkpoint', text: 'Handle this request instead', attachments: [] }] } } });
    await waitFor(() => s.dispatched() > 0, 3_000);
    hold.release();
    await waitFor(() => settled(on, s.admitted), 3_000);
  } else {
    await s.pc.core.threads.handoff.begin(0);
    hold.release();
    // The guard's reads end while the handoff holds the core: the turn stays queued for the next one.
    await Bun.sleep(200);
    expect({ dispatched: s.dispatched(), status: s.pc.core.journal.getTurn(s.admitted)?.status }).toEqual({ dispatched: 0, status: 'queued' });
    on = await restartCore(s.pc);
    await waitFor(() => settled(on, s.admitted), 3_000);
  }
  await Bun.sleep(100);
  expect({ dispatched: s.dispatched(), status: on.core.journal.getTurn(s.admitted)?.status, receipt: s.receipt(on), restarted: on.core.journal.turnRequest(s.id, `restart_${s.admitted}`) })
    .toEqual({ dispatched: 1, status: during === 'Send now' ? 'stopped' : 'done', receipt: s.admitted, restarted: null });
}, 15_000);

// Before, the runner sampled the proof again after awaiting the guard: a login change in between became the accepted proof.
test('a change between the guard accepting a quota resume and its caller going on refuses it', async () => {
  const s = await admittedResume(async () => ({}));
  const authorize = LimitResumes.prototype.authorize;
  const spy = spyOn(LimitResumes.prototype, 'authorize').mockImplementation(async function (this: LimitResumes, ...args: Parameters<LimitResumes['authorize']>) {
    const accepted = await authorize.apply(this, args);
    s.pc.core.quotas.invalidate(s.account.id);
    return accepted;
  });
  restores.push(() => spy.mockRestore());
  s.release();
  await waitFor(() => settled(s.pc, s.admitted), 3_000);
  expect({ dispatched: s.dispatched(), status: s.pc.core.journal.getTurn(s.admitted)?.status }).toEqual({ dispatched: 0, status: 'error' });
}, 15_000);

/** Holds the history image preparation of `turnId`'s context; records the turn's status whenever that context is built. */
function holdHistoryImages(h: TestCore, turnId: string) {
  const prepare = Promise.withResolvers<void>(), preparing = Promise.withResolvers<void>();
  const built: (string | undefined)[] = [];
  const environments: TurnContext['accountEnv'][] = [];
  const contexts = h.core.threads.contexts;
  const original = contexts.prepareContext.bind(contexts);
  contexts.prepareContext = (...args) => {
    const context = original(...args);
    if (args[3].id !== turnId) return context;
    preparing.resolve();
    return {
      ready: prepare.promise.then(() => context.ready),
      build: (...args) => {
        built.push(h.core.journal.getTurn(turnId)?.status);
        const ready = context.build(...args);
        environments.push(ready.accountEnv);
        return ready;
      },
    };
  };
  restores.push(() => prepare.resolve());
  return { preparing: preparing.promise, release: () => prepare.resolve(), built, environments };
}

// Before, a resume whose history had images to prepare was committed running first: a Stop or a restart then met a running turn with no agent,
// and the room it was validated on could be spent meanwhile. Its context, which takes held input, is built only once it runs.
test.each(['a Stop', 'a restart', 'a spent login'] as const)('%s while a quota resume prepares its history images finds it still queued', async during => {
  let spent = false;
  const s = await admittedResume(async () => spent ? null : {});
  const hold = holdHistoryImages(s.pc, s.admitted);
  s.release();
  await hold.preparing;
  expect(s.pc.core.journal.getTurn(s.admitted)?.status).toBe('queued');
  let on = s.pc;
  if (during === 'a Stop') {
    expect(await s.pcOwner.call('turns.stop', { threadId: s.id })).toMatchObject({ stopped: true });
    hold.release();
  } else if (during === 'a restart') {
    await s.pc.core.threads.handoff.begin(0);
    hold.release();
    await Bun.sleep(200);
    expect({ dispatched: s.dispatched(), status: s.pc.core.journal.getTurn(s.admitted)?.status }).toEqual({ dispatched: 0, status: 'queued' });
    on = await restartCore(s.pc);
  } else {
    spent = true;
    const login = s.pc.core.accounts.require(s.account.id);
    s.pc.core.journal.putAccount(login);
    s.pc.core.bus.emit('accounts.updated', login);
    hold.release();
  }
  await waitFor(() => settled(on, s.admitted), 3_000);
  await Bun.sleep(100);
  expect({ built: hold.built, dispatched: s.dispatched(), status: on.core.journal.getTurn(s.admitted)?.status, receipt: s.receipt(on), restarted: on.core.journal.turnRequest(s.id, `restart_${s.admitted}`) })
    .toEqual(during === 'a Stop' ? { built: [], dispatched: 0, status: 'stopped', receipt: s.admitted, restarted: null }
      : during === 'a restart' ? { built: [], dispatched: 1, status: 'done', receipt: s.admitted, restarted: null }
      : { built: [], dispatched: 0, status: 'error', receipt: s.admitted, restarted: null });
}, 15_000);

// The context of a quota resume is built in the step that commits it running, so what it takes belongs to a running turn.
test('a quota resume builds its context only once it runs', async () => {
  const s = await admittedResume(async () => ({}));
  const hold = holdHistoryImages(s.pc, s.admitted);
  s.release();
  await hold.preparing;
  hold.release();
  await waitFor(() => settled(s.pc, s.admitted), 3_000);
  expect({ built: hold.built, dispatched: s.dispatched(), status: s.pc.core.journal.getTurn(s.admitted)?.status }).toEqual({ built: ['running'], dispatched: 1, status: 'done' });
}, 15_000);

test('a quota resume builds its driver environment from the account it rechecked after preparation', async () => {
  const s = await admittedResume();
  const accounts = s.pc.core.accounts;
  const accountEnv = accounts.accountEnv.bind(accounts);
  const environment = spyOn(accounts, 'accountEnv').mockImplementation((account, ...args) =>
    account.id === s.account.id ? { FIXTURE_LOGIN: account.label } : accountEnv(account, ...args));
  restores.push(() => environment.mockRestore());
  const hold = holdHistoryImages(s.pc, s.admitted);
  s.release();
  await hold.preparing;
  const updated = { ...accounts.require(s.account.id), label: 'Reconnected' };
  s.pc.core.journal.putAccount(updated);
  s.pc.core.bus.emit('accounts.updated', updated);
  hold.release();
  await waitFor(() => settled(s.pc, s.admitted), 3_000);
  expect(s.dispatched()).toBe(1);
  expect(hold.environments).toEqual([{ FIXTURE_LOGIN: 'Reconnected' }]);
}, 15_000);

/**
 * A child on `pc` of a parent on `desk` failed on a usage limit whose reset
 * its provider reported, on a selection with no quota reader; its resume is
 * held in the queue as the reset admits it. Resolves once it is admitted.
 * `settlesAfterReset`: the failed turn's file checkpoint ends only once that
 * reset passed.
 */
async function resetResume(settlesAfterReset = false) {
  const { held, prompts } = answering();
  const desk = await startTestCore();
  const pc = await startTestCore({ onShutdown: () => undefined });
  cores.push(desk, pc);
  const owner = await desk.connect();
  const pcOwner = await pc.connect();
  await desk.core.group.create('Home');
  await pc.core.group.join((await desk.core.group.invite()).invite);
  const pcId = pc.core.coordination.card().coreId, deskId = desk.core.coordination.card().coreId;
  await waitFor(() => desk.core.group.peers().some(peer => peer.coreId === pcId) && pc.core.group.peers().some(peer => peer.coreId === deskId));
  const { threadId } = await echoThread(desk, owner, 'Family helper');
  const notesPath = join(pc.dataDir, 'notes');
  mkdirSync(notesPath, { recursive: true });
  await pcOwner.call('projects.add', { path: notesPath, name: 'Notes' });
  await pc.core.settings.set({ groupThreads: true });
  let out = '', err = '';
  await runCli(['delegate', 'spawn', 'Review the index HOLD-ON', '--machine', pcId.slice(0, 8), '--project', 'notes', '--json'], { out: s => { out += s; }, err: s => { err += s; },
    env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: desk.url, BOITE_AGENT_TOKEN: desk.core.agents.tokenFor(threadId) }, cwd: desk.dataDir });
  expect(err).toBe('');
  const id = (JSON.parse(out) as DelegatedAgent).thread.id;
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  const release = holdAccountTurns(pc, pc.core.journal.getThread(id)!.accountId);
  restores.push(release);
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  restores.push(() => { LIMIT_RESUME.marginMs = marginMs; });
  // 300 ms from the agent's report, read once its answer is written: under load that write alone outlasted it.
  let resetsAt = Number.POSITIVE_INFINITY;
  if (settlesAfterReset) {
    const checkpoints = pc.core.threads.codeCheckpoints;
    const end = checkpoints.end.bind(checkpoints);
    const holding = spyOn(checkpoints, 'end').mockImplementation((turnId, signal) => turnId !== failed.id ? end(turnId, signal) : (async () => {
      await end(turnId, signal);
      while (Date.now() <= resetsAt) await Bun.sleep(resetsAt + 1 - Date.now());
    })());
    restores.push(() => holding.mockRestore());
  }
  held.get(id)!(() => {
    resetsAt = Date.now() + 300;
    return { status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt } };
  });
  const receipt = (on: TestCore = pc) => on.core.journal.turnRequest(id, `limit-resume_${failed.id}`)?.turn_id ?? null;
  await waitFor(() => receipt() !== null, 5_000);
  const dispatched = () => (prompts.get(id) ?? []).length - 1;
  return { desk, pc, pcOwner, threadId, id, failed: failed.id, resetsAt, admitted: receipt()!, receipt, release, dispatched };
}

// Before, a reset-time resume on the selection that hit the limit, held in the queue or carried by a restart, lost the proof of its admission:
// its guard then read a room that a provider with no quota reader can never confirm, and refused it.
test.each(['a queue wait', 'a restart'] as const)('a reset-time quota resume on a provider with no quota reader runs after %s', async wait => {
  const s = await resetResume();
  expect(s.pc.core.journal.getTurn(s.admitted)?.execution?.quotaBasis).toBe('reset');
  await Bun.sleep(50);
  let on = s.pc;
  if (wait === 'a restart') {
    await s.pc.core.threads.handoff.begin(0);
    on = await restartCore(s.pc);
  } else s.release();
  await waitFor(() => settled(on, s.admitted), 5_000);
  expect({ dispatched: s.dispatched(), status: on.core.journal.getTurn(s.admitted)?.status, receipt: s.receipt(on), restarted: on.core.journal.turnRequest(s.id, `restart_${s.admitted}`) })
    .toEqual({ dispatched: 1, status: 'done', receipt: s.admitted, restarted: null });
}, 20_000);

// Before, the reset was compared with the end of the failed turn's settlement: one that passed while its file checkpoint ran
// counted as a window already reset when the limit was reported, and the child never resumed. Under load, the settlement alone did.
test('a remote child whose reset passes while its failed turn settles still resumes', async () => {
  const s = await resetResume(true);
  expect(s.pc.core.journal.getTurn(s.failed)!.finishedAt!).toBeGreaterThan(s.resetsAt);
  s.release();
  await waitFor(() => settled(s.pc, s.admitted), 5_000);
  expect({ dispatched: s.dispatched(), status: s.pc.core.journal.getTurn(s.admitted)?.status }).toEqual({ dispatched: 1, status: 'done' });
}, 20_000);

// The reset basis keeps the room, not the rest: a Stop the parent filed while it waited still holds it back.
test('a reset-time quota resume held in the queue still answers to its parent', async () => {
  const s = await resetResume();
  const request = s.desk.core.coordination.request.bind(s.desk.core.coordination);
  s.desk.core.coordination.request = (async (peer, op, payload) => {
    if (op === 'delegation.stop') throw new Error('child not reachable for Stop yet');
    return request(peer, op, payload);
  }) as typeof s.desk.core.coordination.request;
  s.desk.core.delegation.configure(s.threadId, { ...s.desk.core.delegation.config(s.threadId), paused: true });
  s.release();
  await waitFor(() => settled(s.pc, s.admitted), 5_000);
  await Bun.sleep(100);
  expect({ dispatched: s.dispatched(), status: s.pc.core.journal.getTurn(s.admitted)?.status }).toEqual({ dispatched: 0, status: 'error' });
}, 20_000);

async function observedReset(usedAfter?: number) {
  const { held, prompts } = answering();
  const pc = await startTestCore();
  cores.push(pc);
  const owner = await pc.connect();
  const project = await owner.call('projects.add', { path: pc.dataDir, name: 'Reset fixture' });
  const provider = pc.core.providers.require('muse');
  provider.models = [{ id: 'muse-spark-1.3', name: 'Scripted Muse', default: true }];
  const summary = pc.core.providers.summary.bind(pc.core.providers);
  spyOn(pc.core.providers, 'summary').mockImplementation(id => {
    const row = summary(id);
    return id === 'muse' && row ? { ...row, enabled: true, available: true } : row;
  });
  const account = pc.core.accounts.add({ providerId: 'muse', label: 'Fixture' });
  const loggedIn = { ...account, status: 'ok' as const, identity: 'fixture@example.test' };
  pc.core.journal.putAccount(loggedIn);
  pc.core.bus.emit('accounts.updated', loggedIn);
  const { getDriver } = await import('../src/drivers/index.ts');
  restores.push(setDriver('muse', { ...getDriver('echo'), protocol: 'muse' }));
  const { id } = await owner.call('threads.create', { projectId: project.id, providerId: 'muse', accountId: account.id, model: 'muse-spark-1.3' });
  await owner.call('turns.start', { threadId: id, prompt: 'HOLD-ON' });
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  const release = holdAccountTurns(pc, account.id);
  restores.push(release);
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  restores.push(() => { LIMIT_RESUME.marginMs = marginMs; });
  const reset = Date.now() + 400;
  const observe = (usedPercent: number, resetsAt: number) => pc.core.quotas.observe(account.id, { windows: [{ id: 'five-hour', label: '5 hours', usedPercent, resetsAt }] }, Date.now());
  observe(100, reset);
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: reset } });
  const receipt = () => pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`)?.turn_id ?? null;
  await waitFor(() => receipt() !== null, 5_000);
  const admitted = receipt()!;
  const execution = pc.core.journal.getTurn(admitted)!.execution;
  expect(execution?.quotaBasis).toBe('reset');
  if (usedAfter !== undefined) observe(usedAfter, Date.now() + 60_000);
  const reading = pc.core.quotas.cached().find(row => row.accountId === account.id)!;
  expect(reading.status).toBe('ready');
  release();
  await waitFor(() => settled(pc, admitted), 5_000);
  const turn = pc.core.journal.getTurn(admitted)!;
  return { room: reading.windows[0]!.usedPercent, expired: reading.windows[0]!.resetsAt! <= Date.now(), dispatched: prompts.get(id)!.length - 1, status: turn.status, error: turn.error };
}

// A reset is contradicted only by a spent window that still applies: an expired one, read before the reset, is no reading of now.
test('a reset-time quota resume is refused by a current spent window, not by an expired one', async () => {
  const freshFull = await observedReset(100);
  expect(freshFull).toMatchObject({ expired: false, dispatched: 0, status: 'error' });
  const freshRoom = await observedReset(20);
  expect(freshRoom).toMatchObject({ expired: false, dispatched: 1, status: 'done' });
  const expiredFull = await observedReset();
  expect(expiredFull).toMatchObject({ expired: true, dispatched: 1, status: 'done' });
}, 20_000);

// Send now commits the Stop of the queued resume it replaces before interrupting it: a restart that starts meanwhile cannot carry it on.
test('Send now stops a still-queued quota resume even when a restart starts at its cancellation', async () => {
  const s = await admittedResume();
  const hold = holdCheckpoint(s.pc, s.admitted);
  s.release();
  await hold.preparing;
  const started = Promise.withResolvers<void>();
  const stop = s.pc.core.threads.stopRunning.bind(s.pc.core.threads);
  s.pc.core.threads.stopRunning = (...args) => {
    const result = stop(...args);
    if (args[0] === s.id && !args[1] && result && !s.pc.core.threads.handoff.active) {
      expect(s.pc.core.requestHandoffShutdown(0)).toBe('accepted');
      started.resolve();
    }
    return result;
  };
  const sent = await s.pcOwner.call('composer.put', { section: 'inputs', id: s.id, expectedRevision: 0, sendNow: true,
    value: { input: { text: '', attachments: [], paused: false, queued: [{ id: 'priority-with-restart', text: 'Priority prompt', attachments: [] }] } } });
  expect(sent.accepted).toBe(true);
  await started.promise;
  hold.release();
  const next = await restartCore(s.pc);
  await waitFor(() => settled(next, s.admitted), 5_000);
  const turn = next.core.journal.getTurn(s.admitted)!;
  expect(turn).toMatchObject({ status: 'stopped', startedAt: null });
}, 20_000);

// An older core recorded no basis: its own receipt, its reset opening and the failed turn's selection prove one, on a provider no gateway serves.
test.each(['first', 'after a notice'] as const)('a queued reset-time resume from an older core runs with its opening %s', async order => {
  const s = await resetResume();
  const { journal } = s.pc.core;
  const turn = journal.getTurn(s.admitted)!;
  const { quotaBasis: _, quotaResume: _legacy, ...oldExecution } = turn.execution!;
  expect(oldExecution.operation).toBe('resume');
  journal.putTurn({ ...turn, execution: oldExecution });
  if (order === 'after a notice') {
    const [opening] = [...journal.walkTurnMessages(s.id, s.admitted)];
    journal.putMessage({ ...opening!, id: 'legacy-notice', parts: [{ type: 'text', text: 'Update pending', displayText: 'Update pending' }] });
    journal.putMessage(opening!);
    expect([...journal.walkTurnMessages(s.id, s.admitted)].map(message => message.id)).toEqual(['legacy-notice', opening!.id]);
  }
  await s.pc.core.threads.handoff.begin(0);
  const next = await restartCore(s.pc);
  await waitFor(() => settled(next, s.admitted), 5_000);
  const recovered = next.core.journal.getTurn(s.admitted)!;
  expect({ status: recovered.status, receipt: s.receipt(next), dispatched: s.dispatched() }).toEqual({ status: 'done', receipt: s.admitted, dispatched: 1 });
}, 20_000);

// A crash recovers an admitted quota resume that never started, by its receipt, as the same turn, a local child's included,
// an older core's too; one too old or held is failed and pauses its team, and its owed result goes out from that same write.
test.each(['recent', 'legacy', 'aged', 'held', 'aged with result write failure'] as const)('crash policy for an admitted local child: %s', async mode => {
  const { held, prompts } = answering();
  const pc = await startTestCore();
  cores.push(pc);
  const owner = await pc.connect();
  const { threadId } = await echoThread(pc, owner);
  let out = '', err = '';
  await runCli(['delegate', 'spawn', 'Review HOLD-ON', '--json'], { out: s => { out += s; }, err: s => { err += s; },
    env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: pc.url, BOITE_AGENT_TOKEN: pc.core.agents.tokenFor(threadId) }, cwd: pc.dataDir });
  expect(err).toBe('');
  const id = (JSON.parse(out) as DelegatedAgent).thread.id;
  await waitFor(() => held.has(id));
  expect(pc.core.journal.getThread(id)?.parentThreadId).toBe(threadId);
  const failed = pc.core.journal.lastTurn(id)!;
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
  await waitFor(() => pc.core.threads.resumes.planned(id));
  const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
  const release = holdAccountTurns(pc, account.id);
  restores.push(release);
  const reads = spyOn(LimitResumes.prototype, 'roomOn').mockResolvedValue({});
  restores.push(() => reads.mockRestore());
  const requestId = `limit-resume_${failed.id}`;
  const receipt = (h: TestCore) => h.core.journal.turnRequest(id, requestId)?.turn_id ?? null;
  await owner.call('threads.update', { threadId: id, accountId: account.id });
  await waitFor(() => receipt(pc) !== null);
  const admitted = receipt(pc)!;
  expect(pc.core.journal.getTurn(admitted)?.status).toBe('queued');
  const saved = pc.core.journal.getTurn(admitted)!;
  if (mode === 'legacy') {
    const { quotaResume: _resume, quotaBasis: _basis, quotaRoute: _route, frozenSelection: _frozen, ...execution } = saved.execution!;
    pc.core.journal.putTurn({ ...saved, execution });
  }
  if (mode.startsWith('aged')) pc.core.journal.putTurn({ ...saved, queuedAt: Date.now() - 3_600_001 });
  if (mode === 'held') pc.core.journal.putTurn({ ...saved, queueHold: { reason: 'core-restarted', since: Date.now() } });
  if (mode === 'aged with result write failure') {
    pc.core.journal.db.exec(`CREATE TRIGGER fixture_fail_result BEFORE INSERT ON delegation_messages
      WHEN NEW.request_id = 'result:${admitted}' BEGIN SELECT RAISE(ABORT, 'fixture result write failed'); END`);
  }

  // Same abrupt-loss fixture as restart-handoff.test.ts: the old core can do no more writes.
  pc.core.journal.close();
  const next = await restartCore(pc);
  await waitFor(() => settled(next, admitted), 5_000);
  const recovered = next.core.journal.getTurn(admitted)!;
  const config = next.core.delegation.config(threadId);
  const actual = { status: recovered.status, dispatched: prompts.get(id)!.length - 1, sameReceipt: receipt(next) === admitted, paused: config.paused, pausedBy: config.pausedBy ?? null };
  if (mode === 'aged with result write failure') {
    const count = (h: TestCore) => (h.core.journal.db.query('SELECT COUNT(*) AS n FROM delegation_messages WHERE request_id = ?').get(`result:${admitted}`) as { n: number }).n;
    const owed = next.core.journal.getSetting(`delegation-composer-result:${admitted}`) === true;
    const before = count(next);
    next.core.journal.db.exec('DROP TRIGGER fixture_fail_result');
    const reopened = await restartCore(next);
    await Bun.sleep(200);
    // Owed, it waits for the team the crash paused; once its owner resumes it, it goes once.
    const whilePaused = count(reopened);
    const deskOwner = await reopened.connect();
    await deskOwner.call('delegation.configure', { threadId, config: { ...reopened.core.delegation.config(threadId), paused: false } });
    await waitFor(() => count(reopened) > 0, 3_000).catch(() => undefined);
    await Bun.sleep(200);
    expect({ ...actual, owed, before, whilePaused, after: count(reopened) })
      .toEqual({ status: 'error', dispatched: 0, sameReceipt: true, paused: true, pausedBy: 'restart', owed: true, before: 0, whilePaused: 0, after: 1 });
    return;
  }
  if (mode === 'recent' || mode === 'legacy') expect(actual).toEqual({ status: 'done', dispatched: 1, sameReceipt: true, paused: false, pausedBy: null });
  else expect(actual).toEqual({ status: 'error', dispatched: 0, sameReceipt: true, paused: true, pausedBy: 'restart' });
}, 20_000);

// The reset was reported on the native route: once a gateway serves the provider, its room is read there, and a route Boite cannot read refuses it.
test('a reset basis does not carry over to another route', async () => {
  const { held, prompts } = answering();
  const pc = await startTestCore();
  cores.push(pc);
  const owner = await pc.connect();
  const project = await owner.call('projects.add', { path: pc.dataDir, name: 'Reset fixture' });
  const provider = pc.core.providers.require('claude');
  const model = 'claude-sonnet-5';
  provider.models = [{ id: model, name: 'Scripted Claude', default: true }];
  const summary = pc.core.providers.summary.bind(pc.core.providers);
  spyOn(pc.core.providers, 'summary').mockImplementation(id => {
    const row = summary(id);
    return id === 'claude' && row ? { ...row, enabled: true, available: true } : row;
  });
  const account = pc.core.accounts.add({ providerId: 'claude', label: 'Fixture' });
  const loggedIn = { ...account, status: 'ok' as const, identity: 'fixture@example.test' };
  pc.core.journal.putAccount(loggedIn);
  pc.core.bus.emit('accounts.updated', loggedIn);
  const { getDriver } = await import('../src/drivers/index.ts');
  const echo = getDriver('echo');
  let proxyUrl: string | null = null;
  restores.push(setDriver('claude-sdk', { protocol: 'claude-sdk', startTurn(ctx) {
    proxyUrl = ctx.accountEnv?.ANTHROPIC_BASE_URL ?? null;
    return echo.startTurn(ctx);
  } }));
  const { id } = await owner.call('threads.create', { projectId: project.id, providerId: 'claude', accountId: account.id, model });
  await owner.call('turns.start', { threadId: id, prompt: 'HOLD-ON' });
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  const release = holdAccountTurns(pc, account.id);
  restores.push(release);
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  restores.push(() => { LIMIT_RESUME.marginMs = marginMs; });
  const reset = Date.now() + 400;
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: reset } });
  const receipt = () => pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`)?.turn_id ?? null;
  await waitFor(() => receipt() !== null, 5_000);
  const admitted = receipt()!;
  expect(pc.core.journal.getTurn(admitted)!.execution?.quotaBasis).toBe('reset');
  const baseUrl = 'http://127.0.0.1:9';
  await owner.call('subscriptionProxy.configure', { subscriptionProxy: { enabled: true, kind: 'cliproxyapi', baseUrl, dashboardUrl: `${baseUrl}/admin` }, key: 'fixture-key-unused' });
  expect(await pc.core.threads.limitResumes.hasQuota(pc.core.journal.getThread(id)!)).toBe(false);
  release();
  await waitFor(() => settled(pc, admitted), 5_000);
  const turn = pc.core.journal.getTurn(admitted)!;
  expect({ dispatched: prompts.get(id)!.length - 1, proxyUrl, status: turn.status, startedAt: turn.startedAt }).toEqual({ dispatched: 0, proxyUrl: null, status: 'error', startedAt: null });
}, 20_000);

// The final launch check runs before the turn commits running: a provider turned off meanwhile refuses it unstarted, its result owed in the same write.
test('a provider turned off while a quota resume waits refuses it unstarted and keeps its result owed', async () => {
  const s = await resetResume();
  const hold = holdCheckpoint(s.pc, s.admitted);
  const remote = s.pc.core.delegation.remote;
  const letter = remote.letter.bind(remote);
  let missed = false;
  spyOn(remote, 'letter').mockImplementation((thread, mail) => {
    if (!missed && thread === s.id && mail.requestId === `result:${s.admitted}`) { missed = true; throw new Error('injected result send failure'); }
    return letter(thread, mail);
  });
  s.release();
  await hold.preparing;
  await s.pcOwner.call('providers.setEnabled', { providerId: 'echo', enabled: false });
  hold.release();
  await waitFor(() => settled(s.pc, s.admitted) && missed, 5_000);
  const turn = s.pc.core.journal.getTurn(s.admitted)!;
  const { hasComposerResult } = await import('../src/delegation/composer-results.ts');
  const staged = hasComposerResult(s.pc.core, s.admitted);
  const next = await restartCore(s.pc);
  const results = () => s.desk.core.delegation.get(s.threadId).messages.filter(mail => mail.from.threadId === s.id && mail.origin === 'result').length;
  // The next core delivers it once its peers are back, and only once.
  await waitFor(() => results() > 0, 5_000).catch(() => undefined);
  await Bun.sleep(300);
  const count = results();
  expect(s.receipt(next)).toBe(s.admitted);
  expect({ dispatched: s.dispatched(), status: turn.status, startedAt: turn.startedAt, staged, count }).toEqual({ dispatched: 0, status: 'error', startedAt: null, staged: true, count: 1 });
}, 20_000);

// No answer is not a refusal: the parent is asked again, the turn still queued.
test('an admitted quota resume asks its parent again after a transport loss', async () => {
  const s = await admittedResume();
  const sent = s.pc.core.coordination.request.bind(s.pc.core.coordination);
  let unreachable = 0;
  s.pc.core.coordination.request = (async (peer, op, payload) => {
    if (op === 'delegation.resume' && unreachable++ === 0) throw new Error('fixture transient transport failure');
    return sent(peer, op, payload);
  }) as typeof s.pc.core.coordination.request;
  s.release();
  await waitFor(() => settled(s.pc, s.admitted), 5_000);
  const turn = s.pc.core.journal.getTurn(s.admitted)!;
  expect(turn).toMatchObject({ status: 'done' });
}, 20_000);

// A planner refusal on history images writes the plan's end and the owed result at once, retried when that write fails, never marked dispatching.
test('a history-image refusal whose write fails stays retryable and owes its result once', async () => {
  const { held, prompts } = answering();
  const desk = await startTestCore();
  const pc = await startTestCore({ onShutdown: () => undefined });
  cores.push(desk, pc);
  const owner = await desk.connect();
  const pcOwner = await pc.connect();
  await desk.core.group.create('Home');
  await pc.core.group.join((await desk.core.group.invite()).invite);
  const pcId = pc.core.coordination.card().coreId;
  await waitFor(() => desk.core.group.peers().some(peer => peer.coreId === pcId) && pc.core.group.peers().length > 0);
  const { threadId } = await echoThread(desk, owner, 'Family helper');
  mkdirSync(join(pc.dataDir, 'notes'), { recursive: true });
  await pcOwner.call('projects.add', { path: join(pc.dataDir, 'notes'), name: 'Notes' });
  await pc.core.settings.set({ groupThreads: true });
  let out = '';
  await runCli(['delegate', 'spawn', 'Review the index HOLD-ON', '--machine', pcId.slice(0, 8), '--project', 'notes', '--json'], { out: s => { out += s; }, err: () => {},
    env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: desk.url, BOITE_AGENT_TOKEN: desk.core.agents.tokenFor(threadId) }, cwd: desk.dataDir });
  const id = (JSON.parse(out) as DelegatedAgent).thread.id;
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
  await waitFor(() => pc.core.threads.resumes.planned(id));
  const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
  const image = [...pc.core.journal.walkTurnMessages(id, failed.id, { blobs: true })].find(message => message.role === 'assistant')!;
  const pixel = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';
  pc.core.journal.setMessagePart(image.id, 1, { type: 'image', mimeType: 'image/png', data: pixel, alt: 'fixture.png' });
  const textOnly = 'echo-text';
  pc.core.providers.require('echo').models.push({ id: textOnly, name: 'Text Echo', images: false });
  let writes = 0;
  const reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => ({}));
  const setSetting = pc.core.journal.setSetting.bind(pc.core.journal);
  pc.core.journal.setSetting = (key, value) => {
    if (key === `delegation-composer-result:${failed.id}` && ++writes === 1) throw new Error('injected transient result write failure');
    return setSetting(key, value);
  };
  const maxStepMs = LIMIT_RESUME.maxStepMs;
  LIMIT_RESUME.maxStepMs = 100;
  restores.push(() => { LIMIT_RESUME.maxStepMs = maxStepMs; reads.mockRestore(); });
  await pcOwner.call('threads.update', { threadId: id, accountId: account.id, model: textOnly });
  await waitFor(() => writes > 0, 3_000);
  const received = () => desk.core.delegation.get(threadId).messages.filter(mail => mail.from.threadId === id && mail.origin === 'result').length;
  await waitFor(() => received() > 0, 5_000);
  const dispatching = pc.core.threads.resumes.entry(id)?.plan?.dispatching;
  const receipt = pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`);
  expect({ count: received(), dispatching, receipt, dispatched: prompts.get(id)!.length - 1 }).toEqual({ count: 1, dispatching: undefined, receipt: null, dispatched: 0 });
}, 15_000);

// A reset was reported for the route its turn went by: a route changed during that turn, during the reset read, by the gateway's path
// alone or by its client key alone authorizes nothing.
test.each(['during turn', 'during reset read', 'same origin different path', 'same address another key'] as const)('reset cannot authorize a different route: %s', async mode => {
  const { held } = answering();
  const pc = await startTestCore();
  cores.push(pc);
  const owner = await pc.connect();
  const project = await owner.call('projects.add', { path: pc.dataDir, name: 'Reset fixture' });
  const provider = pc.core.providers.require('claude');
  const model = 'claude-sonnet-5';
  provider.models = [{ id: model, name: 'Scripted Claude', default: true }];
  const summary = pc.core.providers.summary.bind(pc.core.providers);
  spyOn(pc.core.providers, 'summary').mockImplementation(id => {
    const row = summary(id);
    return id === 'claude' && row ? { ...row, enabled: true, available: true } : row;
  });
  const account = pc.core.accounts.add({ providerId: 'claude', label: 'Fixture' });
  const loggedIn = { ...account, status: 'ok' as const, identity: 'fixture@example.test' };
  pc.core.journal.putAccount(loggedIn);
  pc.core.bus.emit('accounts.updated', loggedIn);
  const { getDriver } = await import('../src/drivers/index.ts');
  const echo = getDriver('echo');
  const endpoints: string[] = [];
  restores.push(setDriver('claude-sdk', { protocol: 'claude-sdk', startTurn(ctx) {
    endpoints.push(ctx.accountEnv?.ANTHROPIC_BASE_URL ?? 'native');
    return echo.startTurn(ctx);
  } }));
  const origin = 'http://127.0.0.1:9';
  const configure = async (path: string, key = 'unused-fixture-key') => {
    await owner.call('subscriptionProxy.configure', { subscriptionProxy: { enabled: true, kind: 'cliproxyapi', baseUrl: origin + path, dashboardUrl: origin + '/admin' }, key });
  };
  if (mode === 'same origin different path' || mode === 'same address another key') await configure('/pool-a');
  const { id } = await owner.call('threads.create', { projectId: project.id, providerId: 'claude', accountId: account.id, model });
  await owner.call('turns.start', { threadId: id, prompt: 'HOLD-ON' });
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  restores.push(() => { LIMIT_RESUME.marginMs = marginMs; });
  const reset = Date.now() + 1500;
  const resetRead = Promise.withResolvers<void>();
  const finishResetRead = Promise.withResolvers<void>();
  if (mode === 'during reset read') {
    const nativeReader = spyOn(pc.core.quotas, 'readAccount').mockImplementation(async (accountId) => {
      resetRead.resolve();
      await finishResetRead.promise;
      return { status: 'ready', accountId, providerId: 'claude', providerName: 'Claude', label: 'Fixture', enabled: true, windows: [{ id: 'five-hour', label: '5 hours', usedPercent: 100, resetsAt: reset }], checkedAt: Date.now(), error: null };
    });
    restores.push(() => nativeReader.mockRestore());
  }
  if (mode === 'during turn') await configure('/pool-b');
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit',
    refusal: { kind: 'usage-limit', resetsAt: mode === 'during reset read' ? null : reset } });
  if (mode === 'during reset read') {
    await resetRead.promise;
    await configure('/pool-b');
    finishResetRead.resolve();
  }
  await waitFor(() => pc.core.threads.resumes.planned(id));
  if (mode === 'same origin different path') await configure('/pool-b');
  if (mode === 'same address another key') await configure('/pool-a', 'another-fixture-key');
  expect(await pc.core.threads.limitResumes.hasQuota(pc.core.journal.getThread(id)!)).toBe(false);
  await waitFor(() => !pc.core.threads.resumes.planned(id), 5_000);
  const admitted = pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`)?.turn_id;
  if (admitted) await waitFor(() => settled(pc, admitted), 5_000);
  expect({ launches: endpoints.length, status: admitted ? pc.core.journal.getTurn(admitted)?.status : 'never admitted' })
    .toEqual({ launches: 1, status: expect.not.stringMatching(/^done$/) });
}, 15_000);

// A quota resume's later attempt goes by the proof that launched it: on the same route it goes on unread, on another it confirms room first.
// The admitted turn's own launch route: another login signed in to its native account since it launched must show room again.
test.each(['login unchanged', 'login changed'] as const)('a native capacity retry of a quota resume after its launch: %s', async mode => {
  const { held } = answering();
  const pc = await startTestCore();
  cores.push(pc);
  const owner = await pc.connect();
  const project = await owner.call('projects.add', { path: pc.dataDir, name: 'Native retry fixture' });
  const provider = pc.core.providers.require('claude');
  const model = 'claude-sonnet-5';
  provider.models = [{ id: model, name: 'Scripted Claude', default: true }];
  const summary = pc.core.providers.summary.bind(pc.core.providers);
  spyOn(pc.core.providers, 'summary').mockImplementation(id => {
    const row = summary(id);
    return id === 'claude' && row ? { ...row, enabled: true, available: true } : row;
  });
  const account = pc.core.accounts.add({ providerId: 'claude', label: 'Fixture' });
  const loggedIn = { ...account, status: 'ok' as const, identity: 'first@example.test' };
  pc.core.journal.putAccount(loggedIn);
  pc.core.bus.emit('accounts.updated', loggedIn);
  const { getDriver } = await import('../src/drivers/index.ts');
  const { CAPACITY_RETRY } = await import('../src/threads/turn-attempts.ts');
  const { noteLogin } = await import('../src/account-login-revision.ts');
  const echo = getDriver('echo');
  let launches = 0;
  const attempt = Promise.withResolvers<void>();
  const finishAttempt = Promise.withResolvers<TurnResult>();
  restores.push(setDriver('claude-sdk', { protocol: 'claude-sdk', startTurn(ctx) {
    launches += 1;
    if (launches === 2) {
      attempt.resolve();
      return { done: finishAttempt.promise, stop() { finishAttempt.resolve({ status: 'stopped', sessionId: null, usage: null }); } };
    }
    return echo.startTurn(ctx);
  } }));
  const read = spyOn(pc.core.quotas, 'readCurrent').mockResolvedValue({
    accountId: account.id, providerId: 'claude', providerName: 'Claude', label: 'Fixture', enabled: true, status: 'ready', checkedAt: Date.now(), error: null,
    windows: [{ id: 'five-hour', label: '5 hours', usedPercent: 100, resetsAt: Date.now() + 3_600_000 }],
  });
  restores.push(() => read.mockRestore());
  const { id } = await owner.call('threads.create', { projectId: project.id, providerId: 'claude', accountId: account.id, model });
  await owner.call('turns.start', { threadId: id, prompt: 'HOLD-ON' });
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  const { marginMs } = LIMIT_RESUME;
  const { delaysMs } = CAPACITY_RETRY;
  LIMIT_RESUME.marginMs = 0;
  CAPACITY_RETRY.delaysMs = [20];
  restores.push(() => { LIMIT_RESUME.marginMs = marginMs; CAPACITY_RETRY.delaysMs = delaysMs; });
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 1500 } });
  await waitFor(() => pc.core.threads.resumes.planned(id));
  await attempt.promise;
  const admitted = pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`)!.turn_id;
  const readsBefore = read.mock.calls.length;
  // As an account check that finds another login saves it.
  if (mode === 'login changed') noteLogin(pc.core, loggedIn, { ...loggedIn, identity: 'second@example.test' });
  finishAttempt.resolve({ status: 'error', sessionId: null, usage: null, error: 'capacity', refusal: { kind: 'capacity' } });
  await waitFor(() => settled(pc, admitted), 5_000);
  const actual = { launches, status: pc.core.journal.getTurn(admitted)?.status, basis: pc.core.journal.getTurn(admitted)?.execution?.quotaBasis, reads: read.mock.calls.length - readsBefore };
  if (mode === 'login unchanged') expect(actual).toEqual({ launches: 3, status: 'done', basis: 'reset', reads: 0 });
  else expect(actual).toEqual({ launches: 2, status: 'error', basis: 'reset', reads: 1 });
}, 15_000);

test.each(['route unchanged', 'route changed'] as const)('a capacity retry of a quota resume after its launch: %s', async mode => {
  const { held } = answering();
  const reads: string[] = [];
  const gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (!path.endsWith('/v1/quotas')) return new Response(null, { status: 404 });
    const pool = path.startsWith('/pool-b/') ? 'B' : 'A';
    reads.push(pool);
    return Response.json({ object: 'quotas', updated_at: new Date().toISOString(), providers: [{ provider: 'claude', display: 'accounts', entries: [{
      id: pool, label: pool, accounts: 1, status: 'ready', error: null, updated_at: new Date().toISOString(),
      windows: [{ id: 'five-hour', label: '5 hours', used_percent: pool === 'B' ? 100 : 20, reset_at: new Date(Date.now() + 3_600_000).toISOString() }], credits: [],
    }] }] });
  } });
  restores.push(() => gateway.stop(true));
  const pc = await startTestCore();
  cores.push(pc);
  const owner = await pc.connect();
  const project = await owner.call('projects.add', { path: pc.dataDir, name: 'Retry fixture' });
  const provider = pc.core.providers.require('claude');
  const model = 'claude-sonnet-5';
  provider.models = [{ id: model, name: 'Scripted Claude', default: true }];
  const summary = pc.core.providers.summary.bind(pc.core.providers);
  spyOn(pc.core.providers, 'summary').mockImplementation(id => {
    const row = summary(id);
    return id === 'claude' && row ? { ...row, enabled: true, available: true } : row;
  });
  const account = pc.core.accounts.add({ providerId: 'claude', label: 'Fixture' });
  const loggedIn = { ...account, status: 'ok' as const, identity: 'fixture@example.test' };
  pc.core.journal.putAccount(loggedIn);
  pc.core.bus.emit('accounts.updated', loggedIn);
  const { getDriver } = await import('../src/drivers/index.ts');
  const { CAPACITY_RETRY } = await import('../src/threads/turn-attempts.ts');
  const echo = getDriver('echo');
  const launches: string[] = [];
  const attempt = Promise.withResolvers<void>();
  const finishAttempt = Promise.withResolvers<TurnResult>();
  restores.push(setDriver('claude-sdk', { protocol: 'claude-sdk', startTurn(ctx) {
    launches.push(ctx.accountEnv?.ANTHROPIC_BASE_URL ? new URL(ctx.accountEnv.ANTHROPIC_BASE_URL).pathname : 'native');
    if (launches.length === 2) {
      attempt.resolve();
      return { done: finishAttempt.promise, stop() { finishAttempt.resolve({ status: 'stopped', sessionId: null, usage: null }); } };
    }
    return echo.startTurn(ctx);
  } }));
  const origin = `http://127.0.0.1:${gateway.port}`;
  const configure = (path: string) => owner.call('subscriptionProxy.configure', {
    subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: origin + path, dashboardUrl: origin + '/admin' }, key: 'fixture-key',
  });
  await configure('/pool-a');
  const { id } = await owner.call('threads.create', { projectId: project.id, providerId: 'claude', accountId: account.id, model });
  await owner.call('turns.start', { threadId: id, prompt: 'HOLD-ON' });
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  const { marginMs } = LIMIT_RESUME;
  const { delaysMs } = CAPACITY_RETRY;
  LIMIT_RESUME.marginMs = 0;
  CAPACITY_RETRY.delaysMs = [20];
  restores.push(() => { LIMIT_RESUME.marginMs = marginMs; CAPACITY_RETRY.delaysMs = delaysMs; });
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 1500 } });
  await waitFor(() => pc.core.threads.resumes.planned(id));
  await attempt.promise;
  const admitted = pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`)!.turn_id;
  const readsBefore = reads.length;
  let starts = 0;
  const off = pc.core.bus.onAny((name, payload) => { if (name === 'turn.started' && (payload as Turn).id === admitted) starts += 1; });
  restores.push(off);
  if (mode === 'route changed') await configure('/pool-b');
  const usage = { inputTokens: 42, outputTokens: 7, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null };
  finishAttempt.resolve({ status: 'error', sessionId: null, usage, error: 'capacity', refusal: { kind: 'capacity' } });
  await waitFor(() => settled(pc, admitted), 5_000);
  const actual = { launches, status: pc.core.journal.getTurn(admitted)?.status, starts, reads: reads.slice(readsBefore), turns: pc.core.journal.listTurns(id).length };
  if (mode === 'route unchanged') expect(actual).toEqual({ launches: ['/pool-a', '/pool-a', '/pool-a'], status: 'done', starts: 0, reads: [], turns: 2 });
  else expect(actual).toEqual({ launches: ['/pool-a', '/pool-a'], status: 'error', starts: 0, reads: ['B'], turns: 2 });
  expect(pc.core.journal.getTurn(admitted)?.usage).toEqual(expect.objectContaining(usage));
}, 15_000);

// An admitted remote child too old to go back in line is stopped as before, its result owed in that write: a failed first send goes once after a restart.
test('an aged admitted remote child keeps its result owed across a failed send and a restart', async () => {
  const s = await admittedResume();
  const saved = s.pc.core.journal.getTurn(s.admitted)!;
  s.pc.core.journal.putTurn({ ...saved, queuedAt: Date.now() - 3_600_001 });
  const { RemoteDelegation } = await import('../src/delegation/remote.ts');
  const letter = RemoteDelegation.prototype.letter;
  let attempts = 0;
  const fail = spyOn(RemoteDelegation.prototype, 'letter').mockImplementation(function (this: InstanceType<typeof RemoteDelegation>, childId, mail) {
    if (mail.requestId === `result:${s.admitted}`) { attempts++; throw new Error('injected outbox write failure'); }
    return letter.call(this, childId, mail);
  });
  restores.push(() => fail.mockRestore());
  s.pc.core.journal.close();
  const next = await restartCore(s.pc);
  await waitFor(() => settled(next, s.admitted));
  await waitFor(() => attempts > 0, 3_000).catch(() => undefined);
  const owed = next.core.journal.getSetting(`delegation-composer-result:${s.admitted}`) === true;
  const before = s.received();
  fail.mockRestore();
  const recovered = await restartCore(next);
  await waitFor(() => s.received() > 0, 3_000).catch(() => undefined);
  await Bun.sleep(200);
  expect({ status: recovered.core.journal.getTurn(s.admitted)?.status, sameReceipt: s.receipt(recovered) === s.admitted, dispatched: s.dispatched(), owed, before, after: s.received() })
    .toEqual({ status: 'stopped', sameReceipt: true, dispatched: 0, owed: true, before: 0, after: 1 });
}, 20_000);

// A quota continuation admitted under a restart_ receipt keeps its quota origin, so a second crash requeues it as the same turn.
test('a local child survives a crash after a restart continuation is admitted', async () => {
  const { held, prompts } = answering(true);
  const pc = await startTestCore();
  cores.push(pc);
  const owner = await pc.connect();
  const { threadId } = await echoThread(pc, owner);
  let out = '', err = '';
  await runCli(['delegate', 'spawn', 'Review HOLD-ON', '--json'], { out: s => { out += s; }, err: s => { err += s; },
    env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: pc.url, BOITE_AGENT_TOKEN: pc.core.agents.tokenFor(threadId) }, cwd: pc.dataDir });
  expect(err).toBe('');
  const id = (JSON.parse(out) as DelegatedAgent).thread.id;
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
  await waitFor(() => pc.core.threads.resumes.planned(id));
  const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
  const reads = spyOn(LimitResumes.prototype, 'roomOn').mockResolvedValue({});
  restores.push(() => reads.mockRestore());
  await owner.call('threads.update', { threadId: id, accountId: account.id });
  await waitFor(() => held.has(id));
  const cut = pc.core.journal.lastTurn(id)!;
  expect(cut).toMatchObject({ status: 'running', execution: { quotaResume: true } });
  expect(pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`)?.turn_id).toBe(cut.id);
  await pc.core.threads.handoff.begin(0);
  expect(pc.core.journal.getTurn(cut.id)?.status).toBe('stopped');
  const { CodeCheckpoints } = await import('../src/threads/code-checkpoints.ts');
  const reached = Promise.withResolvers<string>();
  const checkpoint = spyOn(CodeCheckpoints.prototype, 'begin').mockImplementation((thread, turnId) => {
    if (thread.id !== id) return;
    reached.resolve(turnId);
    return new Promise(() => {});
  });
  restores.push(() => checkpoint.mockRestore());
  const next = await restartCore(pc);
  const admitted = await reached.promise;
  const receipt = (h: TestCore) => h.core.journal.turnRequest(id, `restart_${cut.id}`)?.turn_id ?? null;
  expect(receipt(next)).toBe(admitted);
  expect(next.core.journal.getTurn(admitted)).toMatchObject({ status: 'queued', startedAt: null, execution: { quotaResume: true } });
  checkpoint.mockRestore();
  next.core.journal.close();
  const recovered = await restartCore(next);
  await waitFor(() => settled(recovered, admitted));
  const turn = recovered.core.journal.getTurn(admitted)!;
  expect({ status: turn.status, started: turn.startedAt !== null, sameReceipt: receipt(recovered) === admitted, dispatches: prompts.get(id)?.length ?? 0, paused: recovered.core.delegation.config(threadId).paused })
    .toEqual({ status: 'done', started: true, sameReceipt: true, dispatches: 3, paused: false });
}, 20_000);

// An ordinary thread switched while the turn that hits the limit still runs: the new selection is checked, not the old reset waited for.
test('an owner account switch before the limit settles is picked up by an ordinary thread', async () => {
  const { held, prompts } = answering();
  const pc = await startTestCore();
  cores.push(pc);
  const owner = await pc.connect();
  const { threadId } = await echoThread(pc, owner);
  await owner.call('turns.start', { threadId, prompt: 'HOLD-ON' });
  await waitFor(() => held.has(threadId));
  const failed = pc.core.journal.lastTurn(threadId)!;
  const switched = pc.core.accounts.add({ providerId: 'echo', label: 'New' });
  const check = spyOn(LimitResumes.prototype, 'roomOn').mockResolvedValue({});
  restores.push(() => check.mockRestore());
  expect((await owner.call('threads.update', { threadId, accountId: switched.id })).accountId).toBe(switched.id);
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  restores.push(() => { LIMIT_RESUME.marginMs = marginMs; });
  held.get(threadId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 60_000 } });
  await waitFor(() => pc.core.journal.getTurn(failed.id)?.status === 'error');
  const receipt = () => pc.core.journal.turnRequest(threadId, `limit-resume_${failed.id}`);
  await waitFor(() => receipt() !== null, 5_000);
  await waitFor(() => settled(pc, receipt()!.turn_id));
  expect({ checks: check.mock.calls.length, launches: prompts.get(threadId)!.length, account: pc.core.journal.getTurn(receipt()!.turn_id)?.execution?.accountId })
    .toEqual({ checks: 1, launches: 2, account: switched.id });
}, 10_000);
