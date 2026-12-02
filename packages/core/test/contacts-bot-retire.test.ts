import { afterEach, expect, test } from 'bun:test';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { AgentProfile } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { contactsBot } from '../src/contacts/bot.ts';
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
  await botsHome(a, aClient, x, xId);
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
}, 90000);
