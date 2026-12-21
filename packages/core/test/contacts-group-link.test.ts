import { afterEach, expect, test } from 'bun:test';
import type { CoordinationPeer } from '@boite/contracts';
import { memberThreadId } from '../src/contacts/member-address.ts';
import { moveInput } from '../src/contacts/group-link.ts';
import { awaitingImport, hands, heldLetter, HANDOVER_HOLD_MS, OLDER_HOLD_MS, pendingHands, saveHands } from '../src/contacts/handover.ts';
import { MAX_RELATIONS } from '../src/contacts/relations.ts';
import { botMoveId } from '../src/contacts/bot-home.ts';
import { contactsBot } from '../src/contacts/bot.ts';
import { contactsBotOf } from './contacts-fixture.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { botsHome, letters, named, project, remoteOn, requestOn, setup as groupSetup, storedBy, thread } from './contacts-group-fixture.ts';
import { thrown } from './settle.ts';
import { PeerHeld } from '../src/coordination-wire.ts';

const cores: TestCore[] = [];
afterEach(async () => {
  for (const core of cores.splice(0)) await core.stop();
});
const setup = () => groupSetup(cores);

const peerOf = (harness: TestCore, coreId: string): CoordinationPeer => harness.core.contacts.peers().find(peer => peer.coreId === coreId)!;

test('a Mochis host takes a member\'s contact: the contact follows it with its grants and pending request, reaches the member\'s projects through it, and sees only the group\'s name', async () => {
  const { a, x, c, aClient, cClient, aId, xId, cId } = await setup();
  const alpha = await project(a, aClient, 'alpha');
  const aThread = await thread(aClient, alpha.id, 'Alpha work');
  const mine = await project(c, cClient, 'mine');
  const cThread = await thread(cClient, mine.id, 'Guest work');
  await aClient.call('contacts.grant', { coreId: cId, projectId: alpha.id });
  await cClient.call('contacts.grant', { coreId: aId, projectId: mine.id });
  // C's Contacts bot sends A a request that is still pending when the link moves.
  const cBot = await contactsBotOf(c, cClient);
  const asked = await cClient.call('collaboration.ask', { threadId: cThread, text: 'Who runs alpha?' });
  await cClient.call('contacts.bot.forward', { threadId: cBot.threadId, id: asked.id, contact: c.core.contacts.find(aId)!.name, want: 'share' });
  await waitFor(() => a.core.contacts.requests.list().some(request => request.direction === 'in' && request.remoteId === asked.id), 10000);
  await waitFor(() => a.core.contacts.find(cId)?.offers.length === 1, 10000);
  // Both cores support group links, yet no Bots host stands between them: a letter keeps the 15 minute window.
  expect(c.core.contacts.letterTtl(aId)).toBeUndefined();
  expect(a.core.contacts.letterTtl(cId)).toBeUndefined();

  await aClient.call('contacts.message', { coreId: cId, requestId: 'owner-chat', text: 'Ready to move' });
  await waitFor(() => a.core.contacts.messages.history({coreId: cId}).messages[0]?.status === 'delivered');
  await botsHome(a, aClient, x, xId);
  await waitFor(() => c.core.contacts.find(xId) !== undefined && !a.core.contacts.has(cId), 20000);

  expect(x.core.contacts.messages.history({ coreId: cId }).messages).toMatchObject([{ direction: 'out', text: 'Ready to move' }]);
  expect((await cClient.call('contacts.history', {coreId: xId})).messages).toMatchObject([{ direction: 'in', text: 'Ready to move' }]);
  // (a) C names X now, A holds nothing, and X has C's link, grants and request.
  expect(c.core.contacts.find(aId)).toBeUndefined();
  expect(c.core.contacts.find(xId)).toMatchObject({ name: 'Team', machine: 'Team', role: 'guest', url: x.url, grants: [expect.objectContaining({ projectId: mine.id })] });
  await waitFor(() => x.core.contacts.linked(cId) && x.core.contacts.linkOf(cId) === 'connected', 10000);
  expect(x.core.contacts.find(cId)?.grants).toEqual([expect.objectContaining({ projectId: alpha.id, machine: aId, name: 'alpha' })]);
  const moved = x.core.contacts.requests.list().find(request => request.direction === 'in' && request.remoteId === asked.id)!;
  expect(moved).toMatchObject({ coreId: cId, status: 'pending' });
  expect(a.core.contacts.requests.list().some(request => request.coreId === cId)).toBe(false);
  expect(c.core.contacts.requests.list().find(request => request.id === asked.id)).toMatchObject({ coreId: xId, status: 'pending' });

  // A letter from C's bot thread (C's other threads write only once the bots put them in touch) reaches A's thread through X, at the alias X gives it.
  await waitFor(() => a.core.contacts.members.relayedOf(cId).length === 1, 10000);
  const out = await c.core.coordination.send({ threadId: cBot.threadId, to: { coreId: xId, threadId: memberThreadId(aId, aThread) }, text: 'Is alpha on 8080?', requestId: crypto.randomUUID() });
  await waitFor(() => letters(a, aThread).some(letter => letter.id === out.id), 10000);
  expect(letters(a, aThread).find(letter => letter.id === out.id)!.from.coreId).toBe(cId);
  // A letter to a group that may be off waits 7 days, not 15 minutes, and so does A's, which goes through its Bots host.
  expect(out.expiresAt - out.createdAt).toBe(7 * 24 * 3_600_000);
  expect(a.core.contacts.letterTtl(cId)).toBe(7 * 24 * 3_600_000);

  // The request settled on X reaches C under X's id.
  x.core.contacts.requests.settle(moved.id, false, undefined, 'Not now', 'owner');
  await waitFor(() => c.core.contacts.requests.list().find(request => request.id === asked.id)?.status === 'refused', 10000);

  // (e) C lists the group's name, and neither machine's host name is anywhere in what C stored.
  expect((await cClient.call('contacts.get', {})).contacts.map(contact => contact.name)).toEqual(['Team']);
  expect(storedBy(c)).not.toContain('pc-alpha');
  expect(storedBy(c)).not.toContain('pc-xray');
  // On X, the owner sees which member a relayed contact is held by; C is X's own now.
  expect((await x.core.contacts.state()).contacts.filter(contact => contact.coreId === cId).map(contact => contact.heldBy)).toEqual([undefined]);
}, 90000);

test('a full host leaves the hand unacknowledged and retries the missing conversation when space opens', async () => {
  const { a, x, c, aClient, xClient, cClient, aId, xId, cId } = await setup();
  a.core.contacts.groupLink.sweep = () => {};
  await cClient.call('contacts.join', { link: (await xClient.call('contacts.invite', {})).link });
  await waitFor(() => x.core.contacts.linked(cId), 10000);
  await botsHome(a, aClient, x, xId);
  const source = await thread(aClient, (await project(a, aClient, 'alpha')).id, 'Alpha');
  const remote = c.core.coordination.describe(await thread(cClient, (await project(c, cClient, 'mine')).id, 'Guest'));
  const relations = x.core.contacts.relations;
  for (let i = 0; i < MAX_RELATIONS - 1; i++) {
    relations.add({ coreId: cId, contact: 'Guest', id: 'existing-' + i, requestId: 'request-' + i,
      local: { threadId: 'local-' + i, title: 'Local' }, remote });
  }
  const member = x.core.group.peers().find(peer => peer.coreId === aId)!;
  const moved = { id: 'crel_move', requestId: 'creq_move', local: { threadId: source, title: 'Alpha' }, remote };
  const second = { ...moved, id: 'crel_second', requestId: 'creq_second', local: { threadId: 'other', title: 'Other' } };
  const shared = await project(a, aClient, 'shared');
  a.core.contacts.grantHere({ coreId: cId, projectId: shared.id });
  await x.core.contacts.groupLink.handed(member, { action: 'hand', contact: a.core.contacts.find(cId), requests: [], relations: [] });
  expect(x.core.contacts.find(cId)?.grants).toHaveLength(1);
  a.core.contacts.revoke({ coreId: cId, projectId: shared.id });
  const hand = () => x.core.contacts.groupLink.handed(member, {
    action: 'hand', contact: a.core.contacts.find(cId), requests: [], relations: [moved, second],
  });
  expect(await thrown(hand())).toThrow('at most 64 relations');
  expect(x.core.contacts.find(cId)?.grants).toHaveLength(0);
  expect(relations.find(moved.id)).toBeUndefined();
  expect(relations.find(second.id)).toBeUndefined();
  relations.end(row => row.id === 'existing-0', 'Free a slot', false);
  await hand();
  expect(relations.find(moved.id)?.local.threadId).toBe(memberThreadId(aId, source));
  expect(relations.find(second.id)?.local.threadId).toBe(memberThreadId(aId, 'other'));
  expect(relations.of(cId)).toHaveLength(MAX_RELATIONS);
}, 60000);

test('removing a member link withdraws only the grants and conversations it brought to an independent host link', async () => {
  const { a, x, c, aClient, xClient, cClient, aId, xId, cId } = await setup();
  await cClient.call('contacts.join', { link: (await xClient.call('contacts.invite', {})).link });
  await waitFor(() => x.core.contacts.linked(cId), 10000);
  a.core.contacts.groupLink.sweep = () => {};
  await botsHome(a, aClient, x, xId);
  const own = await project(x, xClient, 'own');
  const shared = await project(a, aClient, 'shared');
  x.core.contacts.grantHere({ coreId: cId, projectId: own.id });
  a.core.contacts.grantHere({ coreId: cId, projectId: shared.id });
  const member = x.core.group.peers().find(peer => peer.coreId === aId)!;
  const contact = a.core.contacts.find(cId)!;
  const remote = c.core.coordination.describe(await thread(cClient, (await project(c, cClient, 'mine')).id, 'Guest'));
  const relation = { id: 'crel_member', requestId: 'creq_member', local: { threadId: 'member', title: 'Alpha' }, remote };
  x.core.contacts.relations.add({ ...relation, coreId: cId, contact: 'Guest', id: 'crel_host', requestId: 'creq_host' });
  const hand = { action: 'hand', prepare: true, contact, requests: [], relations: [relation] };
  const { mergeId } = await x.core.contacts.groupLink.handed(member, hand) as { mergeId: string };
  expect(x.core.contacts.find(cId)?.grants).toMatchObject([{ projectId: own.id }]);
  const commit = () => x.core.contacts.groupLink.handed(member, { ...hand, moved: mergeId });
  await commit();
  expect(x.core.contacts.find(cId)?.grants).toHaveLength(2);
  expect(x.core.contacts.relations.of(cId)).toHaveLength(2);
  await waitFor(() => c.core.contacts.find(xId)?.offers.length === 2);
  await x.core.contacts.groupLink.handed(member, { action: 'cancel', contact: cId, admission: contact.addedAt });
  expect(x.core.contacts.find(cId)?.grants).toMatchObject([{ projectId: own.id }]);
  expect(x.core.contacts.relations.of(cId).map(row => row.id)).toEqual(['crel_host']);
  await waitFor(() => c.core.contacts.find(xId)?.offers.length === 1);
  expect(c.core.contacts.find(xId)?.offers).toMatchObject([{ projectId: own.id }]);
  await x.core.contacts.groupLink.handed(member, hand);
  expect(await thrown(commit())).toThrow('merge changed');
  expect(x.core.contacts.find(cId)?.grants).toMatchObject([{ projectId: own.id }]);
}, 30000);

test('an ask with a lost receipt waits for identity migration before an independent host retries it', async () => {
  const { a, x, c, aClient, xClient, cClient, xId, cId } = await setup();
  await cClient.call('contacts.join', { link: (await xClient.call('contacts.invite', {})).link });
  await waitFor(() => x.core.contacts.linked(cId), 10000);
  const local = await thread(aClient, (await project(a, aClient, 'alpha')).id, 'Alpha');
  remoteOn(a, local);
  await contactsBotOf(c, cClient);
  const real = a.core.coordination.request.bind(a.core.coordination);
  let beforeMove = 0;
  a.core.coordination.request = async (peer, op, payload) => {
    if (op === 'contact.move') {
      await x.core.contacts.requests.tell(cId, () => peerOf(x, cId), () => false);
      beforeMove = c.core.contacts.requests.list().filter(row => row.direction === 'in').length;
    }
    const reply = await real(peer, op, payload);
    if (op === 'contact.ask') throw new Error('test: lost ask receipt');
    return reply;
  };
  const { id } = await aClient.call('collaboration.ask', { threadId: local, contact: a.core.contacts.find(cId)!.name, text: 'Ready to move?' });
  const copies = () => c.core.contacts.requests.list().filter(row => row.remoteId === id);
  await waitFor(() => copies().length === 1);
  expect(requestOn(a, id)?.pendingSend).toBe(true);
  await botsHome(a, aClient, x, xId);
  await waitFor(() => !a.core.contacts.has(cId), 15000);
  expect(beforeMove).toBe(1);
  await waitFor(() => requestOn(x, id)?.status === 'pending' && !requestOn(x, id)?.pendingSend);
  expect(copies()).toMatchObject([{ coreId: xId }]);
}, 40000);

test.each(['answer', 'cancel', 'close'])('a contact can %s between move and commit on an independent link', async action => {
  const { a, x, c, aClient, xClient, cClient, aId, xId, cId } = await setup();
  const local = await thread(aClient, (await project(a, aClient, 'alpha')).id, 'Alpha');
  const remote = await thread(cClient, (await project(c, cClient, 'mine')).id, 'Guest');
  remoteOn(a, local);
  remoteOn(c, remote);
  const sender = action === 'cancel' ? cClient : aClient;
  const target = action === 'cancel' ? a : c;
  const origin = action === 'cancel' ? c : a;
  const destination = action === 'cancel' ? aId : cId;
  await contactsBotOf(target, action === 'cancel' ? aClient : cClient);
  const { id } = await sender.call('collaboration.ask', {
    threadId: action === 'cancel' ? remote : local, contact: origin.core.contacts.find(destination)!.name, text: 'Ready?',
  });
  const incoming = (side: TestCore) => side.core.contacts.requests.list().find(row => row.remoteId === id);
  await waitFor(() => !!incoming(target) && !requestOn(origin, id)?.pendingSend);
  if (action === 'close') {
    const relation = { id: 'crel_open', requestId: 'creq_open' };
    a.core.contacts.relations.add({ ...relation, coreId: cId, contact: 'Guest', local: { threadId: local, title: 'Alpha' }, remote: c.core.coordination.describe(remote) });
    c.core.contacts.relations.add({ ...relation, coreId: aId, contact: 'Team', local: { threadId: remote, title: 'Guest' }, remote: a.core.coordination.describe(local) });
  }
  await cClient.call('contacts.join', { link: (await xClient.call('contacts.invite', {})).link });
  await waitFor(() => x.core.contacts.linked(cId), 10000);
  const tell = () => c.core.contacts.requests.tell(xId, () => peerOf(c, xId), () => false);
  const real = a.core.coordination.request.bind(a.core.coordination);
  let queued = false;
  a.core.coordination.request = async (peer, op, payload) => {
    const reply = await real(peer, op, payload);
    if (op === 'contact.move') {
      // Drive the contact's queue explicitly while the member still awaits its move reply.
      const flush = c.core.contacts.flush;
      c.core.contacts.flush = () => {};
      try {
        if (action === 'answer') c.core.contacts.requests.settle(incoming(c)!.id, false, undefined, 'Private', 'owner');
        if (action === 'cancel') c.core.contacts.requests.cancel(id);
        if (action === 'close') c.core.contacts.relations.end(row => row.id === 'crel_open', 'Done');
        await tell().catch(() => {});
        queued = action === 'answer' ? !!incoming(c)?.pendingSend : action === 'cancel' ? !!requestOn(c, id)?.pendingCancel
          : c.core.contacts.relations.untold(xId).includes('crel_open');
      } finally { c.core.contacts.flush = flush; }
    }
    return reply;
  };
  await botsHome(a, aClient, x, xId);
  await waitFor(() => !a.core.contacts.has(cId), 10000);
  expect(queued).toBe(true);
  await tell();
  await tell();
  if (action === 'answer') {
    await waitFor(() => requestOn(a, id)?.status === 'refused');
    expect(requestOn(x, id)?.reason).toBe('Private');
    expect(incoming(c)?.pendingSend).toBeUndefined();
  } else if (action === 'cancel') {
    expect(incoming(x)?.status).toBe('cancelled');
    expect(requestOn(c, id)?.pendingCancel).toBeUndefined();
  } else {
    expect(x.core.contacts.relations.find('crel_open')).toBeUndefined();
    expect(c.core.contacts.relations.untold(xId)).toEqual([]);
  }
}, 30000);

test('a close waits behind the held acceptance that opens its relation', async () => {
  const { c, xClient, cClient, xId } = await setup();
  await cClient.call('contacts.join', { link: (await xClient.call('contacts.invite', {})).link });
  await waitFor(() => c.core.contacts.linked(xId), 10000);
  const remote = await thread(cClient, (await project(c, cClient, 'mine')).id, 'Guest');
  const relation = { id: 'crel_new', requestId: 'creq_new', coreId: xId, contact: 'Team', local: { threadId: remote, title: 'Guest' }, remote: { ...c.core.coordination.describe(remote), coreId: xId } };
  c.core.contacts.relations.add(relation);
  const rows = c.core.contacts.requests.list();
  rows.push({ id: 'creq_new', remoteId: 'creq_remote', direction: 'in', coreId: xId, contact: 'Team', text: 'Talk?', from: relation.remote,
    status: 'accepted', createdAt: Date.now(), decidedAt: Date.now(), decidedBy: 'owner', pendingSend: true, relation } as never);
  c.core.contacts.requests.save(rows);
  c.core.contacts.relations.end(row => row.id === 'crel_new', 'Done');
  const sent: string[] = [];
  let hold = true;
  c.core.coordination.request = async (_peer, op) => {
    sent.push(op);
    if (op === 'contact.answer' && hold) throw new PeerHeld();
    return { ok: true } as never;
  };
  const tell = () => c.core.contacts.requests.tell(xId, () => peerOf(c, xId), () => false);
  expect(await tell()).toBe(true);
  expect(sent).toEqual(['contact.answer']);
  expect(c.core.contacts.relations.untold(xId)).toEqual(['crel_new']);
  hold = false;
  expect(await tell()).toBe(false);
  expect(sent).toEqual(['contact.answer', 'contact.answer', 'contact.relation']);
  expect(c.core.contacts.relations.untold(xId)).toEqual([]);
}, 30000);

for (const interruption of ['prepare', 'move reply', 'commit'] as const) {
  test(`an independent link to an older contact needs proof of the move after a lost ${interruption}`, async () => {
    const { a, x, c, aClient, xClient, cClient, aId, xId, cId } = await setup();
    await cClient.call('contacts.join', { link: (await xClient.call('contacts.invite', {})).link });
    await waitFor(() => x.core.contacts.linked(cId), 10000);
    const move = c.core.contacts.groupLink.moved.bind(c.core.contacts.groupLink);
    c.core.contacts.groupLink.moved = async (peer, payload) => {
      const { card, signature } = payload as { card?: unknown; signature?: unknown };
      return move(peer, { card, signature }); // Older contacts ignore mergeId and expect a card even on a check.
    };
    const real = a.core.coordination.request.bind(a.core.coordination);
    const shared = await project(a, aClient, 'shared');
    a.core.contacts.grantHere({ coreId: cId, projectId: shared.id });
    let lost = false, moves = 0;
    const retries: boolean[] = [];
    a.core.coordination.request = async (peer, op, payload) => {
      const offer = payload as { action?: string; moved?: string; contact: { capabilities: unknown } };
      const hand = op === 'contact.hand' && offer.action === 'hand';
      if (hand) offer.contact.capabilities = { groupLink: 1, contactsBot: 1 };
      if (op === 'contact.move') moves++;
      if (hand && offer.moved && interruption === 'commit' && !lost) {
        lost = true;
        throw new Error('test: commit never reached the host');
      }
      const reply = await real(peer, op, payload);
      if (!lost && ((hand && interruption === 'prepare') || (op === 'contact.move' && interruption === 'move reply'))) {
        lost = true;
        throw new Error('test: reply lost');
      }
      if (hand && lost) retries.push((reply as { held: boolean }).held);
      return reply;
    };
    await botsHome(a, aClient, x, xId);
    await waitFor(() => lost, 10000);
    a.core.contacts.groupLink.sweep(true);
    await waitFor(() => retries.length > 0, 10000);
    if (interruption === 'move reply') {
      // The old contact cannot prove that the move completed. The host must not assume it did.
      expect(retries[0]).toBe(false);
      expect(a.core.contacts.has(cId)).toBe(true);
      expect(x.core.contacts.find(cId)?.grants).toEqual([]);
      // The host holds the contact's queue only for a while: a member that never commits stops holding it.
      expect(pendingHands(x.core, cId)).toHaveLength(1);
      // Letters and receipts re-keyed to the host wait for the member's grants and relations.
      expect(heldLetter(x.core, cId, 'receipt')).toBe(true);
      expect(heldLetter(x.core, cId, 'deliver')).toBe(true);
      expect(hands(x.core).find(hand => hand.coreId === cId)?.followed).toBeUndefined();
      // An older contact stops its whole queue on a hold: it is held only while the member keeps preparing.
      const age = (ms: number, last: boolean) => {
        const records = hands(x.core);
        for (const hand of records) if (hand.waiting) { hand.waiting.since -= ms; if (last && hand.waiting.last) hand.waiting.last -= ms; }
        saveHands(x.core, records);
      };
      const retry = async () => {
        const before = retries.length;
        a.core.contacts.groupLink.sweep(true);
        await waitFor(() => retries.length > before, 10000);
      };
      age(OLDER_HOLD_MS, true);
      expect(pendingHands(x.core, cId)).toHaveLength(x.core.contacts.find(cId)?.capabilities?.moveCheck === 1 ? 1 : 0);
      const stored = x.core.journal.getSetting('contacts') as { coreId: string; capabilities?: Record<string, number> }[];
      for (const row of stored) if (row.coreId === cId) delete row.capabilities?.moveCheck;
      x.core.journal.setSetting('contacts', stored);
      expect(pendingHands(x.core, cId)).toEqual([]);
      // A retry 16 minutes after the first prepare holds again, so a late human answer still proves the move.
      await retry();
      expect(pendingHands(x.core, cId)).toHaveLength(1);
      // A retry never extends the overall deadline.
      age(HANDOVER_HOLD_MS, false);
      expect(pendingHands(x.core, cId)).toEqual([]);
      await retry();
      expect(pendingHands(x.core, cId)).toEqual([]);
      expect(heldLetter(x.core, cId, 'receipt')).toBe(false);
      // The member says why it keeps the contact instead of only logging it.
      await waitFor(() => a.core.contacts.groupLink.stuck(cId)?.includes('older Boite') === true, 10000);
      // An id from the prepared snapshot that arrives after the hold still proves the move, without a hold.
      const records = hands(x.core);
      records.find(hand => hand.coreId === cId)!.waiting!.answer.push('creq_late');
      saveHands(x.core, records);
      expect(awaitingImport(x.core, cId, 'contact.answer', { id: 'creq_late' })).toBe(false);
      expect(hands(x.core).find(hand => hand.coreId === cId)?.followed).toBe(true);
      // A letter to the member's thread is no proof: the host may already route it for a grant or conversation of its own.
      const again = hands(x.core);
      delete again.find(hand => hand.coreId === cId)!.followed;
      saveHands(x.core, again);
      expect(heldLetter(x.core, cId, 'deliver')).toBe(false);
      expect(hands(x.core).find(hand => hand.coreId === cId)?.followed).toBeUndefined();
      return;
    }
    await waitFor(() => !a.core.contacts.has(cId), 10000);
    expect(moves).toBe(1);
    expect(c.core.contacts.has(aId)).toBe(false);
    expect(c.core.contacts.has(xId)).toBe(true);
    expect(x.core.contacts.find(cId)?.grants).toMatchObject([{ projectId: shared.id }]);
  }, 30000);
}

test('an older contact that lost the move reply proves the move with a held answer, and its letter waits for the commit', async () => {
  const { a, x, c, aClient, xClient, cClient, aId, xId, cId } = await setup();
  const aThread = await thread(aClient, (await project(a, aClient, 'alpha')).id, 'Alpha');
  const cThread = await thread(cClient, (await project(c, cClient, 'mine')).id, 'Guest');
  remoteOn(a, aThread);
  remoteOn(c, cThread);
  await contactsBotOf(c, cClient);
  const { id } = await aClient.call('collaboration.ask', { threadId: aThread, contact: a.core.contacts.find(cId)!.name, text: 'Ready?' });
  const incoming = () => c.core.contacts.requests.list().find(row => row.remoteId === id);
  await waitFor(() => !!incoming() && !requestOn(a, id)?.pendingSend);
  const relation = { id: 'crel_open', requestId: 'creq_open' };
  a.core.contacts.relations.add({ ...relation, coreId: cId, contact: 'Guest', local: { threadId: aThread, title: 'Alpha' }, remote: c.core.coordination.describe(cThread) });
  c.core.contacts.relations.add({ ...relation, coreId: aId, contact: 'Team', local: { threadId: cThread, title: 'Guest' }, remote: a.core.coordination.describe(aThread) });
  await cClient.call('contacts.join', { link: (await xClient.call('contacts.invite', {})).link });
  await waitFor(() => x.core.contacts.linked(cId), 10000);
  const move = c.core.contacts.groupLink.moved.bind(c.core.contacts.groupLink);
  c.core.contacts.groupLink.moved = async (peer, payload) => {
    const { card, signature } = payload as { card?: unknown; signature?: unknown };
    return move(peer, { card, signature });
  };
  const tell = () => c.core.contacts.requests.tell(xId, () => peerOf(c, xId), () => false);
  const real = a.core.coordination.request.bind(a.core.coordination);
  let lost = false;
  let held: boolean | undefined;
  let letter: string | undefined;
  a.core.coordination.request = async (peer, op, payload) => {
    const offer = payload as { action?: string; contact: { capabilities: unknown } };
    if (op === 'contact.hand' && offer.action === 'hand') offer.contact.capabilities = { groupLink: 1, contactsBot: 1 };
    const reply = await real(peer, op, payload);
    if (op === 'contact.move' && !lost) {
      lost = true;
      const flush = c.core.contacts.flush;
      c.core.contacts.flush = () => {};
      try {
        c.core.contacts.requests.settle(incoming()!.id, false, undefined, 'Private', 'owner');
        held = await tell();
        letter = (await c.core.coordination.send({ threadId: cThread, to: { coreId: xId, threadId: memberThreadId(aId, aThread) }, text: 'During the move', requestId: crypto.randomUUID() })).id;
      } finally { c.core.contacts.flush = flush; }
      throw new Error('test: move reply lost');
    }
    return reply;
  };
  await botsHome(a, aClient, x, xId);
  await waitFor(() => lost && letter !== undefined, 10000);
  expect(held).toBe(true);
  expect(incoming()?.pendingSend).toBe(true);
  // The held answer proved the move: the member's next hand commits without contact.move { check }.
  a.core.contacts.groupLink.sweep(true);
  await waitFor(() => !a.core.contacts.has(cId), 10000);
  await tell();
  await waitFor(() => requestOn(x, id)?.status === 'refused', 10000);
  await waitFor(() => letters(a, aThread).some(row => row.id === letter), 20000);
}, 40000);

test('a contact with two links stores an unacknowledged message once even if the move receipt is lost', async () => {
  const { a, x, c, aClient, xClient, cClient, aId, xId, cId } = await setup();
  await cClient.call('contacts.join', { link: (await xClient.call('contacts.invite', {})).link });
  await waitFor(() => x.core.contacts.linked(cId), 10000);
  const real = a.core.coordination.request.bind(a.core.coordination);
  let lost = false;
  a.core.coordination.request = async (peer, op, payload) => {
    const reply = await real(peer, op, payload);
    if (op === 'contact.message') throw new Error('test: message receipt lost');
    if (op === 'contact.move') {
      lost = true;
      throw new Error('test: move receipt lost');
    }
    return reply;
  };
  await aClient.call('contacts.message', { coreId: cId, requestId: 'once', text: 'Ready to move' });
  await waitFor(() => c.core.contacts.messages.preview(aId)?.unread === 1);
  await botsHome(a, aClient, x, xId);
  await waitFor(() => lost || !a.core.contacts.has(cId), 15000);
  if (lost) a.core.contacts.groupLink.sweep(true);
  await waitFor(() => !a.core.contacts.has(cId) && x.core.contacts.messages.history({ coreId: cId }).messages[0]?.status === 'delivered', 15000);
  const unread = (id: string) => c.core.contacts.messages.preview(id)?.unread ?? 0;
  expect(unread(aId) + unread(xId)).toBe(1);
  expect(unread(xId)).toBe(1);
  expect(lost).toBe(true);
}, 50000);

test('a full host leaves the incoming contact intact until it can commit the relations', async () => {
  const { a, x, c, aClient, cClient, aId, xId, cId } = await setup();
  a.core.contacts.groupLink.sweep = () => {};
  await botsHome(a, aClient, x, xId);
  const member = x.core.group.peers().find(peer => peer.coreId === aId)!;
  const link = x.core.contacts.groupLink;
  const remote = c.core.coordination.describe(await thread(cClient, (await project(c, cClient, 'mine')).id, 'Guest'));
  const row = { id: 'moving', requestId: 'request', local: { threadId: 'source', title: 'Source' }, remote };
  await link.handed(member, { action: 'hand', contact: a.core.contacts.find(cId), requests: [], relations: [row] });
  for (let i = 0; i < MAX_RELATIONS; i++) {
    x.core.contacts.relations.add({ coreId: cId, contact: 'Guest', requestId: 'old-' + i, local: { threadId: 'old-' + i, title: 'Local' }, remote });
  }
  expect(() => link.commit(cId)).toThrow('at most 64 relations');
  expect(x.core.contacts.has(cId)).toBe(false);
  expect(link.incoming(cId)).toBeDefined();
  x.core.contacts.relations.end(entry => entry.requestId === 'old-0', 'Free a slot', false);
  link.commit(cId);
  expect(x.core.contacts.has(cId)).toBe(true);
  expect(x.core.contacts.relations.find(row.id)).toBeDefined();
}, 40000);

test('the host can finish copying a partial inbox while the contact is offline', async () => {
  const { a, x, aClient, xId, cId } = await setup();
  for (let i = 0; i < 6; i++) a.core.contacts.messages.receive(cId, { id: `msg-${i}`, text: `Line ${i}` });
  const real = a.core.coordination.request.bind(a.core.coordination);
  let interrupted = false;
  let offlineMove = false;
  const copied: number[] = [];
  a.core.coordination.request = async (peer, operation, payload) => {
    const action = operation === 'contact.hand' && (payload as { action?: string }).action;
    if (action === 'messages' && !interrupted && x.core.contacts.messages.preview(cId)?.unread === 5) {
      interrupted = true;
      throw new Error('test: second batch interrupted');
    }
    if (interrupted && operation === 'contact.move') {
      offlineMove = true;
      throw new Error('test: old link offline');
    }
    const result = await real(peer, operation, payload);
    if (action === 'messages') copied.push((payload as { messages: unknown[] }).messages.length);
    if (interrupted && action === 'hand') return { ...result as object, linked: false };
    return result;
  };
  await botsHome(a, aClient, x, xId);
  await waitFor(() => interrupted, 15000);
  a.core.contacts.groupLink.sweep(true);
  // The host stores the batch before the member hears its answer: wait for the answer too.
  await waitFor(() => offlineMove || copied.length === 2, 10000);
  expect(x.core.contacts.messages.preview(cId)?.unread).toBe(6);
  expect(copied).toEqual([5, 1]);
}, 40000);

test('a contact without groupLink stays on its member, which still opens its projects to it', async () => {
  const { a, x, c, aClient, xClient, cClient, aId, xId, cId } = await setup();
  const alpha = await project(a, aClient, 'alpha');
  const aThread = await thread(aClient, alpha.id, 'Alpha work');
  const cThread = await thread(cClient, (await project(c, cClient, 'mine')).id, 'Guest work');
  await aClient.call('contacts.grant', { coreId: cId, projectId: alpha.id });
  // A project of X opened to C through A: X keeps a copy of the contact A holds.
  const xray = await project(x, xClient, 'xray');
  await aClient.call('contacts.grant', { coreId: cId, projectId: xray.id, machine: xId });
  await waitFor(() => x.core.contacts.members.relayedOf(cId).length === 1, 10000);
  // An older contact announces no groupLink.
  a.core.journal.setSetting('contacts', a.core.contacts.list().map(contact => ({ ...contact, capabilities: { sharedProjects: 1, humanLetters: 1, contactsBot: 1 } })));
  a.core.contacts.reset();
  await botsHome(a, aClient, x, xId);
  await Bun.sleep(1500);
  expect(a.core.contacts.has(cId)).toBe(true);
  expect(c.core.contacts.has(aId)).toBe(true);
  expect(c.core.contacts.has(xId)).toBe(false);
  expect(x.core.contacts.has(cId)).toBe(false);
  const out = await c.core.coordination.send({ threadId: cThread, to: { coreId: aId, threadId: aThread }, text: 'Still here?', requestId: crypto.randomUUID() });
  await waitFor(() => letters(a, aThread).some(letter => letter.id === out.id), 10000);
  // The Bots host's owner sees the contact A still holds, marked with A.
  expect((await x.core.contacts.state()).contacts.find(contact => contact.coreId === cId)).toMatchObject({ heldBy: aId, link: 'connected' });
}, 60000);

test('linking a contact another member holds names that member, not one of the owner\'s machines, on both sides of the join', async () => {
  const { a, x, aClient, xClient, cClient, aId, cId, xId } = await setup();
  // X keeps a copy of the contact A holds once A opens one of X's projects to it.
  const xray = await project(x, xClient, 'xray');
  await aClient.call('contacts.grant', { coreId: cId, projectId: xray.id, machine: xId });
  await waitFor(() => x.core.contacts.members.relayedOf(cId).length === 1, 10000);
  expect(x.core.contacts.has(cId)).toBe(false);
  // X's owner joins the contact's invitation again from X.
  const fromX = await thrown(xClient.call('contacts.join', { link: (await cClient.call('contacts.invite', {})).link }));
  const alpha = x.core.group.peers().find(peer => peer.coreId === aId)!.name;
  expect(fromX).toThrow(`link: already a contact of ${alpha}, another machine of this group`);
  // The contact joins X's invitation: refused without naming the member to another owner.
  const fromC = await thrown(cClient.call('contacts.join', { link: (await xClient.call('contacts.invite', {})).link }));
  expect(fromC).toThrow('card: already a contact of another machine of this owner');
  expect(a.core.contacts.has(cId)).toBe(true);
}, 60000);

test('a forged move is refused and changes nothing', async () => {
  const { a, x, c, aId, xId, cId } = await setup();
  const { publicKey } = x.core.coordination.card();
  const card = { coreId: xId, publicKey, box: x.core.group.boxPublic(), url: x.url, machine: 'Team' };
  const peer = peerOf(a, cId);
  // Missing, signed by the old key instead of the new one, and signed by the new key for another contact.
  expect(await thrown(a.core.coordination.request(peer, 'contact.move', { card }))).toThrow('move.signature');
  const byOld = a.core.coordination.signature(moveInput(aId, xId, cId)).toString('base64');
  expect(await thrown(a.core.coordination.request(peer, 'contact.move', { card, signature: byOld }))).toThrow('move.signature: expected the new core\'s key');
  const elsewhere = x.core.coordination.signature(moveInput(aId, xId, aId)).toString('base64');
  expect(await thrown(a.core.coordination.request(peer, 'contact.move', { card, signature: elsewhere }))).toThrow('move.signature: expected the new core\'s key');
  expect(c.core.contacts.find(aId)).toMatchObject({ coreId: aId });
  expect(c.core.contacts.has(xId)).toBe(false);
  expect(a.core.contacts.linked(cId)).toBe(true);
}, 60000);

test('a Mochis host the contact cannot reach: the move answers unreachable and the member keeps the link', async () => {
  const { a, x, c, aClient, aId, xId, cId } = await setup();
  // X gives an address nothing listens on.
  x.core.contacts.selfUrl = async () => 'http://127.0.0.1:9';
  const failures: string[] = [];
  const real = a.core.coordination.request.bind(a.core.coordination);
  a.core.coordination.request = (peer, operation, payload) => {
    const sent = real(peer, operation, payload);
    if (operation === 'contact.move') sent.catch(error => { failures.push((error as Error).message); });
    return sent;
  };
  await botsHome(a, aClient, x, xId);
  await waitFor(() => failures.length > 0, 20000);
  expect(failures[0]).toStartWith('unreachable');
  expect(a.core.contacts.has(cId)).toBe(true);
  expect(a.core.contacts.linked(cId)).toBe(true);
  expect(c.core.contacts.find(aId)).toBeDefined();
  expect(c.core.contacts.has(xId)).toBe(false);
  expect(x.core.contacts.has(cId)).toBe(false);
}, 60000);

test('a full Mochis host refuses the hand: the member keeps the contact and its link, and the host lists it under the member', async () => {
  const { a, x, c, aClient, xClient, aId, xId, cId } = await setup();
  // A project of X opened to C through A: X keeps a copy of the contact A holds.
  const xray = await project(x, xClient, 'xray');
  await aClient.call('contacts.grant', { coreId: cId, projectId: xray.id, machine: xId });
  x.core.contacts.occupied = () => x.core.contacts.maxContacts;
  const failures: string[] = [];
  const real = a.core.coordination.request.bind(a.core.coordination);
  a.core.coordination.request = (peer, operation, payload) => {
    const sent = real(peer, operation, payload);
    if (operation === 'contact.hand' && (payload as { action?: string }).action === 'hand') sent.catch(error => { failures.push((error as Error).message); });
    return sent;
  };
  await botsHome(a, aClient, x, xId);
  // A hand that reached X before X read the new roster fails for that reason first.
  await waitFor(() => failures.some(failure => failure.includes('holds 32 contacts already')), 20000);
  expect(a.core.contacts.linked(cId)).toBe(true);
  expect(c.core.contacts.find(aId)).toBeDefined();
  expect(c.core.contacts.has(xId)).toBe(false);
  expect(x.core.contacts.has(cId)).toBe(false);
  expect(x.core.contacts.groupLink.incoming(cId)).toBeUndefined();
  await waitFor(() => x.core.contacts.members.relayedOf(cId).length === 1, 10000);
  expect((await x.core.contacts.state()).contacts.find(contact => contact.coreId === cId)).toMatchObject({ heldBy: aId });
}, 60000);

test('with no Mochis host, a member keeps its contacts under its own name', async () => {
  const { a, x, c, aId, xId, cId } = await setup();
  a.core.contacts.groupLink.sweep(true);
  await Bun.sleep(1000);
  expect(a.core.contacts.has(cId)).toBe(true);
  expect(x.core.contacts.has(cId)).toBe(false);
  expect(c.core.contacts.find(aId)).toMatchObject({ name: 'pc-alpha', machine: 'pc-alpha' });
  expect(c.core.contacts.find(aId)?.group).toBeUndefined();
  expect(c.core.contacts.has(xId)).toBe(false);
  expect(a.core.contacts.card().machine).toBe('pc-alpha');
}, 60000);


test('a member without a Contacts mochi asks through the Mochis host: queued while the host is silent, filed there under its thread and id, refused after 7 days, and answered back', async () => {
  const { a, x, c, aClient, xClient, cClient, aId, xId, cId } = await setup();
  const aThread = await thread(aClient, (await project(a, aClient, 'alpha')).id, 'Alpha work');
  remoteOn(a, aThread);
  const xBot = await contactsBotOf(x, xClient);
  await botsHome(a, aClient, x, xId);
  // A's threads are told to ask, as on the host: the direct send of the older paths is refused here.
  expect(a.core.coordination.instructions(aThread)).toContain('boite threads ask');
  expect(a.core.coordination.instructions(aThread)).not.toContain('their threads there are in `boite threads`');
  // X does not answer: the ask waits on A with a status that says so.
  const real = a.core.coordination.request.bind(a.core.coordination);
  let silent = true;
  a.core.coordination.request = (peer, operation, payload) => silent && operation === 'contact.route' ? Promise.reject(new Error('unreachable: test')) : real(peer, operation, payload);
  const queued = await aClient.call('collaboration.ask', { threadId: aThread, text: 'Who runs the build farm?' });
  expect(queued).toMatchObject({ status: 'pending', stage: 'host' });
  // The member's thread learns its own request from its own core, wherever the bot lives.
  expect(a.core.coordination.get(aThread).requests).toEqual([expect.objectContaining({ id: queued.id, stage: 'host' })]);
  expect(x.core.contacts.requests.list().some(request => request.id === queued.id)).toBe(false);
  const stale = await aClient.call('collaboration.ask', { threadId: aThread, text: 'An old question' });
  // A week later the host never took the second one: refused, with the reason.
  const requests = a.core.contacts.requests.list();
  requests.find(request => request.id === stale.id)!.createdAt -= 8 * 24 * 3_600_000;
  a.core.contacts.requests.save(requests);
  silent = false;
  a.core.contacts.hostAsks.retry();
  await waitFor(() => x.core.contacts.requests.list().some(request => request.id === queued.id), 10000);
  expect(x.core.contacts.requests.list().find(request => request.id === queued.id)!.from).toMatchObject({ coreId: aId, threadId: aThread });
  await waitFor(() => requestOn(a, stale.id)?.status === 'refused', 10000);
  expect(requestOn(a, stale.id)!.reason).toContain('Mochis host stayed unreachable for 7 days');
  expect(x.core.contacts.requests.list().some(request => request.id === stale.id)).toBe(false);
  await waitFor(() => requestOn(a, queued.id)?.stage !== 'host', 10000);
  expect(a.core.coordination.get(aThread).requests!.find(request => request.id === queued.id)).toMatchObject({ stage: 'bot', status: 'pending' });
  // X's bot sends it to C, which reads A's thread at its alias on X; C's refusal comes back to A's thread.
  // A hand tried before X read the roster waits 30 s for its retry: offer it again until C follows.
  await waitFor(() => { if (!x.core.contacts.has(cId)) a.core.contacts.groupLink.sweep(true); return x.core.contacts.linkOf(cId) === 'connected'; }, 20000);
  await xClient.call('contacts.bot.forward', { threadId: xBot.threadId, id: queued.id, contact: x.core.contacts.find(cId)!.name, want: 'share' });
  // The host's bot thread shows the forward of the member's ask.
  expect(x.core.coordination.get(xBot.threadId).requests).toEqual([expect.objectContaining({ id: queued.id, from: expect.objectContaining({ coreId: aId, threadId: aThread }), forwardedAt: expect.any(Number) })]);
  const incoming = () => c.core.contacts.requests.list().find(request => request.direction === 'in' && request.text === 'Who runs the build farm?');
  await waitFor(() => incoming() !== undefined, 10000);
  expect(incoming()!.from).toMatchObject({ coreId: xId, threadId: memberThreadId(aId, aThread) });
  // Before any answer, the member's thread reads it sent to that contact, as X named it.
  const onMember = () => a.core.coordination.get(aThread).requests!.find(request => request.id === queued.id)!;
  await waitFor(() => onMember().stage === undefined, 10000);
  expect(onMember()).toMatchObject({ status: 'pending', contact: x.core.contacts.find(cId)!.name });
  // X's bot forwarded it, not a bot here: A's copy carries no forward time of its own.
  expect(onMember().forwardedAt).toBeUndefined();
  await cClient.call('contacts.decide', { id: incoming()!.id, accept: false, reason: 'No contact knows' });
  await waitFor(() => requestOn(a, queued.id)?.status === 'refused', 10000);
  expect(requestOn(a, queued.id)!.reason).toBe('No contact knows');
  expect(a.core.coordination.get(aThread).requests!.find(request => request.id === queued.id)).toMatchObject({ status: 'refused', reason: 'No contact knows' });
  await waitFor(() => requestOn(x, queued.id)?.pendingMember === undefined, 10000);
}, 60000);

test('a relation made before the move carries letters both ways after it, through the Mochis host', async () => {
  const { a, x, c, aClient, cClient, aId, xId, cId } = await setup();
  const aThread = await thread(aClient, (await project(a, aClient, 'alpha')).id, 'Alpha work');
  const cThread = await thread(cClient, (await project(c, cClient, 'mine')).id, 'Guest work');
  remoteOn(a, aThread);
  remoteOn(c, cThread);
  // The bots put the two threads in touch; no project is shared.
  a.core.contacts.relations.add({ id: 'crel_before', coreId: cId, contact: a.core.contacts.find(cId)!.name, local: { threadId: aThread, title: 'Alpha work' }, remote: c.core.coordination.describe(cThread), requestId: 'creq_before' });
  c.core.contacts.relations.add({ id: 'crel_before', coreId: aId, contact: c.core.contacts.find(aId)!.name, local: { threadId: cThread, title: 'Guest work' }, remote: a.core.coordination.describe(aThread), requestId: 'creq_before' });
  const before = await c.core.coordination.send({ threadId: cThread, to: { coreId: aId, threadId: aThread }, text: 'Before the move', requestId: crypto.randomUUID() });
  await waitFor(() => letters(a, aThread).some(letter => letter.id === before.id), 10000);

  await botsHome(a, aClient, x, xId);
  await waitFor(() => c.core.contacts.find(xId) !== undefined && !a.core.contacts.has(cId), 20000);
  // C re-keyed its side to X and A's thread alias; X holds the relation at that alias; A keeps none of its own.
  expect(c.core.contacts.relations.list()).toEqual([expect.objectContaining({ coreId: xId, remote: expect.objectContaining({ coreId: xId, threadId: memberThreadId(aId, aThread) }) })]);
  expect(x.core.contacts.relations.list()).toEqual([expect.objectContaining({ coreId: cId, local: expect.objectContaining({ threadId: memberThreadId(aId, aThread) }), remote: expect.objectContaining({ threadId: cThread }) })]);
  expect(a.core.contacts.relations.list()).toEqual([]);
  await waitFor(() => x.core.contacts.linkOf(cId) === 'connected', 10000);
  await waitFor(() => a.core.contacts.members.relayedOf(cId).some(entry => (entry.relations?.length ?? 0) > 0), 10000);

  const after = await c.core.coordination.send({ threadId: cThread, to: { coreId: xId, threadId: memberThreadId(aId, aThread) }, text: 'After the move', requestId: crypto.randomUUID() });
  await waitFor(() => letters(a, aThread).some(letter => letter.id === after.id), 10000);
  await a.core.coordination.send({ threadId: aThread, to: { coreId: cId, threadId: cThread }, text: 'Back from alpha', requestId: crypto.randomUUID() });
  await waitFor(() => letters(c, cThread).some(letter => letter.text === 'Back from alpha'), 10000);
  const topic = { threadId: aThread, coreId: cId, remoteThreadId: cThread };
  const page = await aClient.call('contacts.topicHistory', topic);
  expect(page.messages.map(row => row.letter.text)).toEqual(['Before the move', 'After the move', 'Back from alpha']);
  const earlier = await aClient.call('contacts.topicHistory', { ...topic, before: page.messages[1]!.seq });
  expect(earlier.messages.map(row => row.letter.id)).toEqual([before.id]);
  expect(letters(c, cThread).find(letter => letter.text === 'Back from alpha')!.from).toMatchObject({ coreId: xId, threadId: memberThreadId(aId, aThread) });
}, 90000);

test('a Mochis role change moves the Contacts mochi first, under one move id per role revision, and the links follow once the host holds it', async () => {
  const { a, x, c, aClient, xId, cId } = await setup();
  const bot = await contactsBotOf(a, aClient);
  // Keep the notice in the real queue while the host refuses the move.
  const fact = a.core.workforce.fact.bind(a.core.workforce);
  a.core.workforce.fact = (id, notice) => fact(id, { ...notice, delay: 60000 });
  const arrived = x.core.workforce.fact.bind(x.core.workforce);
  x.core.workforce.fact = (id, notice) => arrived(id, { ...notice, delay: 60000 });
  a.core.contacts.messages.receive(cId, { id: 'queued', chat: 'mention', text: 'Ready?' }, true);
  const waiting = () => a.core.agentRuntime.facts(bot.agentId).find(f => f.key.startsWith('contact-chat-'));
  const notice = waiting();
  expect(notice).toBeDefined();
  const sent: string[] = [];
  const realMove = a.core.workforce.moves.move.bind(a.core.workforce.moves);
  let fail = true;
  a.core.workforce.moves.move = async params => {
    sent.push(params.requestId ?? '');
    if (fail) throw new Error('unreachable: test');
    return realMove(params);
  };
  await botsHome(a, aClient, x, xId);
  await waitFor(() => sent.length > 0, 10000);
  await Bun.sleep(1000);
  // The move failed: A keeps its bot and its contact, X holds neither.
  expect(contactsBot(a.core)).not.toBeNull();
  expect(contactsBot(x.core)).toBeNull();
  expect(a.core.contacts.has(cId)).toBe(true);
  expect(x.core.contacts.has(cId)).toBe(false);
  a.core.contacts.messages.retryWakes();
  expect(waiting()).toEqual(notice);
  fail = false;
  a.core.contacts.groupLink.sweep(true);
  await waitFor(() => contactsBot(x.core) !== null && contactsBot(a.core) === null, 20000);
  await waitFor(() => c.core.contacts.find(xId) !== undefined && !a.core.contacts.has(cId), 20000);
  x.core.contacts.messages.retryWakes();
  const received = x.core.agentRuntime.facts(contactsBot(x.core)!.agentId).filter(f => f.key.startsWith('contact-chat-'));
  expect(received).toHaveLength(1);
  expect(received[0]!.text).toContain('Ready?');
  const id = botMoveId(a.core.group.roster!.botsHomeRev!, xId);
  // Every attempt, the failed ones and the one that went, sent the same move.
  expect(sent.length).toBeGreaterThan(1);
  expect(new Set(sent)).toEqual(new Set([id]));
}, 90000);

test('a member that announced its Contacts mochi leaves the group before sending it: the Mochis host starts a fresh one', async () => {
  const { a, x, aClient, aId, xId } = await setup();
  await contactsBotOf(a, aClient);
  a.core.workforce.moves.move = async () => { throw new Error('unreachable: test'); };
  await botsHome(a, aClient, x, xId);
  await waitFor(() => x.core.journal.getSetting('contacts:bot-coming') === aId, 10000);
  expect(contactsBot(x.core)).toBeNull();
  x.core.group.remove(aId);
  await waitFor(() => contactsBot(x.core) !== null, 10000);
  expect(x.core.journal.getSetting('contacts:bot-coming')).toBeUndefined();
}, 60000);

test('the Mochis role moves on, from X to a third member Y, then back to A: a relation made before the first move still carries letters both ways, and the contact names the current host', async () => {
  const { a, x, c, aClient, cClient, aId, xId, cId } = await setup();
  const y = await startTestCore();
  cores.push(y);
  named(y, 'pc-yankee');
  y.core.contacts.selfUrl = async () => y.url;
  y.core.contacts.setSettings({ minTier: 2 });
  const yId = y.core.coordination.card().coreId;
  await y.core.group.join((await a.core.group.invite()).invite);
  const members = [a, x, y];
  await waitFor(() => members.every(side => side.core.group.peers().length === 2), 10000);
  const aThread = await thread(aClient, (await project(a, aClient, 'alpha')).id, 'Alpha work');
  const cThread = await thread(cClient, (await project(c, cClient, 'mine')).id, 'Guest work');
  remoteOn(a, aThread);
  remoteOn(c, cThread);
  a.core.contacts.relations.add({ id: 'crel_before', coreId: cId, contact: a.core.contacts.find(cId)!.name, local: { threadId: aThread, title: 'Alpha work' }, remote: c.core.coordination.describe(cThread), requestId: 'creq_before' });
  c.core.contacts.relations.add({ id: 'crel_before', coreId: aId, contact: c.core.contacts.find(aId)!.name, local: { threadId: cThread, title: 'Guest work' }, remote: a.core.coordination.describe(aThread), requestId: 'creq_before' });

  let holder = a;
  const steps: [TestCore, string][] = [[x, xId], [y, yId], [a, aId]];
  for (const [step, [host, hostId]] of steps.entries()) {
    await aClient.call('group.botsHome', { coreId: hostId });
    await waitFor(() => members.every(side => side.core.group.roleOf('botsHome') === hostId), 10000);
    // A hand that reached the host before it read the new roster waits 30 s: offered again every second instead.
    const before = holder.core.coordination.card().coreId, from = holder;
    let swept = 0;
    await waitFor(() => {
      if (Date.now() - swept > 1000) { swept = Date.now(); from.core.contacts.groupLink.sweep(true); }
      return c.core.contacts.find(hostId) !== undefined && !from.core.contacts.has(cId) && host.core.contacts.has(cId);
    }, 30000);
    holder = host;
    // C names the current host only, and holds the relation with A's thread at its address there.
    expect(c.core.contacts.find(before)).toBeUndefined();
    const at = hostId === aId ? aThread : memberThreadId(aId, aThread);
    expect(c.core.contacts.relations.list()).toEqual([expect.objectContaining({ id: 'crel_before', coreId: hostId, remote: expect.objectContaining({ coreId: hostId, threadId: at }) })]);
    expect(host.core.contacts.relations.list()).toEqual([expect.objectContaining({ id: 'crel_before', coreId: cId, local: expect.objectContaining({ threadId: at }) })]);
    for (const other of members.filter(side => side !== host)) expect(other.core.contacts.relations.list()).toEqual([]);
    await waitFor(() => host.core.contacts.linkOf(cId) === 'connected', 10000);
    if (hostId !== aId) await waitFor(() => a.core.contacts.members.relayedOf(cId).some(entry => entry.via === hostId && (entry.relations?.length ?? 0) > 0), 10000);
    const out = await c.core.coordination.send({ threadId: cThread, to: { coreId: hostId, threadId: at }, text: `To alpha ${step}`, requestId: crypto.randomUUID() });
    await waitFor(() => letters(a, aThread).some(letter => letter.id === out.id), 10000);
    await a.core.coordination.send({ threadId: aThread, to: { coreId: cId, threadId: cThread }, text: `From alpha ${step}`, requestId: crypto.randomUUID() });
    await waitFor(() => letters(c, cThread).some(letter => letter.text === `From alpha ${step}`), 10000);
    expect(letters(c, cThread).find(letter => letter.text === `From alpha ${step}`)!.from).toMatchObject({ coreId: hostId, threadId: at });
  }
}, 180000);
