import { expect, vi } from 'vitest';
import { RpcErrorCode, type AgentProfile } from '@boite/contracts';
import { test } from '../../test/fake-client';
import type { FakeClient } from '../fake-client';

const selection = { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null, permissionMode: 'default' } as const;

async function mochi(client: FakeClient, name: string, projectIds?: string[]): Promise<AgentProfile> {
  return client.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', status: 'active', ...(projectIds ? { projectIds } : {}), selection } });
}

const fileTrigger = (agentId: string, projectId: string) => ({
  agentId, source: { kind: 'file' as const, projectId, patterns: [], debounceMs: 100 },
  name: 'Watch project', prompt: 'Inspect edits.', enabled: true, cooldownSeconds: 60,
});

test('fake mochi profiles: historical projectIds are normalized to [], seeded and saved', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0, agentsDemo: true });
  expect((await mochi(client, 'Scout', ['p-boite'])).projectIds).toEqual([]);
  for (const profile of (await client.call('agents.snapshot', {})).profiles) expect(profile.projectIds).toEqual([]);
});

test('fake merge: no project count or limit, and the merged mochi holds no projects', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const one = await mochi(client, 'Scout', ['p-boite']);
  const two = await mochi(client, 'Second', ['p-notes']);
  const preview = await vi.waitFor(async () => {
    const found = await client.call('agents.merge.preview', { agentIds: [one.id, two.id] });
    if (found.plan === null) throw new Error('not ready');
    return found;
  });
  expect(preview.plan?.projects).toBe(0);
  const merged = await client.call('agents.merge', { agentIds: [one.id, two.id], into: one.id, name: 'Scout' });
  expect((await client.call('agents.snapshot', {})).profiles.find(profile => profile.id === merged.agentId)?.projectIds).toEqual([]);
});

test('fake desk: a thread a mochi starts joins it, a merge keeps the firmest follow and the undo hands back what grew firmer', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const one = await mochi(client, 'Scout');
  const two = await mochi(client, 'Second');
  const { threadId } = await client.call('agents.open', { agentId: two.id });
  await client.settled();
  const desk = async (agentId: string) => Object.fromEntries((await client.call('agents.snapshot', { desk: agentId })).watches!.map(watch => [watch.threadId, watch.origin]));
  const started = (await client.call('agent.spawn', { threadId, requestId: 'first', project: 'notes', prompt: 'Check the notes' })).thread.id;
  expect(await desk(two.id)).toEqual({ [started]: 'started' });
  // Watching a thread it started keeps the firmer origin, as on the core.
  await client.call('agents.watch', { agentId: two.id, watchThreadId: started, watched: true });
  expect(await desk(two.id)).toEqual({ [started]: 'started' });
  await client.call('agents.watch', { agentId: one.id, watchThreadId: started, watched: true });
  const lent = (await client.call('threads.create', { projectId: 'p-notes', providerId: 'echo', accountId: 'a-echo', title: 'Lent' })).id;
  await client.call('agents.entrust', { threadId: lent, agentId: two.id });
  await client.settled();

  const { agentId } = await client.call('agents.merge', { agentIds: [one.id, two.id], into: one.id, name: 'Scout' });
  expect(await desk(agentId)).toEqual({ [started]: 'started', [lent]: 'entrusted' });
  await client.settled();
  await client.call('agents.watch', { agentId, watchThreadId: lent, watched: true });
  await client.call('agents.merge.undo', { agentId });
  expect(await desk(one.id)).toEqual({ [started]: 'followed', [lent]: 'followed' });
  expect(await desk(two.id)).toEqual({ [started]: 'started', [lent]: 'entrusted' });
});

test('fake desk: an entrustment that ended during a merge is gone after the undo, and one given since comes with its follow', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const one = await mochi(client, 'Scout');
  const two = await mochi(client, 'Second');
  const desk = async (agentId: string) => Object.fromEntries((await client.call('agents.snapshot', { desk: agentId })).watches!.map(watch => [watch.threadId, watch.origin]));
  const thread = async (title: string) => (await client.call('threads.create', { projectId: 'p-notes', providerId: 'echo', accountId: 'a-echo', title })).id;
  const [taken, kept, given] = [await thread('Taken'), await thread('Kept'), await thread('Given')];
  for (const threadId of [taken, kept]) await client.call('agents.entrust', { threadId, agentId: one.id });
  await client.call('agents.watch', { agentId: two.id, watchThreadId: given, watched: true });
  await client.settled();

  const { agentId } = await client.call('agents.merge', { agentIds: [one.id, two.id], into: one.id, name: 'Scout' });
  await client.call('agents.entrust', { threadId: taken, agentId: null });
  await client.call('agents.entrust', { threadId: given, agentId });
  await client.settled();
  await client.call('agents.merge.undo', { agentId });
  expect(await desk(one.id)).toEqual({ [kept]: 'entrusted', [given]: 'entrusted' });
  expect(await desk(two.id)).toEqual({ [given]: 'followed' });
});

test('fake triggers: a personal mochi watches any active project outside drafts, never an archived one, a draft or as a built-in', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const bot = await mochi(client, 'Scout');
  const { trigger } = await client.call('agents.trigger.save', { value: fileTrigger(bot.id, 'p-notes') });
  expect(trigger.enabled).toBe(true);
  const drafts = (await client.call('projects.list', {})).find(project => project.kind === 'drafts');
  if (drafts) await expect(client.call('agents.trigger.save', { value: fileTrigger(bot.id, drafts.id) })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  await client.call('projects.archive', { projectId: 'p-boite' });
  await expect(client.call('agents.trigger.save', { value: fileTrigger(bot.id, 'p-boite') })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  const builtin = (await client.call('agents.snapshot', {})).profiles.find(profile => profile.builtin);
  if (builtin) await expect(client.call('agents.trigger.save', { value: fileTrigger(builtin.id, 'p-notes') })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
});

test('fake project categories: a personal mochi places any active project, not a draft', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const bot = await mochi(client, 'Scout');
  const { threadId } = await client.call('agents.open', { agentId: bot.id });
  await client.call('projects.addCategory', { name: 'Work' });
  const listed = await client.call('agent.projectCategories', { threadId, action: { kind: 'set', project: 'p-notes', category: 'Work' } });
  expect(listed.find(category => category.name === 'Work')?.projects).toHaveLength(1);
});

test('fake incidents: a personal mochi reads an active project, not an archived one', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  await client.call('settings.set', { incidents: true });
  const bot = await mochi(client, 'Scout');
  const { threadId } = await client.call('agents.open', { agentId: bot.id });
  expect((await client.call('incidents.list', { threadId, projectId: 'p-notes' })).incidents).toEqual([]);
  await client.call('projects.archive', { projectId: 'p-notes' });
  await expect(client.call('incidents.list', { threadId, projectId: 'p-notes' })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
});
