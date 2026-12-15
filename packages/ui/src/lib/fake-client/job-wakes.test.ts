import { expect, test } from 'vitest';
import { FakeClient } from '../fake-client';

test('the fake core takes a BoiteOS job wake as the core does: a turn at once, then a duplicate, an empty text and an unknown thread ignored', async () => {
  const client = new FakeClient({ delayMs: 0 });
  await client.connect();
  try {
    const thread = (await client.call('threads.list', {})).find(entry => !entry.archived && entry.status === 'idle' && !entry.parentThreadId)!;
    const started = await client.call('threads.jobWake', { threadId: thread.id, job: 'j1', text: 'build ok' });
    expect(started).toMatchObject({ outcome: 'started', turnId: expect.any(String) });
    expect(await client.call('threads.jobWake', { threadId: thread.id, job: 'j1', text: 'build ok' })).toEqual({ outcome: 'duplicate' });
    expect(await client.call('threads.jobWake', { threadId: thread.id, job: 'j2', text: '  ' })).toEqual({ outcome: 'ignored', reason: 'empty text' });
    expect(await client.call('threads.jobWake', { threadId: 'thr_missing', job: 'j3', text: 'x' })).toEqual({ outcome: 'ignored', reason: 'unknown or deleted thread' });
  } finally { client.close(); }
});

test('Stop drops a queued wake and reports it, then ignores wakes until the user writes, as the core does', async () => {
  const client = new FakeClient({ delayMs: 0 });
  await client.connect();
  try {
    const thread = (await client.call('threads.list', {})).find(entry => !entry.archived && entry.status === 'idle' && !entry.parentThreadId)!;
    await client.call('turns.start', { threadId: thread.id, prompt: 'work' });
    expect(await client.call('threads.jobWake', { threadId: thread.id, job: 'j1', text: 'done' })).toEqual({ outcome: 'queued' });
    expect(await client.call('turns.stop', { threadId: thread.id })).toEqual({ stopped: true });
    expect(await client.call('threads.jobWake', { threadId: thread.id, job: 'j2', text: 'done' })).toEqual({ outcome: 'ignored', reason: 'the thread is paused' });
    // The user's prompt lifts the hold.
    await client.call('turns.start', { threadId: thread.id, prompt: 'go on' });
    expect(await client.call('threads.jobWake', { threadId: thread.id, job: 'j3', text: 'done' })).toEqual({ outcome: 'queued' });
    await expect.poll(async () => (await client.call('threads.list', {})).find(entry => entry.id === thread.id)?.status).toBe('idle');
    expect(await client.call('turns.stop', { threadId: thread.id })).toEqual({ stopped: false });
  } finally { client.close(); }
});

test('a wake past the byte cap carries the cut note, and a job past the pending limit is named without its text', async () => {
  const client = new FakeClient({ delayMs: 0 });
  await client.connect();
  try {
    const thread = (await client.call('threads.list', {})).find(entry => !entry.archived && entry.status === 'idle' && !entry.parentThreadId)!;
    await client.call('turns.start', { threadId: thread.id, prompt: 'work' });
    // Sent together, so the turn is still running when the last one lands.
    const taken = await Promise.all([
      client.call('threads.jobWake', { threadId: thread.id, job: 'j0', text: 'é'.repeat(5_000) }),
      ...Array.from({ length: 20 }, (_, index) => client.call('threads.jobWake', { threadId: thread.id, job: `j${index + 1}`, text: `job ${index + 1} done` })),
    ]);
    expect(taken.every(result => result.outcome === 'queued')).toBe(true);
    const prompt = async () => {
      const { messages } = await client.call('messages.list', { threadId: thread.id, from: 0, limit: 500 });
      const part = messages.flatMap(message => message.parts).find(part => part.type === 'text' && part.text.includes('Job j0:'));
      return part?.type === 'text' ? part.text : '';
    };
    await expect.poll(prompt).toContain('Job j0:');
    const text = await prompt();
    expect(text).toContain(`${'é'.repeat(4_096)}\n[cut: 1808 more bytes]`);
    expect(text).toContain('Job j19:\njob 19 done');
    expect(text).toContain('Job j20:\n(its text is left out: more than 20 jobs ended while this thread was busy)');
  } finally { client.close(); }
});
