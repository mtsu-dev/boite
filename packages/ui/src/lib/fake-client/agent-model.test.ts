import { expect, test, vi } from 'vitest';
import { FakeClient } from '../fake-client';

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
