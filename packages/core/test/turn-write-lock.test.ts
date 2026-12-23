import { Database } from 'bun:sqlite';
import { existsSync } from 'node:fs';
import { afterEach, expect, jest, test } from 'bun:test';
import { echoDriver } from '../src/drivers/echo.ts';
import { setDriver } from '../src/drivers/index.ts';
import { ReadAhead } from '../src/journal/read-ahead.ts';
import { eraseHistoryOnce, scheduleHistoryErase } from '../src/journal/thread-erase.ts';
import { purgeExpiredThreads, scheduleThreadDeletionRetention } from '../src/threads/deletion-retention.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';

let harness: TestCore | undefined;
let holder: Bun.Subprocess | undefined;

afterEach(async () => {
  holder?.kill();
  await holder?.exited;
  holder = undefined;
  await harness?.stop();
  harness = undefined;
});

/**
 * Another process takes the journal's write lock and keeps it for `ms`. Call it
 * right before the write under test: that write runs on the core's thread
 * without yielding, so the release lands while SQLite waits on that thread.
 * The wait for the lock does not yield either: a write the core starts by
 * itself, a new project's icon, would meet the lock before the one under test.
 */
function holdWriteLock(core: TestCore['core'], ms = 300): Promise<number> {
  const { filename } = core.journal.db;
  const locked = `${filename}-test-locked`;
  const child = holder = Bun.spawn([process.execPath, '-e', `
    const { writeFileSync } = require('node:fs');
    const { Database } = require('bun:sqlite');
    const [file, locked, ms] = process.argv.slice(1);
    const db = new Database(file);
    db.exec('PRAGMA busy_timeout = 5000');
    db.exec('BEGIN IMMEDIATE');
    writeFileSync(locked, '');
    Bun.sleepSync(Number(ms));
    db.exec('ROLLBACK');
    db.close();
  `, filename, locked, String(ms)], { stdout: 'ignore', stderr: 'inherit' });
  const deadline = Date.now() + 30_000;
  while (!existsSync(locked)) {
    if (Date.now() > deadline) throw new Error('the lock holder did not take the lock');
    Bun.sleepSync(2);
  }
  return child.exited;
}

test('a standalone thread write waits for the journal lock before reading usage', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const thread = harness.core.threads.require(threadId);
  const journal = harness.core.journal;
  const released = holdWriteLock(harness.core);
  journal.putThread({ ...thread, id: 'thr_new' });
  expect(await released).toBe(0);
  expect(journal.getThread('thr_new')?.title).toBe(thread.title);
});

test('a standalone turn write waits for the journal lock before reading usage', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const journal = harness.core.journal;
  const usage = { inputTokens: 7, outputTokens: 2, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null };
  const released = holdWriteLock(harness.core);
  journal.putTurn({ id: 'turn_new', threadId, status: 'done', queuedAt: 1, startedAt: 2, finishedAt: 3, usage, error: null });
  expect(await released).toBe(0);
  expect(journal.getTurn('turn_new')?.usage).toEqual(usage);
  expect(journal.db.query('SELECT turns, input_tokens, output_tokens FROM usage_slots').all()).toEqual([{ turns: 1, input_tokens: 7, output_tokens: 2 }]);
});

test('an append whose projection reads first waits for the journal lock', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const journal = harness.core.journal;
  const released = holdWriteLock(harness.core);
  // `message.part` writes no event row, so the projection's read comes first.
  journal.append({ type: 'message.part', threadId, version: 1, payload: {} }, () => {
    journal.setSetting('seen', journal.getThread(threadId)?.title);
  });
  expect(await released).toBe(0);
  expect(journal.getSetting('seen')).toBe('echo thread');
});

for (const target of ['project', 'thread'] as const) {
  test(`removing a ${target} waits for the journal lock before reading archive state`, async () => {
    harness = await startTestCore();
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    const { core } = harness;
    const thread = core.threads.require(threadId);
    const released = holdWriteLock(core);
    if (target === 'project') await core.projects.remove(thread.projectId!);
    else await core.threads.remove(threadId);
    expect(await released).toBe(0);
    expect(core.journal.getThread(threadId)).toBeNull();
    if (target === 'project') expect(core.journal.listRemovedProjects().some(row => row.id === thread.projectId)).toBe(true);
    else expect(core.journal.listDeletedThreads().some(row => row.id === threadId)).toBe(true);
  });
}

// The installed AppImage smoke answered turns.start with "database is locked"
// in about a millisecond: the prompt's commit read before it wrote, and SQLite
// gives a transaction that already reads no busy wait for the write lock.
test('a prompt waits for another connection that holds the journal write lock briefly', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  await client.call('threads.subscribe', { threadId });

  const threads = harness.core.threads;
  const startTurn = threads.startTurn.bind(threads);
  let released: Promise<number> | undefined;
  threads.startTurn = (...args) => {
    released = holdWriteLock(harness!.core);
    return startTurn(...args);
  };
  const finished = client.next('turn.finished', turn => turn.threadId === threadId, 15_000);
  const turn = await client.call('turns.start', { threadId, prompt: 'hello' });
  expect(turn.threadId).toBe(threadId);
  expect((await finished).status).toBe('done');
  expect(await released).toBe(0);
  const messages = (await client.call('threads.get', { threadId })).messages;
  expect(messages.some(message => message.role === 'user' && message.parts.some(part => part.type === 'text' && part.text === 'hello'))).toBe(true);
});

// A session that starts over reads the conversation, and counts its
// compactions as it does: that write comes after the turn's own commit.
test('a turn that starts a new session waits for the journal lock before reading the history', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  await client.call('threads.subscribe', { threadId });
  const { journal } = harness.core;
  const first = client.next('turn.finished', turn => turn.threadId === threadId, 15_000);
  await client.call('turns.start', { threadId, prompt: 'the first prompt' });
  expect((await first).status).toBe('done');
  const counted = () => (journal.db.query('SELECT COUNT(*) AS n FROM message_compactions WHERE thread_id = ?').get(threadId) as { n: number }).n;
  journal.db.query('DELETE FROM message_compactions WHERE thread_id = ?').run(threadId);

  const getSetting = journal.getSetting.bind(journal);
  let released: Promise<number> | undefined;
  journal.getSetting = ((key: string) => {
    if (key === `history-start:${threadId}`) released ??= holdWriteLock(harness!.core);
    return getSetting(key);
  }) as typeof journal.getSetting;
  let carried = '';
  const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
    void Promise.resolve(ctx.continuation!()).then(input => { carried = input.prompt; }, error => { carried = String(error); });
    return echoDriver.startTurn(ctx);
  } });
  try {
    const second = client.next('turn.finished', turn => turn.threadId === threadId, 15_000);
    await client.call('turns.start', { threadId, prompt: 'the second prompt' });
    expect(await second).toMatchObject({ status: 'done', error: null });
  } finally { restore(); }
  expect(await released).toBe(0);
  expect(carried).toContain('the first prompt');
  expect(counted()).toBeGreaterThan(0);
});

/** Puts `threadId` in the trash, long expired, with more history than its purge erases at once. */
function trashLongThread(core: TestCore['core'], threadId: string): { left: () => number; trashed: () => boolean } {
  const { journal } = core;
  const turnId = 'trn_old';
  journal.db.transaction(() => {
    journal.putTurn({ id: turnId, threadId, status: 'done', queuedAt: 1, startedAt: 1, finishedAt: 2, usage: null, error: null });
    for (let n = 0; n < 150; n++) {
      journal.putMessage({ id: `msg_old_${n}`, threadId, turnId, role: 'user', state: 'complete', createdAt: 1, parts: [{ type: 'text', text: 'old' }] });
    }
  })();
  journal.stageThreadDeletion(threadId, [journal.getThread(threadId)!]);
  journal.db.query('UPDATE thread_deletions SET deleted_at = 1 WHERE root_id = ?').run(threadId);
  const trashed = () => journal.listDeletedThreads().some(row => row.id === threadId);
  return { trashed, left: () => (journal.db.query('SELECT COUNT(*) AS n FROM messages WHERE thread_id = ?').get(threadId) as { n: number }).n };
}

test('the purge of the trash and each slice it leaves wait for the journal lock', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const { core } = harness;
  const { left, trashed } = trashLongThread(core, threadId);
  let released = holdWriteLock(core);
  purgeExpiredThreads(core);
  expect(await released).toBe(0);
  expect(trashed()).toBe(false);
  const before = left();
  expect(before).toBeGreaterThan(0);
  released = holdWriteLock(core);
  expect(await eraseHistoryOnce(core.journal)).toBe(true);
  expect(await released).toBe(0);
  expect(left()).toBeLessThan(before);
});

test('a lock kept past the wait stops neither the core nor the purge of the trash', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const { core } = harness, { journal } = core;
  const { left, trashed } = trashLongThread(core, threadId);
  const { timeout } = journal.db.query('PRAGMA busy_timeout').get() as { timeout: number };
  const wait = (ms: number) => journal.db.exec(`PRAGMA busy_timeout = ${ms}`);
  const errors: string[] = [];
  const log = core.log.bind(core);
  core.log = (level, message, ...rest) => { if (level === 'error') errors.push(message); log(level, message, ...rest); };
  const other = new Database(journal.db.filename);
  let stop = () => {};
  try {
    wait(0);
    other.exec('BEGIN IMMEDIATE');
    stop = scheduleThreadDeletionRetention(core, 20);
    await waitFor(() => errors.filter(line => line === 'thread deletion retention: database is locked').length > 1);
    expect(trashed()).toBe(true);
    other.exec('ROLLBACK');
    await waitFor(() => !trashed());
    stop();

    // The erase starts 30 s after the core and tries again 30 s after a failure.
    const before = left(), reported: string[] = [];
    expect(before).toBeGreaterThan(0);
    other.exec('BEGIN IMMEDIATE');
    jest.useFakeTimers();
    const pass = async (ms: number) => { jest.advanceTimersByTime(ms); for (let n = 0; n < 50; n++) await Promise.resolve(); };
    stop = scheduleHistoryErase(journal, new ReadAhead(null, () => {}), message => reported.push(message));
    await pass(30_000);
    expect(reported).toEqual(['deleted history erase: database is locked']);
    expect(left()).toBe(before);
    other.exec('ROLLBACK');
    await pass(30_000);
    for (let n = 0; n < 20; n++) await pass(50);
    expect(reported).toHaveLength(1);
    expect(left()).toBe(0);
    expect(journal.db.query("SELECT COUNT(*) AS n FROM settings WHERE key LIKE 'thread-erase:%'").get()).toEqual({ n: 0 });
  } finally {
    stop();
    jest.useRealTimers();
    other.close();
    wait(timeout);
  }
});
