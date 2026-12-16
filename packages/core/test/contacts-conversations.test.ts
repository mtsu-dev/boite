import { afterEach, expect, spyOn, test } from 'bun:test';
import type { AgentLetter, ContactRequest } from '@boite/contracts';
import { agentsCommand } from '../src/agents-cli.ts';
import type { AgentFact } from '../src/agents/runtime.ts';
import type { CoreClient } from '../src/client.ts';
import { contactsBotOf } from './contacts-fixture.ts';
import { startTestCore, testProject, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

/*
 * Conversations between two owners' agents once their Contacts mochis put
 * them in touch: an exact target routed without a mochi turn, a follow-up
 * through a live relation, the destinations a thread reads, and an outgoing
 * request the owner cancels on both sides.
 */

const cores: TestCore[] = [];
const spies: { mockRestore(): void }[] = [];
afterEach(async () => {
  for (const spy of spies.splice(0)) spy.mockRestore();
  for (const core of cores.splice(0)) await core.stop();
});

async function thread(h: TestCore, client: CoreClient, projectId: string, title: string): Promise<string> {
  const account = (await client.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
  const id = (await client.call('threads.create', { projectId, providerId: 'echo', accountId: account.id, title })).id;
  h.core.coordination.configure(id, { mode: 'brief', remote: true, resources: '', paused: false });
  return id;
}

/** Two owners linked as contacts, each with a Contacts mochi, a project and a thread; the mochis' wakes are recorded, never run. */
async function linked() {
  const host = await startTestCore(), guest = await startTestCore();
  cores.push(host, guest);
  host.core.contacts.selfUrl = async () => host.url;
  for (const side of [host, guest]) side.core.contacts.setSettings({ minTier: 2 });
  const hostClient = await host.connect(), guestClient = await guest.connect();
  const hostId = host.core.coordination.card().coreId, guestId = guest.core.coordination.card().coreId;
  await guestClient.call('contacts.join', { link: (await hostClient.call('contacts.invite', {})).link });
  await waitFor(() => host.core.contacts.linked(guestId));
  const hostBot = await contactsBotOf(host, hostClient), guestBot = await contactsBotOf(guest, guestClient);
  await waitFor(() => guest.core.contacts.find(hostId)?.bot !== undefined && host.core.contacts.find(guestId)?.bot !== undefined, 10000);
  const hostProject = await testProject(host, hostClient), guestProject = await testProject(guest, guestClient);
  const facts = (h: TestCore): AgentFact[] => {
    const seen: AgentFact[] = [];
    const spy = spyOn(h.core.workforce, 'fact');
    spy.mockImplementation((_agentId, fact) => { seen.push(fact); return true; });
    spies.push(spy);
    return seen;
  };
  return {
    host, guest, hostClient, guestClient, hostId, guestId, hostBot, guestBot, hostFacts: facts(host), guestFacts: facts(guest), hostProject,
    hostName: guest.core.contacts.find(hostId)!.name, guestName: host.core.contacts.find(guestId)!.name,
    hostThread: await thread(host, hostClient, hostProject.id, 'Docs upkeep'),
    guestThread: await thread(guest, guestClient, guestProject.id, 'Release notes'),
  };
}

const lettersOf = (h: TestCore, threadId: string): AgentLetter[] => h.core.coordination.get(threadId).messages;
const incomingOf = (h: TestCore, remoteId: string) => h.core.contacts.requests.list().find(request => request.direction === 'in' && request.remoteId === remoteId);
const cards = (h: TestCore) => (h.core.journal.getSetting('contacts:cards') as Record<string, { kind: string; requestId: string }> | undefined) ?? {};
const dashed = (name: string) => name.replace(/\s+/g, '-');

test('an exact target of a contact not trusted goes to its owner\'s card with no mochi turn; their Accept connects; a follow-up to that thread goes straight through as a letter; a contact-only ask still goes to the mochi', async () => {
  const { host, guest, hostClient, guestClient, hostBot, hostFacts, hostName, hostThread, guestThread } = await linked();

  const asked = await guestClient.call('collaboration.ask', { threadId: guestThread, target: `${dashed(hostName)}/${hostThread}`, text: 'Where are the port docs?' });
  expect(asked).toMatchObject({ want: 'talk', status: 'pending', target: { threadId: hostThread } });
  await waitFor(() => incomingOf(host, asked.id)?.stage === 'owner', 10000);
  const incoming = incomingOf(host, asked.id)!;
  // The owner reads the exact plan; no mochi turn was spent on it.
  expect(incoming.plan).toMatchObject({ kind: 'connect', thread: { threadId: hostThread, title: 'Docs upkeep' } });
  expect(hostFacts.some(fact => fact.key === `contacts-in-${incoming.id}`)).toBe(false);
  const [questionId] = Object.entries(cards(host)).find(([, card]) => card.requestId === incoming.id)!;
  await hostClient.call('questions.answer', { threadId: hostBot.threadId, questionId, optionIds: ['accept'] });
  await waitFor(() => guest.core.contacts.relations.list().length === 1, 10000);
  expect(host.core.contacts.requests.list().find(request => request.id === incoming.id)).toMatchObject({ status: 'accepted', decidedBy: 'owner' });
  // The thread here reads the first question itself.
  expect(lettersOf(host, hostThread).some(letter => letter.origin === 'contact' && letter.text.includes('Where are the port docs?'))).toBe(true);

  // A follow-up to the same thread: no request crosses, nobody approves again, and its text arrives.
  const before = host.core.contacts.requests.list().length;
  const follow = await guestClient.call('collaboration.ask', { threadId: guestThread, target: `${dashed(hostName)}/${hostThread}`, text: 'And the TLS ones?' });
  expect(follow).toMatchObject({ status: 'accepted', relation: { remote: { threadId: hostThread } } });
  expect(follow.followUp?.letterId).toBeString();
  await waitFor(() => lettersOf(host, hostThread).some(letter => letter.id === follow.followUp!.letterId && letter.text === 'And the TLS ones?'), 10000);
  expect(host.core.contacts.requests.list().length).toBe(before);
  expect(guest.core.contacts.requests.list().some(request => request.text === 'And the TLS ones?')).toBe(false);

  // The CLI says where the text went.
  const printed: string[] = [];
  await agentsCommand(guestClient, guestThread, ['ask', '--to', `${dashed(hostName)}/${hostThread}`, 'One more:', 'the proxy page?'], { wait: false }, lines => { printed.push(...lines); });
  expect(printed.join('\n')).toContain(`for ${dashed(hostName)}/${hostThread}`);

  // Naming only the contact is another topic: its mochi picks the thread, nothing is guessed from the relation.
  const other = await guestClient.call('collaboration.ask', { threadId: guestThread, contact: hostName, text: 'Who reviews the changelog?' });
  expect(other.followUp).toBeUndefined();
  await waitFor(() => incomingOf(host, other.id) !== undefined, 10000);
  expect(incomingOf(host, other.id)).toMatchObject({ stage: 'bot', status: 'pending' });
  expect(hostFacts.some(fact => fact.key === `contacts-in-${incomingOf(host, other.id)!.id}`)).toBe(true);
}, 60000);

test('a trusted contact\'s exact target in an opened project connects at once; an unavailable target goes to the mochi; the agent reads its open destinations', async () => {
  const { host, guest, hostClient, guestClient, hostId, guestId, hostBot, hostFacts, hostName, hostThread, guestThread } = await linked();
  await hostClient.call('contacts.update', { coreId: guestId, trusted: true });
  host.core.contacts.grant({ coreId: guestId, projectId: host.core.journal.getThread(hostThread)!.projectId! });

  const asked = await guestClient.call('collaboration.ask', { threadId: guestThread, target: `${dashed(hostName)}/${hostThread}`, text: 'Can we pair on the docs?' });
  await waitFor(() => guest.core.coordination.get(guestThread).requests!.find(request => request.id === asked.id)?.status === 'accepted', 10000);
  const incoming = incomingOf(host, asked.id)!;
  expect(incoming).toMatchObject({ status: 'accepted', decidedBy: 'bot', relation: { local: { threadId: hostThread } } });
  expect(hostFacts.some(fact => fact.key === `contacts-in-${incoming.id}`)).toBe(false);

  // The asking thread reads where it may write now.
  const contacts = await guestClient.call('collaboration.contacts', { threadId: guestThread });
  expect(contacts.find(entry => entry.coreId === hostId)?.relations).toEqual([{ address: `${dashed(hostName)}/${hostThread}`, title: 'Docs upkeep' }]);
  const printed: string[] = [];
  await agentsCommand(guestClient, guestThread, ['contacts'], { wait: false }, lines => { printed.push(...lines); });
  expect(printed.join('\n')).toContain(`boite threads send ${dashed(hostName)}/${hostThread}`);

  // The mochi's own thread is no target: the request goes to the mochi, which reads why.
  const odd = await guestClient.call('collaboration.ask', { threadId: guestThread, target: `${dashed(hostName)}/${hostBot.threadId}`, text: 'Talk to your Operator directly' });
  await waitFor(() => incomingOf(host, odd.id) !== undefined, 10000);
  const routed = incomingOf(host, odd.id)!;
  expect(routed).toMatchObject({ stage: 'bot', status: 'pending' });
  expect(hostFacts.find(fact => fact.key === `contacts-in-${routed.id}`)?.text).toContain('not available');
}, 60000);

test('the owner cancels a pending outgoing request: it ends here and at the contact, whose card closes; a request still with this mochi ends here only', async () => {
  const { host, guest, hostClient, guestClient, hostName, hostThread, guestThread } = await linked();
  const changes: string[] = [];
  const off = guest.core.bus.onAny((name, payload) => { if (name === 'collaboration.changed') changes.push((payload as { threadId: string }).threadId); });

  const asked = await guestClient.call('collaboration.ask', { threadId: guestThread, target: `${dashed(hostName)}/${hostThread}`, text: 'Please look at the docs' });
  await waitFor(() => incomingOf(host, asked.id)?.stage === 'owner', 10000);
  const incoming = incomingOf(host, asked.id)!;
  expect(Object.values(cards(host)).some(card => card.requestId === incoming.id)).toBe(true);

  expect(await thrown(guestClient.call('contacts.cancelRequest', { id: 'creq_none' }))).toThrow('id');
  expect(await thrown(hostClient.call('contacts.cancelRequest', { id: incoming.id }))).toThrow('id');
  changes.length = 0;
  expect(await guestClient.call('contacts.cancelRequest', { id: asked.id })).toEqual({ cancelled: true });
  expect(guest.core.coordination.get(guestThread).requests!.find(request => request.id === asked.id)).toMatchObject({ status: 'cancelled' });
  expect(changes).toContain(guestThread);
  await waitFor(() => incomingOf(host, asked.id)?.status === 'cancelled', 10000);
  expect(Object.values(cards(host)).some(card => card.requestId === incoming.id)).toBe(false);
  // Its Accept is gone with it.
  expect(await thrown(hostClient.call('contacts.decide', { id: incoming.id, accept: true }))).toThrow('id');
  expect(await guestClient.call('contacts.cancelRequest', { id: asked.id })).toEqual({ cancelled: false });

  // A group can be unreachable for days. Expiring a withdrawal is not a refusal.
  const store = guest.core.contacts;
  const withdrawn = store.requests.list().find(row => row.id === asked.id)!;
  const ttl = spyOn(store, 'letterTtl').mockReturnValue(1000);
  const notify = spyOn(store.requests, 'notify').mockImplementation(() => {});
  spies.push(ttl, notify);
  store.requests.save([{ ...withdrawn, createdAt: 1, decidedAt: 2000, pendingCancel: true }]);
  store.requests.expire(2500);
  expect(store.requests.list()[0]?.pendingCancel).toBe(true);
  store.requests.expire(3001);
  expect(store.requests.list()[0]?.pendingCancel).toBeUndefined();
  expect(notify).not.toHaveBeenCalled();
  expect(store.requests.list()[0]?.status).toBe('cancelled');

  // Naming no contact: the request waits for this mochi and never left.
  const local = await guestClient.call('collaboration.ask', { threadId: guestThread, text: 'Anyone keeping a changelog?' });
  expect(local.stage).toBe('bot');
  expect(await guestClient.call('contacts.cancelRequest', { id: local.id })).toEqual({ cancelled: true });
  expect((await guestClient.call('contacts.get', {})).requests.find((request: ContactRequest) => request.id === local.id)).toMatchObject({ status: 'cancelled' });
  off();
}, 60000);

test('an ask cancelled while an earlier one is still on its way never reaches the contact; the earlier one still does', async () => {
  const { host, guest, guestClient, hostId, hostName, guestThread } = await linked();
  const store = guest.core.contacts as unknown as { flush: (coreId: string) => void };
  // Both asks wait to be sent, then leave in one pass.
  store.flush = () => {};
  const first = await guestClient.call('collaboration.ask', { threadId: guestThread, contact: hostName, text: 'First question' });
  const second = await guestClient.call('collaboration.ask', { threadId: guestThread, contact: hostName, text: 'Second question' });
  delete (store as { flush?: unknown }).flush;
  // The first send stalls until the second is cancelled.
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  let stalled = false;
  const request = guest.core.coordination.request.bind(guest.core.coordination);
  guest.core.coordination.request = (async (peer: Parameters<typeof request>[0], method: Parameters<typeof request>[1], params: Parameters<typeof request>[2]) => {
    if (method === 'contact.ask' && (params as { id?: unknown }).id === first.id) { stalled = true; await gate; }
    return request(peer, method, params);
  }) as typeof request;
  guest.core.contacts.flush(hostId);
  await waitFor(() => stalled, 10000);
  expect(await guestClient.call('contacts.cancelRequest', { id: second.id })).toEqual({ cancelled: true });
  release();
  await waitFor(() => incomingOf(host, first.id) !== undefined, 10000);
  await waitFor(() => guest.core.contacts.requests.list().find(row => row.id === second.id)?.pendingCancel === undefined, 10000);
  expect(incomingOf(host, second.id)).toBeUndefined();
  expect(incomingOf(host, first.id)).toMatchObject({ status: 'pending' });
}, 60000);

test('a contact accepts an ask after its owner cancelled it, before the cancel arrived: the relation ends on both sides and the asking thread reads it cancelled', async () => {
  const { host, guest, hostClient, guestClient, hostBot, hostId, hostName, hostThread, guestThread } = await linked();
  // The cancel cannot reach the host for now.
  let lost = true;
  const request = guest.core.coordination.request.bind(guest.core.coordination);
  guest.core.coordination.request = ((peer, method, params) => method === 'contact.cancel' && lost ? Promise.reject(new Error('offline')) : request(peer, method, params)) as typeof request;
  const asked = await guestClient.call('collaboration.ask', { threadId: guestThread, target: `${dashed(hostName)}/${hostThread}`, text: 'Pair on the port docs?' });
  await waitFor(() => incomingOf(host, asked.id)?.stage === 'owner', 10000);
  expect(await guestClient.call('contacts.cancelRequest', { id: asked.id })).toEqual({ cancelled: true });
  const incoming = incomingOf(host, asked.id)!;
  const [questionId] = Object.entries(cards(host)).find(([, card]) => card.requestId === incoming.id)!;
  await hostClient.call('questions.answer', { threadId: hostBot.threadId, questionId, optionIds: ['accept'] });
  await waitFor(() => incomingOf(host, asked.id)?.status === 'accepted', 10000);
  // The answer reaches the guest, which keeps no relation for it.
  await waitFor(() => guest.core.contacts.relations.untold(hostId).length === 1 || host.core.contacts.relations.list().length === 0, 10000);
  lost = false;
  guest.core.contacts.flush(hostId);
  await waitFor(() => host.core.contacts.relations.list().length === 0 && guest.core.contacts.relations.untold(hostId).length === 0, 10000);
  expect(guest.core.contacts.relations.list()).toEqual([]);
  expect(guest.core.coordination.get(guestThread).requests!.find(entry => entry.id === asked.id)).toMatchObject({ status: 'cancelled' });
  expect(lettersOf(guest, guestThread).some(letter => letter.text.includes('put you in touch'))).toBe(false);
  await waitFor(() => guest.core.contacts.requests.list().find(row => row.id === asked.id)?.pendingCancel === undefined, 10000);
}, 60000);
