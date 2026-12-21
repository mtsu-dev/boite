import { expect, vi } from 'vitest';
import { RpcErrorCode, type AgentProfile } from '@boite/contracts';
import { test } from '../../test/fake-client';
import type { FakeClient } from '../fake-client';
import { FAKE_DRAFTS_PATH } from './shared';

const selection = { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null, permissionMode: 'default' } as const;

async function mochi(client: FakeClient, projectIds?: string[]): Promise<AgentProfile> {
  return client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', status: 'active', ...(projectIds ? { projectIds } : {}), selection } });
}

test('fake mochis hold no projects: a profile\'s projectIds are ignored and the settings carry no projects or eventWakes', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const bot = await mochi(client, ['p-boite']);
  expect(bot.projectIds ?? []).toEqual([]);
  const { threadId } = await client.call('agents.open', { agentId: bot.id });
  await client.call('turns.start', { threadId, prompt: 'Read your settings.' });
  await client.settled();
  const keys = (await client.call('agents.settings.read', { threadId })).settings.map(setting => setting.key as string);
  expect(keys).not.toContain('projects');
  expect(keys).not.toContain('eventWakes');
  expect(keys).toContain('addProjects');
});

test('fake agent.addProject: a mochi registers with permission, revocation refuses, nothing is entrusted and no limit', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const bot = await mochi(client);
  const { threadId } = await client.call('agents.open', { agentId: bot.id });
  await client.call('turns.start', { threadId, prompt: 'Set the sites up.' });
  await client.settled();
  const initial = await client.call('agents.runtime.get', { agentId: bot.id });
  expect(initial.addProjects).toBe(false);
  await client.call('agents.runtime.configure', { agentId: bot.id, expectedRevision: bot.revision, config: { ...initial, addProjects: true } });
  for (let n = 0; n < 52; n++) {
    const added = await client.call('agent.addProject', { threadId, path: `/workspace/site-${n}` });
    expect(added.added).toBe(true);
    expect('entrusted' in added).toBe(false);
  }
  const profile = async () => (await client.call('agents.snapshot', {})).profiles.find(agent => agent.id === bot.id)!;
  expect((await profile()).projectIds ?? []).toEqual([]);
  const config = await client.call('agents.runtime.get', { agentId: bot.id });
  await client.call('agents.runtime.configure', { agentId: bot.id, expectedRevision: (await profile()).revision, config: { ...config, addProjects: false } });
  await expect(client.call('agent.addProject', { threadId, path: '/workspace/other' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'addProjects' } });
});

test('fake agent.addProject: a mochi is told that a known project is archived or is Drafts', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const bot = await mochi(client);
  const { threadId } = await client.call('agents.open', { agentId: bot.id });
  await client.call('turns.start', { threadId, prompt: 'Set the sites up.' });
  await client.settled();
  const config = await client.call('agents.runtime.get', { agentId: bot.id });
  await client.call('agents.runtime.configure', { agentId: bot.id, expectedRevision: bot.revision, config: { ...config, addProjects: true } });
  const add = (path: string) => client.call('agent.addProject', { threadId, path });
  expect(await add('C:\\src\\notes')).toMatchObject({ id: 'p-notes', added: false });
  await client.call('projects.archive', { projectId: 'p-notes' });
  await expect(add('C:\\src\\notes')).rejects.toThrow('is archived: a mochi starts threads there once the owner restores it');
  // Its folder can exist before the first draft registers it.
  await expect(add(FAKE_DRAFTS_PATH)).rejects.toThrow('is the Drafts folder: a mochi starts no thread there');
  await expect(add((await client.call('projects.drafts', {})).path)).rejects.toThrow('is the Drafts folder: a mochi starts no thread there');
});

test('fake mochi subagent: its own folder by default, any named active project, never drafts or archived', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const bot = await mochi(client);
  const { threadId } = await client.call('agents.open', { agentId: bot.id });
  await vi.waitFor(async () => expect((await client.call('threads.get', { threadId })).status).toBe('idle'));
  const spawn = (requestId: string, project?: string) => client.call('delegation.spawn', { threadId, task: 'Inspect files', requestId, ...(project ? { project } : {}) });
  expect((await spawn('own')).thread.projectId).toBeNull();
  expect((await spawn('named', 'notes')).thread).toMatchObject({ projectId: 'p-notes', cwd: 'C:\\src\\notes' });
  const start = (project: string) => client.call('agent.spawn', { threadId, requestId: project, project, prompt: 'Check the notes' });
  expect((await start('notes')).thread.projectId).toBe('p-notes');
  const drafts = await client.call('projects.drafts', {});
  await expect(spawn('drafts', drafts.id)).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  await client.call('projects.archive', { projectId: 'p-notes' });
  await expect(start('p-notes')).rejects.toThrow('open project');
  await expect(spawn('archived', 'p-notes')).rejects.toMatchObject({ code: RpcErrorCode.Refused });
});

test('fake built-in mochi: no named project for its subagent, and no way to add one', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const bot = await client.call('agents.builtin.ensure', { kind: 'contacts' });
  const { threadId } = await client.call('agents.open', { agentId: bot.id });
  await client.settled();
  await expect(client.call('delegation.spawn', { threadId, task: 'Inspect files', requestId: 'named', project: 'notes' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, message: expect.stringContaining('unavailable to this mochi') });
  await expect(client.call('agents.settings.request', { threadId, key: 'addProjects', value: true, reason: 'A site' })).rejects.toThrow('addProjects: a built-in mochi adds no projects');
  await expect(client.call('agent.addProject', { threadId, path: '/workspace/other' })).rejects.toThrow('is a built-in mochi: it adds no projects');
});

test('fake conversation in drafts: its subagent may name drafts, its own project, and no other', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const drafts = await client.call('projects.drafts', {});
  const thread = await client.call('threads.create', { projectId: drafts.id, providerId: 'echo', accountId: 'a-echo', title: 'Loose idea' });
  await client.call('turns.start', { threadId: thread.id, prompt: 'Think.' });
  await client.settled();
  const spawn = (project: string) => client.call('delegation.spawn', { threadId: thread.id, task: 'Inspect files', requestId: project, project });
  expect((await spawn(drafts.id)).thread).toMatchObject({ projectId: drafts.id, cwd: thread.cwd });
  await expect(spawn('notes')).rejects.toMatchObject({ code: RpcErrorCode.Refused });
});
