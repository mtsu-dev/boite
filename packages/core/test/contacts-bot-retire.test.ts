import { afterEach, expect, test } from 'bun:test';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { AgentProfile } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { contactsBot } from '../src/contacts/bot.ts';
import { scripted } from './agent-fixture.ts';
import { contactsBotOf } from './contacts-fixture.ts';
import { botsHome, project, remoteOn, requestOn, setup as groupSetup, thread } from './contacts-group-fixture.ts';
import { removeDir, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

/*
 * A copy of the Contacts mochi the group does not use (`contacts/bot-home.ts`):
 * a member made its own before the group had a Mochis machine, which runs its
 * own now. The copy goes, its contacts and waiting asks first; the group's own
 * stays and keeps Reset only.
 */

const cores: TestCore[] = [];
const dirs: string[] = [];
afterEach(async () => {
  for (const core of cores.splice(0)) await core.stop();
  for (const dir of dirs.splice(0)) await removeDir(dir);
});
const setup = () => groupSetup(cores);

const profileOf = (harness: TestCore, agentId: string): AgentProfile | null => harness.core.workforce.records.find('profile', agentId);
const liveContacts = (harness: TestCore) => harness.core.workforce.records.list('profile').filter(profile => profile.builtin === 'contacts' && profile.status !== 'archived');

/** The owner's Archive from the mochi's menu: its profile as the machine holds it, archived. */
function archive(client: CoreClient, harness: TestCore, agentId: string): Promise<AgentProfile> {
  const { id, revision, createdAt: _c, updatedAt: _u, ...value } = profileOf(harness, agentId)!;
  return client.call('agents.profile.save', { id, expectedRevision: revision, value: { ...value, status: 'archived' } });
}

test('the Mochis machine runs its own Contacts mochi: the member\'s copy goes by itself once its contact and its waiting ask moved there', async () => {
  const { a, x, c, aClient, xClient, xId, cId } = await setup();
  const aBot = await contactsBotOf(a, aClient);
  const xBot = await contactsBotOf(x, xClient);
  const aThread = await thread(aClient, (await project(a, aClient, 'alpha')).id, 'Alpha work');
  remoteOn(a, aThread);
  // A thread of A asks before the role: A's own copy is to pick the contact.
  const asked = await aClient.call('collaboration.ask', { threadId: aThread, text: 'Who runs the build farm?' });
  expect(asked).toMatchObject({ status: 'pending', stage: 'bot' });
  // The last write of the archive fails: nothing of it stays, so the bot is live and the ask is its own.
  const archiveThread = a.core.threads.archive.bind(a.core.threads);
  let failed = 0;
  a.core.threads.archive = (threadId, archived, ...rest) => {
    if (threadId === aBot.threadId && archived) { failed += 1; throw new Error('stopped here'); }
    return archiveThread(threadId, archived, ...rest);
  };
  await botsHome(a, aClient, x, xId);
  await waitFor(() => { a.core.contacts.groupLink.sweep(true); return failed > 0; }, 30000);
  a.core.threads.archive = archiveThread;
  expect(profileOf(a, aBot.agentId)?.status).toBe('active');
  expect(a.core.journal.getThread(aBot.threadId)?.archived).toBe(false);
  expect(requestOn(a, asked.id)).toMatchObject({ status: 'pending', stage: 'bot' });
  expect(requestOn(a, asked.id)?.pendingHost).toBeUndefined();
  await waitFor(() => { a.core.contacts.groupLink.sweep(true); return contactsBot(a.core) === null; }, 30000);
  // The contact went first, then the copy: A holds neither, X both.
  expect(a.core.contacts.has(cId)).toBe(false);
  expect(x.core.contacts.has(cId)).toBe(true);
  await waitFor(() => c.core.contacts.find(xId) !== undefined, 10000);
  expect(profileOf(a, aBot.agentId)?.status).toBe('archived');
  expect(a.core.journal.getThread(aBot.threadId)?.archived).toBe(true);
  expect(contactsBot(x.core)?.agentId).toBe(xBot.agentId);
  // The ask that waited for A's copy is X's mochi's to forward now, filed under A's thread and id.
  await waitFor(() => x.core.contacts.requests.list().some(request => request.id === asked.id), 10000);
  expect(x.core.contacts.requests.list().find(request => request.id === asked.id)!.from).toMatchObject({ threadId: aThread });
  await waitFor(() => requestOn(a, asked.id)?.pendingHost === undefined, 10000);
  expect(requestOn(a, asked.id)).toMatchObject({ status: 'pending', stage: 'bot' });
}, 90000);

/** Two machines in a group with no Mochis machine. */
async function pair() {
  const a = await startTestCore(), x = await startTestCore();
  cores.push(a, x);
  const aClient = await a.connect(), xClient = await x.connect();
  const aId = a.core.coordination.card().coreId, xId = x.core.coordination.card().coreId;
  await a.core.group.create('Team');
  await x.core.group.join((await a.core.group.invite()).invite);
  await waitFor(() => a.core.group.peers().some(peer => peer.coreId === xId) && x.core.group.peers().some(peer => peer.coreId === aId), 10000);
  return { a, x, aClient, xClient, xId };
}

test('the owner archives a copy only once its contacts moved to the Mochis machine, and never the group\'s own', async () => {
  const { a, x, aClient, xClient, xId, cId } = await setup();
  const aBot = await contactsBotOf(a, aClient);
  const xBot = await contactsBotOf(x, xClient);
  // C runs an older Boite: its link cannot follow the Mochis machine.
  const caps = a.core.contacts.find(cId)!.capabilities;
  a.core.journal.setSetting('contacts', a.core.contacts.list().map(contact => ({ ...contact, capabilities: { sharedProjects: 1, humanLetters: 1, contactsBot: 1 } })));
  a.core.contacts.reset();
  await botsHome(a, aClient, x, xId);
  // The Mochis machine's own keeps Reset only.
  expect(await thrown(archive(xClient, x, xBot.agentId))).toThrow(`agents.profile.save: Operator is the group's Contacts mochi on its Mochis machine; pause or reset it`);
  // A's copy serves C, which cannot move: it stays, and so does C.
  expect(await thrown(archive(aClient, a, aBot.agentId))).toThrow(/agents\.profile\.save: Operator still serves .+, which did not move to .+ yet; it stays until they do/);
  expect(contactsBot(a.core)?.agentId).toBe(aBot.agentId);
  expect(a.core.contacts.has(cId)).toBe(true);
  // C updates: the owner's Archive hands it to X first, then puts the copy away.
  a.core.journal.setSetting('contacts', a.core.contacts.list().map(contact => ({ ...contact, capabilities: caps })));
  a.core.contacts.reset();
  expect((await archive(aClient, a, aBot.agentId)).status).toBe('archived');
  expect(a.core.contacts.has(cId)).toBe(false);
  expect(x.core.contacts.has(cId)).toBe(true);
  expect(liveContacts(a)).toEqual([]);
  expect(contactsBot(x.core)?.agentId).toBe(xBot.agentId);
  // The Mochis machine's own is still refused once it is the group's only one.
  expect(await thrown(archive(xClient, x, xBot.agentId))).toThrow('on its Mochis machine; pause or reset it');
}, 90000);

test('with no Mochis machine, two owners archiving their copies at once never leave the group without one', async () => {
  const { a, x, aClient, xClient } = await pair();
  const aBot = await contactsBotOf(a, aClient);
  const xBot = await contactsBotOf(x, xClient);
  // A member putting its own away answers that it runs none, so at most one of the two goes.
  const outcomes = await Promise.allSettled([archive(aClient, a, aBot.agentId), archive(xClient, x, xBot.agentId)]);
  expect(outcomes.filter(outcome => outcome.status === 'fulfilled').length).toBeLessThan(2);
  expect(liveContacts(a).length + liveContacts(x).length).toBeGreaterThan(0);
}, 90000);

test('with no Mochis machine, a copy goes while another member runs one, and the last one stays; a member that comes back makes none', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'boite-core-'));
  dirs.push(dir);
  let a = await startTestCore({ dataDir: dir });
  const x = await startTestCore();
  cores.push(a, x);
  let aClient = await a.connect();
  const xClient = await x.connect();
  const aId = a.core.coordination.card().coreId, xId = x.core.coordination.card().coreId;
  await a.core.group.create('Team');
  await x.core.group.join((await a.core.group.invite()).invite);
  await waitFor(() => a.core.group.peers().some(peer => peer.coreId === xId) && x.core.group.peers().some(peer => peer.coreId === aId), 10000);
  const aBot = await contactsBotOf(a, aClient);
  const xBot = await contactsBotOf(x, xClient);
  expect((await archive(aClient, a, aBot.agentId)).status).toBe('archived');
  expect(contactsBot(a.core)).toBeNull();
  // Opening Contacts there again does not bring it back while X runs the group's.
  expect(await thrown(aClient.call('agents.builtin.ensure', { kind: 'contacts' }))).toThrow(/agents\.builtin\.ensure: .+ runs the group's Contacts mochi; the copy here stays archived/);
  expect(contactsBot(a.core)).toBeNull();
  // X's is now the group's only one.
  expect(await thrown(archive(xClient, x, xBot.agentId))).toThrow(`agents.profile.save: Operator is the group's Contacts mochi: no other machine of the group that answers runs one; pause or reset it`);
  expect(contactsBot(x.core)?.agentId).toBe(xBot.agentId);
  // A restarts on the address X knows: its copy stays archived, and nothing makes another there.
  const port = a.server.port;
  await a.stop();
  a = await startTestCore({ dataDir: dir, port });
  cores.push(a);
  aClient = await a.connect();
  await waitFor(() => a.core.group.peers().some(peer => peer.coreId === xId), 10000);
  a.core.contacts.groupLink.sweep(true);
  await Bun.sleep(1000);
  expect(contactsBot(a.core)).toBeNull();
  expect(liveContacts(a)).toEqual([]);
  expect(profileOf(a, aBot.agentId)?.status).toBe('archived');
  expect(contactsBot(x.core)?.agentId).toBe(xBot.agentId);
  // X goes offline: still a member, so the copy here stays archived.
  await x.stop();
  expect(await thrown(aClient.call('agents.builtin.ensure', { kind: 'contacts' }))).toThrow(/agents\.builtin\.ensure: .+ runs the group's Contacts mochi; the copy here stays archived/);
  expect(contactsBot(a.core)).toBeNull();
}, 90000);

test('with no Mochis machine, a copy whose only other runner leaves the group while it waits stays', async () => {
  const { a, x, aClient, xClient, xId } = await pair();
  const aBot = await contactsBotOf(a, aClient);
  await contactsBotOf(x, xClient);
  // X answers it runs one, then leaves the group before A writes the archive.
  const request = a.core.coordination.request.bind(a.core.coordination);
  a.core.coordination.request = async (peer, method, data) => {
    const answer = await request(peer, method, data);
    if (method === 'contact.hand' && (data as { action?: string }).action === 'holds') await aClient.call('group.remove', { coreId: xId });
    return answer;
  };
  expect(await thrown(archive(aClient, a, aBot.agentId))).toThrow(/agents\.profile\.save: the machine that runs the group's Contacts mochi left the group while Operator was being put away; it stays/);
  expect(contactsBot(a.core)?.agentId).toBe(aBot.agentId);
}, 90000);

test('a spare at work stays until its turn ended, then goes by itself with no further sweep', async () => {
  const { a, x, aClient, xClient, xId, cId } = await setup();
  const aBot = await contactsBotOf(a, aClient);
  await contactsBotOf(x, xClient);
  const driver = scripted(ctx => ({ hold: ctx.thread.id === aBot.threadId, text: 'Working' }));
  try {
    await aClient.call('turns.start', { threadId: aBot.threadId, prompt: 'A long errand' });
    await waitFor(() => driver.held.length > 0, 10000);
    await botsHome(a, aClient, x, xId);
    await waitFor(() => x.core.contacts.has(cId) && !a.core.contacts.has(cId), 30000);
    await Bun.sleep(1000);
    // Its turn is not cut: the copy waits.
    expect(contactsBot(a.core)?.agentId).toBe(aBot.agentId);
    driver.release();
    await waitFor(() => contactsBot(a.core) === null, 15000);
    expect(profileOf(a, aBot.agentId)?.status).toBe('archived');
    expect(a.core.journal.listTurns(aBot.threadId).at(-1)?.status).toBe('done');
  } finally { driver.release(); driver.restore(); }
}, 90000);

test('an ask another member filed on the former Mochis machine goes to the new one, then the copy there goes', async () => {
  const { a, x, aClient, xClient, aId, xId } = await setup();
  const aBot = await contactsBotOf(a, aClient);
  const xBot = await contactsBotOf(x, xClient);
  const b = await startTestCore();
  cores.push(b);
  b.core.contacts.setSettings({ minTier: 2 });
  const bClient = await b.connect();
  await b.core.group.join((await a.core.group.invite()).invite);
  const bId = b.core.coordination.card().coreId;
  await waitFor(() => [a, x].every(side => side.core.group.peers().some(peer => peer.coreId === bId)), 10000);
  // While A is the Mochis machine, X keeps its own copy (it cannot reach A), and B's thread asks through A.
  const request = x.core.coordination.request.bind(x.core.coordination);
  x.core.coordination.request = (peer, method, data) => peer.coreId === aId && method === 'contact.hand' && (data as { action?: string }).action === 'bot' ? Promise.reject(new Error('unreachable')) : request(peer, method, data);
  await botsHome(a, aClient, b, aId);
  const bThread = await thread(bClient, (await project(b, bClient, 'beta')).id, 'Beta work');
  remoteOn(b, bThread);
  const asked = await bClient.call('collaboration.ask', { threadId: bThread, text: 'Who runs the build farm?' });
  expect(requestOn(a, asked.id)).toMatchObject({ status: 'pending', stage: 'bot', from: { coreId: bId } });
  // B takes its ask back only from a machine that is no longer its Mochis machine.
  const bPeer = a.core.group.peers().find(peer => peer.coreId === bId)!;
  expect(await thrown(a.core.coordination.request(bPeer, 'contact.hand', { action: 'reoffer', id: asked.id }))).toThrow(/still the group's Mochis machine here; the ask stays there/);
  expect(requestOn(b, asked.id)?.pendingHost).toBeUndefined();
  x.core.coordination.request = request;
  // X becomes the Mochis machine: B offers its ask there again under its id, and A's copy goes.
  await botsHome(a, aClient, x, xId);
  await waitFor(() => { a.core.contacts.groupLink.sweep(true); return contactsBot(a.core) === null; }, 30000);
  expect(profileOf(a, aBot.agentId)?.status).toBe('archived');
  expect(requestOn(a, asked.id)).toBeUndefined();
  await waitFor(() => x.core.contacts.requests.list().some(entry => entry.id === asked.id && entry.from.coreId === bId), 10000);
  expect(contactsBot(x.core)?.agentId).toBe(xBot.agentId);
}, 90000);

test('an archive whose write fails at commit leaves the copy live with what it held in memory', async () => {
  const { a, x, aClient, xClient } = await pair();
  const aBot = await contactsBotOf(a, aClient);
  await contactsBotOf(x, xClient);
  expect(a.core.workforce.fact(aBot.agentId, { key: 'kept', text: 'Kept when the archive fails', delay: 600_000, urgent: false })).toBe(true);
  // A deferred foreign key fails the commit of the archive's transaction, after every write in it ran.
  a.core.journal.db.exec(`
    PRAGMA foreign_keys=ON;
    CREATE TABLE test_parent(id INTEGER PRIMARY KEY);
    CREATE TABLE test_child(parent INTEGER REFERENCES test_parent(id) DEFERRABLE INITIALLY DEFERRED);
    CREATE TRIGGER test_fail_commit AFTER INSERT ON settings WHEN new.key = 'contacts:bot-away' BEGIN INSERT INTO test_child(parent) VALUES (1); END;
  `);
  await thrown(archive(aClient, a, aBot.agentId));
  a.core.journal.db.exec('DROP TRIGGER test_fail_commit');
  expect(profileOf(a, aBot.agentId)?.status).toBe('active');
  expect(a.core.journal.getThread(aBot.threadId)?.archived).toBe(false);
  expect(a.core.agentRuntime.facts(aBot.agentId).map(fact => fact.key)).toEqual(['kept']);
}, 90000);
