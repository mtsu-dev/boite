import { mkdtempSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Database } from 'bun:sqlite';
import { afterEach, beforeEach, expect, spyOn, test } from 'bun:test';
import { Journal } from '../src/journal.ts';
import { compactionSteps, ONE_TIME_PASSES, pruneEventsOnce } from '../src/journal/retention.ts';
import type { CheckpointWorker, WalCheckpointOptions } from '../src/journal/wal-checkpoints.ts';

let dir: string;
let file: string;
let journal: Journal | undefined;
let errors: string[];

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), 'boite-checkpoints-'));
  file = join(dir, 'journal.db');
  errors = [];
});

afterEach(() => {
  journal?.close();
  journal = undefined;
  rmSync(dir, { recursive: true, force: true });
});

/** Ticks run by hand: the timer would fire only after a minute. */
function open(options: WalCheckpointOptions = {}): Journal {
  journal = new Journal(file, { onError: message => errors.push(message), checkpoints: { limitBytes: 256 * 1024, tickMs: 60_000, idleMs: 60_000, ...options } });
  return journal;
}

/** Writes about 100 KiB in one message. */
function write(target: Journal, n: number): void {
  target.putMessage({ id: `msg_${n}`, threadId: 'thr_test', turnId: 'trn_test', role: 'assistant', state: 'complete', createdAt: n, parts: [{ type: 'text', text: `${n}`.padEnd(100 * 1024, '.') }] });
}

async function settle(target: Journal): Promise<void> {
  while (target.checkpoints!.running) await Bun.sleep(2);
}

const walBytes = () => statSync(`${file}-wal`, { throwIfNoEntry: false })?.size ?? 0;

test('a Worker started after the first write checkpoints the WAL and keeps it near its limit', async () => {
  const target = open();
  target.checkpoints!.tick();
  expect(target.checkpoints!.ran).toEqual({ worker: 0, main: 0 });
  for (let n = 0; n < 40; n++) {
    write(target, n);
    target.checkpoints!.tick();
    await settle(target);
  }
  // 40 writes of 100 KiB: without checkpoints the WAL would hold all 4 MiB of them.
  expect(target.checkpoints!.ran.worker).toBeGreaterThan(1);
  expect(target.checkpoints!.ran.main).toBe(0);
  expect(walBytes()).toBeLessThan(1024 * 1024);
  expect(target.getMessage('msg_39')?.parts).toEqual([{ type: 'text', text: '39'.padEnd(100 * 1024, '.') }]);
  expect(errors).toEqual([]);
});

test('a quiet WAL is truncated, and closing waits for the checkpoint the Worker runs', async () => {
  const target = open({ idleMs: 0 });
  write(target, 1);
  target.checkpoints!.tick();
  await settle(target);
  expect(walBytes()).toBe(0);
  // The Worker is up; it gets 4 MiB to copy and the journal closes while it does.
  for (let n = 2; n < 42; n++) write(target, n);
  target.checkpoints!.tick();
  expect(target.checkpoints!.running).toBe(true);
  target.close();
  expect(target.checkpoints!.running).toBe(false);
  journal = undefined;
  // The Worker's connection closed first, so the journal's was the last one and emptied the WAL.
  // Linux's SQLite removes the file; Apple's system SQLite keeps it at 0 bytes.
  expect(walBytes()).toBe(0);
  expect(errors).toEqual([]);
});

test('idle truncation retires the worker and shrinks the main cache, with lazy worker restart', async () => {
  let started = 0, stopped = 0;
  const target = open({ idleMs: 0, workerIdleMs: 20, worker: () => {
    started++;
    const worker: ReturnType<NonNullable<WalCheckpointOptions['worker']>> = {
      onmessage: null, onerror: null,
      postMessage({ state }) {
        Atomics.store(state, 0, 0);
        worker.onmessage?.(new MessageEvent('message', { data: { busy: 0, log: 0, checkpointed: 0 } }));
      },
      terminate() { stopped++; },
    };
    return worker;
  } });
  const exec = spyOn(target.db, 'exec');
  try {
    write(target, 1);
    target.checkpoints!.tick();
    expect(started).toBe(1);
    write(target, 2);
    // The timer observes writes even when they happen between regular ticks.
    await Bun.sleep(50);
    expect(stopped).toBe(0);
    expect(exec).not.toHaveBeenCalledWith('PRAGMA shrink_memory');
    target.checkpoints!.tick();
    await Bun.sleep(50);
    expect(stopped).toBe(1);
    expect(exec).toHaveBeenCalledWith('PRAGMA shrink_memory');
    expect(target.db.query('PRAGMA cache_size').get()).toEqual({ cache_size: -64 * 1024 });
    write(target, 3);
    expect(started).toBe(1);
    target.checkpoints!.tick();
    expect(started).toBe(2);
    target.close();
    journal = undefined;
    await Bun.sleep(50);
    expect(stopped).toBe(2);
    expect(exec.mock.calls.filter(([sql]) => sql === 'PRAGMA shrink_memory')).toHaveLength(1);
    expect(errors).toEqual([]);
  } finally { exec.mockRestore(); }
});

test('without a Worker the main thread checkpoints and the owner hears it once', () => {
  const target = open({ worker: () => { throw new Error('no Worker here'); } });
  for (let n = 0; n < 12; n++) {
    write(target, n);
    target.checkpoints!.tick();
  }
  expect(target.checkpoints!.ran.worker).toBe(0);
  expect(target.checkpoints!.ran.main).toBeGreaterThan(1);
  expect(walBytes()).toBeLessThan(1024 * 1024);
  expect(errors).toEqual(['journal checkpoint worker unavailable, checkpointing on the main thread: no Worker here']);
});

test('the compaction passes and event retention wait while the WAL is past twice its limit, and go on once it is checkpointed', async () => {
  const target = open();
  // The WAL file shrinks back to this limit when it restarts, as the real 4 MiB limit does.
  target.db.exec(`PRAGMA journal_size_limit = ${256 * 1024}`);
  const now = Date.now();
  target.db.query("INSERT INTO events (thread_id, ts, type, version, payload) VALUES ('thr_test', ?, 'turn.finished', 1, '{}')").run(now - 40 * 86_400_000);
  const events = (): number => (target.db.query('SELECT COUNT(*) AS n FROM events').get() as { n: number }).n;
  for (let n = 0; n < 6; n++) write(target, n);
  expect(walBytes()).toBeGreaterThan(2 * 256 * 1024);
  expect(target.checkpoints!.behind).toBe(true);
  const [first] = compactionSteps(target);
  expect(await first!(Date.now())).toBe('more');
  // The ticks wrote nothing: the pass has not started and the old event is still there.
  expect(target.getSetting(ONE_TIME_PASSES[0])).toBeUndefined();
  expect(pruneEventsOnce(target, now)).toBe(true);
  expect(events()).toBe(1);
  target.checkpoints!.tick();
  await settle(target);
  // The next write restarts the checkpointed WAL.
  target.setSetting('test:restart', 1);
  expect(target.checkpoints!.behind).toBe(false);
  while (await first!(Date.now()) === 'more');
  expect(target.getSetting(ONE_TIME_PASSES[0])).toBe(Number.MAX_SAFE_INTEGER);
  while (pruneEventsOnce(target, now));
  expect(events()).toBe(0);
});

for (const [name, options] of [['the Worker', {}], ['this thread, without a Worker', { worker: () => { throw new Error('no Worker here'); } }]] as const) {
  test(`with no write after a WAL past twice its limit, the idle checkpoint on ${name} empties it and the passes go on`, async () => {
    const target = open({ idleMs: 0, ...options });
    target.db.exec(`PRAGMA journal_size_limit = ${256 * 1024}`);
    const now = Date.now();
    target.db.query("INSERT INTO events (thread_id, ts, type, version, payload) VALUES ('thr_test', ?, 'turn.finished', 1, '{}')").run(now - 40 * 86_400_000);
    for (let n = 0; n < 6; n++) write(target, n);
    expect(target.checkpoints!.behind).toBe(true);
    target.checkpoints!.tick();
    await settle(target);
    // Nothing else is written: the idle truncation alone lets them go on.
    expect(target.checkpoints!.behind).toBe(false);
    const [first] = compactionSteps(target);
    while (await first!(now) === 'more');
    expect(target.getSetting(ONE_TIME_PASSES[0])).toBe(Number.MAX_SAFE_INTEGER);
    while (pruneEventsOnce(target, now));
    expect((target.db.query('SELECT COUNT(*) AS n FROM events').get() as { n: number }).n).toBe(0);
  });
}

test('the time the loop was held counts neither as a quiet journal nor as a Worker that stopped answering', async () => {
  const asked: string[] = [];
  const worker: CheckpointWorker = { onmessage: null, onerror: null, terminate() {}, postMessage({ mode, state }) {
    asked.push(mode);
    Atomics.store(state, 0, 0);
    worker.onmessage?.({ data: { busy: 0, log: 0, checkpointed: 0 } } as MessageEvent);
  } };
  const target = open({ tickMs: 20, idleMs: 250, limitBytes: 64 * 1024 * 1024, worker: () => worker });
  write(target, 1);
  await Bun.sleep(60);
  Bun.sleepSync(400);
  await Bun.sleep(60);
  // 400 ms without a write, but none could have come: writes were waiting behind the stall.
  expect(asked).toEqual([]);
  await Bun.sleep(400);
  expect(asked).toEqual(['TRUNCATE']);
  expect(errors).toEqual([]);
});

test('a truncation that meets a reader gives way at once, writes go on, and it is tried again', async () => {
  const target = open({ idleMs: 0, limitBytes: 64 * 1024 * 1024 });
  const truncate = async () => { target.checkpoints!.tick(); await settle(target); };
  write(target, 1);
  const reader = new Database(file, { readonly: true });
  try {
    // The Worker copies the whole WAL, then may not empty it: the reader is in it.
    reader.run('BEGIN');
    expect(reader.query('SELECT count(*) AS n FROM messages').get()).toEqual({ n: 1 });
    await truncate();
    expect(walBytes()).toBeGreaterThan(0);
    write(target, 2);
    // From here on the reader keeps an older state than the WAL holds, so part of it stays to copy.
    await truncate();
    expect(walBytes()).toBeGreaterThan(0);
    write(target, 3);
    expect(reader.query('SELECT count(*) AS n FROM messages').get()).toEqual({ n: 1 });
    reader.run('COMMIT');
    await truncate();
    expect(walBytes()).toBe(0);
  } finally { reader.close(); }
  expect(target.checkpoints!.ran).toEqual({ worker: 3, main: 0 });
  expect(errors).toEqual([]);
});

test('SQLite keeps its temporary data in memory: creating a file can wait on what other programs do to the disk', () => {
  expect(open().db.query('PRAGMA temp_store').get()).toEqual({ temp_store: 2 });
});

test('a write waits a minute for the checkpoint Worker, a checkpoint on the main thread five seconds for a reader', () => {
  const target = open({ idleMs: 0, worker: () => { throw new Error('no Worker here'); } });
  expect(target.db.query('PRAGMA busy_timeout').get()).toEqual({ timeout: 60_000 });
  write(target, 1);
  const run = spyOn(target.db, 'run');
  try {
    target.checkpoints!.tick();
    expect(target.checkpoints!.ran.main).toBe(1);
    expect(run.mock.calls.map(([sql]) => sql)).toEqual(['PRAGMA busy_timeout = 5000', 'PRAGMA busy_timeout = 60000']);
  } finally { run.mockRestore(); }
  expect(target.db.query('PRAGMA busy_timeout').get()).toEqual({ timeout: 60_000 });
});
