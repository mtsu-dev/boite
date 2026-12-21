import { afterEach, expect, test } from 'bun:test';
import type { CoreClient } from '../src/client.ts';
import { botView } from '../src/contacts/bot.ts';
import { contactsBotOf } from './contacts-fixture.ts';
import { waitFor, type TestCore } from './harness.ts';
import { project, remoteOn, requestOn, setup, thread } from './contacts-group-fixture.ts';

/*
 * The member that holds a contact sends the Mochis host's asks only when its
 * own roster names that host (`route.held`). A roster the host changed while
 * that member was away reaches it at a later group round: the host's ask
 * waits for it instead of ending, for a while. A member that does not read
 * the asking machine as the host never sends its ask.
 */

const cores: TestCore[] = [];
afterEach(async () => {
  for (const core of cores.splice(0)) await core.stop();
});

type Rounds = { syncPending(): Promise<void> };

/** A and X in a group without a Mochis host, C a contact A holds because X cannot reach it, a thread on X, and a Contacts mochi on X. */
async function heldByA() {
  const sides = await setup(cores);
  const { a, x, c, xClient, cClient, cId } = sides;
  const xThread = await thread(xClient, (await project(x, xClient, 'xray')).id, 'Xray work');
  remoteOn(x, xThread);
  await contactsBotOf(c, cClient);
  await contactsBotOf(x, xClient);
  x.core.contacts.selfUrl = async () => 'http://127.0.0.1:9';
  await waitFor(() => botView(x.core).contacts.some(contact => contact.coreId === cId && contact.heldBy !== undefined), 20000);
  // Each refusal A signs for an ask X sends through it.
  let refusals = 0;
  const hostAsks = a.core.contacts.hostAsks, sendFor = hostAsks.sendFor.bind(hostAsks);
  hostAsks.sendFor = (peer, payload) => {
    try { return sendFor(peer, payload); } catch (error) { refusals += 1; throw error; }
  };
  const asked = (words: string) => c.core.contacts.requests.list().some(request => request.direction === 'in' && request.text === words);
  return { ...sides, xThread, name: a.core.contacts.find(cId)!.name, refusals: () => refusals, asked };
}

/** No roster passes between A and X while `apart()` holds, as when A was away when X's changed; X then hosts the Mochis in its own roster only. */
async function split(a: TestCore, x: TestCore, xClient: CoreClient, xId: string, apart: () => boolean) {
  for (const side of [a, x]) {
    const real = side.core.coordination.request.bind(side.core.coordination);
    side.core.coordination.request = (peer, operation, payload) => apart() && operation === 'group.sync' ? Promise.reject(new Error('unreachable: test')) : real(peer, operation, payload);
  }
  await xClient.call('group.botsHome', { coreId: xId });
  expect(x.core.group.roleOf('botsHome')).toBe(xId);
  expect(a.core.group.roleOf('botsHome')).toBeNull();
}

test('the Mochis host\'s ask waits while the member that holds the contact still reads an older roster, and goes once its roster names the host', async () => {
  const { a, x, xClient, xId, xThread, name, refusals, asked } = await heldByA();
  let apart = true;
  await split(a, x, xClient, xId, () => apart);
  const ask = await xClient.call('collaboration.ask', { threadId: xThread, contact: name, text: 'Who runs the build farm?' });
  // A refuses it more than once: X keeps it all along, and C never hears it from A meanwhile.
  await waitFor(() => { x.core.contacts.hostAsks.retry(); return refusals() >= 2 || requestOn(x, ask.id)?.status !== 'pending'; }, 20000);
  expect(requestOn(x, ask.id)).toMatchObject({ status: 'pending', pendingHolder: true });
  expect(requestOn(x, ask.id)!.reason).toBeUndefined();
  expect(asked('Who runs the build farm?')).toBe(false);
  // The next group round brings X's roster to A: A sends the ask as X's.
  apart = false;
  await waitFor(() => { void (x.core.group as unknown as Rounds).syncPending(); return a.core.group.roleOf('botsHome') === xId; }, 20000);
  await waitFor(() => { x.core.contacts.hostAsks.retry(); return requestOn(x, ask.id)?.pendingHolder === undefined; }, 20000);
  expect(requestOn(x, ask.id)!.status).toBe('pending');
  await waitFor(() => asked('Who runs the build farm?'), 20000);
}, 90000);

test('a member that does not read the asking machine as the Mochis host keeps refusing its asks: with no host the ask ends at once, and the host\'s own ends once its wait is over', async () => {
  const { a, x, xClient, xId, xThread, name, refusals, asked } = await heldByA();
  // (1) No machine hosts the Mochis: X's ask through A ends with A's refusal, as before.
  const none = await xClient.call('collaboration.ask', { threadId: xThread, contact: name, text: 'Is alpha on 8080?' });
  await waitFor(() => requestOn(x, none.id)?.status === 'refused', 10000);
  expect(requestOn(x, none.id)!.reason).toContain('route.held');
  // (2) X hosts them in its own roster only, and A never reads it: the ask waits, then ends with the same refusal.
  await split(a, x, xClient, xId, () => true);
  const before = refusals();
  const late = await xClient.call('collaboration.ask', { threadId: xThread, contact: name, text: 'Who runs the build farm?' });
  await waitFor(() => { x.core.contacts.hostAsks.retry(); return refusals() >= before + 2 || requestOn(x, late.id)?.status !== 'pending'; }, 20000);
  expect(requestOn(x, late.id)!.status).toBe('pending');
  x.core.contacts.hostAsks.rosterWaitMs = 0;
  await waitFor(() => { x.core.contacts.hostAsks.retry(); return requestOn(x, late.id)?.status === 'refused'; }, 20000);
  expect(requestOn(x, late.id)!.reason).toContain('route.held');
  expect(a.core.group.roleOf('botsHome')).toBeNull();
  expect(asked('Is alpha on 8080?') || asked('Who runs the build farm?')).toBe(false);
}, 90000);
