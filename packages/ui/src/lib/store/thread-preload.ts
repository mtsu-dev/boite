/*
 * The page `open()` asks for, and the presses that ask for it ahead of their
 * click (`lib/press-preload.ts`).
 *
 * A press sends what the open would send, built by the same `askPage`, with
 * the subscription and without the open's other effects: a core with bundled
 * snapshots attaches the subscription and includes pending requests. The press
 * neither leaves the previous thread nor marks anything read. The open that
 * follows claims the press and does those itself. Until the page is on
 * screen, events patch it like the open thread (`Threads.threadSnapshots`).
 *
 * Before any press, a ready machine reads its first sidebar threads ahead once
 * the page is idle (`IdlePreloads`): their first page goes into the reading
 * cache, so a click on one paints it at once, like a thread visited before.
 */

import { INITIAL_MESSAGE_PAGE, INITIAL_PAGE_BYTES, MESSAGE_PAGE_MAX, READING_PAGE_BYTES, type MessageId, type ProjectId, type RpcParams, type Thread, type ThreadId, type ThreadSnapshot } from '@boite/contracts';
import { wasDropped, type Client } from '../client';
import { wasClosed } from '../rpc-error';
import { onBotsPage } from '../experiments.svelte';
import { whenIdle } from '../idle';
import { sameValue } from '../plain-data';
import { readingCacheBytes, type ReadingCache } from '../reading-cache';
import { compareRecent } from '../thread-order';
import { lastIndexById, mergeResumed, snapshotResume } from '../thread-rows';
import type { StoreContext } from './context';
import type { Glance } from './glances.svelte';
import { lightPage, setMessagesAfter, type ReadingPosition } from './reading-pages.svelte';

/** Read-ahead on every machine yields to a deliberate press. */
export const idlePreloadWakeups = new Set<() => void>();
let presses = 0;

function pauseForPress(): () => void {
  presses++;
  for (const wake of idlePreloadWakeups) wake();
  let stopped = false;
  return () => {
    if (stopped) return;
    stopped = true;
    presses--;
    for (const wake of idlePreloadWakeups) wake();
  };
}

/** What `open()` sends for a thread: the page and, before bundled snapshots, the subscription. */
export interface PageAsk {
  subscribed: Promise<unknown> | null;
  fetched: Promise<ThreadSnapshot>;
  /** The reader's message the page is centred on, when it is. */
  around: MessageId | undefined;
  /** The first message the requested proof can certify. */
  proofFirst: MessageId | undefined;
}

/** A press waiting for its click, or claimed by the open it became. */
export interface Preload extends PageAsk {
  threadId: ThreadId;
  client: Client;
  held: Thread | undefined;
  thread: ThreadSnapshot | null;
  /** The base used by the network request, including an inherited idle page. */
  base: Thread | undefined;
  snapshot: { page?: Thread; read: Promise<Thread | undefined> } | undefined;
  /** An in-flight idle read-ahead page that can paint immediately while the subscription/revalidation finishes. */
  idlePreview?: Promise<Thread | undefined>;
  progress: Opener['loadingBytes'];
  permissionRead?: ReturnType<StoreContext['requests']['permissionRead']>;
  questionRead?: ReturnType<StoreContext['requests']['questionRead']>;
  clientGeneration: number;
  resumeIdle: () => void;
  /** Its subscribe or page was refused: the open asks again rather than inherit the failure. */
  failed: boolean;
  summaryRead: ReturnType<StoreContext['threadReads']['begin']>;
  holders: number;
  started: boolean;
}

/** What a press reads of the thread store. */
export interface Opener {
  readonly subscribedThreadId: ThreadId | null;
  readonly openThread: Thread | null;
  readonly openTarget: ThreadId | null;
  readonly readingThreads: { get(threadId: string): Thread | undefined };
  readonly readingPositions: Map<string, ReadingPosition>;
  loadingThreadId: ThreadId | null;
  loadingBytes: { threadId: ThreadId; received: number; total: number } | null;
}

/**
 * A long thread left away from its end opens where the reader was: the page
 * around the message at the top of their view, not the last one. Only for a
 * thread with no page held; the device's snapshot (the last page) yields to it.
 */
export function readingAround(ctx: StoreContext, opener: Pick<Opener, 'readingPositions'>, threadId: ThreadId): MessageId | undefined {
  if (!ctx.store.core?.features?.readingPages) return undefined;
  const saved = opener.readingPositions.get(threadId);
  if (saved && !saved.pinned && saved.anchor) return saved.anchor.id;
  // A press can preload the page before open() saves the boundary.
  return saved?.firstUnreadMessageId ?? ctx.threads.rowOf(threadId)?.firstUnreadMessageId;
}

/**
 * The page `threadId` opens on: a recent visit asks only for what it cannot
 * vouch for, a long thread left away from its end opens around the reader's
 * message, any other reads its last screen.
 */
function pageRequest(ctx: StoreContext, opener: Opener, threadId: ThreadId, held: Thread | undefined, anchor?: MessageId): { params: RpcParams<'threads.get'>; around: MessageId | undefined } {
  // A thread already in hand, open or among the recent ones, asks only for
  // what it cannot vouch for: a reconnect on a long conversation used to
  // download its last 120 messages again for the two that were new.
  const features = ctx.store.core?.features;
  const around = anchor ?? (!held || features?.threadPrefixProofs ? readingAround(ctx, opener, threadId) : undefined);
  // A speculative last page can be newer than the first unread reply. A
  // successful tail resume would skip the requested page in that case.
  const base = around && held && !held.messages.some(message => message.id === around) ? undefined : held;
  const resume = snapshotResume(threadId, base, features?.threadPrefixProofs === true, true);
  // A page holds about one screen; the rest comes as the reader scrolls. A resume tail is never cut.
  const { sync, ...target } = resume;
  const limit = target.after ? MESSAGE_PAGE_MAX : Math.min(MESSAGE_PAGE_MAX, Math.max(INITIAL_MESSAGE_PAGE, held?.messages.length ?? 0));
  return { params: { ...target, ...(features?.threadSnapshots ? { sync } : {}), limit, maxBytes: INITIAL_PAGE_BYTES, ...lightPage(ctx), ...(around ? { around } : {}) }, around };
}

/**
 * The page and subscription for `threadId` (`pageRequest`), and with a
 * bundled core the subscription in the same call with `open`. `current` says
 * whether the loading view may still count the page in.
 */
export function askPage(ctx: StoreContext, opener: Opener, client: Client, threadId: ThreadId, held: Thread | undefined, open: { previous?: ThreadId; requests?: boolean; markRead?: boolean }, current: () => boolean, progress?: (value: NonNullable<Opener['loadingBytes']>) => void, anchor?: MessageId): PageAsk {
  const features = ctx.store.core?.features;
  const bundled = features?.threadSnapshots === true;
  const channels = ctx.streams.params(threadId);
  const subscribed = bundled ? null : client.call('threads.subscribe', { threadId, ...channels });
  const { params, around } = pageRequest(ctx, opener, threadId, held, anchor);
  const fetched = client.call('threads.get', { ...params,
    ...(bundled ? { open, ...channels } : {})
  }, held || !features?.chunkedAnswers ? {} : {
    // The loading view counts the page in as the core slices it.
    onProgress: (received, total) => {
      const value = { threadId, received, total };
      progress?.(value);
      if (current() && opener.loadingThreadId === threadId) opener.loadingBytes = value;
    }
  });
  // Where the page sits, noted as it lands, whichever open or press ends up using it.
  void fetched.then((thread) => { if (current()) ctx.positions.note(threadId, thread.messages, thread.messageOffset); }, () => undefined);
  const proofFirst = features?.threadPrefixProofs && params.sync !== true ? params.sync?.prefix?.first : undefined;
  return { subscribed, fetched, around, proofFirst };
}

/** Publish what the snapshot already replaced without losing the reader's surrounding window. */
function showCheckedWindow(held: Thread, fresh: Thread, older: number, newer: number): void {
  delete held.messagesSync;
  const end = held.messages.length - newer;
  if (end - older !== fresh.messages.length) held.messages.splice(older, end - older, ...fresh.messages);
  for (const [index, message] of fresh.messages.entries()) {
    const at = older + index;
    if (!sameValue(held.messages[at], message)) held.messages[at] = message;
    // Live events see one copy of the row shared by the displayed and repairing windows.
    fresh.messages[index] = held.messages[at]!;
  }
  const turns = new Map(fresh.turns.map(turn => [turn.id, turn]));
  for (let index = held.turns.length - 1; index >= 0 && turns.size; index--) {
    const previous = held.turns[index]!;
    const turn = turns.get(previous.id);
    if (!turn) continue;
    turns.delete(turn.id);
    if (!sameValue(previous, turn)) held.turns[index] = turn;
  }
  if (turns.size) held.turns.push(...turns.values());
  if (!older) held.messagesBefore = fresh.messagesBefore;
  if (!newer) setMessagesAfter(held, fresh.messagesAfter);
}

/** Re-read the held window beyond the snapshot, within the normal count and byte bounds of each page. */
function refreshHeldWindow(ctx: StoreContext, client: Client, held: Thread, fresh: Thread, current: () => boolean, changed: boolean): Promise<void> | undefined {
  const first = fresh.messages[0]?.id;
  const last = fresh.messages.at(-1)?.id;
  const older = first === undefined || fresh.messagesBefore === null ? 0 : Math.max(0, lastIndexById(held.messages, first));
  const lastIndex = last === undefined || !fresh.messagesAfter ? -1 : lastIndexById(held.messages, last);
  const newer = lastIndex < 0 ? 0 : held.messages.length - lastIndex - 1;
  if (older <= 0 && newer <= 0) return;

  const repair = (async () => {
    const turns = new Map<string, Thread['turns'][number]>();
    for (const direction of ['before', 'after'] as const) {
      const before = direction === 'before';
      let remaining = before ? older : newer;
      while (current() && remaining > 0) {
        const cursor = before ? fresh.messagesBefore : fresh.messagesAfter || null;
        if (cursor === null) break;
        const page = await client.call('messages.list', {
          threadId: fresh.id, [direction]: cursor, limit: Math.min(remaining, MESSAGE_PAGE_MAX),
          maxBytes: READING_PAGE_BYTES, ...lightPage(ctx),
        });
        if (!current() || page.messages.length === 0) break;
        ctx.positions.note(fresh.id, page.messages, page.offset);
        if (before) {
          fresh.messageOffset = page.offset ?? fresh.messageOffset;
          fresh.messages = [...page.messages, ...fresh.messages];
          fresh.messagesBefore = page.before;
        } else {
          fresh.messages.push(...page.messages);
          setMessagesAfter(fresh, page.after);
        }
        remaining -= page.messages.length;
        for (const turn of page.turns ?? []) if (!turns.has(turn.id)) turns.set(turn.id, turn);
      }
    }
    for (const turn of fresh.turns) turns.set(turn.id, turn);
    fresh.turns = [...turns.values()].sort((a, b) => a.queuedAt - b.queuedAt);
  })();
  if (changed) showCheckedWindow(held, fresh, older, newer);
  return repair;
}

/** Merge only the portion of a held window that the request certified. */
export function resumedPage(held: Thread, fresh: Thread, proofFirst: MessageId | undefined): void {
  const confirmedAt = proofFirst === undefined || proofFirst === held.messages[0]?.id ? 0 : lastIndexById(held.messages, proofFirst);
  if (confirmedAt > 0) {
    const messages = held.messages.slice(confirmedAt);
    const turns = new Set(messages.map(message => message.turnId));
    mergeResumed({ ...held, messages, turns: held.turns.filter(turn => turns.has(turn.id)), messagesBefore: proofFirst! }, fresh);
  } else mergeResumed(held, fresh);
}

export class ThreadPreloads {
  /** The press waiting for its click, at most one. */
  #waiting: Preload | null = null;
  /** The press an `open()` took over, patched by events until its page is on screen. */
  #claimed: Preload | null = null;
  /** The fresh portion of a window whose remaining pages are being checked. */
  #repairing: Thread | null = null;
  /** Releases a projection waiting for the cached view to paint. */
  #finishProjection: (() => void) | undefined;
  /** The first sidebar threads, read ahead once the machine is ready and the page idle. */
  readonly idle: IdlePreloads;

  constructor(
    private readonly ctx: StoreContext,
    private readonly opener: ReadAheadSource,
    private readonly unloaded: ReadonlySet<ThreadId>,
  ) {
    this.idle = new IdlePreloads(ctx, opener, threadId => this.#waiting?.threadId === threadId);
  }

  /** The loaded page already in memory for `threadId`; a bare row from an interrupted open is not one. */
  held(threadId: ThreadId): Thread | undefined {
    const page = this.opener.openThread?.id === threadId ? this.opener.openThread : this.opener.readingThreads.get(threadId);
    return page && page.messages.length === 0 && this.unloaded.has(threadId) ? undefined : page;
  }

  /** An optimistic agent visit wrapped the same cache page in its live proxy. */
  replaceHeld(threadId: ThreadId, held: Thread, shown: Thread): void {
    const waiting = this.#waiting;
    if (waiting?.threadId !== threadId || waiting.held !== held) return;
    waiting.held = shown;
    if (waiting.base === held) waiting.base = shown;
  }

  /**
   * Asks for `threadId`'s page and subscription now. Answers the release, for
   * a press that never becomes an open: it gives the subscription back unless
   * something came to hold it meanwhile. A newer press releases the older.
   */
  preload(threadId: ThreadId): () => void {
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    const waiting = this.#waiting;
    if (waiting && waiting.threadId === threadId && waiting.client === client && waiting.clientGeneration === clientGeneration && !waiting.failed) {
      waiting.holders += 1;
      let released = false;
      return () => {
        if (released) return;
        released = true;
        this.#release(waiting);
      };
    }
    this.#release(waiting, true);
    // The thread on screen is live already; a machine switched away from keeps
    // its last thread unsubscribed, and a press on it preloads like any other.
    if (!client || this.ctx.store.connection !== 'ready' || this.opener.subscribedThreadId === threadId) return () => {};
    const held = this.held(threadId);
    const summaryRead = this.ctx.threadReads.begin(threadId);
    const idlePage = held ? undefined : this.idle.page(threadId, client);
    const resumeIdle = pauseForPress();
    const snapshots = this.ctx.threads.snapshots;
    const snapshot: Preload['snapshot'] = !held && snapshots.mayHold(threadId) ? { read: snapshots.read(threadId) } : undefined;
    let made: Preload | undefined;
    const active = () => !!made && (this.#waiting === made || this.#claimed === made) && this.ctx.currentClient(client, clientGeneration);
    const request = (base: Thread | undefined) => askPage(this.ctx, this.opener, client, threadId, base, {}, active, value => {
      if (made) made.progress = value;
    });
    const ask: PageAsk = idlePage ? {
      subscribed: null, around: undefined, proofFirst: undefined,
      fetched: idlePage.then(base => {
        if (!made || !active()) throw new Error('Thread preload expired');
        made.started = true;
        const next = request(base);
        made.base = base;
        made.around = next.around;
        made.proofFirst = next.proofFirst;
        return next.subscribed ? Promise.all([next.subscribed, next.fetched]).then(([, page]) => page) : next.fetched;
      })
    } : request(held);
    made = { ...ask, threadId, client, clientGeneration, held, base: held, snapshot, idlePreview: idlePage, thread: null, progress: null, failed: false, summaryRead, holders: 1, started: !idlePage, resumeIdle };
    const entry = made;
    if (snapshot) void snapshot.read.then(page => { entry.snapshot!.page = page; });
    if (this.ctx.store.core?.features?.threadSnapshots) {
      entry.permissionRead = this.ctx.requests.permissionRead(client, threadId, () => ask.fetched.then(page => page.opened?.permissions ?? []));
      entry.questionRead = this.ctx.requests.questionRead(client, threadId, () => ask.fetched.then(page => page.opened?.questions ?? []));
      void entry.permissionRead.promise.catch(() => undefined);
      void entry.questionRead.promise.catch(() => undefined);
    }
    const failed = () => { entry.failed = true; };
    ask.subscribed?.catch(failed);
    this.#waiting = entry;
    void ask.fetched.then(thread => { entry.thread = thread; }, failed);
    let released = false;
    return () => {
      if (released) return;
      released = true;
      this.#release(entry);
    };
  }

  /** The waiting press on `threadId`, from this socket and the same visit, handed to the open asking for it. */
  claim(threadId: ThreadId, client: Client, held: Thread | undefined): Preload | null {
    const waiting = this.#waiting;
    if (!waiting || waiting.threadId !== threadId) { this.#release(waiting, true); return null; }
    this.#waiting = null;
    if (waiting.client !== client || waiting.clientGeneration !== this.ctx.clientGeneration || waiting.held !== held || waiting.failed) {
      this.giveBack(waiting);
      return null;
    }
    this.#claimed = waiting;
    return waiting;
  }

  /** The link dropped: a press read before it may predate the gap (a turn that ended meanwhile), so no click takes it over. */
  disconnected(): void {
    this.#release(this.#waiting, true);
  }

  /** The open showed the claimed page, or gave up on it: events stop patching it. */
  done(preload: Preload | null): void {
    if (!preload) return;
    if (this.#claimed === preload) this.#claimed = null;
    preload.resumeIdle();
  }

  stop(): void {
    this.#release(this.#waiting, true);
    const claimed = this.#claimed;
    this.done(claimed);
    claimed?.permissionRead?.cancel();
    claimed?.questionRead?.cancel();
  }

  /** Unsubscribes a press nobody opened, unless the thread is held by now. */
  giveBack(preload: Preload): void {
    preload.summaryRead.cancel();
    preload.permissionRead?.cancel();
    preload.questionRead?.cancel();
    preload.resumeIdle();
    const { threadId, client } = preload;
    void (preload.subscribed ?? preload.fetched).catch(() => undefined).then(() => {
      if (!preload.started || client !== this.ctx.client || this.holds(threadId) || this.opener.openTarget === threadId) return;
      if (this.ctx.delegation.delegationSubscribedThreadId === threadId) return;
      return client.call('threads.unsubscribe', { threadId });
    }).catch(() => undefined);
  }

  /** Whether this side keeps `threadId` subscribed: the open thread, or a press on its way to opening it. */
  holds(threadId: ThreadId): boolean {
    return this.opener.subscribedThreadId === threadId || this.#waiting?.threadId === threadId || this.#claimed?.threadId === threadId;
  }

  /** The thread a press waits on, which an open leaving another thread must not unsubscribe. */
  get waitingThreadId(): ThreadId | undefined {
    return this.#waiting?.threadId;
  }

  cancelRepair(): void {
    this.#repairing = null;
    this.#finishProjection?.();
  }

  /** The RPCs have finished. Only reconciling the repaired window waits for a paint. */
  #waitToProject(): Promise<void> | undefined {
    const doc = globalThis.document;
    if (typeof requestIdleCallback !== 'function' || doc?.visibilityState !== 'visible') return;
    return new Promise(resolve => {
      const finish = () => {
        if (this.#finishProjection !== finish) return;
        this.#finishProjection = undefined;
        clearTimeout(deadline);
        cancelIdle();
        doc.removeEventListener('visibilitychange', finish);
        resolve();
      };
      this.#finishProjection = finish;
      const deadline = setTimeout(finish, 100);
      const cancelIdle = whenIdle(finish, { timeout: 100 });
      doc.addEventListener('visibilitychange', finish);
    });
  }

  /** Reuse the certified part of a held window and read any remaining pages before displaying the answer. */
  revalidate(client: Client, fresh: Thread, held: Thread | undefined, deviceSnapshot: boolean, around: MessageId | undefined, proofFirst: MessageId | undefined, newest: () => boolean, paintHeld: boolean): Promise<boolean> | undefined {
    const { readingThreads, readingPositions } = this.opener;
    const prefixProofs = this.ctx.store.core?.features?.threadPrefixProofs === true;
    const changed = fresh.messagesUnchanged !== true;
    let replaced = false;
    if (fresh.messagesFrom !== undefined && held) {
      resumedPage(held, fresh, proofFirst);
    } else {
      const cached = deviceSnapshot || prefixProofs ? undefined : held ?? readingThreads.get(fresh.id);
      const ids = cached ? new Set(fresh.messages.map(message => message.id)) : undefined;
      const overlap = ids ? cached!.messages.findIndex(message => ids.has(message.id)) : -1;
      if (cached && overlap >= 0) {
        // Keep the loaded prefix before a legacy core's fresh, overlapping tail.
        fresh.messages = [...cached.messages.slice(0, overlap), ...fresh.messages];
        const turnIds = new Set(fresh.turns.map(turn => turn.id));
        fresh.turns = [...cached.turns.filter(turn => !turnIds.has(turn.id)), ...fresh.turns];
        fresh.messagesBefore = cached.messagesBefore;
      } else {
        readingThreads.forget(fresh.id);
        replaced = true;
      }
    }
    const place = () => {
      if (replaced && (!around || !fresh.messages.some(message => message.id === around))) {
        // Old heights and scroll offsets no longer apply. The unread reply
        // belongs to the new visit, independently of the page we replaced.
        const firstUnreadMessageId = readingPositions.get(fresh.id)?.firstUnreadMessageId;
        if (firstUnreadMessageId) readingPositions.set(fresh.id, { top: 0, pinned: true, heights: new Map(), firstUnreadMessageId });
        else readingPositions.delete(fresh.id);
      }
    };
    if (held && prefixProofs) {
      const mark = readingThreads.mark(fresh.id);
      const current = () => newest() && !mark.dropped;
      const repair = refreshHeldWindow(this.ctx, client, held, fresh, current, changed);
      if (repair) {
        this.#repairing = fresh;
        // The link went while the held pages were read: the window on screen stays whole, and the next connection reads it again.
        let cut = false;
        return repair.catch(error => {
          cut = (wasDropped(error) || wasClosed(error)) && this.ctx.store.connection !== 'ready';
          if (current() && !cut) this.ctx.fail(error);
        }).then(async () => {
          if (current() && paintHeld && !cut) await this.#waitToProject();
          if (cut || !current()) return false;
          place();
          return true;
        }).finally(() => {
          mark.release();
          if (this.#repairing === fresh) this.#repairing = null;
        });
      }
      mark.release();
    }
    place();
  }

  /** The pages presses loaded, which events patch beside the open thread. */
  pages(): (Thread | null | undefined)[] {
    const pages = [this.#waiting?.thread, this.#claimed?.thread];
    if (this.#repairing) pages.push(this.#repairing);
    return pages;
  }

  /** The page a press loaded for `threadId`, for the events that patch only the open thread. */
  thread(threadId: ThreadId): Thread | null {
    for (const page of this.pages()) if (page?.id === threadId) return page;
    return null;
  }

  #release(preload: Preload | null, force = false): void {
    if (!preload || this.#waiting !== preload) return;
    if (!force && --preload.holders > 0) return;
    this.#waiting = null;
    this.giveBack(preload);
  }
}

/** How many threads a ready machine reads ahead, and on a connection that asks to save data. */
const IDLE_PRELOADS = 4;
const IDLE_PRELOADS_SAVING_DATA = 1;
/** The mochis' conversations read after those: none on a connection that saves data. */
const IDLE_MOCHIS = 2;
/** Without requestIdleCallback, the wait before reading ahead; with it, the longest wait for an idle moment. */
export const IDLE_PRELOAD_WAIT_MS = 1000;

/** The threads to read ahead on this connection: one when it asks to save data (`navigator.connection.saveData`). */
function idlePreloadCount(mochis: boolean, nav: { connection?: { saveData?: boolean } } | undefined = globalThis.navigator as { connection?: { saveData?: boolean } } | undefined): number {
  const saving = nav?.connection?.saveData === true;
  if (mochis) return saving ? 0 : IDLE_MOCHIS;
  return saving ? IDLE_PRELOADS_SAVING_DATA : IDLE_PRELOADS;
}

/** Off under a driven browser and in unit tests, which count their own calls, unless a test asked for it. */
export function idlePreloadAllowed(): boolean {
  if (typeof window !== 'undefined' && window.__BOITE_IDLE_PRELOAD_TEST__ === true) return true;
  if (import.meta.env.MODE === 'test') return false;
  return globalThis.navigator?.webdriver !== true;
}

/** What the read-ahead reads of the thread store, beside what a press reads. */
export interface ReadAheadSource extends Opener {
  readonly readingThreads: ReadingCache;
  /** A project's conversations as its card lists them: no archived, incognito or helper thread. */
  glancesOf(projectId: ProjectId): readonly Glance[];
  readonly glances: { readonly all: readonly Glance[] };
}

/**
 * The first page of up to `IDLE_PRELOADS` threads, then of `IDLE_MOCHIS` of the
 * mochis', read ahead into the reading cache once the machine is ready and the
 * page idle, each in the sidebar's order.
 * The open thread, archived and incognito ones and those already held are
 * skipped. One read at a time, each after the previous answered, and none
 * while a thread opens or a turn streams in the open one: an open or a drop
 * drops the rest, and an answer that lands after it. So is an answer whose
 * thread left the reading cache while it was read (a delete, an archive, a
 * rewind, a truncation) or is no longer one to read ahead. A read is a plain
 * `threads.get` with no `open`: it subscribes nothing, and the open that
 * follows asks only for what came after the page, as for any visit.
 */
export class IdlePreloads {
  /** The client the reads below went to; a drop or another client starts over. */
  #client: Client | null = null;
  /** The threads asked since the machine was ready, answered or refused, and whether each is a mochi's. */
  readonly #asked = new Map<ThreadId, boolean>();
  #pauses = 0;
  #cancelIdle: (() => void) | null = null;
  /** The reads in progress; another value cancels them and drops their answer. */
  #run: object | null = null;
  #flight: { threadId: ThreadId; client: Client; page: Promise<Thread | undefined> } | null = null;

  /** `pressed` says a press waits on the thread: its page is on its way already. */
  constructor(private readonly ctx: StoreContext, private readonly source: ReadAheadSource, private readonly pressed: (threadId: ThreadId) => boolean) {}

  /** The threads read so far since the machine was ready. */
  get asked(): readonly ThreadId[] { return [...this.#asked.keys()]; }

  /** A press can use the pending page as the base for its subscribed read. */
  page(threadId: ThreadId, client: Client): Promise<Thread | undefined> | undefined {
    const flight = this.#flight;
    return flight?.threadId === threadId && flight.client === client ? flight.page : undefined;
  }

  /** Looks at the machine again: starts the reads when it may, stops them when it must. */
  poke(): void {
    if (!idlePreloadAllowed()) return;
    const client = this.ctx.client;
    const ready = client !== null && this.ctx.store.connection === 'ready';
    if (!ready || client !== this.#client) {
      this.#cancel();
      this.#asked.clear();
      this.#client = ready ? client : null;
      if (!ready) return;
    }
    if (this.#held()) { this.#cancel(); return; }
    if (this.#run || this.#flight?.client === client || this.#cancelIdle || !this.#next()) return;
    this.#cancelIdle = whenIdle(() => { this.#cancelIdle = null; void this.#read(); }, { timeout: IDLE_PRELOAD_WAIT_MS, fallback: IDLE_PRELOAD_WAIT_MS });
  }

  /** An open holds the reads back until the returned resume: what was left waits for the next idle moment. */
  pause(): () => void {
    this.#pauses++;
    this.#cancel();
    let resumed = false;
    return () => {
      if (resumed) return;
      resumed = true;
      this.#pauses--;
      this.poke();
    };
  }

  /** The store lets this machine go. */
  stop(): void {
    this.#cancel();
    this.#asked.clear();
    this.#client = null;
    this.#flight = null;
  }

  /** An open on its way, or a turn running in the open thread, its answer streaming in. */
  #held(): boolean {
    return globalThis.document?.hidden === true || presses > 0 || this.#pauses > 0 || this.source.loadingThreadId !== null || this.source.openThread?.status === 'running';
  }

  /** This machine's conversations as Recent lists them, or those of its mochis. */
  #listed(mochis: boolean): Glance[] {
    const { source } = this;
    if (mochis) return source.glances.all.filter(glance => glance.agentSessionId !== null && onBotsPage(glance.row) && !glance.archived && !glance.incognito);
    return this.ctx.store.projects.filter(project => project.archived !== true).flatMap(project => source.glancesOf(project.id));
  }

  #cancel(): void {
    this.#cancelIdle?.();
    this.#cancelIdle = null;
    this.#run = null;
  }

  #wanted(row: Glance): boolean {
    const id = row.id;
    const { source } = this;
    return !this.#asked.has(id) && !source.readingThreads.has(id)
      && source.openThread?.id !== id && source.subscribedThreadId !== id && source.openTarget !== id && !this.pressed(id);
  }

  /** The first one still to read in Recent's order (`compareRecent`), pins, then the latest message: a conversation, else a mochi's. */
  #next(): Glance | undefined {
    for (const mochis of [false, true]) {
      if ([...this.#asked.values()].filter(asked => asked === mochis).length >= idlePreloadCount(mochis)) continue;
      const next = this.#listed(mochis).reduce<Glance | undefined>((first, row) => this.#wanted(row) && (!first || compareRecent(row, first) < 0) ? row : first, undefined);
      if (next) return next;
    }
    return undefined;
  }

  async #read(): Promise<void> {
    const client = this.#client;
    if (!client || this.#run || this.#held()) return;
    const run = {};
    this.#run = run;
    const current = () => this.#run === run && this.ctx.client === client && this.ctx.store.connection === 'ready';
    try {
      while (current() && !this.#held()) {
        const row = this.#next();
        if (!row) return;
        const threadId = row.id;
        this.#asked.set(threadId, row.agentSessionId !== null);
        const { params } = pageRequest(this.ctx, this.source, threadId, undefined);
        const mark = this.source.readingThreads.mark(threadId);
        const generation = this.ctx.clientGeneration;
        const page = client.call('threads.get', { ...params, ...(this.ctx.store.core?.features?.threadSnapshots ? { sync: true as const } : {}) }).then(({ opened: _opened, ...thread }) =>
          this.ctx.currentClient(client, generation) && !mark.dropped && this.#keepable(threadId) ? thread : undefined,
        () => undefined).finally(mark.release);
        const flight = { threadId, client, page };
        this.#flight = flight;
        const thread = await page;
        if (this.#flight === flight) this.#flight = null;
        if (!current()) {
          // Cancelled: the thread may be read on the next idle moment.
          if (this.#client === client) this.#asked.delete(threadId);
          return;
        }
        if (!thread) continue;
        this.ctx.positions.note(threadId, thread.messages, thread.messageOffset);
        this.#keep(threadId, thread);
      }
    } finally {
      if (this.#run === run) this.#run = null;
      else if (this.#client === client) this.poke();
    }
  }

  /** Whether this row is still one to read ahead. */
  #keepable(threadId: ThreadId): boolean {
    return [false, true].some(mochis => this.#listed(mochis).some(({ id }) => id === threadId));
  }

  /** Into the reading cache, unless the thread came in meanwhile another way. */
  #keep(threadId: ThreadId, thread: Thread): void {
    const { source } = this;
    if (source.readingThreads.has(threadId) || source.openThread?.id === threadId || source.openTarget === threadId || this.pressed(threadId)) return;
    source.readingThreads.prefill(threadId, thread, readingCacheBytes(thread.messages));
  }
}
