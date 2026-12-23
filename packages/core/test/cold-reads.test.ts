import { afterEach, expect, spyOn, test } from 'bun:test';
import type { CoreClient } from '../src/client.ts';
import type { Journal } from '../src/journal.ts';
import { echoThread, startTestCore, type TestCore } from './harness.ts';
import { rejection } from './settle.ts';

let harness: TestCore;
afterEach(async () => { await harness.stop(); });

type Rows = Journal['pages']['rows'];
/** What the Worker is asked for, each read held until `open`. */
function gate(): { asked: string[]; open(): void } {
  const { pages } = harness.core.journal, own = pages.rows.bind(pages) as Rows;
  const opened = Promise.withResolvers<void>(), asked: string[] = [];
  pages.rows = (async (sql, ...params) => { asked.push(sql); await opened.promise; return own(sql, ...params); }) as Rows;
  return { asked, open: opened.resolve };
}
const until = async (done: () => boolean): Promise<void> => { while (!done()) await Bun.sleep(1); };

/** A thread of three turns, on a core that takes every request for a slow one. */
async function slowCore(slowReadMs = 0): Promise<{ client: CoreClient; threadId: string }> {
  harness = await startTestCore({ slowReadMs });
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const { journal } = harness.core;
  for (const n of [0, 1, 2]) {
    journal.putTurn({ id: `trn_${n}`, threadId, status: 'done', queuedAt: n * 10 + 1, startedAt: n * 10 + 1, finishedAt: n * 10 + 5, usage: null, error: null });
    journal.putMessage({ id: `ask_${n}`, threadId, turnId: `trn_${n}`, role: 'user', state: 'complete', createdAt: n * 10 + 1, parts: [{ type: 'text', text: `question ${n}` }] });
    journal.putMessage({ id: `answer_${n}`, threadId, turnId: `trn_${n}`, role: 'assistant', state: 'complete', createdAt: n * 10 + 2,
      parts: [{ type: 'tool', toolId: `t${n}`, name: 'Agent', input: { prompt: 'Review' }, output: 'x'.repeat(50_000), status: 'done' }] });
  }
  return { client, threadId };
}

test('on a slow disk a request waits for its pages, the frames after it wait their turn, and the answer is what the journal holds then', async () => {
  const { client, threadId } = await slowCore();
  // The first one arms it: nothing said this machine was slow before.
  const before = await client.call('threads.get', { threadId });
  const held = gate(), order: string[] = [];
  const read = client.call('threads.get', { threadId }).then(page => { order.push('threads.get'); return page; });
  const list = client.call('projects.list', {}).then(() => { order.push('projects.list'); });
  await until(() => held.asked.length > 0);
  // Another client is not held up, and what happens meanwhile is in the answer.
  const other = await harness.connect();
  await other.call('threads.update', { threadId, title: 'Renamed meanwhile' });
  harness.core.journal.putMessage({ id: 'late', threadId, turnId: 'trn_2', role: 'assistant', state: 'complete', createdAt: 25, parts: [{ type: 'text', text: 'late' }] });
  expect(order).toEqual([]);
  held.open();
  const page = await read;
  await list;
  expect(order).toEqual(['threads.get', 'projects.list']);
  expect(page.title).toBe('Renamed meanwhile');
  expect(page.messages.map(message => message.id)).toEqual([...before.messages.map(message => message.id), 'late']);
});

test('a machine whose requests are quick asks the Worker for nothing', async () => {
  const { client, threadId } = await slowCore(Number.MAX_SAFE_INTEGER);
  const { asked } = gate();
  await client.call('threads.get', { threadId });
  await client.call('messages.list', { threadId, before: 'answer_2' });
  await client.call('threads.stats', { threadId });
  expect(asked).toEqual([]);
});

test('a return to a thread nothing changed in reads no message ahead', async () => {
  const { client, threadId } = await slowCore();
  const first = await client.call('threads.get', { threadId, compactTools: true, sync: true });
  const { asked, open } = gate();
  const quiet = await client.call('threads.get', { threadId, after: 'answer_2', compactTools: true, sync: first.messagesSync });
  expect(quiet.messagesUnchanged).toBe(true);
  expect(asked).toEqual([]);
  harness.core.journal.putMessage({ id: 'late', threadId, turnId: 'trn_2', role: 'assistant', state: 'complete', createdAt: 25, parts: [{ type: 'text', text: 'late' }] });
  open();
  const changed = await client.call('threads.get', { threadId, after: 'answer_2', compactTools: true, sync: first.messagesSync });
  expect(changed.messages.at(-1)?.id).toBe('late');
  expect(asked.length).toBeGreaterThan(0);
});

test('a client that leaves while its pages are read costs no answer, and what it asked to change is still done', async () => {
  const { client, threadId } = await slowCore();
  await client.call('threads.get', { threadId });
  const held = gate(), dispatch = spyOn(harness.core.router, 'dispatch');
  const leaving = await harness.connect(), forking = await harness.connect();
  const left = rejection(leaving.call('messages.list', { threadId, before: 'answer_2' }));
  const forked = rejection(forking.call('threads.fork', { threadId, messageId: 'answer_1' }));
  await until(() => held.asked.length === 2);
  dispatch.mockClear();
  leaving.close();
  forking.close();
  await Promise.all([left, forked]);
  const copy = client.next('thread.created');
  held.open();
  const { id } = await copy;
  expect(harness.core.journal.listMessages(id)).toHaveLength(4);
  // Its frame came before the fork's: it had its turn, and was not read for nobody.
  expect(dispatch.mock.calls.map(([method]) => method)).toEqual(['threads.fork']);
  dispatch.mockRestore();
});

test('the Worker can read what each request comes to', async () => {
  const { client, threadId } = await slowCore();
  await client.call('threads.get', { threadId });
  const { pages } = harness.core.journal, own = pages.rows.bind(pages) as Rows;
  const answers: unknown[] = [];
  pages.rows = (async (sql, ...params) => { const rows = await own(sql, ...params); answers.push(rows); return rows; }) as Rows;
  /** How many reads `call` had made ahead, each of which found rows. */
  const reads = async (call: Promise<unknown>): Promise<number> => {
    await call;
    for (const rows of answers) expect(Object.values((rows as object[])[0]!)[0]).toBeGreaterThan(0);
    return answers.splice(0).length;
  };
  expect(await reads(client.call('threads.get', { threadId }))).toBe(1);
  expect(await reads(client.call('threads.get', { threadId, around: 'answer_1' }))).toBe(2);
  expect(await reads(client.call('threads.get', { threadId, after: 'answer_1' }))).toBe(1);
  expect(await reads(client.call('messages.list', { threadId, before: 'answer_1' }))).toBe(1);
  expect(await reads(client.call('messages.list', { threadId, after: 'ask_1' }))).toBe(1);
  expect(await reads(client.call('messages.list', { threadId, from: 2 }))).toBe(1);
  expect(await reads(client.call('threads.stats', { threadId }))).toBe(1);
  expect(await reads(client.call('delegation.get', { threadId }))).toBe(1);
  expect(await reads(client.call('files.changes', { threadId }))).toBe(1);
  expect(await reads(client.call('threads.fork', { threadId, messageId: 'answer_1' }))).toBe(1);
  expect(await reads(client.call('threads.rewind', { threadId, messageId: 'ask_1' }))).toBe(1);
  // A wrong parameter reads nothing, and the handler refuses it as it always did.
  expect((await rejection(client.call('messages.list', { threadId, before: 5 as never }))).reason).toBeInstanceOf(Error);
  expect(Object.values((answers as object[][])[0]![0]!).every(value => !value)).toBe(true);
});
