import { afterEach, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const cores: TestCore[] = [];
afterEach(async () => { for (const core of cores.splice(0).reverse()) await core.stop(); });

async function pair(dataDir?: string) {
  const a = await startTestCore(), b = await startTestCore(dataDir ? { dataDir } : {});
  cores.push(a, b);
  const ac = await a.connect(), bc = await b.connect();
  a.core.contacts.selfUrl = async () => a.url;
  const aid = a.core.coordination.card().coreId, bid = b.core.coordination.card().coreId;
  await bc.call('contacts.join', { link: (await ac.call('contacts.invite', {})).link });
  await waitFor(() => a.core.contacts.linked(bid));
  return { a, b, ac, bc, aid, bid };
}

test('a linked contact follows a group rename and the return to a single machine, preserving local aliases', async () => {
  const { a, b, ac, bc, aid, bid } = await pair();
  await waitFor(() => a.core.contacts.find(bid)?.capabilities?.directMessages === 1);
  const remote = () => b.core.contacts.find(aid)!;
  const original = remote().machine;
  await ac.call('group.create', { name: 'Studio' });
  await ac.call('group.botsHome', { coreId: aid });
  await waitFor(() => remote().machine === 'Studio');
  await ac.call('group.rename', { name: 'New studio' });
  await waitFor(() => remote().name === 'New studio');
  await bc.call('contacts.update', { coreId: aid, name: 'Local alias' });
  await ac.call('group.botsHome', { coreId: null });
  await waitFor(() => remote().group === undefined && remote().machine === original);
  expect(remote().name).toBe('Local alias');
}, 30000);

test('the unread limit still acknowledges a retry and frees space on read', async () => {
  const { a, b, aid, bid, ac, bc } = await pair();
  const messages = b.core.contacts.messages;
  const first = { id: 'first', text: 'Hello' };
  messages.receive(aid, first);
  b.core.journal.db.query(`WITH RECURSIVE n(i) AS (SELECT 2 UNION ALL SELECT i+1 FROM n WHERE i<2000)
    INSERT INTO contact_messages(peer,direction,id,text,at,status,unread)
    SELECT ?, 'in', i, 'test', i, 'delivered', 1 FROM n`).run(aid);
  expect(messages.receive(aid, first)).toEqual({ id: first.id });
  const next = { id: 'next', text: 'Later' };
  await waitFor(() => a.core.contacts.find(bid)?.capabilities?.directMessages === 1);
  // Drive each attempt separately so the status is observed after its receipt.
  a.core.contacts.flush = () => {};
  const now = Date.now();
  let attempts = 0;
  const send = (elapsed: number) => a.core.contacts.messages.flush(bid, () => {
    attempts++;
    return a.core.contacts.peers().find(peer => peer.coreId === bid)!;
  }, () => now + elapsed);
  const status = () => a.core.contacts.messages.history({ coreId: bid }).messages[0]?.status;
  await ac.call('contacts.message', { coreId: bid, requestId: next.id, text: next.text });
  await send(0);
  expect((await ac.call('contacts.history', { coreId: bid })).messages[0]).toMatchObject({ status: 'pending', inboxFull: true });
  let elapsed = 0;
  for (const delay of [30, 60, 120, 240, 300]) {
    const before = attempts;
    elapsed += delay * 1000;
    await send(elapsed - 1);
    expect(attempts).toBe(before);
    await send(elapsed);
    expect(attempts).toBe(before + 1);
  }
  expect(status()).toBe('pending');
  expect(messages.preview(aid)?.unread).toBe(2000);
  const { messages: page } = await bc.call('contacts.history', { coreId: aid });
  await bc.call('contacts.read', { coreId: aid, through: page.at(-1)!.seq });
  await send(elapsed + 300_000);
  expect(attempts).toBe(7);
  expect(status()).toBe('delivered');
  expect((await ac.call('contacts.history', { coreId: bid })).messages[0]).not.toHaveProperty('inboxFull');
  expect(messages.receive(aid, next)).toEqual({ id: next.id });
  expect(messages.preview(aid)?.unread).toBe(1);
});

test('a late inbox-full reply cannot make an outgoing message cancellable after handoff', async () => {
  const { a, ac, bid } = await pair();
  await waitFor(() => a.core.contacts.find(bid)?.capabilities?.directMessages === 1);
  const messages = a.core.contacts.messages;
  a.core.contacts.flush = () => {};
  const mail = { coreId: bid, requestId: 'copied', text: 'Ready to move' };
  await ac.call('contacts.message', mail);
  const peer = a.core.contacts.peers().find(row => row.coreId === bid)!;
  const request = a.core.coordination.request.bind(a.core.coordination);
  a.core.coordination.request = async (target, method, params) => {
    if (method !== 'contact.message') return request(target, method, params);
    messages.batch(bid, 0);
    return { busy: true };
  };
  await messages.flush(bid, () => peer);
  expect((await ac.call('contacts.cancelMessage', mail)).cancelled).toBe(false);
  expect(messages.history({ coreId: bid }).messages[0]).toMatchObject({ status: 'sending', inboxFull: true });
});

test('two owners can talk without any thread, model or project grant', async () => {
  const { a, ac, bc, aid, bid } = await pair();
  const msg = { coreId: bid, requestId: 'owner-1', text: 'Are you there?' };
  await waitFor(() => a.core.contacts.find(bid)?.capabilities?.directMessages === 1);
  const sent = await ac.call('contacts.message', msg);
  expect((await ac.call('contacts.message', msg)).seq).toBe(sent.seq);
  expect(await thrown(ac.call('contacts.message', { ...msg, text: 'changed' }))).toThrow('requestId');
  await waitFor(() => a.core.contacts.messages.history({ coreId: bid }).messages[0]?.status === 'delivered');
  const received = await bc.call('contacts.history', { coreId: aid });
  expect(received.messages).toHaveLength(1);
  expect(received.messages[0]).toMatchObject({ direction: 'in', text: msg.text, status: 'delivered' });
  expect((await bc.call('contacts.get', {})).contacts[0]?.latest?.unread).toBe(1);
  await bc.call('contacts.read', { coreId: aid, through: received.messages[0]!.seq });
  expect((await bc.call('contacts.get', {})).contacts[0]?.latest?.unread).toBe(0);
  expect((await ac.call('contacts.cancelMessage', msg)).cancelled).toBe(false);
  await bc.call('contacts.remove', { coreId: aid });
  expect(await thrown(bc.call('contacts.history', { coreId: aid }))).toThrow('coreId');
});

test('offline messages survive a restart and cancelled mail never leaves its sender', async () => {
  const dataDir = mkdtempSync(join(tmpdir(), 'boite-inbox-'));
  try {
    const { b, ac, bc, aid, bid } = await pair(dataDir);
    await waitFor(() => b.core.contacts.find(aid)?.capabilities?.directMessages === 1);
    await ac.call('settings.set', { contacts: false });
    await waitFor(() => b.core.contacts.view(b.core.contacts.find(aid)!).link !== 'connected');
    const msg = { coreId: aid, text: 'Follow up tomorrow', requestId: 'offline' };
    expect((await bc.call('contacts.message', msg)).status).toBe('pending');
    const cancel = { coreId: aid, requestId: 'withdraw' };
    await bc.call('contacts.message', { ...cancel, text: 'No longer needed' });
    expect((await bc.call('contacts.cancelMessage', cancel)).cancelled).toBe(true);
    await b.stop();
    const restarted = await startTestCore({ dataDir });
    cores.push(restarted);
    const client = await restarted.connect();
    expect((await client.call('contacts.history', { coreId: aid })).messages.map(row => row.status)).toEqual(['pending', 'cancelled']);
    await ac.call('settings.set', { contacts: true });
    await waitFor(() => restarted.core.contacts.messages.history({ coreId: aid }).messages[0]?.status === 'delivered', 10000);
    expect((await ac.call('contacts.history', { coreId: bid })).messages.map(row => row.text)).toEqual([msg.text]);
  } finally {
    for (const core of cores.splice(0).reverse()) await core.stop();
    rmSync(dataDir, { recursive: true, force: true });
  }
}, 15000);

test('paging, duplicate receipts and a late read keep newer messages unread', async () => {
  const { a, ac, bid } = await pair();
  const receive = (i: number) => a.core.contacts.messages.receive(bid, { id: `msg-${i}`, text: `Note ${i}` });
  for (let i = 1; i <= 42; i++) receive(i);
  const recent = await ac.call('contacts.history', { coreId: bid });
  expect(recent.more).toBe(true);
  expect(recent.messages).toHaveLength(40);
  expect(recent.messages[0]?.id).toBe('msg-3');
  const older = await ac.call('contacts.history', { coreId: bid, before: recent.messages[0]!.seq });
  expect(older.messages.map(row => row.text)).toEqual(['Note 1', 'Note 2']);
  expect(older.more).toBe(false);
  receive(42);
  receive(43);
  await ac.call('contacts.read', { coreId: bid, through: recent.messages.at(-1)!.seq });
  expect(a.core.contacts.messages.preview(bid)).toMatchObject({ text: 'Note 43', unread: 1 });
  expect(() => a.core.contacts.messages.adopt('another-machine', bid, 'obsolete', [])).toThrow('handover');
  await ac.call('contacts.remove', { coreId: bid });
  expect(a.core.contacts.messages.preview(bid)).toBeUndefined();
});
