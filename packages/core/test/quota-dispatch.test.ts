import { afterEach, expect, spyOn, test } from 'bun:test';
import { mkdirSync } from 'node:fs';
import { basename, join } from 'node:path';
import type { DelegatedAgent } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import { LIMIT_RESUME, LimitResumes } from '../src/threads/limit-resume.ts';
import { holdAccountTurns, startTestCore, waitFor, echoThread, type TestCore } from './harness.ts';

/* The last guard before a subagent's admitted usage-limit resume reaches its agent: a parent here, the child on another machine of the group. */

const cores: TestCore[] = [];
const restores: (() => void)[] = [];
afterEach(async () => { for (const h of cores.splice(0)) await h.stop(); for (const restore of restores.splice(0)) restore(); });

/** An echo driver that records every prompt; a prompt with HOLD-ON waits until released. */
function answering() {
  const prompts = new Map<string, string[]>();
  const held = new Map<string, (result?: TurnResult) => void>();
  restores.push(setDriver('echo', { protocol: 'echo', startTurn(ctx: TurnContext) {
    prompts.set(ctx.thread.id, [...(prompts.get(ctx.thread.id) ?? []), ctx.prompt]);
    const answer = () => {
      const id = ctx.emit.startMessage('assistant');
      ctx.emit.part(id, 0, { type: 'text', text: `Done in ${basename(ctx.thread.cwd)}` });
      ctx.emit.complete(id, 'complete');
    };
    const done: TurnResult = { status: 'done', sessionId: `session:${ctx.thread.id}`, usage: null };
    if (!ctx.prompt.includes('HOLD-ON') || prompts.get(ctx.thread.id)!.length > 1) { answer(); return { done: Promise.resolve(done), stop() {} }; }
    const finished = Promise.withResolvers<TurnResult>();
    held.set(ctx.thread.id, result => { held.delete(ctx.thread.id); answer(); finished.resolve(result ?? done); });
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
  const pc = await startTestCore();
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
  const pc = await startTestCore();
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
 */
async function resetResume() {
  const { held, prompts } = answering();
  const desk = await startTestCore();
  const pc = await startTestCore();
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
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 300 } });
  const receipt = (on: TestCore = pc) => on.core.journal.turnRequest(id, `limit-resume_${failed.id}`)?.turn_id ?? null;
  await waitFor(() => receipt() !== null, 5_000);
  const dispatched = () => (prompts.get(id) ?? []).length - 1;
  return { desk, pc, threadId, id, admitted: receipt()!, receipt, release, dispatched };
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
