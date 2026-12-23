import { afterEach, beforeEach, expect, test } from 'bun:test';
import { Database } from 'bun:sqlite';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Message, Turn } from '@boite/contracts';
import { replyBefore } from '../src/agents/memory.ts';
import { saidBetween } from '../src/agents/said.ts';
import { transcript, transcriptAhead } from '../src/coordination-lookup.ts';
import { Journal } from '../src/journal.ts';
import type { ReadAhead } from '../src/journal/read-ahead.ts';
import { compactedMessages } from '../src/journal/thread-stats.ts';
import { nativeAgents } from '../src/native-agents.ts';
import { breakLongRows, plainJournalFile } from './fixtures/broken-rows.ts';
import { threadRow } from './fixtures/thread-row.ts';

const HOUR = 3_600_000;
let dir: string, file: string, journal: Journal;
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), 'boite-long-rows-'));
  file = join(dir, 'journal.db');
  plainJournalFile(file);
  journal = new Journal(file);
});
afterEach(() => { journal.close(); rmSync(dir, { recursive: true, force: true }); });

const turn = (id: string, at: number, over: Partial<Turn> = {}): void => journal.putTurn({
  id, threadId: 'thr_a', status: 'done', queuedAt: at, startedAt: at, finishedAt: at + 1_000, usage: null, error: null, ...over,
});
const say = (id: string, turnId: string, at: number, text: string, over: Partial<Message> = {}): void => journal.putMessage({
  id, threadId: 'thr_a', turnId, role: 'assistant', state: 'complete', createdAt: at, parts: [{ type: 'text', text }], ...over,
});
/** Ten hours of one thread, a turn an hour: a question, then an answer of 100 KB. The answers `old` picks can no longer be read whole. */
function longThread(old: (hour: number) => boolean): void {
  journal.putThread(threadRow('thr_a'));
  for (let hour = 0; hour < 10; hour++) {
    turn(`trn_${hour}`, hour * HOUR);
    say(`ask_${hour}`, `trn_${hour}`, hour * HOUR, `question ${hour}`, { role: 'user' });
    say(`answer_${hour}`, `trn_${hour}`, hour * HOUR + 500, (old(hour) ? 'x' : 'y').repeat(100_000));
  }
}
function breakOld(): void {
  journal.close();
  expect(breakLongRows(file, 'x')).toBeGreaterThan(0);
  journal = new Journal(file);
}
const ids = (page: { entries: { id: string }[] }) => page.entries.map(entry => entry.id);

test('a broken row is one that cannot be read past its first page', () => {
  longThread(hour => hour < 8);
  breakOld();
  expect(() => journal.db.query("SELECT state FROM messages WHERE id = 'answer_0'").get()).toThrow('malformed');
  expect(journal.db.query("SELECT role FROM messages WHERE id = 'answer_0'").get()).toEqual({ role: 'assistant' });
  expect(journal.db.query("SELECT state FROM messages WHERE id = 'answer_9'").get()).toEqual({ state: 'complete' });
});

test('the team view reads the messages still open and those with a subagent, never the rest of the thread', () => {
  longThread(() => true);
  say('delegates', 'trn_9', 9 * HOUR + 600, '', { parts: [{ type: 'tool', toolId: 'review', name: 'Agent', input: { prompt: 'Review' }, status: 'done', output: 'done' }] });
  breakOld();
  say('open', 'trn_9', 9 * HOUR + 700, '', { state: 'streaming', parts: [{ type: 'tool', toolId: 'live', name: 'Agent', input: { prompt: 'Live' }, output: null, status: 'running' }] });
  expect(nativeAgents(journal, 'thr_a').map(agent => agent.id)).toEqual(['trn_9:review', 'trn_9:live']);
});

test('a page of a transcript reads the entries it shows and no other', () => {
  longThread(hour => hour < 8);
  breakOld();
  expect(ids(transcript(journal.db, 'thr_a', 4, undefined))).toEqual(['ask_8', 'answer_8', 'ask_9', 'answer_9']);
  expect(transcript(journal.db, 'thr_a', 4, undefined).more).toBe(true);
  // Reached by the page, a broken entry is still an error, never left out.
  expect(() => transcript(journal.db, 'thr_a', 6, undefined)).toThrow('malformed');
});

test('an older page of a transcript reads no entry written after it, nor the one that says more remain', () => {
  longThread(hour => hour !== 6 && hour !== 7);
  breakOld();
  const page = transcript(journal.db, 'thr_a', 4, 8 * HOUR);
  expect(ids(page)).toEqual(['ask_6', 'answer_6', 'ask_7', 'answer_7']);
  expect(page.more).toBe(true);
});

test('a transcript the Worker read ahead shows what the journal holds when it is read', async () => {
  longThread(() => false);
  const answers: unknown[] = [];
  const pages = { rows: async (sql: string, ...params: (string | number)[]) => { const rows = await journal.pages.rows(sql, ...params); answers.push(rows); return rows; } } as unknown as ReadAhead;
  const ahead = (before?: number) => transcriptAhead(pages, 'thr_a', { limit: 3, before });
  const read = (before?: number) => transcript(journal.db, 'thr_a', 3, before);
  // What a journal opened now, which no Worker read for, shows.
  const alone = (before?: number) => { const db = new Database(file, { readonly: true }); try { return transcript(db, 'thr_a', 3, before); } finally { db.close(); } };
  await ahead();
  expect(ids(read())).toEqual(['answer_8', 'ask_9', 'answer_9']);
  // A message written after the Worker looked, one written again under a new row, one deleted.
  say('new', 'trn_9', 9 * HOUR + 800, 'new');
  say('ask_9', 'trn_9', 9 * HOUR, 'question 9, edited', { role: 'user' });
  journal.db.query("DELETE FROM messages WHERE id = 'answer_9'").run();
  expect(ids(read())).toEqual(['answer_8', 'new', 'ask_9']);
  expect(read()).toEqual(alone());
  // The last row deleted, and its number taken by an older message written again.
  await ahead();
  await ahead(6 * HOUR);
  const last = journal.db.query('SELECT max(rowid) AS row FROM messages').get();
  journal.db.query("DELETE FROM messages WHERE id = 'ask_9'").run();
  say('answer_3', 'trn_3', 3 * HOUR + 500, 'answer 3, edited');
  expect(journal.db.query('SELECT max(rowid) AS row FROM messages').get()).toEqual(last);
  expect(ids(read())).toEqual(['answer_8', 'new', 'answer_3']);
  expect(read()).toEqual(alone());
  expect(ids(read(6 * HOUR))).toEqual(['ask_5', 'answer_5', 'answer_3']);
  expect(read(6 * HOUR)).toEqual(alone(6 * HOUR));
  // The walk, then the page, each time: the Worker could read both.
  expect(answers).toHaveLength(6);
  expect(answers).not.toContain(null);
});

test('entries come in the order they were written, and `before` leaves out its own date', () => {
  turn('trn_a', 1);
  for (const id of ['a', 'b', 'c']) say(id, 'trn_a', 100, id);
  say('late', 'trn_a', 50, 'late');
  expect(ids(transcript(journal.db, 'thr_a', 10, undefined))).toEqual(['a', 'b', 'c', 'late']);
  expect(ids(transcript(journal.db, 'thr_a', 2, undefined))).toEqual(['c', 'late']);
  expect(transcript(journal.db, 'thr_a', 4, undefined).more).toBe(false);
  expect(ids(transcript(journal.db, 'thr_a', 10, 100))).toEqual(['late']);
});

test('the answer a user replied to is found without reading the turns before it', () => {
  longThread(hour => hour < 8);
  expect(replyBefore(journal.db, 'thr_a', 0)).toBeNull();
  say('picture', 'trn_8', 8 * HOUR + 900, '', { parts: [{ type: 'file', name: 'a.txt', mimeType: 'text/plain', data: 'aGk=' }] });
  breakOld();
  expect(replyBefore(journal.db, 'thr_a', 9 * HOUR)?.created_at).toBe(8 * HOUR + 500);
  // Queued while the turn before was still answering: only what was written by then counts.
  turn('trn_queued', 9 * HOUR + 400, { startedAt: 9 * HOUR + 1_000 });
  say('ask_queued', 'trn_queued', 9 * HOUR + 400, 'and this?', { role: 'user' });
  expect(replyBefore(journal.db, 'thr_a', 9 * HOUR + 400)?.created_at).toBe(8 * HOUR + 500);
});

test('the night reads the messages of its hours, quiet turns and compactions left out', () => {
  longThread(hour => hour < 6);
  turn('trn_quiet', 8 * HOUR + 1, { quiet: true });
  say('quiet', 'trn_quiet', 8 * HOUR + 2, 'quiet');
  // Never started: its question was still asked.
  turn('trn_waiting', 9 * HOUR + 1, { status: 'queued', startedAt: null, finishedAt: null });
  say('waiting', 'trn_waiting', 9 * HOUR + 1, 'waiting', { role: 'user' });
  breakOld();
  const said = saidBetween(journal.db, 'thr_a', 8 * HOUR, 10 * HOUR, 400);
  expect(said.map(row => [row.role, row.created_at / HOUR | 0])).toEqual([['assistant', 9], ['user', 9], ['user', 9], ['assistant', 8], ['user', 8]]);
  expect(saidBetween(journal.db, 'thr_a', 8 * HOUR, 10 * HOUR, 2)).toEqual(said.slice(0, 2));
  // From an hour that ended with an answer to one that did not start yet.
  expect(saidBetween(journal.db, 'thr_a', 9 * HOUR, 9 * HOUR + 1, 400).map(row => row.role)).toEqual(['user']);
});

test('a fresh session finds the last compaction by the counts kept, without reading the thread again', () => {
  longThread(() => true);
  const compaction = { type: 'compaction', trigger: 'auto', preTokens: 1_000, postTokens: 100 } as const;
  say('compacted', 'trn_4', 4 * HOUR + 700, '', { role: 'system', parts: [compaction] });
  expect(compactedMessages(journal.db, 'thr_a').map(row => row.id)).toEqual(['compacted']);
  breakOld();
  expect(compactedMessages(journal.db, 'thr_a').map(row => row.id)).toEqual(['compacted']);
  say('again', 'trn_9', 9 * HOUR + 700, '', { role: 'system', parts: [compaction] });
  expect(compactedMessages(journal.db, 'thr_a').map(row => row.id)).toEqual(['again', 'compacted']);
});
