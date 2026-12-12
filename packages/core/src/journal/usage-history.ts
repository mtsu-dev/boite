import type { Database } from 'bun:sqlite';
import { unavailable } from '../errors.ts';
import { mergeSlotRows, slotReads, usageBySlots } from './usage-slots.ts';
import { historyRemoved, historyThreads, type UsageGroupRow, type UsageSumRow, type UsageThreadRow } from './usage-sums.ts';

export interface HistorySnapshot {
  sums: UsageSumRow[];
  threads: (UsageThreadRow & { hidden: number })[];
  removed: UsageGroupRow[];
}

/** In-memory journals cannot open another connection. Also used by the standalone query benchmark. */
export function readHistorySync(db: Database, edges: number[], projectId?: string | null): HistorySnapshot {
  const from = edges[0]!, to = edges[edges.length - 1]!;
  const threads = historyThreads(from, to, projectId);
  const removed = historyRemoved(from, to);
  return {
    sums: usageBySlots(db, edges),
    threads: db.query(threads.sql).all(...threads.params) as HistorySnapshot['threads'],
    removed: projectId == null ? db.query(removed.sql).all(...removed.params) as UsageGroupRow[] : [],
  };
}

// Like wal-checkpoints.ts, the worker needs only Bun's SQLite, even in a compiled core.
// One read transaction keeps a purge from counting a turn twice or losing it between queries.
const SOURCE = `import { Database } from 'bun:sqlite';
onmessage = ({ data: { file, cacheSize, slots, threads, removed } }) => {
  let db;
  try {
    db = new Database(file, { readonly: true });
    db.exec('PRAGMA cache_size = ' + cacheSize);
    const read = ({ sql, params }) => db.query(sql).all(...params);
    const result = db.transaction(() => ({
      sums: slots.flatMap(read), threads: read(threads), removed: removed ? read(removed) : []
    }))();
    db.close();
    db = undefined;
    postMessage(result);
  } catch (error) {
    db?.close();
    postMessage({ error: String(error) });
  } finally { close(); }
};`;

let sourceUrl: string | undefined;
const readers = new WeakMap<Database, Promise<void>>();

/** One reader per journal. Disconnects release the caller immediately, including while queued. */
export async function readHistory(db: Database, edges: number[], projectId?: string | null, signal?: AbortSignal): Promise<HistorySnapshot> {
  const file = db.filename;
  if (signal?.aborted) throw unavailable('Usage history cancelled');
  if (!file || file === ':memory:') return readHistorySync(db, edges, projectId);
  const previous = readers.get(db) ?? Promise.resolve();
  const closed = Promise.withResolvers<void>();
  const tail = previous.then(() => closed.promise);
  readers.set(db, tail);
  void tail.then(() => { if (readers.get(db) === tail) readers.delete(db); });
  const reply = Promise.withResolvers<HistorySnapshot>();
  const cancel = () => reply.reject(unavailable('Usage history cancelled'));
  signal?.addEventListener('abort', cancel, { once: true });
  const timer = setTimeout(() => reply.reject(unavailable('Usage history timed out')), 110_000);
  timer.unref();
  let worker: Worker | undefined;
  try {
    await Promise.race([previous, reply.promise]);
    if (signal?.aborted) throw unavailable('Usage history cancelled');
    const from = edges[0]!, to = edges[edges.length - 1]!;
    const slots = slotReads(edges);
    sourceUrl ??= URL.createObjectURL(new Blob([SOURCE], { type: 'application/javascript' }));
    worker = new Worker(sourceUrl);
    worker.addEventListener('close', () => {
      closed.resolve();
      reply.reject(new Error('Usage history worker closed before replying'));
    }, { once: true });
    worker.onerror = event => reply.reject(new Error(event.message));
    worker.onmessage = (event: MessageEvent<HistorySnapshot | { error: string }>) => {
      if ('error' in event.data) reply.reject(new Error(event.data.error));
      else reply.resolve(event.data);
    };
    const cacheSize = (db.query('PRAGMA cache_size').get() as { cache_size: number }).cache_size;
    worker.postMessage({ file, cacheSize, slots, threads: historyThreads(from, to, projectId), removed: projectId == null ? historyRemoved(from, to) : null });
    const result = await reply.promise;
    if (slots.length > 1) result.sums = mergeSlotRows(result.sums);
    return result;
  } finally {
    clearTimeout(timer);
    signal?.removeEventListener('abort', cancel);
    // Termination returns before a native query exits. Keep the slot until the worker actually closes.
    if (worker) worker.terminate();
    else closed.resolve();
  }
}
