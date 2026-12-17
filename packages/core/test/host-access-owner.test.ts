import { afterEach, beforeEach, expect, test } from 'bun:test';
import type { AgentProfile } from '@boite/contracts';
import { connect, type CoreClient } from '../src/client.ts';
import { runCli } from '../src/cli.ts';
import { makeAgent, scripted } from './agent-fixture.ts';
import { fakeAgentsSocket, type FakeAgentsSocket } from './fake-agents-socket.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

// Who may grant host access and who may let a mochi ask: the owner alone (docs/internals/host-access.md).
let h: TestCore;
let client: CoreClient;
let fake: FakeAgentsSocket;
let restore: (() => void) | undefined;
const socketBefore = process.env.BOITEOS_AGENTS_SOCKET;
beforeEach(async () => {
  fake = await fakeAgentsSocket();
  // Never the machine's own socket: every test speaks to its fake.
  process.env.BOITEOS_AGENTS_SOCKET = fake.path;
  h = await startTestCore();
  client = await h.connect();
});
afterEach(async () => {
  restore?.(); restore = undefined;
  await h.stop();
  await fake.close();
  if (socketBefore === undefined) delete process.env.BOITEOS_AGENTS_SOCKET;
  else process.env.BOITEOS_AGENTS_SOCKET = socketBefore;
});

const profileOf = (agentId: string) => h.core.workforce.records.get('profile', agentId) as AgentProfile;
const draftOf = (profile: AgentProfile) => {
  const { id: _id, revision: _revision, createdAt: _created, updatedAt: _updated, ...value } = profile;
  return value;
};
async function cli(args: string[], threadId: string) {
  let out = '', err = '';
  const code = await runCli(args, { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: h.url, BOITE_AGENT_TOKEN: h.core.agents.tokenFor(threadId) }, cwd: h.dataDir });
  await Bun.sleep(5);
  return { code, out, err };
}
/** The owner's terminal: no thread of its own, the core named with its token. */
async function ownerCli(args: string[]) {
  let out = '', err = '';
  const code = await runCli([...args, '--core', h.url], { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_TOKEN: h.token }, cwd: h.dataDir });
  return { code, out, err };
}

test('the owner lists and closes from a terminal with no thread; a close that names none says to name it', async () => {
  const driver = scripted(() => ({ text: 'Noted.' })); restore = driver.restore;
  const { threadId } = await makeAgent(h, client, { hostAccess: true });
  expect((await cli(['host', 'request', 'The data disk is full'], threadId)).code).toBe(0);
  expect((await ownerCli(['host', 'list'])).out).toContain(`${threadId} h1 pending until`);
  const unnamed = await ownerCli(['host', 'close']);
  expect(unnamed.err).toContain('boite host close needs the thread id from a terminal: boite host close <thread>');
  expect(fake.received.map(line => line.do)).toEqual(['open-request']);
  expect((await ownerCli(['host', 'close', threadId])).out).toContain('closed: h1 withdrawn');
});

test('only the owner grants host access: the agent, a plugin and an indirect answer are refused, a paired phone grants', async () => {
  const driver = scripted(() => ({ text: 'Noted.' })); restore = driver.restore;
  const { threadId } = await makeAgent(h, client, { hostAccess: true });
  const asked = await cli(['host', 'request', 'The data disk is full; clear the old journals', '--for', '30'], threadId);
  expect(asked.err).toBe('');
  expect(asked.code).toBe(0);
  const requestId = /^requested: (\S+)/m.exec(asked.out)![1]!;
  const params = { threadId, requestId, decision: 'grant' as const, minutes: 15 as const };

  const agent = await connect(h.url, h.core.agents.tokenFor(threadId), { client: { name: 'cli', version: '0' } });
  try {
    expect(await thrown(agent.call('host.answer', params))).toThrow('host.answer is not one of the agent\'s methods');
  } finally { agent.close(); }
  const plugin = await connect(h.url, h.core.plugins.tokens.tokenFor('relay', ['questions.write', 'agents.write']), { client: { name: 'plugin', version: '0' } });
  try {
    expect(await thrown(plugin.call('host.answer', params))).toThrow('host.answer is never open to plugins');
  } finally { plugin.close(); }
  // Whatever reaches the core on someone else's behalf answers as that someone, and is refused.
  for (const by of ['agent', 'plugin'] as const) expect(await thrown(h.core.host.answer(params, by))).toThrow('only the owner answers a host access card');
  expect((await cli(['host', 'answer', requestId], threadId)).err).toContain('boite host: unknown action answer');
  expect(fake.received.map(line => line.do)).toEqual(['open-request']);
  expect(h.core.host.status(threadId)).toMatchObject({ requestId, status: 'pending', suggestedMinutes: 30 });

  const { grant } = await client.call('pairing.grant', {});
  const phone = await connect(h.url, '', { grant, client: { name: 'pwa', version: 'test' } });
  try { await phone.call('host.answer', params); } finally { phone.close(); }
  expect(fake.received.map(line => line.do)).toEqual(['open-request', 'grant', 'follow']);
  expect(fake.received[1]).toMatchObject({ do: 'grant', id: 'h1', minutes: 15, by: requestId });
  await waitFor(() => (driver.prompts.get(threadId) ?? []).some(prompt => prompt.includes('Host access granted (h1) for 15 min, until ')));
  expect(h.core.host.status(threadId)).toMatchObject({ status: 'open', grant: { id: 'h1', minutes: 15, commands: [] } });
});

test('only the owner turns hostAccess on: the agent cannot save it, propose it or bring it, and a save by anyone else keeps it', async () => {
  const { agent, threadId } = await makeAgent(h, client);
  expect(profileOf(agent.id).hostAccess).toBeUndefined();
  const own = await connect(h.url, h.core.agents.tokenFor(threadId), { client: { name: 'cli', version: '0' } });
  try {
    const current = profileOf(agent.id);
    expect(await thrown(own.call('agents.profile.save', { id: agent.id, expectedRevision: current.revision, value: { ...draftOf(current), hostAccess: true } })))
      .toThrow('agents.profile.save is not one of the agent\'s methods');
    expect(await thrown(own.call('agents.settings.request', { threadId, key: 'hostAccess', value: true, reason: 'to fix the disk' }))).toThrow('hostAccess');
  } finally { own.close(); }
  expect(profileOf(agent.id).hostAccess).toBeUndefined();
  // A save the core makes for someone else (a settings card applied, a reset, a route change) keeps the flag as it was.
  let current = profileOf(agent.id);
  h.core.workforce.saveProfile({ id: agent.id, expectedRevision: current.revision, value: { ...draftOf(current), hostAccess: true } });
  expect(profileOf(agent.id).hostAccess).toBeUndefined();
  // Without the flag the mochi's request is refused, naming the switch.
  expect((await cli(['host', 'request', 'The disk is full'], threadId)).err).toContain('May ask for access to this machine');
  expect(fake.received).toEqual([]);

  current = profileOf(agent.id);
  await client.call('agents.profile.save', { id: agent.id, expectedRevision: current.revision, value: { ...draftOf(current), hostAccess: true } });
  expect(profileOf(agent.id).hostAccess).toBe(true);
  current = profileOf(agent.id);
  h.core.workforce.saveProfile({ id: agent.id, expectedRevision: current.revision, value: { ...draftOf(current), hostAccess: false } });
  expect(profileOf(agent.id).hostAccess).toBe(true);
  // An owner's save that omits it keeps it; the owner's false turns it off.
  current = profileOf(agent.id);
  const { hostAccess: _omitted, ...omitted } = draftOf(current);
  await client.call('agents.profile.save', { id: agent.id, expectedRevision: current.revision, value: omitted });
  expect(profileOf(agent.id).hostAccess).toBe(true);
  current = profileOf(agent.id);
  await client.call('agents.profile.save', { id: agent.id, expectedRevision: current.revision, value: { ...draftOf(current), hostAccess: false } });
  expect(profileOf(agent.id).hostAccess).toBeUndefined();
});
