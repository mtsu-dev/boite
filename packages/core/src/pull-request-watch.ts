import { pullRequestAddress, WATCH_DONE_HINT, type PullRequestWatch, type PullRequestWatchSeen, type ThreadId } from '@boite/contracts';
import type { PrTriggerTransition } from './agents/triggers.ts';
import type { Core } from './core.ts';
import { messageOf, refused } from './errors.ts';
import {
  CLOSER_QUERY, CONTEXT_PAGE_QUERY, DETAIL_QUERY, FINGERPRINT_QUERY, REMARK_PAGES, evaluate, initialMemory, mergeChanges, mergeWatchChecks, parseCloser, parseContextPage, stillTrue, parseDetail, parseFingerprint, parseRemarks,
  rateLimited, remarkPath, wakeMessage, type Fingerprint, type Remark, type RemarkKind, type WatchChange, type WatchDetail, type WatchMemory,
} from './pull-request-watch-read.ts';
import { resendQuietResult } from './delegation/results.ts';
import { RequiredContexts, withRequired } from './pull-request-required.ts';
import { withLoad } from './threads/records.ts';

const PREFIX = 'pr-watches:';
/** The shortest wait the loop schedules between two passes of its own. */
const MIN_PASS_GAP_MS = 1_000;
/** Watches one conversation may hold. */
const WATCH_LIMIT = 10;
/** GitHub's `closedAt` counts whole seconds: a merge that close to a turn's edge is the agent's. */
const CLOCK_SLACK_MS = 1_000;
/** Maximum follow-up context pages read when a PR has over 200 check contexts. */
const MAX_CONTEXT_PAGES = 5;

export interface WatchTiming {
  /** Between two fingerprint reads of one pull request. */
  intervalMs: number;
  /** How long a change waits for the rest of its burst before it wakes the agent. */
  coalesceMs: number;
  /** Remarks are read again after this long even when the fingerprint did not move: it misses edits inside review threads. */
  rereadMs: number;
  /** The longest wait after GitHub could not be reached or refused for its rate limit. */
  maxBackoffMs: number;
}
const TIMING: WatchTiming = { intervalMs: 60_000, coalesceMs: 20_000, rereadMs: 30 * 60_000, maxBackoffMs: 15 * 60_000 };

/** What survives a restart. */
interface WatchRecord {
  url: string;
  host: string;
  repository: string;
  number: number;
  since: number;
  memory: WatchMemory;
  /** The fingerprint the last reads answered; its `remarks` only once remarks were read for it. */
  fingerprint: Fingerprint | null;
  remarksReadAt: number;
  seen: PullRequestWatchSeen | null;
  /** Changes not told yet, and since when they wait for the rest of their burst. */
  pending: WatchChange[];
  pendingSince: number | null;
  /** Merged or closed by someone else: nothing is read any more, and the watch ends once that is told. */
  ended?: boolean;
}

/**
 * What only lives in memory: the next read, why the last one got no answer,
 * and the checks it read with which read of the base branch's rules judged them.
 */
interface Runtime {
  nextReadAt: number; failures: number; paused: PullRequestWatch['paused']; reading: boolean; detail: WatchDetail | null; rules: number | null;
  /** The latest place in the order reads began of any read this watch took: it takes only later ones. */
  readSeq: number;
  /** While a burst settles, the next read must begin at this time or later; 0 otherwise. */
  settleAt: number;
  /** When the read of `detail` began. */
  detailAt: number;
  /** News waits for a read begun once its burst settled, after a restart too: none has begun yet. */
  unread: boolean;
}

/**
 * One read of a pull request, kept for every watch of it. `seq` orders the
 * reads by when they began, which the clock alone cannot: two can begin in
 * one millisecond, and the clock can step back. `pass` names the pass or the
 * first read that started it: until it has answered, it serves only that one,
 * and a failure never serves another.
 */
/** What the watches of one pull request share, one latest read of each. */
const READ_KINDS = ['fingerprint', 'detail', 'remarks', 'closer'] as const;
interface SharedRead { seq: number; startedAt: number; pass: number; value: Promise<unknown>; settled: boolean; failed: boolean; basis?: SharedRead }
/** A pass, or a watch's first read: its number, when it began and the last read begun before it. */
interface ReadPass { id: number; at: number; seq: number }
/**
 * The reads a watch may take: begun after read `after` and no earlier than
 * `notBefore`; with `basis`, only one that followed a fingerprint at least that late.
 */
interface Wanted { after: number; notBefore?: number; basis?: number }

type Gh = (threadId: ThreadId, args: string[]) => Promise<string>;

/**
 * The pull requests agents asked Boite to watch, and the loop that reads them.
 * Each pass asks GitHub for a one-point fingerprint of every watched pull
 * request whose turn came, and makes the detailed reads only when it moved.
 * A change waits `coalesceMs` for the rest of its burst, then wakes the
 * conversation with one `pull-request` turn once it is at rest. A rate limit
 * pauses every read until it passes; an unreachable GitHub only delays.
 */
export class PullRequestWatches {
  readonly #records = new Map<ThreadId, WatchRecord[]>();
  readonly #runtime = new Map<string, Runtime>();
  readonly #timing: WatchTiming;
  readonly #required = new RequiredContexts();
  #timer: ReturnType<typeof setTimeout> | null = null;
  #timerAt = 0;
  #pass: Promise<void> | null = null;
  #again = false;
  #closed = false;
  #unsubscribe: () => void = () => undefined;
  #rateUntil = 0;
  /** How many reads GitHub refused for the rate limit: a read begun since the last one shows, once it answers, that the limit passed. */
  #refusals = 0;
  #rateStrikes = 0;
  #rateMessage = '';
  /**
   * The latest read of each kind per pull request, shared by every watch of it
   * across passes. Every read runs under the core's one `gh` login, so the
   * pull request's URL and the kind of read name it.
   */
  readonly #reads = new Map<string, SharedRead>();
  #passes = 0;
  #seq = 0;

  constructor(private readonly core: Core, private readonly gh: Gh, timing: Partial<WatchTiming> = {}) {
    this.#timing = { ...TIMING, ...timing };
    const rows = core.journal.db.query(`SELECT settings.key AS key FROM settings JOIN threads ON settings.key = '${PREFIX}' || threads.id
      WHERE threads.id NOT IN (SELECT thread_id FROM thread_deletions) ORDER BY threads.rowid`).all() as { key: string }[];
    let stagger = 0;
    for (const { key } of rows) {
      const threadId = key.slice(PREFIX.length);
      const saved = core.journal.getSetting(key);
      const records = Array.isArray(saved) ? saved.filter(validRecord) : [];
      const thread = core.journal.getThread(threadId);
      if (!records.length || !thread || thread.archived) { core.journal.deleteSetting(key); continue; }
      this.#records.set(threadId, records);
      // A restart reads each watch again soon, a few seconds apart; a burst
      // still waiting is read when it settles, as before, and takes only a read begun then.
      for (const record of records) {
        const settleAt = typeof record.pendingSince === 'number' ? record.pendingSince + this.#timing.coalesceMs : 0;
        this.#runtime.set(runtimeKey(threadId, record.url), { nextReadAt: Math.max(Date.now() + 2_000 * ++stagger, settleAt), failures: 0, paused: null, reading: false, detail: null, rules: null, readSeq: 0, settleAt, detailAt: 0, unread: record.pending.length > 0 && !record.ended });
      }
    }
    this.#unsubscribe = core.bus.onCommitted((name, payload) => {
      if (this.#closed) return;
      if (name === 'thread.removed') this.#endWith((payload as { threadId: ThreadId }).threadId);
      else if (name === 'thread.updated') {
        const thread = payload as { id: ThreadId; archived: boolean; status: string };
        // Archived, which Mark done is too: the watch ends with the work, its subagents' too.
        if (thread.archived) { this.#endWith(thread.id); return; }
        if (this.#records.has(thread.id) && thread.status === 'idle' && this.#records.get(thread.id)!.some(record => record.pending.length)) this.#soon(500);
      }
    });
  }

  start(): void { this.#soon(1_000); }

  close(): Promise<void> {
    this.#closed = true;
    this.#unsubscribe();
    if (this.#timer) clearTimeout(this.#timer);
    this.#timer = null;
    this.#reads.clear();
    return this.#pass ?? Promise.resolve();
  }

  /** The watches a thread's row carries. */
  of(threadId: ThreadId): PullRequestWatch[] {
    return (this.#records.get(threadId) ?? []).map(record => this.#summary(threadId, record));
  }

  /**
   * Starts watching `url` for the thread, reading it once now. That first read
   * is what the agent is told in answer, so it wakes nothing; a failed one
   * leaves the watch paused, and the first answer after it is reported.
   */
  async watch(threadId: ThreadId, url: string): Promise<PullRequestWatch> {
    const thread = this.core.threads.require(threadId);
    if (thread.archived) throw refused('watching a pull request needs an active conversation', { threadId });
    // A delegated agent's wake is its next turn, and that answer goes to its parent; a workflow step or a reviewer answers its run once.
    if (thread.parentThreadId && !this.core.delegation.delegated(threadId)) throw refused('a workflow step or a reviewer cannot watch a pull request: its run reads its one answer', { threadId, field: 'threadId', expected: 'a conversation or a delegated agent' });
    const address = pullRequestAddress(url);
    const host = (process.env.GH_HOST ?? 'github.com').toLowerCase();
    if (address.host !== host) throw refused(`pull request host must be ${host}`, { field: 'url', expected: `https://${host}/owner/repository/pull/number` });
    const held = this.#find(threadId, address.url);
    if (held) return this.#summary(threadId, held);
    const records = this.#records.get(threadId) ?? [];
    if (records.length >= WATCH_LIMIT) throw refused(`a conversation can watch at most ${WATCH_LIMIT} pull requests`, { threadId });
    const since = Date.now();
    const record: WatchRecord = { url: address.url, host: address.host, repository: address.repository, number: address.number, since,
      memory: initialMemory(since), fingerprint: null, remarksReadAt: 0, seen: null, pending: [], pendingSince: null };
    this.#records.set(threadId, [...records, record]);
    this.#runtime.set(runtimeKey(threadId, record.url), { nextReadAt: Number.POSITIVE_INFINITY, failures: 0, paused: null, reading: false, detail: null, rules: null, readSeq: 0, settleAt: 0, detailAt: 0, unread: false });
    try {
      // The first read is what the agent is told: it takes no read older than this call.
      const state = await this.#read(threadId, record, { id: ++this.#passes, at: Date.now(), seq: this.#seq }, true);
      if (state !== 'OPEN' && state !== null) throw refused(`pull request #${record.number} is ${state.toLowerCase()}; there is nothing to watch`, { field: 'url', expected: 'an open pull request' });
    } catch (error) {
      // A watch stopped and started again during this read is no longer this one.
      if (this.#find(threadId, record.url) === record) this.#remove(threadId, record.url);
      throw error;
    }
    this.#save(threadId);
    this.#changed(threadId);
    // Due an interval after the first read began, however long it took to answer.
    const due = this.#runtime.get(runtimeKey(threadId, record.url))?.nextReadAt ?? Number.POSITIVE_INFINITY;
    this.#soon(Number.isFinite(due) ? Math.max(0, due - Date.now()) : this.#timing.intervalMs);
    return this.#summary(threadId, record);
  }

  /** Ends one watch, or all of the thread's; answers with what is left. */
  unwatch(threadId: ThreadId, url?: string): PullRequestWatch[] {
    this.core.threads.require(threadId);
    if (url === undefined) this.endThread(threadId, true);
    else {
      const key = pullRequestAddress(url).url.toLowerCase();
      const record = (this.#records.get(threadId) ?? []).find(entry => entry.url.toLowerCase() === key);
      if (!record) throw refused(`this conversation does not watch ${url}`, { field: 'url', expected: 'a watched pull request' });
      this.#remove(threadId, record.url);
      if (!this.#records.has(threadId)) resendQuietResult(this.core, threadId);
      this.#save(threadId);
      this.#changed(threadId);
    }
    return this.of(threadId);
  }

  /**
   * Stop, archive, Mark done, removal: every watch of the thread ends. Returns how many did. `unwatched` when the
   * thread or its owner asked for it: a delegated agent at rest then reports its last quiet result again.
   */
  endThread(threadId: ThreadId, unwatched = false): number {
    const records = this.#records.get(threadId);
    if (!records?.length) return 0;
    for (const record of records) this.#runtime.delete(runtimeKey(threadId, record.url));
    this.#records.delete(threadId);
    for (const record of records) this.#forget(record.url);
    if (unwatched) resendQuietResult(this.core, threadId);
    this.core.journal.deleteSetting(PREFIX + threadId);
    this.#changed(threadId);
    return records.length;
  }

  /** A thread that is over ends its watches and its delegated agents' watches. */
  #endWith(threadId: ThreadId): void {
    this.endThread(threadId);
    for (const id of [...this.#records.keys()]) if (this.core.journal.getThread(id)?.parentThreadId === threadId) this.endThread(id);
  }

  /** One pass now; tests drive the loop with it. */
  pass(): Promise<void> {
    if (this.#closed) return Promise.resolve();
    if (this.#pass) { this.#again = true; return this.#pass; }
    if (this.#timer) clearTimeout(this.#timer);
    this.#timer = null;
    this.#pass = this.#run().finally(() => {
      this.#pass = null;
      if (this.#closed) return;
      if (this.#again) { this.#again = false; this.#soon(0); }
      else this.#schedule();
    });
    return this.#pass;
  }

  async #run(): Promise<void> {
    const pass: ReadPass = { id: ++this.#passes, at: Date.now(), seq: this.#seq };
    // No watch takes a read older than an interval.
    for (const [key, read] of this.#reads) if (read.startedAt < pass.at - this.#timing.intervalMs) this.#reads.delete(key);
    for (const [threadId, records] of [...this.#records]) {
      for (const record of [...records]) {
        if (this.#closed || this.core.stopping) return;
        // A watch stopped, or stopped and started again, while the pass waited is not this one.
        if (this.#find(threadId, record.url) !== record) continue;
        const runtime = this.#runtime.get(runtimeKey(threadId, record.url));
        if (!runtime || record.ended || runtime.reading || Date.now() < runtime.nextReadAt || Date.now() < this.#rateUntil) continue;
        await this.#read(threadId, record, pass, false).catch(error => {
          this.core.log('warn', `pull request watch ${record.url}: ${messageOf(error)}`, { source: 'pull-request-watch', threadId });
        });
      }
    }
    for (const threadId of [...this.#records.keys()]) this.#deliver(threadId);
  }

  /**
   * Reads one watched pull request and records what changed. Answers with its
   * state, or null when GitHub gave no answer, which pauses the watch.
   *
   * Another watch's read of the same pull request serves when it began after
   * the one this watch last took and less than an interval ago; the next read is
   * then due an interval after it began, so the watches of one pull request
   * fall into one schedule and none sees GitHub later than its own interval
   * allows. A read that waited for a burst to settle takes only a read begun
   * once it was due, and a first read only one begun during the call. The
   * reads that follow a fingerprint take only reads begun after it, a detail
   * only one that followed it or a later fingerprint, which the watch then
   * takes too and whose remarks it reads when they changed, remarks only ones
   * begun after the detail, and no read is taken an interval or more after it
   * began. A merged
   * or closed state read before this pass is read again before it ends the
   * watch, since the pull request may have reopened.
   */
  async #read(threadId: ThreadId, record: WatchRecord, pass: ReadPass, baseline: boolean): Promise<Fingerprint['state'] | null> {
    const runtime = this.#runtime.get(runtimeKey(threadId, record.url))!;
    runtime.reading = true;
    const now = Date.now();
    try {
      const wanted = baseline ? { after: pass.seq } : { after: runtime.readSeq, notBefore: runtime.settleAt };
      const readFingerprint = () => this.#graphql(threadId, record, FINGERPRINT_QUERY).then(parseFingerprint);
      let { value: fingerprint, at, seq, read: basis } = await this.#shared('fingerprint', record, pass, wanted, readFingerprint);
      // A watch ends only on what GitHub says during this pass: the pull request may have reopened since.
      if (fingerprint.state !== 'OPEN' && seq <= pass.seq) ({ value: fingerprint, at, seq, read: basis } = await this.#shared('fingerprint', record, pass, { after: pass.seq }, readFingerprint));
      runtime.readSeq = seq;
      if (fingerprint.state !== 'OPEN') {
        if (!baseline && !await this.#end(threadId, record, runtime, pass, { at, seq }, fingerprint.state)) return 'OPEN';
        return fingerprint.state;
      }
      const statusMoved = record.fingerprint?.status !== fingerprint.status;
      let remarksDue = record.fingerprint?.remarks !== fingerprint.remarks || now - record.remarksReadAt >= this.#timing.rereadMs;
      // The base branch's rules are not in the fingerprint: once they expire the checks are judged again.
      const kept = runtime.detail;
      const rulesDue = !kept || (kept.base !== '' && this.#required.stamp(rulesKey(record, kept.base)) !== runtime.rules);
      if (!statusMoved && !remarksDue && !rulesDue) {
        this.#answered(runtime, record);
        this.#next(runtime, record, at);
        return 'OPEN';
      }
      // Rules alone expired: the checks already read are judged against them, with no detail read.
      const readDetail = () => this.#detail(threadId, record);
      let fresh: { value: WatchDetail; at: number; seq: number; read?: SharedRead } = statusMoved || remarksDue || !kept
        ? await this.#shared('detail', record, pass, { after: seq, basis: seq }, readDetail, basis) : { value: kept, at: runtime.detailAt, seq };
      if (fresh.value.state !== 'OPEN' && fresh.seq <= pass.seq) fresh = await this.#shared('detail', record, pass, { after: pass.seq, basis: seq }, readDetail, basis);
      // Another watch's detail followed a later fingerprint, which answered before
      // it began: that fingerprint is the one the next is compared with.
      const followed = fresh.read?.basis;
      if (followed && followed.seq > seq) {
        ({ fingerprint, at, seq } = { fingerprint: await followed.value as Fingerprint, at: followed.startedAt, seq: followed.seq });
        remarksDue ||= record.fingerprint?.remarks !== fingerprint.remarks;
      }
      runtime.readSeq = Math.max(runtime.readSeq, seq, fresh.seq);
      const read = fresh.value;
      // Merged or closed between the two reads: that is the news, not leaving the queue.
      if (read.state !== 'OPEN') {
        if (!baseline && !await this.#end(threadId, record, runtime, pass, fresh, read.state)) return 'OPEN';
        return read.state;
      }
      const required = await this.#requiredOf(threadId, record, read.base);
      const detail = withRequired(read, required);
      // Remarks begun before the detail would pair a comment list older than the checks it is told with.
      const remarks = remarksDue ? await this.#shared('remarks', record, pass, { after: runtime.readSeq }, () => this.#remarks(threadId, record)) : null;
      if (remarks) runtime.readSeq = Math.max(runtime.readSeq, remarks.seq);
      // A stop or an unwatch that landed during the reads wins.
      if (this.#find(threadId, record.url) !== record) return 'OPEN';
      await this.core.linkedPullRequests.observe(threadId, record.url, 'OPEN', { head: read.branch ?? '', headRepository: read.headRepository ?? '' }, fresh.at);
      if (this.#find(threadId, record.url) !== record) return 'OPEN';
      const { changes, next } = evaluate(record.memory, detail, remarks?.value ?? null);
      const triggerEvents = prTriggerTransitions(changes, detail, record.fingerprint, fingerprint);
      runtime.detail = read;
      runtime.detailAt = fresh.at;
      runtime.rules = read.base ? this.#required.stamp(rulesKey(record, read.base)) : null;
      record.memory = next;
      record.fingerprint = { ...fingerprint, remarks: remarks === null ? record.fingerprint?.remarks ?? '' : fingerprint.remarks };
      if (remarks !== null) record.remarksReadAt = remarks.at;
      record.seen = seenOf(detail, next, at);
      // What changed shows from the latest read it rests on, which may be another watch's begun after this one's.
      const shown = Math.max(now, at, fresh.at, remarks?.at ?? 0);
      this.#answered(runtime, record);
      record.pending = stillTrue(record.pending, next);
      if (!record.pending.length) record.pendingSince = null;
      if (changes.length && !baseline) {
        record.pending = mergeChanges(record.pending, changes);
        record.pendingSince ??= shown;
      }
      this.#next(runtime, record, at);
      if (!baseline) { this.#save(threadId); this.#changed(threadId); this.core.workforce.triggers.pullRequest(threadId, record.url, triggerEvents); }
      return 'OPEN';
    } catch (error) {
      if (this.#find(threadId, record.url) !== record) return null;
      const message = messageOf(error).slice(0, 500);
      if (rateLimited(message)) {
        this.#rateStrikes++;
        this.#refusals++;
        this.#rateUntil = now + Math.min(this.#timing.intervalMs * 2 ** this.#rateStrikes, this.#timing.maxBackoffMs);
        this.#rateMessage = message;
        // Every read waits for the pause; this one reads again on its interval once it is lifted.
        runtime.nextReadAt = now + this.#timing.intervalMs;
      } else {
        runtime.failures++;
        runtime.paused = { reason: 'unreachable', until: now + Math.min(this.#timing.intervalMs * 2 ** runtime.failures, this.#timing.maxBackoffMs), message };
        runtime.nextReadAt = runtime.paused.until;
      }
      if (!baseline) this.#changed(threadId);
      return null;
    } finally {
      runtime.reading = false;
    }
  }

  /**
   * A merge or a close ends the watch. Someone else's is told first, with what
   * was still waiting; one GitHub cannot name ends it at once. So does one by
   * the agent's own account made while the agent was at work, since the agent
   * did it. The same account at rest is the user merging by hand, or an
   * auto-merge the agent armed earlier: its wake tells the agent, whose cache
   * may have lapsed since, so the thread does not wait open for nobody. A
   * failed closer read throws to `#read`, which backs off as for any read; the
   * next read finds the same state and asks again. The closer read has the
   * last word: open again, the watch goes on and what waits to be told waits
   * for a fingerprint read after it; ended the other way, that end is told.
   */
  async #end(threadId: ThreadId, record: WatchRecord, runtime: Runtime, pass: ReadPass, seen: { at: number; seq: number }, seenState: 'MERGED' | 'CLOSED'): Promise<boolean> {
    const { value: closer, at: closerAt, seq: closerSeq } = await this.#shared('closer', record, pass, { after: seen.seq }, () => this.#graphql(threadId, record, CLOSER_QUERY).then(parseCloser));
    if (this.#find(threadId, record.url) !== record) return true;
    // The closer read answered too, and it is the latest word on the state.
    runtime.readSeq = Math.max(runtime.readSeq, closerSeq);
    // Open again when asked who closed it: nothing ends, the link says open
    // over any older read that saw it closed, and what waits to be told waits
    // for the next fingerprint, read after this one, to say what holds.
    if (closer.state === 'OPEN') {
      await this.core.linkedPullRequests.observe(threadId, record.url, 'OPEN', { head: closer.head, headRepository: closer.headRepository }, closerAt);
      if (this.#find(threadId, record.url) !== record) return true;
      this.#answered(runtime, record);
      runtime.unread = true;
      runtime.settleAt = closerAt;
      runtime.nextReadAt = closerAt + this.#timing.intervalMs;
      return false;
    }
    // Reopened and ended the other way in between: the closer read's state is the one told.
    const state = closer.state;
    await this.core.linkedPullRequests.observe(threadId, record.url, state, undefined, state === seenState ? Math.max(seen.at, closerAt) : closerAt);
    if (this.#find(threadId, record.url) !== record) return true;
    this.#answered(runtime, record);
    this.core.log('info', `pull request #${record.number} is ${state.toLowerCase()}${closer.by ? ` by ${closer.by}` : ''}: its watch ended`, { source: 'pull-request-watch', threadId });
    if (!closer.by || (closer.own && this.#atWork(threadId, closer.at))) {
      this.#remove(threadId, record.url);
      // No wake follows: a delegated agent that merged its own pull request reports to its parent now.
      if (!this.#records.has(threadId)) resendQuietResult(this.core, threadId);
    } else {
      record.ended = true;
      record.pending = mergeChanges(record.pending, [{ kind: 'closed', state, by: closer.by }]);
      record.pendingSince ??= Date.now();
      runtime.nextReadAt = Number.POSITIVE_INFINITY;
    }
    this.#save(threadId);
    this.#changed(threadId);
    if (state === 'MERGED') this.core.workforce.triggers.pullRequest(threadId, record.url, [{ kind: 'merged', key: String(closer.at) }]);
    return true;
  }

  /**
   * Whether the agent was at work when the pull request ended at `at`: within
   * one of its turns, the running one included, to GitHub's second. Being busy
   * when the watch reads says nothing: a merge between two turns, read during
   * the next, is still the user's, and `#deliver` waits for that turn to end.
   * No time from GitHub keeps the safe reading that the agent did it.
   */
  #atWork(threadId: ThreadId, at: number | null): boolean {
    if (at === null) return true;
    const turns = this.core.journal.listTurns(threadId);
    for (let index = turns.length - 1; index >= 0; index--) {
      const { startedAt, finishedAt } = turns[index]!;
      if (startedAt === null) continue;
      if (finishedAt !== null && finishedAt + CLOCK_SLACK_MS < at) return false;
      if (startedAt - CLOCK_SLACK_MS <= at) return true;
    }
    return false;
  }

  /**
   * When to read next, after a read begun at `at`: when the burst still
   * waiting settles, so what it brought goes out together, else an interval
   * later. Its news is told only after a read begun once it settled.
   */
  #next(runtime: Runtime, record: WatchRecord, at: number): void {
    const settle = record.pendingSince === null ? 0 : record.pendingSince + this.#timing.coalesceMs;
    runtime.unread = at < settle;
    runtime.settleAt = runtime.unread ? settle : 0;
    runtime.nextReadAt = runtime.unread ? settle : at + this.#timing.intervalMs;
  }

  /** The watch's reads answered: its own pause ends. */
  #answered(runtime: Runtime, record: WatchRecord): void {
    runtime.unread = false;
    const was = runtime.paused !== null;
    runtime.failures = 0;
    runtime.paused = null;
    if (was && record.seen) for (const threadId of this.#records.keys()) this.#changed(threadId);
  }

  /** One `gh` read. Answered and begun after GitHub last refused one for the rate limit, it lifts that pause for every watch. */
  async #ask(threadId: ThreadId, args: string[]): Promise<string> {
    const refusals = this.#refusals;
    const raw = await this.gh(threadId, args);
    if (refusals === this.#refusals && this.#rateUntil > 0) {
      this.#rateStrikes = 0;
      this.#rateUntil = 0;
      for (const id of this.#records.keys()) this.#changed(id);
      // The timer waited for the pause: outside a pass, which re-arms it when it ends, watches due meanwhile read now.
      if (!this.#pass) this.#schedule();
    }
    return raw;
  }

  /**
   * The latest `kind` read of the pull request when it is one `wanted`
   * accepts: joined while it runs if this pass started it, taken once it
   * answered otherwise. Else a new read, which later reads may take. Answers
   * with the value, when its read began and its place in the order.
   */
  async #shared<T>(kind: typeof READ_KINDS[number], record: WatchRecord, pass: ReadPass, wanted: Wanted, load: () => Promise<T>, basis?: SharedRead): Promise<{ value: T; at: number; seq: number; read: SharedRead }> {
    // A policy that turned pull requests off refuses kept reads too, as it refuses `gh`.
    this.core.policy.assert(this.core.policy.pullRequestsOff(), 'pullRequests');
    const key = `${kind} ${record.url.toLowerCase()}`;
    let read = this.#reads.get(key);
    if (!read || !this.#usable(read, pass, wanted)) {
      const started: SharedRead = { seq: ++this.#seq, startedAt: Date.now(), pass: pass.id, value: load(), settled: false, failed: false, basis };
      started.value.then(() => { started.settled = true; }, () => { started.settled = started.failed = true; });
      // A watch stopped during its reads keeps nothing for the next ones.
      if (!this.#closed && this.#followed(record.url)) this.#reads.set(key, started);
      read = started;
    }
    return { value: await read.value as T, at: read.startedAt, seq: read.seq, read };
  }

  /**
   * Whatever the kind, only a read begun less than an interval before it is
   * taken stands in for a read now: with no interval, every watch reads. A
   * detail that followed a later fingerprint brings that fingerprint too, so
   * the same bound holds for it.
   */
  #usable(read: SharedRead, pass: ReadPass, wanted: Wanted): boolean {
    const fresh = (begun: number) => Date.now() - begun < this.#timing.intervalMs;
    return read.seq > wanted.after && read.startedAt >= (wanted.notBefore ?? Number.NEGATIVE_INFINITY)
      && fresh(read.startedAt)
      && (read.pass === pass.id || (read.settled && !read.failed))
      && (wanted.basis === undefined || (read.basis !== undefined && read.basis.seq >= wanted.basis
        && (read.basis.seq === wanted.basis || fresh(read.basis.startedAt))));
  }

  /** The detail read, with the check contexts past its first pages when the pull request is open. */
  async #detail(threadId: ThreadId, record: WatchRecord): Promise<WatchDetail> {
    const read = parseDetail(await this.#graphql(threadId, record, DETAIL_QUERY));
    return read.state === 'OPEN' && read.contextsCursor ? this.#fillContexts(threadId, record, read) : read;
  }

  #graphql(threadId: ThreadId, record: WatchRecord, query: string, extra: string[] = []): Promise<string> {
    const [owner, name] = record.repository.split('/');
    return this.#ask(threadId, ['api', 'graphql', '--hostname', record.host, '-f', `query=${query}`, '-f', `owner=${owner}`, '-f', `name=${name}`, '-F', `number=${record.number}`, ...extra]);
  }

  /** Reads follow-up pages of statusCheckRollup contexts when >200 exist so middle-page failures, reruns and required checks are not missed. */
  async #fillContexts(threadId: ThreadId, record: WatchRecord, read: WatchDetail): Promise<WatchDetail> {
    let cursor: string | null = read.contextsCursor ?? null;
    let checks = read.checks;
    const needed = Math.max(0, (read.contextsTotal ?? 0) - 200);
    let fetched = 0;
    for (let page = 0; page < MAX_CONTEXT_PAGES && cursor && (!needed || fetched < needed); page++) {
      const next = parseContextPage(await this.#graphql(threadId, record, CONTEXT_PAGE_QUERY, ['-f', `after=${cursor}`]));
      if (next.head && read.head && next.head !== read.head) break;
      checks = mergeWatchChecks(checks, next.checks);
      fetched += next.count;
      cursor = next.cursor;
      if (next.count === 0) break;
    }
    return { ...read, checks, contextsCursor: undefined };
  }

  /** What the base branch requires, cached per repository and base: a failed read logs and keeps what was known, a rate limit throws. */
  #requiredOf(threadId: ThreadId, record: WatchRecord, base: string): Promise<string[] | null> {
    if (!base) return Promise.resolve(null);
    return this.#required.of(rulesKey(record, base), record.repository, base,
      path => this.#ask(threadId, ['api', '--hostname', record.host, path]),
      message => this.core.log('warn', `pull request watch ${record.url}: ${message}`, { source: 'pull-request-watch', threadId }));
  }

  /** Every page of the three lists: discussion comments, reviews and inline review comments with their replies. */
  async #remarks(threadId: ThreadId, record: WatchRecord): Promise<Remark[]> {
    const all: Remark[] = [];
    for (const kind of ['comment', 'review', 'review-comment'] as RemarkKind[]) {
      for (let page = 1; page <= REMARK_PAGES; page++) {
        const { remarks, full } = parseRemarks(kind, await this.#ask(threadId, ['api', '--hostname', record.host, remarkPath(kind, record.repository, record.number, page)]));
        all.push(...remarks);
        if (!full) break;
      }
    }
    return all;
  }

  /** A close or merge this thread's watches saw and have not told yet: their wake carries the Done question. */
  holdsClose(threadId: ThreadId): boolean {
    return (this.#records.get(threadId) ?? []).some(record => record.pending.some(change => change.kind === 'closed'));
  }

  /** Wakes a thread at rest with what its watches have to tell, once each burst settled. */
  #deliver(threadId: ThreadId): void {
    const records = this.#records.get(threadId) ?? [];
    const now = Date.now();
    const due = records.filter(record => record.pending.length && record.pendingSince !== null && now >= record.pendingSince + this.#timing.coalesceMs
      && !this.#runtime.get(runtimeKey(threadId, record.url))?.unread);
    if (!due.length || this.core.stopping) return;
    const thread = this.core.journal.getThread(threadId);
    if (!thread || thread.archived) return;
    if (this.core.threads.isBusy(threadId)) return;
    // A merge or a close someone else made wakes the agent anyway: that turn asks about Done, so no second one does.
    const settled = due.some(record => record.pending.some(change => change.kind === 'closed')) ? this.core.mergedPrAsk.watchHint(thread) : null;
    const { text, label } = wakeMessage(due.map(record => ({ number: record.number, url: record.url, changes: record.pending })), this.core.delegation.delegated(threadId), settled ? WATCH_DONE_HINT : null);
    const ended = due.filter(record => record.ended);
    const remaining = records.filter(record => !ended.includes(record)).map(record => due.includes(record)
      ? { ...record, pending: [], pendingSince: null } : record);
    try {
      this.core.threads.startTurn(threadId, { prompt: text, display: label }, { kind: 'pull-request' }, { persistAdmission: () => {
        this.#save(threadId, remaining);
        if (settled) this.core.mergedPrAsk.asked(threadId, settled.urls);
        return () => {
          for (const record of due) { record.pending = []; record.pendingSince = null; }
          for (const record of ended) this.#remove(threadId, record.url);
          if (ended.length) this.#changed(threadId);
        };
      } });
    } catch (error) {
      // Tried again after another interval, never in a tight loop.
      for (const record of due) record.pendingSince = now + this.#timing.intervalMs - this.#timing.coalesceMs;
      this.core.log('warn', `thread ${threadId}: a pull request update waits, no turn could open: ${messageOf(error)}`, { source: 'pull-request-watch', threadId });
      this.#save(threadId);
      return;
    }
  }

  #summary(threadId: ThreadId, record: WatchRecord): PullRequestWatch {
    const runtime = this.#runtime.get(runtimeKey(threadId, record.url));
    const paused = this.#rateUntil > Date.now() ? { reason: 'rate-limit' as const, until: this.#rateUntil, message: this.#rateMessage } : runtime?.paused ?? null;
    return { url: record.url, repository: record.repository, number: record.number, since: record.since, seen: record.seen ? { ...record.seen, checks: { ...record.seen.checks } } : null, paused: paused ? { ...paused } : null };
  }

  #find(threadId: ThreadId, url: string): WatchRecord | undefined {
    const key = url.toLowerCase();
    return this.#records.get(threadId)?.find(record => record.url.toLowerCase() === key);
  }

  #remove(threadId: ThreadId, url: string): void {
    const left = (this.#records.get(threadId) ?? []).filter(record => record.url !== url);
    this.#runtime.delete(runtimeKey(threadId, url));
    if (left.length) this.#records.set(threadId, left); else this.#records.delete(threadId);
    this.#forget(url);
  }

  /** The shared reads of a pull request no watch follows any more are dropped. */
  #forget(url: string): void {
    if (this.#followed(url)) return;
    for (const kind of READ_KINDS) this.#reads.delete(`${kind} ${url.toLowerCase()}`);
  }

  #followed(url: string): boolean {
    const key = url.toLowerCase();
    for (const records of this.#records.values()) if (records.some(record => record.url.toLowerCase() === key)) return true;
    return false;
  }

  #save(threadId: ThreadId, records = this.#records.get(threadId)): void {
    if (this.core.journal.isClosed() || !this.core.journal.getThread(threadId)) return;
    if (records?.length) this.core.journal.setSetting(PREFIX + threadId, records);
    else this.core.journal.deleteSetting(PREFIX + threadId);
  }

  #changed(threadId: ThreadId): void {
    if (this.core.journal.isClosed()) return;
    const thread = this.core.journal.getThread(threadId);
    if (thread) this.core.bus.emit('thread.updated', withLoad(this.core, thread));
  }

  /** A pass in `delay` ms, unless one is already due sooner. */
  #soon(delay: number): void {
    if (this.#closed) return;
    if (this.#pass) { this.#again ||= delay === 0; return; }
    const at = Date.now() + delay;
    if (this.#timer) {
      if (this.#timerAt <= at) return;
      clearTimeout(this.#timer);
    }
    this.#timerAt = at;
    this.#timer = setTimeout(() => { this.#timer = null; void this.pass(); }, delay);
    this.#timer.unref?.();
  }

  #schedule(): void {
    if (this.#timer) { clearTimeout(this.#timer); this.#timer = null; }
    if (!this.#records.size) return;
    let next = Number.POSITIVE_INFINITY;
    for (const [threadId, records] of this.#records) for (const record of records) {
      const runtime = this.#runtime.get(runtimeKey(threadId, record.url));
      next = Math.min(next, runtime?.nextReadAt ?? next);
      if (record.pendingSince !== null && !runtime?.unread) next = Math.min(next, record.pendingSince + this.#timing.coalesceMs);
    }
    next = Math.max(next, this.#rateUntil);
    // Never sooner than a second: a pass re-armed at 0 ms after each one would
    // keep the timer queue due forever where the clock moves in 15 ms steps
    // (Windows), and nothing else would run.
    this.#soon(Math.max(Math.min(next - Date.now(), this.#timing.intervalMs), MIN_PASS_GAP_MS));
  }
}

const runtimeKey = (threadId: string, url: string) => `${threadId}\n${url.toLowerCase()}`;
const rulesKey = (record: WatchRecord, base: string) => `${record.host} ${record.repository} ${base}`;

function seenOf(detail: WatchDetail, memory: WatchMemory, now: number): PullRequestWatchSeen {
  return {
    checkedAt: now, head: detail.head.slice(0, 7), base: detail.base, conflicting: memory.conflicting, behind: memory.behind === true,
    ...(detail.baseFailure ? { baseFailure: { ...detail.baseFailure } } : {}),
    queue: detail.queue === null ? null : { position: detail.queue },
    checks: { total: detail.checks.length, running: detail.checks.filter(check => check.status === 'pending').length, failed: detail.checks.filter(check => check.status === 'failed').length },
  };
}

function validRecord(value: unknown): value is WatchRecord {
  const record = value as WatchRecord | null;
  if (!record || typeof record !== 'object' || typeof record.url !== 'string' || typeof record.since !== 'number' || !record.memory || !Array.isArray(record.pending)) return false;
  try { pullRequestAddress(record.url); return true; } catch { return false; }
}

function prTriggerTransitions(changes: WatchChange[], detail: WatchDetail, previous: Fingerprint | null, current: Fingerprint): PrTriggerTransition[] {
  const transitions: PrTriggerTransition[] = [];
  for (const change of changes) {
    if (change.kind === 'failed') {
      const failing = new Set(change.checks.map(check => check.name));
      for (const check of detail.checks) if (failing.has(check.name)) {
        const runPart = check.context ? [] : [check.createdAt ?? check.started, check.finished];
        transitions.push({ kind: 'ci_failed', key: JSON.stringify([detail.head, check.name, check.conclusion, check.url, ...runPart]) });
      }
    } else if (change.kind === 'base-failed') {
      const { sha, name, conclusion, url } = change.check;
      transitions.push({ kind: 'ci_failed', key: JSON.stringify([sha, name, conclusion, url, ...(detail.baseFailureAt ? [detail.baseFailureAt] : [])]) });
    } else if (change.kind === 'conflict') {
      transitions.push({ kind: 'conflict', key: JSON.stringify([detail.head, current.baseOid, detail.base]) });
    }
  }
  if (previous?.reviewRequests) {
    for (const id of current.reviewRequests ?? []) if (!previous.reviewRequests.includes(id)) transitions.push({ kind: 'review_requested', key: id });
  }
  if (previous?.changeReviews) {
    for (const id of current.changeReviews ?? []) if (!previous.changeReviews.includes(id)) transitions.push({ kind: 'changes_requested', key: id });
  }
  return transitions;
}
