import { expect, vi } from 'vitest';
import { test } from '../../test/fake-client';
import type { FakeClient } from '../fake-client';

/** What the core was asked, by method, from here on. */
function asked(client: FakeClient): (method: string) => unknown[] {
  const spy = vi.spyOn(client, 'call');
  return (method) => spy.mock.calls.filter(([name]) => name === method).map(([, params]) => params);
}

test('a Stop given in a tunnel waits for the machine and goes for its turn alone', async ({ store, client }) => {
  await store.open('t-scheduler');
  const turn = store.openThread!.turns.findLast((one) => one.status === 'running')!;
  client.drop();
  const calls = asked(client);
  const stopped = store.stop();
  await new Promise((done) => setTimeout(done, 5));
  expect(store.stopping).toBe(turn.id);
  expect(store.unsent).toBe(true);
  expect(store.error).toBeNull();
  await client.restore();
  await stopped;
  await vi.waitFor(() => expect(store.openThread!.turns.find((one) => one.id === turn.id)?.status).not.toBe('running'));
  expect(calls('turns.stop').at(-1)).toEqual({ threadId: 't-scheduler', expectedTurnId: turn.id });
  expect(store.error).toBeNull();
  // The next time the machine is away, nothing waits for it any more.
  client.drop();
  expect(store.unsent).toBe(false);
});

test('a Stop given in a tunnel goes, whichever conversation is stopped after it', async ({ store, client }) => {
  await store.open('t-bench');
  await store.open('t-scheduler');
  client.drop();
  const calls = asked(client), stopped = [store.stop()];
  await store.open('t-bench');
  expect(store.openThread?.id).toBe('t-bench');
  stopped.push(store.stop());
  await client.restore();
  await Promise.all(stopped);
  expect(calls('turns.stop').slice(-2)).toEqual([{ threadId: 't-scheduler', expectedTurnId: 'turn-seed-2' }, { threadId: 't-bench', expectedTurnId: 'turn-seed-3' }]);
  expect(store.error).toBeNull();
});

test('an answer given in a tunnel goes once the machine is back', async ({ store, client }) => {
  client.drop();
  const answered = store.answerQuestion('t-scheduler', 'qst-seed-1', ['short']);
  const allowed = store.answer('req-seed-1', 'deny');
  await new Promise((done) => setTimeout(done, 5));
  expect(store.error).toBeNull();
  expect(store.answersLeaving).toBe(true);
  await client.restore();
  expect(await answered).toBe(true);
  expect(await allowed).toBe(true);
  expect(store.answersLeaving).toBe(false);
  expect((await client.call('questions.list', {})).map((one) => one.id)).not.toContain('qst-seed-1');
});

test('an answer given in a tunnel is let go when another device answered meanwhile', async ({ store, client }) => {
  client.drop();
  const calls = asked(client);
  const answered = store.answerQuestion('t-scheduler', 'qst-seed-1', ['short']);
  await client.elsewhere('questions.skip', { threadId: 't-scheduler', questionId: 'qst-seed-1' });
  await client.restore();
  expect(await answered).toBe(false);
  expect(calls('questions.answer')).toHaveLength(1);
  expect(store.error).toBeNull();
});
