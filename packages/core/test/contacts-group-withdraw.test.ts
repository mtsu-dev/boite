import { afterEach, expect, spyOn, test } from 'bun:test';
import { botView, contactsBot } from '../src/contacts/bot.ts';
import type { CoreClient } from '../src/client.ts';
import { invalidParams } from '../src/errors.ts';
import { contactsBotOf } from './contacts-fixture.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { botsHome, letters, named, project, remoteOn, requestOn, setup, thread } from './contacts-group-fixture.ts';
import { thrown } from './settle.ts';

/*
 * A request withdrawn in a group: from the thread that asked, the cancel
 * reaches the Mochis host, the member that holds the contact and the
 * contact, however the asks, answers and cancels cross on the way.
 */

const cores: TestCore[] = [];
afterEach(async () => {
  for (const core of cores.splice(0)) await core.stop();
});

type Request = TestCore['core']['coordination']['request'];

/** `side`'s `contact.route` or `contact.hand` requests of `action` go through `hook`, which may send them (`send`) or not. */
function intercept(side: TestCore, action: string, hook: (send: () => Promise<unknown>) => Promise<unknown>): void {
  const request = side.core.coordination.request.bind(side.core.coordination);
  side.core.coordination.request = ((peer, method, params) => {
    if ((method === 'contact.route' || method === 'contact.hand') && (params as { action?: unknown } | null)?.action === action) return hook(() => request(peer, method, params));
    return request(peer, method, params);
  }) as Request;
}

/**
 * The group A and X with contact C, which trusts A and opened it a project.
 * X hosts the bots; A has no Contacts mochi, so its threads ask through X.
 * C cannot reach X and stays with A, or (`moved`) follows X.
 */
async function group(moved = false) {
  const sides = await setup(cores);
  const { a, x, c, aClient, xClient, cClient, aId, xId, cId } = sides;
  const xThread = await thread(xClient, (await project(x, xClient, 'xray')).id, 'Xray work');
  const aThread = await thread(aClient, (await project(a, aClient, 'alpha')).id, 'Alpha work');
  const mine = await project(c, cClient, 'mine');
  const cThread = await thread(cClient, mine.id, 'Guest work');
  for (const [side, id] of [[x, xThread], [a, aThread], [c, cThread]] as const) remoteOn(side, id);
  await cClient.call('contacts.update', { coreId: aId, trusted: true });
  c.core.contacts.grant({ coreId: aId, projectId: mine.id });
  const cBot = await contactsBotOf(c, cClient);
  await contactsBotOf(x, xClient);
  if (!moved) x.core.contacts.selfUrl = async () => 'http://127.0.0.1:9';
  await botsHome(a, aClient, x, xId);
  if (moved) await waitFor(() => x.core.contacts.linked(cId) && !a.core.contacts.has(cId) && x.core.contacts.find(cId)?.capabilities?.contactsBot === 1, 20000);
  else await waitFor(() => botView(x.core).contacts.some(contact => contact.coreId === cId && contact.heldBy !== undefined), 20000);
  const name = (moved ? x : a).core.contacts.find(cId)!.name;
  const incoming = (words: string) => c.core.contacts.requests.list().find(request => request.direction === 'in' && request.text === words);
  return { ...sides, xThread, aThread, cThread, cBot, name, incoming };
}

test('a thread of the Mochis host withdraws an ask the holder sent: the holder cancels it at the contact', async () => {
  const { a, x, xClient, xThread, name, incoming } = await group();
  const asked = await xClient.call('collaboration.ask', { threadId: xThread, contact: name, text: 'Who runs the build farm?' });
  await waitFor(() => incoming('Who runs the build farm?') !== undefined, 10000);
  expect(await xClient.call('contacts.cancelRequest', { id: asked.id })).toEqual({ cancelled: true });
  await waitFor(() => incoming('Who runs the build farm?')?.status === 'cancelled', 10000);
  expect(requestOn(x, asked.id)).toMatchObject({ status: 'cancelled' });
  expect(requestOn(a, asked.id)).toMatchObject({ status: 'cancelled' });
}, 60000);

test('the contact accepts before the holder heard the cancel: the relation it made ends on both sides once the cancel arrives', async () => {
  const { a, x, c, xClient, cClient, xThread, cThread, cBot, name, incoming } = await group();
  let lost = true;
  intercept(x, 'withdraw', send => lost ? Promise.reject(new Error('offline')) : send());
  const asked = await xClient.call('collaboration.ask', { threadId: xThread, contact: name, text: 'Can we pair?' });
  await waitFor(() => incoming('Can we pair?') !== undefined, 10000);
  expect(await xClient.call('contacts.cancelRequest', { id: asked.id })).toEqual({ cancelled: true });
  await cClient.call('contacts.bot.connect', { threadId: cBot.threadId, id: incoming('Can we pair?')!.id, target: cThread });
  await waitFor(() => c.core.contacts.relations.list().length === 1 && a.core.contacts.relations.list().length === 1, 10000);
  await waitFor(() => requestOn(a, asked.id)?.pendingMember === undefined, 10000);
  // The asking thread never reads it accepted.
  expect(requestOn(x, asked.id)?.status).toBe('cancelled');
  lost = false;
  x.core.contacts.hostAsks.retry();
  await waitFor(() => a.core.contacts.relations.list().length === 0 && c.core.contacts.relations.list().length === 0, 10000);
  expect(requestOn(a, asked.id)?.status).toBe('cancelled');
  await waitFor(() => requestOn(x, asked.id)?.cancelTo === undefined, 10000);
}, 60000);

test('a member\'s ask still with the Mochis host\'s mochi is withdrawn there too', async () => {
  const { a, x, aClient, aThread } = await group();
  const asked = await aClient.call('collaboration.ask', { threadId: aThread, text: 'Anyone keeping a changelog?' });
  await waitFor(() => requestOn(x, asked.id)?.stage === 'bot' && requestOn(a, asked.id)?.pendingHost === undefined, 10000);
  expect(await aClient.call('contacts.cancelRequest', { id: asked.id })).toEqual({ cancelled: true });
  await waitFor(() => requestOn(x, asked.id)?.status === 'cancelled', 10000);
  expect(requestOn(a, asked.id)).toMatchObject({ status: 'cancelled' });
}, 60000);

test('a member withdraws an ask whose filing it never heard, or that is still on its way: the Mochis host never keeps it', async () => {
  const { a, x, aClient, aThread } = await group();
  let stall = false, stalled = 0, filed = 0;
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  intercept(a, 'host-ask', async send => {
    if (!stall) { await send(); throw new Error('answer lost'); }
    stalled += 1;
    await gate;
    try { return await send(); } finally { filed += 1; }
  });
  // X files it, but A never hears so.
  const lost = await aClient.call('collaboration.ask', { threadId: aThread, text: 'Lost answer' });
  await waitFor(() => requestOn(x, lost.id)?.status === 'pending', 10000);
  expect(await aClient.call('contacts.cancelRequest', { id: lost.id })).toEqual({ cancelled: true });
  await waitFor(() => requestOn(x, lost.id)?.status === 'cancelled', 10000);

  // The offer has not reached X when the cancel does.
  stall = true;
  const late = await aClient.call('collaboration.ask', { threadId: aThread, text: 'Stalled offer' });
  expect(await aClient.call('contacts.cancelRequest', { id: late.id })).toEqual({ cancelled: true });
  await waitFor(() => requestOn(a, late.id)?.cancelTo === undefined, 10000);
  release();
  await waitFor(() => stalled > 0 && filed === stalled, 10000);
  expect(requestOn(x, late.id)).toBeUndefined();
  expect(requestOn(a, late.id)).toMatchObject({ status: 'cancelled' });
}, 60000);

test('a member withdraws its ask for a contact it holds, which the Mochis host sent back through it', async () => {
  const { a, x, xId, aClient, aThread, name, incoming } = await group();
  const asked = await aClient.call('collaboration.ask', { threadId: aThread, contact: name, text: 'Is alpha on 8080?' });
  await waitFor(() => incoming('Is alpha on 8080?') !== undefined, 10000);
  expect(requestOn(a, asked.id)?.askedBy).toBe(xId);
  expect(await aClient.call('contacts.cancelRequest', { id: asked.id })).toEqual({ cancelled: true });
  await waitFor(() => incoming('Is alpha on 8080?')?.status === 'cancelled' && requestOn(x, asked.id)?.status === 'cancelled', 10000);
}, 60000);

test('a member withdraws an ask the Mochis host sent to a contact it holds itself', async () => {
  const { x, aClient, aThread, name, incoming } = await group(true);
  const asked = await aClient.call('collaboration.ask', { threadId: aThread, contact: name, text: 'Who owns the release?' });
  await waitFor(() => incoming('Who owns the release?') !== undefined, 10000);
  expect(await aClient.call('contacts.cancelRequest', { id: asked.id })).toEqual({ cancelled: true });
  await waitFor(() => incoming('Who owns the release?')?.status === 'cancelled' && requestOn(x, asked.id)?.status === 'cancelled', 10000);
}, 60000);

test('an older member refuses the withdraw action: the ask keeps waiting there until it updates, within the 7 day window', async () => {
  const { x, a, aClient, aThread, xId } = await group();
  const asked = await aClient.call('collaboration.ask', { threadId: aThread, text: 'Anyone on the release train?' });
  await waitFor(() => requestOn(x, asked.id)?.stage === 'bot' && requestOn(a, asked.id)?.pendingHost === undefined, 10000);
  // X runs a Boite from before `withdraw`: its hand refuses the action.
  const hostAsks = x.core.contacts.hostAsks;
  const current = hostAsks.withdrawn.bind(hostAsks);
  let refusals = 0;
  hostAsks.withdrawn = () => { refusals += 1; throw invalidParams('hand.action: expected hand, messages, answer, forwarded, bot, holds, reoffer, dial, cancel or pending'); };
  expect(await aClient.call('contacts.cancelRequest', { id: asked.id })).toEqual({ cancelled: true });
  await waitFor(() => refusals > 0, 10000);
  // A second refusal means the first offer ended: one offer per ask runs at a time.
  await waitFor(() => { a.core.contacts.hostAsks.retry(); return refusals > 1; }, 10000);
  expect(requestOn(a, asked.id)?.cancelTo).toEqual([xId]);
  expect(requestOn(x, asked.id)?.status).toBe('pending');
  // X updates: the next retry reaches it. The offer X just refused may still be on its way back, and a retry
  // while one runs starts none, so retry until one goes out after it.
  hostAsks.withdrawn = current;
  await waitFor(() => {
    a.core.contacts.hostAsks.retry();
    return requestOn(x, asked.id)?.status === 'cancelled' && requestOn(a, asked.id)?.cancelTo === undefined;
  }, 10000);
  // Past the window, an older member's refusal ends the retries without a word to the thread.
  hostAsks.withdrawn = () => { throw invalidParams('hand.action: expected hand, messages, answer, forwarded, bot, holds, reoffer, dial, cancel or pending'); };
  const late = await aClient.call('collaboration.ask', { threadId: aThread, text: 'Still on the train?' });
  await waitFor(() => requestOn(x, late.id)?.stage === 'bot' && requestOn(a, late.id)?.pendingHost === undefined, 10000);
  expect(await aClient.call('contacts.cancelRequest', { id: late.id })).toEqual({ cancelled: true });
  const store = a.core.contacts.requests;
  store.save(store.list().map(row => row.id === late.id ? { ...row, decidedAt: Date.now() - 8 * 24 * 3_600_000 } : row));
  await waitFor(() => { a.core.contacts.hostAsks.retry(); return requestOn(a, late.id)?.cancelTo === undefined; }, 10000);
  expect(requestOn(a, late.id)?.status).toBe('cancelled');
}, 60000);

/** The group A and X with contact C, held by A, whose thread asked C directly before X hosts the bots. */
async function asked(words: [string, string]) {
  const sides = await setup(cores);
  const { a, c, aClient, cClient, cId } = sides;
  const aThread = await thread(aClient, (await project(a, aClient, 'alpha')).id, 'Alpha work');
  remoteOn(a, aThread);
  await contactsBotOf(c, cClient);
  await waitFor(() => a.core.contacts.find(cId)?.capabilities?.contactsBot === 1, 10000);
  const name = a.core.contacts.find(cId)!.name;
  const ask = async (text: string) => (await aClient.call('collaboration.ask', { threadId: aThread, contact: name, text })).id;
  const ids = [await ask(words[0]), await ask(words[1])] as const;
  const incoming = (text: string) => c.core.contacts.requests.list().filter(request => request.direction === 'in' && request.text === text);
  await waitFor(() => words.every(text => incoming(text).length === 1), 10000);
  return { ...sides, aThread, ids, incoming };
}

/** The Mochis role goes to `host`; the member holding C hands it there, offered again every second. */
async function moveTo(members: TestCore[], from: TestCore, host: TestCore, client: CoreClient, c: TestCore): Promise<void> {
  const hostId = host.core.coordination.card().coreId, cId = c.core.coordination.card().coreId;
  await client.call('group.botsHome', { coreId: hostId });
  await waitFor(() => members.every(side => side.core.group.roleOf('botsHome') === hostId), 10000);
  let swept = 0;
  await waitFor(() => {
    if (Date.now() - swept > 1000) { swept = Date.now(); from.core.contacts.groupLink.sweep(true); }
    return c.core.contacts.find(hostId) !== undefined && !from.core.contacts.has(cId) && host.core.contacts.linked(cId);
  }, 30000);
}

test('a member\'s own ask sent before its contact moved to the Mochis host stays cancellable on the member; another is answered back to its thread; each reached the contact once', async () => {
  const { a, x, c, aClient, xClient, cClient, aThread, ids: [cancelled, answered], incoming } = await asked(['Who owns the docs?', 'Is alpha on 8080?']);
  await moveTo([a, x], a, x, aClient, c);
  // A's thread still reads both, pending, and A sends nothing itself.
  expect(requestOn(a, cancelled)).toMatchObject({ status: 'pending' });
  expect(requestOn(a, cancelled)?.pendingSend).toBeUndefined();
  expect(a.core.coordination.get(aThread).requests!.map(request => request.id)).toEqual(expect.arrayContaining([cancelled, answered]));
  expect(requestOn(x, cancelled)).toMatchObject({ status: 'pending', from: { threadId: aThread } });
  // Only the machine that owns the thread can cancel.
  expect(await thrown(xClient.call('contacts.cancelRequest', { id: cancelled }))).toThrow('cancel it there');
  expect(await aClient.call('contacts.cancelRequest', { id: cancelled })).toEqual({ cancelled: true });
  await waitFor(() => incoming('Who owns the docs?')[0]?.status === 'cancelled' && requestOn(x, cancelled)?.status === 'cancelled', 10000);
  await waitFor(() => requestOn(a, cancelled)?.cancelTo === undefined, 10000);

  await cClient.call('contacts.decide', { id: incoming('Is alpha on 8080?')[0]!.id, accept: false, reason: 'Not now' });
  await waitFor(() => requestOn(a, answered)?.status === 'refused', 10000);
  expect(requestOn(a, answered)?.reason).toBe('Not now');
  await waitFor(() => letters(a, aThread).some(letter => letter.text.includes('Not now')), 10000);
  expect(incoming('Who owns the docs?')).toHaveLength(1);
  expect(incoming('Is alpha on 8080?')).toHaveLength(1);
}, 90000);

async function thirdMember(a: TestCore, x: TestCore): Promise<TestCore> {
  const y = await startTestCore();
  cores.push(y);
  named(y, 'pc-yankee');
  y.core.contacts.selfUrl = async () => y.url;
  y.core.contacts.setSettings({ minTier: 2 });
  await y.core.group.join((await a.core.group.invite()).invite);
  const members = [a, x, y];
  await waitFor(() => members.every(side => side.core.group.peers().length === 2), 10000);
  return y;
}

test('a member\'s own ask follows its contact through a second Mochis host and back home: cancelled from the member each time, sent once', async () => {
  const { a, x, c, aClient, ids: [first, second], incoming } = await asked(['First move question', 'Back home question']);
  const y = await thirdMember(a, x);
  const members = [a, x, y];
  await moveTo(members, a, x, aClient, c);
  await moveTo(members, x, y, aClient, c);
  expect(requestOn(y, first)).toMatchObject({ status: 'pending' });
  expect(await aClient.call('contacts.cancelRequest', { id: first })).toEqual({ cancelled: true });
  await waitFor(() => incoming('First move question')[0]?.status === 'cancelled', 10000);

  await moveTo(members, y, a, aClient, c);
  // Home again: one record, which A holds and cancels on its own link.
  expect(a.core.contacts.requests.list().filter(request => request.id === second)).toHaveLength(1);
  expect(requestOn(a, second)).toMatchObject({ status: 'pending' });
  expect(await aClient.call('contacts.cancelRequest', { id: second })).toEqual({ cancelled: true });
  await waitFor(() => incoming('Back home question')[0]?.status === 'cancelled', 10000);
  expect(incoming('First move question')).toHaveLength(1);
  expect(incoming('Back home question')).toHaveLength(1);
}, 180000);

test('a cancellation between the handover snapshot and release reaches the new holder', async () => {
  const { a, x, c, aClient, ids: [id], incoming } = await asked(['During the move', 'Another request']);
  const request = a.core.coordination.request.bind(a.core.coordination);
  a.core.coordination.request = (peer, method, params) => method === 'contact.cancel'
    ? Promise.reject(new Error('old link gone')) : request(peer, method, params);
  intercept(a, 'hand', async send => {
    const reply = await send();
    await aClient.call('contacts.cancelRequest', { id });
    return reply;
  });
  await moveTo([a, x], a, x, aClient, c);
  expect(requestOn(a, id)?.status).toBe('cancelled');
  await waitFor(() => incoming('During the move')[0]?.status === 'cancelled', 10000);
  expect(requestOn(x, id)?.status).toBe('cancelled');
}, 60000);

test('a contact withdraws an incoming request after the snapshot and before the move', async () => {
  const { a, x, c, aClient, cClient, aId } = await setup(cores);
  const cThread = await thread(cClient, (await project(c, cClient, 'mine')).id, 'Guest work');
  const bot = await contactsBotOf(c, cClient);
  const { id } = await cClient.call('collaboration.ask', { threadId: cThread, text: 'Still needed?' });
  await cClient.call('contacts.bot.forward', { threadId: bot.threadId, id, contact: c.core.contacts.find(aId)!.name, want: 'share' });
  const received = (side: TestCore) => side.core.contacts.requests.list().find(row => row.direction === 'in' && row.remoteId === id);
  await waitFor(() => received(a)?.status === 'pending', 10000);
  const saved = x.core.contacts.requests.save.bind(x.core.contacts.requests);
  let reopened = false;
  x.core.contacts.requests.save = rows => {
    if (rows.some(row => row.remoteId === id && row.status === 'pending')) reopened = true;
    saved(rows);
  };
  intercept(a, 'hand', async send => {
    const reply = await send();
    if (received(a)?.status === 'pending') {
      await cClient.call('contacts.cancelRequest', { id });
      await waitFor(() => received(a)?.status === 'cancelled', 10000);
    }
    return reply;
  });
  await moveTo([a, x], a, x, aClient, c);
  expect(received(x)?.status).toBe('cancelled');
  expect(reopened).toBe(false);
}, 60000);

test('an accepted request and the relation it creates between snapshot and move reach the host', async () => {
  const { a, x, c, aClient, cClient, aId, cId, ids: [id], incoming } = await asked(['Can we talk?', 'Later']);
  const mine = await project(c, cClient, 'mine');
  const cThread = await thread(cClient, mine.id, 'Guest work');
  await cClient.call('contacts.update', { coreId: aId, trusted: true });
  c.core.contacts.grant({ coreId: aId, projectId: mine.id });
  remoteOn(c, cThread);
  const send = a.core.coordination.request.bind(a.core.coordination);
  a.core.coordination.request = async (peer, method, params, options) => {
    if (method === 'contact.move' && requestOn(a, id)?.status === 'pending') {
      await cClient.call('contacts.bot.connect', { threadId: contactsBot(c.core)!.threadId, id: incoming('Can we talk?')[0]!.id, target: cThread });
      await waitFor(() => requestOn(a, id)?.status === 'accepted', 10000);
    }
    return send(peer, method, params, options);
  };
  await moveTo([a, x], a, x, aClient, c);
  expect(x.core.contacts.relations.of(cId).map(row => row.requestId)).toEqual([id]);
  expect(requestOn(x, id)?.status).toBe('accepted');
}, 60000);

test('a late refusal replaces the pending request already imported by the host during the inbox copy', async () => {
  const { a, x, c, aClient, cId, ids: [id] } = await asked(['Can you share?', 'Still open']);
  a.core.contacts.messages.receive(cId, { id: 'line', text: 'Ready' });
  let imported = false;
  intercept(a, 'messages', async send => {
    const reply = await send();
    imported = requestOn(x, id)?.status === 'pending';
    a.core.contacts.requests.answered(cId, { id, status: 'refused', decidedBy: 'owner', reason: 'Private' }, []);
    return reply;
  });
  await moveTo([a, x], a, x, aClient, c);
  expect(imported).toBe(true);
  expect(requestOn(x, id)).toMatchObject({ status: 'refused', reason: 'Private' });
}, 60000);

test('a grant revoked on either side during the inbox copy stays revoked on retry', async () => {
  const { a, x, c, aClient, xClient, cClient, aId, cId } = await setup(cores);
  await cClient.call('contacts.join', { link: (await xClient.call('contacts.invite', {})).link });
  await waitFor(() => x.core.contacts.linked(cId), 10000);
  const first = await project(a, aClient, 'first');
  const second = await project(a, aClient, 'second');
  const third = await project(a, aClient, 'third');
  const renewed = await project(a, aClient, 'renewed');
  const shared = await project(a, aClient, 'independent');
  await xClient.call('contacts.grant', { coreId: cId, machine: aId, projectId: shared.id });
  for (const p of [first, second, shared, renewed]) a.core.contacts.grantHere({ coreId: cId, projectId: p.id, readThreads: true });
  a.core.contacts.messages.receive(cId, { id: 'line', text: 'Ready' });
  intercept(a, 'messages', async send => {
    const reply = await send();
    x.core.contacts.revoke({ coreId: cId, machine: aId, projectId: first.id });
    a.core.contacts.revoke({ coreId: cId, projectId: second.id });
    a.core.contacts.revoke({ coreId: cId, projectId: shared.id });
    x.core.contacts.revoke({ coreId: cId, machine: aId, projectId: renewed.id });
    const original = a.core.contacts.find(cId)!.grants.find(row => row.projectId === renewed.id)!.grantedAt;
    a.core.contacts.revoke({ coreId: cId, projectId: renewed.id });
    const clock = spyOn(Date, 'now').mockReturnValue(original);
    try { a.core.contacts.grantHere({ coreId: cId, projectId: renewed.id }); }
    finally { clock.mockRestore(); }
    a.core.contacts.grantHere({ coreId: cId, projectId: third.id });
    return reply;
  });
  await moveTo([a, x], a, x, aClient, c);
  expect(x.core.contacts.find(cId)?.grants).toMatchObject([
    { projectId: shared.id, readThreads: false }, { projectId: renewed.id, readThreads: false }, { projectId: third.id, readThreads: false },
  ]);
}, 60000);

test.each(['a new', 'an existing', 'a simultaneous'])('a conversation ended during the inbox copy stays closed on retry with %s link', async link => {
  const { a, x, c, aClient, xClient, cClient, aId, xId, cId } = await setup(cores);
  const linked = link !== 'a new';
  const admission = a.core.contacts.find(cId)!.addedAt;
  if (linked) {
    await cClient.call('contacts.join', { link: (await xClient.call('contacts.invite', {})).link });
    await waitFor(() => x.core.contacts.linked(cId), 10000);
    // Independent links created in the same millisecond still have different owners.
    if (link === 'a simultaneous') x.core.contacts.put({ ...x.core.contacts.find(cId)!, addedAt: admission });
  }
  const local = await thread(aClient, (await project(a, aClient, 'alpha')).id, 'Alpha');
  const other = await thread(xClient, (await project(x, xClient, 'xray')).id, 'Xray');
  const mine = await project(c, cClient, 'mine');
  const remote = await thread(cClient, mine.id, 'Guest');
  const second = await thread(cClient, mine.id, 'Second');
  const old = { id: 'crel_old', requestId: 'creq_old' };
  a.core.contacts.relations.add({ ...old, coreId: cId, contact: 'C', local: { threadId: local, title: 'Alpha' }, remote: c.core.coordination.describe(remote) });
  c.core.contacts.relations.add({ ...old, coreId: linked ? xId : aId, contact: 'Team', local: { threadId: remote, title: 'Guest' }, remote: a.core.coordination.describe(local) });
  a.core.contacts.relations.add({ id: 'crel_second', requestId: 'creq_second', coreId: cId, contact: 'C', local: { threadId: local, title: 'Alpha' }, remote: c.core.coordination.describe(second) });
  for (let i = 0; i < 6; i++) a.core.contacts.messages.receive(cId, { id: 'line-' + i, text: 'Ready' });
  let batches = 0;
  intercept(a, 'messages', async send => {
    const reply = await send();
    if (++batches === 1) {
      x.core.contacts.relations.end(row => row.id === 'crel_second', 'Closed on the host');
      x.core.contacts.relations.add({ id: 'crel_new', requestId: 'creq_new', coreId: cId, contact: 'C', local: { threadId: other, title: 'Xray' }, remote: c.core.coordination.describe(remote) });
      a.core.contacts.relations.end(row => row.id === old.id, 'Closed during the move');
    }
    return reply;
  });
  await moveTo([a, x], a, x, aClient, c);
  expect(batches).toBe(2);
  expect(x.core.contacts.relations.of(cId).map(row => row.id)).toEqual(['crel_new']);
  await waitFor(() => !c.core.contacts.relations.find(old.id), 10000);
  if (linked) {
    const member = x.core.group.peers().find(peer => peer.coreId === aId)!;
    await x.core.contacts.groupLink.handed(member, { action: 'cancel', contact: cId, admission });
    expect(x.core.contacts.has(cId)).toBe(true);
  }
}, 60000);

test('a withdrawal received before the second host imports the snapshot wins', async () => {
  const { a, x, c, aClient, ids: [id], incoming } = await asked(['During the second move', 'Another question']);
  const y = await thirdMember(a, x);
  const members = [a, x, y];
  await moveTo(members, a, x, aClient, c);
  const request = x.core.coordination.request.bind(x.core.coordination);
  x.core.coordination.request = (peer, method, params) => method === 'contact.cancel'
    ? Promise.reject(new Error('old link gone')) : request(peer, method, params);
  intercept(x, 'hand', async send => {
    await aClient.call('contacts.cancelRequest', { id });
    await waitFor(() => requestOn(a, id)?.cancelTo === undefined, 10000);
    return send();
  });
  await moveTo(members, x, y, aClient, c);
  expect(requestOn(y, id)?.status).toBe('cancelled');
  await waitFor(() => incoming('During the second move')[0]?.status === 'cancelled', 10000);
}, 90000);

test('an ask created after the snapshot moves to the host before release', async () => {
  const { a, x, c, aClient, aThread, cId, incoming } = await asked(['Before move', 'Another request']);
  let id = '';
  intercept(a, 'hand', async send => {
    const reply = await send();
    if (!id) {
      // The old link cannot deliver the ask. The new host must take it.
      a.core.contacts.flush = () => {};
      id = a.core.contacts.requests.ask({ threadId: aThread, contact: cId, text: 'After snapshot' }).id;
    }
    return reply;
  });
  await moveTo([a, x], a, x, aClient, c);
  expect(id).not.toBe('');
  expect(requestOn(x, id)).toMatchObject({ status: 'pending' });
  await waitFor(() => incoming('After snapshot').length === 1, 10000);
  expect(await aClient.call('contacts.cancelRequest', { id })).toEqual({ cancelled: true });
  await waitFor(() => incoming('After snapshot')[0]?.status === 'cancelled', 10000);
}, 60000);

test('withdrawing a second relayed ask preserves the original conversation before and after the answer', async () => {
  const { a, x, c, aClient, aThread, cThread, cId, xId } = await group(true);
  const ask = (text: string) => aClient.call('collaboration.ask', { threadId: aThread, target: `${cId}/${cThread}`, text });
  const first = await ask('Open the conversation');
  await waitFor(() => requestOn(a, first.id)?.status === 'accepted', 10000);
  const original = x.core.contacts.relations.of(cId)[0]!;
  expect(original.requestId).toBe(first.id);
  intercept(x, 'answer', async () => { throw new Error('member offline'); });
  const second = await ask('While the member is offline');
  await waitFor(() => requestOn(x, second.id)?.status === 'accepted', 10000);
  await aClient.call('contacts.cancelRequest', { id: second.id });
  await waitFor(() => requestOn(x, second.id)?.status === 'cancelled', 10000);
  expect(x.core.contacts.relations.of(cId)).toEqual([original]);
  const send = c.core.coordination.request.bind(c.core.coordination);
  let hold = true;
  c.core.coordination.request = (peer, method, params) => hold && method === 'contact.answer'
    ? Promise.reject(new Error('waiting for the host')) : send(peer, method, params);
  const third = await ask('While the host is offline');
  const copy = () => c.core.contacts.requests.list().find(row => row.remoteId === third.id);
  await waitFor(() => copy()?.status === 'accepted', 10000);
  await aClient.call('contacts.cancelRequest', { id: third.id });
  await waitFor(() => requestOn(x, third.id)?.status === 'cancelled', 10000);
  hold = false;
  c.core.contacts.flush(xId);
  await waitFor(() => !copy()?.pendingSend, 10000);
  expect(x.core.contacts.relations.untold(cId)).toEqual([]);
  expect(c.core.contacts.relations.of(xId).map(row => row.id)).toEqual([original.id]);
}, 60000);
