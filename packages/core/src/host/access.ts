import {
  checkHostReason, HOST_ACCESS_MINUTES, HOST_COMMANDS_KEPT, HOST_PENDING_MS, HOST_TAIL_MAX, hostClosedText, hostDeniedText, hostExpiredText, hostGrantedText, isHostAccessMinutes,
  type HostAccessCard, type HostAccessMinutes, type HostCloseReason, type HostCloseReport, type HostCommand, type HostFacts, type Message, type MessagePart, type Principal, type RpcParams, type ThreadSummary,
} from '@boite/contracts';
import type { Core } from '../core.ts';
import { invalidParams, messageOf, notFound, refused } from '../errors.ts';
import { newId } from '../ids.ts';
import { agentsSocketPresent, HostRefusal, hostCall, hostFollow, type HostFollower } from './agents-socket.ts';

/**
 * Host access on approval, the Boite half: a mochi asks for administrator
 * access to this machine, the owner grants or refuses on a card, and every
 * command osd runs under the grant is written to the journal and shown on
 * that card until the grant closes. osd (the agents socket) holds the grant
 * itself; Boite asks, answers and follows.
 */

/** The cards still pending or open, by thread, kept across a restart. */
const CARDS = 'host:cards';
const CLOSE_WAIT_MS = 5_000;
const CLOSE_REASONS: readonly HostCloseReason[] = ['expired', 'revoked', 'idle', 'agent', 'thread_end', 'follower_lost', 'osd_restart', 'core_restart', 'stream_ended'];
/** What a card shows of a command, at most; the journal keeps it whole. */
const SHOWN_ARGS = 200;
const SHOWN_CHARS = 4000;
const ARG_MAX = 4000;
const CHANGED_MAX = 100;
const ALERTS_MAX = 50;

interface Held {
  card: HostAccessCard;
  messageId: string;
  partIndex: number;
  /** The commands of the grant that ran (or may have), and those that ended with a code other than 0; the card keeps only the last `HOST_COMMANDS_KEPT`. */
  total: number;
  failed: number;
  /** The exit lines received. Missing on a card saved before it was counted. */
  exited?: number;
}

type Line = Record<string, unknown>;

const str = (value: unknown, max = ARG_MAX): string | null => (typeof value === 'string' ? value.slice(0, max) : null);
const num = (value: unknown): number | null => (typeof value === 'number' && Number.isFinite(value) ? value : null);

/** The argv of a `run` line exactly as osd runs it; anything else is refused, so it is not acked and never runs. */
function argvOf(raw: unknown): string[] {
  if (!Array.isArray(raw) || raw.some(arg => typeof arg !== 'string')) throw new Error('the run line\'s argv is not a list of strings');
  return raw as string[];
}

/** The argv as the card shows it: at most `SHOWN_ARGS` arguments and `SHOWN_CHARS` characters in all, and whether that cut it. */
function shownArgv(argv: string[]): { argv: string[]; cut: boolean } {
  const shown: string[] = [];
  let room = SHOWN_CHARS;
  for (const arg of argv) {
    if (shown.length === SHOWN_ARGS || room <= 0) break;
    shown.push(arg.slice(0, room));
    room -= shown.at(-1)!.length;
  }
  return { argv: shown, cut: shown.length < argv.length || shown.some((arg, index) => arg !== argv[index]) };
}

/** The card without the error of a withdrawal BoiteOS did not confirm, once the request is answered or gone. */
function settled(card: HostAccessCard): HostAccessCard {
  const { withdrawError: _withdrawError, ...rest } = card;
  return rest;
}

/** A command with neither its exit nor a mark that none will come: the card shows it running. */
const waiting = (command: HostCommand): boolean => command.code === undefined && command.noExit === undefined;

/**
 * Marks the commands numbered below `n` still waiting for an exit as not
 * started: osd runs one command at a time and writes the exit of each that
 * started, so a later attempt means they never ran. Returns how many it marked.
 */
function notStarted(commands: HostCommand[], n: number): { commands: HostCommand[]; count: number } {
  let count = 0;
  const marked = commands.map(command => {
    if (command.n >= n || !waiting(command)) return command;
    count += 1;
    return { ...command, noExit: 'not_started' as const };
  });
  return { commands: marked, count };
}

/** osd's measured facts, as the card shows them. Alerts osd or this side left out are counted in `alertsMore`. */
function factsOf(raw: unknown, reply: Line): HostFacts {
  const facts = raw !== null && typeof raw === 'object' && !Array.isArray(raw) ? raw as Line : {};
  const alerts = Array.isArray(facts.alerts) ? facts.alerts.flatMap(alert => (typeof alert === 'string' ? [alert.slice(0, 500)] : [])) : [];
  return {
    thread: str(facts.thread, 200) ?? str(reply.thread, 200) ?? '',
    project: str(facts.project, 200) ?? str(reply.project, 200) ?? '',
    uid: num(facts.uid),
    diskUsedPercent: num(facts.disk_used_pct),
    diskFreeBytes: num(facts.disk_free_bytes),
    alerts: alerts.slice(0, ALERTS_MAX),
    alertsMore: Math.max(0, Math.floor(num(facts.alerts_more) ?? 0)) + Math.max(0, alerts.length - ALERTS_MAX),
    session: str(facts.agent, 200) ?? str(facts.session, 200),
  };
}

/**
 * The changed watch-list entries as lines: BoiteOS sends `{path, change}` objects
 * (`added`, `removed`, `modified`) and counts the ones it left out in `changed_more`.
 * An entry in a shape this does not know is still shown, never dropped.
 */
function changedOf(report: Line): string[] {
  const entries = Array.isArray(report.changed) ? report.changed : [];
  const lines = entries.map(entry => {
    if (typeof entry === 'string') return entry;
    const change = entry !== null && typeof entry === 'object' ? entry as Line : {};
    const path = str(change.path, 400);
    if (path === null) return JSON.stringify(entry) ?? 'unreadable entry';
    return `${str(change.change, 40) ?? 'changed'} ${path}`;
  }).map(line => line.slice(0, 500)).slice(0, CHANGED_MAX);
  const more = (num(report.changed_more) ?? 0) + Math.max(0, entries.length - CHANGED_MAX);
  return more > 0 ? [...lines, `+${more} more`] : lines;
}

function reportOf(raw: unknown): HostCloseReport | null {
  if (raw === null || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const report = raw as Line;
  return {
    changed: changedOf(report),
    commands: num(report.commands) ?? 0,
    failed: num(report.failed) ?? 0,
    freeBytesBefore: num(report.free_bytes_before),
    freeBytesAfter: num(report.free_bytes_after),
  };
}

function partOf(card: HostAccessCard): MessagePart {
  const { threadId: _threadId, ...rest } = card;
  return { type: 'host-access', ...rest };
}

export class HostAccess {
  /** How long a request waits for the owner; osd drops it after the same time. Tests shorten it. */
  pendingMs = HOST_PENDING_MS;
  readonly #core: Core;
  readonly #cards = new Map<string, Held>();
  readonly #followers = new Map<string, HostFollower>();
  readonly #timers = new Map<string, ReturnType<typeof setTimeout>>();
  /** Closes waiting for the stream's close line, by request. */
  readonly #closing = new Map<string, () => void>();
  /** Threads whose request is on its way to osd, and requests whose answer is. */
  readonly #busy = new Set<string>();
  #off: (() => void) | null = null;
  #stopped = false;

  constructor(core: Core) { this.#core = core; }

  /** The thread's pending request or open grant. */
  status(threadId: string): HostAccessCard | null { return this.#cards.get(threadId)?.card ?? null; }

  list(): HostAccessCard[] { return [...this.#cards.values()].map(held => held.card); }

  /** Why this thread may not ask, as one line, or null when it may. */
  #refusal(thread: ThreadSummary): string | null {
    if (thread.archived) return 'host access: this conversation is archived';
    if (thread.parentThreadId) return 'host access: a subagent never asks; its mochi asks from its own conversation';
    const agentId = this.#core.workforce.resident.ownerOf(thread.id);
    if (agentId === null || this.#core.workforce.sessionOf(agentId)?.threadId !== thread.id) {
      return 'host access: only a mochi asks, from its own conversation; an ordinary or entrusted conversation never does';
    }
    const profile = this.#core.workforce.records.get('profile', agentId);
    if (profile.hostAccess !== true) return `host access: ${profile.name} may not ask; the owner turns on "May ask for access to this machine" in its settings`;
    if (!agentsSocketPresent()) return 'host access: this machine has no agents socket; only BoiteOS grants access to the machine';
    const held = this.#cards.get(thread.id);
    if (held !== undefined) return `host access: this conversation already has a ${held.card.status === 'open' ? 'grant open' : 'request pending'} (${held.card.hostId})`;
    if (this.#busy.has(thread.id)) return 'host access: this conversation is already asking';
    return null;
  }

  /** `host.request`: checks the caller may ask, asks osd, and draws the card for the owner. */
  async request(params: RpcParams<'host.request'>): Promise<{ requestId: string; hostId: string; expiresAt: number }> {
    const reason = checkHostReason(params.reason);
    if (!reason.ok) throw invalidParams(reason.message, { field: 'reason' });
    if (params.minutes !== undefined && !isHostAccessMinutes(params.minutes)) throw invalidParams(`minutes: expected one of ${HOST_ACCESS_MINUTES.join(', ')}`, { field: 'minutes' });
    const minutes: HostAccessMinutes = params.minutes ?? 15;
    const thread = this.#core.threads.require(params.threadId);
    const refusal = this.#refusal(thread);
    if (refusal !== null) throw refused(refusal);
    if (this.#core.journal.lastTurn(thread.id) === null) throw refused('host access: the conversation has no turn to draw the card in yet');
    this.#busy.add(thread.id);
    let reply: Line;
    try {
      reply = await hostCall({ do: 'open-request', boite_thread: thread.id, minutes, reason: reason.value });
    } catch (error) {
      throw refused(`host access: ${error instanceof HostRefusal ? `the machine refused: ${error.message}` : messageOf(error)}`);
    } finally { this.#busy.delete(thread.id); }
    const hostId = str(reply.id, 100);
    if (hostId === null || hostId === '') throw refused('host access: the machine answered without a request id');
    const now = Date.now();
    const card: HostAccessCard = {
      requestId: newId('hst_'), threadId: thread.id, hostId, reason: reason.value, suggestedMinutes: minutes,
      facts: factsOf(reply.facts, reply), status: 'pending', createdAt: now, expiresAt: now + this.pendingMs, grant: null,
    };
    const turn = this.#core.journal.runningTurn(thread.id) ?? this.#core.journal.lastTurn(thread.id);
    const message: Message = { id: newId('msg_'), threadId: thread.id, turnId: turn!.id, role: 'assistant', parts: [partOf(card)], state: 'complete', createdAt: now };
    const held: Held = { card, messageId: message.id, partIndex: 0, total: 0, failed: 0, exited: 0 };
    this.#core.bus.afterCommit(() => this.#core.journal.db.transaction(() => {
      this.#core.journal.append({ type: 'message.started', threadId: thread.id, version: 1, payload: message }, () => this.#core.journal.putMessage(message));
      this.#cards.set(thread.id, held);
      this.#core.journal.append({ type: 'host.request', threadId: thread.id, version: 1, payload: { requestId: card.requestId, hostId, minutes, reason: card.reason } }, () => this.#persist());
      this.#core.bus.emit('message.started', message);
      this.#core.bus.emit('message.completed', { threadId: thread.id, messageId: message.id, state: 'complete' });
      this.#emitUpdated(card);
    })());
    this.#arm(held);
    this.#log('host.requested', `Host access requested (${hostId})`, card, { minutes });
    return { requestId: card.requestId, hostId, expiresAt: card.expiresAt };
  }

  /**
   * `host.answer`: the owner's, from the app, the owner CLI or a paired
   * device. An agent, a plugin or anything answering on someone else's behalf
   * is refused here as well as by access.ts.
   */
  async answer(params: RpcParams<'host.answer'>, by: Principal): Promise<{ access: HostAccessCard }> {
    if (by !== 'owner' && by !== 'session') throw refused('only the owner answers a host access card');
    const held = this.#cards.get(params.threadId);
    if (held === undefined || held.card.requestId !== params.requestId) throw notFound(`host access: no pending request ${params.requestId} on this conversation`);
    if (held.card.status !== 'pending') throw refused(`host access: request ${held.card.hostId} is already ${held.card.status}`);
    if (params.decision !== 'grant' && params.decision !== 'deny') throw invalidParams('decision: expected grant or deny', { field: 'decision' });
    const minutes = params.minutes ?? held.card.suggestedMinutes;
    if (!isHostAccessMinutes(minutes)) throw invalidParams(`minutes: expected one of ${HOST_ACCESS_MINUTES.join(', ')}`, { field: 'minutes' });
    if (this.#busy.has(held.card.requestId)) throw refused(`host access: request ${held.card.hostId} is already being answered`);
    this.#busy.add(held.card.requestId);
    try {
      if (params.decision === 'deny') {
        await this.#call({ do: 'deny', id: held.card.hostId });
        this.#disarm(held.card.requestId);
        this.#settle(held, 'host.deny', { ...held.card, status: 'denied' }, hostDeniedText(held.card.hostId));
        this.#log('host.denied', `Host access refused (${held.card.hostId})`, held.card, { by });
        return { access: held.card };
      }
      const reply = await this.#call({ do: 'grant', id: held.card.hostId, minutes, by: held.card.requestId });
      const untilUnix = num(reply.until_unix) ?? Math.floor(Date.now() / 1000) + minutes * 60;
      this.#disarm(held.card.requestId);
      // osd runs no command until a follower is attached: the card is open first, so no line is missed, and the agent is told once the stream answered.
      const follower = this.#follow(held);
      this.#write(held, 'host.grant', { ...settled(held.card), status: 'open', grant: { id: held.card.hostId, untilUnix, minutes, commands: [] } }, { minutes, untilUnix });
      if (!await follower.attached) this.#core.log('warn', `host access ${held.card.hostId}: the follow stream sent nothing yet`, { source: 'host', event: 'host.follow.slow', threadId: held.card.threadId });
      if (this.#cards.get(held.card.threadId) === held) this.#deliver(held.card.threadId, hostGrantedText(held.card.hostId, minutes, untilUnix));
      this.#log('host.granted', `Host access granted (${held.card.hostId}) for ${minutes} min`, held.card, { by, minutes });
      return { access: held.card };
    } finally {
      this.#busy.delete(held.card.requestId);
      // The expiry skips a request while its answer is under way: one that failed waits again, and expires at once when its time has come.
      if (this.#cards.get(held.card.threadId) === held && held.card.status === 'pending') this.#arm(held);
    }
  }

  /**
   * `host.close`: the owner, a paired device or the thread's own agent (access.ts
   * binds an agent to its thread). A pending request is withdrawn; an open grant
   * is revoked, and closes with osd's report when its stream says so in time.
   * A revoke osd refuses or never answers closes nothing: an open card stays
   * open with the reason until osd's close line comes or the stream ends, and a
   * pending one stays pending with the reason until it is answered or expires.
   */
  async close(params: RpcParams<'host.close'>, by: Principal): Promise<{ closed: boolean; access: HostAccessCard | null; reason?: string }> {
    if (by === 'plugin') throw refused('only the owner or the conversation\'s own mochi closes host access');
    const held = this.#cards.get(params.threadId);
    if (held === undefined || (params.requestId !== undefined && held.card.requestId !== params.requestId)) return { closed: false, access: null };
    if (held.card.status === 'pending') {
      this.#disarm(held.card.requestId);
      try { await this.#call({ do: 'revoke', id: held.card.hostId }); } catch (error) {
        const reason = messageOf(error);
        this.#core.log('warn', `host access ${held.card.hostId}: withdrawal failed: ${reason}`, { source: 'host', event: 'host.withdraw.failed', threadId: held.card.threadId });
        if (this.#cards.get(params.threadId) === held && held.card.status === 'pending') {
          // Still pending: it waits for its answer or its time again, first, so a refused journal write cannot leave it there for ever.
          this.#arm(held);
          this.#write(held, 'host.withdraw_failed', { ...held.card, withdrawError: reason }, { reason, by });
        }
        return { closed: false, access: held.card, reason };
      }
      if (this.#cards.get(params.threadId) === held && held.card.status === 'pending') this.#settle(held, 'host.withdraw', { ...held.card, status: 'withdrawn' }, null);
      this.#log('host.withdrawn', `Host access request withdrawn (${held.card.hostId})`, held.card, { by });
      return { closed: true, access: held.card };
    }
    try { await this.#call({ do: 'revoke', id: held.card.hostId }); } catch (error) {
      const reason = messageOf(error);
      this.#core.log('warn', `host access ${held.card.hostId}: revoke failed: ${reason}`, { source: 'host', event: 'host.revoke.failed', threadId: held.card.threadId });
      const grant = held.card.grant;
      if (this.#cards.get(params.threadId) === held && held.card.status === 'open' && grant !== null) {
        this.#write(held, 'host.close_failed', { ...held.card, grant: { ...grant, closeError: reason } }, { reason, by });
      }
      return { closed: false, access: held.card, reason };
    }
    if (this.#cards.get(params.threadId) === held) {
      let timer: ReturnType<typeof setTimeout> | undefined;
      await new Promise<void>(resolve => {
        this.#closing.set(held.card.requestId, resolve);
        timer = setTimeout(resolve, CLOSE_WAIT_MS);
      });
      clearTimeout(timer);
      this.#closing.delete(held.card.requestId);
    }
    // osd confirmed the revoke: the grant is closed even when its close line is late.
    if (this.#cards.get(params.threadId) === held) this.#finish(held, 'revoked', null);
    return { closed: true, access: held.card };
  }

  /** Restores the cards a restart left: pending ones wait again, open ones are revoked, as osd may have closed them unseen. */
  start(): void {
    this.#off = this.#core.bus.onAny((name, payload) => {
      if (name === 'thread.updated' && (payload as ThreadSummary).archived) this.#threadEnded((payload as ThreadSummary).id);
      else if (name === 'thread.removed') this.#threadEnded(String((payload as { threadId?: string; id?: string }).threadId ?? (payload as { id?: string }).id));
    });
    const saved = this.#core.journal.getSetting(CARDS) as Held[] | undefined;
    if (!Array.isArray(saved)) return;
    for (const held of saved) this.#cards.set(held.card.threadId, held);
    for (const held of saved) {
      if (held.card.status === 'pending') {
        if (held.card.expiresAt <= Date.now()) this.#expire(held);
        else this.#arm(held);
      } else if (held.card.status === 'open') {
        void hostCall({ do: 'revoke', id: held.card.hostId }).catch(() => undefined);
        this.#finish(held, 'core_restart', null);
      }
    }
  }

  stop(): void {
    this.#stopped = true;
    this.#off?.();
    for (const follower of this.#followers.values()) follower.close();
    this.#followers.clear();
    for (const timer of this.#timers.values()) clearTimeout(timer);
    this.#timers.clear();
    for (const resolve of this.#closing.values()) resolve();
  }

  async #call(host: Line): Promise<Line> {
    try { return await hostCall(host); } catch (error) {
      throw refused(`host access: ${error instanceof HostRefusal ? `the machine refused: ${error.message}` : messageOf(error)}`);
    }
  }

  /**
   * The thread was archived or removed. A pending request is marked withdrawn
   * at once, without waiting for BoiteOS to confirm the revoke: if the revoke
   * fails, BoiteOS still holds the request until it expires there. An open
   * grant goes through `close`, which waits for the revoke.
   */
  #threadEnded(threadId: string): void {
    const held = this.#cards.get(threadId);
    if (held === undefined || this.#stopped) return;
    if (held.card.status === 'pending') {
      this.#disarm(held.card.requestId);
      void hostCall({ do: 'revoke', id: held.card.hostId }).catch(() => undefined);
      this.#settle(held, 'host.withdraw', { ...held.card, status: 'withdrawn' }, null);
    } else void this.close({ threadId, requestId: held.card.requestId }, 'owner').catch(() => undefined);
  }

  #arm(held: Held): void {
    const id = held.card.requestId;
    clearTimeout(this.#timers.get(id));
    this.#timers.set(id, setTimeout(() => {
      this.#timers.delete(id);
      const current = this.#cards.get(held.card.threadId);
      if (current?.card.requestId === id && current.card.status === 'pending' && !this.#busy.has(id)) this.#expire(current);
    }, Math.max(0, held.card.expiresAt - Date.now())));
  }

  #disarm(requestId: string): void {
    clearTimeout(this.#timers.get(requestId));
    this.#timers.delete(requestId);
  }

  #expire(held: Held): void {
    this.#settle(held, 'host.expire', { ...held.card, status: 'expired' }, hostExpiredText(held.card.hostId));
    this.#log('host.expired', `Host access request expired (${held.card.hostId})`, held.card);
  }

  #follow(held: Held): HostFollower {
    const requestId = held.card.requestId;
    const threadId = held.card.threadId;
    const follower = hostFollow(held.card.hostId, line => {
      let stored: number | null;
      try { stored = this.#line(requestId, threadId, line); } catch (error) {
        // Not in the journal, so not acked: osd refuses to start that command.
        this.#core.log('warn', `host access ${held.card.hostId}: a ${String(line.ev)} line was not stored: ${messageOf(error)}`, { source: 'host', event: 'host.store.failed', threadId });
        return;
      }
      if (stored !== null) follower.ack(stored);
    }, () => {
      this.#followers.delete(requestId);
      const current = this.#cards.get(held.card.threadId);
      if (this.#stopped || current?.card.requestId !== requestId || current.card.status !== 'open') return;
      // No close line: the grant cannot be watched any more, so it is closed on both sides.
      void hostCall({ do: 'revoke', id: current.card.hostId }).catch(() => undefined);
      this.#finish(current, 'stream_ended', null);
    });
    this.#followers.set(requestId, follower);
    return follower;
  }

  #deliver(threadId: string, text: string): void {
    this.#core.bus.afterCommit(() => this.#core.journal.db.transaction(() => this.#core.threads.deferred.saveAnswer(threadId, text))());
    this.#core.threads.deferred.deliverAnswer(threadId, text);
  }

  /**
   * One line of the follow stream: `open`, `run`, `exit` or `close`. Returns
   * the number of a `run` line once its command is in the journal, which the
   * caller acks; throws when the journal refused it.
   */
  #line(requestId: string, threadId: string, line: Line): number | null {
    const held = this.#cards.get(threadId);
    if (this.#stopped || held?.card.requestId !== requestId || held.card.status !== 'open' || held.card.grant === null) return null;
    const grant = held.card.grant;
    if (line.ev === 'run') {
      const n = num(line.n);
      if (n === null) return null;
      // The journal holds the command whole, as osd will run it: the ack says so. Only the card shortens it.
      const argv = argvOf(line.argv);
      const cwd = typeof line.cwd === 'string' ? line.cwd : '/';
      const shown = shownArgv(argv);
      const command: HostCommand = { n, argv: shown.argv, ...(shown.cut ? { argvCut: true as const } : {}), cwd: cwd.slice(0, ARG_MAX), atUnixMs: num(line.at_unix_ms) ?? Date.now() };
      // osd runs one command at a time and numbers each attempt anew: an earlier one with no exit never started.
      // A number seen again (an osd that reused it) replaces the attempt that never started.
      const replaced = grant.commands.filter(earlier => earlier.n === n && waiting(earlier)).length;
      const marked = notStarted(grant.commands.filter(earlier => earlier.n !== n), n);
      this.#write(held, 'host.run', { ...held.card, grant: { ...grant, commands: [...marked.commands, command].slice(-HOST_COMMANDS_KEPT) } }, { n, argv, cwd });
      held.total += 1 - marked.count - replaced;
      return n;
    } else if (line.ev === 'exit') {
      const n = num(line.n);
      const code = num(line.code);
      if (n === null) return null;
      const tail = str(line.tail, Number.MAX_SAFE_INTEGER);
      const done = (command: HostCommand): HostCommand => ({
        ...command, ...(code === null ? {} : { code }), ...(num(line.ms) === null ? {} : { ms: num(line.ms)! }), ...(tail === null ? {} : { tail: tail.slice(-HOST_TAIL_MAX) }),
      });
      const marked = notStarted(grant.commands, n);
      this.#write(held, 'host.exit', { ...held.card, grant: { ...grant, commands: marked.commands.map(command => (command.n === n ? done(command) : command)) } }, { n, code, ms: num(line.ms) });
      held.total -= marked.count;
      held.exited = (held.exited ?? 0) + 1;
      if (code !== 0) held.failed += 1;
    } else if (line.ev === 'close') {
      const reason = CLOSE_REASONS.find(known => known === line.reason) ?? 'revoked';
      this.#finish(held, reason, reportOf(line.report));
    } else if (line.ev === 'open') {
      const untilUnix = num(line.until_unix);
      if (untilUnix !== null && untilUnix !== grant.untilUnix) this.#write(held, 'host.open', { ...held.card, grant: { ...grant, untilUnix } }, { untilUnix });
    }
    return null;
  }

  /**
   * The grant closed: the card says why with osd's report, and the agent is
   * told. A command still waiting for its exit never gets one: it did not
   * start when osd's report counts no more commands run than exits received,
   * and it is unknown otherwise (no report, or one that ended without its exit).
   */
  #finish(held: Held, reason: HostCloseReason, report: HostCloseReport | null): void {
    this.#followers.get(held.card.requestId)?.close();
    this.#followers.delete(held.card.requestId);
    const { closeError: _closeError, ...grant } = held.card.grant ?? { id: held.card.hostId, untilUnix: 0, minutes: held.card.suggestedMinutes, commands: [] };
    const allExited = report !== null && report.commands <= (held.exited ?? 0);
    const commands = grant.commands.map(command => (waiting(command) ? { ...command, noExit: allExited ? 'not_started' as const : 'unknown' as const } : command));
    if (allExited) held.total -= grant.commands.filter(waiting).length;
    this.#settle(held, 'host.close', { ...held.card, status: 'closed', grant: { ...grant, commands, closed: { reason, report } } }, hostClosedText(held.card.hostId, reason, held.total, held.failed), { reason, report });
    this.#closing.get(held.card.requestId)?.();
    this.#log('host.closed', `Host access closed (${held.card.hostId}): ${reason}`, held.card, { reason, commands: held.total, failed: held.failed, changed: report?.changed.length ?? 0 });
  }

  /** The card's last state: it leaves the cards still watched, and `text` goes to the agent. */
  #settle(held: Held, event: string, card: HostAccessCard, text: string | null, payload: Record<string, unknown> = {}): void {
    this.#cards.delete(held.card.threadId);
    this.#write(held, event, settled(card), payload, text);
    if (text !== null) this.#core.threads.deferred.deliverAnswer(card.threadId, text);
  }

  /**
   * Writes the card's new state into its message part and the journal, then
   * tells the devices. A write the journal refuses throws and leaves the card
   * as it was, so nothing shows what was not stored.
   */
  #write(held: Held, event: string, card: HostAccessCard, payload: Record<string, unknown>, answer: string | null = null): void {
    const before = held.card;
    held.card = card;
    const part = partOf(card);
    const journal = this.#core.journal;
    try {
      this.#core.bus.afterCommit(() => journal.db.transaction(() => {
        journal.append({ type: 'message.part', threadId: card.threadId, version: 1, payload: { messageId: held.messageId, partIndex: held.partIndex, part } }, () => journal.setMessagePart(held.messageId, held.partIndex, part));
        journal.append({ type: event, threadId: card.threadId, version: 1, payload: { requestId: card.requestId, hostId: card.hostId, ...payload } }, () => {
          this.#persist();
          if (answer !== null) this.#core.threads.deferred.saveAnswer(card.threadId, answer);
        });
        this.#core.bus.emit('message.part', { threadId: card.threadId, messageId: held.messageId, partIndex: held.partIndex, part });
        this.#emitUpdated(card);
      })());
    } catch (error) {
      held.card = before;
      throw error;
    }
  }

  #emitUpdated(card: HostAccessCard): void {
    this.#core.bus.emit('host.updated', { threadId: card.threadId, requestId: card.requestId, status: card.status, grant: card.grant, ...(card.withdrawError === undefined ? {} : { withdrawError: card.withdrawError }) });
  }

  #persist(): void {
    if (this.#cards.size === 0) this.#core.journal.deleteSetting(CARDS);
    else this.#core.journal.setSetting(CARDS, [...this.#cards.values()]);
  }

  #log(event: string, message: string, card: HostAccessCard, data: Record<string, unknown> = {}): void {
    this.#core.logs.info(message, { source: 'host', event, threadId: card.threadId, data: { requestId: card.requestId, hostId: card.hostId, ...data } });
  }
}
