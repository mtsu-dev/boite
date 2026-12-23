import { afterEach, beforeEach, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { MessagePart, ThreadSummary } from '@boite/contracts';
import { Journal } from '../src/journal.ts';
import { ReadAhead } from '../src/journal/read-ahead.ts';
import { eraseHistoryOnce } from '../src/journal/thread-erase.ts';
import { purgeExpiredThreads, scheduleThreadDeletionRetention } from '../src/threads/deletion-retention.ts';
import { threadRow } from './fixtures/thread-row.ts';
import { startTestCore, type TestCore } from './harness.ts';

const HISTORY = ['messages', 'part_blobs', 'events', 'processes', 'command_lines', 'native_agent_messages', 'message_search_keys'];
const rows = (journal: Journal, table: string, threadId: string): number =>
  (journal.db.query(`SELECT COUNT(*) AS n FROM ${table} WHERE thread_id = ?`).get(threadId) as { n: number }).n;
const history = (journal: Journal, threadId: string): number => HISTORY.reduce((sum, table) => sum + rows(journal, table, threadId), 0);
const messageBytes = (journal: Journal): number => (journal.db.query('SELECT total(length(CAST(parts AS BLOB))) AS n FROM messages').get() as { n: number }).n;

/** A conversation of `count` turns, each with an answer of `size` characters, a tool output kept apart, an event and a process. */
function converse(journal: Journal, thread: ThreadSummary, count: number, size = 10): void {
  journal.putThread(thread);
  journal.setSetting(`activity:${thread.id}`, { tasks: [] });
  const event = journal.db.query("INSERT INTO events (thread_id, ts, type, version, payload) VALUES (?, 1, 'turn.finished', 1, '{}')");
  const process = journal.db.query("INSERT INTO processes (thread_id, pid, parent_pid, exe, started_at, exited_at, exit_code) VALUES (?, ?, NULL, 'git', 1, 2, 0)");
  journal.db.transaction(() => {
    for (let n = 0; n < count; n++) {
      const id = `${thread.id}_${n}`;
      journal.putTurn({ id: `trn_${id}`, threadId: thread.id, status: 'done', queuedAt: 1, startedAt: 1, finishedAt: 2, usage: { inputTokens: 10, outputTokens: 5, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null }, error: null });
      journal.putMessage({ id: `msg_${id}`, threadId: thread.id, turnId: `trn_${id}`, role: 'assistant', state: 'complete', createdAt: 1,
        parts: [{ type: 'text', text: 'x'.repeat(size) }, { type: 'tool', toolId: 'review', name: 'Agent', input: { prompt: 'Review' }, output: 'y'.repeat(5_000), status: 'done' }] });
      event.run(thread.id);
      process.run(thread.id, n + 1);
    }
  })();
}
function trash(journal: Journal, root: ThreadSummary, family: ThreadSummary[]): void {
  journal.stageThreadDeletion(root.id, family);
  journal.db.query('UPDATE thread_deletions SET deleted_at = 1 WHERE root_id = ?').run(root.id);
}
const usageKept = (journal: Journal) => journal.db.query("SELECT COUNT(*) AS turns, total(json_extract(usage, '$.inputTokens')) AS input FROM removed_turn_usage").get();

let dir: string, file: string;
beforeEach(() => { dir = mkdtempSync(join(tmpdir(), 'boite-deleted-history-')); file = join(dir, 'journal.db'); });
afterEach(() => rmSync(dir, { recursive: true, force: true }));

test('a purged family is gone at once, and its history follows in slices that a restart takes up again', async () => {
  let journal = new Journal(file);
  try {
    const root = threadRow('root'), child = threadRow('child', { parentThreadId: 'root' }), kept = threadRow('kept');
    converse(journal, root, 150);
    converse(journal, child, 80);
    converse(journal, kept, 70);
    const whole = history(journal, 'kept');
    trash(journal, root, [root, child]);
    expect(journal.purgeDeletedThreads(1, undefined, { historyLater: true })).toBe(2);
    // What anyone can see of the two went in one transaction, their usage counted then.
    for (const id of ['root', 'child']) {
      expect(journal.getThread(id)).toBeNull();
      expect(rows(journal, 'turns', id)).toBe(0);
      expect(journal.getSetting(`activity:${id}`)).toBeUndefined();
    }
    expect(journal.listDeletedThreads()).toEqual([]);
    expect(usageKept(journal)).toEqual({ turns: 230, input: 2_300 });

    const left = () => history(journal, 'root') + history(journal, 'child');
    let slices = 0, most = 0;
    for (let before = left(); ; slices++) {
      if (slices === 5) {
        expect(before).toBeGreaterThan(0);
        journal.close();
        journal = new Journal(file);
      }
      if (!await eraseHistoryOnce(journal, slices % 2 === 0 ? journal.ahead : undefined)) break;
      const after = left();
      // A message takes its search key and its agent call along: at most three rows of these tables per row deleted.
      most = Math.max(most, before - after);
      before = after;
    }
    expect(left()).toBe(0);
    expect(slices).toBeGreaterThan(10);
    expect(most).toBeLessThanOrEqual(64 * 3);
    expect(usageKept(journal)).toEqual({ turns: 230, input: 2_300 });
    expect(history(journal, 'kept')).toBe(whole);
    expect(rows(journal, 'turns', 'kept')).toBe(70);
    expect(journal.db.query("SELECT COUNT(*) AS n FROM settings WHERE key LIKE 'thread-erase:%'").get()).toEqual({ n: 0 });
  } finally { journal.close(); }
});

/** Purges a family of 6 long answers, one of 2 MB, and returns the 100 KB of messages each slice freed. */
async function freedBySlice(journal: Journal, ahead?: ReadAhead): Promise<number[]> {
  const root = threadRow('root');
  converse(journal, root, 6, 200_000);
  journal.db.query("UPDATE messages SET parts = json_array(json_object('type', 'text', 'text', ?)) WHERE id = 'msg_root_4'").run('z'.repeat(2_000_000));
  trash(journal, root, [root]);
  expect(journal.purgeDeletedThreads(1, undefined, { historyLater: true })).toBe(1);
  const freed: number[] = [];
  for (let before = messageBytes(journal); await eraseHistoryOnce(journal, ahead);) {
    const after = messageBytes(journal);
    if (after !== before) freed.push(Math.round((before - after) / 100_000));
    before = after;
  }
  return freed;
}

test('a slice stops at the bytes it may free, and a message larger than that goes alone', async () => {
  const journal = new Journal(file);
  try { expect(await freedBySlice(journal)).toEqual([4, 4, 20, 2]); } finally { journal.close(); }
});

test('a short family goes whole in the transaction that removes it', async () => {
  const journal = new Journal(file);
  try {
    const root = threadRow('root');
    converse(journal, root, 3);
    trash(journal, root, [root]);
    expect(journal.purgeDeletedThreads(1, undefined, { historyLater: true })).toBe(1);
    expect(history(journal, 'root')).toBe(0);
    expect(await eraseHistoryOnce(journal)).toBe(false);
  } finally { journal.close(); }
});

/** Runs `then` once the Worker was asked for the pages of a slice, before the slice is deleted. */
class Meanwhile extends ReadAhead {
  constructor(private readonly then: (sql: string) => void) { super(null, () => {}); }
  override rows<T>(sql: string): Promise<T[] | null> {
    this.then(sql);
    return Promise.resolve(null);
  }
}

test('an SQLite without octet_length, as older than 3.43, purges in the same slices', async () => {
  const journal = new Journal(file);
  try {
    const query = journal.db.query.bind(journal.db), asked: string[] = [];
    journal.db.query = ((sql: string) => {
      if (sql.includes('octet_length')) throw new Error('no such function: octet_length');
      return query(sql);
    }) as typeof journal.db.query;
    const ahead = new Meanwhile(sql => asked.push(sql));
    expect(await freedBySlice(journal, ahead)).toEqual([4, 4, 20, 2]);
    expect(history(journal, 'root')).toBe(0);
    // The Worker's connection has the same SQLite.
    expect(asked.length).toBeGreaterThan(0);
    expect(asked.filter(sql => sql.includes('octet_length'))).toEqual([]);
  } finally { journal.close(); }
});

test('a row that another conversation took while a slice was read stays', async () => {
  const journal = new Journal(file);
  try {
    const root = threadRow('root'), kept = threadRow('kept');
    const parts: MessagePart[] = [{ type: 'text', text: 'kept' }, { type: 'tool', toolId: 'review', name: 'Agent', input: { prompt: 'Review' }, output: 'done', status: 'done' }];
    converse(journal, root, 70);
    journal.db.query("DELETE FROM part_blobs WHERE thread_id = 'root'").run();
    trash(journal, root, [root]);
    journal.purgeDeletedThreads(1, undefined, { historyLater: true });
    let taken = false;
    const ahead = new Meanwhile(sql => {
      if (taken || !sql.includes('FROM messages r')) return;
      taken = true;
      const { row } = journal.db.query("SELECT rowid AS row FROM messages WHERE id = 'msg_root_0'").get() as { row: number };
      journal.db.query("DELETE FROM messages WHERE id = 'msg_root_0'").run();
      journal.putThread(kept);
      journal.putMessage({ id: 'msg_kept', threadId: 'kept', turnId: 'trn_kept', role: 'assistant', state: 'complete', createdAt: 1, parts });
      journal.db.query("UPDATE messages SET rowid = ? WHERE id = 'msg_kept'").run(row);
    });
    while (await eraseHistoryOnce(journal, ahead)) { /* one slice */ }
    expect(taken).toBe(true);
    expect(history(journal, 'root')).toBe(0);
    expect(journal.getMessage('msg_kept')?.parts).toEqual(parts);
    // Its agent call keeps what names it too.
    expect(rows(journal, 'native_agent_messages', 'kept')).toBe(1);
  } finally { journal.close(); }
});

async function until(done: () => boolean): Promise<void> {
  const deadline = Date.now() + 20_000;
  while (!done()) {
    if (Date.now() > deadline) throw new Error('the pass never came to its end');
    await new Promise(resolve => setTimeout(resolve, 5));
  }
}

test('expired families go one per turn of the event loop, and one restored or kept by a new setting meanwhile stays', async () => {
  const harness: TestCore = await startTestCore({ settings: { threadDeletionRetentionDays: 1 } });
  let stop = (): void => {};
  try {
    const { core } = harness, { journal } = core;
    const names = ['a', 'b', 'c', 'd', 'e'];
    for (const name of names) {
      const root = threadRow(name);
      converse(journal, root, 2);
      trash(journal, root, [root]);
    }
    let turns = 0, counting = true;
    const count = (): void => { turns += 1; if (counting) setTimeout(count, 0); };
    count();
    const purged: { threadId: string; turn: number }[] = [];
    core.bus.onAny((name, payload) => { if (name === 'thread.removed') purged.push({ threadId: (payload as { threadId: string }).threadId, turn: turns }); });
    const order = journal.expiredFamilies(Date.now());
    expect(order.toSorted()).toEqual(names);
    let asked = 0;
    const own = journal.ahead.rows.bind(journal.ahead);
    journal.ahead.rows = async <T,>(sql: string, ...params: never[]): Promise<T[] | null> => {
      const answer = await own<T>(sql, ...params);
      if (!sql.includes('FROM thread_deletions d')) return answer;
      asked += 1;
      if (asked === 2) expect(journal.restoreDeletedThreads(order[2]!)).toEqual([order[2]!]);
      if (asked === 4) core.settings.set({ threadDeletionRetentionDays: 0 });
      return answer;
    };
    stop = scheduleThreadDeletionRetention(core, 60_000);
    // The first one goes before the core answers anyone.
    expect(purged.map(entry => entry.threadId)).toEqual([order[0]!]);
    await until(() => asked === 4);
    await Bun.sleep(20);
    counting = false;
    expect(purged.map(entry => entry.threadId)).toEqual([order[0]!, order[1]!, order[3]!]);
    expect(new Set(purged.map(entry => entry.turn)).size).toBe(3);
    expect(journal.getThread(order[2]!)).not.toBeNull();
    expect(journal.listMessages(order[2]!)).toHaveLength(2);
    expect(journal.listDeletedThreads().map(thread => thread.id)).toEqual([order[4]!]);
    // Named alone, a family that did not expire is not purged either.
    core.settings.set({ threadDeletionRetentionDays: 1 });
    journal.db.query('UPDATE thread_deletions SET deleted_at = ?').run(Date.now());
    purgeExpiredThreads(core, order[4]);
    expect(journal.listDeletedThreads()).toHaveLength(1);
  } finally {
    stop();
    await harness.stop();
  }
});
