import { afterEach, beforeEach, expect, test } from 'bun:test';
import type { ThreadSummary, Turn } from '@boite/contracts';
import { echoThread, startTestCore, type TestCore } from './harness.ts';
import { recordWhip, whipStats } from '../src/whips.ts';
import { thrown } from './settle.ts';

const DAY = 86_400_000;
const D0 = Date.UTC(2026, 8, 1);
const EDGES = [D0, D0 + DAY, D0 + 2 * DAY];

let harness: TestCore;

beforeEach(async () => { harness = await startTestCore(); });
afterEach(async () => { await harness.stop(); });

function routed(thread: ThreadSummary, id: string, queuedAt: number, model: string): Turn {
  return {
    id, threadId: thread.id, status: 'done', queuedAt, startedAt: queuedAt, finishedAt: queuedAt + 1, usage: null, error: null,
    execution: { providerId: thread.providerId, accountId: thread.accountId, model, effort: null, speed: null, permissionMode: thread.permissionMode, sessionId: null, sessionGeneration: 0, selectionVersion: 0 },
  };
}

test('whips.stats sums cracks per day, conversation and the model its latest turn ran', async () => {
  const client = await harness.connect();
  const { threadId: firstId } = await echoThread(harness, client, 'Slow one');
  const { threadId: secondId } = await echoThread(harness, client, 'Fast one');
  const { journal } = harness.core;
  const first = journal.getThread(firstId)!;
  journal.putTurn(routed(first, 'turn_old', D0 - 10, 'echo-small'));
  journal.putTurn(routed(first, 'turn_new', D0 - 5, 'echo-large'));

  recordWhip(harness.core, firstId, D0 + 10);
  recordWhip(harness.core, firstId, D0 + DAY + 10);
  recordWhip(harness.core, firstId, D0 + DAY + 20);
  recordWhip(harness.core, secondId, D0 + 30);
  recordWhip(harness.core, null, D0 + 40);
  // Out of range on both sides: counted only all time.
  recordWhip(harness.core, firstId, D0 - 1);
  recordWhip(harness.core, firstId, D0 + 2 * DAY);

  const stats = await client.call('whips.stats', { edges: EDGES });
  expect(stats.buckets).toEqual([3, 2]);
  expect(stats.total).toBe(5);
  expect(stats.unattributed).toBe(1);
  expect(stats.allTime).toBe(7);
  expect(stats.lastAt).toBe(D0 + 2 * DAY);
  expect(stats.threads.map(entry => [entry.title, entry.count])).toEqual([['Slow one', 3], ['Fast one', 1]]);
  expect(stats.threads[0]).toMatchObject({ threadId: firstId, model: 'echo-large', lastAt: D0 + DAY + 20 });
  expect(stats.models[0]).toEqual({ providerId: first.providerId, model: 'echo-large', count: 3 });
});

test('a renamed or removed conversation keeps the name it was whipped under, and a private one names nothing', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client, 'Before');
  const { threadId: privateId } = await echoThread(harness, client, 'Secret plans');
  const { journal } = harness.core;
  journal.putThread({ ...journal.getThread(privateId)!, incognito: true });
  recordWhip(harness.core, threadId, D0 + 1);
  recordWhip(harness.core, privateId, D0 + 2);
  journal.putThread({ ...journal.getThread(threadId)!, title: 'After' });

  const stats = whipStats(harness.core, EDGES, false);
  expect(stats.threads.map(entry => entry.title)).toEqual(['Before']);
  expect(stats.unattributed).toBe(1);
  expect(JSON.stringify(stats)).not.toContain('Secret plans');
  expect(stats.models.reduce((sum, entry) => sum + entry.count, 0)).toBe(1);

  // Removed: the owner still reads its name, a paired device counts it under no conversation.
  journal.stageThreadDeletion(threadId, [journal.getThread(threadId)!]);
  expect(whipStats(harness.core, EDGES, false).threads.map(entry => entry.title)).toEqual(['Before']);
  const device = whipStats(harness.core, EDGES, true);
  expect([device.threads, device.total, device.unattributed]).toEqual([[], 2, 2]);
  expect(device.models.reduce((sum, entry) => sum + entry.count, 0)).toBe(1);
});

test('a last turn on the default model names no model, and every model reaches the page to be added across machines', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client, 'Default');
  const { journal } = harness.core;
  const thread = journal.getThread(threadId)!;
  const turn = routed(thread, 'turn_default', D0 - 5, 'unused');
  journal.putTurn({ ...turn, execution: { ...turn.execution!, model: null } });
  // A model picked after that turn is not what it ran.
  journal.putThread({ ...journal.getThread(threadId)!, model: 'echo-picked' });
  recordWhip(harness.core, threadId, D0 + 1);
  expect(whipStats(harness.core, EDGES, false).models).toEqual([{ providerId: thread.providerId, model: null, count: 1 }]);

  for (let index = 0; index < 11; index += 1) {
    journal.putTurn(routed(thread, `turn_${index}`, D0 + index, `echo-${index}`));
    recordWhip(harness.core, threadId, D0 + 100 + index);
  }
  expect(whipStats(harness.core, EDGES, false).models).toHaveLength(12);
});

test('whips.record and whips.stats refuse what is not a thread or ascending edges', async () => {
  const client = await harness.connect();
  expect(await thrown(client.call('whips.record', { threadId: 'thr_missing' }))).toThrow('no thread thr_missing');
  expect(await thrown(client.call('whips.record', { threadId: 42 as unknown as string }))).toThrow('whips.record.threadId');
  expect(await thrown(client.call('whips.stats', { edges: [D0 + DAY, D0] }))).toThrow('whips.stats.edges');
  const { at } = await client.call('whips.record', { threadId: null });
  expect(Math.abs(at - Date.now())).toBeLessThan(5_000);
});
