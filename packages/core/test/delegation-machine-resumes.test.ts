import { afterEach, expect, spyOn, test } from 'bun:test';
import { LIMIT_SWITCH_NO_QUOTA } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { Delegation } from '../src/delegation.ts';
import { PARENT_REFUSED_RESUME } from '../src/delegation/quota-resume.ts';
import { LIMIT_RESUME, LimitResumes } from '../src/threads/limit-resume.ts';
import { delivered, holdAccountTurns, startTestCore, waitFor, type TestCore } from './harness.ts';
import { answering, cores, REMOTE_QUOTA_RESET_MS, setup, stopMachines } from './delegation-machine-fixture.ts';

/* A subagent on another machine that its usage limit or a restart cut, and what continues it. */

afterEach(stopMachines);

// Keep the retry visible until the parent has observed it or sent Stop.
// Only the timing changes. The real parent still decides whether to resume.
function holdResumeRequest(pc: TestCore) {
  const gate = Promise.withResolvers<void>();
  const resume = { requestedAt: null as number | null, release: gate.resolve };
  const ask = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = (async (peer, operation, payload) => {
    if (operation === 'delegation.resume') {
      resume.requestedAt ??= Date.now();
      await gate.promise;
    }
    return ask(peer, operation, payload);
  }) as typeof pc.core.coordination.request;
  return resume;
}

test('a remote child stays busy at a usage limit and delivers one result after the reset', async () => {
  const { held, prompts } = answering();
  const { desk, pc, owner, threadId, spawn } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const resume = holdResumeRequest(pc);
  LIMIT_RESUME.marginMs = 0;
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    const resetsAt = Date.now() + 1200;
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt } });
    // Observe the retry even when the reset arrives before the desk checks it.
    await waitFor(() => resume.requestedAt !== null
      && desk.core.delegation.remote.members(threadId)[0]?.thread.retry?.resetsAt === resetsAt);
    expect(resume.requestedAt).toBeGreaterThanOrEqual(resetsAt);
    expect(desk.core.delegation.remote.busy(threadId)).toBe(true);
    const params = { threadId, agentId, timeoutMs: 5000 };
    expect(await owner.call('delegation.wait', { ...params, timeoutMs: 0 })).toMatchObject({ state: 'waiting_for_children', agents: [{ result: null }] });
    const result = owner.call('delegation.wait', params);
    resume.release();
    await waitFor(() => held.has(agentId));
    expect(prompts.get(agentId)).toHaveLength(2);
    held.get(agentId)!();
    expect(await result).toMatchObject({ state: 'result_available', agents: [{ result: 'Done in notes' }] });
    const letters = () => desk.core.delegation.get(threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result');
    await waitFor(() => letters().length > 0);
    expect(letters()).toHaveLength(1);
    expect(letters()[0]!.text).toContain('Done in notes');
  } finally { resume.release(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, any agent list announced during the parent's confirmation made the planner read the quota, and an agent with no quota reader never resumed.
test('a remote child resumes on its reset when the agent list changes during the parent\'s confirmation', async () => {
  const { held, prompts } = answering();
  const { desk, pc, threadId, spawn } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const resume = holdResumeRequest(pc);
  LIMIT_RESUME.marginMs = 0;
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + REMOTE_QUOTA_RESET_MS } });
    await waitFor(() => resume.requestedAt !== null && desk.core.delegation.remote.members(threadId)[0]?.thread.retry !== undefined);
    pc.core.bus.emit('providers.updated', pc.core.providers.list());
    resume.release();
    const refusal = () => pc.core.threads.resumes.entry(agentId)?.recovery?.detail;
    await waitFor(() => held.has(agentId) || refusal() !== undefined);
    expect({ prompts: prompts.get(agentId)!.length, refusal: refusal() }).toEqual({ prompts: 2, refusal: undefined });
    held.get(agentId)!();
  } finally { resume.release(); LIMIT_RESUME.marginMs = marginMs; }
});

test('a remote child does not resume while its parent\'s Stop is in transit', async () => {
  const { held, prompts } = answering();
  const { desk, pc, owner, threadId, spawn } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const resume = holdResumeRequest(pc);
  LIMIT_RESUME.marginMs = 0;
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    const resetsAt = Date.now() + 1200;
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt } });
    await waitFor(() => desk.core.delegation.remote.members(threadId)[0]?.thread.retry?.resetsAt === resetsAt);
    const request = desk.core.coordination.request.bind(desk.core.coordination);
    desk.core.coordination.request = ((peer, operation, payload) => operation === 'delegation.stop' ? Promise.reject(new Error('Stop delayed'))
      : request(peer, operation, payload)) as typeof desk.core.coordination.request;
    expect(await owner.call('delegation.stop', { threadId, agentId })).toEqual({ stopped: 0, pending: 1 });
    resume.release();
    await waitFor(() => !pc.core.threads.resumes.planned(agentId));
    expect(Date.now()).toBeGreaterThanOrEqual(resetsAt);
    expect(prompts.get(agentId)).toHaveLength(1);
    expect(pc.core.journal.lastTurn(agentId)?.status).toBe('error');
  } finally { resume.release(); LIMIT_RESUME.marginMs = marginMs; }
});

test('a switched remote child reads its quota again after the parent confirms, under the login signed in then', async () => {
  const { held, prompts } = answering();
  const { pc, pcOwner, spawn } = await setup();
  const requested = Promise.withResolvers<void>(), release = Promise.withResolvers<void>();
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
    await waitFor(() => pc.core.threads.resumes.planned(agentId));
    const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
    const signIn = (identity: string) => {
      const next = { ...pc.core.accounts.require(account.id), identity };
      pc.core.journal.putAccount(next);
      pc.core.bus.emit('accounts.updated', next);
    };
    signIn('old@example.com');
    // The old login has room, the one signed in during the parent's confirmation has none.
    const reads: (string | null)[] = [];
    pc.core.quotas.readCurrent = async accountId => {
      const identity = pc.core.accounts.require(accountId).identity;
      reads.push(identity);
      return { accountId, providerId: 'echo', providerName: 'Echo', label: 'Switched', enabled: true, status: 'ready', checkedAt: Date.now(), error: null,
        windows: [{ id: 'primary', label: '5 hours', usedPercent: identity === 'old@example.com' ? 10 : 100, resetsAt: Date.now() + 60_000 }] };
    };
    const request = pc.core.coordination.request.bind(pc.core.coordination);
    pc.core.coordination.request = (async (peer, operation, payload) => {
      if (operation !== 'delegation.resume') return request(peer, operation, payload);
      requested.resolve();
      await release.promise;
      return request(peer, operation, payload);
    }) as typeof pc.core.coordination.request;
    await pcOwner.call('threads.update', { threadId: agentId, accountId: account.id });
    await requested.promise;
    signIn('new@example.com');
    release.resolve();
    await waitFor(() => !pc.core.threads.resumes.planned(agentId));
    expect(reads).toEqual(['old@example.com', 'new@example.com']);
    expect(prompts.get(agentId)).toHaveLength(1);
    expect(pc.core.threads.resumes.entry(agentId)?.recovery?.detail).toBe(LIMIT_SWITCH_NO_QUOTA);
  } finally { release.resolve(); }
});

test.each(['delivered', 'removed', 'archived after removal', 'rejoined'] as const)('a remote quota resume in transit receives a confirmed Stop only when delivered (%s)', async outcome => {
  const { held, prompts } = answering();
  const { desk, pc, owner, threadId, spawn, pcId } = await setup();
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  const requested = Promise.withResolvers<void>(), permitted = Promise.withResolvers<unknown>(), release = Promise.withResolvers<void>();
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    const request = pc.core.coordination.request.bind(pc.core.coordination);
    pc.core.coordination.request = (async (peer, operation, payload) => {
      if (operation !== 'delegation.resume') return request(peer, operation, payload);
      requested.resolve();
      if (outcome === 'rejoined') await release.promise;
      const response = await request(peer, operation, payload);
      permitted.resolve(response);
      if (outcome !== 'rejoined') await release.promise;
      return response;
    }) as typeof pc.core.coordination.request;
    const resetsAt = Date.now() + 800;
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt } });
    if (outcome === 'rejoined') {
      // Asked nothing yet, the parent knows the resume only from the child's report of its retry: its Stop waits for one it knows of.
      await requested.promise;
      await waitFor(() => desk.core.delegation.remote.members(threadId)[0]?.thread.retry?.resetsAt === resetsAt);
    } else expect(await permitted.promise).toEqual({ allowed: true });
    if (outcome !== 'delivered') {
      const send = desk.core.coordination.request.bind(desk.core.coordination);
      desk.core.coordination.request = ((peer, operation, payload) => operation === 'group.sync' || operation === 'delegation.stop'
        ? Promise.reject(new Error('Member is unreachable')) : send(peer, operation, payload)) as typeof desk.core.coordination.request;
      desk.core.group.remove(pcId);
      if (outcome === 'rejoined') {
        expect(await owner.call('delegation.stop', { threadId, agentId })).toEqual({ stopped: 0, pending: 1 });
        expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(0);
        await pc.core.group.leave();
        desk.core.coordination.request = send;
        await pc.core.group.join((await desk.core.group.invite()).invite);
        release.resolve();
        expect(await permitted.promise).toEqual({ allowed: false });
        await waitFor(() => !pc.core.threads.resumes.planned(agentId));
        expect(prompts.get(agentId)).toHaveLength(1);
        return;
      }
      if (outcome === 'removed') {
        expect(await owner.call('delegation.stop', { threadId, agentId })).toEqual({ stopped: 0, pending: 1 });
        expect(await owner.call('turns.stop', { threadId })).toEqual({ stopped: false, pending: 1 });

        await owner.call('turns.start', { threadId, prompt: 'Review the glossary HOLD-ON' });
        await waitFor(() => held.has(threadId));
        let out = '', err = '';
        const code = await runCli(['thread', 'stop', threadId, '--core', desk.url], {
          out: text => { out += text; }, err: text => { err += text; },
          env: { BOITE_TOKEN: desk.token }, cwd: desk.dataDir,
        });
        expect({ code, err, lines: out.trim().split('\n') }).toEqual({
          code: 0, err: '', lines: ['stopped: yes', 'stops awaiting another machine: 1'],
        });
      } else {
        const archive = () => owner.call('threads.archive', { threadId, archived: true });
        expect(await archive()).toMatchObject({ archived: true, pendingRemoteStops: 1 });
        expect(await archive()).toMatchObject({ archived: true, pendingRemoteStops: 1 });
      }
      expect(pc.core.threads.resumes.planned(agentId)).toBe(true);
      return;
    }
    expect(await owner.call('delegation.stop', { threadId, agentId })).toEqual({ stopped: 1 });
    expect(pc.core.threads.resumes.planned(agentId)).toBe(false);
    release.resolve();
    expect((await owner.call('delegation.wait', { threadId, agentId })).state).toBe('result_available');
    expect(prompts.get(agentId)).toHaveLength(1);
  } finally { release.resolve(); LIMIT_RESUME.marginMs = marginMs; }
});

// The planner's resume of a remote child asks its parent first: a restart's continuation of that resume does too, on
// the seat it ran on as on another. Before, it went at once, past a Stop the parent still had on its way.
test.each(['stopped', 'approved', 'approved after a new agent list'] as const)('a restart continues a remote child\'s cut quota resume only once its parent confirms it (%s)', async outcome => {
  const { held, prompts } = answering();
  const { desk, pc, owner, threadId, spawnResumingChild, pcId } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const confirmation = Promise.withResolvers<void>();
  LIMIT_RESUME.marginMs = 0;
  try {
    const { agentId, cut } = await spawnResumingChild(held, prompts);
    expect(pc.core.journal.turnRequest(agentId, `limit-resume_${pc.core.journal.listTurns(agentId)[0]!.id}`)?.turn_id).toBe(cut.id);
    if (outcome === 'stopped') {
      // The parent's Stop of the child waits in its outbox, not yet applied there.
      const request = desk.core.coordination.request.bind(desk.core.coordination);
      desk.core.coordination.request = ((peer, operation, payload) => operation === 'delegation.stop' ? Promise.reject(new Error('Stop delayed'))
        : request(peer, operation, payload)) as typeof desk.core.coordination.request;
      expect(await owner.call('delegation.stop', { threadId, agentId })).toEqual({ stopped: 0, pending: 1 });
    }
    await pc.core.threads.handoff.begin(0);
    expect(pc.core.journal.getTurn(cut.id)?.status).toBe('stopped');
    const peer = desk.core.delegation.remote.peer.bind(desk.core.delegation.remote);
    const confirmations = spyOn(desk.core.delegation.remote, 'peer').mockImplementation(async (member, operation, payload) => {
      if (outcome !== 'approved' && operation === 'delegation.resume') await confirmation.promise;
      return peer(member, operation, payload);
    });
    const asked = () => confirmations.mock.calls.filter(([, operation]) => operation === 'delegation.resume').length;
    await pc.server.stop();
    await pc.core.close();
    const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    const receipt = () => next.core.journal.turnRequest(agentId, `restart_${cut.id}`);
    if (outcome === 'approved') {
      await waitFor(() => receipt() !== null && held.has(agentId), 5_000);
      // Asked at admission, then again by its launch guard once its file checkpoint waited.
      expect({ asked: asked(), prompts: prompts.get(agentId)!.length, turns: next.core.journal.listTurns(agentId).length }).toEqual({ asked: 2, prompts: 3, turns: 3 });
      held.get(agentId)!();
      return;
    }
    if (outcome === 'approved after a new agent list') {
      // The agent has no quota reader: its reset stays the proof under the new list, and nothing reads a room it cannot give.
      await waitFor(() => asked() === 1);
      next.core.bus.emit('providers.updated', next.core.providers.list());
      confirmation.resolve();
      await waitFor(() => next.core.threads.resumes.entry(agentId)?.recovery !== undefined || receipt() !== null, 5_000);
      expect({ receipt: receipt() !== null, refusal: next.core.threads.resumes.entry(agentId)?.recovery?.detail }).toEqual({ receipt: true, refusal: undefined });
      await waitFor(() => prompts.get(agentId)!.length === 3);
      held.get(agentId)!();
      return;
    }
    const remoteState = () => desk.core.delegation.remote.child(threadId, agentId)?.state;
    await waitFor(() => asked() === 1 && remoteState()?.restarting === true);
    // Let startup send its state while confirmation is still pending.
    await waitFor(() => next.core.delegation.remote.waiting(desk.core.coordination.card().coreId).reports === 0);
    confirmation.resolve();
    await waitFor(() => next.core.threads.resumes.entry(agentId)?.recovery !== undefined || receipt() !== null, 5_000);
    await Bun.sleep(100);
    expect({ pendingStop: desk.core.delegation.remote.waiting(pcId).stops, receipt: receipt() !== null, asked: asked(), dispatched: prompts.get(agentId)!.length - 2 })
      .toEqual({ pendingStop: 1, receipt: false, asked: 1, dispatched: 0 });
    await waitFor(() => remoteState()?.lastTurn?.id === cut.id && remoteState()?.restarting !== true);
  } finally { confirmation.resolve(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, a targeted Stop of a remote child whose cut the general handoff carried ended that wait but never sent its parent the stopped turn.
test('a targeted Stop of a remote child while its handoff continuation waits for the parent sends the stopped result once', async () => {
  const { held, prompts } = answering();
  const { desk, pc, owner, threadId, spawnResumingChild, pcId } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const confirmation = Promise.withResolvers<void>();
  LIMIT_RESUME.marginMs = 0;
  try {
    const { agentId, cut } = await spawnResumingChild(held, prompts);
    await pc.core.threads.handoff.begin(0);
    expect(pc.core.journal.getTurn(cut.id)?.status).toBe('stopped');
    const peer = desk.core.delegation.remote.peer.bind(desk.core.delegation.remote);
    const confirmations = spyOn(desk.core.delegation.remote, 'peer').mockImplementation(async (member, operation, payload) => {
      if (operation === 'delegation.resume') await confirmation.promise;
      return peer(member, operation, payload);
    });
    await pc.server.stop();
    await pc.core.close();
    const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    const letter = spyOn(next.core.delegation.remote, 'letter');
    const sentResults = () => letter.mock.calls.filter(([, sent]) => sent.origin === 'result').length;
    await waitFor(() => confirmations.mock.calls.some(([, operation]) => operation === 'delegation.resume'), 5_000);
    const carried = { general: next.core.threads.handoff.inheritedTurns().get(cut.id) ?? null, cuts: next.core.journal.getSetting('delegation-restart-cut') ?? null };
    const stopped = await owner.call('delegation.stop', { threadId, agentId });
    await waitFor(() => desk.core.delegation.remote.waiting(pcId).stops === 0);
    confirmation.resolve();
    await Bun.sleep(500);
    expect({ carried, stopped, receipt: next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, dispatched: prompts.get(agentId)!.length - 2, sentResults: sentResults() })
      .toEqual({ carried: { general: 'running', cuts: null }, stopped: { stopped: 1 }, receipt: false, dispatched: 0, sentResults: 1 });
    const received = () => desk.core.delegation.get(threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result');
    await waitFor(() => received().length > 0);
    expect(received()).toHaveLength(1);
    expect(received()[0]!.text).toContain('stopped');
  } finally { confirmation.resolve(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, the child machine's own Stop cleared the handoff first, so the stopped cut owed its parent nothing; with that clearing failing, nothing committed at all.
test.each(['cleared', 'its handoff clearing fails'] as const)('a Stop on the child\'s own machine of a remote child whose cut the handoff carries commits its result first (%s)', async outcome => {
  const { held, prompts } = answering();
  const { desk, pc, threadId, spawnResumingChild } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const confirmation = Promise.withResolvers<void>();
  LIMIT_RESUME.marginMs = 0;
  try {
    const { agentId, cut } = await spawnResumingChild(held, prompts);
    await pc.core.threads.handoff.begin(0);
    const peer = desk.core.delegation.remote.peer.bind(desk.core.delegation.remote);
    const confirmations = spyOn(desk.core.delegation.remote, 'peer').mockImplementation(async (member, operation, payload) => {
      if (operation === 'delegation.resume') await confirmation.promise;
      return peer(member, operation, payload);
    });
    await pc.server.stop();
    await pc.core.close();
    let next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    await waitFor(() => confirmations.mock.calls.some(([, operation]) => operation === 'delegation.resume'), 5_000);
    const journal = next.core.journal;
    const clear = journal.deleteSetting.bind(journal);
    if (outcome === 'its handoff clearing fails') journal.deleteSetting = ((key: string) => {
      if (key === 'restart-handoff') throw new Error('injected handoff clearing failure');
      return clear(key);
    }) as typeof journal.deleteSetting;
    const childOwner = await next.connect();
    const letter = spyOn(next.core.delegation.remote, 'letter');
    const stopped = await childOwner.call('turns.stop', { threadId: agentId }).catch(() => 'failed');
    const committed = { marker: journal.stopRequested(cut.id), owedOrSent: journal.getSetting(`delegation-composer-result:${cut.id}`) !== undefined || letter.mock.calls.some(([, sent]) => sent.origin === 'result') };
    const received = () => desk.core.delegation.get(threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result');
    // Settled in this core, with the parent's answer still pending and no restart.
    await waitFor(() => received().length > 0 && !desk.core.delegation.remote.busy(threadId), 5_000).catch(() => undefined);
    const settled = { received: received().length, busy: desk.core.delegation.remote.busy(threadId), owed: journal.getSetting(`delegation-composer-result:${cut.id}`) !== undefined };
    journal.deleteSetting = clear;
    // Neither a later restart nor the parent's late answer adds a result or a continuation.
    await next.server.stop();
    await next.core.close();
    next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    confirmation.resolve();
    await Bun.sleep(500);
    expect({ stopped, committed, settled, receipt: next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, dispatched: prompts.get(agentId)!.length - 2, received: received().length })
      .toEqual({ stopped: { stopped: true }, committed: { marker: true, owedOrSent: true }, settled: { received: 1, busy: false, owed: false }, receipt: false, dispatched: 0, received: 1 });
  } finally { confirmation.resolve(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, a Stop that committed on a queued continuation but failed before releasing it left that turn in the scheduler, which then ran it.
test('a committed Stop of a queued remote continuation keeps it from running after its queue release failed', async () => {
  const { held, prompts } = answering();
  const { desk, pc, threadId, spawnResumingChild } = await setup();
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  let block = true;
  let blocked: ReturnType<typeof spyOn> | undefined;
  try {
    const { agentId, cut } = await spawnResumingChild(held, prompts);
    await pc.core.threads.handoff.begin(0);
    const canRun = Delegation.prototype.canRun;
    blocked = spyOn(Delegation.prototype, 'canRun').mockImplementation(function (this: Delegation, id, ...rest) {
      return (id !== agentId || !block) && canRun.call(this, id, ...rest);
    });
    await pc.server.stop();
    await pc.core.close();
    const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    await waitFor(() => next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null);
    const id = next.core.journal.turnRequest(agentId, `restart_${cut.id}`)!.turn_id;
    expect(next.core.scheduler.stopTarget(agentId)).toBe(id);
    const journal = next.core.journal;
    const release = spyOn(next.core.scheduler, 'stop').mockImplementationOnce(() => { throw new Error('injected queue release failure'); });
    let failure: string | undefined;
    try { next.core.delegation.stop(agentId); } catch (error) { failure = (error as Error).message; }
    const marker = journal.stopRequested(id);
    release.mockRestore();
    block = false;
    next.core.scheduler.retry();
    const received = () => desk.core.delegation.get(threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result');
    await waitFor(() => journal.getTurn(id)?.status !== 'queued', 5_000).catch(() => undefined);
    await waitFor(() => received().length > 0, 3_000).catch(() => undefined);
    await Bun.sleep(200);
    expect({ failure, marker, status: journal.getTurn(id)?.status, dispatched: prompts.get(agentId)!.length - 2, received: received().length })
      .toEqual({ failure: 'injected queue release failure', marker: true, status: 'stopped', dispatched: 0, received: 1 });
  } finally { blocked?.mockRestore(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, the settlement of a Stop made during the restart grace dropped its marker after the handoff write failed: delegation cut the turn again and the next core continued it.
test('a Stop by exact ID of a remote child during the restart grace holds when its handoff write fails', async () => {
  const settle = Promise.withResolvers<void>();
  const { held, prompts } = answering(() => settle.promise);
  const { desk, pc, pcOwner, threadId, spawn } = await setup();
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    const running = pc.core.journal.listTurns(agentId)[0]!;
    const handoff = pc.core.threads.handoff.begin(60_000);
    await waitFor(() => !held.has(agentId));
    const journal = pc.core.journal;
    const save = journal.setSetting.bind(journal);
    journal.setSetting = ((key: string, value: unknown) => {
      if (key === 'restart-handoff') throw new Error('injected handoff write failure');
      return save(key, value);
    }) as typeof journal.setSetting;
    const stopped = await pcOwner.call('turns.stop', { threadId: agentId, expectedTurnId: running.id }).catch(() => 'failed');
    journal.setSetting = save;
    settle.resolve();
    await handoff;
    const received = () => desk.core.delegation.get(threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result');
    await waitFor(() => received().length > 0, 5_000).catch(() => undefined);
    const settled = { status: journal.getTurn(running.id)?.status, received: received().length };
    await pc.server.stop();
    await pc.core.close();
    const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    await Bun.sleep(500);
    expect({ stopped, settled, receipt: next.core.journal.turnRequest(agentId, `restart_${running.id}`) !== null, prompts: prompts.get(agentId)!.length, received: received().length })
      .toEqual({ stopped: { stopped: true }, settled: { status: 'stopped', received: 1 }, receipt: false, prompts: 1, received: 1 });
  } finally { settle.resolve(); }
});

// Before, the parent confirmed a switched cut before its room read, so a Stop or a toggle during the read came too late; and a refusal of a remote cut sent its parent nothing.
test.each(['the parent stops it', 'automatic resume is turned off', 'the new account has no room'] as const)('a remote child\'s cut quota resume on a switched account settles once when, during its room read, %s', async outcome => {
  const { held, prompts } = answering();
  const { desk, pc, owner, pcOwner, threadId, spawnResumingChild } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const read = Promise.withResolvers<{ model?: string } | null>();
  const order: string[] = [];
  LIMIT_RESUME.marginMs = 0;
  let rooms: ReturnType<typeof spyOn> | undefined;
  try {
    const { agentId, cut } = await spawnResumingChild(held, prompts);
    await pc.core.threads.handoff.begin(0);
    const seat = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
    await pcOwner.call('threads.update', { threadId: agentId, accountId: seat.id });
    rooms = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => {
      order.push('read');
      const room = await read.promise;
      order.push('read done');
      return room;
    });
    const peer = desk.core.delegation.remote.peer.bind(desk.core.delegation.remote);
    spyOn(desk.core.delegation.remote, 'peer').mockImplementation(async (member, operation, payload) => {
      if (operation === 'delegation.resume') order.push('confirm');
      return peer(member, operation, payload);
    });
    await pc.server.stop();
    await pc.core.close();
    const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    await waitFor(() => order.includes('read'), 5_000);
    await Bun.sleep(100);
    if (outcome === 'the parent stops it') {
      // Only the Stop's transport waits.
      const request = desk.core.coordination.request.bind(desk.core.coordination);
      desk.core.coordination.request = ((member, operation, payload) => operation === 'delegation.stop' ? Promise.reject(new Error('Stop delayed'))
        : request(member, operation, payload)) as typeof desk.core.coordination.request;
      await owner.call('delegation.stop', { threadId, agentId });
    }
    if (outcome === 'automatic resume is turned off') await next.core.settings.set({ autoResumeLimitedThreads: false });
    read.resolve(outcome === 'the new account has no room' ? null : {});
    const received = () => desk.core.delegation.get(threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result');
    await waitFor(() => received().length > 0 || next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, 5_000).catch(() => undefined);
    await Bun.sleep(300);
    expect({ order, receipt: next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, dispatched: prompts.get(agentId)!.length - 2, received: received().length })
      .toEqual({ order: outcome === 'the parent stops it' ? ['read', 'read done', 'confirm'] : ['read', 'read done'], receipt: false, dispatched: 0, received: 1 });
  } finally { read.resolve(null); rooms?.mockRestore(); LIMIT_RESUME.marginMs = marginMs; }
});

/** A remote child's usage limit resume, cut by a restart handoff on `pc`, then moved to another seat there: the next core reads that seat's room. */
async function cutOnSwitchedSeat(s: Awaited<ReturnType<typeof setup>>, held: ReturnType<typeof answering>['held'], prompts: ReturnType<typeof answering>['prompts']) {
  const { agentId, cut } = await s.spawnResumingChild(held, prompts);
  await s.pc.core.threads.handoff.begin(0);
  const seat = s.pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
  await s.pcOwner.call('threads.update', { threadId: agentId, accountId: seat.id });
  const received = () => s.desk.core.delegation.get(s.threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result').length;
  return { agentId, cut, seat, received };
}

async function restartCore(pc: TestCore): Promise<TestCore> {
  await pc.server.stop();
  await pc.core.close();
  const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
  cores.unshift(next);
  return next;
}

// Before, the room read before the parent's confirmation stood after it even when the seat signed in again meanwhile: the continuation ran on credentials nobody read.
test('a remote child\'s cut quota resume reads its room again when its seat reconnects as the same login during the parent\'s confirmation', async () => {
  const { held, prompts } = answering();
  const s = await setup();
  const { marginMs } = LIMIT_RESUME;
  const confirmation = Promise.withResolvers<void>();
  const order: string[] = [];
  // The login read first has room; after the reconnect, the same login has none.
  const rooms: ({ model?: string } | null)[] = [{}, null];
  LIMIT_RESUME.marginMs = 0;
  let reads: ReturnType<typeof spyOn> | undefined;
  try {
    const { agentId, cut, seat, received } = await cutOnSwitchedSeat(s, held, prompts);
    reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => { order.push('read'); return rooms.shift() ?? null; });
    const peer = s.desk.core.delegation.remote.peer.bind(s.desk.core.delegation.remote);
    spyOn(s.desk.core.delegation.remote, 'peer').mockImplementation(async (member, operation, payload) => {
      if (operation === 'delegation.resume') { order.push('confirm'); await confirmation.promise; }
      return peer(member, operation, payload);
    });
    const next = await restartCore(s.pc);
    await waitFor(() => order.includes('confirm'), 5_000);
    const reconnected = next.core.accounts.require(seat.id);
    next.core.journal.putAccount(reconnected);
    next.core.bus.emit('accounts.updated', reconnected);
    confirmation.resolve();
    const receipt = () => next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null;
    await waitFor(() => received() > 0 || receipt(), 5_000).catch(() => undefined);
    await Bun.sleep(300);
    expect({ order, receipt: receipt(), dispatched: prompts.get(agentId)!.length - 2, received: received() })
      .toEqual({ order: ['read', 'confirm', 'read'], receipt: false, dispatched: 0, received: 1 });
  } finally { confirmation.resolve(); reads?.mockRestore(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, the planner read a switched child's room again after its parent confirmed and went on that reading, so a Stop the parent filed during it came too late.
test('a switched remote child whose seat reconnects during the parent\'s confirmation is read and asked again, and a Stop filed during that read refuses it', async () => {
  const { held, prompts } = answering();
  const { desk, pc, owner, pcOwner, threadId, spawn } = await setup();
  const requested = Promise.withResolvers<void>(), release = Promise.withResolvers<void>();
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
    await waitFor(() => pc.core.threads.resumes.planned(agentId));
    const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
    const signIn = () => {
      const next = { ...pc.core.accounts.require(account.id), identity: 'seat@example.com' };
      pc.core.journal.putAccount(next);
      pc.core.bus.emit('accounts.updated', next);
    };
    signIn();
    const order: string[] = [];
    let stopped: unknown;
    pc.core.quotas.readCurrent = async accountId => {
      order.push('read');
      if (order.filter(step => step === 'read').length === 2) {
        // Only the Stop's transport waits: the parent refuses a resume while it is in transit.
        const request = desk.core.coordination.request.bind(desk.core.coordination);
        desk.core.coordination.request = ((peer, operation, payload) => operation === 'delegation.stop' ? Promise.reject(new Error('Stop delayed'))
          : request(peer, operation, payload)) as typeof desk.core.coordination.request;
        stopped = await owner.call('delegation.stop', { threadId, agentId });
      }
      return { accountId, providerId: 'echo', providerName: 'Echo', label: 'Switched', enabled: true, status: 'ready', checkedAt: Date.now(), error: null,
        windows: [{ id: 'primary', label: '5 hours', usedPercent: 10, resetsAt: Date.now() + 60_000 }] };
    };
    const request = pc.core.coordination.request.bind(pc.core.coordination);
    pc.core.coordination.request = (async (peer, operation, payload) => {
      if (operation !== 'delegation.resume') return request(peer, operation, payload);
      order.push('confirm');
      if (order.filter(step => step === 'confirm').length === 1) {
        requested.resolve();
        await release.promise;
      }
      return request(peer, operation, payload);
    }) as typeof pc.core.coordination.request;
    await pcOwner.call('threads.update', { threadId: agentId, accountId: account.id });
    await requested.promise;
    // The same login signs in again while the parent answers.
    signIn();
    release.resolve();
    await waitFor(() => !pc.core.threads.resumes.planned(agentId));
    await Bun.sleep(200);
    expect({ order, stopped, dispatched: prompts.get(agentId)!.length - 1, detail: pc.core.threads.resumes.entry(agentId)?.recovery?.detail })
      .toEqual({ order: ['read', 'confirm', 'read', 'confirm'], stopped: { stopped: 0, pending: 1 }, dispatched: 0, detail: PARENT_REFUSED_RESUME });
  } finally { release.resolve(); }
});

// Before, a refused remote cut owed its parent the stopped turn before its handoff entry went: with that write failing, the next core sent the result and admitted the cut too.
test('a remote child\'s refused cut whose handoff write fails owes its parent nothing, and a later core that finds room continues it', async () => {
  const { held, prompts } = answering();
  const s = await setup();
  const { marginMs } = LIMIT_RESUME;
  const read = Promise.withResolvers<{ model?: string } | null>();
  LIMIT_RESUME.marginMs = 0;
  let reads: ReturnType<typeof spyOn> | undefined;
  try {
    const { agentId, cut, received } = await cutOnSwitchedSeat(s, held, prompts);
    reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(() => read.promise);
    let next = await restartCore(s.pc);
    await waitFor(() => reads!.mock.calls.length > 0, 5_000);
    const journal = next.core.journal;
    const clear = journal.deleteSetting.bind(journal);
    let failed = 0;
    journal.deleteSetting = ((key: string) => {
      if (key === 'restart-handoff') { failed++; throw new Error('injected handoff write failure'); }
      return clear(key);
    }) as typeof journal.deleteSetting;
    read.resolve(null);
    await waitFor(() => failed > 0, 5_000).catch(() => undefined);
    await Bun.sleep(300);
    const refused = { failed: failed > 0, owed: journal.getSetting(`delegation-composer-result:${cut.id}`) !== undefined, received: received() };
    journal.deleteSetting = clear;
    reads.mockImplementation(async () => ({}));
    next = await restartCore(next);
    const receipt = () => next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null;
    await waitFor(() => receipt() && held.has(agentId), 5_000).catch(() => undefined);
    await Bun.sleep(300);
    expect({ refused, receipt: receipt(), dispatched: prompts.get(agentId)!.length - 2, received: received() })
      .toEqual({ refused: { failed: true, owed: false, received: 0 }, receipt: true, dispatched: 1, received: 0 });
    held.get(agentId)?.();
  } finally { read.resolve(null); reads?.mockRestore(); LIMIT_RESUME.marginMs = marginMs; }
});

test('a turn the parent there started with delegate send is cut by a restart handoff and continued after it', async () => {
  const { held, prompts } = answering();
  const { desk, pc, threadId, cli, spawn } = await setup();
  const child = await spawn('Read the first page', '--project', 'notes', '--request-id', 'restart-child');
  await waitFor(() => desk.core.delegation.remote.child(threadId, child.thread.id)?.state?.result === 'Done in notes');
  expect((await cli(['delegate', 'send', child.thread.id, 'Read the next page HOLD-ON', '--request-id', 'restart-instruction'])).err).toBe('');
  await waitFor(() => held.has(child.thread.id));
  const cut = pc.core.journal.listTurns(child.thread.id)[1]!;
  expect(cut.execution?.operation).toBe('delegation');
  await pc.core.threads.handoff.begin(0);
  // Before, nothing kept it: the handoff skips sub-work, and delegation only kept local children.
  expect(pc.core.journal.getSetting('delegation-restart-cut')).toEqual([{ childId: child.thread.id, turnId: cut.id }]);
  await pc.core.delegation.remote.flush(desk.core.coordination.card().coreId);
  // flush is best effort while an earlier report is in flight, the new turn's on its timer on a slow
  // runner: wait for the report of the cut to arrive before checking the receiving machine.
  const state = () => desk.core.delegation.remote.child(threadId, child.thread.id)?.state;
  await waitFor(() => state()?.lastTurn?.id === cut.id && state()?.restarting === true);
  expect(state()).toMatchObject({ lastTurn: { id: cut.id, status: 'stopped' }, restarting: true });
  expect(pc.core.delegation.resumeAfterRestart()).toBe(1);
  await waitFor(() => pc.core.journal.listTurns(child.thread.id)[2]?.status === 'done');
  const resumed = pc.core.journal.listTurns(child.thread.id)[2]!;
  expect(resumed.execution?.operation).toBe('resume');
  expect(prompts.get(child.thread.id)!.at(-1)).toStartWith('Boite restarted');
  // Its parent hears of the turn that went on.
  await waitFor(() => desk.core.delegation.remote.child(threadId, child.thread.id)?.state?.lastTurn?.id === resumed.id);
});

test('a restart of the child\'s machine keeps the child at work for its parent until that stop is final', async () => {
  const { held } = answering();
  const { desk, pc, owner, pcOwner, threadId, pcId, deskId, spawn } = await setup();
  const child = await spawn('Read HOLD-ON', '--project', 'notes', '--request-id', 'restart-first');
  const other = await spawn('Read more HOLD-ON', '--project', 'notes', '--request-id', 'restart-second');
  await waitFor(() => held.has(child.thread.id) && held.has(other.thread.id));
  await pc.core.threads.handoff.begin(0);
  await delivered(pc.core, deskId);
  const seen = (id: string) => desk.core.delegation.remote.child(threadId, id)!;
  const agent = async (id: string) => (await owner.call('delegation.get', { threadId })).agents.find(entry => entry.thread.id === id)!;
  expect(seen(child.thread.id).state?.lastTurn?.status).toBe('stopped');
  // Before, the parent read that cut as the child's final stop, with a result to collect.
  expect(seen(child.thread.id).state?.restarting).toBe(true);
  expect(desk.core.delegation.remote.busy(threadId)).toBe(true);
  expect((await owner.call('delegation.get', { threadId })).settlement).toBe('waiting_for_children');
  expect((await agent(child.thread.id)).resultRef).toBeUndefined();
  expect(await owner.call('delegation.wait', { threadId, agentId: child.thread.id, timeoutMs: 0 })).toMatchObject({ state: 'waiting_for_children', timedOut: true });
  expect(await owner.call('delegation.wait', { threadId, timeoutMs: 0 })).toMatchObject({ state: 'waiting_for_children', timedOut: true });
  // That machine's owner stops one and the parent the other: no next core continues them, and the parent hears it at once.
  await pcOwner.call('turns.stop', { threadId: child.thread.id });
  await pc.core.delegation.remote.flush(deskId);
  await waitFor(() => seen(child.thread.id).state?.restarting === undefined);
  expect(await owner.call('delegation.wait', { threadId, agentId: child.thread.id, timeoutMs: 0 })).toMatchObject({ state: 'result_available', timedOut: false });
  expect(await owner.call('delegation.wait', { threadId, timeoutMs: 0 })).toMatchObject({ state: 'waiting_for_children', timedOut: true });
  desk.core.delegation.remote.stop(threadId, other.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  await pc.core.delegation.remote.flush(deskId);
  // An automatic report may already be in flight; the newer stop state goes in the next batch.
  await waitFor(() => [child.thread.id, other.thread.id].every(id => seen(id).state?.restarting === undefined));
  for (const id of [child.thread.id, other.thread.id]) {
    const cut = seen(id).state!.lastTurn!.id;
    expect(pc.core.threads.handoff.carries(cut)).toBe(false);
    expect(seen(id).state?.restarting).toBeUndefined();
    expect((await agent(id)).resultRef?.turnId).toBe(cut);
  }
  expect(desk.core.delegation.remote.busy(threadId)).toBe(false);
  expect((await owner.call('delegation.get', { threadId })).settlement).toBe('settled');
});

// Before, a parent away left the planner's check standing on an unchanged selection: after the seat reconnected as the same login with no room, it asked again and resumed.
test.each(['planner', 'handoff'] as const)('a remote child\'s quota resume reads its room again after its parent was away, even on the same selection (%s)', async mode => {
  const { held, prompts } = answering();
  const s = await setup();
  const { desk, pc, spawn } = s;
  const { marginMs, maxStepMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  LIMIT_RESUME.maxStepMs = 500;
  const firstAsk = Promise.withResolvers<void>();
  const order: string[] = [];
  let questions = 0;
  let reads: ReturnType<typeof spyOn> | undefined;
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const id = child.thread.id;
    await waitFor(() => held.has(id));
    const accountId = pc.core.threads.require(id).accountId;
    const identity = { ...pc.core.accounts.require(accountId), identity: 'same@example.test' };
    pc.core.journal.putAccount(identity);
    pc.core.bus.emit('accounts.updated', identity);
    const first = pc.core.journal.lastTurn(id)!;
    held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + REMOTE_QUOTA_RESET_MS } });
    let next = pc;
    let source = first;
    if (mode === 'handoff') {
      await waitFor(() => prompts.get(id)?.length === 2 && held.has(id), 5_000);
      source = pc.core.journal.lastTurn(id)!;
      await pc.core.threads.handoff.begin(0);
    }
    reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => { order.push('read'); return null; });
    const requester = mode === 'planner' ? pc.core.coordination : desk.core.coordination;
    const request = requester.request.bind(requester);
    const ask = () => {
      order.push('ask');
      if (++questions === 1) { firstAsk.resolve(); throw new Error('injected offline parent'); }
    };
    if (mode === 'planner') {
      requester.request = (async (peer, operation, payload) => {
        if (operation === 'delegation.resume') ask();
        return request(peer, operation, payload);
      }) as typeof requester.request;
    } else {
      // Make the first call fail in the child transport, where the normal startup creates the cut's check.
      const askParent = desk.core.delegation.remote.peer.bind(desk.core.delegation.remote);
      spyOn(desk.core.delegation.remote, 'peer').mockImplementation(async (member, operation, payload) => {
        if (operation === 'delegation.resume') ask();
        return askParent(member, operation, payload);
      });
      next = await restartCore(pc);
    }
    await firstAsk.promise;
    await Bun.sleep(100);
    expect(questions).toBe(1);
    const selection = next.core.threads.require(id);
    const before = next.core.threads.limitResumes.snapshot(selection);
    const afterLogin = next.core.accounts.require(accountId);
    next.core.journal.putAccount(afterLogin);
    next.core.bus.emit('accounts.updated', afterLogin);
    expect(next.core.threads.limitResumes.snapshot(selection)).not.toBe(before);
    const requestId = `${mode === 'planner' ? 'limit-resume_' : 'restart_'}${source.id}`;
    const receipt = () => next.core.journal.turnRequest(id, requestId) !== null;
    await waitFor(() => receipt() || order.includes('read') || (mode === 'handoff' && !next.core.threads.handoff.inheritedTurns().has(source.id)), 4_000);
    const observed = { order, receipt: receipt() };
    expect(observed).toEqual({ order: ['ask', 'read'], receipt: false });
  } finally { reads?.mockRestore(); Object.assign(LIMIT_RESUME, { marginMs, maxStepMs }); }
});

// Before, an admitted quota resume held in the queue ran on its seat's new reading without a check: here a same-login reconnect with no room.
test('an admitted quota resume held in the queue is checked again before it runs when its seat reconnected meanwhile', async () => {
  const { held, prompts } = answering();
  const { pc, pcOwner, spawn } = await setup();
  const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
  const id = child.thread.id;
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
  await waitFor(() => pc.core.threads.resumes.planned(id));
  const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
  const release = holdAccountTurns(pc, account.id);
  let exhausted = false;
  const observations: string[] = [];
  const reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => {
    observations.push(exhausted ? 'exhausted' : 'room');
    return exhausted ? null : {};
  });
  try {
    await pcOwner.call('threads.update', { threadId: id, accountId: account.id });
    const request = () => pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`);
    await waitFor(() => request() !== null);
    const admitted = request()!.turn_id;
    expect(pc.core.journal.getTurn(admitted)?.status).toBe('queued');
    exhausted = true;
    const afterLogin = pc.core.accounts.require(account.id);
    pc.core.journal.putAccount(afterLogin);
    pc.core.bus.emit('accounts.updated', afterLogin);
    release();
    await waitFor(() => pc.core.journal.getTurn(admitted)?.status !== 'queued');
    await Bun.sleep(125);
    const outcome = { observations, dispatched: prompts.get(id)!.length - 1, turn: pc.core.journal.getTurn(admitted)?.status };
    expect(outcome).toMatchObject({ observations: ['room', 'exhausted'], dispatched: 0 });
  } finally { release(); reads.mockRestore(); }
});

// Before, the next core read the quota and asked the parent for a cut child this machine no longer lets the group run.
test('a remote child\'s cut quota resume ends when this machine stopped letting its group start work', async () => {
  const { held, prompts } = answering();
  const s = await setup();
  const { pc, spawnResumingChild } = s;
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  try {
    const { agentId: id, cut } = await spawnResumingChild(held, prompts);
    await pc.core.threads.handoff.begin(0);
    await s.pcOwner.call('settings.set', { groupThreads: false });
    const next = await restartCore(pc);
    expect(next.core.settings.get().groupThreads).toBe(false);
    await waitFor(() => !next.core.threads.handoff.inheritedTurns().has(cut.id) || next.core.journal.turnRequest(id, `restart_${cut.id}`) !== null, 4_000);
    await Bun.sleep(125);
    const outcome = { receipt: next.core.journal.turnRequest(id, `restart_${cut.id}`) !== null, dispatched: prompts.get(id)!.length - 2 };
    expect(outcome).toEqual({ receipt: false, dispatched: 0 });
  } finally { LIMIT_RESUME.marginMs = marginMs; }
});

// Before, a seat signed out while the parent confirmed moved the resume to another account nobody read.
test('a remote child\'s quota resume never falls back to another account when its own signs out during the parent\'s confirmation', async () => {
  const { held, prompts } = answering();
  const { pc, spawn } = await setup();
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  const ask = Promise.withResolvers<void>(), reply = Promise.withResolvers<void>();
  const fallback = pc.core.accounts.add({ providerId: 'echo', label: 'Fallback' });
  const reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => ({}));
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const id = child.thread.id;
    await waitFor(() => held.has(id));
    const failed = pc.core.journal.lastTurn(id)!;
    const selected = pc.core.threads.require(id).accountId;
    expect(selected).not.toBe(fallback.id);
    const request = pc.core.coordination.request.bind(pc.core.coordination);
    pc.core.coordination.request = (async (peer, operation, payload) => {
      if (operation === 'delegation.resume') { ask.resolve(); await reply.promise; }
      return request(peer, operation, payload);
    }) as typeof pc.core.coordination.request;
    held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + REMOTE_QUOTA_RESET_MS } });
    await ask.promise;
    const invalid = { ...pc.core.accounts.require(selected), status: 'unauthenticated' as const };
    pc.core.journal.putAccount(invalid);
    pc.core.bus.emit('accounts.updated', invalid);
    reply.resolve();
    await waitFor(() => !pc.core.threads.resumes.planned(id), 4_000);
    await Bun.sleep(100);
    const admitted = pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`);
    const outcome = { checkedOriginal: reads.mock.calls.some(([t]) => t.accountId === selected), checkedFallback: reads.mock.calls.some(([t]) => t.accountId === fallback.id), receipt: admitted !== null, ranOnFallback: admitted === null ? false : pc.core.journal.getTurn(admitted.turn_id)?.execution?.accountId === fallback.id, dispatched: prompts.get(id)!.length - 1 };
    expect(outcome).toMatchObject({ checkedFallback: false, receipt: false, dispatched: 0 });
  } finally { reply.resolve(); reads.mockRestore(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, the result of a refused quota resume was sent outside the commit that removed its plan: a failed send lost it for good.
test('the result of a refused remote quota resume survives a failed send and goes once after a restart', async () => {
  const { held } = answering();
  const { desk, pc, pcOwner, threadId, spawn } = await setup();
  const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
  const id = child.thread.id;
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
  await waitFor(() => pc.core.threads.resumes.planned(id));
  const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
  const quota = spyOn(LimitResumes.prototype, 'roomOn').mockResolvedValue(null);
  const remote = pc.core.delegation.remote;
  const orig = remote.letter.bind(remote);
  let missed = false;
  const letter = spyOn(remote, 'letter').mockImplementation((thread, mail) => {
    if (!missed && thread === id && mail.requestId === `result:${failed.id}`) { missed = true; throw new Error('injected result enqueue failure'); }
    return orig(thread, mail);
  });
  try {
    await pcOwner.call('threads.update', { threadId: id, accountId: account.id });
    await waitFor(() => missed);
    expect(pc.core.threads.resumes.planned(id)).toBe(false);
    const next = await restartCore(pc);
    const received = () => desk.core.delegation.get(threadId).messages.filter(mail => mail.from.threadId === id && mail.origin === 'result').length;
    await waitFor(() => received() > 0, 5_000).catch(() => undefined);
    const outcome = { failedOnce: missed, planned: next.core.threads.resumes.planned(id), owed: next.core.journal.getSetting(`delegation-composer-result:${failed.id}`) === true, received: received() };
    expect(outcome).toMatchObject({ failedOnce: true, planned: false, received: 1 });
  } finally { letter.mockRestore(); quota.mockRestore(); }
});

// Before, a refused cut whose commit failed once waited for the next core.
test('a refused cut whose commit failed once is decided again by the same core', async () => {
  const { held, prompts } = answering();
  const s = await setup();
  const { marginMs, maxStepMs } = LIMIT_RESUME;
  Object.assign(LIMIT_RESUME, { marginMs: 0, maxStepMs: 100 });
  const read = Promise.withResolvers<{ model?: string } | null>();
  let reads: ReturnType<typeof spyOn> | undefined;
  try {
    const { agentId, cut, received } = await cutOnSwitchedSeat(s, held, prompts);
    reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(() => read.promise);
    const next = await restartCore(s.pc);
    await waitFor(() => reads!.mock.calls.length > 0, 5_000);
    const journal = next.core.journal;
    const clear = journal.deleteSetting.bind(journal);
    let failed = false;
    journal.deleteSetting = ((key: string) => {
      if (key === 'restart-handoff' && !failed) { failed = true; throw new Error('injected one-shot handoff write failure'); }
      return clear(key);
    }) as typeof journal.deleteSetting;
    read.resolve(null);
    await waitFor(() => failed);
    await waitFor(() => received() > 0, 5_000).catch(() => undefined);
    const outcome = { failed, pending: next.core.threads.handoff.inheritedTurns().has(cut.id), received: received(), dispatched: prompts.get(agentId)!.length - 2 };
    expect(outcome).toEqual({ failed: true, pending: false, received: 1, dispatched: 0 });
  } finally { read.resolve(null); reads?.mockRestore(); Object.assign(LIMIT_RESUME, { marginMs, maxStepMs }); }
});

// Before, a switch while the child's reset was read was dropped as a changed selection: nothing checked the new seat.
test('a remote child switched while its reset is read checks the new seat once its failure settled', async () => {
  const { held, prompts } = answering();
  const { pc, pcOwner, spawn } = await setup();
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  const pending = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const checked: string[] = [];
  let switchedAccount = '';
  pc.core.quotas.readAccount = (async accountId => {
    pending.resolve(); await release.promise;
    return { accountId, providerId: 'echo', providerName: 'Echo', label: 'Original', enabled: true, status: 'ready', checkedAt: Date.now(), error: null,
      windows: [{ id: 'primary', label: '5 hours', usedPercent: 100, resetsAt: Date.now() + 550 }] };
  }) as typeof pc.core.quotas.readAccount;
  const quota = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async thread => { checked.push(thread.accountId); return {}; });
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const id = child.thread.id;
    await waitFor(() => held.has(id));
    const failed = pc.core.journal.lastTurn(id)!;
    held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: null } });
    await pending.promise;
    const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
    switchedAccount = account.id;
    await pcOwner.call('threads.update', { threadId: id, accountId: account.id });
    release.resolve();
    await waitFor(() => pc.core.journal.getTurn(failed.id)?.status === 'error');
    await waitFor(() => !pc.core.threads.resumes.planned(id), 2_000);
    const outcome = { checkedSwitch: checked.includes(switchedAccount), receipt: pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`) !== null, dispatched: prompts.get(id)!.length - 1, detail: pc.core.threads.resumes.entry(id)?.recovery?.detail };
    expect(outcome).toMatchObject({ checkedSwitch: true, receipt: true });
  } finally { release.resolve(); quota.mockRestore(); LIMIT_RESUME.marginMs = marginMs; }
});
