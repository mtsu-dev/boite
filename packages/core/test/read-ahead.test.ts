import { afterEach, beforeEach, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Message } from '@boite/contracts';
import { Journal } from '../src/journal.ts';
import { moveInlineValues } from '../src/journal/part-blobs.ts';
import { ReadAhead, startWorker, type AheadReply, type AheadRequest, type AheadWorker } from '../src/journal/read-ahead.ts';

let dir: string, file: string, journal: Journal;
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), 'boite-read-ahead-'));
  file = join(dir, 'journal.db');
  journal = new Journal(file);
});
afterEach(() => { journal.close(); rmSync(dir, { recursive: true, force: true }); });

const picture = 'p'.repeat(200_000);
const message = (id: string, parts: Message['parts']): Message => ({ id, threadId: 'thr_a', turnId: 'trn_a', role: 'assistant', state: 'complete', createdAt: 1, parts });
/** A row as an older core wrote it: the picture of a tool's document inside its parts. */
function oldPicture(id: string): void {
  journal.putMessage(message(id, [{ type: 'text', text: 'old' }]));
  journal.db.query('UPDATE messages SET parts = ? WHERE id = ?').run(JSON.stringify([
    { type: 'tool', toolId: id, name: 'Read', input: {}, output: 'image', status: 'done', documents: [{ kind: 'image', mimeType: 'image/png', data: picture }] },
  ]), id);
}
const bytes = (id: string): number => (journal.db.query('SELECT octet_length(parts) AS n FROM messages WHERE id = ?').get(id) as { n: number }).n;

test('the Worker reads what was committed, one refused read leaves the next ones, and a closed one leaves them to the caller', async () => {
  journal.putMessage(message('msg_a', [{ type: 'text', text: 'hello' }]));
  const errors: string[] = [];
  const ahead = new ReadAhead(file, error => errors.push(error));
  try {
    expect(ahead.available).toBe(true);
    expect(await ahead.rows<{ id: string }>('SELECT id FROM messages WHERE thread_id = ?', 'thr_a')).toEqual([{ id: 'msg_a' }]);
    expect(await ahead.rows('SELECT nothing FROM nowhere')).toBeNull();
    // It reads only: a write is refused by its own connection.
    expect(await ahead.rows('DELETE FROM messages')).toBeNull();
    expect(await ahead.rows<{ n: number }>('SELECT COUNT(*) AS n FROM messages')).toEqual([{ n: 1 }]);
    expect(errors).toEqual([]);
  } finally { ahead.close(); }
  expect(ahead.available).toBe(false);
  expect(await ahead.rows('SELECT 1')).toBeNull();
  // A journal in memory has nothing another connection could read.
  const none = new ReadAhead(null, error => errors.push(error));
  expect(none.available).toBe(false);
  expect(await none.rows('SELECT 1')).toBeNull();
  expect(errors).toEqual([]);
});

/** A Worker that answers when told to. */
class HandWorker implements AheadWorker {
  onmessage: AheadWorker['onmessage'] = null;
  onerror: AheadWorker['onerror'] = null;
  requests: AheadRequest[] = [];
  ended = false;
  postMessage(request: AheadRequest): void { this.requests.push(request); }
  terminate(): void { this.ended = true; }
  answer(rows: unknown[]): void {
    const { id, state } = this.requests.shift()!;
    Atomics.sub(state, 0, 1);
    this.onmessage?.({ data: { id, rows } } as MessageEvent);
  }
}

test('a Worker that fails is reported once, and one that is late or idle holds nobody', async () => {
  const errors: string[] = [], workers: HandWorker[] = [];
  const worker = (): HandWorker => { const made = new HandWorker(); workers.push(made); return made; };
  const ahead = new ReadAhead(file, error => errors.push(error), { idleMs: 1, waitMs: 1, worker });
  // Never answered: the caller reads by itself, and the answer that comes later changes nothing.
  expect(await ahead.rows('SELECT 1')).toBeNull();
  workers[0]!.answer([{ late: true }]);
  while (!workers[0]!.ended) await Bun.sleep(1);
  // The next read starts another one.
  const patient = new ReadAhead(file, error => errors.push(error), { worker });
  const first = patient.rows('SELECT 1'), second = patient.rows('SELECT 2');
  workers[1]!.answer([{ one: 1 }]);
  expect(await first).toEqual([{ one: 1 }]);
  workers[1]!.onerror?.({ message: 'no thread left' } as ErrorEvent);
  expect(await second).toBeNull();
  expect(patient.available).toBe(false);
  expect(await patient.rows('SELECT 3')).toBeNull();
  expect(workers).toHaveLength(2);
  expect(errors).toEqual(['journal read-ahead worker unavailable, reading on the main thread: no thread left']);
  ahead.close();
  patient.close();
});

test('a read past its time holds nobody behind it, and the reads after its end are served again', async () => {
  const worker = new HandWorker();
  const ahead = new ReadAhead(file, () => {}, { waitMs: 400, worker: () => worker });
  const first = ahead.rows('SELECT 1');
  await Bun.sleep(200);
  let second: unknown = 'waiting';
  void ahead.rows('SELECT 2').then(rows => { second = rows; });
  expect(await first).toBeNull();
  await Promise.resolve();
  // Sent 200 ms later, its own time was not over.
  expect(second).toBeNull();
  // The Worker is still inside the first one: the next read is not even sent.
  expect(await ahead.rows('SELECT 3')).toBeNull();
  expect(worker.requests.map(request => request.sql)).toEqual(['SELECT 1', 'SELECT 2']);

  worker.answer([{ late: 1 }]);
  const third = ahead.rows('SELECT 4');
  expect(worker.requests.map(request => request.sql)).toEqual(['SELECT 2', 'SELECT 4']);
  worker.answer([{ late: 2 }]);
  worker.answer([{ own: 4 }]);
  expect(await third).toEqual([{ own: 4 }]);
  ahead.close();
});

test('the Worker passes over the reads given up before their turn', async () => {
  const replies: AheadReply[] = [], both = Promise.withResolvers<void>();
  const ahead = new ReadAhead(file, () => {}, { waitMs: 1, worker: () => {
    const worker = startWorker();
    (worker as unknown as Worker).addEventListener('message', event => { if (replies.push(event.data as AheadReply) === 2) both.resolve(); });
    return worker;
  } });
  try {
    const slow = ahead.rows('WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 2000000) SELECT count(*) AS n FROM c');
    const behind = ahead.rows('SELECT 1 AS n');
    expect(await slow).toBeNull();
    expect(await behind).toBeNull();
    await both.promise;
    expect(replies[1]).toEqual({ id: 1, error: 'given up before its turn' });
  } finally { ahead.close(); }
});

test('a Worker nobody waits for is not ended inside a read', async () => {
  const worker = new HandWorker();
  const ahead = new ReadAhead(file, () => {}, { waitMs: 30, idleMs: 1, worker: () => worker });
  const first = ahead.rows('SELECT 1'), second = ahead.rows('SELECT 2');
  const { id, state } = worker.requests.shift()!;
  // The first one ended and the second began, but its time ran out before its answer came.
  Atomics.sub(state, 0, 1);
  expect(await first).toBeNull();
  expect(await second).toBeNull();
  worker.onmessage?.({ data: { id, rows: [] } } as unknown as MessageEvent);
  await Bun.sleep(30);
  expect(worker.ended).toBe(false);
  // The end of the second one is what lets the Worker go.
  worker.answer([]);
  expect(Atomics.load(state, 0)).toBe(0);
  while (!worker.ended) await Bun.sleep(1);
  // Nothing is left open: `close` after one more read waits for nobody.
  const third = ahead.rows('SELECT 3');
  worker.answer([{ own: 3 }]);
  expect(await third).toEqual([{ own: 3 }]);
  const started = performance.now();
  ahead.close();
  expect(performance.now() - started).toBeLessThan(500);
});

test('close waits until no read is under way, not for the first one to end', async () => {
  const worker = new HandWorker();
  const ahead = new ReadAhead(file, () => {}, { worker: () => worker });
  void ahead.rows('SELECT 1');
  void ahead.rows('SELECT 2');
  const { state } = worker.requests[0]!;
  // Another thread ends the two reads 50 ms apart, as the Worker does while the event loop waits in `close`.
  const url = URL.createObjectURL(new Blob([`onmessage = ({ data: state }) => {
    postMessage('ready');
    while (Atomics.wait(state, 1, 0, 5) === 'timed-out') { /* close is not called yet */ }
    for (let n = 0; n < 2; n++) { Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 50); Atomics.sub(state, 0, 1); Atomics.notify(state, 0); }
  };`], { type: 'application/javascript' }));
  const other = new Worker(url), ready = Promise.withResolvers<void>();
  other.onmessage = () => ready.resolve();
  try {
    other.postMessage(state);
    await ready.promise;
    ahead.close();
    expect(Atomics.load(state, 0)).toBe(0);
    expect(worker.ended).toBe(true);
  } finally { other.terminate(); URL.revokeObjectURL(url); }
});

/** Notes what the Worker is asked for among the work of the event loop, and answers through `reads`. */
class Noted extends ReadAhead {
  constructor(private readonly steps: string[], private readonly asked: (sql: string) => void = () => {}) { super(null, () => {}); }
  override rows<T>(sql: string): Promise<T[] | null> {
    this.steps.push(sql.startsWith('SELECT rowid') ? 'worker: headers' : 'worker: row');
    this.asked(sql);
    return Promise.resolve(null);
  }
}

test('the pass over old pictures has the Worker read each row before the event loop does', async () => {
  for (let n = 0; n < 30; n++) journal.putMessage(message(`msg_${n}`, [{ type: 'text', text: 'short' }]));
  oldPicture('msg_old');
  const steps: string[] = [], opened = new Set<string>();
  const timed = <T>(_label: string, run: () => T): T => { steps.push('loop'); return run(); };
  let reopen = true;
  const ahead = new Noted(steps, sql => { if (reopen && sql.startsWith('SELECT unicode')) opened.add('msg_old'); });
  const isOpen = (id: string): boolean => opened.has(id);
  const { row } = journal.db.query("SELECT rowid AS row FROM messages WHERE id = 'msg_old'").get() as { row: number };

  // Opened again while the Worker read it: passed over, its row left as it was.
  expect(await moveInlineValues(journal.db, 0, isOpen, { ahead, timed })).toBe(row);
  expect(steps).toEqual(['worker: headers', 'loop', 'worker: row']);
  expect(bytes('msg_old')).toBeGreaterThan(picture.length);

  reopen = false;
  opened.clear();
  steps.length = 0;
  expect(await moveInlineValues(journal.db, 0, isOpen, { ahead, timed })).toBe(row);
  // The headers of the 30 others were looked at, never their parts, and the row came to the loop after the Worker had it.
  expect(steps.slice(0, 4)).toEqual(['worker: headers', 'loop', 'worker: row', 'loop']);
  expect(bytes('msg_old')).toBeLessThan(2_000);
  expect(journal.getMessage('msg_old')?.parts[0]).toMatchObject({ documents: [{ data: picture }] });
  expect(await moveInlineValues(journal.db, row, isOpen, { ahead, timed })).toBeNull();
});

test('a long run of light rows is looked at 500 at a time', async () => {
  journal.db.transaction(() => { for (let n = 0; n < 501; n++) journal.putMessage(message(`msg_${n}`, [{ type: 'text', text: 'short' }])); })();
  const after = await moveInlineValues(journal.db, 0, () => false);
  expect(after).toBe(500);
  expect(await moveInlineValues(journal.db, after!, () => false)).toBeNull();
});
