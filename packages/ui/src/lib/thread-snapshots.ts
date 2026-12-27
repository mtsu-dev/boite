/*
 * The recent threads of each machine, kept on this device so that a thread
 * opened after a reload paints at once from its last page and then catches up
 * with the `after` cursor, like a visit the reading cache still holds.
 *
 * Bounds: `SNAPSHOT_THREADS` threads per machine, `SNAPSHOT_BYTES` per thread
 * and `SNAPSHOT_TOTAL` in all; the least recently opened goes first. Each
 * record is encrypted with AES-GCM under a key made once per machine,
 * non-extractable, and kept in IndexedDB as a CryptoKey that is never
 * exported; every record has its own random 96-bit IV, and the machine and
 * thread ids as additional data, so a record moved to another slot does not
 * decrypt. A record that does not decrypt or parse is dropped.
 *
 * The Mac app keeps the key's bytes instead. WebKit wraps a stored CryptoKey
 * with a key of the login keychain, which is given to the program that made it
 * alone: signed ad hoc, each update is another program, and macOS asked for the
 * keychain's password while the web view, waiting for it, held the whole app.
 *
 * Never kept: an incognito thread or one below it, a thread whose page holds a secret card
 * (pending or not: the card is the only thing that names a secret), and any
 * thread of a connection that is not this owner's (a contact never reaches a
 * Store, and only `owner` and `session` connections write here).
 *
 * Windows of one browser share the database, so every guard against a write
 * landing after what should have stopped it lives in it: a purge generation
 * per machine and a drop generation per thread, each bumped in the same
 * transaction as the deletion. A write reads them and the machine's key when
 * it is asked, before it takes its page, encrypts outside any transaction, and
 * commits in one transaction that stores nothing unless both generations and
 * the key are unchanged. Making a missing key checks the purge generation the
 * same way, record generations included. A purge is also told to the other windows on a
 * `BroadcastChannel` once its transaction committed, so a window that hears it reads what is left, and
 * lets its waiting writes go early.
 *
 * A browser without IndexedDB or `crypto.subtle` skips all of it.
 */

import type { Account, CoreInfo, ListCursor, MessageId, ModelInfo, Principal, Project, ProjectCategory, ProviderSummary, Thread, ThreadSummary } from '@boite/contracts';
import type { ProjectGroupLayout } from './project-thread-view.svelte';
import { macShell } from './shell-platform';

export const SNAPSHOT_THREADS = 8;
export const SNAPSHOT_BYTES = 512 * 1024;
export const SNAPSHOT_TOTAL = 4 * 1024 * 1024;
/** Of rows as they are written, before `pack`: some 11,000 conversations, which take a tenth of it on the device. */
export const STARTUP_LIST_BYTES = 16 * 1024 * 1024;
/** The longest list, which may come unpacked, and room for those of the other machines. */
const STARTUP_LIST_TOTAL = STARTUP_LIST_BYTES + 4 * 1024 * 1024;
const LIST_PREFIX = 'startup-list:';
const listKey = (scope: string) => LIST_PREFIX + encodeURIComponent(scope);
const isList = (meta: SnapshotMeta) => meta.threadId.startsWith(LIST_PREFIX);
const TRANSCRIPT_PREFIX = 'transcript:';
const transcriptPrefix = (scope: string) => TRANSCRIPT_PREFIX + encodeURIComponent(scope) + ':';
const inScope = (threadId: string, scope: string) => threadId === listKey(scope) || threadId.startsWith(transcriptPrefix(scope));
/** How long a page must stay settled before it is written, and the longest an open waits for a snapshot read. */
export const SNAPSHOT_WRITE_DELAY_MS = 1000;
export const SNAPSHOT_READ_WAIT_MS = 250;

/**
 * One machine's key, with a random id a write checks against the stored one
 * (a `CryptoKey` read back from IndexedDB is a new object each time), and the
 * addresses this device reached it at, for a purge by address.
 */
export interface SnapshotMachine { machine: string; id: string; key: CryptoKey | Uint8Array<ArrayBuffer>; urls: string[] }
/** What can be listed without decrypting: which thread, how big, when last written. */
export interface SnapshotMeta { machine: string; threadId: string; bytes: number; openedAt: number }
export interface SnapshotData { iv: Uint8Array; data: ArrayBuffer }

/**
 * Where a write stands, read when it is asked: the generations of a purge of
 * everything, of its machine, of its address (`address`, the URL this device
 * reaches the machine at, none for 0) and of a drop of its thread, and the id
 * of the machine's key then, null when it had none.
 */
export interface SnapshotMark { all: number; purge: number; url: number; scope: number; drop: number; address: string | null; keyId: string | null }

/** The generations a mark compares with what is stored. */
type Generations = Pick<SnapshotMark, 'all' | 'purge' | 'url' | 'scope' | 'drop'>;

/** A mark that never matches: what a write carries when its mark could not be read. */
const UNREADABLE: SnapshotMark = { all: Number.NaN, purge: Number.NaN, url: Number.NaN, scope: Number.NaN, drop: Number.NaN, address: null, keyId: '' };

/** The storage the snapshots sit in: IndexedDB in the app, a Map in tests. Each method is one atomic step. */
export interface SnapshotDb {
  /** Whether a key is stored as its bytes rather than as a `CryptoKey`: the Mac app. */
  readonly keyBytes?: boolean;
  machine(machine: string): Promise<SnapshotMachine | undefined>;
  machines(): Promise<SnapshotMachine[]>;
  /** The generations and key a write of `threadId`, reaching the machine at `address`, starts from. */
  mark(machine: string, threadId: string, address: string | null): Promise<SnapshotMark>;
  /**
   * Keeps `entry` unless the machine has a key already, and only while nothing
   * `mark` was read for, the record `threadId` included (its credential, its drop), moved since;
   * the address is recorded with the key in the same step: answers the key kept, so two windows making a
   * machine's first key at once both use the one that won, or undefined.
   */
  addMachine(entry: SnapshotMachine, mark: SnapshotMark, threadId: string): Promise<SnapshotMachine | undefined>;
  metas(): Promise<SnapshotMeta[]>;
  data(machine: string, threadId: string): Promise<SnapshotData | undefined>;
  /**
   * Stores the record only while no purge or drop of it came since `mark` and
   * the machine's stored key is the one with id `keyId`, all checked in the
   * same step as the write, which also adds the mark's address to the machine's. Answers whether it was stored.
   */
  put(meta: SnapshotMeta, data: SnapshotData, mark: SnapshotMark, keyId: string): Promise<boolean>;
  /** The thread's record goes and its drop generation moves on, unless an optional mark is stale. */
  delete(machine: string, threadId: string, mark?: SnapshotMark): Promise<boolean>;
  /** The machine's key and every record of it go, and its purge generation moves on. */
  deleteMachine(machine: string): Promise<void>;
  /** `deleteMachine` for every machine reached at `url`, and the address's generation moves on, even with no machine at it yet; answers which. */
  deleteUrl(url: string): Promise<string[]>;
  /** Deletes one credential's records and invalidates writes already waiting for it. */
  deleteScope(scope: string): Promise<void>;
  /** Everything goes, and the generation of a purge of everything moves on. */
  clear(): Promise<void>;
}

/** What a snapshot gives back: the page and the cursor the catch-up asks from. */
export interface ThreadSnapshot { thread: Thread; after: MessageId | null }

/** What a launch asks the changes from: the place in the machine's log, the version whose rows these are, and when they were last read whole. */
export interface KeptSince { cursor: ListCursor; version: string; whole: number }

export interface StartupList {
  principal: Extract<Principal, 'owner' | 'session'>;
  /** The last change that this device heard of before it was written. */
  at?: number;
  projectIdentity?: Pick<CoreInfo, 'hostname' | 'dataDir' | 'channel'>;
  layout?: ProjectGroupLayout;
  projects: Project[];
  threads: ThreadSummary[];
  history?: ThreadSummary[];
  collapsed: string[];
  /** The machine's project categories: `projects` name theirs by id only. Missing from a copy written before they were kept. */
  categories?: ProjectCategory[];
  open: string | null;
  /** Where the machine's log of changes stood when `threads` was its whole list; missing when it was not. */
  since?: KeptSince;
  /**
   * The agents as the machine last listed them, and the models the open conversation's account listed: a launch
   * draws the composer's chips whole from them, so the row under the field does not change when the lists come.
   */
  agents?: KeptAgents;
}

export interface KeptAgents {
  providers: ProviderSummary[];
  accounts: Account[];
  /** Under its probe key (`probeKey`); null when the open conversation's account was not probed. */
  models: { key: string; list: ModelInfo[] } | null;
  /** The subscription proxy that list was answered under (`proxyRevision`); missing or null, none. */
  proxy?: string | null;
}

/** Each item an object with a string field of each name: what the composer's chips read before hello. */
function rowsWith(value: unknown, ...fields: string[]): boolean {
  return Array.isArray(value) && value.every(row => typeof row === 'object' && row !== null && fields.every(field => typeof (row as Record<string, unknown>)[field] === 'string'));
}

/** Models the chips can draw: its effort, when one has it, a list of levels; its aliases and speeds, when it has some, rows. */
function drawableModels(value: unknown): boolean {
  return rowsWith(value, 'id', 'name') && (value as { effort?: { levels?: unknown } | null; aliases?: unknown; speeds?: unknown }[])
    .every(model => (model.effort == null || (typeof model.effort === 'object' && rowsWith(model.effort.levels, 'id', 'label'))) &&
      (model.aliases === undefined || rowsWith(model.aliases, 'id')) && (model.speeds === undefined || rowsWith(model.speeds, 'id', 'label')));
}

function keptAgents(value: unknown): boolean {
  if (value === undefined) return true;
  const agents = value as Partial<KeptAgents> | null;
  return typeof agents === 'object' && agents !== null && rowsWith(agents.providers, 'id', 'name', 'shortName', 'protocol') && rowsWith(agents.accounts, 'id', 'providerId', 'label') &&
    agents.accounts!.every(account => account.identity === null || typeof account.identity === 'string') &&
    agents.providers!.every(provider => typeof provider.capabilities === 'object' && provider.capabilities !== null && drawableModels(provider.models)) &&
    (agents.models === null || (typeof agents.models?.key === 'string' && drawableModels(agents.models.list))) &&
    (agents.proxy === undefined || agents.proxy === null || typeof agents.proxy === 'string');
}

export function transcriptKey(threadId: string, scope?: string): string {
  return scope === undefined ? threadId : transcriptPrefix(scope) + threadId;
}

/** The credential a token caches under at `url` (`local` for the shell's own core). */
export async function tokenScope(url: string, token: string): Promise<string> {
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(JSON.stringify([url, token])));
  return 'token:' + Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
}

/** The credential a device key `keyId` signing for `coreId` at `url` caches under. */
export function deviceScope(url: string, coreId: string, keyId: string): string {
  return 'device:' + JSON.stringify([url, coreId, keyId]);
}

const recordKey = (machine: string, threadId: string) => JSON.stringify([machine, threadId]);

/** The keys of the generations: one for everything, one per machine, one per address, one per thread. */
type GenerationKey = ['all'] | ['purge', string] | ['url', string] | ['scope', string] | ['drop', string, string];
const allKey = (): GenerationKey => ['all'];
const purgeKey = (machine: string): GenerationKey => ['purge', machine];
/** No address reads the generation of '', which no purge moves. */
const urlKey = (url: string | null): GenerationKey => ['url', url ?? ''];
const scopeKey = (encoded: string): GenerationKey => ['scope', encoded];
function recordScope(threadId: string): GenerationKey | undefined {
  if (threadId.startsWith(LIST_PREFIX)) return scopeKey(threadId.slice(LIST_PREFIX.length));
  if (threadId.startsWith(TRANSCRIPT_PREFIX)) return scopeKey(threadId.split(':', 2)[1]!);
  return undefined;
}
const dropKey = (machine: string, threadId: string): GenerationKey => ['drop', machine, threadId];
/** What a revoked credential takes: its own records, and on the machines it reached, those written before copies had a credential, which none reads now. */
function revokedRows<T extends { machine: string; threadId: string }>(rows: Iterable<T>, scope: string): T[] {
  const all = [...rows], reached = new Set(all.filter(row => inScope(row.threadId, scope)).map(row => row.machine));
  return all.filter(row => inScope(row.threadId, scope) || (reached.has(row.machine) && recordScope(row.threadId) === undefined));
}

/** The machine's entry with `address` added, or undefined when it has it already. */
function withAddress(entry: SnapshotMachine, address: string | null): SnapshotMachine | undefined {
  return address === null || entry.urls.includes(address) ? undefined : { ...entry, urls: [...entry.urls, address] };
}

/** Whether a write marked `mark` may still land, given what is stored now. */
function unchanged(mark: SnapshotMark, now: Generations): boolean {
  return mark.all === now.all && mark.purge === now.purge && mark.url === now.url && mark.scope === now.scope && mark.drop === now.drop;
}

/** A Map behind the same interface; what tests and a page without IndexedDB would use. Each method runs without an await, so it is atomic. */
export class MemorySnapshotDb implements SnapshotDb {
  readonly keys = new Map<string, SnapshotMachine>();
  readonly meta = new Map<string, SnapshotMeta>();
  readonly records = new Map<string, SnapshotData>();
  readonly generations = new Map<string, number>();
  #gen(key: GenerationKey): number { return this.generations.get(JSON.stringify(key)) ?? 0; }
  #bump(key: GenerationKey): void { this.generations.set(JSON.stringify(key), this.#gen(key) + 1); }
  #now(machine: string, threadId: string, address: string | null): Generations {
    const scope = recordScope(threadId);
    return { all: this.#gen(allKey()), purge: this.#gen(purgeKey(machine)), url: this.#gen(urlKey(address)), scope: scope ? this.#gen(scope) : 0, drop: this.#gen(dropKey(machine, threadId)) };
  }
  async machine(machine: string) { return this.keys.get(machine); }
  async machines() { return [...this.keys.values()]; }
  async mark(machine: string, threadId: string, address: string | null) { return { ...this.#now(machine, threadId, address), address, keyId: this.keys.get(machine)?.id ?? null }; }
  async addMachine(entry: SnapshotMachine, mark: SnapshotMark, threadId: string) {
    if (!unchanged(mark, this.#now(entry.machine, threadId, mark.address))) return undefined;
    const held = this.keys.get(entry.machine);
    if (held) return held;
    this.keys.set(entry.machine, entry);
    return entry;
  }
  async metas() { return [...this.meta.values()]; }
  async data(machine: string, threadId: string) { return this.records.get(recordKey(machine, threadId)); }
  async put(meta: SnapshotMeta, data: SnapshotData, mark: SnapshotMark, keyId: string) {
    const entry = this.keys.get(meta.machine);
    if (!unchanged(mark, this.#now(meta.machine, meta.threadId, mark.address)) || !entry || entry.id !== keyId) return false;
    const aliased = withAddress(entry, mark.address);
    if (aliased) this.keys.set(meta.machine, aliased);
    const key = recordKey(meta.machine, meta.threadId);
    this.meta.set(key, meta);
    this.records.set(key, data);
    return true;
  }
  async delete(machine: string, threadId: string, mark?: SnapshotMark) {
    if (mark && !unchanged(mark, this.#now(machine, threadId, mark.address))) return false;
    this.#bump(dropKey(machine, threadId));
    const key = recordKey(machine, threadId);
    this.meta.delete(key);
    this.records.delete(key);
    return true;
  }
  #deleteMachine(machine: string) {
    this.#bump(purgeKey(machine));
    this.keys.delete(machine);
    for (const [key, meta] of this.meta) if (meta.machine === machine) { this.meta.delete(key); this.records.delete(key); }
    // The purge generation outdates every drop generation of the machine.
    for (const key of this.generations.keys()) if (key.startsWith(JSON.stringify(['drop', machine]).slice(0, -1) + ',')) this.generations.delete(key);
  }
  async deleteMachine(machine: string) { this.#deleteMachine(machine); }
  async deleteUrl(url: string) {
    this.#bump(urlKey(url));
    const machines = [...this.keys.values()].filter(entry => entry.urls.includes(url)).map(entry => entry.machine);
    for (const machine of machines) this.#deleteMachine(machine);
    return machines;
  }
  async deleteScope(scope: string) {
    this.#bump(scopeKey(encodeURIComponent(scope)));
    for (const { machine, threadId } of revokedRows(this.meta.values(), scope)) {
      // Old unscoped records do not see the credential's generation move.
      this.#bump(dropKey(machine, threadId));
      const key = recordKey(machine, threadId);
      this.meta.delete(key);
      this.records.delete(key);
    }
  }
  async clear() {
    this.#bump(allKey());
    this.keys.clear(); this.meta.clear(); this.records.clear();
    for (const key of this.generations.keys()) if (key.startsWith('["drop",')) this.generations.delete(key);
  }
}

const DATABASE = 'boite-thread-snapshots-v1';
/** 2: keys carry an id, and the generations store exists. What version 1 held is dropped. */
const DATABASE_VERSION = 2;
type StoreName = 'machines' | 'meta' | 'data' | 'generations';
const STORES: StoreName[] = ['machines', 'meta', 'data', 'generations'];

function done<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function committed(transaction: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    transaction.oncomplete = () => resolve();
    transaction.onerror = () => reject(transaction.error);
    transaction.onabort = () => reject(transaction.error ?? new DOMException('Snapshot write aborted', 'AbortError'));
  });
}

/** Reads `requests` one after the other inside a transaction, then hands their results over. */
function readAll(asks: (() => IDBRequest)[], then: (results: unknown[]) => void): void {
  const results: unknown[] = [];
  const next = () => {
    const ask = asks[results.length];
    if (!ask) { then(results); return; }
    const request = ask();
    request.onsuccess = () => { results.push(request.result); next(); };
  };
  next();
}

const dropRange = (machine?: string) => machine === undefined ? IDBKeyRange.bound(['drop'], ['drop', []]) : IDBKeyRange.bound(['drop', machine], ['drop', machine, []]);

/**
 * IndexedDB: machines by id, metadata and encrypted data by `[machine, threadId]`, generations by `GenerationKey`.
 * With `keyBytes`, one version later: the keys that an earlier build stored go unread.
 */
export class IndexedSnapshotDb implements SnapshotDb {
  #db: Promise<IDBDatabase> | null = null;

  constructor(readonly keyBytes = false) {}

  #open(): Promise<IDBDatabase> {
    return this.#db ??= new Promise<IDBDatabase>((resolve, reject) => {
      const request = indexedDB.open(DATABASE, DATABASE_VERSION + (this.keyBytes ? 1 : 0));
      request.onupgradeneeded = () => {
        const db = request.result;
        for (const name of [...db.objectStoreNames]) db.deleteObjectStore(name);
        db.createObjectStore('machines', { keyPath: 'machine' });
        db.createObjectStore('meta', { keyPath: ['machine', 'threadId'] });
        db.createObjectStore('data');
        db.createObjectStore('generations');
      };
      request.onsuccess = () => {
        const db = request.result;
        db.onversionchange = () => { db.close(); this.#db = null; };
        db.onclose = () => { this.#db = null; };
        resolve(db);
      };
      request.onerror = () => { this.#db = null; reject(request.error); };
      request.onblocked = () => { this.#db = null; reject(new Error('Thread snapshots are blocked by another page')); };
    });
  }

  async #read<T>(store: StoreName, ask: (store: IDBObjectStore) => IDBRequest<T>): Promise<T> {
    const db = await this.#open();
    return done(ask(db.transaction(store, 'readonly').objectStore(store)));
  }

  /** One transaction over `stores`; what `change` leaves in its result once it committed. */
  async #write<T>(stores: StoreName[], mode: IDBTransactionMode, change: (transaction: IDBTransaction, answer: (value: T) => void) => void, fallback: T): Promise<T> {
    const db = await this.#open();
    const transaction = db.transaction(stores, mode);
    const finished = committed(transaction);
    let result = fallback;
    change(transaction, value => { result = value; });
    await finished;
    return result;
  }

  /** The generations as stored now, read inside `t`. */
  #now(t: IDBTransaction, machine: string, threadId: string, address: string | null, then: (now: Generations, entry: SnapshotMachine | undefined) => void): void {
    const generations = t.objectStore('generations');
    const scope = recordScope(threadId);
    const asks = [allKey(), purgeKey(machine), urlKey(address), dropKey(machine, threadId)].map(key => () => generations.get(key));
    readAll([...asks, () => t.objectStore('machines').get(machine), ...(scope ? [() => generations.get(scope)] : [])], ([all, purge, url, drop, entry, scoped]) => {
      const count = (value: unknown) => (value as number | undefined) ?? 0;
      then({ all: count(all), purge: count(purge), url: count(url), scope: count(scoped), drop: count(drop) }, entry as SnapshotMachine | undefined);
    });
  }

  #bump(t: IDBTransaction, key: GenerationKey): void {
    const generations = t.objectStore('generations');
    const reading = generations.get(key);
    reading.onsuccess = () => { generations.put(((reading.result as number | undefined) ?? 0) + 1, key); };
  }

  #deleteMachine(t: IDBTransaction, machine: string): void {
    const range = IDBKeyRange.bound([machine], [machine, []]);
    this.#bump(t, purgeKey(machine));
    t.objectStore('machines').delete(machine);
    t.objectStore('meta').delete(range);
    t.objectStore('data').delete(range);
    t.objectStore('generations').delete(dropRange(machine));
  }

  machine(machine: string) { return this.#read<SnapshotMachine | undefined>('machines', store => store.get(machine)); }
  machines() { return this.#read<SnapshotMachine[]>('machines', store => store.getAll()); }
  mark(machine: string, threadId: string, address: string | null) {
    return this.#write<SnapshotMark>(['machines', 'generations'], 'readonly', (t, answer) => {
      this.#now(t, machine, threadId, address, (now, entry) => answer({ ...now, address, keyId: entry?.id ?? null }));
    }, UNREADABLE);
  }
  addMachine(entry: SnapshotMachine, mark: SnapshotMark, threadId: string) {
    return this.#write<SnapshotMachine | undefined>(['machines', 'generations'], 'readwrite', (t, answer) => {
      this.#now(t, entry.machine, threadId, mark.address, (now, held) => {
        if (!unchanged(mark, now)) return;
        if (held) { answer(held); return; }
        // add, never put: should another window's key be there by now, nothing is replaced and the stored one is the answer.
        const adding = t.objectStore('machines').add(entry);
        adding.onsuccess = () => answer(entry);
        adding.onerror = event => {
          if (adding.error?.name !== 'ConstraintError') return;
          event.preventDefault(); // Keeps the transaction, which reads the winner instead.
          const reading = t.objectStore('machines').get(entry.machine) as IDBRequest<SnapshotMachine | undefined>;
          reading.onsuccess = () => { if (reading.result) answer(reading.result); };
        };
      });
    }, undefined);
  }
  metas() { return this.#read<SnapshotMeta[]>('meta', store => store.getAll()); }
  data(machine: string, threadId: string) { return this.#read<SnapshotData | undefined>('data', store => store.get([machine, threadId])); }
  put(meta: SnapshotMeta, data: SnapshotData, mark: SnapshotMark, keyId: string) {
    // One transaction over the generations, the key and the record: no other window's purge, drop or new key comes between the check and the write.
    return this.#write<boolean>(STORES, 'readwrite', (t, answer) => {
      this.#now(t, meta.machine, meta.threadId, mark.address, (now, entry) => {
        if (!unchanged(mark, now) || !entry || entry.id !== keyId) return;
        const aliased = withAddress(entry, mark.address);
        if (aliased) t.objectStore('machines').put(aliased);
        t.objectStore('meta').put(meta);
        t.objectStore('data').put(data, [meta.machine, meta.threadId]);
        answer(true);
      });
    }, false);
  }
  delete(machine: string, threadId: string, mark?: SnapshotMark) {
    return this.#write<boolean>(STORES, 'readwrite', (t, answer) => {
      const remove = () => {
        this.#bump(t, dropKey(machine, threadId));
        t.objectStore('meta').delete([machine, threadId]);
        t.objectStore('data').delete([machine, threadId]);
        answer(true);
      };
      if (mark) this.#now(t, machine, threadId, mark.address, now => { if (unchanged(mark, now)) remove(); });
      else remove();
    }, false);
  }
  deleteMachine(machine: string) {
    return this.#write<void>(STORES, 'readwrite', t => this.#deleteMachine(t, machine), undefined);
  }
  deleteUrl(url: string) {
    return this.#write<string[]>(STORES, 'readwrite', (t, answer) => {
      // Moved on even with no machine at the address yet: a first key being made for it is kept out.
      this.#bump(t, urlKey(url));
      const reading = t.objectStore('machines').getAll() as IDBRequest<SnapshotMachine[]>;
      reading.onsuccess = () => {
        const machines = reading.result.filter(entry => entry.urls.includes(url)).map(entry => entry.machine);
        for (const machine of machines) this.#deleteMachine(t, machine);
        answer(machines);
      };
    }, []);
  }
  deleteScope(scope: string) {
    return this.#write<void>(STORES, 'readwrite', t => {
      this.#bump(t, scopeKey(encodeURIComponent(scope)));
      const meta = t.objectStore('meta');
      const reading = meta.getAll() as IDBRequest<SnapshotMeta[]>;
      reading.onsuccess = () => {
        const data = t.objectStore('data');
        for (const { machine, threadId } of revokedRows(reading.result, scope)) {
          this.#bump(t, dropKey(machine, threadId));
          const key = [machine, threadId];
          meta.delete(key);
          data.delete(key);
        }
      };
    }, undefined);
  }
  clear() {
    return this.#write<void>(STORES, 'readwrite', t => {
      this.#bump(t, allKey());
      for (const store of ['machines', 'meta', 'data'] as const) t.objectStore(store).clear();
      t.objectStore('generations').delete(dropRange());
    }, undefined);
  }
}

/** Why a thread is never written: incognito or below an incognito conversation, or its page holds a secret card. */
function snapshotAllowed(thread: Pick<Thread, 'incognito' | 'incognitoParent' | 'messages'>): boolean {
  if (thread.incognito || thread.incognitoParent) return false;
  return !thread.messages.some(message => message.parts.some(part => part.type === 'secret_request'));
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

/** Bytes for WebCrypto, typed as the plain ArrayBuffer view it takes. */
const bytes = (text: string) => encoder.encode(text) as Uint8Array<ArrayBuffer>;
const through = (data: BufferSource, by: CompressionStream | DecompressionStream) => new Response(new Response(data).body!.pipeThrough(by)).arrayBuffer();
/** The same fields again on each of thousands of rows take a tenth of the device once packed. Safari before 16.4 keeps the text itself. */
const pack = (plain: Uint8Array<ArrayBuffer>) => typeof CompressionStream === 'undefined' ? plain : through(plain, new CompressionStream('gzip'));
/** What `pack` was given: gzip starts with a byte no JSON does. */
const unpack = (kept: ArrayBuffer) => new Uint8Array(kept)[0] === 0x1f ? through(kept, new DecompressionStream('gzip')) : kept;

export interface SnapshotOptions {
  db: SnapshotDb;
  subtle: SubtleCrypto;
  now?: () => number;
  /** Where this page tells its other windows of a purge, and hears theirs, so they let their waiting writes go early; none by default. */
  channel?: BroadcastChannel | null;
}

/** What a purge tells the other windows. */
export interface PurgeNotice { machines: string[]; urls: string[]; all: boolean; scope?: string }

/** A key this page holds. */
interface HeldKey { id: string; key: CryptoKey }

const CHANNEL = 'boite-thread-snapshots-v1';

/**
 * The snapshots of every machine on this device. Every method answers rather
 * than throws: a storage or crypto failure only means a thread loads cold.
 */
export class ThreadSnapshots {
  readonly #db: SnapshotDb;
  readonly #subtle: SubtleCrypto;
  readonly #now: () => number;
  /** Which threads have a record, read once; until then no thread is read (`mayHold`). */
  #index: Promise<Map<string, Set<string>>> | null = null;
  #known: Map<string, Set<string>> | null = null;
  /** This page's writes and deletes run one after the other, so eviction counts what is there. */
  #queue: Promise<unknown> = Promise.resolve();
  /** The keys this page read; a write uses one only when it is the key its mark names. */
  readonly #keys = new Map<string, Promise<HeldKey>>();
  readonly #channel: BroadcastChannel | null;
  readonly #listeners = new Set<(notice: PurgeNotice) => void>();

  constructor(options: SnapshotOptions) {
    this.#db = options.db;
    this.#subtle = options.subtle;
    this.#now = options.now ?? Date.now;
    this.#channel = options.channel ?? null;
    this.#channel?.addEventListener('message', (event: MessageEvent<Partial<PurgeNotice>>) => {
      const notice = event.data;
      if (!notice || typeof notice !== 'object') return;
      const strings = (list: unknown) => Array.isArray(list) ? list.filter((item): item is string => typeof item === 'string') : [];
      this.#purged({ machines: strings(notice.machines), urls: strings(notice.urls), all: notice.all === true, scope: typeof notice.scope === 'string' ? notice.scope : undefined });
    });
  }

  /** Stops hearing other windows. */
  close(): void { this.#channel?.close(); }

  /** Hears of every purge, this page's or another window's: the waiting writes it concerns may go. */
  onPurge(listener: (notice: PurgeNotice) => void): () => void {
    this.#listeners.add(listener);
    return () => { this.#listeners.delete(listener); };
  }

  /** Forgets what this page held of a purge, and says so. */
  #purged(notice: PurgeNotice): void {
    if (notice.all) { this.#keys.clear(); this.#known?.clear(); }
    for (const machine of notice.machines) { this.#keys.delete(machine); this.#known?.delete(machine); }
    if (notice.scope !== undefined && this.#known) {
      for (const ids of this.#known.values()) for (const id of ids) if (inScope(id, notice.scope)) ids.delete(id);
    }
    for (const listener of [...this.#listeners]) listener(notice);
  }

  /**
   * This window hears of a purge at once, before the deletion: what it shows goes now. The other windows hear once
   * `deletion` committed, so one still working out what it reads finds the records gone or hears after it read them.
   */
  #told(notice: PurgeNotice, deletion: () => Promise<unknown>): Promise<void> {
    this.#purged(notice);
    return this.#serial(deletion).then(() => this.#announce(notice)).catch(() => undefined);
  }

  #announce(notice: PurgeNotice): void {
    try { this.#channel?.postMessage(notice); } catch { /* A closed channel: the generations still hold. */ }
  }

  #serial<T>(task: () => Promise<T>): Promise<T> {
    const next = this.#queue.then(task, task);
    this.#queue = next.catch(() => undefined);
    return next;
  }

  #loadIndex(): Promise<Map<string, Set<string>>> {
    return this.#index ??= this.#db.metas().then(metas => {
      const index = new Map<string, Set<string>>();
      for (const meta of metas) {
        let threads = index.get(meta.machine);
        if (!threads) index.set(meta.machine, threads = new Set());
        threads.add(meta.threadId);
      }
      this.#known = index;
      return index;
    }, () => {
      this.#known = new Map();
      return this.#known;
    });
  }

  #noteIndex(machine: string, threadId: string, present: boolean): void {
    const known = this.#known;
    if (!known) return;
    let threads = known.get(machine);
    if (present) {
      if (!threads) known.set(machine, threads = new Set());
      threads.add(threadId);
    } else threads?.delete(threadId);
  }

  /**
   * Where a write of `threadId`, reaching the machine at `url`, asked now starts from: read before the page
   * is taken, so that a purge or a drop after this point keeps it out. Read
   * behind this page's drops and purges already asked, which come before it.
   */
  mark(machine: string, threadId: string, url: string | null = null): Promise<SnapshotMark> {
    return this.#serial(() => this.#db.mark(machine, threadId, url)).catch(() => UNREADABLE);
  }

  /** Starts reading which threads have a record, so that `mayHold` knows by the first open. */
  warm(): void { void this.#loadIndex(); }

  /**
   * True only when the index is read and holds a record of `threadId`: any
   * other open skips the read and goes as without snapshots. An index not read
   * yet, the database still opening or one that never answers (a broken or
   * stubbed IndexedDB), never holds an open back.
   */
  mayHold(machine: string, threadId: string): boolean {
    if (!this.#known) { this.warm(); return false; }
    return this.#known.get(machine)?.has(threadId) ?? false;
  }

  /**
   * The machine's key: the one `mark` names, or for a write whose machine had
   * none, the one stored since or one made now, non-extractable, unless a
   * purge, or a revocation or drop of the record the mark was read for, came since. Without a
   * mark (a read), whichever is held, or with `stored` the one read from the
   * database again. The address a write reaches it at is recorded by the write itself (`put`).
   */
  async #key(machine: string, threadId: string, mark: SnapshotMark | null, stored = false): Promise<HeldKey | undefined> {
    const cached = stored ? undefined : await this.#keys.get(machine)?.catch(() => undefined);
    let held = cached && (!mark || cached.id === mark.keyId) ? cached : undefined;
    if (!held) {
      const entry = await this.#db.machine(machine);
      // A key made since a mark that found none is fine: the commit checks no purge came since.
      let kept = entry && (!mark || mark.keyId === null || entry.id === mark.keyId) ? entry : undefined;
      if (!entry && mark?.keyId === null) {
        const key = this.#db.keyBytes ? crypto.getRandomValues(new Uint8Array(32))
          : await this.#subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
        // Another window may make this machine's first key at the same time: the one stored first is everyone's.
        // With no address yet: the mark's goes on with the first record put (`put`), so a write that never lands maps none.
        const made = { machine, id: crypto.randomUUID(), key, urls: [] };
        // Should the add fail, another window's key being stored first, the stored one is read back: the commit still checks the mark.
        kept = await this.#db.addMachine(made, mark, threadId).catch(() => this.#db.machine(machine));
      }
      if (!kept) return undefined;
      held = { id: kept.id, key: ArrayBuffer.isView(kept.key) ? await this.#subtle.importKey('raw', kept.key, 'AES-GCM', false, ['encrypt', 'decrypt']) : kept.key };
      this.#keys.set(machine, Promise.resolve(held));
    }
    return held;
  }

  /**
   * Keeps `thread` as `machine`'s most recently opened, unless it may not be
   * kept or is over `SNAPSHOT_BYTES`; then drops the oldest records until the
   * bounds hold. Answers whether it was kept. A thread that may not be kept
   * loses any record it had. `mark` (`mark()`) is where the write was asked,
   * read before its page was taken: a purge of the machine or a drop of the
   * thread since, or another key, keeps it out.
   */
  write(machine: string, url: string | null, thread: Thread, after: MessageId | null, mark: Promise<SnapshotMark> = this.mark(machine, thread.id, url)): Promise<boolean> {
    return this.#write(machine, thread.id, mark, () => snapshotAllowed(thread) ? bytes(JSON.stringify({ thread, after })) : null, () => true);
  }

  /** A page prepared in idle slices uses the same encrypted record and generation checks. The mark carries the address. */
  writePrepared(machine: string, threadId: string, mark: Promise<SnapshotMark>, plain: Uint8Array<ArrayBuffer> | null, current: () => boolean): Promise<boolean> {
    return this.#write(machine, threadId, mark, () => plain, current);
  }

  markList(machine: string, scope: string, url: string): Promise<SnapshotMark> {
    return this.mark(machine, listKey(scope), url);
  }

  /** `list` whole, or the bytes `listPayload` made of it. */
  writeList(machine: string, scope: string, mark: Promise<SnapshotMark>, list: StartupList | Uint8Array<ArrayBuffer>, current: () => boolean): Promise<boolean> {
    return this.#write(machine, listKey(scope), mark, () => ArrayBuffer.isView(list) ? list : bytes(JSON.stringify(list)), current, STARTUP_LIST_BYTES);
  }

  #write(machine: string, threadId: string, mark: Promise<SnapshotMark>, prepare: () => Uint8Array<ArrayBuffer> | null, current: () => boolean, maxBytes = SNAPSHOT_BYTES): Promise<boolean> {
    return this.#serial(async () => {
      try {
        const marked = await mark;
        if (!current()) return false;
        const plain = prepare();
        if (!plain || plain.byteLength > maxBytes) { await this.#drop(machine, threadId, marked); return false; }
        const held = await this.#key(machine, threadId, marked);
        if (!held || !current()) return false;
        const iv = crypto.getRandomValues(new Uint8Array(12));
        const data = await this.#subtle.encrypt({ name: 'AES-GCM', iv, additionalData: bytes(recordKey(machine, threadId)) }, held.key, await pack(plain));
        await this.#loadIndex();
        if (!current()) return false;
        if (!await this.#db.put({ machine, threadId, bytes: data.byteLength, openedAt: this.#now() }, { iv, data }, marked, held.id)) {
          // A purge, a drop or another key came first, maybe from another window: what this page held of the key may be stale.
          this.#keys.delete(machine);
          return false;
        }
        this.#noteIndex(machine, threadId, true);
        await this.#evict(machine, threadId);
        return true;
      } catch {
        return false;
      }
    });
  }

  async #evict(machine: string, newest: string): Promise<void> {
    const list = newest.startsWith(LIST_PREFIX);
    const metas = (await this.#db.metas()).filter(meta => isList(meta) === list).sort((a, b) => a.openedAt - b.openedAt);
    const gone = new Set<SnapshotMeta>();
    const mine = metas.filter(meta => meta.machine === machine);
    // Never the record just written, even should a clock stepped back date it before the others.
    const older = mine.filter(meta => meta.threadId !== newest);
    if (!list) for (const meta of older.slice(0, Math.max(0, mine.length - SNAPSHOT_THREADS))) gone.add(meta);
    let total = metas.reduce((sum, meta) => sum + (gone.has(meta) ? 0 : meta.bytes), 0);
    for (const meta of metas) {
      if (total <= (list ? STARTUP_LIST_TOTAL : SNAPSHOT_TOTAL)) break;
      if (gone.has(meta) || (meta.machine === machine && meta.threadId === newest)) continue;
      gone.add(meta);
      total -= meta.bytes;
    }
    for (const meta of gone) await this.#drop(meta.machine, meta.threadId);
  }

  async #drop(machine: string, threadId: string, mark?: SnapshotMark): Promise<void> {
    if (await this.#db.delete(machine, threadId, mark)) this.#noteIndex(machine, threadId, false);
  }

  /**
   * The snapshot of `threadId`, decrypted. A record that does not decrypt or
   * parse with the key held here is tried once more with the key stored now,
   * which another window may have made since; failing again, it is dropped.
   */
  read(machine: string, threadId: string, scope?: string): Promise<ThreadSnapshot | undefined> {
    const key = transcriptKey(threadId, scope);
    // A page an earlier build kept of an incognito conversation, or of one below it, is not shown: it is dropped.
    return this.#read<ThreadSnapshot>(machine, key, parsed =>
      parsed?.thread?.id === threadId && Array.isArray(parsed.thread.messages) && !parsed.thread.incognito && !parsed.thread.incognitoParent);
  }

  /** The authenticated endpoint can locate its record before hello reports a core id. */
  async readList(scope: string, expectedCore?: string): Promise<{ machine: string; list: StartupList } | undefined> {
    try {
      const key = listKey(scope);
      const metas = (await this.#db.metas()).filter(meta => meta.threadId === key && (expectedCore === undefined || meta.machine === expectedCore));
      // If the same address and credential ever named two cores, wait for hello.
      if (metas.length !== 1) return undefined;
      const machine = metas[0]!.machine;
      const list = await this.#read<StartupList>(machine, key, parsed =>
        (parsed?.principal === 'owner' || parsed?.principal === 'session') &&
        Array.isArray(parsed.projects) && Array.isArray(parsed.threads) && Array.isArray(parsed.collapsed) &&
        (parsed.open === null || typeof parsed.open === 'string'));
      // Agents a copy cannot draw cost it only its chips: the conversations still open from it.
      if (list && !keptAgents(list.agents)) delete list.agents;
      if (list && !rowsWith(list.categories, 'id', 'name')) delete list.categories;
      return list && { machine, list };
    } catch {
      return undefined;
    }
  }

  async #read<T>(machine: string, threadId: string, valid: (parsed: T) => boolean): Promise<T | undefined> {
    try {
      const mark = await this.#db.mark(machine, threadId, null);
      if (!mark.keyId) return undefined;
      const record = await this.#db.data(machine, threadId);
      if (!record) { this.#noteIndex(machine, threadId, false); return undefined; }
      const open = async (key: CryptoKey): Promise<T | undefined> => {
        try {
          const plain = await this.#subtle.decrypt({ name: 'AES-GCM', iv: record.iv as Uint8Array<ArrayBuffer>, additionalData: bytes(recordKey(machine, threadId)) }, key, record.data);
          const parsed = JSON.parse(decoder.decode(await unpack(plain))) as T;
          return valid(parsed) ? parsed : undefined;
        } catch {
          return undefined;
        }
      };
      const held = await this.#key(machine, threadId, null);
      let parsed = held && await open(held.key);
      if (!parsed) {
        // The key held here may be stale: another window may have purged the machine and written under a new one.
        this.#keys.delete(machine);
        const stored = await this.#key(machine, threadId, null, true);
        if (stored && stored.id !== held?.id) parsed = await open(stored.key);
      }
      const now = await this.#db.mark(machine, threadId, null);
      if (!unchanged(mark, now) || mark.keyId !== now.keyId) return undefined;
      if (!parsed) await this.#serial(() => this.#drop(machine, threadId, mark));
      return parsed;
    } catch {
      return undefined;
    }
  }

  /**
   * Forgets one thread's record: the core refused its cursor, or the thread
   * changed under it. Always in the database, and its drop generation keeps
   * out any write of it asked before, in this window or another.
   */
  drop(machine: string, threadId: string): Promise<void> {
    return this.#serial(() => this.#drop(machine, threadId)).catch(() => undefined);
  }

  /** The single machine this credential cached, at whatever address. */
  async machineForScope(scope: string): Promise<string | undefined> {
    try {
      const machines = new Set((await this.#db.metas()).filter(meta => inScope(meta.threadId, scope)).map(meta => meta.machine));
      return machines.size === 1 ? [...machines][0] : undefined;
    } catch {
      return undefined;
    }
  }

  /** Forgets a machine: its key and every record of it. */
  purgeMachine(machine: string): Promise<void> {
    return this.#told({ machines: [machine], urls: [], all: false }, () => this.#db.deleteMachine(machine));
  }

  /** Forgets every machine this device reached at `url`: which ones, this window learns with the others, once they are gone. */
  purgeUrl(url: string): Promise<void> {
    const notice: PurgeNotice = { machines: [], urls: [url], all: false };
    return this.#told(notice, async () => {
      notice.machines = await this.#db.deleteUrl(url);
      if (notice.machines.length) this.#purged({ ...notice, urls: [] });
    });
  }

  /** A rejected credential cannot evict other credentials of the same machine. */
  purgeScope(scope: string): Promise<void> {
    return this.#told({ machines: [], urls: [], all: false, scope }, () => this.#db.deleteScope(scope));
  }

  /** Forgets everything on this device. */
  purgeAll(): Promise<void> {
    return this.#told({ machines: [], urls: [], all: true }, () => this.#db.clear());
  }
}

let shared: ThreadSnapshots | null | undefined;

/** The page's snapshots, or null where IndexedDB or WebCrypto is missing, and in unit tests unless one sets them. */
export function threadSnapshots(): ThreadSnapshots | null {
  if (shared !== undefined) return shared;
  const subtle = globalThis.crypto?.subtle;
  shared = typeof indexedDB === 'undefined' || !subtle || import.meta.env.MODE === 'test' ? null
    : new ThreadSnapshots({ db: new IndexedSnapshotDb(macShell()), subtle, channel: typeof BroadcastChannel === 'function' ? new BroadcastChannel(CHANNEL) : null });
  return shared;
}

/** Tests put their own snapshots in place, or none. */
export function setThreadSnapshots(snapshots: ThreadSnapshots | null | undefined): void {
  shared = snapshots;
}
