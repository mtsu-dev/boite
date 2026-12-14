import { afterEach, expect, test } from 'bun:test';
import { botView } from '../src/contacts/bot.ts';
import { contactsBotOf } from './contacts-fixture.ts';
import { waitFor, type TestCore } from './harness.ts';
import { botsHome, project, remoteOn, requestOn, setup, thread } from './contacts-group-fixture.ts';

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
