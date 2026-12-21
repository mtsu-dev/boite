import { afterEach, expect, test, vi } from 'vitest';
import { defaultCoordinationConfig, RpcErrorCode } from '@boite/contracts';
import { FakeClient } from './fake-client';
import { contactState, FAKE_CONTACT_INVITE } from './fake-client/contacts';
import { deliverContactAnswer, fakeCore } from './fake-client/coordination';
import { RpcFailure } from './client';
import { encodeInvite, inviteShare, readInvite } from './contact-link';

/*
 * The in-memory core's contacts: the seed `?fake=1` draws, the event every
 * change sends, and the refusals the real core answers with, field named
 * when `packages/core/src/contacts/store.ts` names one.
 */

const clients: FakeClient[] = [];
afterEach(() => { for (const client of clients.splice(0)) client.close(); });

test('a local invite names the LAN policy and file that blocked it', async () => {
  const { client } = await fake();
  const link = encodeInvite({ ...readInvite(FAKE_CONTACT_INVITE), v: 2, n: 'lan', u: 'http://192.168.1.30:4317', s: null });
  const guest = await client.call('contacts.join', { link });
  const file = 'admin-policy.json';
  client.changePolicy({ ...await client.call('policy.get', {}), present: true, file, values: { network: { lan: false } }, locked: ['network.lan'] });
  await expect(client.call('contacts.invite', { lan: true })).rejects.toMatchObject({
    code: RpcErrorCode.Refused, data: { policy: 'network.lan', file },
  });
  expect((await client.call('contacts.invite', { share: false })).via).toBe('tailnet');
  const blocked = { code: RpcErrorCode.Refused, data: { policy: 'network.lan', file } };
  await expect(client.call('contacts.update', { coreId: guest.coreId, url: 'http://192.168.1.31:4317' })).rejects.toMatchObject(blocked);
  client.changePolicy({ ...await client.call('policy.get', {}), values: { network: { contacts: false } }, locked: ['network.contacts'] });
  await expect(client.call('contacts.update', { coreId: guest.coreId, url: 'http://pc.tail1234.ts.net:3773' })).rejects.toMatchObject({
    code: RpcErrorCode.Refused, data: { policy: 'network.contacts', file },
  });
  client.changePolicy({ ...await client.call('policy.get', {}), values: { network: { lan: false } }, locked: ['network.lan'] });
  await client.call('contacts.remove', { coreId: guest.coreId });
  await expect(client.call('contacts.join', { link })).rejects.toMatchObject(blocked);
});

test('repairing a contact address over plain HTTP accepts only tailnet and loopback IP literals outside the LAN', async () => {
  const { client } = await fake();
  const { coreId } = await client.call('contacts.join', { link: FAKE_CONTACT_INVITE });
  for (const url of ['http://203.0.113.4:8080', 'http://[2001:db8::4]:8080', 'http://100.128.0.1']) {
    await expect(client.call('contacts.update', { coreId, url })).rejects.toMatchObject({
      code: RpcErrorCode.InvalidParams, data: { field: 'url' },
    });
  }
  for (const url of ['http://100.64.0.1', 'http://[fd7a:115c:a1e0::4]', 'http://127.0.0.1', 'http://[::1]', 'https://203.0.113.4']) {
    await client.call('contacts.update', { coreId, url });
    expect((await client.call('contacts.get', {})).contacts.find(row => row.coreId === coreId)?.url).toBe(url);
  }
});

test('a Release applies the Contacts switch hold to contact operations', async () => {
  const client = new FakeClient({ delayMs: 0, version: '2.0.0' });
  clients.push(client);
  await client.connect();
  const off = { code: RpcErrorCode.Refused, data: { reason: 'contacts-off' } };
  expect((await client.call('settings.get', { stored: true })).contacts).toBe(true);
  expect((await client.call('contacts.get', {})).contacts).toHaveLength(1);
  expect(await client.call('collaboration.contacts', { threadId: 't-trace' })).toEqual([]);
  await expect(client.call('contacts.invite', {})).rejects.toMatchObject(off);
  await expect(client.call('collaboration.ask', { threadId: 't-trace', contact: 'Chris', text: 'Read this project' })).rejects.toMatchObject(off);
  await expect(client.call('agents.builtin.ensure', { kind: 'contacts' })).rejects.toMatchObject(off);
  await expect(client.call('contacts.update', { coreId: 'core-chris', trusted: true })).rejects.toMatchObject(off);
  await expect(client.call('contacts.update', { coreId: 'core-chris', url: 'http://pc.tail1234.ts.net:3773' })).rejects.toMatchObject(off);
});

async function fake(): Promise<{ client: FakeClient; events: () => number }> {
  const client = new FakeClient({ delayMs: 0 });
  clients.push(client);
  await client.connect();
  let heard = 0;
  client.on('contacts.updated', () => { heard += 1; });
  return { client, events: () => heard };
}

async function routedClients() {
  const [source, gateway, outside] = ['source', 'gateway', 'outside'].map(name => new FakeClient({ delayMs: 0, coreId: `core-${name}`, coreName: name }));
  clients.push(source!, gateway!, outside!);
  await Promise.all(clients.map(client => client.connect()));
  await source!.call('group.create', { name: 'Work' });
  await gateway!.call('group.join', { invite: (await source!.call('group.invite', {})).invite });
  await outside!.call('contacts.join', { link: (await gateway!.call('contacts.invite', { share: false })).link });
  for (const client of clients) await client.call('contacts.settings', { settings: { minTier: 2 } });
  await outside!.call('contacts.grant', { coreId: 'core-gateway', projectId: 'p-boite', readThreads: true });
  return { source: source!, gateway: gateway!, outside: outside! };
}

test('a group conversation without a grant uses the same mailbox after owner approval', async () => {
  const { source, outside } = await routedClients();
  await outside.call('contacts.revoke', { coreId: 'core-gateway', projectId: 'p-boite' });
  await outside.call('agents.builtin.ensure', { kind: 'contacts' });
  const ask = { threadId: 't-trace', target: 'core-outside/t-trace', text: 'Can we talk?' };
  const first = await source.call('collaboration.ask', ask);
  await outside.call('contacts.decide', { id: first.id, accept: true });
  const follow = await source.call('collaboration.ask', { ...ask, text: 'Which notes?' });
  const incoming = (await outside.call('collaboration.get', { threadId: ask.threadId })).messages.at(-1);
  expect(incoming).toMatchObject({ id: follow.followUp?.letterId, text: 'Which notes?', from: { coreId: 'core-gateway' } });
  expect(incoming?.from.threadId).toMatch(/^cmb_/);
});

test('a trusted ask at the relation limit waits for the Operator', async () => {
  const { gateway, outside } = await routedClients();
  await outside.call('agents.builtin.ensure', { kind: 'contacts' });
  await outside.call('contacts.update', { coreId: 'core-gateway', trusted: true });
  const state = contactState(fakeCore('core-outside')!);
  const template = state.relations![0]!;
  state.relations = Array.from({ length: 64 }, (_, i) => ({ ...template, coreId: 'core-gateway', id: 'existing-' + i }));
  const ask = await gateway.call('collaboration.ask', { threadId: 't-trace', target: 'core-outside/t-trace', text: 'Can we talk?' });
  expect(ask.status).toBe('pending');
  expect(state.requests.find(row => row.id === ask.id)).toMatchObject({ status: 'pending', stage: 'bot' });
  expect(state.relations).toHaveLength(64);
});

test('updating a contact preserves both local and group project offers and notifies the recipient', async () => {
  const {gateway, outside} = await routedClients();
  await gateway.call('contacts.grant', {coreId: 'core-outside', projectId: 'p-boite'});
  await gateway.call('contacts.grant', {coreId: 'core-outside', machine: 'core-source', projectId: 'p-boite'});
  const offered = (await outside.call('contacts.get', {})).contacts.find(contact => contact.coreId === 'core-gateway')!.offers;
  expect(offered.map(offer => offer.sharedProject)).toEqual([
    {ownerCoreId: 'core-gateway', coreId: 'core-gateway', projectId: 'p-boite'},
    {ownerCoreId: 'core-gateway', coreId: 'core-source', projectId: 'p-boite'},
  ]);
  let events = 0; outside.on('contacts.updated', () => {events++;});
  for (const update of [{name: 'Renamed contact'}, {trusted: true}]) {
    await gateway.call('contacts.update', {coreId: 'core-outside', ...update});
    expect((await outside.call('contacts.get', {})).contacts.find(contact => contact.coreId === 'core-gateway')!.offers).toEqual(offered);
  }
  expect(events).toBe(2);
});

test('a group contact keeps both sides of its exchange in the initiating conversation', async () => {
  const { source, gateway, outside } = await routedClients();
  expect((await source!.call('collaboration.contacts', { threadId: 't-trace' })).map(contact => contact.coreId)).toContain('core-outside');
  const target = (await source!.call('collaboration.directory', { threadId: 't-trace' })).agents.find(agent => agent.coreId === 'core-outside' && agent.threadId === 't-trace')!;
  expect(target).toBeDefined();
  const sent = await source!.call('collaboration.send', { threadId: 't-trace', to: target, text: 'Which port is free?', requestId: 'routed-question' });
  const received = (await outside!.call('collaboration.get', { threadId: 't-trace' })).messages.find(letter => letter.id === sent.id)!;
  expect(received.from.coreId).toBe('core-gateway');
  expect(received.from.threadId).not.toBe('t-trace');
  const answer = await outside!.call('collaboration.send', { threadId: 't-trace', to: received.from, text: 'Port 8080 is free.', replyTo: sent.id, requestId: 'routed-answer' });
  expect(answer.createdAt).toBeGreaterThan(sent.createdAt);
  const mine = (await source!.call('collaboration.get', { threadId: 't-trace' })).messages;
  expect(mine.map(letter => letter.id)).toEqual([sent.id, answer.id]);
  expect(mine[1]).toMatchObject({ from: { coreId: 'core-outside', threadId: 't-trace' }, to: { coreId: 'core-source', threadId: 't-trace' }, status: 'delivered' });
  // As the core: routed contact mail outside a shared project holds the recipient.
  expect((await source!.call('threads.get', { threadId: 't-trace' })).contactHold).toEqual({ contacts: [mine[1]!.contact!.name] });
  expect((await gateway!.call('collaboration.get', { threadId: 't-trace' })).messages).toEqual([]);
  // A request that names no contact needs the Operator to pick one; one that names it goes out through the gateway.
  await expect(source!.call('collaboration.ask', { threadId: 't-trace', text: 'x' })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  await source!.call('agents.builtin.ensure', { kind: 'contacts' });
  const operator = (await source!.call('contacts.get', {})).bot!.threadId;
  const asked = await source!.call('collaboration.ask', { threadId: operator, contact: 'outside', text: 'An agent for the notes project' });
  expect(asked.from.coreId).toBe('core-source');
  const incoming = (await outside!.call('contacts.get', {})).requests.find(request => request.id === asked.id)!;
  expect(incoming.from.coreId).toBe('core-gateway');
  await outside!.call('contacts.decide', { id: incoming.id, accept: true, projectId: 'p-notes' });
  expect((await source!.call('collaboration.get', { threadId: operator })).messages.at(-1)).toMatchObject({ origin: 'contact', to: { coreId: 'core-source', threadId: operator } });
  // The Operator reads what each contact opened; an ordinary thread reads names only.
  expect((await source!.call('collaboration.contacts', { threadId: operator })).find(contact => contact.coreId === 'core-outside')!.projects).toContain('notes');
  expect((await source!.call('collaboration.contacts', { threadId: 't-trace' })).find(contact => contact.coreId === 'core-outside')!.projects).toEqual([]);
  await outside!.call('contacts.revoke', { coreId: 'core-gateway', projectId: 'p-boite' });
  await expect(source!.call('collaboration.send', { threadId: 't-trace', to: target, text: 'No longer allowed', requestId: 'routed-revoked' })).rejects.toBeInstanceOf(RpcFailure);
});

test.each([
  ['accepted', 'owner', 'Chris opened its project "website" to you.'],
  ['accepted', 'match', "Chris's Boite automatically opened its project \"website\" to you."],
  ['accepted', 'concierge', "Chris's Boite automatically opened its project \"website\" to you."],
  ['refused', 'owner', 'Chris refused your request: Not available.'],
  ['refused', 'concierge', "Chris's Boite automatically refused your request: Not available."],
  ['refused', undefined, "Chris's Boite refused your request: Not available."],
] as const)('contact answer attribution: %s by %s', async (status, decidedBy, expected) => {
  const { client } = await fake();
  const { coreId } = await client.call('collaboration.identity', {});
  const seeded = (await client.call('contacts.get', {})).requests.find(request => request.direction === 'out')!;
  // Automatic and historical replies have no RPC producer in the fake: deliver its existing seed.
  deliverContactAnswer(fakeCore(coreId)!, {
    ...seeded, from: { ...seeded.from, threadId: 't-trace' }, status, decidedBy, reason: 'Not available.'
  });
  const answer = (await client.call('collaboration.get', { threadId: 't-trace' })).messages.at(-1)!;
  expect(answer).toMatchObject({ origin: 'contact', text: expected, status: 'delivered' });
});

test('a delivered contact answer still restricts tools after the next turn', async () => {
  const { client } = await fake();
  const { id: threadId } = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
  const updated: unknown[] = [];
  client.on('thread.updated', thread => { if (thread.id === threadId) updated.push(thread); });
  const { coreId } = await client.call('collaboration.identity', {});
  const seeded = (await client.call('contacts.get', {})).requests.find(request => request.direction === 'out')!;
  deliverContactAnswer(fakeCore(coreId)!, {
    ...seeded, from: { ...seeded.from, threadId }, status: 'refused', reason: 'Unavailable.',
  });
  expect((await client.call('collaboration.get', { threadId })).messages.at(-1)?.status).toBe('delivered');
  expect(await client.call('threads.get', { threadId })).toMatchObject({ contactToolsHeld: true });
  expect(updated).toContainEqual(expect.objectContaining({ contactToolsHeld: true }));
  await client.call('turns.start', { threadId, prompt: 'Continue working' });
  await client.settled();
  client.becomes('agent', threadId);
  await expect(client.call('windows.list', { threadId })).rejects.toMatchObject({
    code: RpcErrorCode.Refused, data: { threadId },
  });
  client.becomes('owner');
  await client.call('threads.trustContactHistory', { threadId });
  expect(updated).toContainEqual(expect.objectContaining({ contactToolsHeld: false }));
  client.becomes('agent', threadId);
  await expect(client.call('windows.list', { threadId })).resolves.toBeDefined();
});

test('a direct contact preserves mutual-trust sends, search and transcript grants', async () => {
  const source = new FakeClient({ delayMs: 0, coreId: 'core-source', coreName: 'source' });
  const target = new FakeClient({ delayMs: 0, coreId: 'core-target', coreName: 'target' });
  clients.push(source, target);
  await Promise.all(clients.map(client => client.connect()));
  await source.call('contacts.join', { link: (await target.call('contacts.invite', { share: false })).link });
  const from = await source.call('collaboration.identity', {}), to = await target.call('collaboration.identity', {});
  await source.call('collaboration.trust', { peer: to });
  await target.call('collaboration.trust', { peer: { ...from, readThreads: true } });
  const address = { coreId: to.coreId, threadId: 't-trace' };
  const transcript = await source.call('collaboration.read', { threadId: 't-trace', target: address });
  expect(transcript.entries.length).toBeGreaterThan(0);
  const query = transcript.entries.find(entry => entry.role === 'user' && entry.text.length > 1)!.text;
  expect((await source.call('collaboration.search', { threadId: 't-trace', query })).matches).toContainEqual(expect.objectContaining({ ...address, matched: expect.arrayContaining(['chat']) }));
  const sent = await source.call('collaboration.send', { threadId: 't-trace', to: address, text: 'Use the trusted link', requestId: 'mutual-trust' });
  expect(sent.status).toBe('delivered');
  expect(sent.contact).toBeUndefined();
  expect((await source.call('collaboration.contacts', { threadId: 't-trace' })).map(contact => contact.coreId)).toContain(to.coreId);
  for (const client of [source, target]) await client.call('contacts.settings', { settings: { minTier: 2 } });
  await source.call('agents.builtin.ensure', { kind: 'contacts' });
  expect((await source.call('collaboration.ask', { threadId: 't-trace', contact: to.coreId, text: 'Open another project' })).coreId).toBe(to.coreId);
});

test('an expired routed letter updates the initiating sender copy', async () => {
  const { source, outside } = await routedClients();
  await outside.call('collaboration.configure', { threadId: 't-trace', config: { ...defaultCoordinationConfig(), paused: true } });
  const sent = await source.call('collaboration.send', { threadId: 't-trace', to: { coreId: 'core-outside', threadId: 't-trace' }, text: 'Deliver before expiry', requestId: 'routed-expiry' });
  expect(sent.status).toBe('received');
  const changed: string[] = [];
  // The core sends a thread's team changes to the clients subscribed to it.
  await source.call('threads.subscribe', { threadId: 't-trace' });
  source.on('collaboration.changed', event => { changed.push(event.threadId); });
  const clock = vi.spyOn(fakeCore('core-outside')!, 'now').mockReturnValue(sent.expiresAt + 1);
  try {
    await outside.call('collaboration.configure', { threadId: 't-trace', config: defaultCoordinationConfig() });
    expect((await outside.call('collaboration.get', { threadId: 't-trace' })).messages.find(letter => letter.id === sent.id)?.status).toBe('expired');
    expect((await source.call('collaboration.get', { threadId: 't-trace' })).messages.find(letter => letter.id === sent.id)?.status).toBe('expired');
    expect(changed).toContain('t-trace');
  } finally { clock.mockRestore(); }
});

test('a mailbox reply respects the gateway model tier even with a direct contact to the gateway', async () => {
  const { source, gateway, outside } = await routedClients();
  const sent = await source.call('collaboration.send', { threadId: 't-trace', to: { coreId: 'core-outside', threadId: 't-trace' }, text: 'Ask the outside worker', requestId: 'tier-question' });
  const incoming = (await outside.call('collaboration.get', { threadId: 't-trace' })).messages.find(letter => letter.id === sent.id)!;
  await gateway.call('contacts.settings', { settings: { minTier: 1 } });
  await expect(outside.call('collaboration.send', { threadId: 't-trace', to: incoming.from, text: 'This reply is below the gateway tier', replyTo: sent.id, requestId: 'tier-answer' })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  expect((await source.call('collaboration.get', { threadId: 't-trace' })).messages.map(letter => letter.id)).toEqual([sent.id]);
});

async function refusal(call: Promise<unknown>): Promise<{ code: number; field?: unknown }> {
  try {
    await call;
  } catch (error) {
    if (error instanceof RpcFailure) return { code: error.code, field: (error.data as { field?: unknown } | undefined)?.field };
    throw error;
  }
  throw new Error('the call was expected to fail');
}

test('the seed is Chris, connected, with one project each way and one request waiting', async () => {
  const { client } = await fake();
  const state = await client.call('contacts.get', {});
  expect(state.contacts.map(contact => [contact.name, contact.link, contact.grants.length, contact.offers.length])).toEqual([['Chris', 'connected', 1, 1]]);
  expect(state.contacts[0]!.fingerprint.split(' ')).toHaveLength(8);
  expect(state.requests.filter(request => request.status === 'pending').map(request => request.direction)).toEqual(['in']);
  expect(state.settings.minTier).toBe(1);
});

test('rename, trust, read grant and revoke answer the contact and send contacts.updated', async () => {
  const { client, events } = await fake();
  const [chris] = (await client.call('contacts.get', {})).contacts;
  const projectId = chris!.grants[0]!.projectId;
  expect((await client.call('contacts.update', { coreId: chris!.coreId, name: '  Chris B  ' })).name).toBe('Chris B');
  expect((await client.call('contacts.update', { coreId: chris!.coreId, trusted: true })).trusted).toBe(true);
  expect((await client.call('contacts.grant', { coreId: chris!.coreId, projectId, readThreads: true })).grants[0]!.readThreads).toBe(true);
  expect((await client.call('contacts.revoke', { coreId: chris!.coreId, projectId })).grants).toEqual([]);
  // Like the core, a project that was not open closes without a refusal.
  expect((await client.call('contacts.revoke', { coreId: chris!.coreId, projectId })).grants).toEqual([]);
  expect(events()).toBe(5);
  // The requests carry the new name: they show the contact as this owner calls it.
  expect((await client.call('contacts.get', {})).requests.every(request => request.contact === 'Chris B')).toBe(true);
  // The core's `text()` checks a name: blank or over 100 characters, and its error names no field.
  expect(await refusal(client.call('contacts.update', { coreId: chris!.coreId, name: ' ' }))).toEqual({ code: RpcErrorCode.InvalidParams, field: undefined });
  expect(await refusal(client.call('contacts.update', { coreId: chris!.coreId, name: 'c'.repeat(101) }))).toEqual({ code: RpcErrorCode.InvalidParams, field: undefined });
  expect((await client.call('contacts.update', { coreId: chris!.coreId, name: 'c'.repeat(100) })).name).toHaveLength(100);
  // Two contacts never share a name, whatever its case.
  const dana = await client.call('contacts.join', { link: FAKE_CONTACT_INVITE });
  expect(await refusal(client.call('contacts.update', { coreId: dana.coreId, name: 'C'.repeat(100) }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'name' });
  // Only a contact this core dials takes a new origin, checked like an invitation's.
  expect(await refusal(client.call('contacts.update', { coreId: chris!.coreId, url: 'http://pc.tail1234.ts.net:3773' }))).toEqual({ code: RpcErrorCode.Refused, field: 'url' });
  expect(await refusal(client.call('contacts.update', { coreId: dana.coreId, url: 'ftp://pc.tail1234.ts.net' }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'url' });
  expect((await client.call('contacts.update', { coreId: dana.coreId, url: 'http://dana-desk.tail9c1e.ts.net:8777/' })).url).toBe('http://dana-desk.tail9c1e.ts.net:8777');
  expect(await refusal(client.call('contacts.grant', { coreId: chris!.coreId, projectId: 'nope' }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'projectId' });
  expect(await refusal(client.call('contacts.update', { coreId: 'core-nobody', trusted: true }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'coreId' });
});

test('accepting opens the picked project to the asker; refusing without a reason declines; only a pending incoming request of a listed contact is decided', async () => {
  const { client } = await fake();
  const state = await client.call('contacts.get', {});
  const pending = state.requests.find(request => request.status === 'pending')!;
  // A blank reason fails the core's `text()`: no field named.
  expect(await refusal(client.call('contacts.decide', { id: pending.id, accept: false, reason: '  ' }))).toEqual({ code: RpcErrorCode.InvalidParams, field: undefined });
  // Another machine of the group already opened its own p-notes: accepting still opens this core's.
  const member = new FakeClient({ delayMs: 0, coreId: 'machine-b' });
  clients.push(member);
  await member.connect();
  await client.call('group.create', { name: 'Home' });
  await member.call('group.join', { invite: (await client.call('group.invite', {})).invite });
  await client.call('contacts.grant', { coreId: state.contacts[0]!.coreId, projectId: 'p-notes', machine: 'machine-b' });
  const accepted = await client.call('contacts.decide', { id: pending.id, accept: true, projectId: 'p-notes' });
  expect([accepted.status, accepted.decidedBy, accepted.project?.name]).toEqual(['accepted', 'owner', 'notes']);
  const chris = (await client.call('contacts.get', {})).contacts[0]!;
  expect(chris.grants.map(grant => [grant.projectId, grant.readThreads, grant.machine ?? null])).toEqual(expect.arrayContaining([['p-notes', false, null], ['p-notes', false, 'machine-b']]));
  expect(await refusal(client.call('contacts.decide', { id: pending.id, accept: false, reason: 'late' }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'id' });
  const out = state.requests.find(request => request.direction === 'out')!;
  expect(await refusal(client.call('contacts.decide', { id: out.id, accept: true, projectId: 'p-notes' }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'id' });

  const other = (await fake()).client;
  const declined = await other.call('contacts.decide', { id: pending.id, accept: false });
  expect([declined.status, declined.reason]).toEqual(['refused', 'The owner declined this request.']);

  // A removed contact takes its requests along: nothing of it is left to accept.
  const removed = (await fake()).client;
  await removed.call('contacts.remove', { coreId: pending.coreId });
  expect((await removed.call('contacts.get', {})).requests.filter(request => request.coreId === pending.coreId)).toEqual([]);
  expect(await refusal(removed.call('contacts.decide', { id: pending.id, accept: true, projectId: 'p-notes' }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'id' });
});

test('an invitation shares the machine only with a key; join refuses this core\'s own link, an expired one and a second join; eight words', async () => {
  const { client } = await fake();
  const shared = await client.call('contacts.invite', {});
  expect(shared.link.startsWith('boite://contact#')).toBe(true);
  expect(shared.share.status).toBe('created');
  // Someone already on this owner's Tailscale gets the link alone, key or not.
  const alone = await client.call('contacts.invite', { share: false });
  expect([alone.share, inviteShare(alone.link)]).toEqual([{ status: 'none' }, null]);
  expect(await refusal(client.call('contacts.invite', { share: 'no' as never }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'share' });
  // The core's fix: an `acls` rule naming this machine, never a grant to `autogroup:self`.
  const { policyFix } = (await client.call('contacts.get', {})).tailscale;
  expect(policyFix).toContain('"acls"');
  expect(policyFix).toContain('"dst":["100.101.102.103:8777"]');
  expect(policyFix).not.toContain('autogroup:self');
  const cleared = await client.call('contacts.tailscaleKey', { key: null });
  expect([cleared.apiKey, cleared.policy, cleared.policyFix]).toEqual([false, 'unknown', undefined]);
  const manual = await client.call('contacts.invite', {});
  expect(manual.share).toMatchObject({ status: 'manual' });
  expect(await refusal(client.call('contacts.tailscaleKey', { key: 'hunter2' }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'key' });
  // Like the core's `checkApiKey`: ten to two hundred characters after the prefix.
  expect(await refusal(client.call('contacts.tailscaleKey', { key: 'tskey-api-x' }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'key' });
  expect((await client.call('contacts.tailscaleKey', { key: 'tskey-api-0123456789' })).policy).toBe('open');

  expect(await refusal(client.call('contacts.join', { link: 'https://example.com' }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'link' });
  expect(await refusal(client.call('contacts.join', { link: manual.link }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'link' });
  const expired = encodeInvite({ ...readInvite(FAKE_CONTACT_INVITE), e: 1 });
  expect(await refusal(client.call('contacts.join', { link: expired }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'link' });
  const joined = await client.call('contacts.join', { link: FAKE_CONTACT_INVITE });
  expect([joined.role, joined.machine, joined.fingerprint.split(' ').length]).toEqual(['guest', 'dana-laptop', 8]);
  expect(joined.coreId).toBe('core-dana');
  expect(await refusal(client.call('contacts.join', { link: FAKE_CONTACT_INVITE }))).toEqual({ code: RpcErrorCode.Refused, field: undefined });
  expect((await client.call('contacts.get', {})).contacts).toHaveLength(2);
  await client.call('contacts.remove', { coreId: joined.coreId });
  expect((await client.call('contacts.get', {})).contacts.map(contact => contact.name)).toEqual(['Chris']);
});

test('a cancelled invitation joins no other core, and a joined one counts no more at the inviter', async () => {
  const host = new FakeClient({ delayMs: 0, coreId: 'core-host', coreName: 'host-pc' });
  const guest = new FakeClient({ delayMs: 0, coreId: 'core-guest', coreName: 'guest-pc' });
  clients.push(host, guest);
  await Promise.all([host.connect(), guest.connect()]);
  const kept = await host.call('contacts.invite', { share: false });
  const dropped = await host.call('contacts.invite', { share: false });
  expect((await guest.call('contacts.join', { link: kept.link })).coreId).toBe('core-host');
  expect((await host.call('contacts.get', {})).invitations).toBe(1);
  await guest.call('contacts.remove', { coreId: 'core-host' });
  expect(await host.call('contacts.cancelInvites', {})).toEqual({ cancelled: 1 });
  expect(await refusal(guest.call('contacts.join', { link: dropped.link }))).toEqual({ code: RpcErrorCode.Refused, field: undefined });
  expect(await refusal(guest.call('contacts.join', { link: kept.link }))).toEqual({ code: RpcErrorCode.Refused, field: undefined });
  expect((await guest.call('contacts.get', {})).contacts.map(contact => contact.coreId)).toEqual(['core-chris']);
});

test('a local network invitation is a version 2 link to the private address, without share or Funnel, and both sides keep the contact as a local network one', async () => {
  const host = new FakeClient({ delayMs: 0, coreId: 'core-host', coreName: 'host-pc' });
  const guest = new FakeClient({ delayMs: 0, coreId: 'core-guest', coreName: 'guest-pc' });
  clients.push(host, guest);
  await Promise.all([host.connect(), guest.connect()]);
  expect((await host.call('contacts.get', {})).lan).toEqual({ url: 'http://192.168.1.42:8777', blocked: null });
  expect(await refusal(host.call('contacts.invite', { lan: 'yes' as never }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'lan' });
  expect(await refusal(host.call('contacts.invite', { lan: true, internet: true }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'lan' });
  const invite = await host.call('contacts.invite', { lan: true, share: false });
  expect([invite.via, invite.share]).toEqual(['lan', { status: 'none' }]);
  expect(readInvite(invite.link)).toMatchObject({ v: 2, n: 'lan', u: 'http://192.168.1.42:8777', s: null });
  expect((await host.call('contacts.get', {})).funnel).toBeNull();
  expect(await guest.call('contacts.join', { link: invite.link })).toMatchObject({ coreId: 'core-host', role: 'guest', url: 'http://192.168.1.42:8777', lan: true });
  expect((await host.call('contacts.get', {})).contacts.find(contact => contact.coreId === 'core-guest')).toMatchObject({ role: 'host', lan: true });
});

test('the tier takes 1, 2 or 3; an agent asks a contact by name and lists what each opened, unless its thread stays on this machine', async () => {
  const { client } = await fake();
  // `t-trace` runs echo, tier 2: the seeded minimum of 1 refuses it.
  expect(await refusal(client.call('collaboration.ask', { threadId: 't-trace', contact: 'Chris', text: 'An agent on the website' }))).toEqual({ code: RpcErrorCode.Refused, field: 'threadId' });
  expect(await client.call('contacts.settings', { settings: { minTier: 3 } })).toEqual({ minTier: 3 });
  expect(await refusal(client.call('contacts.settings', { settings: { minTier: 4 as never } }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'settings.minTier' });
  // An ordinary thread reads the names; what each opened is the Operator's to read.
  // It also reads the threads it is already in touch with there, at the address it writes to.
  expect(await client.call('collaboration.contacts', { threadId: 't-trace' })).toEqual([{ name: 'Chris', coreId: 'core-chris', projects: [], link: 'connected', relations: [{ address: 'Chris/chris-thread-embed', title: 'Embed Boite in the website' }] }]);
  await client.call('agents.builtin.ensure', { kind: 'contacts' });
  const operator = (await client.call('contacts.get', {})).bot!.threadId;
  expect((await client.call('collaboration.contacts', { threadId: operator }))[0]!.projects).toEqual(['website']);
  const asked = await client.call('collaboration.ask', { threadId: 't-trace', contact: 'chris', text: 'An agent on the website' });
  expect([asked.direction, asked.status, asked.contact]).toEqual(['out', 'pending', 'Chris']);
  // Any case, and a name's spaces written as hyphens, like `boite threads ask`.
  await client.call('contacts.update', { coreId: 'core-chris', name: 'Chris Brown' });
  expect((await client.call('collaboration.ask', { threadId: 't-trace', contact: 'CHRIS-brown', text: 'Docs' })).contact).toBe('Chris Brown');
  expect(await refusal(client.call('collaboration.ask', { threadId: 't-trace', contact: 'Nobody', text: 'x' }))).toEqual({ code: RpcErrorCode.InvalidParams, field: 'contact' });
  expect(await refusal(client.call('collaboration.ask', { threadId: 't-trace', contact: 'Chris Brown', text: '  ' }))).toEqual({ code: RpcErrorCode.InvalidParams, field: undefined });

  await client.call('collaboration.configure', { threadId: 't-trace', config: { ...defaultCoordinationConfig(), mode: 'off' } });
  expect(await client.call('collaboration.contacts', { threadId: 't-trace' })).toEqual([]);
  await client.call('collaboration.configure', { threadId: 't-trace', config: { ...defaultCoordinationConfig(), remote: false } });
  expect(await client.call('collaboration.contacts', { threadId: 't-trace' })).toEqual([]);
  expect(await refusal(client.call('collaboration.ask', { threadId: 't-trace', contact: 'Chris Brown', text: 'Docs' }))).toEqual({ code: RpcErrorCode.Refused, field: 'threadId' });
});

test.each(['sender', 'recipient'])('a queued message waits while the %s policy disables Contacts', async side => {
  const { gateway, outside } = await routedClients();
  const locked = side === 'sender' ? gateway : outside;
  const policy = await locked.call('policy.get', {});
  const coreId = 'core-outside';
  gateway.setContactConnected(coreId, false);
  await gateway.call('contacts.message', { coreId, text: 'Ready?', requestId: 'waiting' });
  locked.changePolicy({ ...policy, present: true, file: 'policy.json', values: { network: { contacts: false } }, locked: ['network.contacts'] });
  gateway.setContactConnected(coreId, true);
  expect((await gateway.call('contacts.history', { coreId })).messages[0]?.status).toBe('pending');
  expect((await outside.call('contacts.history', { coreId: 'core-gateway' })).messages).toHaveLength(0);
  locked.changePolicy(policy);
  gateway.setContactConnected(coreId, false);
  gateway.setContactConnected(coreId, true);
  expect((await gateway.call('contacts.history', { coreId })).messages[0]?.status).toBe('delivered');
});

test('only delivered shared chat reaches the Operator, who replies to the mention without consuming unread mail', async () => {
  const { gateway, outside } = await routedClients();
  await outside.call('agents.builtin.ensure', { kind: 'contacts' });
  const threadId = (await outside.call('contacts.get', {})).bot!.threadId;
  const target = { threadId, coreId: 'core-gateway' };
  const coreId = 'core-outside';
  await gateway.call('contacts.message', { coreId, requestId: 'old', text: 'Private' });
  const first = await gateway.call('contacts.message', { coreId, requestId: 'context', text: 'Check the docs', chat: 'human' });
  await gateway.call('contacts.message', { coreId, requestId: 'm'.repeat(128), text: 'OK?', chat: 'mention' });
  const page = await outside.call('contacts.bot.chat', target);
  expect(page.messages.map(m => m.text)).toEqual(['Check the docs', 'OK?']);
  expect((await outside.call('contacts.get', {})).contacts.find(c => c.coreId === target.coreId)?.latest?.unread).toBe(3);
  await expect(outside.call('contacts.bot.chat', { ...target, threadId: 't-trace' })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  const mention = page.messages[1]!.seq;
  const reply = { ...target, mention, text: 'Yes' };
  const answer = await outside.call('contacts.bot.reply', reply);
  expect(answer.id.length).toBeLessThanOrEqual(128);
  expect((await outside.call('contacts.bot.reply', reply)).id).toBe(answer.id);
  const delta = await gateway.call('contacts.history', { coreId, after: first.seq, pending: [first.seq] });
  expect(delta.messages.map(m => m.chat)).toEqual(['mention', 'operator']);
  expect(delta.updates).toEqual([{ seq: first.seq, status: 'delivered' }]);
  const work = { ...target, mention, project: 'p-boite', brief: 'Check docs' };
  const card = await outside.call('contacts.bot.work', work);
  if (!('questionId' in card)) throw Error('expected approval');
  expect((await outside.call('questions.list', { threadId })).map(q => q.id)).toContain(card.questionId);
  await outside.call('questions.answer', { threadId, questionId: card.questionId, optionIds: ['refuse'] });
  await expect(outside.call('contacts.bot.work', work)).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  await gateway.call('contacts.message', { coreId, requestId: 'again', text: 'Please retry', chat: 'mention' });
  work.mention = (await outside.call('contacts.bot.chat', target)).messages.at(-1)!.seq;
  const approved = await outside.call('contacts.bot.work', work);
  if (!('questionId' in approved)) throw Error('expected approval');
  expect(await outside.call('contacts.bot.work', work)).toEqual(approved);
  await outside.call('questions.answer', { threadId, questionId: approved.questionId, optionIds: ['accept'] });
  expect(await outside.call('contacts.bot.work', work)).toHaveProperty('threadId');
  await outside.call('contacts.update', { coreId: target.coreId, trusted: true });
  await gateway.call('contacts.message', { coreId, requestId: 'trusted', text: 'Try again', chat: 'mention' });
  work.mention = (await outside.call('contacts.bot.chat', target)).messages.at(-1)!.seq;
  const started = await outside.call('contacts.bot.work', work);
  expect(started).toHaveProperty('threadId');
  expect(await outside.call('contacts.bot.work', work)).toEqual(started);
});

test('a full inbox explains the pending send until the recipient reads', async () => {
  const { gateway, outside } = await routedClients();
  const coreId = 'core-outside';
  const peer = contactState(fakeCore(coreId)!).contacts.find(row => row.coreId === 'core-gateway')!;
  peer.latest = { text: 'Previous', at: 1, unread: 2000 };
  await gateway.call('contacts.message', { coreId, text: 'Hello', requestId: 'full' });
  const latest = async () => (await gateway.call('contacts.history', { coreId })).messages[0];
  expect(await latest()).toMatchObject({ status: 'pending', inboxFull: true });
  await outside.call('contacts.read', { coreId: 'core-gateway', through: 2000 });
  expect((await latest())?.status).toBe('delivered');
  expect(await latest()).not.toHaveProperty('inboxFull');
});

test('reconnecting flushes private messages once, skipping cancelled messages', async () => {
  const { gateway, outside } = await routedClients();
  const request = { coreId: 'core-outside', text: 'Ready?', requestId: 'first' };
  const cancelled = { ...request, requestId: 'second' };
  gateway.setContactConnected(request.coreId, false);
  const first = await gateway.call('contacts.message', request);
  expect(first.status).toBe('pending');
  await gateway.call('contacts.message', cancelled);
  expect(await gateway.call('contacts.cancelMessage', cancelled)).toEqual({ cancelled: true });
  gateway.setContactConnected(request.coreId, true);
  expect((await gateway.call('contacts.history', { coreId: request.coreId })).messages.map(row => row.status)).toEqual(['delivered', 'cancelled']);
  expect(await gateway.call('contacts.message', request)).toMatchObject({ seq: first.seq, status: 'delivered' });
  expect((await outside.call('contacts.history', { coreId: 'core-gateway' })).messages).toMatchObject([{ id: 'first', direction: 'in' }]);
});

test('invalid private message ids and history cursors fail before changing the inbox', async () => {
  const { client } = await fake();
  const topic = (await client.call('contacts.get', {})).relations![0]!;
  const coreId = topic.coreId;
  const bad = { coreId, requestId: null as unknown as string };
  const invalid = { code: RpcErrorCode.InvalidParams };
  await expect(client.call('contacts.message', { ...bad, text: 'invalid' })).rejects.toMatchObject(invalid);
  await expect(client.call('contacts.cancelMessage', bad)).rejects.toMatchObject(invalid);
  await expect(client.call('contacts.topicHistory', { coreId, threadId: topic.local.threadId, remoteThreadId: topic.remote.threadId, before: 0 })).rejects.toMatchObject(invalid);
  expect((await client.call('contacts.history', { coreId })).messages).toEqual([]);
});
