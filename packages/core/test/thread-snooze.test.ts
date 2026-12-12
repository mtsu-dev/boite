import { afterEach, describe, expect, test } from 'bun:test';
import { mkdtemp } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { RpcErrorCode, type ThreadSummary } from '@boite/contracts';
import { echoThread, removeDir, startTestCore, startTurn, waitFor, type TestCore } from './harness.ts';
import { rejection } from './settle.ts';

const cores: TestCore[] = [];
const dirs: string[] = [];
afterEach(async () => {
  for (const core of cores.splice(0)) await core.stop();
  for (const dir of dirs.splice(0)) await removeDir(dir);
});

async function start(dataDir?: string): Promise<TestCore> {
  const dir = dataDir ?? await mkdtemp(join(tmpdir(), 'boite-snooze-'));
  if (dataDir === undefined) dirs.push(dir);
  const harness = await startTestCore({ dataDir: dir });
  cores.push(harness);
  return harness;
}

async function row(harness: TestCore, threadId: string): Promise<ThreadSummary> {
  const client = await harness.connect();
  try { return await client.call('threads.get', { threadId }); } finally { client.close(); }
}

describe('threads.snooze', () => {
  test('a thread put off comes back unread when its time comes, and a second identical snooze is not an update', async () => {
    const harness = await start();
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    const seen: (number | null | undefined)[] = [];
    client.on('thread.updated', summary => { if (summary.id === threadId) seen.push(summary.snoozedUntil); });

    const until = Date.now() + 400;
    expect((await client.call('threads.snooze', { threadId, until })).snoozedUntil).toBe(until);
    expect((await client.call('threads.snooze', { threadId, until })).snoozedUntil).toBe(until);
    expect((await client.call('threads.list', {})).find(t => t.id === threadId)?.snoozedUntil).toBe(until);
    await waitFor(() => seen.at(-1) === null, 5000);
    expect(seen.filter(value => value === until)).toHaveLength(1);
    const back = await row(harness, threadId);
    expect(back).toMatchObject({ snoozedUntil: null, unread: true });
  });

  test('null brings it back at once, as read as it was', async () => {
    const harness = await start();
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    await client.call('threads.snooze', { threadId, until: Date.now() + 3_600_000 });
    expect(await client.call('threads.snooze', { threadId, until: null })).toMatchObject({ snoozedUntil: null, unread: false });
    expect(harness.core.journal.getSetting('thread-snoozes')).toBeUndefined();
  });

  test('refuses a past or far time and an archived thread, naming the field', async () => {
    const harness = await start();
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    for (const until of [Date.now() - 1000, Date.now() + 400 * 24 * 3_600_000, 'tomorrow' as unknown as number]) {
      const { reason } = await rejection(client.call('threads.snooze', { threadId, until }));
      expect(reason).toMatchObject({ rpc: { code: RpcErrorCode.Refused, data: { field: 'until' } } });
    }
    await client.call('threads.archive', { threadId, archived: true });
    expect((await rejection(client.call('threads.snooze', { threadId, until: Date.now() + 60_000 }))).reason).toMatchObject({ rpc: { code: RpcErrorCode.Refused, data: { field: 'threadId' } } });
  });

  test('archiving drops the snooze, and a message from the user brings the thread back early', async () => {
    const harness = await start();
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    await client.call('threads.snooze', { threadId, until: Date.now() + 3_600_000 });
    await client.call('threads.archive', { threadId, archived: true });
    expect(harness.core.snoozes.of(threadId)).toBeNull();
    await client.call('threads.archive', { threadId, archived: false });
    expect((await row(harness, threadId)).snoozedUntil).toBeNull();

    await client.call('threads.snooze', { threadId, until: Date.now() + 3_600_000 });
    await client.call('threads.subscribe', { threadId });
    const finished = await startTurn(client, threadId, 'back to it');
    await finished;
    await waitFor(() => harness.core.snoozes.of(threadId) === null);
    expect((await row(harness, threadId)).snoozedUntil).toBeNull();
  });

  test('a new question from its agent brings it back early', async () => {
    const harness = await start();
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    await client.call('threads.subscribe', { threadId });
    await startTurn(client, threadId, 'hello');
    const observer = await harness.connect();
    let last: ThreadSummary | null = null;
    observer.on('thread.updated', (summary) => { if (summary.id === threadId) last = summary; });
    // The second question comes while the first is still open.
    for (const text of ['Which one?', 'And this one?']) {
      await client.call('threads.snooze', { threadId, until: Date.now() + 3_600_000 });
      await client.call('questions.ask', { threadId, text, async: true, options: ['short', 'long'] });
      await waitFor(() => harness.core.snoozes.of(threadId) === null);
      expect((await row(harness, threadId)).snoozedUntil).toBeNull();
      // The row a client keeps is the woken one, not the snoozed one the question was announced with.
      await Bun.sleep(100);
      expect(last).toMatchObject({ snoozedUntil: null });
    }
    observer.close();
  });

  test('a move to another machine brings it back: the copy there starts listed', async () => {
    const harness = await start();
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    await client.call('threads.snooze', { threadId, until: Date.now() + 3_600_000 });
    const listed = await row(harness, threadId);
    // The row a move announces as it starts, as the machine move writes it.
    harness.core.bus.afterCommit(() => harness.core.bus.emit('thread.updated', { ...listed, machineMove: { status: 'moving' } as ThreadSummary['machineMove'] }));
    await waitFor(() => harness.core.snoozes.of(threadId) === null);
    expect((await row(harness, threadId)).snoozedUntil).toBeNull();
  });

  test('a snooze survives a restart, and one whose time passed while the core was down comes back at start', async () => {
    const first = await start();
    const client = await first.connect();
    const { threadId } = await echoThread(first, client);
    const { threadId: soon } = await echoThread(first, client, 'soon');
    const later = Date.now() + 3_600_000;
    await client.call('threads.snooze', { threadId, until: later });
    await client.call('threads.snooze', { threadId: soon, until: Date.now() + 300 });
    client.close();
    cores.splice(cores.indexOf(first), 1);
    await first.stop();
    await Bun.sleep(400);

    const next = await start(first.dataDir);
    expect((await row(next, threadId)).snoozedUntil).toBe(later);
    await waitFor(() => next.core.snoozes.of(soon) === null);
    expect(await row(next, soon)).toMatchObject({ snoozedUntil: null, unread: true });
  });
});
