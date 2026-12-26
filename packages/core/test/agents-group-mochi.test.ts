import { afterEach, expect, test } from 'bun:test';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import type { AgentProfile, AgentWatch } from '@boite/contracts';
import { LEASES_BYTES, LEASES_MAX, leasesOf, type BotLease } from '../src/agents/group-host.ts';
import { connect } from '../src/client.ts';
import { childMayRetry } from '../src/delegation/interruption.ts';
import { makeAgent } from './agent-fixture.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

/* A personal mochi of one machine looks after every active project of another machine of the same owner's group, with no attribution. */

const draftOf = ({ id: _id, revision: _revision, createdAt: _createdAt, updatedAt: _updatedAt, ...value }: AgentProfile) => value;
const cores: TestCore[] = [];
afterEach(async () => { for (const h of cores.splice(0)) await h.stop(); });

/** Two machines of one group: the personal mochi Ada on `desk` with no project, the projects Notes and Accounts on `pc`, a thread in each. */
async function setup() {
  const desk = await startTestCore();
  const pc = await startTestCore();
  cores.push(desk, pc);
  const owner = await desk.connect();
  const pcOwner = await pc.connect();
  await desk.core.group.create('Home');
  await pc.core.group.join((await desk.core.group.invite()).invite);
  const pcId = pc.core.coordination.card().coreId;
  const deskId = desk.core.coordination.card().coreId;
  await waitFor(() => desk.core.group.peers().some(peer => peer.coreId === pcId) && pc.core.group.peers().some(peer => peer.coreId === deskId));
  const { accountId } = await echoThread(pc, pcOwner, 'Scratch');
  const folder = (name: string) => { const path = join(pc.dataDir, name); mkdirSync(path, { recursive: true }); return path; };
  const notes = await pcOwner.call('projects.add', { path: folder('notes'), name: 'Notes' });
  const accounts = await pcOwner.call('projects.add', { path: folder('accounts'), name: 'Accounts' });
  const letter = (await pcOwner.call('threads.create', { projectId: notes.id, providerId: 'echo', accountId, title: 'Letter' })).id;
  const ledger = (await pcOwner.call('threads.create', { projectId: accounts.id, providerId: 'echo', accountId, title: 'Ledger' })).id;
  await echoThread(desk, owner, 'Home');
  const made = await makeAgent(desk, owner, { projectIds: [] });
  desk.core.workforce.setLimits({ paused: true });
  const agent = () => desk.core.workforce.records.get('profile', made.agent.id) as AgentProfile;
  const facts = () => desk.core.agentRuntime.facts(made.agent.id);
  return { desk, pc, owner, pcOwner, pcId, deskId, notes, accounts, letter, ledger, self: made.threadId, agent, facts, machine: pcId.slice(0, 8) };
}

test('a personal mochi with no attribution lists, reads and acts on every active project of a member whose groupBots is on', async () => {
  const { desk, pc, pcId, deskId, letter, ledger, self, agent, machine } = await setup();
  // Off there: refused by that machine, nothing listed.
  expect(await thrown(desk.core.workforce.group.threads({ threadId: self, machine }))).toThrow('does not let the mochis of the other machines of its group look after its projects');
  await pc.core.settings.set({ groupBots: true });
  const rows = await desk.core.workforce.group.threads({ threadId: self, machine });
  // Every open project there, Scratch included, with no attribution.
  expect(rows.map(row => row.id)).toEqual(expect.arrayContaining([letter, ledger]));
  expect((await desk.core.workforce.group.detail({ threadId: self, machine, target: ledger })).thread.id).toBe(ledger);
  await desk.core.workforce.group.act({ threadId: self, machine, target: ledger, action: 'rename', title: 'Ledger 2026' });
  expect(pc.core.threads.require(ledger).title).toBe('Ledger 2026');
  // The lease names no project: that machine reads its own projects, with no cap of 50.
  const lease = pc.core.workforce.groupHost.leases(deskId)[agent().id]!;
  expect(lease.projectIds).toEqual([]);
  expect(lease.all).toBe(true);
  expect(pc.core.workforce.groupHost.scope(lease).sort()).toEqual(pc.core.journal.listProjects().filter(project => project.archived !== true && project.kind !== 'drafts').map(project => project.id).sort());
  expect(pc.core.workforce.groupHost.scope(lease)).toEqual(expect.arrayContaining([pc.core.journal.getThread(letter)!.projectId!, pc.core.journal.getThread(ledger)!.projectId!]));
  // Listing, reading and renaming are not subscriptions.
  const ref = `${pcId}/${pc.core.threads.require(ledger).projectId}/${ledger}`;
  expect(desk.core.workforce.group.mayHear(agent(), ref)).toBe(false);
  await desk.core.workforce.group.watch(agent(), machine, ledger, true);
  expect(desk.core.workforce.group.mayHear(agent(), ref)).toBe(true);
}, 30_000);

test('a thread a mochi only wrote to there never wakes it; one it watches does', async () => {
  const { desk, pc, pcId, deskId, ledger, self, agent, facts, machine } = await setup();
  await pc.core.settings.set({ groupBots: true });
  await desk.core.workforce.group.send({ threadId: self, machine, target: ledger, text: 'Check the totals', requestId: 'totals-1' });
  await desk.core.workforce.group.sync(pcId);
  expect(pc.core.workforce.groupHost.leases(deskId)[agent().id]!.watched).toEqual([]);
  await waitFor(() => pc.core.journal.lastTurn(ledger)?.status === 'done');
  const turn = pc.core.journal.lastTurn(ledger)!;
  await waitFor(() => facts().some(fact => fact.key === `remote:${pcId}:turn:${turn.id}`));
  expect(facts().find(fact => fact.key.endsWith(turn.id))?.deferred).toBe(true);
  const asker = await connect(pc.url, pc.core.agents.tokenFor(ledger));
  try {
    const first = await asker.call('questions.ask', { threadId: ledger, text: 'Round the totals?', options: ['Yes', 'No'] });
    const firstKey = `remote:${pcId}:ask:${first.questionId}`;
    await waitFor(() => facts().some(fact => fact.key === firstKey));
    expect(facts().find(fact => fact.key === firstKey)).toMatchObject({ deferred: true, needs: true });
    await desk.core.workforce.group.watch(agent(), machine, ledger, true);
    await desk.core.workforce.group.sync(pcId);
    expect(pc.core.workforce.groupHost.leases(deskId)[agent().id]!.watched).toEqual([ledger]);
    const { questionId } = await asker.call('questions.ask', { threadId: ledger, text: 'Close the year?', options: ['Yes', 'No'] });
    await waitFor(() => facts().some(fact => fact.key === `remote:${pcId}:ask:${questionId}`));
    const ref = `${pcId}/${pc.core.threads.require(ledger).projectId}/${ledger}`;
    expect(desk.core.workforce.group.mayHear(agent(), ref)).toBe(true);
    // Unwatched: the next lease drops it there, and its questions stay there.
    await desk.core.workforce.group.watch(agent(), machine, ledger, false);
    expect(desk.core.workforce.group.mayHear(agent(), ref)).toBe(false);
    expect(facts().some(fact => fact.threadIds?.includes(ref))).toBe(false);
    await desk.core.workforce.group.sync(pcId);
    expect(pc.core.workforce.groupHost.leases(deskId)[agent().id]!.watched).toEqual([]);
    const later = await asker.call('questions.ask', { threadId: ledger, text: 'Archive it?', options: ['Yes', 'No'] });
    await Bun.sleep(400);
    expect(pc.core.workforce.groupHost.outbox(deskId).filter(event => event.kind === 'ask')).toEqual([]);
    expect(facts().some(fact => fact.key === `remote:${pcId}:ask:${later.questionId}`)).toBe(false);
  } finally { asker.close(); }
}, 30_000);

test('the remote desk refreshes a thread it only wrote to, without waking on its row', async () => {
  const { desk, pc, pcOwner, pcId, ledger, self, agent, machine, facts } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const group = desk.core.workforce.group;
  await group.send({ threadId: self, machine, target: ledger, text: 'Review', requestId: 'totals' });
  await group.sync(pcId);
  await waitFor(() => pc.core.journal.lastTurn(ledger)?.status === 'done');
  const held = () => group.desk(agent()).find(entry => entry.threadId === ledger);
  await pcOwner.call('threads.update', { threadId: ledger, title: 'Revised' });
  await waitFor(() => held()?.title === 'Revised', 3_000);
  await pcOwner.call('threads.archive', { threadId: ledger, archived: true });
  await group.sync(pcId);
  expect(held()).toMatchObject({ state: 'archived', origin: 'touched' });
  expect(facts().every(fact => fact.deferred)).toBe(true);
}, 30_000);

test('a remote question survives a move between open projects but leaves the desk in drafts', async () => {
  const { desk, pc, pcOwner, pcId, ledger, notes, self, agent, machine, facts } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const group = desk.core.workforce.group;
  await group.send({ threadId: self, machine, target: ledger, text: 'Ready?', requestId: 'ready' });
  await waitFor(() => pc.core.journal.lastTurn(ledger)?.status === 'done');
  await group.watch(agent(), machine, ledger, true);
  await group.sync(pcId);
  const asker = await connect(pc.url, pc.core.agents.tokenFor(ledger));
  try {
    const { questionId } = await asker.call('questions.ask', { threadId: ledger, text: 'Close?', options: ['Yes', 'No'] });
    const key = `remote:${pcId}:ask:${questionId}`;
    await waitFor(() => facts().some(fact => fact.key === key));
    const ref = facts().find(fact => fact.key === key)!.threadIds![0]!;
    const held = () => group.desk(agent()).find(entry => entry.threadId === ledger);
    await pcOwner.call('threads.move', { threadId: ledger, projectId: notes.id });
    await waitFor(() => held()?.projectId === `${pcId}/${notes.id}`);
    expect(group.mayHear(agent(), ref)).toBe(true);
    expect(group.urgent(agent().id, ref)).toBe(true);
    const drafts = await pcOwner.call('projects.drafts', {});
    await pcOwner.call('threads.move', { threadId: ledger, projectId: drafts.id });
    await waitFor(() => !held());
    expect(group.mayHear(agent(), ref)).toBe(false);
    expect(facts().some(fact => fact.key === key)).toBe(false);
  } finally { asker.close(); }
}, 30_000);

test('a remote mochi cannot inspect, stop or answer for a delegated thread by id', async () => {
  const { desk, pc, deskId, pcId, ledger, self, machine } = await setup();
  await pc.core.settings.set({ groupBots: true, groupThreads: true });
  const group = desk.core.workforce.group;
  await group.sync(pcId);
  const target = 'child';
  pc.core.journal.putThread({ ...pc.core.threads.require(ledger), id: target, parentThreadId: ledger });
  const params = { threadId: self, machine, target };
  expect(pc.core.workforce.groupHost.covers(deskId, self, target)).toBe(false);
  expect(await thrown(group.detail(params))).toThrow('bot.thread.target');
  expect(await thrown(group.act({ ...params, action: 'stop' }))).toThrow('bot.act.target');
  expect(await thrown(group.answer({ ...params, questionId: 'question', optionIds: [] }))).toThrow('bot.answer.target');
}, 30_000);

test('the host checks each lease against the threads it subscribes to', async () => {
  const { pc, deskId, ledger, notes, self, agent } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const peer = pc.core.group.peers().find(p => p.coreId === deskId)!;
  const v = Date.now() * 10;
  const personal = { agentId: agent().id, name: agent().name, threadId: self, projectIds: [], watched: [], all: true, v };
  const legacy = { name: 'Other', agentId: 'agt_other', threadId: 'thr_other', projectIds: [notes.id], watched: [ledger], v };
  const answer = await pc.core.workforce.groupHost.handle(peer, 'bot.lease', { v, leases: [personal, legacy] });
  expect(answer).toMatchObject({ rows: [] });
  // Even for the same thread, a broader subscription cannot refresh the legacy desk.
  const shared = await pc.core.workforce.groupHost.handle(peer, 'bot.lease', { v: v + 1, leases: [{ ...personal, watched: [ledger] }, legacy] });
  expect(shared).toMatchObject({ rows: [], deskRows: [{ agents: [personal.agentId], row: { id: ledger, title: 'Ledger' } }] });
}, 30_000);

test('a row and withdrawal addressed to one mochi only update that desk', async () => {
  const { desk, pc, owner, pcId, ledger, machine, agent } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const group = desk.core.workforce.group;
  const peer = desk.core.group.peers().find(p => p.coreId === pcId)!;
  const other = (await makeAgent(desk, owner, { name: 'Lin' })).agent;
  await group.watch(agent(), machine, ledger, true);
  await group.watch(other, machine, ledger, true);
  await group.sync(pcId);
  const title = (mochi: AgentProfile) => group.desk(mochi).find(entry => entry.threadId === ledger)?.title;
  const row = pc.core.workforce.projects.row(pc.core.threads.require(ledger));
  const send = (change: Partial<typeof row>) => group.peer(peer, 'bot.event', { events: [{ agentId: other.id, key: 'row:test', kind: 'row', row: { ...row, ...change } }] });
  await send({ title: 'Revised' });
  expect([title(agent()), title(other)]).toEqual(['Ledger', 'Revised']);
  await send({ title: '', projectId: null });
  expect([title(agent()), title(other)]).toEqual(['Ledger', undefined]);
}, 30_000);

test('lease pages recover lost purges without forgetting a deletion the owner can undo', async () => {
  const { desk, pc, owner, pcOwner, pcId, deskId, ledger, agent } = await setup();
  const group = desk.core.workforce.group;
  const bots = [agent(), (await makeAgent(desk, owner, { name: 'Lin' })).agent, (await makeAgent(desk, owner, { name: 'Lou' })).agent];
  const row = pc.core.workforce.projects.row(pc.core.threads.require(ledger));
  await pcOwner.call('threads.remove', { threadId: ledger });
  await pc.core.settings.set({ groupBots: true });
  await group.sync(pcId);
  const follows = (bot: AgentProfile) => `group-bots:follow:${bot.id}`;
  // Two full desks and a third straddling a page. No removal events reached this machine.
  for (const [i, bot] of bots.entries()) {
    const ids = Array.from({ length: 200 }, (_, j) => i === 0 && j === 0 ? ledger : `gone-${i}-${j}`);
    desk.core.journal.setSetting(follows(bot), Object.fromEntries(ids.map(id => [`${pcId}/${id}`, { at: 1, seenAt: 1, origin: 'followed', row: { ...row, id } }])));
  }
  const future = Date.now() + 60_000;
  desk.core.journal.setSetting('group-bots:version', future);
  await group.sync(pcId);
  expect(bots.map(bot => Object.keys(desk.core.journal.getSetting(follows(bot)) ?? {}).length)).toEqual([1, 0, 0]);
  expect(pc.core.workforce.groupHost.leases(deskId)[agent().id]!.v).toBeGreaterThan(future);
  expect(group.desk(agent())).toEqual([]);
  await pcOwner.call('threads.restore', { threadId: ledger });
  await group.sync(pcId);
  expect(group.desk(agent()).map(watch => watch.threadId)).toEqual([ledger]);
  expect(pc.core.workforce.groupHost.leases(deskId)[agent().id]!.dropped).toBeUndefined();
}, 30_000);

test('a late event cannot undo a new desk row and a purge never displaces a voluntary unwatch', async () => {
  const { desk, pc, pcId, ledger, letter, machine, agent } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const group = desk.core.workforce.group;
  const peer = desk.core.group.peers().find(p => p.coreId === pcId)!;
  await group.watch(agent(), machine, ledger, true);
  group.unfollow(agent().id, pcId, letter);
  await group.sync(pcId);
  const row = pc.core.workforce.projects.row(pc.core.threads.require(ledger));
  const send = (revision: number, change: Partial<typeof row>, purged = false) => group.peer(peer, 'bot.event', {
    revision, events: [{ agentId: agent().id, key: 'row:test', kind: 'row', row: { ...row, ...change }, purged }],
  });
  await send(1, { title: 'Outdated' });
  expect(group.desk(agent())[0]?.title).toBe('Ledger');
  await send(Date.now() + 60_000, { title: '', projectId: null }, true);
  expect(desk.core.journal.getSetting(`group-bots:follow:${agent().id}`) ?? {}).toEqual({});
  expect(desk.core.journal.getSetting(`group-bots:dropped:${agent().id}`)).toEqual([`${pcId}/${letter}`]);
}, 30_000);

test('a turn queued just before project archival sends no stale title or answer', async () => {
  const { desk, pc, pcOwner, pcId, deskId, accounts, ledger, machine, agent } = await setup();
  await pcOwner.call('turns.start', { threadId: ledger, prompt: 'Check the totals' });
  await waitFor(() => pc.core.journal.lastTurn(ledger)?.status === 'done');
  await pc.core.settings.set({ groupBots: true });
  await desk.core.workforce.group.watch(agent(), machine, ledger, true);
  await desk.core.workforce.group.sync(pcId);
  pc.core.bus.emit('turn.finished', pc.core.journal.lastTurn(ledger)!);
  pc.core.projects.archive(accounts.id, true);
  await Promise.resolve();
  const waiting = pc.core.workforce.groupHost.outbox(deskId).filter(event => event.row.id === ledger);
  expect(waiting.map(event => [event.kind, event.row.projectId])).toEqual([['row', null]]);
}, 30_000);

test('after a day on the desk an archived thread stays hidden but can still reopen', async () => {
  const { desk, pc, pcId, deskId, accounts, ledger, machine, agent } = await setup();
  const group = desk.core.workforce.group;
  await pc.core.settings.set({ groupBots: true });
  await group.watch(agent(), machine, ledger, true);
  await group.sync(pcId);
  pc.core.threads.archive(ledger, true);
  await group.sync(pcId);
  const key = `group-bots:follow:${agent().id}`;
  const follows = desk.core.journal.getSetting(key) as Record<string, { seenAt: number }>;
  follows[`${pcId}/${ledger}`]!.seenAt = Date.now() - 25 * 3_600_000;
  desk.core.journal.setSetting(key, follows);
  await group.sync(pcId);
  expect(group.desk(agent())).toEqual([]);
  // The host can refresh or withdraw the row while a watch receipt is in flight.
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  let withdraw = false;
  desk.core.coordination.request = async (peer, op, args) => {
    const reply = await request(peer, op, args);
    if (op === 'bot.thread') {
      if (withdraw) pc.core.projects.archive(accounts.id, true);
      await group.sync(pcId);
    }
    return reply;
  };
  expect(await group.watch(agent(), machine, ledger, true)).toBeNull();
  withdraw = true;
  expect(await group.watch(agent(), machine, ledger, true)).toBeNull();
  desk.core.coordination.request = request;
  pc.core.projects.archive(accounts.id, false);
  await group.sync(pcId);
  expect(group.desk(agent())).toEqual([]);
  pc.core.threads.archive(ledger, false);
  await pc.core.workforce.groupHost.flush(deskId);
  await waitFor(() => group.urgent(agent().id, `${pcId}/${accounts.id}/${ledger}`), 3_000);
}, 30_000);

test('late request replies cannot restore hidden or purged rows', async () => {
  const { desk, pc, pcId, ledger, letter, machine, agent, self } = await setup();
  const group = desk.core.workforce.group;
  await pc.core.settings.set({ groupBots: true });
  await group.watch(agent(), machine, ledger, true);
  await group.sync(pcId);
  const send = desk.core.coordination.request.bind(desk.core.coordination);
  let purged = false;
  desk.core.coordination.request = (async (peer, op, args) => {
    const reply = await send(peer, op, args);
    if (op === 'bot.thread' && (args as { target: string }).target === letter) {
      group.unfollow(agent().id, pcId, letter);
    } else if (op === 'bot.thread') {
      const row = pc.core.workforce.projects.row(pc.core.threads.require(ledger));
      await group.peer(peer, 'bot.event', { revision: Date.now() + 60_000, events: [
        { agentId: agent().id, key: 'row:change', kind: 'row', row: { ...row, projectId: null, title: '' }, purged },
      ] });
    }
    return reply;
  }) as typeof desk.core.coordination.request;
  await group.detail({ threadId: self, machine, target: ledger });
  expect(group.desk(agent())).toEqual([]);
  expect(await group.watch(agent(), machine, letter, true)).toBeNull();
  // Even a second unwatch, while that id is still listed among earlier withdrawals, wins.
  expect(await group.watch(agent(), machine, letter, true)).toBeNull();
  purged = true;
  await group.watch(agent(), machine, ledger, true);
  expect(desk.core.journal.getSetting(`group-bots:follow:${agent().id}`) ?? {}).toEqual({});
}, 30_000);

test('a project archived while groupBots is off notifies the desk when reopened', async () => {
  const { desk, pc, deskId, pcId, accounts, ledger, machine, agent } = await setup();
  const group = desk.core.workforce.group;
  await pc.core.settings.set({ groupBots: true });
  await group.watch(agent(), machine, ledger, true);
  await group.sync(pcId);
  pc.core.bus.emit('project.updated', accounts);
  await pc.core.settings.set({ groupBots: false });
  pc.core.projects.archive(accounts.id, true);
  await pc.core.settings.set({ groupBots: true });
  await group.sync(pcId);
  expect(group.desk(agent())).toEqual([]);
  pc.core.projects.archive(accounts.id, false);
  expect(pc.core.workforce.groupHost.outbox(deskId).some(e => e.row.id === ledger && e.row.projectId === accounts.id)).toBe(true);
}, 30_000);

test('a project withdrawn after starting reports completion without exposing the thread', async () => {
  const { desk, pc, pcId, deskId, self, notes, agent } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const group = desk.core.workforce.group;
  const peer = desk.core.group.peers().find(p => p.coreId === pcId)!;
  const spawns = pc.core.threads.spawns;
  const start = spawns.startForBot.bind(spawns);
  spawns.startForBot = async (...args) => {
    const spawned = await start(...args);
    pc.core.projects.archive(notes.id, true);
    return spawned;
  };
  const error = await thrown(group.start(self, peer, {
    project: notes.id, requestId: 'start-once', prompt: 'Check the notes', title: 'Private', worktree: false,
    agent: { providerId: 'echo', model: null, effort: null, speed: null, permissionMode: 'default' },
  }));
  expect(error).toThrow('already started');
  expect(error).not.toThrow('Private');
  const made = pc.core.journal.listThreads(notes.id).filter(t => t.title === 'Private');
  expect(made).toHaveLength(1);
  const id = made[0]!.id;
  await waitFor(() => pc.core.journal.lastTurn(id)?.status === 'done');
  expect(group.desk(agent())).toEqual([]);
  pc.core.projects.archive(notes.id, false);
  await pc.core.workforce.groupHost.flush(deskId);
  await waitFor(() => group.desk(agent()).some(w => w.threadId === id && w.origin === 'started'), 3_000);
}, 30_000);

test('unconfirmed subscriptions survive a lease sync during an undoable deletion', async () => {
  const { desk, pc, pcOwner, deskId, pcId, ledger, letter, agent } = await setup();
  const group = desk.core.workforce.group;
  await pc.core.settings.set({ groupBots: true });
  await group.sync(pcId);
  const host = pc.core.workforce.groupHost;
  const lease = host.leases(deskId)[agent().id]!;
  pc.core.journal.setSetting(`group-bots:lease:${deskId}`, { [agent().id]: {
    ...lease, watched: [ledger], started: [ledger], touched: [letter], pendingTouches: [{ id: letter, until: Date.now() + 60_000 }],
  } });
  for (const threadId of [ledger, letter]) await pcOwner.call('threads.remove', { threadId });
  await group.sync(pcId);
  // `started` goes as soon as the desk lists the thread, which a background sync may have done already.
  expect(host.leases(deskId)[agent().id]).toMatchObject({ watched: [ledger], touched: [letter] });
  for (const threadId of [ledger, letter]) await pcOwner.call('threads.restore', { threadId });
  await group.sync(pcId);
  expect(group.desk(agent())).toMatchObject([{ threadId: ledger, origin: 'started' }]);
}, 30_000);

test('unwatches on a second machine never displace withdrawals on the first', async () => {
  const { desk, pc, pcId, deskId, ledger, agent } = await setup();
  const group = desk.core.workforce.group;
  await pc.core.settings.set({ groupBots: true });
  const key = `group-bots:dropped:${agent().id}`;
  desk.core.journal.setSetting(key, [`${pcId}/${ledger}`, ...Array.from({ length: 199 }, (_, i) => `other/thread-${i}`)]);
  group.unfollow(agent().id, 'other', 'last');
  await group.sync(pcId);
  expect(pc.core.workforce.groupHost.leases(deskId)[agent().id]!.dropped).toEqual([ledger]);
}, 30_000);

test('the oldest archive gives way to a fresh watch when the lease is full', async () => {
  const { desk, pc, pcId, ledger, machine, agent } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const group = desk.core.workforce.group;
  await group.sync(pcId);
  // The other machine never had these archives: a lease sync landing before the watch would rightly purge them.
  group.sync = async () => {};
  const key = `group-bots:follow:${agent().id}`;
  const row = pc.core.workforce.projects.row(pc.core.threads.require(ledger));
  desk.core.journal.setSetting(key, Object.fromEntries(Array.from({ length: 200 }, (_, j) => {
    const id = `archive-${j}`;
    return [`${pcId}/${id}`, { at: j, seenAt: j, origin: 'followed', row: { ...row, id, archived: true } }];
  })));
  await group.watch(agent(), machine, ledger, true);
  const ids = Object.keys(desk.core.journal.getSetting(key) ?? {});
  expect(ids).toHaveLength(200);
  expect(ids).not.toContain(`${pcId}/archive-0`);
  expect(ids).toContain(`${pcId}/${ledger}`);
}, 30_000);

test('the owner can undo a deletion and recover a remote follow without activity or a lease refresh', async () => {
  const { desk, pc, pcOwner, pcId, deskId, ledger, machine, agent } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const group = desk.core.workforce.group;
  await group.watch(agent(), machine, ledger, true);
  await group.sync(pcId);
  // From here only the rows the other machine sends may change the desk. A send its outbox timer
  // already started makes `flush` return before that row has arrived, hence the waits.
  group.sync = async () => {};
  const held = () => group.desk(agent()).some(entry => entry.threadId === ledger);
  await pcOwner.call('threads.remove', { threadId: ledger });
  await pc.core.workforce.groupHost.flush(deskId);
  await waitFor(() => !held(), 3_000);
  await pcOwner.call('threads.restore', { threadId: ledger });
  await pc.core.workforce.groupHost.flush(deskId);
  await waitFor(held, 3_000);
}, 30_000);

test('a project archive hides its remote follow until restored, unlike an explicit unwatch', async () => {
  const { desk, pc, pcOwner, pcId, ledger, accounts, machine, agent } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const group = desk.core.workforce.group;
  const held = () => group.desk(agent()).some(entry => entry.threadId === ledger);
  await group.watch(agent(), machine, ledger, true);
  await group.sync(pcId);
  expect(held()).toBe(true);
  await pcOwner.call('projects.archive', { projectId: accounts.id, archived: true });
  await waitFor(() => !held(), 3_000);
  await group.sync(pcId);
  await pcOwner.call('projects.archive', { projectId: accounts.id, archived: false });
  await waitFor(held, 3_000);
  await group.watch(agent(), machine, ledger, false);
  await group.sync(pcId);
  expect(held()).toBe(false);
}, 30_000);

test('a touched lease survives a concurrent sync until the sender acknowledges or drops it', async () => {
  const { desk, pc, deskId, ledger, self, agent, machine } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const peer = pc.core.group.peers().find(p => p.coreId === deskId)!;
  await desk.core.workforce.group.send({ threadId: self, machine, target: ledger, text: 'Review', requestId: 'totals' });
  const host = pc.core.workforce.groupHost;
  const lease = () => host.leases(deskId)[agent().id]!;
  const v = Date.now() * 10;
  const stale = { ...lease(), touched: Array.from({ length: 200 }, (_, i) => `thread-${i}`), v };
  await host.handle(peer, 'bot.lease', { v, leases: [stale] });
  expect(lease().touched).toEqual([...stale.touched.slice(1), ledger]);
  const saved = host.leases(deskId);
  const old = { ...lease(), pendingTouches: [{ id: ledger, until: Date.now() - 1 }] };
  pc.core.journal.setSetting(`group-bots:lease:${deskId}`, { ...saved, [agent().id]: old });
  expect(lease().touched).not.toContain(ledger);
  pc.core.journal.setSetting(`group-bots:lease:${deskId}`, saved);
  await host.handle(peer, 'bot.lease', { v: v + 1, leases: [{ ...stale, touched: [], dropped: [ledger] }] });
  expect(lease().touched ?? []).toEqual([]);
}, 30_000);

test('a letter to another machine and its follow commit together, and a retry respects an unwatch', async () => {
  const { desk, pc, pcId, deskId, ledger, self, agent, machine } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const group = desk.core.workforce.group;
  await group.sync(pcId);
  const lease = () => pc.core.workforce.groupHost.leases(deskId)[agent().id]!;
  const send = (requestId: string) => group.send({ threadId: self, machine, target: ledger, text: 'Review', requestId });
  const db = pc.core.journal.db;
  db.exec("CREATE TRIGGER fail_touch BEFORE INSERT ON settings WHEN NEW.key LIKE 'group-bots:lease:%' AND NEW.value LIKE '%pendingTouches%' BEGIN SELECT RAISE(ABORT, 'no room'); END");
  expect(await thrown(send('failed'))).toThrow('unreachable');
  expect(db.query("SELECT 1 FROM coordination_letters WHERE direction = 'in' AND thread_id = ?").get(ledger)).toBeNull();
  db.exec('DROP TRIGGER fail_touch');
  // The answer of the first send is lost: its retry still puts the thread on the desk.
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  const lose = (what: 'letter' | 'answer') => {
    desk.core.coordination.request = (async (...args: Parameters<typeof request>) => {
      if (args[1] !== 'bot.send') return await request(...args);
      desk.core.coordination.request = request;
      if (what === 'answer') await request(...args);
      throw new Error(`the ${what} was lost`);
    }) as typeof request;
  };
  lose('answer');
  expect(await thrown(send('retry'))).toThrow('the answer was lost');
  expect(group.desk(agent())).toEqual([]);
  const sent = await send('retry');
  expect(group.desk(agent())).toMatchObject([{ threadId: ledger, origin: 'touched' }]);
  expect(group.unfollow(agent().id, pcId, ledger)).toBe(true);
  expect((await send('retry')).id).toBe(sent.id);
  expect(lease().touched ?? []).not.toContain(ledger);
  expect(group.desk(agent())).toEqual([]);
  // A new letter is a new reason to follow it.
  await send('again');
  expect(lease().touched).toContain(ledger);
  expect(group.desk(agent())).toMatchObject([{ threadId: ledger, origin: 'touched' }]);
  // So is one whose answer is lost: the unwatch before it does not undo its follow, at the next lease or at its retry.
  group.unfollow(agent().id, pcId, ledger);
  lose('answer');
  expect(await thrown(send('after'))).toThrow('the answer was lost');
  await group.sync(pcId);
  expect(lease().touched).toContain(ledger);
  await send('after');
  expect(group.desk(agent())).toMatchObject([{ threadId: ledger, origin: 'touched' }]);
  // An unwatch after the lost answer wins over the letter's retry.
  group.unfollow(agent().id, pcId, ledger);
  lose('answer');
  expect(await thrown(send('last'))).toThrow('the answer was lost');
  group.unfollow(agent().id, pcId, ledger);
  await send('last');
  expect(lease().touched ?? []).not.toContain(ledger);
  expect(group.desk(agent())).toEqual([]);
  // A letter that never arrived leaves the unwatch standing.
  await send('followed');
  expect(lease().touched).toContain(ledger);
  group.unfollow(agent().id, pcId, ledger);
  lose('letter');
  expect(await thrown(send('unsent'))).toThrow('the letter was lost');
  await group.sync(pcId);
  expect(lease().touched ?? []).not.toContain(ledger);
  expect(group.desk(agent())).toEqual([]);
}, 30_000);

test('an archived mochi keeps its remote desk for its return, and a merge undone gives each mochi its own back', async () => {
  const { desk, pc, owner, pcId, deskId, notes, letter, ledger, agent, machine } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const group = desk.core.workforce.group;
  const records = desk.core.workforce.records;
  const ids = (agentId: string) => group.desk(records.get('profile', agentId)).map(entry => entry.threadId).sort();
  const watched = (agentId: string) => pc.core.workforce.groupHost.leases(deskId)[agentId]?.watched;
  await group.watch(agent(), machine, ledger, true);
  await group.sync(pcId);
  expect(watched(agent().id)).toEqual([ledger]);

  await owner.call('agents.profile.save', { id: agent().id, expectedRevision: agent().revision, value: { ...draftOf(agent()), status: 'archived' } });
  await group.sync(pcId);
  expect(group.desk(agent())).toEqual([]);
  expect(watched(agent().id)).toBeUndefined();
  await owner.call('agents.profile.save', { id: agent().id, expectedRevision: agent().revision, value: { ...draftOf(agent()), status: 'active' } });
  await group.sync(pcId);
  expect(ids(agent().id)).toEqual([ledger]);
  expect(watched(agent().id)).toEqual([ledger]);

  const { agent: { id: bob }, threadId: bobThread } = await makeAgent(desk, owner, { name: 'Bob' });
  const thread = async (title: string) => (await pc.core.threads.create({ projectId: notes.id, providerId: 'echo', accountId: pc.core.threads.require(letter).accountId, title })).id;
  const origins = (agentId: string) => Object.fromEntries(group.desk(records.get('profile', agentId)).map(entry => [entry.threadId, entry.origin]));
  await group.watch(records.get('profile', bob), machine, letter, true);
  // Bob writes to two threads, one of them under the other mochi's older watch.
  const memo = await thread('Memo');
  for (const target of [ledger, memo]) await group.send({ threadId: bobThread, machine, target, text: 'A note.', requestId: target });
  const bobs: Record<string, AgentWatch['origin']> = { [letter]: 'followed', [ledger]: 'touched', [memo]: 'touched' };
  expect(origins(bob)).toEqual(bobs);
  const merged = (await owner.call('agents.merge', { agentIds: [agent().id, bob], into: agent().id, name: 'Both' })).agentId;
  // The firmest follow of each thread stays, whatever its date.
  expect(origins(merged)).toEqual({ [letter]: 'followed', [ledger]: 'followed', [memo]: 'touched' });
  const later = await thread('Later');
  for (const target of [later, memo]) await group.watch(records.get('profile', merged), machine, target, true);
  await group.sync(pcId);
  expect(watched(merged)!.toSorted()).toEqual([letter, ledger, later, memo].sort());
  pc.core.threads.update({ threadId: letter, title: 'Letter, signed' });
  await group.sync(pcId);
  const titled = (agentId: string) => group.desk(records.get('profile', agentId)).find(entry => entry.threadId === letter)?.title;
  expect(titled(merged)).toBe('Letter, signed');

  await owner.call('agents.merge.undo', { agentId: merged });
  // The desk given back reads as that machine last sent it, before it answers again.
  expect(titled(bob)).toBe('Letter, signed');
  await group.sync(pcId);
  // What it took on since, and what it follows more firmly than they did, stays with the mochi it continued.
  expect(origins(agent().id)).toEqual({ [ledger]: 'followed', [later]: 'followed', [memo]: 'followed' });
  expect(origins(bob)).toEqual(bobs);
  expect(watched(agent().id)!.toSorted()).toEqual([ledger, later, memo].sort());
  expect(watched(bob)).toEqual([letter]);
  expect(watched(merged)).toBeUndefined();
}, 30_000);

test('more than 50 mochis hold a lease on one machine, those that follow threads there first', async () => {
  const { desk, pc, pcId, deskId, ledger, agent, machine } = await setup();
  await pc.core.settings.set({ groupBots: true });
  const group = desk.core.workforce.group;
  await group.watch(agent(), machine, ledger, true);
  const records = desk.core.workforce.records;
  const { id: _id, revision: _revision, createdAt: _created, updatedAt: _updated, ...profile } = agent();
  const session = desk.core.workforce.sessionOf(agent().id)!;
  const { id: _session, revision: _sessionRevision, createdAt: _sessionCreated, updatedAt: _sessionUpdated, ...kept } = session;
  for (let i = 0; i < LEASES_MAX; i++) {
    const made = records.create('profile', { ...profile, name: `Mochi ${i}` });
    records.create('session', { ...kept, agentId: made.id, threadId: `thr_mochi${i}` });
  }
  await group.sync(pcId);
  expect(group.unreachable(pcId)).toBeNull();
  const leases = pc.core.workforce.groupHost.leases(deskId);
  expect(Object.keys(leases)).toHaveLength(LEASES_MAX);
  expect(leases[agent().id]?.watched).toEqual([ledger]);

  // Full windows on many mochis: what is left out keeps the request under the body the other machine accepts.
  const ids = (prefix: string) => Array.from({ length: 200 }, (_, i) => `thr_${prefix}${String(i).padStart(18, '0')}`);
  const v = Date.now() + 60_000;
  const full = Array.from({ length: 30 }, (_, i): BotLease => ({ agentId: `agt_full${i}`, threadId: `thr_full${i}`, name: `Full ${i}`, projectIds: [], all: true, watched: ids('w'), touched: ids('t'), dropped: ids('d'), droppedAt: ids('d').map(() => v), v }));
  const fit = leasesOf(full);
  expect(fit.length).toBeGreaterThan(1);
  expect(fit.length).toBeLessThan(full.length);
  expect(Buffer.byteLength(JSON.stringify(fit))).toBeGreaterThan(LEASES_BYTES * 0.8);
  await desk.core.coordination.request(desk.core.group.peers().find(peer => peer.coreId === pcId)!, 'bot.lease', { v, leases: fit });
  // A background sync of the real mochis may cross it, so only its own are counted.
  const taken = pc.core.workforce.groupHost.leases(deskId);
  expect(fit.filter(lease => taken[lease.agentId]?.v !== v)).toEqual([]);
}, 30_000);

test('a mochi delegates to another machine only with an explicit project there, checked by that machine against groupBots and groupThreads', async () => {
  const { desk, pc, owner, pcOwner, ledger, notes, self, agent, machine } = await setup();
  const runtime = await owner.call('agents.runtime.get', { agentId: agent().id });
  await owner.call('agents.runtime.configure', { agentId: agent().id, expectedRevision: agent().revision, config: { ...runtime, subagents: { ...runtime.subagents, enabled: true, paused: false } } });
  const spawn = (requestId: string, project?: string) => desk.core.delegation.remote.spawn({ threadId: self, machine, task: 'Read the notes', requestId, ...(project === undefined ? {} : { project }) });
  // No implicit project, not even one named like the mochi's.
  expect(await thrown(spawn('none'))).toThrow('--project');
  await pc.core.settings.set({ groupThreads: true });
  expect(await thrown(spawn('bots-off', 'Notes'))).toThrow('groupBots');
  await pc.core.settings.set({ groupBots: true, groupThreads: false });
  expect(await thrown(spawn('threads-off', 'Notes'))).toThrow('groupThreads');
  await pc.core.settings.set({ groupThreads: true });
  const accountId = pc.core.threads.require(ledger).accountId;
  await pcOwner.call('agents.accounts.set', { grants: [{ accountId, agentIds: [] }] });
  expect(await thrown(spawn('restricted', 'Notes'))).toThrow('account');
  await pcOwner.call('agents.accounts.set', { grants: [] });
  expect(await thrown(spawn('missing', 'Nope'))).toThrow('Nope');
  const child = await spawn('notes', 'Notes');
  expect(pc.core.journal.getThread(child.thread.id)?.projectId).toBe(notes.id);

  // The same rule holds for every instruction it sends its subagent there and for a retry of its own after a usage limit.
  const retries = () => childMayRetry(pc.core, pc.core.threads.require(child.thread.id));
  const letter = (requestId: string) => desk.core.delegation.remote.send({ threadId: self, toThreadId: child.thread.id, requestId, text: 'Read the rest' }, 'agent');
  const filed = () => (pc.core.journal.db.query('SELECT count(*) AS n FROM delegation_messages WHERE recipient_id = ?').get(child.thread.id) as { n: number }).n;
  expect((await letter('open')).status).toBe('delivered');
  expect(retries()).toBe(true);
  const before = filed();
  await pc.core.settings.set({ groupBots: false });
  expect(await thrown(letter('letter-bots-off'))).toThrow('boite settings request groupBots true --machine');
  expect(retries()).toBe(false);
  await pc.core.settings.set({ groupBots: true });
  await pcOwner.call('agents.accounts.set', { grants: [{ accountId, agentIds: [] }] });
  expect(await thrown(letter('letter-restricted'))).toThrow('account');
  expect(retries()).toBe(false);
  await pcOwner.call('agents.accounts.set', { grants: [] });
  await pcOwner.call('projects.archive', { projectId: notes.id });
  expect(await thrown(letter('letter-archived'))).toThrow('not an open project');
  expect(retries()).toBe(false);
  expect(filed()).toBe(before);
}, 30_000);

/** Ada's subagents on: a mochi delegates only with them on, here as on another machine. */
async function subagentsOn(owner: Awaited<ReturnType<TestCore['connect']>>, agent: () => AgentProfile) {
  const runtime = await owner.call('agents.runtime.get', { agentId: agent().id });
  await owner.call('agents.runtime.configure', { agentId: agent().id, expectedRevision: agent().revision, config: { ...runtime, subagents: { ...runtime.subagents, enabled: true, paused: false } } });
}

test('a lost mochi start reply can be recovered after revocation, but a lost request cannot start a child', async () => {
  const { desk, pc, owner, self, agent, machine } = await setup();
  await subagentsOn(owner, agent);
  await pc.core.settings.set({ groupBots: true, groupThreads: true });
  const spawn = (requestId: string) => desk.core.delegation.remote.spawn({ threadId: self, machine, project: 'Notes', task: 'Review', requestId });
  const send = desk.core.coordination.request.bind(desk.core.coordination);
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = ((peer, op, args) => op === 'delegation.report' ? Promise.reject(new Error('offline')) : report(peer, op, args)) as typeof pc.core.coordination.request;
  let child: string | undefined;
  desk.core.coordination.request = (async (peer, op, args) => {
    if (op !== 'delegation.start') return send(peer, op, args);
    if ((args as { requestId: string }).requestId === 'delivered') child = (await send(peer, op, args) as { childId: string }).childId;
    throw new Error('offline');
  }) as typeof desk.core.coordination.request;
  for (const id of ['delivered', 'missed']) expect(await thrown(spawn(id))).toThrow('offline');
  expect(child).toBeDefined();
  const count = pc.core.journal.listThreads().length;
  desk.core.coordination.request = send;
  await pc.core.settings.set({ groupBots: false });
  expect((await spawn('delivered')).thread.id).toBe(child!);
  expect(await thrown(spawn('missed'))).toThrow('groupBots');
  expect(pc.core.journal.listThreads().length).toBe(count);
}, 30_000);

test('a built-in bot reaches no project of another machine: no lease, no list, no subagent there', async () => {
  const { desk, pc, owner, deskId, machine } = await setup();
  await pc.core.settings.set({ groupBots: true, groupThreads: true });
  await owner.call('agents.builtin.ensure', { kind: 'contacts' });
  const bot = desk.core.workforce.builtin('contacts')!;
  const thread = desk.core.workforce.builtinThread('contacts')!;
  expect(desk.core.workforce.group.reaches(bot, pc.core.coordination.card().coreId)).toBe(false);
  expect(await thrown(desk.core.workforce.group.threads({ threadId: thread, machine }))).toThrow('is not a personal mochi');
  expect(await thrown(desk.core.delegation.remote.spawn({ threadId: thread, machine, project: 'Notes', task: 'Read the notes', requestId: 'builtin-1' }))).toThrow('only a personal mochi delegates to another machine');
  await desk.core.workforce.group.sync(pc.core.coordination.card().coreId);
  expect(pc.core.workforce.groupHost.leases(deskId)[bot.id]).toBeUndefined();
}, 30_000);

test('only a member of the group, never a contact, and only open projects that are not drafts; no cap of 50', async () => {
  const { desk, pc, pcOwner, deskId, accounts, ledger, self, agent, machine } = await setup();
  await pc.core.settings.set({ groupBots: true });
  await desk.core.workforce.group.sync(pc.core.coordination.card().coreId);
  const host = pc.core.workforce.groupHost;
  const peer = pc.core.group.peers().find(member => member.coreId === deskId)!;
  const lease = host.leases(deskId)[agent().id]!;
  // A machine outside the group, a contact's included, is refused whatever lease it sends.
  expect(await thrown(host.handle({ ...peer, coreId: 'core_stranger' }, 'bot.threads', { lease }))).toThrow('only a machine of this core\'s group');
  expect(() => host.mochiProject({ ...peer, coreId: 'core_stranger' }, lease.threadId, 'Notes')).toThrow('only a machine of this core\'s group');
  // 60 more projects: every one is in reach, past the 50 an old lease could name.
  for (let index = 0; index < 60; index++) {
    const path = join(pc.dataDir, `p${index}`);
    mkdirSync(path, { recursive: true });
    await pcOwner.call('projects.add', { path, name: `P${index}` });
  }
  const drafts = pc.core.projects.drafts();
  const open = () => pc.core.journal.listProjects().filter(project => project.archived !== true && project.id !== drafts.id).map(project => project.id).sort();
  expect(open().length).toBeGreaterThan(60);
  expect(host.scope(lease).sort()).toEqual(open());
  expect(host.mochiProject(peer, lease.threadId, 'P59')).toBe(pc.core.journal.listProjects().find(project => project.name === 'P59')!.id);
  // An older bot's core still names its projects: past 50 is refused as before.
  expect(await thrown(host.handle(peer, 'bot.threads', { lease: { ...lease, all: undefined, projectIds: open().slice(0, 51), v: lease.v + 1 } }))).toThrow('lease.projectIds');
  // An archived project leaves its reach at once; drafts never were in it.
  await pcOwner.call('projects.archive', { projectId: accounts.id, archived: true });
  expect(host.scope(lease)).not.toContain(accounts.id);
  expect(host.scope(lease)).not.toContain(drafts.id);
  expect(() => host.mochiProject(peer, lease.threadId, drafts.id)).toThrow('not an open project');
  expect(await thrown(desk.core.workforce.group.detail({ threadId: self, machine, target: ledger }))).toThrow(ledger);
  expect(() => host.mochiProject(peer, lease.threadId, 'Accounts')).toThrow('Accounts is not an open project here');
}, 60_000);

test('a host older than personal mochis, which reads only the attributed projects, refuses them: nothing starts there', async () => {
  const { desk, pc, owner, self, agent, machine, notes } = await setup();
  await subagentsOn(owner, agent);
  await pc.core.settings.set({ groupBots: true, groupThreads: true });
  // An older host drops `all` from the lease and reads `projectIds`, which name none.
  const host = pc.core.workforce.groupHost;
  const scope = host.scope.bind(host);
  host.scope = lease => scope({ projectIds: lease.projectIds });
  expect(await thrown(desk.core.workforce.group.threads({ threadId: self, machine, project: 'Notes' }))).toThrow('Notes is not an open project available to');
  const before = pc.core.journal.listThreads().length;
  expect(await thrown(desk.core.delegation.remote.spawn({ threadId: self, machine, project: 'Notes', task: 'Read the notes', requestId: 'old-1' }))).toThrow('Notes is not an open project available to');
  expect(pc.core.journal.listThreads()).toHaveLength(before);
  expect(pc.core.journal.listThreads().filter(thread => thread.projectId === notes.id).map(thread => thread.title)).toEqual(['Letter']);
}, 30_000);

test('a remote child observes the same mochi model restrictions as a local one', async () => {
  const { desk, pc, owner, self, agent, machine } = await setup();
  await pc.core.settings.set({ groupBots: true, groupThreads: true });
  for (const host of [desk, pc]) {
    const provider = host.core.providers.require('echo');
    provider.models.push({ ...provider.models[0]!, id: 'helper', name: 'Helper', default: false });
  }
  const runtime = await owner.call('agents.runtime.get', { agentId: agent().id });
  const helper = { ...runtime.allowedRoutes[0]!, id: 'helper', model: 'helper' };
  await owner.call('agents.runtime.configure', { agentId: agent().id, expectedRevision: agent().revision,
    config: { ...runtime, subagents: { ...runtime.subagents, enabled: true, profiles: [helper] } } });
  const spawn = (requestId: string, profileId?: string) => desk.core.delegation.remote.spawn({
    threadId: self, machine, project: 'Notes', task: 'Read.', requestId, profileId,
  });
  expect(await thrown(spawn('denied'))).toThrow('Ada is not allowed to use echo/echo');
  expect((await spawn('allowed', 'helper')).thread.model).toBe('helper');
}, 30_000);

test('a mochi reads the models of another machine with --machine, and a model it names there still starts only in the project it names', async () => {
  const { desk, pc, owner, notes, self, agent, machine } = await setup();
  await subagentsOn(owner, agent);
  await pc.core.settings.set({ groupBots: true, groupThreads: true });
  const models = await desk.core.delegation.models(self, {} as never, machine);
  expect(models.choices.length).toBeGreaterThan(0);
  const pick = models.choices[0]!;
  const model = `${pick.providerId}/${pick.model}`;
  expect(await thrown(desk.core.delegation.remote.spawn({ threadId: self, machine, model, task: 'Read the notes', requestId: 'model-none' }))).toThrow('--project');
  const child = await desk.core.delegation.remote.spawn({ threadId: self, machine, project: 'Notes', model, task: 'Read the notes', requestId: 'model-1' });
  expect(pc.core.journal.getThread(child.thread.id)).toMatchObject({ projectId: notes.id, providerId: pick.providerId, model: pick.model });
}, 30_000);

test('a mochi\'s workflow step on another machine runs only in the project the step names there', async () => {
  const { desk, pc, owner, notes, self, agent, machine } = await setup();
  await subagentsOn(owner, agent);
  await pc.core.settings.set({ groupBots: true, groupThreads: true });
  const run = (id: string) => desk.core.workflows.get(self, id);
  const bare = { threadId: self, plan: { name: 'Bare', steps: [{ id: 'far', machine, task: 'Read.' }] } };
  expect(await thrown(owner.call('workflows.check', bare))).toThrow('project');
  expect(await thrown(owner.call('workflows.start', { ...bare, requestId: 'wf-bare' }))).toThrow('project');
  const named = await owner.call('workflows.start', { threadId: self, requestId: 'wf-named', plan: { name: 'Named', steps: [{ id: 'far', machine, project: 'Notes', task: 'Read.' }] } });
  const child = () => run(named.id).nodes[0]!.instances[0]!.machine?.childId ?? null;
  await waitFor(() => child() !== null);
  expect(pc.core.journal.getThread(child()!)?.projectId).toBe(notes.id);
  expect(run(named.id).nodes[0]!.instances[0]!.error ?? null).toBeNull();
}, 30_000);
