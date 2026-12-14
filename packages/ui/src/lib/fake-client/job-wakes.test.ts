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
