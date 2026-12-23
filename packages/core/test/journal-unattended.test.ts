import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Database } from 'bun:sqlite';
import { afterEach, expect, spyOn, test } from 'bun:test';
import type { CoordinationPeer, ProcessRecord } from '@boite/contracts';
import { historyRows } from '../src/journal/usage-sums.ts';
import { UnattendedWork } from '../src/journal/write-lock.ts';
import { echoThread, startTestCore, startTurn, waitFor, type TestCore } from './harness.ts';

let harness: TestCore | undefined;
let other: Database | undefined;

afterEach(async () => {
  other?.close();
  other = undefined;
  await harness?.stop();
  harness = undefined;
});

/** Another connection holds the journal's write lock for longer than a write waits, until the returned call. */
function lockJournal(h: TestCore): () => void {
  h.core.journal.db.exec('PRAGMA busy_timeout = 20');
  const db = other = new Database(h.core.journal.db.filename);
  db.exec('BEGIN IMMEDIATE');
  return () => db.exec('ROLLBACK');
}

// The nightly of 2026-12-22 stopped on this write: a microtask nothing catches.
test('a held contact list told while the journal is locked is written once the lock is gone', async () => {
  harness = await startTestCore();
  const { core } = harness;
  const peer = (coreId: string) => ({ coreId, name: coreId }) as CoordinationPeer;
  core.group.peers = () => [peer('one')];
  core.contacts.held.start();
  const marked: string[][] = [];
  core.contacts.members.mark = ids => { marked.push([...ids]); };
  const release = lockJournal(harness);
  core.group.peers = () => [peer('one'), peer('two')];
  core.bus.emit('contacts.updated', {});
  await Bun.sleep(60);
  expect(marked).toEqual([]);
  release();
  await waitFor(() => JSON.stringify(core.journal.getSetting('contacts:held-told'))?.includes('two') === true);
  expect(marked).toEqual([['one', 'two']]);
});

test('a contact link that opens while the journal is locked is recorded once the lock is gone', async () => {
  harness = await startTestCore();
  const { contacts, journal } = harness.core;
  contacts.find = coreId => ({ coreId, name: coreId, role: 'host', grants: [] }) as unknown as ReturnType<typeof contacts.find>;
  contacts.has = () => true;
  const seen: string[] = [];
  contacts.seen = coreId => { journal.setSetting('seen', coreId); seen.push(coreId); };
  const release = lockJournal(harness);
  const data = { coreId: 'guest', routeId: 'link:one' } as Parameters<typeof contacts.links.attach>[0];
  const socket = { send: () => 1, close: () => undefined } as unknown as Parameters<typeof contacts.links.attach>[1];
  // The server calls it from the socket's own callback.
  contacts.links.attach(data, socket);
  expect(seen).toEqual([]);
  release();
  await waitFor(() => journal.getSetting('seen') === 'guest');
  expect(seen).toEqual(['guest']);
});

test('streamed text outlasts a lock longer than its three attempts', async () => {
  harness = await startTestCore();
  const { journal } = harness.core;
  journal.putMessage({ id: 'msg_done', threadId: 'thr_test', turnId: 'trn_test', role: 'assistant', parts: [{ type: 'text', text: 'before' }], state: 'complete', createdAt: 1 });
  const release = lockJournal(harness);
  journal.appendDelta('thr_test', 'msg_done', 0, ' and after');
  for (let attempt = 0; attempt < 4; attempt += 1) expect(() => journal.flushDeltas()).toThrow('database is locked');
  release();
  await waitFor(() => JSON.stringify(journal.getMessage('msg_done')?.parts).includes('before and after'));
});

test('text that waits for a lock stays before the text written as soon as it is gone, and is written once', async () => {
  harness = await startTestCore();
  const { journal } = harness.core;
  const text = () => JSON.stringify(journal.getMessage('msg_open')?.parts);
  journal.putMessage({ id: 'msg_open', threadId: 'thr_test', turnId: 'trn_test', role: 'assistant', parts: [{ type: 'text', text: 'before' }], state: 'complete', createdAt: 1 });
  const release = lockJournal(harness);
  const waits = spyOn(journal.unattended, 'once');
  journal.appendDelta('thr_test', 'msg_open', 0, ' one');
  await waitFor(() => waits.mock.calls.length > 0);
  release();
  // Its own caller writes this one, before the text that waits is tried again.
  journal.appendDelta('thr_test', 'msg_open', 0, ' two');
  journal.flushDeltas();
  expect(text()).toContain('before one two');
  await Bun.sleep(450);
  expect(text()).toContain('"before one two"');
});

test('what only reads never asks for the write lock another connection keeps', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  await (await startTurn(client, threadId, 'hello')).finished;
  await waitFor(() => !harness!.core.threads.isBusy(threadId));
  lockJournal(harness);
  // A read that asked for the write lock would fail at once.
  harness.core.journal.db.exec('PRAGMA busy_timeout = 0');
  const edges = [Date.now() - 86_400_000, Date.now() + 60_000];
  await client.call('usage.history', { edges });
  // The same rows read on the journal's own connection, whose transactions lock first by default.
  expect(historyRows(harness.core.journal.db, edges).threads.length).toBeGreaterThan(0);
  await client.call('usage.thread', { threadId, edges });
  await client.call('usage.get', {});
  expect((await client.call('threads.get', { threadId })).messages.length).toBeGreaterThan(0);
  expect((await client.call('messages.list', { threadId, from: 0 })).messages.length).toBeGreaterThan(0);
  expect((await client.call('threads.search', { query: 'hello' })).matches.length).toBeGreaterThan(0);
  expect((await client.call('threads.list', {})).map(thread => thread.id)).toContain(threadId);
});

test('a subagent worktree that settles while the journal is locked rejects nothing and stays to settle', async () => {
  harness = await startTestCore();
  const { worktrees } = harness.core.delegation;
  const record = { branch: 'boite/child', path: '/nowhere', base: null, state: 'active' } as ReturnType<typeof worktrees.get>;
  worktrees.get = () => record;
  const release = lockJournal(harness);
  // Its callers do not wait for it: a rejection would be nobody's.
  await worktrees.settle('thr_child');
  expect(harness.core.journal.db.query("SELECT count(*) AS n FROM settings WHERE value LIKE '%boite/child%'").get()).toEqual({ n: 0 });
  release();
  await worktrees.settle('thr_child');
  expect(harness.core.journal.db.query("SELECT count(*) AS n FROM settings WHERE value LIKE '%boite/child%'").get()).toEqual({ n: 1 });
});

test('a process that starts and exits while the journal is locked keeps its whole trace row', async () => {
  harness = await startTestCore();
  const { journal, procs } = harness.core;
  const release = lockJournal(harness);
  const child = procs.spawnChild('trace-lock', process.execPath, ['-e', '0'], { agentRoot: false });
  await new Promise(resolve => child.once('exit', resolve));
  await Bun.sleep(60);
  expect(journal.listProcesses('trace-lock', 10)).toEqual([]);
  release();
  await waitFor(() => journal.listProcesses('trace-lock', 10).some((row: ProcessRecord) => row.exitedAt !== null));
  expect(journal.listProcesses('trace-lock', 10).map((row: ProcessRecord) => [row.pid, row.exitCode])).toEqual([[child.pid!, 0]]);
});

test('a letter whose delivery meets a held lock wakes its thread once the lock is gone, without a warning per try', async () => {
  const h = harness = await startTestCore();
  const client = await h.connect();
  const from = (await echoThread(h, client, 'Sender')).threadId;
  const to = (await echoThread(h, client, 'Recipient')).threadId;
  const brief = { mode: 'brief', resources: '', remote: false, paused: false } as const;
  h.core.coordination.configure(from, brief);
  h.core.coordination.configure(to, { ...brief, paused: true });
  const letter = await h.core.coordination.send({ threadId: from, to: h.core.coordination.get(to).self, text: 'Coordinate now', requestId: 'one' });
  const log = spyOn(h.core, 'log');
  // The lock is met by the delivery itself: taken as the letter's thread may take mail again.
  h.core.coordination.configure(to, brief);
  const unlock = lockJournal(h);
  await Bun.sleep(2_500);
  expect(h.core.coordination.get(to).messages[0]?.status).toBe('received');
  unlock();
  await waitFor(() => h.core.threads.get(to).turns.length === 1, 1_500);
  await waitFor(() => h.core.coordination.get(to).messages.find(message => message.id === letter.id)?.status === 'delivered', 15_000);
  expect(h.core.coordination.config(to).paused).toBe(false);
  expect(h.core.threads.get(to).turns).toHaveLength(1);
  expect(log.mock.calls.filter(([level, message]) => level === 'warn' && message.includes('database is locked'))).toEqual([]);
}, 20_000);

test('work put off by a lock runs once, in order, off the event loop, and a long lock is reported once', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'boite-lock-'));
  const file = join(dir, 'journal.db');
  const db = new Database(file, { create: true });
  other = new Database(file);
  try {
    db.exec('PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 5000; CREATE TABLE t (n INTEGER)');
    const reports: string[] = [];
    const work = new UnattendedWork({ db, isClosed: () => false }, message => reports.push(message), 300);
    const write = (n: number) => () => { db.query('INSERT INTO t VALUES (?)').run(n); };
    other.exec('BEGIN IMMEDIATE');
    const started = performance.now();
    work.run('first', write(1));
    work.run('second', write(2));
    expect(performance.now() - started).toBeLessThan(1_000);
    await waitFor(() => reports.length > 0);
    await Bun.sleep(450);
    expect(reports).toHaveLength(1);
    expect(reports[0]).toContain('first and 1 more wait');
    other.exec('ROLLBACK');
    await waitFor(() => db.query('SELECT n FROM t').all().length === 2);
    other.exec('BEGIN IMMEDIATE');
    // Work that reads its state as it runs waits once, however often it is asked.
    for (let ask = 0; ask < 3; ask += 1) work.once('third', write(3));
    other.exec('ROLLBACK');
    await waitFor(() => db.query('SELECT n FROM t').all().length > 2);
    expect(db.query('SELECT n FROM t').all()).toEqual([{ n: 1 }, { n: 2 }, { n: 3 }]);
    expect(db.query('PRAGMA busy_timeout').get()).toEqual({ timeout: 5000 });
    // What comes once the lock is gone goes after what still waits.
    other.exec('BEGIN IMMEDIATE');
    work.run('fourth', write(4));
    other.exec('ROLLBACK');
    work.run('fifth', write(5));
    await waitFor(() => db.query('SELECT n FROM t').all().length > 4);
    expect(db.query('SELECT n FROM t WHERE n > 3 ORDER BY rowid').all()).toEqual([{ n: 4 }, { n: 5 }]);
    // Only a lock is waited for: anything else still reaches the caller, or stops the core.
    expect(() => work.run('broken', () => { throw new Error('not a lock'); })).toThrow('not a lock');
  } finally {
    // Windows removes no folder that holds a file still open.
    other.close();
    db.close();
    rmSync(dir, { recursive: true, force: true });
  }
});
