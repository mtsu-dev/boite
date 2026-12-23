import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, expect, test } from 'bun:test';
import { echoThread, startTestCore, type TestCore } from './harness.ts';

let harness: TestCore | undefined;
let holder: Bun.Subprocess | undefined;

afterEach(async () => {
  // A test that failed before the signal leaves the holder waiting on it.
  holder?.kill();
  await holder?.exited;
  holder = undefined;
  await harness?.stop();
  harness = undefined;
});

/**
 * Another process takes the journal's write lock and keeps it until `signal`
 * exists, then `ms` longer. The journal write runs on the core's thread
 * without yielding, so the release lands while SQLite waits on that thread.
 */
async function holdWriteLockUntil(file: string, signal: string, ms: number): Promise<{ held: () => boolean; released: Promise<number> }> {
  const child = Bun.spawn([process.execPath, '-e', `
    const { existsSync } = require('node:fs');
    const { Database } = require('bun:sqlite');
    const [file, signal, ms] = process.argv.slice(1);
    const db = new Database(file);
    db.exec('PRAGMA busy_timeout = 5000');
    db.exec('BEGIN IMMEDIATE');
    console.log('locked');
    const deadline = Date.now() + 30000;
    while (!existsSync(signal) && Date.now() < deadline) Bun.sleepSync(2);
    const signalled = existsSync(signal);
    Bun.sleepSync(Number(ms));
    db.exec('ROLLBACK');
    db.close();
    process.exit(signalled ? 0 : 3);
  `, file, signal, String(ms)], { stdout: 'pipe', stderr: 'inherit' });
  holder = child;
  const reader = child.stdout.getReader();
  const first = await reader.read();
  reader.releaseLock();
  if (!new TextDecoder().decode(first.value).includes('locked')) throw new Error('the lock holder did not take the lock');
  return { held: () => child.exitCode === null, released: child.exited };
}

test('a standalone thread write waits for the journal lock before reading usage', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const thread = harness.core.threads.require(threadId);
  const journal = harness.core.journal;
  const signal = join(harness.dataDir, 'put-thread-entered');
  const lock = await holdWriteLockUntil(journal.db.filename, signal, 300);
  expect(lock.held()).toBe(true);
  writeFileSync(signal, '');
  journal.putThread({ ...thread, id: 'thr_new' });
  expect(await lock.released).toBe(0);
  expect(journal.getThread('thr_new')?.title).toBe(thread.title);
});

test('a standalone turn write waits for the journal lock before reading usage', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const journal = harness.core.journal;
  const signal = join(harness.dataDir, 'put-turn-entered');
  const usage = { inputTokens: 7, outputTokens: 2, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null };
  const lock = await holdWriteLockUntil(journal.db.filename, signal, 300);
  expect(lock.held()).toBe(true);
  writeFileSync(signal, '');
  journal.putTurn({ id: 'turn_new', threadId, status: 'done', queuedAt: 1, startedAt: 2, finishedAt: 3, usage, error: null });
  expect(await lock.released).toBe(0);
  expect(journal.getTurn('turn_new')?.usage).toEqual(usage);
  expect(journal.db.query('SELECT turns, input_tokens, output_tokens FROM usage_slots').all()).toEqual([{ turns: 1, input_tokens: 7, output_tokens: 2 }]);
});

test('an append whose projection reads first waits for the journal lock', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const journal = harness.core.journal;
  const signal = join(harness.dataDir, 'append-entered');
  const lock = await holdWriteLockUntil(journal.db.filename, signal, 300);
  expect(lock.held()).toBe(true);
  writeFileSync(signal, '');
  // `message.part` writes no event row, so the projection's read comes first.
  journal.append({ type: 'message.part', threadId, version: 1, payload: {} }, () => {
    journal.setSetting('seen', journal.getThread(threadId)?.title);
  });
  expect(await lock.released).toBe(0);
  expect(journal.getSetting('seen')).toBe('echo thread');
});

for (const target of ['project', 'thread'] as const) {
  test(`removing a ${target} waits for the journal lock before reading archive state`, async () => {
    harness = await startTestCore();
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    const { core, dataDir } = harness;
    const thread = core.threads.require(threadId);
    const signal = join(dataDir, 'remove-entered');
    const lock = await holdWriteLockUntil(core.journal.db.filename, signal, 300);
    expect(lock.held()).toBe(true);
    writeFileSync(signal, '');
    if (target === 'project') await core.projects.remove(thread.projectId!);
    else await core.threads.remove(threadId);
    expect(await lock.released).toBe(0);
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

  const signal = join(harness.dataDir, 'start-turn-entered');
  const threads = harness.core.threads;
  const startTurn = threads.startTurn.bind(threads);
  threads.startTurn = (...args) => {
    writeFileSync(signal, '');
    return startTurn(...args);
  };
  const lock = await holdWriteLockUntil(join(harness.dataDir, 'journal.db'), signal, 300);
  const finished = client.next('turn.finished', turn => turn.threadId === threadId, 15_000);
  expect(lock.held()).toBe(true);
  const turn = await client.call('turns.start', { threadId, prompt: 'hello' });
  expect(turn.threadId).toBe(threadId);
  expect((await finished).status).toBe('done');
  expect(await lock.released).toBe(0);
  const messages = (await client.call('threads.get', { threadId })).messages;
  expect(messages.some(message => message.role === 'user' && message.parts.some(part => part.type === 'text' && part.text === 'hello'))).toBe(true);
});
