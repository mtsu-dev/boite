/*
 * This machine's side of a bot of another machine of the group that looks
 * after projects here (`group-bots.ts` is the bot's side). The owner turns
 * `groupBots` on in Settings, Machines; while it is off every `bot.*` request
 * is refused and nothing is sent. This machine's word is the one that counts:
 * modern leases identify the mochi, older ones limit it to named projects.
 * This machine checks membership and the current set of open projects.
 *
 * A personal mochi can list, read, steer with letters marked as
 * its own, answer questions, archive, mark done, stop, rename, move between
 * its projects, start a thread in one of them (`bot.start`, on the bot's desk
 * here at once). Deleting threads, tool permissions and settings are never
 * asked of this machine: there is no operation for them.
 *
 * Events from followed threads wait in a
 * bounded outbox per machine while it is away and leave once it answers.
 */
import type { AgentLetter, AgentSpawn, CoordinationPeer, PermissionRequest, Project, ProjectId, ProjectThreadRow, QuestionRequest, ThreadId, ThreadSummary, Turn } from '@boite/contracts';
import type { Core } from '../core.ts';
import { RESIDENT_LETTER_TTL_MS } from '../coordination-letter.ts';
import { MAX_ANSWER, MAX_BODY, PeerRefusal, type BotOperation } from '../coordination-wire.ts';
import { invalidParams, messageOf, refused } from '../errors.ts';
import { checkStartFields } from '../threads/group-spawn.ts';
import type { Steward } from './projects.ts';
import { answersMochi, restartsAlone } from './wake-pace.ts';

/** What this machine answers while its owner has not let the bots of the group look after its projects. */
export const GROUP_BOTS_OFF = 'groupBots is off on this machine';
const LEASE = 'group-bots:lease:';
const OUTBOX = 'group-bots:outbox:';
/** Events kept per machine while it is away; the oldest leave first. */
export const OUTBOX_MAX = 100;
const FLUSH_MS = 300;
const RETRY_MS = [5_000, 15_000, 60_000, 300_000];
const TEXT_MAX = 1_500;

/** A bot's identity, subscriptions and legacy project scope. `v` orders the leases one core sends. */
export interface BotLease {
  agentId: string;
  /** The bot's own thread on its machine: its letters here come from it. */
  threadId: ThreadId;
  name: string;
  projectIds: ProjectId[];
  /**
   * A personal mochi of the same owner: every open project here that is not
   * drafts, read here at each request, whatever `projectIds` says. Its core
   * sends no attribution; an older core sends `projectIds` alone.
   */
  all?: true;
  /** The threads here the bot started or watches on purpose: their events can wake it. */
  watched: ThreadId[];
  /** A message or action alone sends facts to the next routine. */
  touched?: ThreadId[];
  /** Local to the host, until a lease confirms the touch or its letter expires. `v` is the lease the request came with. */
  pendingTouches?: { id: ThreadId; until: number; v?: number }[];
  /**
   * Threads `bot.start` made here that the bot's core has not listed among its
   * own yet, kept only here: a lost answer or a restart of either side must not
   * leave one off the desk, so the leases the bot sends keep them watched and
   * a sync's answer gives them back, until a lease of the bot lists them.
   */
  started?: ThreadId[];
  /** Threads the bot's owner or the bot took off its desk: a start of them this machine still holds is let go. */
  dropped?: ThreadId[];
  /** When each `dropped` thread was let go, on the scale of `v`: a touch by a later request still holds. */
  droppedAt?: number[];
  v: number;
}

// Leases and desk snapshots survive process restarts and clock adjustments.
export function nextBotVersion(core: Core): number {
  const key = 'group-bots:version';
  const last = core.journal.getSetting(key);
  const next = Math.max(Date.now(), typeof last === 'number' ? last + 1 : 1);
  core.journal.setSetting(key, next);
  return next;
}

export const DESK_PAGE = 500;
/** The most mochis of one machine another machine keeps a lease for. */
export const LEASES_MAX = 200;
/** Their bytes in one request: sealed, they stay under the body a member accepts. */
export const LEASES_BYTES = Math.floor(MAX_BODY / 2);
interface DeskPage {
  revision: number;
  deskCursor?: string;
  projects?: { id: string; name: string }[];
  rows: ProjectThreadRow[];
  deskRows: { agents: string[]; row: ProjectThreadRow; purged?: true }[];
  started: { agentId: string; row: ProjectThreadRow }[];
}

/** One event for one bot, as its core turns it into a fact. */
export interface BotEvent {
  agentId: string;
  kind: 'turn' | 'ask' | 'permission' | 'row';
  /** Unique per event: a retry never wakes the bot twice. */
  key: string;
  row: ProjectThreadRow;
  /** The bot started that thread and its core has not listed it yet: it goes on the desk there. */
  started?: true;
  /** A permanent removal, unlike a move, archive or deletion the owner can undo. */
  purged?: true;
  status?: Turn['status'];
  answer?: string | null;
  /** The turn answered a letter from the bot itself: it is told after the first step of its pace, not the thread's (`wake-pace.ts`). */
  mochi?: true;
  question?: { id: string; text: string; options: { id: string; label: string }[] };
  permission?: { tool: string; description: string | null };
}

const cut = (value: string, max: number): string => (value.length > max ? `${value.slice(0, max - 20)}\n[Truncated.]` : value);
/** A sealed request grows by its encryption and base64: a batch keeps well under the body a member accepts. */
const BATCH_BYTES = Math.floor(MAX_BODY * 3 / 8);
/** The oldest events that fit one request; the rest go with the next. */
export function batchOf(events: BotEvent[]): BotEvent[] {
  const batch: BotEvent[] = [];
  let size = 0;
  for (const event of events) {
    const bytes = Buffer.byteLength(JSON.stringify(event));
    if (batch.length > 0 && size + bytes > BATCH_BYTES) break;
    batch.push(event);
    size += bytes;
  }
  return batch;
}
/** The leases one request carries: those that follow threads there first, within `LEASES_MAX` and `LEASES_BYTES`. */
export function leasesOf(leases: BotLease[]): BotLease[] {
  const follows = (lease: BotLease): number => subscriptions(lease).length > 0 ? 1 : 0;
  const kept: BotLease[] = [];
  let size = 0;
  for (const lease of leases.toSorted((a, b) => follows(b) - follows(a))) {
    const bytes = Buffer.byteLength(JSON.stringify(lease));
    if (kept.length >= LEASES_MAX) break;
    if (size + bytes > LEASES_BYTES) continue;
    kept.push(lease);
    size += bytes;
  }
  return kept;
}
const textOf = (value: unknown, field: string, max: number): string => {
  if (typeof value !== 'string' || value.length === 0 || value.length > max) throw invalidParams(`${field}: expected 1 to ${max} characters`);
  return value;
};
/** The options a bot picked: the question itself then checks they are its own. */
const optionIdsOf = (value: unknown): string[] => {
  if (!Array.isArray(value) || value.length > 64) throw invalidParams('bot.answer.optionIds: expected at most 64 option ids');
  return value.map((id, index) => textOf(id, `bot.answer.optionIds[${index}]`, 128));
};
/** A lease as the bot's core sent it, checked field by field. */
function checkLease(value: unknown, field = 'lease'): BotLease {
  const raw = (value ?? {}) as Record<string, unknown>;
  const list = (entry: unknown, name: string, max: number): string[] => {
    if (!Array.isArray(entry) || entry.length > max) throw invalidParams(`${field}.${name}: expected at most ${max} ids`);
    return entry.map((id, index) => textOf(id, `${field}.${name}[${index}]`, 128));
  };
  if (typeof raw.v !== 'number' || !Number.isSafeInteger(raw.v)) throw invalidParams(`${field}.v: expected an integer`);
  if (raw.all !== undefined && raw.all !== true) throw invalidParams(`${field}.all: expected true or absent`);
  const { dropped, droppedAt } = raw;
  if (droppedAt !== undefined && (!Array.isArray(droppedAt) || !Array.isArray(dropped) || droppedAt.length !== dropped.length || !droppedAt.every(Number.isSafeInteger))) {
    throw invalidParams(`${field}.droppedAt: expected one integer for each id of ${field}.dropped`);
  }
  return {
    agentId: textOf(raw.agentId, `${field}.agentId`, 160),
    threadId: textOf(raw.threadId, `${field}.threadId`, 128),
    name: textOf(raw.name, `${field}.name`, 100),
    projectIds: list(raw.projectIds, 'projectIds', 50),
    ...(raw.all === true ? { all: true as const } : {}),
    watched: list(raw.watched, 'watched', 200),
    ...(raw.touched === undefined ? {} : { touched: list(raw.touched, 'touched', 200) }),
    // A bot's core older than these fields sends none.
    ...(dropped === undefined ? {} : { dropped: list(dropped, 'dropped', 200) }),
    ...(droppedAt === undefined ? {} : { droppedAt: droppedAt as number[] }),
    v: raw.v,
  };
}

/** Whether the bot let `id` go after the request of lease `v` touched it. Without both versions, letting go wins. */
function letGo(lease: BotLease, id: ThreadId, v: number | undefined): boolean {
  const index = lease.dropped?.indexOf(id) ?? -1;
  return index >= 0 && (lease.droppedAt?.[index] ?? Infinity) > (v ?? -Infinity);
}

function subscriptions(lease: BotLease): ThreadId[] {
  return [...lease.watched, ...(lease.touched ?? [])];
}

/** No details about a thread that is no longer in scope, even its new project. */
function unavailableRow(id: ThreadId): ProjectThreadRow {
  return { id, title: '', projectId: null, project: null, status: 'idle', archived: false, branch: null,
    questions: 0, permissions: 0, pullRequest: null, updatedAt: 0, lastCompletedAt: null };
}

export class GroupBotHost {
  readonly #off: () => void;
  #closed = false;
  readonly #timers = new Map<string, ReturnType<typeof setTimeout>>();
  readonly #attempts = new Map<string, number>();
  readonly #sending = new Set<string>();
  readonly #projectState = new Map<ProjectId, string>();
  #startup: ReturnType<typeof setTimeout> | null;

  readonly #core: Core;
  constructor(core: Core) {
    this.#core = core;
    // Other machines hear only what committed.
    this.#off = core.bus.onCommitted((name, payload) => {
      if (this.#closed || core.journal.isClosed()) return;
      try {
        if (name === 'turn.finished') this.#onTurn(payload as Turn);
        else if (name === 'question.asked') this.#onQuestion(payload as QuestionRequest);
        else if (name === 'permission.requested') this.#onPermission(payload as PermissionRequest);
        else if (name === 'thread.updated' || name === 'thread.created') this.#onRow((payload as ThreadSummary).id);
        else if (name === 'thread.removed') {
          const removed = payload as { threadId: ThreadId; undoable?: boolean };
          this.#onRow(removed.threadId, !removed.undoable);
        } else if (name === 'project.updated' || name === 'project.added') this.#onProject(payload as Project);
        else if (name === 'project.removed') this.#projectState.delete((payload as { projectId: ProjectId }).projectId);
      } catch (error) {
        core.log('warn', `group mochi event after ${name}: ${messageOf(error)}`);
      }
    });
    // A restart: the bots' desks learn how their threads stand here now, and what waited goes.
    // The store that builds this host is not `core.workforce` yet: the rows are read once it is.
    this.#startup = setTimeout(() => {
      this.#startup = null;
      // A core that crashed while starting closed its journal without closing this host.
      if (this.#closed || core.journal.isClosed()) return;
      try {
        if (this.allowed()) for (const coreId of this.#coreIds()) this.#hello(coreId);
      } catch (error) {
        core.log('warn', `group mochi startup: ${messageOf(error)}`);
      }
    }, 0);
  }

  close(): void {
    this.#closed = true;
    this.#off();
    if (this.#startup !== null) clearTimeout(this.#startup);
    for (const timer of this.#timers.values()) clearTimeout(timer);
    this.#timers.clear();
  }

  allowed(): boolean { return this.#core.settings.get().groupBots === true; }

  /**
   * The owner turned `groupBots` on or off. Off cuts at once: every request
   * is refused from now, waiting events are dropped and the bots' letters not
   * yet read go nowhere. The leases stay, so turning it on again needs no
   * new grant from the bots' owner.
   */
  allowedChanged(on: boolean): void {
    this.#projectState.clear();
    if (on) { for (const coreId of this.#coreIds()) this.#hello(coreId); return; }
    for (const coreId of this.#coreIds()) {
      this.#core.journal.deleteSetting(`${OUTBOX}${coreId}`);
      const timer = this.#timers.get(coreId);
      if (timer) clearTimeout(timer);
      this.#timers.delete(coreId);
      this.#attempts.delete(coreId);
    }
    this.#core.coordination.residentRevoked(undefined, 'groupBots was turned off on this machine');
  }

  // -- who may do what ---------------------------------------------------------

  #coreIds(): string[] {
    return (this.#core.journal.db.query("SELECT key FROM settings WHERE key LIKE 'group-bots:lease:%'").all() as { key: string }[]).map(row => row.key.slice(LEASE.length));
  }
  leases(coreId: string): Record<string, BotLease> {
    const leases = (this.#core.journal.getSetting(`${LEASE}${coreId}`) as Record<string, BotLease> | undefined) ?? {};
    const now = Date.now();
    for (const lease of Object.values(leases)) {
      if (!lease.pendingTouches?.length) continue;
      const expired = new Set(lease.pendingTouches.filter(t => t.until <= now).map(t => t.id));
      if (!expired.size) continue;
      lease.touched = (lease.touched ?? []).filter(id => !expired.has(id));
      lease.pendingTouches = lease.pendingTouches.filter(t => !expired.has(t.id));
    }
    return leases;
  }
  #saveLeases(coreId: string, leases: Record<string, BotLease>): void {
    if (Object.keys(leases).length === 0) this.#core.journal.deleteSetting(`${LEASE}${coreId}`);
    else this.#core.journal.setSetting(`${LEASE}${coreId}`, leases);
  }
  #member(coreId: string): CoordinationPeer | null { return this.#core.group.peers().find(peer => peer.coreId === coreId) ?? null; }

  /** The projects of a lease that are still here, open and not drafts; every such project for a personal mochi. */
  scope(lease: Pick<BotLease, 'projectIds' | 'all'>): ProjectId[] {
    if (lease.all === true) return this.#core.journal.listProjects().filter(project => this.#core.projects.isMochiProject(project)).map(project => project.id);
    return lease.projectIds.filter(id => {
      const project = this.#core.journal.getProject(id);
      return project !== null && this.#core.projects.isMochiProject(project);
    });
  }

  /** Whether a letter of a bot of `coreId`, from its thread `fromThreadId`, may still reach `toThreadId` here. */
  covers(coreId: string, fromThreadId: string, toThreadId: string): boolean {
    if (!this.allowed() || this.#member(coreId) === null) return false;
    const lease = Object.values(this.leases(coreId)).find(entry => entry.threadId === fromThreadId);
    const thread = this.#core.journal.getThread(toThreadId);
    return lease !== undefined && thread !== null && this.#inScope(lease, thread);
  }

  #inScope(lease: BotLease, thread: ThreadSummary): boolean {
    if (thread.agentSessionId || thread.parentThreadId || thread.projectId === null || (!lease.all && !lease.projectIds.includes(thread.projectId))) return false;
    const project = this.#core.journal.getProject(thread.projectId);
    return project !== null && this.#core.projects.isMochiProject(project);
  }

  /**
   * The lease a request carries, kept when it is as new as the saved one: a
   * request never waits on a lease sync that has not landed yet.
   */
  #take(peer: CoordinationPeer, value: unknown): BotLease {
    const lease = checkLease(value);
    const leases = this.leases(peer.coreId);
    const saved = leases[lease.agentId];
    if (saved !== undefined && saved.v > lease.v) return saved;
    const next = this.#kept(saved, lease);
    if (saved === undefined || saved.v < lease.v) this.#saveLeases(peer.coreId, { ...leases, [lease.agentId]: next });
    return next;
  }

  /** A lease the bot's core sent, still watching the threads it started here that the bot does not list yet. */
  #kept(saved: BotLease | undefined, sent: BotLease): BotLease {
    const started = (saved?.started ?? []).filter(id => !sent.watched.includes(id) && !(sent.dropped ?? []).includes(id) && !this.#purged(id));
    const unconfirmed = sent.all && saved?.pendingTouches?.filter(({ id, v }) => !sent.watched.includes(id) && !sent.touched?.includes(id)
      && !letGo(sent, id, v) && !this.#purged(id));
    return {
      ...sent,
      ...(started.length ? { watched: [...sent.watched, ...started].slice(-200), started } : {}),
      ...(unconfirmed?.length ? { touched: [...(sent.touched ?? []), ...unconfirmed.map(t => t.id)].slice(-200), pendingTouches: unconfirmed } : {}),
    };
  }

  #target(peer: CoordinationPeer, lease: BotLease, value: unknown, method: string): ThreadSummary {
    const id = textOf(value, `${method}.target`, 128);
    const thread = this.#core.journal.getThread(id);
    if (thread === null || !this.#inScope(lease, thread)) {
      throw refused(`${method}.target: ${id} is not a thread of the projects available to ${lease.name} from ${peer.name} on ${this.#core.info().hostname ?? 'this machine'}`, { field: 'target' });
    }
    return thread;
  }

  /** Access may have changed after a successful operation. Redact the receipt, never deny the completed work. */
  #currentTarget(peer: CoordinationPeer, lease: BotLease, id: ThreadId): ThreadSummary | null {
    if (!this.allowed() || !this.#member(peer.coreId)) return null;
    const now = this.leases(peer.coreId)[lease.agentId];
    const thread = this.#core.journal.getThread(id);
    return now?.threadId === lease.threadId && thread && this.#inScope(now, thread) ? thread : null;
  }

  #steward(peer: CoordinationPeer, lease: BotLease, v: number): Steward {
    return {
      agentId: lease.agentId, name: lease.name, projectIds: this.scope(lease),
      by: () => `${lease.name}, a personal mochi on ${peer.name}`,
      log: { residentAgentId: lease.agentId, machine: peer.name },
      follow: threadId => this.#touch(peer.coreId, lease.agentId, threadId, v),
    };
  }

  /** Keep even an immediate reply, before the next lease arrives from the sender. `v` is the request's own lease, older than the saved one when they crossed. */
  #touch(coreId: string, agentId: string, threadId: ThreadId, v: number): void {
    const leases = this.leases(coreId);
    const lease = leases[agentId];
    if (!lease || lease.watched.includes(threadId) || lease.touched?.includes(threadId) || letGo(lease, threadId, v)) return;
    if (!lease.all) return this.#watch(coreId, agentId, threadId);
    const touched = [...(lease.touched ?? []), threadId].slice(-200);
    const pendingTouches = [...(lease.pendingTouches ?? []).filter(t => touched.includes(t.id)), { id: threadId, until: Date.now() + RESIDENT_LETTER_TTL_MS, v }];
    this.#saveLeases(coreId, { ...leases, [agentId]: { ...lease, touched, pendingTouches } });
  }

  /** A thread the bot started goes on its desk here as on its own machine. */
  #watch(coreId: string, agentId: string, threadId: ThreadId, started = false): void {
    const leases = this.leases(coreId);
    const lease = leases[agentId];
    if (lease === undefined) return;
    const fresh = started && !(lease.started ?? []).includes(threadId);
    if (lease.watched.includes(threadId) && !fresh) return;
    const watched = lease.watched.includes(threadId) ? lease.watched : [...lease.watched, threadId].slice(-200);
    this.#saveLeases(coreId, { ...leases, [agentId]: { ...lease, watched, ...(fresh ? { started: [...(lease.started ?? []), threadId].slice(-200) } : {}) } });
  }

  /**
   * The project here a personal mochi of `peer` delegates a subagent to
   * (`delegation.start` with `mochi`), checked when the request arrives, again
   * before the thread is made and on each letter to it: `groupBots` on,
   * `peer` in the group, the mochi's lease from its own thread, and `project`
   * an open project here by its id or its exact name, never a fallback.
   */
  mochiProject(peer: CoordinationPeer, parentThreadId: string, project: string | undefined, accountId?: string): ProjectId {
    if (!this.allowed()) throw refused(GROUP_BOTS_OFF);
    if (this.#member(peer.coreId) === null) throw refused('operation: only a machine of this core\'s group looks after projects here');
    const lease = Object.values(this.leases(peer.coreId)).find(entry => entry.threadId === parentThreadId);
    if (lease === undefined || lease.all !== true) throw refused(`delegation.start.parent: ${parentThreadId} is no personal mochi of ${peer.name} here`, { field: 'parent' });
    if (accountId !== undefined && !this.#core.workforce.resident.accountAllowed(lease.agentId, accountId)) {
      throw refused('delegation.start.accountId: account is not granted to this mochi', { field: 'accountId' });
    }
    if (project === undefined || project.trim() === '') throw refused('delegation.start.project: a mochi names the project with --project', { field: 'project' });
    const trimmed = project.trim();
    const scope = this.scope(lease);
    const found = scope.includes(trimmed) ? [trimmed] : scope.filter(id => this.#core.journal.getProject(id)?.name.trim().toLowerCase() === trimmed.toLowerCase());
    if (found.length === 1) return found[0]!;
    const names = scope.map(id => this.#core.journal.getProject(id)?.name ?? id);
    throw refused(found.length > 1
      ? `delegation.start.project: ${found.length} projects are named ${trimmed} here; name one by id: ${found.join(', ')}`
      : `delegation.start.project: ${trimmed} is not an open project here; its projects are ${names.join(', ') || 'none'}`, { field: 'project', expected: found.length > 1 ? found : names });
  }

  // -- requests ----------------------------------------------------------------

  /** A `bot.*` request of a member of the group, refused while `groupBots` is off here. */
  async handle(peer: CoordinationPeer, operation: Exclude<BotOperation, 'bot.event' | 'bot.move'>, payload: unknown): Promise<unknown> {
    if (!this.allowed()) throw refused(GROUP_BOTS_OFF);
    if (this.#member(peer.coreId) === null) throw refused('operation: only a machine of this core\'s group looks after projects here');
    const raw = (payload ?? {}) as Record<string, unknown>;
    // It answers: what waited for it goes now, not after the wait its absence set.
    if (this.outbox(peer.coreId).length) this.#back(peer.coreId);
    switch (operation) {
      case 'bot.lease': return this.#lease(peer, raw);
      case 'bot.threads': {
        const lease = this.#take(peer, raw.lease);
        let scope = this.scope(lease);
        if (raw.project !== undefined) {
          const wanted = textOf(raw.project, 'bot.threads.project', 4096).trim();
          const found = scope.includes(wanted) ? [wanted] : scope.filter(id => this.#core.journal.getProject(id)?.name.trim().toLowerCase() === wanted.toLowerCase());
          if (found.length === 0) throw refused(`bot.threads.project: ${String(raw.project)} is not an open project available to ${lease.name} here`, { field: 'project' });
          scope = found;
        }
        if (raw.checkOnly === true) return lease.all === true;
        return this.#core.workforce.projects.rows(scope, raw.archived === true);
      }
      case 'bot.thread': {
        const lease = this.#take(peer, raw.lease);
        const detail = this.#core.workforce.projects.detailOf(this.#target(peer, lease, raw.target, 'bot.thread'));
        return { ...detail, revision: nextBotVersion(this.#core) };
      }
      case 'bot.act': {
        const lease = this.#take(peer, raw.lease);
        const target = this.#target(peer, lease, raw.target, 'bot.act');
        await this.#core.workforce.projects.perform(this.#steward(peer, lease, (raw.lease as BotLease).v), target, {
          action: raw.action as never,
          ...(typeof raw.title === 'string' ? { title: raw.title } : {}),
          ...(typeof raw.project === 'string' ? { project: raw.project } : {}),
          ...(raw.recovery === 'check' || raw.recovery === 'folder' || raw.recovery === 'worktree' ? { recovery: raw.recovery } : {}),
        }, 'bot.act');
        // A move or folder recovery can finish after the project has been withdrawn.
        const thread = this.#currentTarget(peer, lease, target.id);
        return { thread: thread ? this.#core.workforce.projects.row(thread) : unavailableRow(target.id), revision: nextBotVersion(this.#core) };
      }
      case 'bot.answer': {
        const lease = this.#take(peer, raw.lease);
        const target = this.#target(peer, lease, raw.target, 'bot.answer');
        this.#core.workforce.projects.answerAs(this.#steward(peer, lease, (raw.lease as BotLease).v), target, {
          questionId: textOf(raw.questionId, 'bot.answer.questionId', 128),
          optionIds: optionIdsOf(raw.optionIds),
          ...(raw.text === undefined || raw.text === '' ? {} : { text: textOf(raw.text, 'bot.answer.text', 12_000) }),
          ...(raw.skip === true ? { skip: true } : {}),
        }, 'bot.answer');
        return { ok: true, thread: this.#core.workforce.projects.row(this.#core.threads.require(target.id)), revision: nextBotVersion(this.#core) };
      }
      case 'bot.send': {
        const lease = this.#take(peer, raw.lease);
        const target = this.#target(peer, lease, raw.target, 'bot.send');
        const letter = this.#letter(peer, lease, (raw.lease as BotLease).v, target, textOf(raw.text, 'bot.send.text', 12_000), textOf(raw.id, 'bot.send.id', 100));
        // A retry after an unwatch leaves the thread off the desk: the sender follows only what this lease still holds.
        const now = this.leases(peer.coreId)[lease.agentId];
        const followed = now?.watched.includes(target.id) === true || now?.touched?.includes(target.id) === true;
        return { id: letter.id, status: 'received' as const, followed, thread: this.#core.workforce.projects.row(this.#core.threads.require(target.id)), revision: nextBotVersion(this.#core) };
      }
      case 'bot.start': return this.#start(peer, this.#take(peer, raw.lease), raw);
    }
  }

  /**
   * `bot.start`: the bot starts a thread in a project of its lease here, on
   * the rules a thread of another machine starts on (`threads/spawn.ts`). It
   * goes on the bot's desk before its first turn, so that turn's answer goes
   * back as an event of the desk. The answer carries the thread's row.
   */
  async #start(peer: CoordinationPeer, lease: BotLease, raw: Record<string, unknown>): Promise<(AgentSpawn & { row: ProjectThreadRow; revision: number }) | { started: true; withdrawn: true }> {
    const start = checkStartFields(raw, 'bot.start');
    const trimmed = start.project.trim();
    const wanted = trimmed.toLowerCase();
    const scope = this.scope(lease);
    const found = scope.includes(trimmed) ? [trimmed] : scope.filter(id => this.#core.journal.getProject(id)?.name.trim().toLowerCase() === wanted);
    if (found.length === 0) {
      const names = scope.map(id => this.#core.journal.getProject(id)?.name ?? id);
      throw refused(`bot.start.project: ${start.project} is not an open project available to ${lease.name} here${names.length ? `; its projects here are ${names.join(', ')}` : ''}`, { field: 'project', expected: names });
    }
    if (found.length > 1) throw refused(`bot.start.project: ${found.length} projects are named ${trimmed} here; name one by id: ${found.join(', ')}`, { field: 'project', expected: found });
    const projectId = found[0]!;
    const spawned = await this.#core.threads.spawns.startForBot(peer, lease, projectId, start, created => {
      // Worktree preparation can outlive the owner's switch, the asker's membership and the grant.
      if (!this.allowed()) throw refused(GROUP_BOTS_OFF);
      if (this.#member(peer.coreId) === null) throw refused('bot.start: the machine that asked is no longer in this group');
      const now = this.leases(peer.coreId)[lease.agentId];
      if (now === undefined || !this.scope(now).includes(projectId)) throw refused(`bot.start.project: ${start.project} is no longer available to ${lease.name} here`, { field: 'project' });
      this.#watch(peer.coreId, lease.agentId, created.id, true);
    });
    // A retry puts it back on the desk, whatever a lease sync did meanwhile.
    const thread = this.#currentTarget(peer, lease, spawned.thread.id);
    if (!thread) return { started: true, withdrawn: true };
    this.#watch(peer.coreId, lease.agentId, thread.id, true);
    return { ...spawned, thread, row: this.#core.workforce.projects.row(thread), revision: nextBotVersion(this.#core) };
  }

  /**
   * The bot's letter to a thread here, which reads it as that bot's, never as
   * the user's. It waits in the inbox only while `covers` still holds; the id
   * the bot's core chose makes a retry deliver it once.
   */
  #letter(peer: CoordinationPeer, lease: BotLease, v: number, target: ThreadSummary, text: string, id: string): AgentLetter {
    if (target.archived) throw refused(`bot.send.target: ${target.id} is archived; unarchive it first`, { field: 'target' });
    const now = Date.now();
    const project = target.projectId === null ? null : this.#core.journal.getProject(target.projectId);
    const kept = this.#core.coordination.acceptLetter({
      origin: 'resident', id, from: { coreId: peer.coreId, threadId: lease.threadId, title: lease.name.slice(0, 200), machine: peer.name, resources: '', status: 'idle', mode: 'brief' },
      to: { coreId: this.#core.coordination.card().coreId, threadId: target.id }, toTitle: target.title.slice(0, 200), ...(project ? { toProject: project.name.slice(0, 200) } : {}),
      toMachine: this.#core.info().hostname ?? 'Boite', text, replyTo: null, createdAt: now, expiresAt: now + RESIDENT_LETTER_TTL_MS, status: 'received', error: null,
    }, () => this.#touch(peer.coreId, lease.agentId, target.id, v));
    if (kept.from.coreId !== peer.coreId || kept.from.threadId !== lease.threadId || kept.to.threadId !== target.id || kept.text !== text) throw refused('bot.send.id: already used for different content', { field: 'id' });
    return kept;
  }

  /** Replace the member's leases and retire undelivered letters from removed mochis. */
  #lease(peer: CoordinationPeer, raw: Record<string, unknown>): DeskPage {
    const v = raw.v;
    if (typeof v !== 'number' || !Number.isSafeInteger(v)) throw invalidParams('bot.lease.v: expected an integer');
    if (raw.deskCursor !== undefined) {
      // Read the current leases again. A continuation must never overwrite a newer lease.
      const cursor = textOf(raw.deskCursor, 'bot.lease.deskCursor', 128);
      return this.#page(Object.values(this.leases(peer.coreId)), cursor);
    }
    if (!Array.isArray(raw.leases) || raw.leases.length > LEASES_MAX) throw invalidParams(`bot.lease.leases: expected at most ${LEASES_MAX} leases`);
    const sent = raw.leases.map((entry, index) => checkLease(entry, `bot.lease.leases[${index}]`));
    const saved = this.leases(peer.coreId);
    const next: Record<string, BotLease> = {};
    // A lease newer than this sync (one a request carried) stays as it is.
    for (const lease of Object.values(saved)) if (lease.v > v) next[lease.agentId] = lease;
    for (const lease of sent) if (!(lease.agentId in next)) next[lease.agentId] = this.#kept(saved[lease.agentId], { ...lease, v });
    this.#saveLeases(peer.coreId, next);
    this.#core.coordination.residentRevoked();
    const projects = this.#core.journal.listProjects().filter(project => this.#core.projects.isMochiProject(project)).map(project => ({ id: project.id, name: project.name }));
    return { projects, ...this.#page(Object.values(next)) };
  }

  /** Hidden projects and undoable deletions still have a thread on disk. */
  #purged(id: ThreadId): boolean {
    return this.#core.journal.db.query('SELECT 1 FROM threads WHERE id = ?').get(id) === null;
  }

  #page(leased: BotLease[], cursor = ''): DeskPage {
    const followed = new Map<ThreadId, BotLease[]>();
    for (const lease of leased) {
      for (const id of new Set(subscriptions(lease))) {
        if (id <= cursor) continue;
        const subscribers = followed.get(id);
        if (subscribers) subscribers.push(lease);
        else followed.set(id, [lease]);
      }
    }
    const page: DeskPage = { revision: nextBotVersion(this.#core), rows: [], deskRows: [], started: [] };
    const ids = [...followed.keys()].sort();
    let bytes = 0;
    for (const [index, id] of ids.entries()) {
      if (index >= DESK_PAGE || bytes >= MAX_ANSWER / 3) {
        page.deskCursor = ids[index - 1]!;
        break;
      }
      const subscribers = followed.get(id)!;
      const thread = this.#core.journal.getThread(id);
      // Old clients share one row across desks. Never give them a row outside a subscriber's scope.
      const legacy = subscribers.filter(lease => !lease.all);
      if (thread && legacy.length && legacy.every(lease => this.#inScope(lease, thread))) {
        const row = this.#core.workforce.projects.row(thread);
        page.rows.push(row);
        bytes += Buffer.byteLength(JSON.stringify(row));
      }
      const personal = subscribers.filter(lease => lease.all);
      if (personal.length) {
        const row = thread && this.#inScope(personal[0]!, thread) ? this.#core.workforce.projects.row(thread) : unavailableRow(id);
        const entry = { agents: personal.map(lease => lease.agentId), row, ...(!thread && this.#purged(id) ? { purged: true as const } : {}) };
        page.deskRows.push(entry);
        bytes += Buffer.byteLength(JSON.stringify(entry));
      }
      for (const lease of subscribers) {
        if (!lease.started?.includes(id) || !thread || !this.#inScope(lease, thread)) continue;
        const entry = { agentId: lease.agentId, row: this.#core.workforce.projects.row(thread) };
        page.started.push(entry);
        bytes += Buffer.byteLength(JSON.stringify(entry));
      }
    }
    return page;
  }

  // -- events ------------------------------------------------------------------

  /**
   * The leases of every machine that a thread's event concerns: only the bots
   * that started or watch it, never every bot whose scope holds it.
   */
  #concerned(thread: ThreadSummary): { coreId: string; lease: BotLease; started: boolean }[] {
    if (!this.allowed() || thread.agentSessionId || thread.parentThreadId || thread.projectId === null) return [];
    return this.#coreIds().flatMap(coreId => Object.values(this.leases(coreId))
      .filter(lease => (lease.watched.includes(thread.id) || lease.touched?.includes(thread.id)) && this.#inScope(lease, thread))
      .map(lease => ({ coreId, lease, started: (lease.started ?? []).includes(thread.id) })));
  }

  #onTurn(turn: Turn): void {
    if (turn.execution?.operation === 'compact' || turn.execution?.operation === 'keepalive') return;
    if (turn.status === 'queued' || turn.status === 'running') return;
    // Read the thread and subscriptions only after every listener of turn.finished has run.
    queueMicrotask(() => {
      if (this.#gone() || !this.allowed()) return;
      try {
        const thread = this.#core.journal.getThread(turn.threadId);
        if (!thread || thread.archived) return;
        const concerned = this.#concerned(thread);
        if (!concerned.length || restartsAlone(this.#core, turn)) return;
        const answer = this.#core.delegation.result(turn);
        const mochi = answersMochi(this.#core, turn);
        for (const { coreId, lease, started } of concerned) {
          this.#push(coreId, { agentId: lease.agentId, kind: 'turn', key: `turn:${turn.id}`, row: this.#core.workforce.projects.row(thread), status: turn.status, answer: answer === null ? null : cut(answer, TEXT_MAX), ...(started ? { started: true as const } : {}), ...(mochi ? { mochi: true as const } : {}) });
        }
      } catch (error) { this.#core.log('warn', `group bot turn event ${turn.id}: ${messageOf(error)}`); }
    });
  }

  #onQuestion(question: QuestionRequest): void {
    const thread = this.#core.journal.getThread(question.threadId);
    if (thread === null || thread.archived) return;
    for (const { coreId, lease } of this.#concerned(thread)) {
      this.#push(coreId, { agentId: lease.agentId, kind: 'ask', key: `ask:${question.id}`, row: this.#core.workforce.projects.row(thread),
        question: { id: question.id, text: cut(question.text, TEXT_MAX), options: question.options.slice(0, 20).map(option => ({ id: option.id, label: option.label.slice(0, 200) })) } });
    }
  }

  #onPermission(request: PermissionRequest): void {
    const thread = this.#core.journal.getThread(request.threadId);
    if (thread === null || thread.archived) return;
    for (const { coreId, lease } of this.#concerned(thread)) {
      this.#push(coreId, { agentId: lease.agentId, kind: 'permission', key: `permission:${request.id}`, row: this.#core.workforce.projects.row(thread),
        permission: { tool: request.toolName.slice(0, 200), description: request.description ? cut(request.description, 600) : null } });
    }
  }

  /** Project archive and restore do not emit thread.updated. Ignore count-only refreshes. */
  #onProject(project: Project): void {
    if (!this.allowed()) return;
    const state = project.archived ? 'archived' : `open:${project.name}`;
    if (this.#projectState.get(project.id) === state) return;
    this.#projectState.set(project.id, state);
    for (const coreId of this.#coreIds()) this.#hello(coreId, project.id);
  }

  /** A changed or removed thread refreshes the desks that hold it. */
  #onRow(id: ThreadId, purged = false): void {
    if (!this.allowed()) return;
    const thread = this.#core.journal.getThread(id);
    for (const coreId of this.#coreIds()) {
      for (const lease of Object.values(this.leases(coreId))) {
        if (lease.watched.includes(id) || lease.touched?.includes(id)) this.#sendRow(coreId, lease, id, thread, purged);
      }
    }
  }

  #sendRow(coreId: string, lease: BotLease, id: ThreadId, thread: ThreadSummary | null, purged = false): void {
    const visible = thread && this.#inScope(lease, thread);
    if (!visible && !lease.all) return;
    const row = visible ? this.#core.workforce.projects.row(thread) : unavailableRow(id);
    this.#push(coreId, { agentId: lease.agentId, kind: 'row', key: `row:${id}`, row, ...(purged ? { purged: true } : {}) });
  }

  /** Refresh both kinds of follows after a restart or once groupBots is on again. */
  #hello(coreId: string, projectId?: ProjectId): void {
    for (const lease of Object.values(this.leases(coreId))) {
      for (const id of subscriptions(lease)) {
        const thread = this.#core.journal.getThread(id);
        if (projectId === undefined || thread?.projectId === projectId) this.#sendRow(coreId, lease, id, thread);
      }
    }
  }

  outbox(coreId: string): BotEvent[] { return (this.#core.journal.getSetting(`${OUTBOX}${coreId}`) as BotEvent[] | undefined) ?? []; }

  #push(coreId: string, event: BotEvent): void {
    // A row replaces the one waiting for the same thread and bot; an event is kept once.
    const removed = event.row.projectId === null;
    const outbox = this.outbox(coreId);
    if (removed && outbox.some(entry => entry.agentId === event.agentId && entry.key === event.key && entry.purged)) return;
    const kept = outbox.filter(entry => entry.agentId !== event.agentId || (entry.key !== event.key && !(removed && entry.row.id === event.row.id)));
    // A routine refresh must not displace a question, answer or withdrawal.
    kept.push(event);
    if (kept.length > OUTBOX_MAX) {
      const row = kept.findIndex(entry => entry.kind === 'row' && entry.row.projectId !== null);
      // Prefer dropping a turn to losing a question, permission or withdrawal.
      // Within a priority, the bounded outbox keeps the latest events.
      const oldest = row >= 0 ? row : kept.findIndex(entry => entry.kind === 'turn');
      kept.splice(Math.max(0, oldest), 1);
    }
    this.#core.journal.setSetting(`${OUTBOX}${coreId}`, kept);
    this.#schedule(coreId, FLUSH_MS);
  }

  /** A machine that was away is back: its events go at once. */
  #back(coreId: string): void {
    clearTimeout(this.#timers.get(coreId));
    this.#timers.delete(coreId);
    this.#attempts.delete(coreId);
    this.#schedule(coreId, 0);
  }

  #schedule(coreId: string, delay: number): void {
    if (this.#closed || this.#timers.has(coreId)) return;
    const timer = setTimeout(() => {
      this.#timers.delete(coreId);
      // An unhandled rejection ends the core: a flush that failed here is logged, and its events wait for the next one.
      void this.flush(coreId).catch(error => this.#core.log('warn', `group mochi events for ${coreId}: ${messageOf(error)}`));
    }, delay);
    timer.unref?.();
    this.#timers.set(coreId, timer);
  }

  /** Recheck a queued notification against the host's scope at the time of delivery. */
  #current(event: BotEvent, lease: BotLease | undefined): BotEvent | null {
    const id = event.row.id;
    if (!lease || !(lease.watched.includes(id) || lease.touched?.includes(id))) return null;
    const thread = this.#core.journal.getThread(id);
    if (!thread || !this.#inScope(lease, thread)) {
      if (!lease.all) return null;
      return { agentId: event.agentId, kind: 'row', key: `row:${id}`, row: unavailableRow(id),
        ...(!thread && this.#purged(id) ? { purged: true } : {}) };
    }
    if (thread.archived && event.kind !== 'row') return null;
    // A restore may be the first visible row after a lost or redacted start receipt.
    const { purged: _purged, started: _started, ...current } = event;
    return { ...current, row: this.#core.workforce.projects.row(thread), ...(lease.started?.includes(id) ? { started: true } : {}) };
  }

  /** Sends what waits for a machine; it stays until that machine took it, and is tried again later when it is away. */
  async flush(coreId: string): Promise<void> {
    if (this.#closed || this.#core.journal.isClosed() || this.#sending.has(coreId) || !this.allowed()) return;
    const queued = this.outbox(coreId);
    if (queued.length === 0) return;
    const peer = this.#member(coreId);
    // A machine that left the group hears nothing more.
    if (peer === null) { this.#core.journal.deleteSetting(`${OUTBOX}${coreId}`); return; }
    const leases = this.leases(coreId);
    const sending: BotEvent[] = [], originals: BotEvent[] = [], obsolete: BotEvent[] = [];
    for (const entry of queued) {
      const current = this.#current(entry, leases[entry.agentId]);
      if (current) { sending.push(current); originals.push(entry); }
      else obsolete.push(entry);
    }
    if (obsolete.length) this.#drop(coreId, obsolete);
    const events = batchOf(sending);
    if (!events.length) return;
    const sent = originals.slice(0, events.length);
    this.#sending.add(coreId);
    try {
      await this.#core.coordination.request(peer, 'bot.event', { events, revision: nextBotVersion(this.#core) });
      // Closed while that machine answered: the journal may be gone, and what was sent goes again after a restart.
      if (this.#gone()) return;
      this.#attempts.delete(coreId);
      this.#drop(coreId, sent);
    } catch (error) {
      if (this.#gone()) return;
      // A refusal is final: that machine no longer wants them. A machine away gets them later.
      if (error instanceof PeerRefusal) { this.#drop(coreId, sent); }
      else {
        const attempt = this.#attempts.get(coreId) ?? 0;
        this.#attempts.set(coreId, attempt + 1);
        this.#schedule(coreId, RETRY_MS[Math.min(attempt, RETRY_MS.length - 1)]!);
      }
    } finally {
      this.#sending.delete(coreId);
    }
    if (this.outbox(coreId).length && !this.#timers.has(coreId)) this.#schedule(coreId, FLUSH_MS);
  }

  #gone(): boolean { return this.#closed || this.#core.journal.isClosed(); }

  #drop(coreId: string, sent: BotEvent[]): void {
    const left = this.outbox(coreId).filter(entry => !sent.some(done => done.agentId === entry.agentId && done.key === entry.key && done.purged === entry.purged && JSON.stringify(done.row) === JSON.stringify(entry.row)));
    if (left.length) this.#core.journal.setSetting(`${OUTBOX}${coreId}`, left);
    else this.#core.journal.deleteSetting(`${OUTBOX}${coreId}`);
  }
}
