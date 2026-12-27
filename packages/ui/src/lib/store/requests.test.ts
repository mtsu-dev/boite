import { expect, vi } from 'vitest';
import { FakeClient } from '../fake-client';
import { test } from '../../test/fake-client';

test('a conversation put away from another page no longer waits, and is not asked what it wants', async ({ ready }) => {
  const heard = vi.spyOn(FakeClient.prototype, 'on');
  const { store, client } = await ready({ delayMs: 0 });
  const row = store.rowOf('t-scheduler')!;
  await vi.waitFor(() => expect(store.hasRequest('question', row.id)).toBe(true));
  const calls = vi.spyOn(client, 'call');
  // Its row can leave before its turn has stopped: it still reads as waiting.
  const gone = { ...JSON.parse(JSON.stringify(row)) as typeof row, archived: true };
  for (const [event, handler] of heard.mock.calls) if (event === 'thread.updated') (handler as (summary: typeof gone) => void)(gone);
  heard.mockRestore();
  expect(store.hasRequest('question', row.id)).toBe(false);
  expect(calls.mock.calls.map(([method]) => method)).not.toContain('questions.list');
});
