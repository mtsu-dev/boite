import { expect, test, vi } from 'vitest';
import { FakeClient } from '../fake-client';
import { fakeCore } from './coordination';

test('model approval changes the next effort without adding an answer turn', async () => {
  const client = new FakeClient({ delayMs: 5 });
  const threadId = 't-descriptors';
  await client.connect();
  try {
    const turn = await client.call('turns.start', { threadId, prompt: 'Review' });
    const before = await client.call('agent.model', { threadId });
    const effort = before.effort === 'low' ? 'high' : 'low';
    expect(await client.call('agent.model', { threadId, effort })).toMatchObject({ when: 'turn-end', effort });
    await vi.waitFor(async () => expect((await client.call('questions.list', { threadId })).some(q => q.modelSwitch)).toBe(true));
    const card = (await client.call('questions.list', { threadId })).find(q => q.modelSwitch)!;
    expect((await client.call('agent.model', { threadId })).effort).toBe(before.effort);
    await client.call('questions.answer', { threadId, questionId: card.id, optionIds: ['once'] });
    const after = await client.call('threads.get', { threadId });
    expect(after.effort).toBe(effort);
    expect(after.turns.at(-1)?.id).toBe(turn.id);
  } finally { client.close(); }
});

test('a queued target can be read but cannot receive a model change', async () => {
  const client = new FakeClient({ coreId: 'desk', delayMs: 5 });
  const threadId = 't-descriptors', target = 't-trace';
  await client.connect();
  try {
    const turn = await client.call('turns.start', { threadId, prompt: '[permission]' });
    const child = fakeCore('desk')!.thread(target);
    child.parentThreadId = threadId;
    child.turns.push({ ...turn, threadId: target, id: 'queued', status: 'queued', startedAt: null });
    expect((await client.call('agent.model', { threadId, target })).when).toBe('current');
    await expect(client.call('agent.model', { threadId, target, effort: 'low' })).rejects.toThrow('regular turn');
  } finally { client.close(); }
});

test('a change to a metered provider names the charge on its one-time approval', async () => {
  const client = new FakeClient({ coreId: 'metered', delayMs: 5 });
  await client.connect();
  try {
    const { id: threadId } = await client.call('threads.create', { projectId: 'p-notes', providerId: 'claude', accountId: 'a-claude-main', model: 'claude-opus-5-5' });
    const ctx = fakeCore('metered')!;
    ctx.apiKeyProviders.add('echo');
    await client.call('turns.start', { threadId, prompt: 'Review' });
    await client.call('agent.model', { threadId, model: 'echo/echo-1' });
    const card = async () => (await client.call('questions.list', { threadId })).find(q => q.modelSwitch);
    await vi.waitFor(async () => expect((await card())?.text).toContain('billed per token'));
    expect((await card())?.options.map(o => o.id)).toEqual(['refuse', 'once']);
  } finally { client.close(); }
});
