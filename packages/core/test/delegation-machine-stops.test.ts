import { afterEach, expect, jest, spyOn, test } from 'bun:test';
import { Outbox } from '../src/delegation/outbox.ts';
import { delivered, waitFor } from './harness.ts';
import { thrown } from './settle.ts';
import { answering, restores, setup, stopMachines } from './delegation-machine-fixture.ts';

/* Stops of a subagent on another machine, and the results and mail they leave owed. */
// The Windows queue shard keeps the files that name Windows (scripts/ci/core-shards.ts), and this one stays in it.

afterEach(stopMachines);

test('a remote Stop is retried when its intent could not be stored', async () => {
  const { held } = answering();
  const { desk, pc, owner, threadId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.id));
  const turn = pc.core.journal.runningTurn(child.id)!;
  const rootLink = pc.core.delegation.remote.parentOf(child.id)!;
  pc.core.journal.db.exec(`CREATE TEMP TRIGGER reject_stop BEFORE UPDATE OF stop_requested ON turns
    WHEN NEW.id = '${turn.id}' AND NEW.stop_requested = 1 BEGIN SELECT RAISE(ABORT, 'injected Stop write failure'); END`);
  try {
    await owner.call('delegation.stop', { threadId, agentId: child.id });
    await desk.core.delegation.remote.flush(pcId);
    expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(1);
    expect(pc.core.delegation.remote.parentOf(child.id)).toEqual(rootLink);
    expect(pc.core.journal.getSetting(`remote-parent:${child.id}`)).toEqual(rootLink);
    expect(pc.core.journal.stopRequested(turn.id)).toBe(false);
    expect(held.has(child.id)).toBe(true);
  } finally { pc.core.journal.db.exec('DROP TRIGGER reject_stop'); }
  await delivered(desk.core, pcId);
  await waitFor(() => pc.core.journal.getTurn(turn.id)?.status === 'stopped');
  expect(pc.core.delegation.remote.parentOf(child.id)?.stop).toBeGreaterThan(0);
});

test('a remote Stop resumes applying its committed intent after cleanup fails', async () => {
  const { held } = answering();
  const { desk, pc, owner, threadId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.id));
  const turn = pc.core.journal.runningTurn(child.id)!;
  const pause = pc.core.coordination.pause.bind(pc.core.coordination);
  pc.core.coordination.pause = id => { throw new Error(`injected coordination pause failure for ${id}`); };
  // An automatic send can win the race with flush, which returns immediately during a send.
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  let answered = false;
  desk.core.coordination.request = (...args) => {
    if (args[1] !== 'delegation.stop') return request(...args);
    // A retry can already be in flight when we check the first failure.
    answered = false;
    return request(...args).finally(() => { answered = true; });
  };
  await owner.call('delegation.stop', { threadId, agentId: child.id });
  await desk.core.delegation.remote.flush(pcId);
  await waitFor(() => answered);
  expect(pc.core.journal.stopRequested(turn.id)).toBe(true);
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(1);
  expect(held.has(child.id)).toBe(true);
  pc.core.coordination.pause = pause;
  await delivered(desk.core, pcId);
  expect(held.has(child.id)).toBe(false);
  await waitFor(() => pc.core.journal.getTurn(turn.id)?.status === 'stopped');
});

test('a retried remote Stop cancels old mail and leaves later questions open', async () => {
  const { held } = answering();
  const { desk, pc, owner, pcOwner, threadId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.id));
  const turn = pc.core.journal.runningTurn(child.id)!;
  const pending = 101;
  for (let i = 0; i < pending; i++) {
    await owner.call('delegation.send', { threadId, toThreadId: child.id, requestId: `before-stop-${i}`, text: `Check page ${i}` });
  }
  const mail = (status: 'received' | 'rejected') => pc.core.journal.db.query('SELECT count(*) AS count FROM delegation_messages WHERE recipient_id = ? AND status = ?').get(child.id, status);
  expect(mail('received')).toEqual({ count: pending });
  const pause = pc.core.coordination.pause.bind(pc.core.coordination);
  pc.core.coordination.pause = () => {
    pc.core.coordination.pause = pause;
    throw new Error('injected coordination pause failure');
  };
  await owner.call('delegation.stop', { threadId, agentId: child.id });
  await desk.core.delegation.remote.flush(pcId);
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(1);

  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = (peer, operation, payload) => operation === 'delegation.stop'
    ? Promise.reject(new Error('Stop retry delayed')) : request(peer, operation, payload);
  held.get(child.id)!();
  await waitFor(() => !pc.core.threads.isBusy(child.id));
  expect(pc.core.journal.getTurn(turn.id)?.status).toBe('stopped');
  const later = await pcOwner.call('turns.start', { threadId: child.id, prompt: 'Read a new page HOLD-ON' });
  await waitFor(() => held.has(child.id));
  held.get(child.id)!();
  await waitFor(() => pc.core.scheduler.stopTarget(child.id) === undefined);
  expect(pc.core.journal.getTurn(later.id)?.status).toBe('done');
  const { questionId } = await pcOwner.call('questions.ask', { threadId: child.id, text: 'Which index?', options: [] });

  desk.core.coordination.request = request;
  await delivered(desk.core, pcId);
  expect(mail('rejected')).toEqual({ count: pending });
  expect(await pcOwner.call('questions.list', { threadId: child.id })).toEqual([expect.objectContaining({ id: questionId, turnId: later.id })]);
});

test.each([
  ['a completed turn', { outcome: 'done', legacy: false, status: 'delivered', error: null }],
  ['a saved marker for a completed turn', { outcome: 'done', legacy: true, status: 'delivered', error: null }],
  ['a saved marker for a failed turn', { outcome: 'error', legacy: true, status: 'uncertain', error: 'Provider turn did not complete; not retried automatically' }],
  ['a turn still in the queue', { outcome: 'queued', legacy: false, status: 'rejected', error: 'Agent stopped before provider delivery' }],
] as const)('Stop records delivery after %s behind old uncertain mail', async (_scenario, { outcome, legacy, status, error }) => {
  const { held } = answering();
  const { desk, pc, owner, threadId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read the index', '--project', 'notes');
  await waitFor(() => pc.core.threads.require(child.id).status === 'idle');
  let hold = true;
  const updating = spyOn(pc.core.updates, 'holds').mockImplementation(() => hold);
  restores.push(() => updating.mockRestore());
  const letter = await owner.call('delegation.send', { threadId, toThreadId: child.id, requestId: 'current-instruction', text: 'Review HOLD-ON' });
  const current = () => pc.core.journal.lastTurn(child.id);
  await waitFor(() => current()?.status === 'queued');
  const turnId = current()!.id;
  const db = pc.core.journal.db;
  const stored = () => db.query("SELECT status, json_extract(data, '$.error') AS error FROM delegation_messages WHERE id = ?").get(letter.id);
  expect(stored()).toEqual({ status: 'uncertain', error: `Queued for provider turn ${turnId}` });

  // Earlier failed turns leave uncertain letters in history, ahead of this turn's letter.
  const seed = db.query(`INSERT INTO delegation_messages
    SELECT ?1, root_id, sender_id, recipient_id, ?1, fingerprint, status, created_at - 1,
      json_set(data, '$.id', ?1, '$.createdAt', created_at - 1, '$.error', 'Provider turn did not complete; not retried automatically')
    FROM delegation_messages WHERE id = ?2`);
  db.transaction(() => { for (let i = 0; i < 100; i++) seed.run(`failed-instruction-${i}`, letter.id); })();

  if (outcome !== 'queued') {
    hold = false;
    pc.core.scheduler.retry();
    await waitFor(() => held.has(child.id));
    held.get(child.id)!({ status: outcome, sessionId: null, usage: null });
    await waitFor(() => pc.core.journal.getTurn(turnId)?.status === outcome);
  }
  if (legacy) db.query("UPDATE delegation_messages SET status = 'uncertain', data = json_set(data, '$.status', 'uncertain', '$.error', ?) WHERE id = ?")
    .run(`Queued for provider turn ${turnId}`, letter.id);
  await owner.call('delegation.stop', { threadId, agentId: child.id });
  await delivered(desk.core, pcId);
  expect(stored()).toEqual({ status, error });
});

test('an outbox retries pending mail after the acknowledgement write fails', async () => {
  const { pc, deskId } = await setup();
  const acknowledged = Promise.withResolvers<void>();
  const sent: string[][] = [];
  const outbox = new Outbox(pc.core, 'test-report:', (_peer, entries) => {
    sent.push(entries.map(entry => entry.key));
    return sent.length === 1 ? acknowledged.promise : Promise.resolve();
  });
  jest.useFakeTimers();
  try {
    outbox.push(deskId, { key: 'state:child' });
    const delivery = thrown(outbox.flush(deskId));
    outbox.push(deskId, { key: 'result:turn' });
    jest.advanceTimersByTime(1_000);
    expect(sent).toEqual([['state:child']]);

    pc.core.journal.db.exec(`CREATE TEMP TRIGGER reject_ack BEFORE INSERT ON settings
      WHEN NEW.key = 'test-report:${deskId}' BEGIN SELECT RAISE(ABORT, 'injected acknowledgement write failure'); END`);
    acknowledged.resolve();
    try { expect(await delivery).toThrow('injected acknowledgement write failure'); }
    finally { pc.core.journal.db.exec('DROP TRIGGER reject_ack'); }
    expect(outbox.entries(deskId).map(entry => entry.key)).toEqual(['state:child', 'result:turn']);

    jest.advanceTimersByTime(15_000);
    await Promise.resolve();
    expect(sent).toEqual([['state:child'], ['state:child', 'result:turn']]);
    expect(outbox.entries(deskId)).toEqual([]);
  } finally {
    outbox.close();
    jest.useRealTimers();
  }
});

test('retrying Stop cleanup keeps the result already owed to a paused parent', async () => {
  const { held, wakes } = answering();
  const { desk, pc, owner, pcOwner, threadId, deskId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.id));
  const turn = pc.core.journal.runningTurn(child.id)!;
  const saved = await pcOwner.call('composer.put', { section: 'inputs', id: child.id, expectedRevision: 0,
    value: { input: { text: '', attachments: [], paused: true, queued: [{ id: 'follow-up', text: 'Read the next page', attachments: [] }] } } });
  expect(saved.accepted).toBe(true);
  held.get(child.id)!({ status: 'stopped', sessionId: `session:${child.id}`, usage: null, queuedInputCancelled: true });
  await waitFor(() => pc.core.journal.getTurn(turn.id)?.execution?.queuedInputSession !== undefined && !pc.core.threads.isBusy(child.id));
  // `flush` returns at once while the timer's own delivery is on its way: where the child stands must have left before reports are held back.
  await waitFor(() => pc.core.delegation.remote.waiting(deskId).reports === 0);
  expect(desk.core.delegation.remote.busy(threadId)).toBe(true);

  const report = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = (peer, operation, payload) => operation === 'delegation.report'
    ? Promise.reject(new Error('report delayed')) : report(peer, operation, payload);
  const state = pc.core.delegation.remote.state.bind(pc.core.delegation.remote);
  pc.core.delegation.remote.state = () => {
    pc.core.delegation.remote.state = state;
    throw new Error('injected final state write failure');
  };
  await owner.call('delegation.stop', { threadId, agentId: child.id });
  await desk.core.delegation.remote.flush(pcId);
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(1);
  expect(pc.core.delegation.remote.waiting(deskId).reports).toBe(1);

  await owner.call('delegation.stop', { threadId });
  expect(desk.core.delegation.config(threadId)).toMatchObject({ paused: true, pausedBy: 'stop' });
  await delivered(desk.core, pcId);
  pc.core.coordination.request = report;
  await delivered(pc.core, deskId);
  expect(desk.core.journal.db.query('SELECT status FROM delegation_messages WHERE sender_id = ? AND request_id = ?')
    .get(`${pcId}:${child.id}`, `result:${turn.id}`)).toEqual({ status: 'received' });
  expect(wakes(threadId)).toBe(0);
});

test.each(['before delivery', 'after delivery', 'with a write retry', 'between two targeted Stops of a queued turn'] as const)('an owed remote result survives team Stop %s', async when => {
  const { held, wakes } = answering();
  const { desk, pc, owner, threadId, deskId, pcId, spawn } = await setup();
  const queued = when === 'between two targeted Stops of a queued turn';
  if (queued) {
    const updating = spyOn(pc.core.updates, 'holds').mockReturnValue(true);
    restores.push(() => updating.mockRestore());
  }
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  const current = () => pc.core.journal.listTurns(child.id).at(-1);
  await waitFor(() => queued ? current()?.status === 'queued' : held.has(child.id));
  const turn = current()!;
  const config = desk.core.delegation.config(threadId);
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  let away = true;
  pc.core.coordination.request = (peer, operation, payload) => operation === 'delegation.report' && away
    ? Promise.reject(new Error('parent offline')) : report(peer, operation, payload);
  // A Stop leaves by itself 300 ms after it is asked for: the write has to fail before the first one, and until the test has looked.
  const failing = when === 'with a write retry'
    ? spyOn(pc.core.threads.handoff, 'recordUserStop').mockImplementation(() => { throw new Error('injected targeted Stop write failure'); }) : null;
  try {
    await owner.call('delegation.stop', { threadId, agentId: child.id });
    if (when === 'after delivery') await delivered(desk.core, pcId);
    await owner.call('delegation.stop', { threadId });
    expect(desk.core.delegation.config(threadId).paused).toBe(true);
    if (queued) await owner.call('delegation.stop', { threadId, agentId: child.id });
    if (failing) {
      await desk.core.delegation.remote.flush(pcId);
      await waitFor(() => failing.mock.calls.length > 0);
      expect(held.has(child.id)).toBe(true);
    }
  } finally { failing?.mockRestore(); }
  await delivered(desk.core, pcId);
  await waitFor(() => pc.core.journal.getTurn(turn.id)?.status === 'stopped');
  await waitFor(() => pc.core.delegation.remote.waiting(deskId).reports > 0);
  away = false;
  await delivered(pc.core, deskId);
  const letters = () => desk.core.journal.db.query('SELECT status FROM delegation_messages WHERE sender_id = ? AND request_id = ?')
    .all(`${pcId}:${child.id}`, `result:${turn.id}`);
  expect(letters()).toEqual([{ status: 'received' }]);
  expect(wakes(threadId)).toBe(0);
  await owner.call('delegation.configure', { threadId, config });
  await waitFor(() => wakes(threadId) === 1);
  expect(letters()).toHaveLength(1);
});

test('a remote instruction applies pending Stops in order before opening its own turn', async () => {
  const { held } = answering();
  const { desk, pc, owner, threadId, deskId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.id));
  const first = pc.core.journal.runningTurn(child.id)!;
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  let away = true;
  desk.core.coordination.request = (peer, operation, payload) => operation === 'delegation.stop' && away
    ? Promise.reject(new Error('Stop batch delayed')) : request(peer, operation, payload);
  const config = desk.core.delegation.config(threadId);
  await owner.call('delegation.stop', { threadId, agentId: child.id });
  await owner.call('delegation.stop', { threadId });
  await owner.call('delegation.configure', { threadId, config });
  await owner.call('delegation.send', { threadId, toThreadId: child.id, requestId: 'new-page', text: 'Read another page HOLD-ON' });
  await waitFor(() => held.has(child.id) && pc.core.journal.runningTurn(child.id)?.id !== first.id);
  const second = pc.core.journal.runningTurn(child.id)!;
  await delivered(pc.core, deskId);
  const result = (turnId: string) => desk.core.journal.db.query('SELECT 1 FROM delegation_messages WHERE sender_id = ? AND request_id = ?')
    .get(`${pcId}:${child.id}`, `result:${turnId}`);
  expect(result(first.id)).not.toBeNull();
  await owner.call('delegation.stop', { threadId });
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBeGreaterThan(0);
  away = false;
  await delivered(desk.core, pcId);
  await waitFor(() => pc.core.journal.getTurn(second.id)?.status === 'stopped');
  await owner.call('delegation.configure', { threadId, config });
  await delivered(pc.core, deskId);
  expect(result(second.id)).toBeNull();
});

test('a team Stop waits for an unnamed remote child to report', async () => {
  const { held } = answering();
  const { desk, pc, owner, threadId, pcId, deskId, machine, cli, childrenOnPc } = await setup();
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = async (peer, operation, payload) => {
    const answer = await request(peer, operation, payload);
    if (operation === 'delegation.start') throw new Error('lost start reply');
    return answer;
  };
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  let away = true;
  pc.core.coordination.request = (peer, operation, payload) => operation === 'delegation.report' && away
    ? Promise.reject(new Error('parent offline')) : report(peer, operation, payload);
  expect((await cli(['delegate', 'spawn', 'Read HOLD-ON', '--machine', machine, '--project', 'notes', '--request-id', 'stop-lost'])).err).toContain('lost start reply');
  const child = childrenOnPc()[0]!;
  await waitFor(() => held.has(child.id));
  expect(desk.core.delegation.remote.record(threadId, 'stop-lost')?.childId).toBeNull();
  expect(await owner.call('delegation.stop', { threadId })).toEqual({ stopped: 1 });
  expect(desk.core.delegation.config(threadId).paused).toBe(true);
  away = false;
  await delivered(pc.core, deskId);
  await delivered(desk.core, pcId);
  expect(held.has(child.id)).toBe(false);
});

test('a null remote letter does not block the report batch', async () => {
  const { held } = answering();
  const { desk, pc, threadId, deskId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.id));
  const peer = pc.core.group.peers().find(member => member.coreId === deskId)!;
  const link = pc.core.delegation.remote.parentOf(child.id)!;
  const base = { parentId: threadId, childId: child.id, requestId: link.requestId, at: Date.now() };
  const result = await pc.core.coordination.request(peer, 'delegation.report', { reports: [
    { ...base, letter: null }, { ...base, letter: { origin: 'agent', requestId: 'valid-letter', text: 'A valid letter' } },
  ] });
  expect(result).toEqual({ ok: true });
  expect(desk.core.journal.db.query('SELECT 1 FROM delegation_messages WHERE sender_id = ? AND request_id = ?')
    .get(`${pcId}:${child.id}`, 'valid-letter')).not.toBeNull();
});

test.each(['running', 'queued'] as const)('a remote team Stop of a %s turn sends no result when the parent resumes before reports arrive', async status => {
  const { held } = answering();
  const { desk, pc, owner, threadId, deskId, pcId, spawn } = await setup();
  if (status === 'queued') {
    const updating = spyOn(pc.core.updates, 'holds').mockReturnValue(true);
    restores.push(() => updating.mockRestore());
  }
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  const current = () => pc.core.journal.listTurns(child.id).at(-1);
  await waitFor(() => current()?.status === status && (status === 'queued' || held.has(child.id)));
  const turn = current()!;
  const config = desk.core.delegation.config(threadId);
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  let away = true;
  pc.core.coordination.request = (peer, operation, payload) => operation === 'delegation.report' && away
    ? Promise.reject(new Error('parent offline')) : report(peer, operation, payload);

  expect(await owner.call('delegation.stop', { threadId })).toEqual({ stopped: 1 });
  await delivered(desk.core, pcId);
  await waitFor(() => pc.core.journal.getTurn(turn.id)?.status === 'stopped');
  await owner.call('delegation.configure', { threadId, config });
  away = false;
  await delivered(pc.core, deskId);
  await waitFor(() => desk.core.delegation.remote.child(threadId, child.id)?.state?.lastTurn?.status === 'stopped');
  expect(desk.core.journal.db.query('SELECT 1 FROM delegation_messages WHERE sender_id = ? AND request_id = ?')
    .get(`${pcId}:${child.id}`, `result:${turn.id}`)).toBeNull();
});

test('a stop sent again because its answer was lost does not stop the instruction that follows it', async () => {
  const { held, prompts } = answering();
  const { desk, pc, threadId, pcId, cli, spawn } = await setup();
  const child = await spawn('Read HOLD-ON', '--project', 'notes', '--request-id', 'stop-child');
  await waitFor(() => held.has(child.thread.id));
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = ((peer, operation, payload) => (operation === 'delegation.report' ? Promise.reject(new Error('no reports')) : report(peer, operation, payload))) as typeof pc.core.coordination.request;
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  let lost: unknown;
  let dropReply = true;
  desk.core.coordination.request = (async (peer, operation, payload) => {
    const answer = await request(peer, operation, payload);
    if (operation === 'delegation.stop' && dropReply) { lost ??= payload; throw new Error('lost stop reply'); }
    return answer;
  }) as typeof desk.core.coordination.request;
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  await waitFor(() => !held.has(child.thread.id) && pc.core.journal.listTurns(child.thread.id)[0]?.status === 'stopped');
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(1);
  expect((await cli(['delegate', 'send', child.thread.id, 'Read a new page HOLD-ON', '--request-id', 'later-instruction'])).err).toBe('');
  await waitFor(() => held.has(child.thread.id));
  expect(prompts.get(child.thread.id)).toHaveLength(2);
  // The same stop arrives again, from the outbox or the transport's own retry.
  dropReply = false;
  await request(desk.core.group.peers().find(peer => peer.coreId === pcId)!, 'delegation.stop', lost);
  await delivered(desk.core, pcId);
  // Before, the same stop was applied again and cut the new instruction too.
  expect(held.has(child.thread.id)).toBe(true);
  expect(pc.core.journal.listTurns(child.thread.id)[1]?.status).toBe('running');

  // A stop that does not get through before the next instruction ends the turn it meant, never the one that instruction opens.
  let blocked = true;
  desk.core.coordination.request = (async (peer, operation, payload) => {
    if (operation === 'delegation.stop' && blocked) throw new Error('stop not delivered');
    return request(peer, operation, payload);
  }) as typeof desk.core.coordination.request;
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  expect(held.has(child.thread.id)).toBe(true);
  expect((await cli(['delegate', 'send', child.thread.id, 'Read the last page HOLD-ON', '--request-id', 'last-instruction'])).err).toBe('');
  await waitFor(() => held.has(child.thread.id) && pc.core.journal.listTurns(child.thread.id)[2]?.status === 'running');
  expect(pc.core.journal.listTurns(child.thread.id)[1]?.status).toBe('stopped');
  blocked = false;
  await delivered(desk.core, pcId);
  expect(held.has(child.thread.id)).toBe(true);
  expect(pc.core.journal.listTurns(child.thread.id)[2]?.status).toBe('running');
});

test('a stop asked after an instruction cancels it, whether it lands while that instruction waits or before it arrives', async () => {
  const slow = Promise.withResolvers<void>(), asked = Promise.withResolvers<void>();
  const { held, prompts } = answering(() => { asked.resolve(); return slow.promise; });
  const { desk, pc, threadId, pcId, cli, spawn } = await setup();
  const child = await spawn('Read HOLD-ON', '--project', 'notes', '--request-id', 'overtaken-child');
  await waitFor(() => held.has(child.thread.id));
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  let stops = false, transit: Promise<void> | null = null;
  desk.core.coordination.request = (async (peer, operation, payload) => {
    if (operation === 'delegation.stop' && !stops) throw new Error('stop not delivered');
    if (operation === 'delegation.letter' && transit) await transit;
    return request(peer, operation, payload);
  }) as typeof desk.core.coordination.request;
  const send = (text: string, requestId: string) => thrown(desk.core.delegation.remote.send({ threadId, toThreadId: child.thread.id, requestId, text }, 'agent'));

  // The instruction carries the stop that did not get through and waits for the turn it ends; a later stop lands meanwhile.
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  const waiting = send('Read the next page HOLD-ON', 'overtaken-waiting');
  await asked.promise;
  stops = true;
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await delivered(desk.core, pcId);
  slow.resolve();
  expect(await waiting).toThrow('a stop asked after this instruction');
  expect(held.has(child.thread.id)).toBe(false);
  expect(pc.core.journal.listTurns(child.thread.id).map(turn => turn.status)).toEqual(['stopped']);

  // A stop asked while the instruction is on its way, and taken first, cancels it too.
  expect((await cli(['delegate', 'send', child.thread.id, 'Read again HOLD-ON', '--request-id', 'overtaken-resume'])).err).toBe('');
  await waitFor(() => held.has(child.thread.id));
  const gate = Promise.withResolvers<void>();
  transit = gate.promise;
  const late = send('Read the last page HOLD-ON', 'overtaken-late');
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await delivered(desk.core, pcId);
  gate.resolve();
  expect(await late).toThrow('a stop asked after this instruction');
  expect(held.has(child.thread.id)).toBe(false);
  expect(prompts.get(child.thread.id)).toHaveLength(2);
});

test('an instruction waiting for a stopped turn starts nothing once the owner turns groupThreads off', async () => {
  const slow = Promise.withResolvers<void>(), asked = Promise.withResolvers<void>();
  const { held, prompts } = answering(() => { asked.resolve(); return slow.promise; });
  const { desk, pc, threadId, pcId, spawn } = await setup();
  const child = await spawn('Read HOLD-ON', '--project', 'notes', '--request-id', 'revoked-child');
  await waitFor(() => held.has(child.thread.id));
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = ((peer, operation, payload) => (operation === 'delegation.stop' ? Promise.reject(new Error('stop not delivered')) : request(peer, operation, payload))) as typeof desk.core.coordination.request;
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  const waiting = thrown(desk.core.delegation.remote.send({ threadId, toThreadId: child.thread.id, requestId: 'revoked-letter', text: 'Read more HOLD-ON' }, 'agent'));
  await asked.promise;
  await pc.core.settings.set({ groupThreads: false });
  slow.resolve();
  expect(await waiting).toThrow('does not let the other machines of its group start threads there');
  expect(held.has(child.thread.id)).toBe(false);
  expect(prompts.get(child.thread.id)).toHaveLength(1);
});

test('the child owner stopping it cancels an earlier waiting instruction, while a new explicit instruction can resume it', async () => {
  const slow = Promise.withResolvers<void>(), asked = Promise.withResolvers<void>();
  const { held, prompts } = answering(() => { asked.resolve(); return slow.promise; });
  const { desk, pc, pcOwner, threadId, pcId, cli, spawn } = await setup();
  const child = await spawn('Read HOLD-ON', '--project', 'notes', '--request-id', 'owner-stop-child');
  await waitFor(() => held.has(child.thread.id));
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = ((peer, operation, payload) => (operation === 'delegation.stop' ? Promise.reject(new Error('stop not delivered')) : request(peer, operation, payload))) as typeof desk.core.coordination.request;
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  const waiting = thrown(desk.core.delegation.remote.send({ threadId, toThreadId: child.thread.id, requestId: 'before-owner-stop', text: 'Earlier instruction HOLD-ON' }, 'agent'));
  await asked.promise;
  expect(await pcOwner.call('turns.stop', { threadId: child.thread.id })).toEqual({ stopped: true });
  slow.resolve();
  expect(await waiting).toThrow('a stop asked after this instruction');
  expect(held.has(child.thread.id)).toBe(false);
  expect(prompts.get(child.thread.id)).toHaveLength(1);
  expect(pc.core.journal.listTurns(child.thread.id).map(turn => turn.status)).toEqual(['stopped']);

  expect((await cli(['delegate', 'send', child.thread.id, 'Resume HOLD-ON', '--request-id', 'after-owner-stop'])).err).toBe('');
  await waitFor(() => held.has(child.thread.id));
  expect(prompts.get(child.thread.id)).toHaveLength(2);
});
