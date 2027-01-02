import { expect } from 'vitest';
import { agentMorningRoutine, RpcErrorCode, type AgentCreated, type AgentProfile } from '@boite/contracts';
import { test } from '../test/fake-client';
import { FakeClient } from './fake-client';
import { sharedPair } from '../test/shared-projects';

async function agent(client: FakeClient, name = 'Mira'): Promise<AgentProfile> {
  return client.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', status: 'active', projectIds: [],
    selection: { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null, permissionMode: 'default' } } });
}

const prompts = async (client: FakeClient, threadId: string) => (await client.call('threads.get', { threadId })).messages
  .filter((message) => message.role === 'user').map((message) => (message.parts[0]?.type === 'text' ? message.parts[0].text : ''));

test('fake retired settings: projects and eventWakes are neither read nor asked for, and grant nothing', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const mira = await agent(client);
  const { id: threadId } = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
  await client.call('turns.start', { threadId, prompt: 'Configure the mochi.' });
  await client.settled();
  const keys = (await client.call('agents.settings.read', { threadId, agent: mira.id })).settings.map(s => s.key as string);
  expect(keys).not.toContain('eventWakes');
  expect(keys).not.toContain('projects');
  for (const [key, value] of [['eventWakes', true], ['projects', ['boite']]] as const) {
    await expect(client.call('agents.settings.request', { threadId, agent: mira.id, key: key as never, value, reason: 'Batch project news' }))
      .rejects.toMatchObject({ code: RpcErrorCode.Refused, message: expect.stringContaining(`${key}: no longer a mochi setting`), data: { field: 'key' } });
  }
  expect(await client.call('questions.list', { threadId })).toEqual([]);
  expect((await client.call('agents.runtime.get', { agentId: mira.id })) as unknown as Record<string, unknown>).not.toHaveProperty('eventWakes');
  expect((await client.call('agents.snapshot', {})).profiles.find(profile => profile.id === mira.id)?.projectIds).toEqual([]);
});

test('fake agent.addProject for a mochi: requires an explicit grant; nothing is entrusted', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const mira = await agent(client);
  const { threadId } = await client.call('agents.open', { agentId: mira.id });
  await client.call('turns.start', { threadId, prompt: 'Set the site up.' });
  await client.settled();
  expect((await client.call('agents.runtime.get', { agentId: mira.id })).addProjects).toBe(false);
  await expect(client.call('agent.addProject', { threadId, path: '/workspace/site' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'addProjects' } });
  expect((await client.call('projects.list', {})).some(p => p.path === '/workspace/site')).toBe(false);

  const on = await client.call('agents.settings.request', { threadId, key: 'addProjects', value: true, reason: 'The user asked for a site' });
  await client.call('agents.settings.apply', { threadId, questionId: on.questionId });
  const added = await client.call('agent.addProject', { threadId, path: '/workspace/site', name: 'Website' });
  expect(added).toMatchObject({ name: 'Website', added: true });
  expect(added).not.toHaveProperty('entrusted');
  expect((await client.call('threads.get', { threadId })).messages.at(-1)).toMatchObject({ role: 'system', parts: [{ text: 'The agent added the project Website (/workspace/site).' }] });

  // Already a project: answered as it is.
  const known = (await client.call('projects.list', {})).find(p => p.id === 'p-notes')!;
  expect(await client.call('agent.addProject', { threadId, path: known.path })).toMatchObject({ id: 'p-notes', added: false });
  expect(await client.call('agent.addProject', { threadId, path: '/workspace/site' })).toMatchObject({ id: added.id, added: false });
  expect((await client.call('agents.snapshot', {})).profiles.find(profile => profile.id === mira.id)?.projectIds).toEqual([]);
  await expect(client.call('agent.addProject', { threadId, path: '/srv/site', machine: 'pc' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'machine' } });

  await client.call('threads.archive', { threadId });
  await expect(client.call('agent.addProject', { threadId, path: '/workspace/more' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, message: 'an archived thread cannot add projects' });
});

test('fake agent setting cards: read, request, refusals, apply with an edit and the answer the thread reads', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const mira = await agent(client);
  const { id: threadId } = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
  await client.call('turns.start', { threadId, prompt: 'hello' });
  await client.settled();

  const read = await client.call('agents.settings.read', { threadId, agent: 'mira' });
  expect(read.agentName).toBe('Mira');
  expect(read.settings.some((setting) => (setting.key as string) === 'projects')).toBe(false);
  expect(read.settings.find((setting) => setting.key === 'effort')?.choices?.map((choice) => choice.id)).toEqual(['low', 'high']);

  // Unknown agent, a value its settings refuse, an unnamed agent from an ordinary thread.
  await expect(client.call('agents.settings.request', { threadId, agent: 'Nobody', key: 'domain', value: 'Research', reason: 'r' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'agent' } });
  await expect(client.call('agents.settings.request', { threadId, agent: 'Mira', key: 'model', value: 'gpt-9', reason: 'r' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'value', key: 'model' } });
  await expect(client.call('agents.settings.request', { threadId, key: 'domain', value: 'Research', reason: 'r' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'agent' } });

  const { questionId, setting } = await client.call('agents.settings.request', { threadId, agent: 'Mira', key: 'domain', value: 'Research', reason: 'A domain to say what it does' });
  expect(setting).toEqual({ agentId: mira.id, agentName: 'Mira', key: 'domain', value: 'Research', previous: '' });
  const [question] = await client.call('questions.list', { threadId });
  expect(question).toMatchObject({ id: questionId, async: true, text: 'A domain to say what it does', options: [{ id: 'refuse', label: 'Refuse' }], agentSetting: setting });
  // One card per agent and key on a thread.
  await expect(client.call('agents.settings.request', { threadId, agent: 'Mira', key: 'domain', value: 'Papers', reason: 'again' })).rejects.toMatchObject({ data: { field: 'key' } });
  // As the core: a paired device sends no value of its own, a mochi and a plugin apply nothing.
  client.becomes('session');
  await expect(client.call('agents.settings.apply', { threadId, questionId, value: 'Papers' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, message: 'agents.settings.apply: paired devices apply a card as it was proposed; value must be absent' });
  client.becomes('agent', threadId);
  await expect(client.call('agents.settings.apply', { threadId, questionId })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  client.becomes('plugin');
  await expect(client.call('agents.settings.apply', { threadId, questionId })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  client.becomes('owner');
  expect(await client.call('questions.list', { threadId })).toHaveLength(1);

  await expect(client.call('agents.settings.apply', { threadId, questionId, value: 42 })).rejects.toMatchObject({ data: { field: 'value' } });
  const saved = await client.call('agents.settings.apply', { threadId, questionId, value: 'Papers' });
  expect(saved.domain).toBe('Papers');
  await client.settled();
  expect(await client.call('questions.list', { threadId })).toEqual([]);
  const part = (await client.call('threads.get', { threadId })).messages.flatMap((message) => message.parts).find((entry) => entry.type === 'question');
  expect(part).toMatchObject({ agentSetting: setting, answer: { optionIds: ['changed'], value: 'Papers' } });
  expect((await prompts(client, threadId)).at(-1)).toBe('> A domain to say what it does\n\nchanged: the user set Mira\'s domain to "Papers", not "Research"');
  await expect(client.call('agents.settings.apply', { threadId, questionId })).rejects.toMatchObject({ code: RpcErrorCode.NotFound });
});

test('a mochi may propose a robot with every shared part, or a four-part code, and nothing else', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  await agent(client);
  const thread = async () => {
    const { id } = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
    await client.call('turns.start', { threadId: id, prompt: 'hello' });
    await client.settled();
    return id;
  };
  const threadId = await thread();
  await expect(client.call('agents.settings.request', { threadId, agent: 'Mira', key: 'avatar', value: 'bot:a.1.2.3.4.5', reason: 'r' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'value', key: 'avatar' } });
  const { setting } = await client.call('agents.settings.request', { threadId, agent: 'Mira', key: 'avatar', value: 'bot:d.5.16.12.14.3.2.1', reason: 'A new face' });
  expect(setting.value).toBe('bot:d.5.16.12.14.3.2.1');
  expect((await client.call('agents.settings.request', { threadId: await thread(), agent: 'Mira', key: 'avatar', value: 'bot:c.1.2.3.0', reason: 'The old one' })).setting.value).toBe('bot:c.1.2.3.0');

  // As the core: a thread dresses a bot at once with a picture held here; one never stored is refused, on a card too.
  const { avatar } = await client.call('agents.picture.put', { dataUrl: 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=' });
  const dressed = await client.call('agents.avatar.set', { threadId, agent: 'Mira', avatar });
  expect(dressed.avatar).toBe(avatar);
  await expect(client.call('agents.avatar.set', { threadId, agent: 'Mira', avatar: 'img:0123456789abcdef' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'avatar' } });
  await expect(client.call('agents.settings.request', { threadId: await thread(), agent: 'Mira', key: 'avatar', value: 'img:0123456789abcdef', reason: 'r' })).rejects.toMatchObject({ data: { field: 'value', key: 'avatar' } });
  expect((await client.call('agents.avatar.set', { threadId, agent: 'Mira', avatar: '' })).avatar).toBe('');
});

test('fake agent setting cards settle from the agent\'s own settings, and the [agent-settings] marker asks for its nightly tidy', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const mira = await agent(client);
  const { id: threadId } = await client.call('threads.create', { projectId: 'p-notes', providerId: 'echo', accountId: 'a-echo' });
  await client.call('turns.start', { threadId, prompt: 'look after this [agent-settings]' });
  await client.settled();
  const [card] = await client.call('questions.list', { threadId });
  expect(card?.agentSetting).toEqual({ agentId: mira.id, agentName: 'Mira', key: 'nightlyTidy', value: false, previous: true });

  const effort = await client.call('agents.settings.request', { threadId, agent: mira.id, key: 'effort', value: 'low', reason: 'Quicker answers' });
  // The settings page saves the same tidy the card proposed, then another effort than it asked.
  const config = await client.call('agents.runtime.get', { agentId: mira.id });
  let now = (await client.call('agents.snapshot', {})).profiles.find((profile) => profile.id === mira.id)!;
  await client.call('agents.runtime.configure', { agentId: mira.id, expectedRevision: now.revision, config: { ...config, nightlyTidy: false } });
  now = (await client.call('agents.snapshot', {})).profiles.find((profile) => profile.id === mira.id)!;
  await client.call('agents.profile.save', { id: mira.id, expectedRevision: now.revision, value: { ...now, selection: { ...now.selection, effort: 'high' } } });
  await client.settled();
  expect(await client.call('questions.list', { threadId })).toEqual([]);
  const parts = (await client.call('threads.get', { threadId })).messages.flatMap((message) => message.parts).filter((entry) => entry.type === 'question');
  expect(parts.map((entry) => entry.type === 'question' && [entry.questionId, entry.answer?.optionIds[0]])).toEqual([[card!.id, 'applied'], [effort.questionId, 'changed']]);
  // Each change settles its card; the answers reach the thread as prompts.
  const read = (await prompts(client, threadId)).join('\n\n');
  expect(read).toContain(`> ${card!.text}\n\napplied:`);
  expect(read).toContain('> Quicker answers\n\nchanged: the user set Mira\'s effort to "high", not "low"');
});

test("fake agents.create: the core's refusals, then the mochi made at once on the thread's route with full access", async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  await agent(client);
  const { id: threadId } = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
  const live = async () => (await client.call('agents.snapshot', {})).profiles.map((profile) => profile.name);

  await expect(client.call('agents.create', { threadId, name: 'mira' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'name' } });
  // As the core: a mochi is created without projects; a list names none it could hold.
  for (const projects of [['nowhere'], ['notes']]) await expect(client.call('agents.create', { threadId, name: 'Scribe', projects })).rejects.toMatchObject({ data: { field: 'projects' } });
  await expect(client.call('agents.create', { threadId, name: 'Scribe', model: 'gpt-9' })).rejects.toMatchObject({ data: { field: 'model' } });
  // A model that is not text is refused, not read as omitted (which would take the thread's route).
  await expect(client.call('agents.create', { threadId, name: 'Scribe', model: 123 as unknown as string })).rejects.toMatchObject({ data: { field: 'model' } });
  expect(await live()).not.toContain('Scribe');

  // Bounds hold on the trimmed text, as the name's do.
  const { agent: scribe, threadId: conversation } = await client.call('agents.create', { threadId, name: 'Scribe', domain: ` ${'d'.repeat(500)} `, effort: 'high', projects: [] }) as AgentCreated;
  expect(scribe).toMatchObject({ name: 'Scribe', domain: 'd'.repeat(500), status: 'active', projectIds: [], selection: { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: 'high', permissionMode: 'bypassPermissions' } });
  expect(conversation).not.toBeNull();
  expect(await client.call('questions.list', { threadId })).toEqual([]);

  // A thread on its provider's default model gives the bot the model marked default, not the first listed.
  const { models } = await client.call('providers.probe', { providerId: 'claude', accountId: 'a-claude-main' });
  const onDefault = await client.call('threads.create', { projectId: 'p-boite', providerId: 'claude', accountId: 'a-claude-main' });
  expect(models[0]!.default).not.toBe(true);
  expect((await client.call('agents.create', { threadId: onDefault.id, name: 'Herald' }) as AgentCreated).agent.selection.model).toBe(models.find((model) => model.default === true)!.id);
});

test('fake model cards name the provider and move an agent to another one, allowing the route', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const mira = await agent(client);
  // Two routes the owner named already hold the card's reference as their ids.
  const policy = await client.call('agents.runtime.get', { agentId: mira.id });
  const own = policy.allowedRoutes[0]!;
  await client.call('agents.runtime.configure', { agentId: mira.id, expectedRevision: mira.revision, config: { ...policy, allowedRoutes: [{ ...own, id: 'codex/default' }, { ...own, id: 'codex/default-3', effort: 'low' }] } });
  const { id: threadId } = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
  await client.call('turns.start', { threadId, prompt: 'Move the mochi.' });
  await client.settled();
  const read = (await client.call('agents.settings.read', { threadId, agent: mira.id })).settings.find(s => s.key === 'model')!;
  expect(read.value).toBe('echo/echo-1');
  expect(read.choices?.slice(0, 4)).toEqual([
    { id: 'echo/echo-1', label: 'Echo' },
    { id: 'opencode/default', label: 'OpenCode default' },
    { id: 'opencode-v2/default', label: 'OpenCode default' },
    { id: 'codex/default', label: 'Codex default' },
  ]);
  await expect(client.call('agents.settings.request', { threadId, agent: mira.id, key: 'model', value: 'echo-1', reason: 'r' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'value', key: 'model' } });
  // The refusal names why the model is out of reach, as the core's does.
  const ask = (value: string) => client.call('agents.settings.request', { threadId, agent: mira.id, key: 'model', value, reason: 'r' });
  await client.call('providers.setEnabled', { providerId: 'codex', enabled: false });
  await expect(ask('codex/default')).rejects.toThrow('codex is not installed or is turned off');
  await client.call('providers.setEnabled', { providerId: 'codex', enabled: true });
  await client.call('accounts.remove', { accountId: 'a-opencode' });
  await expect(ask('opencode/default')).rejects.toThrow('opencode has no signed-in account');
  await expect(ask('codex/gpt-9')).rejects.toThrow('the provider does not offer this model');

  const card = await client.call('agents.settings.request', { threadId, agent: mira.id, key: 'model', value: 'codex/default', reason: 'Reviews need a larger model' });
  expect(card.setting).toMatchObject({ key: 'model', previous: 'echo/echo-1', value: 'codex/default' });
  const saved = await client.call('agents.settings.apply', { threadId, questionId: card.questionId });
  expect(saved.selection).toMatchObject({ providerId: 'codex', model: 'default' });
  const config = await client.call('agents.runtime.get', { agentId: mira.id });
  expect(config.defaultRoute).toMatchObject({ providerId: 'codex', model: 'default' });
  expect(config.allowedRoutes.map(route => `${route.id}: ${route.providerId}/${route.model}`)).toEqual(['codex/default: echo/echo-1', 'codex/default-3: echo/echo-1', 'codex/default-2: codex/default']);
});

test('fake mochis on a provider turned off name the fix in their status and hear of the switch, as on the core', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const mira = await agent(client);
  const status = async () => (await client.call('agents.snapshot', {})).status.find(s => s.agentId === mira.id)!;
  let changes = 0;
  const off = client.on('agents.changed', () => { changes++; });
  await client.call('providers.setEnabled', { providerId: 'echo', enabled: false });
  off();
  expect(changes).toBeGreaterThan(0);
  expect(await status()).toMatchObject({ state: 'error', problem: expect.stringMatching(/ is turned off on this machine; turn it on in Settings > Providers, or choose another model for Mira in its settings\.$/) });
  await client.call('providers.setEnabled', { providerId: 'echo', enabled: true });
  expect((await status()).problem).toBeNull();
  // The thread's provider is the one its wakes start on: moved in the composer to one turned off, it says so.
  // A move outside the routes its settings allow is refused, so the owner allows a Codex one first.
  const { threadId } = (await client.call('agents.snapshot', {})).sessions.find(s => s.agentId === mira.id)!;
  await expect(client.call('threads.update', { threadId, accountId: 'a-codex', model: 'codex-demo' })).rejects.toThrow(/Mira runs only on the models its settings allow/);
  const policy = await client.call('agents.runtime.get', { agentId: mira.id });
  const saved = (await client.call('agents.snapshot', {})).profiles.find(profile => profile.id === mira.id)!;
  await client.call('agents.runtime.configure', { agentId: mira.id, expectedRevision: saved.revision, config: { ...policy,
    allowedRoutes: [...policy.allowedRoutes, { ...policy.allowedRoutes[0]!, id: 'codex', name: 'Codex', providerId: 'codex', accountId: 'a-codex', model: 'codex-demo' }] } });
  await client.call('threads.update', { threadId, accountId: 'a-codex', model: 'codex-demo' });
  await client.call('providers.setEnabled', { providerId: 'codex', enabled: false });
  expect((await status()).problem).toMatch(/^Codex is turned off on this machine;/);
});

test('where mochi creation asks first, a thread gets a card: Approve creates the mochi, Decline creates none', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  await client.call('settings.set', { agentBotCreation: 'ask' });
  const { id: threadId } = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
  await client.call('turns.start', { threadId, prompt: 'make me a mochi' });
  const names = async () => (await client.call('agents.snapshot', {})).profiles.map((profile) => profile.name);

  const asked = await client.call('agents.create', { threadId, name: 'Scribe', domain: 'Notes' });
  expect('agent' in asked).toBe(false);
  expect(asked).toMatchObject({ setting: { kind: 'bot', bot: { name: 'Scribe', domain: 'Notes' } } });
  expect(await names()).not.toContain('Scribe');
  // The same bot is not asked twice while its card is open.
  await expect(client.call('agents.create', { threadId, name: 'scribe' })).rejects.toMatchObject({ code: RpcErrorCode.Refused });

  const made = await client.call('agents.create.approve', { threadId, questionId: (asked as { questionId: string }).questionId });
  expect(made.agent).toMatchObject({ name: 'Scribe', projectIds: [], selection: { permissionMode: 'bypassPermissions' } });
  expect(await names()).toContain('Scribe');
  expect(await client.call('questions.list', { threadId })).toEqual([]);

  const second = await client.call('agents.create', { threadId, name: 'Herald' }) as { questionId: string };
  await client.call('questions.answer', { threadId, questionId: second.questionId, optionIds: ['refuse'] });
  expect(await names()).not.toContain('Herald');
  await expect(client.call('agents.create.approve', { threadId, questionId: second.questionId })).rejects.toMatchObject({ code: RpcErrorCode.NotFound });
});

test('the fake bounds a thread to its project until the machine reach opens, and names the command in its refusal', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const others = async () => (await client.call('collaboration.directory', { threadId: 't-trace' })).agents.filter((agent) => agent.project !== 'boite');
  // The demo machine reads as an install that already held data: open.
  const here = (await client.call('collaboration.identity', {})).coreId;
  const far = (await others()).find((agent) => agent.coreId === here)!;
  expect(far).toBeDefined();

  await client.call('settings.set', { coordinationReach: 'project' });
  expect(await others()).toEqual([]);
  await expect(client.call('collaboration.send', { threadId: 't-trace', to: { coreId: far.coreId, threadId: far.threadId }, text: 'hello', requestId: 'reach-1' }))
    .rejects.toMatchObject({ code: RpcErrorCode.Refused, message: expect.stringContaining('boite settings request coordinationReach machine') });

  await client.call('settings.set', { coordinationReach: 'machine' });
  expect((await others()).map((agent) => agent.threadId)).toContain(far.threadId);
});

// Review round 1: the core's exceptions hold on the in-memory client at the closed reach.
test.each(['directory','read'] as const)('fake preserves the contact-shared project exception at project reach for %s',async operation=>{
 const pair=await sharedPair();
 const {a,b,bid,at,bt}=pair;
 try {
  const allowed=()=>operation==='directory'?a.call('collaboration.directory',{threadId:at.id}):a.call('collaboration.read',{threadId:at.id,target:{coreId:bid,threadId:bt.id}});
  await b.call('contacts.grant',{coreId:pair.aid,projectId:pair.bp.id,readThreads:true});
  await a.call('settings.set',{coordinationReach:'project'});
  const out=await allowed();
  expect('agents' in out?out.agents.some(t=>t.coreId===bid&&t.threadId===bt.id):out.contact.coreId===bid).toBe(true);
 } finally {pair.close();}
});

test('fake preserves Contacts mochi reach on a closed machine',async()=>{
 const client=new FakeClient({delayMs:0});await client.connect();
 try{
  await client.call('settings.set',{coordinationReach:'project'});
  const bot=await client.call('agents.builtin.ensure',{kind:'contacts'});
  const {threadId}=await client.call('agents.open',{agentId:bot.id});
  expect((await client.call('collaboration.directory',{threadId})).agents.some(t=>t.project==='boite')).toBe(true);
 }finally{client.close();}
});

test('words glued together are found in the fake, and `here` is its own machine, as in the core', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const threadId = 't-trace';
  const near = (await client.call('collaboration.directory', { threadId })).agents[0]!;
  await client.call('threads.update', { threadId: near.threadId, title: 'Un café crème, œuvre du matin' });
  for (const query of ['cafe-creme', 'café,crème', 'oeuvre']) {
    expect((await client.call('collaboration.search', { threadId, query })).matches.map(found => found.threadId), query).toContain(near.threadId);
  }
  for (const coreId of ['here', 'local']) {
    expect((await client.call('collaboration.read', { threadId, target: { coreId, threadId: near.threadId } })).contact.threadId).toBe(near.threadId);
  }
});

// Review round 2: a link opens its one project of the contact's machine, not every project that contact granted.
test.each(['directory', 'search', 'read'] as const)('project reach excludes a granted but unassociated contact project from %s', async operation => {
  const pair = await sharedPair();
  const { a, b, aid, bid, at, bp } = pair;
  try {
    const other = (await b.call('threads.list', {})).find(t => t.projectId !== null && t.projectId !== bp.id && !t.archived);
    if (!other?.projectId) throw new Error('expected a second demo project');
    await b.call('contacts.grant', { coreId: aid, projectId: other.projectId, readThreads: true });
    await a.call('settings.set', { coordinationReach: 'project' });
    if (operation === 'directory') {
      const directory = await a.call('collaboration.directory', { threadId: at.id });
      expect(directory.agents.some(t => t.coreId === bid && t.threadId === other.id)).toBe(false);
    } else if (operation === 'search') {
      const found = await a.call('collaboration.search', { threadId: at.id, query: other.title });
      expect(found.matches.some(t => t.coreId === bid && t.threadId === other.id)).toBe(false);
    } else {
      const result = await a.call('collaboration.read', { threadId: at.id, target: { coreId: bid, threadId: other.id } }).catch(error => error);
      expect(result).toMatchObject({ code: RpcErrorCode.Refused });
    }
  } finally { pair.close(); }
});

test('fake notify, watch and morningBrief cards as the core: a new mochi has its brief, the card switches that routine, and the profile keeps what a save leaves out', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const mira = await agent(client);
  const brief = async () => agentMorningRoutine((await client.call('agents.snapshot', {})).routines, mira.id);
  const made = (await brief())!;
  expect(made).toMatchObject({ builtin: 'morning', enabled: true, schedule: { kind: 'daily', time: '09:00' } });
  // A built-in mochi gets none.
  const operator = await client.call('agents.builtin.ensure', { kind: 'contacts' });
  expect(agentMorningRoutine((await client.call('agents.snapshot', {})).routines, operator.id)).toBeUndefined();

  const { id: threadId } = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
  await client.call('turns.start', { threadId, prompt: 'Configure the mochi.' });
  await client.settled();
  const read = await client.call('agents.settings.read', { threadId, agent: mira.id });
  expect(['notify', 'watch', 'morningBrief'].map(key => read.settings.find(s => s.key === key)?.value)).toEqual(['when-needed', null, '09:00']);
  await expect(client.call('agents.settings.request', { threadId, agent: mira.id, key: 'watch', value: 3, reason: 'Faster' })).rejects.toThrow();
  const apply = async (key: 'notify' | 'watch' | 'morningBrief', value: unknown) => {
    const card = await client.call('agents.settings.request', { threadId, agent: mira.id, key, value, reason: 'As the user said' });
    await client.call('agents.settings.apply', { threadId, questionId: card.questionId });
    return card.setting;
  };
  await apply('notify', 'each-step');
  await apply('watch', 60);
  expect(await apply('morningBrief', 'off')).toMatchObject({ previous: '09:00', value: null });
  expect(await brief()).toMatchObject({ id: made.id, enabled: false });
  expect(await apply('morningBrief', '7:30')).toMatchObject({ previous: null, value: '07:30' });
  expect(await brief()).toMatchObject({ id: made.id, enabled: true, schedule: { time: '07:30' } });
  // A save that names neither field keeps both, as the settings form saves.
  const profile = (await client.call('agents.snapshot', {})).profiles.find(p => p.id === mira.id)!;
  expect(profile).toMatchObject({ notify: 'each-step', watchMinutes: 60 });
  const { notify: _notify, watchMinutes: _watch, id: _id, revision, createdAt: _created, updatedAt: _updated, ...form } = profile;
  expect(await client.call('agents.profile.save', { id: mira.id, expectedRevision: revision, value: { ...form, name: 'Mira Two' } })).toMatchObject({ name: 'Mira Two', notify: 'each-step', watchMinutes: 60 });

  // On or off is the user's: the mochi's own thread neither switches nor removes it, nor marks another.
  const own = (await client.call('agents.open', { agentId: mira.id })).threadId;
  const current = (await brief())!;
  await expect(client.call('agents.routine.save', { threadId: own, id: current.id, expectedRevision: current.revision, value: { ...current, enabled: false } })).rejects.toThrow('the user turns the morning brief off');
  await expect(client.call('agents.routine.remove', { threadId: own, routineId: current.id })).rejects.toThrow('the morning brief is the user\'s');
  await expect(client.call('agents.routine.save', { value: { ...current, name: 'Second', builtin: 'morning' } })).rejects.toThrow('already has a morning brief');
});