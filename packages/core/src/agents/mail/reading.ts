/*
 * What the core reads of each connected mailbox (mailboxes.ts), through its
 * Gmail connector: `search_threads` every `pollMs` over the hour before the
 * last check, and every half hour over the last two days, which also counts
 * what Google withheld; `get_message` once per new mail. A mail is new when
 * no check took it in yet and the mailbox received it since reading started:
 * mail Gmail files late or dates in the past still comes within the window,
 * and none comes twice. Nothing here writes to the mailbox.
 */
import { createHash } from 'node:crypto';
import {
  AGENT_MAIL_PER_WAKE, AGENT_MAIL_SET_ASIDE_KEPT,
  type AgentMailbox, type AgentMailItem, type AgentMailSetAside, type AgentMailTriage, type AgentMailWithheld, type AgentProfile, type AgentTrigger, type McpServer,
} from '@boite/contracts';
import type { Core } from '../../core.ts';
import { messageOf } from '../../errors.ts';
import { archivePass } from '../pass-child.ts';
import type { AgentStore } from '../store.ts';
import type { GmailMail, GmailMcp } from './gmail-mcp.ts';
import { MailSorter, type MailVerdict, type SortRun } from './triage.ts';

type Gmail = typeof import('./gmail-mcp.ts');
type MailboxChange = Partial<Pick<AgentMailbox, 'status' | 'withheld' | 'setAside'>>;

const STATE_KEY = 'agents:mail-state:';
const DELIVERED = 'trigger-mail';
const POLL_MS = 15_000;
const RETRY_MAX_MS = 5 * 60_000;
const HOUR = 3_600_000;
const DAY = 24 * HOUR;
/** How far before the last check a quick check looks again: mail Gmail files late still comes. */
const MARGIN_MS = HOUR;
/** The full check, every half hour over the last two days: late or past-dated mail, and what Google withheld. */
const FULL_EVERY_MS = 30 * 60_000;
const FULL_MS = 2 * DAY;
/** After an outage, reading catches up this far back and no further. */
const CATCH_UP_MS = 7 * DAY;
const QUICK_PAGES = 2;
const FULL_PAGES = 10;
/** Mails one check reads; the others wait for the next. */
const READ_MAX = 50;
/** Ids a check took in are kept past the catch-up window, at most `SEEN_MAX`. */
const SEEN_KEEP_MS = CATCH_UP_MS + DAY;
const SEEN_MAX = 5000;
/** Mail ids a trigger's queue keeps; past it, the oldest go. */
const QUEUE_MAX = 200;
/** Sorts of one trigger that run at once; the mails past them wait for the next check. */
const SORTS_AT_ONCE = 3;
/** A mail's sort mark once it may wake the mochi; a running sort's mark is its child thread's id. */
const WAKE = 'wake';
const CACHE_MAX = 500;

/**
 * A mailbox's reading, in the journal settings. sorted: per trigger with a
 * sort, the mark of each queued mail sorted or being sorted; a mail without
 * one is sorted on the next check.
 */
interface MailState {
  /** Reading starts here: mails the mailbox received before are never delivered. */
  since: number | null;
  /** When the last check that read all it found started. */
  checkedAt: number | null;
  /** When the last full check ran. */
  fullAt: number | null;
  idleSince: number | null;
  /** Mail ids a check took in, with when. */
  seen: Record<string, number>;
  queues: Record<string, string[]>;
  sorted: Record<string, Record<string, string>>;
}

class MailboxLost extends Error {}

/** What the reader asks of the mailboxes (mailboxes.ts). */
export interface ReaderHost {
  pollMs?: number;
  update(mailbox: AgentMailbox, change: MailboxChange): AgentMailbox;
  triggersOf(mailboxId: string, enabledOnly?: boolean): AgentTrigger[];
  /** The mailbox's Gmail connector, or null when it has none any more. */
  server(mailbox: AgentMailbox): McpServer | null;
}

export class MailReader {
  readonly #core: Core;
  readonly #store: AgentStore;
  readonly #host: ReaderHost;
  readonly #pollMs: number;
  readonly #sessions = new Map<string, { serverId: string; session: GmailMcp }>();
  readonly #cache = new Map<string, GmailMail | null>();
  readonly #retry = new Map<string, { at: number; delayMs: number }>();
  /** Moves on each time a mailbox's reading is dropped or starts again: a check begun before writes and delivers nothing. */
  readonly #epochs = new Map<string, number>();
  readonly #shutdown = new AbortController();
  readonly sorter: MailSorter;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #polling: Promise<void> | null = null;
  #started = false;

  constructor(core: Core, store: AgentStore, host: ReaderHost) {
    this.#core = core;
    this.#store = store;
    this.#host = host;
    this.#pollMs = host.pollMs ?? POLL_MS;
    this.sorter = new MailSorter(core, store, (run, verdict) => this.#sorted(run, verdict));
  }

  get #records() { return this.#store.records; }

  #gmail(): Promise<Gmail> { return import('./gmail-mcp.ts'); }

  /** Reading starts again from `now`, as at a connection; the queues stay. Runs in the caller's transaction. */
  restart(mailboxId: string, now: number): void {
    this.#saveState(mailboxId, { ...this.#state(mailboxId), since: now, checkedAt: now, fullAt: null, idleSince: null });
    this.#retry.delete(mailboxId);
    this.#endSession(mailboxId);
    this.#moveOn(mailboxId);
  }

  /**
   * A mailbox whose access broke reads on from where it stopped, as after an
   * outage: what it received meanwhile comes once, within `CATCH_UP_MS`. Mail
   * from before its last check and the margin before it never comes, so a
   * sign-in with another account brings that account's mail of the gap alone.
   * Runs in the caller's transaction.
   */
  resume(mailboxId: string): void {
    const state = this.#state(mailboxId);
    if (state.since !== null && state.checkedAt !== null) this.#saveState(mailboxId, { ...state, since: Math.max(state.since, state.checkedAt - MARGIN_MS) });
    this.#retry.delete(mailboxId);
    this.#endSession(mailboxId);
    this.#moveOn(mailboxId);
  }

  /** The mailbox stops reading: its session and cache go, and its reading too with `dropState`. */
  forget(mailboxId: string, dropState: boolean): void {
    this.#endSession(mailboxId);
    this.#retry.delete(mailboxId);
    this.#moveOn(mailboxId);
    for (const key of [...this.#cache.keys()]) if (key.startsWith(`${mailboxId}:`)) this.#cache.delete(key);
    if (dropState) this.#core.journal.deleteSetting(STATE_KEY + mailboxId);
  }

  #moveOn(mailboxId: string): void { this.#epochs.set(mailboxId, (this.#epochs.get(mailboxId) ?? 0) + 1); }

  /** The check begun at `epoch` still reads its mailbox: nothing dropped or restarted the reading since, and the mailbox is connected. */
  #current(mailboxId: string, epoch: number): boolean {
    return (this.#epochs.get(mailboxId) ?? 0) === epoch && this.#records.find('mailbox', mailboxId)?.status === 'connected';
  }

  #endSession(mailboxId: string): void {
    const open = this.#sessions.get(mailboxId);
    if (open === undefined) return;
    this.#sessions.delete(mailboxId);
    if (!this.#shutdown.signal.aborted) open.session.close();
  }

  /** A check soon, as when a mailbox connects. */
  wake(): void { this.#schedule(0); }

  /**
   * A trigger saved or removed, in its transaction: a queue it no longer reads
   * goes, and a mailbox no enabled trigger read starts again from now.
   */
  triggerChanged(triggerId: string, trigger: AgentTrigger | null, previous: AgentTrigger | null): void {
    const reads = (entry: AgentTrigger | null): string | null => entry?.enabled && entry.source.kind === 'mail' ? entry.source.mailboxId : null;
    const now = reads(trigger), before = reads(previous);
    for (const mailbox of this.#records.list('mailbox')) {
      const state = this.#state(mailbox.id);
      const others = this.#host.triggersOf(mailbox.id).some(other => other.id !== triggerId);
      let changed = false;
      if (now !== mailbox.id && state.queues[triggerId] !== undefined) { delete state.queues[triggerId]; changed = true; }
      // Marks of a sort the trigger no longer runs here go; a sort still running ends unheard (`#sorted`).
      const sorts = now === mailbox.id && trigger?.source.kind === 'mail' && trigger.source.triage !== undefined;
      if (!sorts && state.sorted[triggerId] !== undefined) { delete state.sorted[triggerId]; changed = true; }
      const aside = mailbox.setAside ?? [];
      if (now !== mailbox.id && aside.some(entry => entry.triggerId === triggerId)) this.#host.update(mailbox, { setAside: aside.filter(entry => entry.triggerId !== triggerId) });
      if (before === mailbox.id && now !== mailbox.id && !others) { state.idleSince = Date.now(); changed = true; }
      // Mails that came while no trigger read the mailbox are not delivered: reading starts again here.
      if (now === mailbox.id && before !== mailbox.id && !others && state.idleSince !== null) {
        const at = Date.now();
        state.since = at;
        state.checkedAt = at;
        state.fullAt = null;
        state.idleSince = null;
        changed = true;
        this.#moveOn(mailbox.id);
      }
      if (changed) this.#saveState(mailbox.id, state);
    }
    if (now !== null) this.#core.bus.whenCommitted(() => this.#schedule(0));
  }

  /** The mails of a trigger's queue a wake may quote now: with a sort, those it let through. */
  queued(triggerId: string, mailboxId: string): ReadonlySet<string> {
    const state = this.#state(mailboxId);
    const queue = state.queues[triggerId] ?? [];
    const trigger = this.#records.find('trigger', triggerId);
    if (trigger?.source.kind !== 'mail' || trigger.source.triage === undefined) return new Set(queue);
    const marks = state.sorted[triggerId] ?? {};
    return new Set(queue.filter(id => marks[id] === WAKE));
  }

  /**
   * The turn that quotes these mails was admitted: they leave the trigger's
   * queue and leave a receipt, in the same commit. Runs inside it.
   */
  delivered(triggerId: string, mailboxId: string, ids: readonly string[]): () => void {
    const state = this.#state(mailboxId);
    const queue = state.queues[triggerId];
    const marks = state.sorted[triggerId];
    if (queue !== undefined || marks !== undefined) {
      if (queue !== undefined) state.queues[triggerId] = queue.filter(id => !ids.includes(id));
      if (state.queues[triggerId]?.length === 0) delete state.queues[triggerId];
      if (marks !== undefined) for (const id of ids) delete marks[id];
      this.#saveState(mailboxId, state);
    }
    const now = Date.now();
    for (const id of ids) this.#receipt(triggerId, id, now);
    return () => undefined;
  }

  #receipt(triggerId: string, id: string, at: number): void {
    this.#core.journal.db.query('INSERT OR IGNORE INTO agent_requests (actor, request_id, fingerprint, result, created_at) VALUES (?, ?, ?, ?, ?)').run(DELIVERED, receipt(triggerId, id), '', 'null', at);
  }

  #wasDelivered(triggerId: string, id: string): boolean {
    return this.#core.journal.db.query('SELECT 1 FROM agent_requests WHERE actor = ? AND request_id = ?').get(DELIVERED, receipt(triggerId, id)) !== null;
  }

  // -- the poll --------------------------------------------------------------------

  start(): void {
    this.#started = true;
    // A sort the core was running when it stopped cannot finish: its child is archived and, in doubt, the mail wakes the mochi.
    for (const mailbox of this.#records.list('mailbox')) {
      const state = this.#state(mailbox.id);
      let changed = false;
      for (const marks of Object.values(state.sorted)) {
        for (const [id, mark] of Object.entries(marks)) {
          if (mark === WAKE) continue;
          archivePass(this.#core, mark);
          marks[id] = WAKE;
          changed = true;
        }
      }
      if (changed) this.#saveState(mailbox.id, state);
    }
    this.#schedule(0);
  }

  close(): void {
    this.#shutdown.abort();
    this.sorter.close();
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    for (const { session } of this.#sessions.values()) session.close();
    this.#sessions.clear();
    this.#cache.clear();
  }

  #schedule(delayMs = this.#pollMs): void {
    if (!this.#started || this.#shutdown.signal.aborted || this.#polling !== null) return;
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = setTimeout(() => { this.#timer = null; void this.pollNow(); }, delayMs);
    this.#timer.unref?.();
  }

  /** One pass over every mailbox an enabled Mail trigger of an active mochi reads; tests await it. */
  pollNow(): Promise<void> {
    if (this.#polling !== null) return this.#polling;
    this.#polling = this.#poll().catch(error => this.#core.log('warn', `mail check failed: ${safe(error)}`)).finally(() => {
      this.#polling = null;
      this.#schedule();
    });
    return this.#polling;
  }

  async #poll(): Promise<void> {
    this.sorter.sweep();
    // The admin policy's `mailTriggers: false` or `mcp: false`: nothing goes to Gmail; the mails wait in the mailbox for the policy to lift.
    if (this.#core.policy.mailTriggersOff() || this.#core.policy.values.mcp === false) return;
    for (const mailbox of this.#records.list('mailbox')) {
      if (this.#shutdown.signal.aborted || this.#core.stopping) return;
      if (mailbox.status !== 'connected') continue;
      const triggers = this.#host.triggersOf(mailbox.id).filter(trigger => this.#records.find('profile', trigger.agentId)?.status === 'active');
      if (triggers.length === 0) continue;
      const retry = this.#retry.get(mailbox.id);
      if (retry !== undefined && retry.at > Date.now()) continue;
      const epoch = this.#epochs.get(mailbox.id) ?? 0;
      try {
        await this.#check(mailbox, triggers, await this.#gmail(), epoch);
        this.#retry.delete(mailbox.id);
      } catch (error) {
        // A check whose reading was dropped or started again meanwhile leaves no retry to the new one.
        if (error instanceof MailboxLost || this.#shutdown.signal.aborted || !this.#current(mailbox.id, epoch)) continue;
        // Rate limits, server errors, no answer, or a connector with no token: later, longer each time; never a tight loop.
        const delayMs = Math.min(RETRY_MAX_MS, retry ? retry.delayMs * 2 : this.#pollMs * 2);
        this.#retry.set(mailbox.id, { at: Date.now() + delayMs, delayMs });
        if (retry === undefined) this.#core.log('warn', `mailbox ${mailbox.id}: could not read it, trying again: ${safe(error)}`);
      }
    }
  }

  #session(mailbox: AgentMailbox, gmail: Gmail): GmailMcp {
    const server = this.#host.server(mailbox);
    if (server === null) throw new MailboxLost('the mailbox has no Gmail connector');
    const open = this.#sessions.get(mailbox.id);
    if (open !== undefined && open.serverId === server.id) return open.session;
    this.#endSession(mailbox.id);
    const runtime = this.#core.mcp.runtime(server);
    if (!('url' in runtime)) throw new MailboxLost('the Gmail connector is not an HTTP server');
    const session = new gmail.GmailMcp(runtime, this.#shutdown.signal);
    this.#sessions.set(mailbox.id, { serverId: server.id, session });
    return session;
  }

  /**
   * One check of a mailbox. After each answer from Google it looks again: a
   * mailbox disconnected, signed out, lost or connected again meanwhile, or
   * whose reading started again, gets nothing from it, written or delivered.
   */
  async #check(mailbox: AgentMailbox, triggers: AgentTrigger[], gmail: Gmail, epoch: number): Promise<void> {
    if (!this.#current(mailbox.id, epoch)) return;
    const session = this.#session(mailbox, gmail);
    const state = this.#state(mailbox.id);
    const now = Date.now();
    if (state.since === null) {
      this.#saveState(mailbox.id, { ...state, since: now, checkedAt: now });
      return;
    }
    const floor = Math.max(state.since, now - CATCH_UP_MS);
    const last = state.checkedAt ?? state.since;
    const full = state.fullAt === null || now - state.fullAt >= FULL_EVERY_MS;
    const after = Math.max(floor, full ? Math.min(now - FULL_MS, last - MARGIN_MS) : last - MARGIN_MS);
    const pages = full || now - last > MARGIN_MS ? FULL_PAGES : QUICK_PAGES;
    // Gmail's after: counts in seconds; spam and trash are left out of a search unless asked for, drafts always.
    // Promotions are listed all the same: every mail is taken in once, so a trigger saved later never gets an old one.
    const found = await session.search(`after:${Math.floor(after / 1000) - 1} -in:sent -in:chats`, pages);
    if (!this.#current(mailbox.id, epoch)) return;
    const noBulk = triggers.every(trigger => trigger.source.kind === 'mail' && trigger.source.filter === 'no-bulk');
    const seen = this.#state(mailbox.id).seen;
    const taken = new Set<string>();
    const fresh: { id: string; received: number }[] = [];
    let read = 0;
    let more = false;
    for (const listed of found.messages) {
      if (taken.has(listed.id) || seen[listed.id] !== undefined) continue;
      // An older mail of a thread with a new one, one never delivered, or a promotion no trigger takes: taken in without being read.
      if (gmail.neverDelivered(listed.labelIds) || (listed.date !== null && listed.date < floor - DAY) || (noBulk && listed.labelIds.includes('CATEGORY_PROMOTIONS'))) {
        taken.add(listed.id);
        continue;
      }
      if (read >= READ_MAX) { more = true; continue; }
      read += 1;
      const mail = await this.#mail(mailbox.id, listed.id, session, gmail);
      if (!this.#current(mailbox.id, epoch)) return;
      taken.add(listed.id);
      if (mail === null || mail.received < floor || gmail.neverDelivered(mail.labelIds)) continue;
      fresh.push({ id: listed.id, received: mail.received });
    }
    // Oldest first, as the mailbox received them; a search lists the newest thread first.
    const ids = fresh.sort((a, b) => a.received - b.received).map(entry => entry.id);
    this.#records.transaction(() => {
      const current = this.#state(mailbox.id);
      for (const id of taken) current.seen[id] = now;
      current.seen = keptSeen(current.seen, now);
      for (const trigger of this.#host.triggersOf(mailbox.id)) {
        const queue = current.queues[trigger.id] ?? [];
        for (const id of ids) if (!queue.includes(id) && !this.#wasDelivered(trigger.id, id)) queue.push(id);
        if (queue.length > 0) current.queues[trigger.id] = queue.slice(-QUEUE_MAX);
      }
      // A check that left mails unread looks from the same place next time.
      this.#saveState(mailbox.id, { ...current, ...(more ? {} : { checkedAt: now }), ...(full && !more ? { fullAt: now } : {}) });
      if (full) this.#withheld(mailbox.id, found.withheld, now);
    });
    await this.#offer(mailbox, triggers, session, gmail, epoch);
  }

  /** What Google withheld at a full check, but spam: counted and shown on the trigger, never read. */
  #withheld(mailboxId: string, reasons: Record<string, number>, at: number): void {
    const mailbox = this.#records.find('mailbox', mailboxId);
    if (mailbox === null) return;
    const kept = Object.fromEntries(Object.entries(reasons).filter(([reason]) => reason !== 'SPAM').sort(([a], [b]) => a.localeCompare(b)));
    const count = Object.values(kept).reduce((sum, value) => sum + value, 0);
    const next: AgentMailWithheld | undefined = count > 0 ? { count, reasons: kept, at } : undefined;
    if (JSON.stringify(mailbox.withheld?.reasons ?? null) === JSON.stringify(next?.reasons ?? null)) return;
    this.#host.update(mailbox, { withheld: next });
    this.#core.workforce.changed();
  }

  /**
   * Each trigger's queue, read and filtered, handed to the trigger: it fires,
   * groups or waits as any trigger does. With a sort, a mail goes only once
   * its sort let it through; what holds the mochi's wakes (a pause, its
   * budget, a move) holds its sorts, and its mails wait unsorted.
   */
  async #offer(mailbox: AgentMailbox, triggers: AgentTrigger[], session: GmailMcp, gmail: Gmail, epoch: number): Promise<void> {
    for (const trigger of triggers) {
      if (trigger.source.kind !== 'mail') continue;
      const { filter, triage } = trigger.source;
      const agent = this.#records.find('profile', trigger.agentId);
      if (agent === null) continue;
      const held = triage === undefined ? null : this.#core.agentRuntime.passHeld(agent, `the mail sort of "${trigger.name}"`);
      let room = SORTS_AT_ONCE - this.sorter.running(trigger.id);
      const queue = this.#state(mailbox.id).queues[trigger.id] ?? [];
      const items: AgentMailItem[] = [];
      const dropped: string[] = [];
      let read = 0;
      for (const id of queue) {
        if (items.length >= AGENT_MAIL_PER_WAKE) break;
        read += 1;
        const mail = await this.#mail(mailbox.id, id, session, gmail);
        if (!this.#current(mailbox.id, epoch)) return;
        if (mail === null || gmail.neverDelivered(mail.labelIds) || (filter === 'no-bulk' && mail.bulk)) { dropped.push(id); continue; }
        if (triage === undefined) { items.push(mail.item); continue; }
        const mark = this.#state(mailbox.id).sorted[trigger.id]?.[id];
        if (mark === WAKE) items.push(mail.item);
        else if (mark === undefined && held === null && room > 0) {
          room -= 1;
          if (this.#sort(agent, trigger, mailbox.id, mail.item, triage) === WAKE) items.push(mail.item);
        }
      }
      if (dropped.length > 0) {
        const state = this.#state(mailbox.id);
        const kept = (state.queues[trigger.id] ?? []).filter(id => !dropped.includes(id));
        if (kept.length) state.queues[trigger.id] = kept;
        else delete state.queues[trigger.id];
        const marks = state.sorted[trigger.id];
        if (marks !== undefined) for (const id of dropped) delete marks[id];
        this.#saveState(mailbox.id, state);
      }
      if (items.length === 0) continue;
      const current = this.#records.find('trigger', trigger.id);
      if (current?.enabled && current.source.kind === 'mail' && current.source.mailboxId === mailbox.id) {
        this.#store.triggers.mailArrived(current, items, queue.length - read);
      }
    }
  }

  /** Starts a mail's sort and marks it; one that cannot start marks the mail to wake the mochi, as in doubt. */
  #sort(agent: AgentProfile, trigger: AgentTrigger, mailboxId: string, mail: AgentMailItem, triage: AgentMailTriage): string {
    const mark = (value: string) => {
      const state = this.#state(mailboxId);
      (state.sorted[trigger.id] ??= {})[mail.id] = value;
      this.#saveState(mailboxId, state);
    };
    try {
      return this.sorter.start(agent, trigger, mailboxId, mail, triage, mark);
    } catch (error) {
      this.#core.log('warn', `mail sort for trigger ${trigger.id} could not start, the mail wakes the mochi: ${messageOf(error)}`);
      mark(WAKE);
      return WAKE;
    }
  }

  /**
   * A sort ended. A mail it lets through, or that it could not judge, waits
   * for the trigger's next wake; one it sets aside leaves the queue with a
   * receipt, shows on the trigger, and the mochi hears of it at its next wake
   * without being woken for it.
   */
  #sorted(run: SortRun, verdict: MailVerdict): void {
    const state = this.#state(run.mailboxId);
    const marks = state.sorted[run.triggerId];
    const trigger = this.#records.find('trigger', run.triggerId);
    // Delivered, gone from the queue, or the trigger no longer sorts: nothing to decide.
    if (marks?.[run.mailId] === undefined || marks[run.mailId] === WAKE || trigger?.source.kind !== 'mail' || trigger.source.triage === undefined) return;
    if (verdict.wake) {
      marks[run.mailId] = WAKE;
      this.#saveState(run.mailboxId, state);
      this.#schedule(0);
      return;
    }
    const entry: AgentMailSetAside = { triggerId: run.triggerId, id: run.mailId, ...run.mail, reason: verdict.reason, at: Date.now() };
    this.#records.transaction(() => {
      delete marks[run.mailId];
      const queue = (state.queues[run.triggerId] ?? []).filter(id => id !== run.mailId);
      if (queue.length) state.queues[run.triggerId] = queue;
      else delete state.queues[run.triggerId];
      this.#saveState(run.mailboxId, state);
      this.#receipt(run.triggerId, run.mailId, entry.at);
      const mailbox = this.#records.find('mailbox', run.mailboxId);
      if (mailbox !== null) {
        const aside = [...(mailbox.setAside ?? []), entry];
        const mine = aside.filter(item => item.triggerId === run.triggerId);
        const over = new Set(mine.slice(0, Math.max(0, mine.length - AGENT_MAIL_SET_ASIDE_KEPT)));
        this.#host.update(mailbox, { setAside: aside.filter(item => !over.has(item)) });
      }
    });
    this.#core.workforce.changed();
    // The trigger's owner now, which a merge may have changed while the sort ran.
    this.#core.agentRuntime.fact(trigger.agentId, {
      key: `mail-set-aside:${run.triggerId}:${run.mailId}`,
      quiet: true,
      urgent: false,
      threadIds: [],
      text: `Your Mail trigger "${trigger.name}" (${trigger.id}) set a mail aside: its sort judged it gave you nothing to do, so it did not wake you. The mail, as data: ${JSON.stringify({ from: entry.from, subject: entry.subject, date: entry.date, sort: entry.reason })}. It stays in the mailbox and on the trigger's card.`,
    });
  }

  async #mail(mailboxId: string, id: string, session: GmailMcp, gmail: Gmail): Promise<GmailMail | null> {
    const key = `${mailboxId}:${id}`;
    if (this.#cache.has(key)) return this.#cache.get(key)!;
    let mail: GmailMail | null;
    try { mail = await session.message(id); }
    catch (error) {
      if (error instanceof gmail.GmailMcpError && error.kind === 'gone') mail = null;
      else throw error;
    }
    if (this.#cache.size >= CACHE_MAX) this.#cache.delete(this.#cache.keys().next().value!);
    this.#cache.set(key, mail);
    return mail;
  }

  /** The connector's access is gone: the mailbox says so on its triggers' cards, and its mochi hears it once. */
  lost(mailbox: AgentMailbox, why: string): void {
    const current = this.#records.find('mailbox', mailbox.id);
    if (current === null || current.status !== 'connected') return;
    this.#host.update(current, { status: 'lost' });
    this.#endSession(current.id);
    this.#core.workforce.changed();
    this.#core.log('warn', `mailbox ${current.id}: connection lost: ${why}`);
    this.#core.agentRuntime.fact(current.agentId, {
      key: `mail-lost:${current.id}:${current.connectedAt ?? 0}`,
      // Its Mail triggers stop: it hears it at once, once, rather than with a routine it may not have.
      urgent: true,
      threadIds: [],
      text: `Your mailbox read through ${current.connector ?? 'the Gmail connector'} (${current.id}) lost its connection: ${why}. Its Mail triggers wait. The user signs the connector in again with Reconnect on the trigger in your settings, or in MCP Servers; you may offer the card with boite mochi mail connect ${current.id}.`,
    });
  }

  #state(id: string): MailState {
    const raw = this.#core.journal.getSetting(STATE_KEY + id) as Partial<MailState> | undefined;
    const sorted: Record<string, Record<string, string>> = {};
    if (raw?.sorted && typeof raw.sorted === 'object') {
      for (const [trigger, marks] of Object.entries(raw.sorted)) {
        if (!marks || typeof marks !== 'object') continue;
        sorted[trigger] = Object.fromEntries(Object.entries(marks).filter((entry): entry is [string, string] => typeof entry[1] === 'string'));
      }
    }
    const queues: Record<string, string[]> = {};
    if (raw?.queues && typeof raw.queues === 'object') {
      for (const [trigger, ids] of Object.entries(raw.queues)) if (Array.isArray(ids)) queues[trigger] = ids.filter((entry): entry is string => typeof entry === 'string');
    }
    const seen = raw?.seen && typeof raw.seen === 'object' ? Object.fromEntries(Object.entries(raw.seen).filter((entry): entry is [string, number] => typeof entry[1] === 'number')) : {};
    const number = (value: unknown) => typeof value === 'number' ? value : null;
    return { since: number(raw?.since), checkedAt: number(raw?.checkedAt), fullAt: number(raw?.fullAt), idleSince: number(raw?.idleSince), seen, queues, sorted };
  }

  #saveState(id: string, state: MailState): void { this.#core.journal.setSetting(STATE_KEY + id, state); }
}

/** The ids taken in within the window, the newest `SEEN_MAX`. */
function keptSeen(seen: Record<string, number>, now: number): Record<string, number> {
  const recent = Object.entries(seen).filter(([, at]) => now - at <= SEEN_KEEP_MS);
  if (recent.length > SEEN_MAX) recent.sort((a, b) => b[1] - a[1]).length = SEEN_MAX;
  return Object.fromEntries(recent);
}

/** An error's message when it is one of ours, which quote no value; its name otherwise. */
function safe(error: unknown): string {
  if (error instanceof Error && (error.name === 'GmailMcpError' || error instanceof MailboxLost)) return error.message;
  return error instanceof Error ? error.name : 'error';
}

function receipt(triggerId: string, id: string): string {
  return createHash('sha256').update(`${triggerId}:${id}`).digest('hex');
}
