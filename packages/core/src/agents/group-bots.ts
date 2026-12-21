/*
 * A bot of this machine that looks after projects of another machine of the
 * group (`group-host.ts` is that machine's side). Each request goes over
 * the group's sealed link with the bot's identity and explicit follows.
 *
 * That machine decides: its `groupBots` setting, its projects as they stand
 * and the group as it is now. A machine that does not answer is said to be
 * unreachable, never silently skipped; its events wait there and arrive once
 * it is back. Threads there on the bot's desk keep the row that machine last
 * sent.
 */
import { createHash } from 'node:crypto';
import { firmerWatch, type AgentProfile, type AgentSpawn, type AgentWatch, type CoordinationPeer, type ProjectThreadDetail, type ProjectThreadRow, type ResidentView, type RpcParams, type ThreadId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { PeerGone, PeerRefusal, type BotOperation } from '../coordination-wire.ts';
import { invalidParams, messageOf, refused, RpcFailure, unavailable } from '../errors.ts';
import { machineArg, memberNamed, type StartFields } from '../threads/group-spawn.ts';
import { DESK_PAGE, GROUP_BOTS_OFF, LEASES_BYTES, LEASES_MAX, leasesOf, nextBotVersion, OUTBOX_MAX, type BotEvent, type BotLease } from './group-host.ts';
import { QUESTION_GRACE_MS } from './projects.ts';
import { NOTICE_BATCH_MS } from './runtime.ts';
import { cutAnswer } from './wake-pace.ts';
import type { AgentStore } from './store.ts';
import { quoted } from './validation.ts';

const DAY = 86_400_000;
const NAMES = 'group-bots:names:';
const FOLLOW = 'group-bots:follow:';
/** Threads of other machines the owner or the bot took off a bot's desk, as `<core-id>/<thread-id>`, newest last. */
const DROPPED = 'group-bots:dropped:';
/** The lease version each thread of `DROPPED` was let go at. */
const DROPPED_AT = 'group-bots:dropped-at:';
/** The machines the last sync gave a lease to: one that loses every lease hears it once. */
const LEASED = 'group-bots:leased';
/** How long a request to another machine may take before it counts as unreachable. */
const REQUEST_MS = 10_000;
const SYNC_MS = 500;
const RETRY_MS = [5_000, 15_000, 60_000, 300_000];
const TEXT_MAX = 1_500;
const fold = (name: string): string => name.trim().replace(/\s+/g, '-').toLowerCase();

/** A thread of another machine on a bot's desk, with the row that machine last sent. */
interface RemoteFollow { revision?: number; at: number; origin: AgentWatch['origin']; row: ProjectThreadRow; seenAt: number }
/** A hidden row says nothing about archive state. Only reopening a thread resets the age of its archive. */
function deskRow(row: ProjectThreadRow, machine: ProjectThreadRow['machine'], previous?: RemoteFollow) {
  const archived = row.projectId === null && previous ? previous.row.archived : row.archived;
  const seenAt = previous?.row.archived && archived ? previous.seenAt : Date.now();
  return { row: { ...row, machine, archived }, seenAt };
}
/** Whether `follow` holds a row its machine sent after the one `than` holds. */
const newerRow = (follow: RemoteFollow, than: RemoteFollow): boolean => (follow.revision ?? -1) > (than.revision ?? -1);
/** Two bots' follows of one thread as one: the row sent last, with the newest date and the firmest origin of either. */
const joinRemote = (a: RemoteFollow, b: RemoteFollow): RemoteFollow => ({ ...(newerRow(b, a) || (!newerRow(a, b) && b.at > a.at) ? b : a), at: Math.max(a.at, b.at), origin: firmerWatch(b.origin, a.origin) ? b.origin : a.origin });
interface DeskUpdate { row: ProjectThreadRow; purged?: boolean }
interface LeaseAnswer { projects?: unknown; revision?: unknown; deskCursor?: unknown; deskRows?: unknown; started?: unknown }
const revisionOf = (value: unknown) => typeof value === 'number' && Number.isSafeInteger(value) ? value : undefined;
// A lease has separate windows for watches and contacts. Keep old archives last in priority so they can reopen.
function orderedFollows(follows: Record<string, RemoteFollow>): [string, RemoteFollow][] {
  const cutoff = Date.now() - DAY;
  const rank = (follow: RemoteFollow) => follow.row.archived && follow.seenAt <= cutoff ? 0 : 1;
  return Object.entries(follows).sort(([, a], [, b]) => rank(a) - rank(b) || a.seenAt - b.seenAt);
}

/** How the last request to a machine went. */
interface Reach { error: string | null; at: number }

function within<T>(job: Promise<T>, ms: number, what: string): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  return Promise.race([job, new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new Error(`${what} did not answer in time`)), ms); })]).finally(() => clearTimeout(timer));
}

/** `<core-id>/<project-id>` as a profile keeps a project of another machine, or null for one of this machine. */
export function remoteGrant(id: string): { coreId: string; projectId: string } | null {
  const slash = id.indexOf('/');
  return slash > 0 && slash < id.length - 1 ? { coreId: id.slice(0, slash), projectId: id.slice(slash + 1) } : null;
}

export class GroupBots {
  #closed = false;
  readonly #reach = new Map<string, Reach>();
  readonly #timers = new Map<string, { timer: ReturnType<typeof setTimeout>; at: number }>();
  readonly #attempts = new Map<string, number>();
  // A withdrawal can arrive before a reply that creates the first follow.
  readonly #pendingFollows = new Set<{ agentId: string; coreId: string; removed: Set<string> }>();
  readonly #withdrawals = new Map<string, { revision: number; until: number; row: ProjectThreadRow; purged?: boolean }>();
  readonly #running = new Map<string, Promise<void>>();
  readonly #queued = new Map<string, Promise<void>>();
  readonly #startup: ReturnType<typeof setTimeout>;

  readonly #core: Core;
  readonly #store: AgentStore;
  constructor(core: Core, store: AgentStore) {
    this.#core = core;
    this.#store = store;
    // The leases go once the core is up: a restart may follow a grant that never reached its machine.
    this.#startup = setTimeout(() => { if (!core.journal.isClosed()) this.refreshLeases(); }, 2_000);
    this.#startup.unref?.();
  }

  close(): void {
    this.#closed = true;
    clearTimeout(this.#startup);
    for (const held of this.#timers.values()) clearTimeout(held.timer);
    this.#timers.clear();
  }

  // -- grants ------------------------------------------------------------------

  /**
   * Whether a bot looks after the projects of `coreId`: a personal mochi, never
   * a built-in bot, on a machine of the group (the same owner's, never a
   * contact's). No attribution: that machine's `groupBots` and its open
   * projects decide.
   */
  reaches(agent: Pick<AgentProfile, 'builtin' | 'status'>, coreId: string): boolean {
    return agent.builtin === undefined && agent.status !== 'archived' && this.#member(coreId) !== null;
  }
  /** The projects of `coreId` a bot may name there, by their id, as that machine last listed them. */
  grants(agent: Pick<AgentProfile, 'builtin' | 'status'>, coreId: string): string[] {
    return this.reaches(agent, coreId) ? this.#names(coreId).map(project => project.id) : [];
  }
  /** Every machine of the group, and every machine last given a lease. */
  #machines(): string[] {
    const ids = new Set<string>((this.#core.journal.getSetting(LEASED) as string[] | undefined) ?? []);
    if (this.#store.records.list('profile').some(agent => !agent.builtin && agent.status !== 'archived' && this.#store.sessionOf(agent.id)?.threadId)) {
      for (const peer of this.#core.group.peers()) ids.add(peer.coreId);
    }
    return [...ids];
  }
  #member(coreId: string): CoordinationPeer | null { return this.#core.group.peers().find(peer => peer.coreId === coreId) ?? null; }

  /** A lease for an active personal mochi with a session on this core. */
  #leaseOf(agent: AgentProfile, coreId: string, v: number): BotLease | null {
    const threadId = this.#store.sessionOf(agent.id)?.threadId;
    if (!threadId || !this.reaches(agent, coreId)) return null;
    const watched: string[] = [], touched: string[] = [];
    for (const [key, follow] of orderedFollows(this.#follows(agent.id))) {
      const pair = remoteGrant(key);
      if (pair?.coreId === coreId) (follow.origin === 'touched' ? touched : watched).push(pair.projectId);
    }
    // Taken off the desk on purpose: a thread it started there that machine still holds for it stays off.
    const dropped = this.#dropped(agent.id).flatMap(key => { const pair = remoteGrant(key); return pair?.coreId === coreId ? [pair.projectId] : []; });
    const at = this.#droppedAt(agent.id);
    return { agentId: agent.id, threadId, name: agent.name, projectIds: [], all: true, watched: watched.slice(-200), ...(touched.length ? { touched: touched.slice(-200) } : {}), ...(dropped.length ? { dropped, droppedAt: dropped.map(id => at[`${coreId}/${id}`] ?? v) } : {}), v };
  }

  /** Send new and retired leases and name changes to group members. */
  profileChanged(previous: AgentProfile | null, saved: AgentProfile): void {
    const changed = !previous || previous.status !== saved.status || previous.builtin !== saved.builtin || previous.name !== saved.name;
    const follows = this.#follows(saved.id);
    // An archived mochi keeps its desk for its return, or for the undo of the merge that archived it; its lease and rows stop meanwhile.
    const kept = Object.fromEntries(Object.entries(follows).filter(([key]) => saved.builtin === undefined && this.#member(key.split('/')[0]!) !== null));
    if (Object.keys(kept).length !== Object.keys(follows).length) this.#writeFollows(saved.id, kept);
    if (changed) this.refreshLeases();
    this.#store.roster.changed(previous, saved);
  }

  /** Send the current set, including removals when a mochi leaves this machine. */
  refreshLeases(): void {
    for (const coreId of this.#machines()) this.#schedule(coreId, 0);
  }

  // -- the desk ----------------------------------------------------------------

  #follows(agentId: string): Record<string, RemoteFollow> { return (this.#core.journal.getSetting(`${FOLLOW}${agentId}`) as Record<string, RemoteFollow> | undefined) ?? {}; }
  #writeFollows(agentId: string, follows: Record<string, RemoteFollow>, notify = true): void {
    // Do not keep stale rows beyond the window that the host can refresh.
    if (Object.keys(follows).length > 200) {
      const counts = new Map<string, number>();
      for (const [key, follow] of orderedFollows(follows).reverse()) {
        const grant = remoteGrant(key);
        if (!grant) continue;
        const bucket = `${grant.coreId}/${follow.origin === 'touched' ? 'touched' : 'watched'}`;
        const count = (counts.get(bucket) ?? 0) + 1;
        counts.set(bucket, count);
        if (count > 200) this.#forget(agentId, grant.coreId, grant.projectId, follows);
      }
    }
    if (Object.keys(follows).length === 0) this.#core.journal.deleteSetting(`${FOLLOW}${agentId}`);
    else this.#core.journal.setSetting(`${FOLLOW}${agentId}`, follows);
    if (notify) this.#store.changed();
  }
  /** Several bots' threads of other machines on one desk (`agents/merge.ts`): the firmest origin and the newest row of each thread, theirs left as they were. */
  gatherFollows(agentId: string, from: readonly string[]): void {
    const gathered = this.#joined(from);
    if (Object.keys(gathered).length) this.#writeFollows(agentId, gathered);
  }
  #joined(agentIds: readonly string[]): Record<string, RemoteFollow> {
    const joined: Record<string, RemoteFollow> = {};
    for (const id of agentIds) for (const [key, follow] of Object.entries(this.#follows(id))) joined[key] = joined[key] ? joinRemote(joined[key], follow) : follow;
    return joined;
  }
  /** A merge undone: what the merged bot followed that none of `olds` did, or more firmly than they do, goes to `into`; theirs only take the rows sent since. */
  returnFollows(agentId: string, into: string, olds: readonly string[]): void {
    const merged = this.#follows(agentId);
    for (const id of olds) {
      const own = this.#follows(id);
      const sent = Object.entries(own).filter(([key, follow]) => merged[key] && newerRow(merged[key], follow));
      if (sent.length) this.#writeFollows(id, { ...own, ...Object.fromEntries(sent.map(([key, { at, origin }]) => [key, { ...merged[key]!, at, origin }])) });
    }
    const held = this.#joined(olds);
    const gained = Object.entries(merged).filter(([key, follow]) => !held[key] || firmerWatch(follow.origin, held[key].origin));
    if (gained.length === 0) return;
    const keys = new Set(gained.map(([key]) => key));
    this.#writeDropped(into, this.#dropped(into).filter(key => !keys.has(key)));
    const own = this.#follows(into);
    this.#writeFollows(into, { ...own, ...Object.fromEntries(gained.map(([key, follow]) => [key, own[key] ? joinRemote(own[key], follow) : follow])) });
  }
  /** A follow holds while the bot still reaches that machine, and a day past the thread's archive. */
  #holds(agent: Pick<AgentProfile, 'builtin' | 'status'>, key: string, follow: RemoteFollow, now = Date.now()): boolean {
    const grant = remoteGrant(key);
    if (grant === null || follow.row.projectId === null || !this.reaches(agent, grant.coreId)) return false;
    return !follow.row.archived || follow.seenAt > now - DAY;
  }

  #dropped(agentId: string): string[] { return (this.#core.journal.getSetting(`${DROPPED}${agentId}`) as string[] | undefined) ?? []; }
  #droppedAt(agentId: string): Record<string, number> { return (this.#core.journal.getSetting(`${DROPPED_AT}${agentId}`) as Record<string, number> | undefined) ?? {}; }
  #writeDropped(agentId: string, keys: string[], at = this.#droppedAt(agentId)): void {
    if (keys.length === 0) {
      this.#core.journal.deleteSetting(`${DROPPED}${agentId}`);
      this.#core.journal.deleteSetting(`${DROPPED_AT}${agentId}`);
    } else {
      const counts = new Map<string, number>();
      const kept = keys.toReversed().filter(key => {
        const machine = key.split('/')[0]!;
        const count = (counts.get(machine) ?? 0) + 1;
        counts.set(machine, count);
        return count <= 200;
      });
      this.#core.journal.setSetting(`${DROPPED}${agentId}`, kept.reverse());
      this.#core.journal.setSetting(`${DROPPED_AT}${agentId}`, Object.fromEntries(kept.flatMap(key => at[key] === undefined ? [] : [[key, at[key]]])));
    }
  }

  #follow(agentId: string, peer: CoordinationPeer, row: ProjectThreadRow, origin: AgentWatch['origin'] = 'followed', revision?: number): void {
    const follows = this.#follows(agentId);
    const key = `${peer.coreId}/${row.id}`;
    const previous = follows[key];
    const fresh = !previous;
    const removed = this.#withdrawals.get(`${agentId}/${key}`);
    if (revision !== undefined && removed && removed.until > performance.now() && removed.revision > revision) {
      if (removed.purged) return;
      row = removed.row;
      revision = removed.revision;
    }
    const agent = this.#store.records.find('profile', agentId);
    if (!agent || !this.reaches(agent, peer.coreId)) return;
    const dropped = this.#dropped(agentId);
    if (dropped.includes(key)) this.#writeDropped(agentId, dropped.filter(entry => entry !== key));
    // The first origin stays, except that a watch turns a `touched` follow into `followed`.
    const was = previous?.origin;
    // A late receipt can promote a touch to a watch, but cannot refresh a newer snapshot.
    const current = revision !== undefined && previous?.revision !== undefined && previous.revision >= revision
      ? previous
      : { ...deskRow(row, machineArg(this.#core, peer), previous), revision: revision ?? previous?.revision, at: previous?.at ?? Date.now() };
    follows[key] = { ...current, origin: was === undefined || (was === 'touched' && origin === 'followed') ? origin : was };
    this.#writeFollows(agentId, follows);
    // A recent touch also moves this thread into the latest lease's limited window.
    if (fresh || was === 'touched') this.#schedule(peer.coreId, SYNC_MS);
  }
  unfollow(agentId: string, coreId: string, threadId: ThreadId): boolean {
    for (const pending of this.#pendingFollows) {
      if (pending.agentId === agentId && pending.coreId === coreId) pending.removed.add(threadId);
    }
    const key = `${coreId}/${threadId}`;
    // Dated again even when already off the desk: a letter whose answer was lost may have put it back on that machine's side.
    this.#writeDropped(agentId, [...this.#dropped(agentId).filter(entry => entry !== key), key], { ...this.#droppedAt(agentId), [key]: nextBotVersion(this.#core) });
    this.#schedule(coreId, SYNC_MS);
    const follows = this.#follows(agentId);
    if (!follows[key]) return false;
    this.#forget(agentId, coreId, threadId, follows);
    this.#writeFollows(agentId, follows);
    return true;
  }

  #forget(agentId: string, coreId: string, threadId: ThreadId, follows: Record<string, RemoteFollow>): void {
    delete follows[`${coreId}/${threadId}`];
    this.#forgetFacts(agentId, coreId, threadId);
    this.#schedule(coreId, SYNC_MS);
  }

  #forgetFacts(agentId: string, coreId: string, threadId: ThreadId): void {
    const runtime = this.#core.agentRuntime;
    runtime.filterFacts(agentId, fact => !runtime.factThreads(fact).some(ref => {
      const [machine, , thread] = ref.split('/');
      return machine === coreId && thread === threadId;
    }));
  }

  /** Persist a page once per desk. A delayed reply cannot roll a newer snapshot back. */
  #applyRows(coreId: string, agentId: string, updates: DeskUpdate[], revision?: number): void {
    const follows = this.#follows(agentId);
    let dirty = false, notify = false;
    for (const { row, purged } of updates) {
      const key = `${coreId}/${row.id}`;
      const follow = follows[key];
      if (revision !== undefined && follow?.revision !== undefined && revision < follow.revision) continue;
      const id = `${agentId}/${key}`;
      if (revision !== undefined && row.projectId !== null && (this.#withdrawals.get(id)?.revision ?? Infinity) < revision) {
        this.#withdrawals.delete(id);
      }
      if (revision !== undefined && row.projectId === null) {
        const now = performance.now();
        for (const [id, held] of this.#withdrawals) {
          if (held.until > now) break;
          this.#withdrawals.delete(id);
        }
        if ((this.#withdrawals.get(id)?.revision ?? -1) <= revision) {
          this.#withdrawals.delete(id);
          this.#withdrawals.set(id, { revision, until: now + REQUEST_MS, row, purged });
        }
      }
      if (!follow) continue;
      if (purged && row.projectId === null) {
        this.#forget(agentId, coreId, row.id, follows);
        dirty = notify = true;
        continue;
      }
      const next = deskRow(row, follow.row.machine, follow);
      const changed = JSON.stringify(follow.row) !== JSON.stringify(next.row);
      if (!changed && revision === undefined) continue;
      follows[key] = { ...follow, ...(changed ? next : {}), revision: revision ?? follow.revision };
      dirty = true;
      notify ||= changed;
      if (changed && row.projectId === null) this.#forgetFacts(agentId, coreId, row.id);
    }
    if (dirty) this.#writeFollows(agentId, follows, notify);
  }

  /** The bot's desk rows for threads of other machines, as they were last sent; a machine away says so on each. */
  desk(agent: AgentProfile): AgentWatch[] {
    const now = Date.now();
    return Object.entries(this.#follows(agent.id)).filter(([key, follow]) => this.#holds(agent, key, follow, now)).map(([key, follow]) => {
      const coreId = remoteGrant(key)!.coreId;
      const row = follow.row;
      const reach = this.#reach.get(coreId);
      const pr = row.pullRequest;
      return {
        agentId: agent.id, threadId: row.id, title: row.title, projectId: row.projectId === null ? null : `${coreId}/${row.projectId}`, origin: follow.origin, since: follow.at,
        state: rowState(row), stalledSince: null, lastActivityAt: row.updatedAt,
        pullRequest: pr ? { number: pr.number, url: pr.url, state: pr.state === 'MERGED' ? 'merged' : pr.state === 'CLOSED' ? 'closed' : 'open', checks: null } : null,
        question: null, coreId, machine: row.machine ?? machineArg(this.#core, this.#member(coreId) ?? { coreId, name: coreId.slice(0, 8), url: '', publicKey: '' }),
        ...(reach?.error ? { unreachable: reach.error } : {}),
      };
    });
  }

  /** One line per remote desk thread, for the bot's context block. */
  deskLines(agent: AgentProfile): string[] {
    return this.desk(agent).map(watch => `- ${JSON.stringify({ thread: `${watch.machine}/${watch.threadId}`, title: watch.title, machine: watch.machine, state: watch.unreachable ? `unreachable (${watch.unreachable})` : watch.state })}`);
  }

  /** The machine and thread identify a follow across moves between active projects. */
  #followFor(agent: AgentProfile, id: string): RemoteFollow | undefined {
    const [coreId, , threadId] = id.split('/');
    const key = `${coreId}/${threadId}`;
    const follow = this.#follows(agent.id)[key];
    return follow && this.#holds(agent, key, follow) ? follow : undefined;
  }
  urgent(agentId: string, id: string): boolean {
    const agent = this.#store.records.find('profile', agentId);
    const follow = agent && this.#followFor(agent, id);
    return !!follow && follow.origin !== 'touched';
  }
  mayHear(agent: AgentProfile, id: string): boolean {
    return this.#followFor(agent, id) !== undefined;
  }

  // -- open projects on a group member ---------------------------------------

  /** The projects of each member as last read, `<core-id>/<project-id>` with `<machine>/<name>`. */
  choices(): { id: string; label: string }[] {
    return this.#core.group.peers().flatMap(peer => {
      const names = this.#names(peer.coreId);
      return names.map(project => ({ id: `${peer.coreId}/${project.id}`, label: `${machineArg(this.#core, peer)}/${project.name}` }));
    });
  }
  #names(coreId: string): { id: string; name: string }[] {
    return ((this.#core.journal.getSetting(`${NAMES}${coreId}`) as { projects?: { id: string; name: string }[] } | undefined)?.projects) ?? [];
  }
  /** `<machine>/<name>` for a project of another machine, its id there when its name was never read. */
  label(id: string): string {
    const grant = remoteGrant(id);
    if (grant === null) return id;
    const peer = this.#member(grant.coreId);
    const machine = peer ? machineArg(this.#core, peer) : grant.coreId.slice(0, 8);
    return `${machine}/${this.#names(grant.coreId).find(project => project.id === grant.projectId)?.name ?? grant.projectId}`;
  }

  /**
   * Asks every member for its projects, at most `ms` long: a card offering
   * them reads them fresh. A member away keeps the names it gave last.
   */
  async refresh(ms = 3_000): Promise<void> {
    await Promise.allSettled(this.#core.group.peers().map(peer => within(this.sync(peer.coreId), ms, peer.name)));
  }

  /**
   * What `resident.view` adds: the projects of the machines of the group as
   * they last listed them. A machine that stopped answering or turned
   * `groupBots` off keeps them, so the bot asks it and reads why, never a
   * silent empty list.
   */
  views(agent: AgentProfile): ResidentView['projects'] {
    return this.#core.group.peers().flatMap(peer => {
      if (!this.reaches(agent, peer.coreId)) return [];
      return this.#names(peer.coreId).map(project => ({ id: `${peer.coreId}/${project.id}`, name: this.label(`${peer.coreId}/${project.id}`), path: '', machine: machineArg(this.#core, peer) }));
    });
  }

  // -- leases ------------------------------------------------------------------

  /** A sync of a member's leases; a sooner one replaces a later retry, so a revocation never waits behind a backoff. */
  #schedule(coreId: string, delay: number): void {
    if (this.#closed || !this.#machines().includes(coreId)) return;
    const at = Date.now() + delay;
    const held = this.#timers.get(coreId);
    if (held !== undefined) {
      if (held.at <= at) return;
      clearTimeout(held.timer);
    }
    const timer = setTimeout(() => { this.#timers.delete(coreId); void this.sync(coreId).catch(() => undefined); }, delay);
    timer.unref?.();
    this.#timers.set(coreId, { timer, at });
  }

  /**
   * Sends a machine every lease of this machine's bots there, whole: a bot
   * left out lost its projects there. The answer names its projects and how
   * the followed threads stand. A machine away is asked again later.
   * A call during a sync waits for one more after it, which carries what
   * changed meanwhile: a card reading the names reads them fresh.
   */
  sync(coreId: string): Promise<void> {
    if (this.#closed) return Promise.resolve();
    const running = this.#running.get(coreId);
    if (running === undefined) {
      const run = this.#syncOnce(coreId).finally(() => this.#running.delete(coreId));
      this.#running.set(coreId, run);
      return run;
    }
    let queued = this.#queued.get(coreId);
    if (queued === undefined) {
      queued = running.catch(() => undefined).then(() => { this.#queued.delete(coreId); return this.sync(coreId); });
      this.#queued.set(coreId, queued);
    }
    return queued;
  }

  async #syncOnce(coreId: string): Promise<void> {
    if (this.#core.journal.isClosed()) return;
    const peer = this.#member(coreId);
    if (peer === null) return;
    const v = nextBotVersion(this.#core);
    const held = this.#store.records.list('profile').flatMap(agent => { const lease = this.#leaseOf(agent, coreId, v); return lease ? [lease] : []; });
    const leases = leasesOf(held);
    if (leases.length < held.length) this.#core.log('warn', `${peer.name}: ${held.length - leases.length} of ${held.length} mochis hold no lease there, a request takes ${LEASES_MAX} and ${LEASES_BYTES} bytes at most; each still reaches it by its own requests`);
    try {
      const read = async (payload: object) => await within(this.#core.coordination.request(peer, 'bot.lease', payload), REQUEST_MS, peer.name) as LeaseAnswer;
      let answer = await read({ v, leases });
      this.#attempts.delete(coreId);
      this.#reached(coreId, null);
      const leased = new Set((this.#core.journal.getSetting(LEASED) as string[] | undefined) ?? []);
      if (leases.length) leased.add(coreId); else leased.delete(coreId);
      this.#core.journal.setSetting(LEASED, [...leased]);
      if (Array.isArray(answer?.projects)) {
        const projects = answer.projects.filter((p): p is { id: string; name: string } => typeof p?.id === 'string' && typeof p?.name === 'string').slice(0, 500).map(p => ({ id: p.id.slice(0, 128), name: p.name.slice(0, 200) }));
        this.#core.journal.setSetting(`${NAMES}${coreId}`, { projects, at: Date.now() });
      }
      const subscribers = new Map(leases.map(lease => [lease.agentId, new Set([...lease.watched, ...(lease.touched ?? [])])]));
      let cursor = '';
      for (let page = 0; ; page++) {
        if (this.#closed || !this.#member(coreId)) return;
        this.#applyPage(peer, subscribers, answer);
        const next = answer?.deskCursor;
        if (next === undefined) break;
        if (page >= 99 || typeof next !== 'string' || next <= cursor || next.length > 128) throw unavailable('bot.lease: invalid desk cursor');
        cursor = next;
        answer = await read({ v, deskCursor: cursor });
      }
    } catch (error) {
      this.#reached(coreId, describe(peer, error));
      // A machine that refused tells this one when its owner changes its mind (`setting.changed`).
      if (!(error instanceof PeerRefusal) && !(error instanceof PeerGone)) {
        const attempt = this.#attempts.get(coreId) ?? 0;
        this.#attempts.set(coreId, attempt + 1);
        this.#schedule(coreId, RETRY_MS[Math.min(attempt, RETRY_MS.length - 1)]!);
      }
      throw error;
    }
  }

  #applyPage(peer: CoordinationPeer, subscribers: Map<string, Set<string>>, answer: LeaseAnswer): void {
    // Legacy hosts send shared rows. Never broadcast those to personal mochis.
    const updates = new Map<string, DeskUpdate[]>();
    if (Array.isArray(answer?.deskRows)) {
      for (const entry of answer.deskRows.slice(0, DESK_PAGE)) {
        const row = rowOf(entry?.row);
        if (!row || !Array.isArray(entry.agents)) continue;
        for (const id of entry.agents.slice(0, LEASES_MAX)) {
          if (!subscribers.get(id)?.has(row.id)) continue;
          const rows = updates.get(id) ?? [];
          rows.push({ row, purged: entry.purged === true });
          updates.set(id, rows);
        }
      }
    }
    const revision = revisionOf(answer?.revision);
    for (const [id, rows] of updates) {
      const agent = this.#store.records.find('profile', id);
      if (agent && this.reaches(agent, peer.coreId)) this.#applyRows(peer.coreId, id, rows, revision);
    }
    // A bot.start reply may have been lost. Only this mochi's own desk can adopt the thread.
    if (Array.isArray(answer?.started)) for (const entry of answer.started.slice(0, DESK_PAGE)) {
      if (subscribers.has(entry?.agentId)) this.#adopt(peer, entry.agentId, rowOf(entry.row), revision);
    }
  }

  #reached(coreId: string, error: string | null): void {
    const before = this.#reach.get(coreId)?.error ?? null;
    this.#reach.set(coreId, { error, at: Date.now() });
    if (before !== error) this.#store.changed();
  }
  /** Why a machine did not answer last, or null. */
  unreachable(coreId: string): string | null { return this.#reach.get(coreId)?.error ?? null; }

  /** A member turned its `groupBots` on or off: the desk says so, and on it takes the leases at once. */
  peerAllows(peer: CoordinationPeer, on: boolean): void {
    if (on) { this.#attempts.delete(peer.coreId); this.#reached(peer.coreId, null); this.#schedule(peer.coreId, 0); }
    else this.#reached(peer.coreId, `${peer.name} turned groupBots off`);
  }

  // -- requests from a member --------------------------------------------------

  /**
   * A thread a bot started on that machine that is not on its desk here, as
   * when the answer to `bot.start` was lost: it goes on the desk, and the next
   * lease lists it, which tells that machine the bot has it.
   */
  #adopt(peer: CoordinationPeer, agentId: unknown, row: ProjectThreadRow | null, revision?: number): void {
    if (typeof agentId !== 'string' || row === null || row.projectId === null) return;
    const agent = this.#store.records.find('profile', agentId);
    if (agent === null || agent.status !== 'active' || !this.reaches(agent, peer.coreId)) return;
    const key = `${peer.coreId}/${row.id}`;
    if (this.#follows(agent.id)[key] === undefined && !this.#dropped(agent.id).includes(key)) this.#follow(agent.id, peer, row, 'started', revision);
  }

  /** A `bot.*` request of a member: its events for this machine's bots, or what its bots ask of this machine. */
  async peer(peer: CoordinationPeer, operation: BotOperation, payload: unknown): Promise<unknown> {
    // A bot moved here comes whatever `groupBots` says: that switch is about projects, not bots.
    if (operation === 'bot.move') return this.#store.moves.receive(peer, payload);
    if (operation === 'bot.move.files') return this.#store.moves.receiveFiles(peer, payload);
    // Who the mochis are, not what they may touch: `groupBots` does not gate it either.
    if (operation === 'bot.roster') return this.#store.roster.received(peer, payload);
    if (operation !== 'bot.event') return this.#core.workforce.groupHost.handle(peer, operation, payload);
    const { events, revision } = (payload ?? {}) as { events?: unknown; revision?: unknown };
    if (!Array.isArray(events) || events.length > OUTBOX_MAX) throw invalidParams(`bot.event.events: expected at most ${OUTBOX_MAX} events`);
    this.#reached(peer.coreId, null);
    for (const event of events) {
      try { this.#heard(peer, event as BotEvent, revisionOf(revision)); }
      catch (error) { this.#core.log('warn', `group mochi event from ${peer.name}: ${messageOf(error)}`); }
    }
    return { ok: true };
  }

  /** One event of a member: the desk row follows, and the bot hears it while it still follows that thread. */
  #heard(peer: CoordinationPeer, event: BotEvent, revision?: number): void {
    const row = rowOf(event?.row);
    if (typeof event?.agentId !== 'string' || typeof event.key !== 'string' || event.key.length > 512 || row === null) return;
    const agent = this.#store.records.find('profile', event.agentId);
    if (!agent || !this.reaches(agent, peer.coreId)) return;
    this.#applyRows(peer.coreId, agent.id, [{ row, purged: event.kind === 'row' && event.purged === true }], revision);
    if (agent.status !== 'active' || row.projectId === null) return;
    if (event.started === true) this.#adopt(peer, agent.id, row, revision);
    if (event.kind === 'row') return;
    const machine = machineArg(this.#core, peer);
    const ref = `${machine}/${row.id}`;
    // A message alone leaves a fact for a routine. Only an explicit follow wakes the mochi.
    if (!this.mayHear(agent, `${peer.coreId}/${row.projectId}/${row.id}`)) return;
    const about = `thread ${ref} on ${peer.name}, titled ${quoted(row.title)}`;
    const threadIds = [`${peer.coreId}/${row.projectId}/${row.id}`];
    const key = `remote:${peer.coreId}:${event.key}`;
    if (event.kind === 'turn') {
      const pr = row.pullRequest ? `\nPull request #${row.pullRequest.number} ${row.pullRequest.state}: ${quoted(row.pullRequest.url)}` : '';
      const answer = typeof event.answer === 'string' ? `Its final answer: ${quoted(cut(event.answer))}` : 'No text answer.';
      const head = `Turn ${String(event.status)} in ${about}.${pr}\n`;
      // As on its own machine: a failure waits the batch delay, a finished turn the thread's pace (`wake-pace.ts`).
      const paced = event.status === 'error' ? undefined : { paced: `${peer.coreId}/${row.id}`, brief: `${head}${typeof event.answer === 'string' ? `Its final answer: ${quoted(cutAnswer(event.answer, ref))}` : 'No text answer.'}` };
      this.#store.projects.notify(agent, key, `${head}${answer}`, paced && event.mochi !== true ? 'paced' : NOTICE_BATCH_MS, threadIds, paced, event.status === 'error');
    } else if (event.kind === 'ask' && event.question) {
      const question = event.question;
      const options = Array.isArray(question.options) && question.options.length ? `\nOptions, by id: ${JSON.stringify(Object.fromEntries(question.options.map(option => [option.id, option.label])))}` : '';
      this.#store.projects.notify(agent, key, `The ${about} asks the user, ask ${question.id} (still pending when you read this only if boite thread show ${ref} lists it).\nQuestion: ${quoted(cut(String(question.text)))}${options}`,
        NOTICE_BATCH_MS, threadIds, undefined, true);
    } else if (event.kind === 'permission' && event.permission) {
      const permission = event.permission;
      this.#store.projects.notify(agent, key, `The ${about} waits on the user's permission for the tool ${quoted(String(permission.tool))}${permission.description ? `, described as ${quoted(String(permission.description))}` : ''}. Only the user can allow it, on ${peer.name}.`, QUESTION_GRACE_MS, threadIds, undefined, true);
    }
  }

  // -- what the bot asks -------------------------------------------------------

  /**
   * One request of a bot about a machine of the group, with its lease. A
   * refusal there comes back as a refusal; a machine that does not answer
   * comes back as unavailable, naming it.
   */
  async #ask(threadId: ThreadId, machine: string, method: string, operation: Exclude<BotOperation, 'bot.event' | 'bot.lease'>, payload: Record<string, unknown>, words?: Words): Promise<{ agent: AgentProfile; peer: CoordinationPeer; result: unknown; revision?: number; follow: (row: ProjectThreadRow, origin: AgentWatch['origin']) => void }> {
    const agent = this.#store.projects.botOf(threadId);
    if (agent === null) throw refused(`${method}: expected the conversation of a personal mochi`, { field: 'threadId', expected: 'the thread of a mochi' });
    if (typeof machine !== 'string' || machine.trim().length === 0) throw invalidParams(`${method}.machine: expected the name of a machine of the group`);
    const peer = memberNamed(this.#core, machine, method);
    const lease = this.#leaseOf(agent, peer.coreId, nextBotVersion(this.#core));
    if (lease === null) throw refused(`${method}.machine: ${agent.name} is not a personal mochi, so it does not look after the projects of ${peer.name}`, { field: 'machine', machine: machineArg(this.#core, peer) });
    const pending = { agentId: agent.id, coreId: peer.coreId, removed: new Set<string>() };
    this.#pendingFollows.add(pending);
    try {
      const reply = await within(this.#core.coordination.request(peer, operation, { ...payload, lease }), REQUEST_MS, peer.name);
      this.#reached(peer.coreId, null);
      let result = reply, revision: number | undefined;
      if (reply && typeof reply === 'object' && 'revision' in reply) {
        const { revision: stamp, ...data } = reply;
        revision = revisionOf(stamp);
        result = data;
      }
      const follow = (row: ProjectThreadRow, origin: AgentWatch['origin']) => {
        // An unwatch while this request was in flight wins over its answer.
        if (pending.removed.has(row.id) || (!lease.dropped?.includes(row.id) && this.#dropped(agent.id).includes(`${peer.coreId}/${row.id}`))) return;
        this.#follow(agent.id, peer, row, origin, revision);
      };
      return { agent, peer, result, revision, follow };
    } catch (error) {
      this.#reached(peer.coreId, describe(peer, error));
      throw error instanceof RpcFailure ? error : failure(this.#core, peer, error, words);
    } finally { this.#pendingFollows.delete(pending); }
  }

  #withMachine(peer: CoordinationPeer, row: ProjectThreadRow): ProjectThreadRow { return { ...row, machine: machineArg(this.#core, peer) }; }

  /** Refresh the lease and verify the host understands personal mochis before sending a task. */
  async checkProject(threadId: ThreadId, machine: string, project: string): Promise<void> {
    const { result } = await this.#ask(threadId, machine, 'delegation.spawn', 'bot.threads', { project, checkOnly: true });
    if (result !== true) throw refused('delegation.spawn.machine: update Boite on that machine before delegating there');
  }

  async threads(params: RpcParams<'resident.threads'>): Promise<ProjectThreadRow[]> {
    const { peer, result } = await this.#ask(params.threadId, params.machine!, 'resident.threads', 'bot.threads', { ...(params.project === undefined ? {} : { project: params.project }), archived: params.archived === true });
    return (Array.isArray(result) ? result.flatMap(entry => rowOf(entry) ?? []) : []).map(row => this.#withMachine(peer, row));
  }

  async detail(params: RpcParams<'resident.thread'>): Promise<ProjectThreadDetail> {
    const { agent, peer, result, revision } = await this.#ask(params.threadId, params.machine!, 'resident.thread', 'bot.thread', { target: params.target });
    const detail = result as ProjectThreadDetail;
    const row = rowOf(detail?.thread);
    if (row === null) throw unavailable(`${peer.name} sent no thread`, { field: 'machine' });
    this.#applyRows(peer.coreId, agent.id, [{ row }], revision);
    return { ...detail, thread: this.#withMachine(peer, row) };
  }

  async act(params: RpcParams<'resident.act'>): Promise<{ thread: ProjectThreadRow }> {
    const { agent, peer, result, revision } = await this.#ask(params.threadId, params.machine!, 'resident.act', 'bot.act', {
      target: params.target, action: params.action, ...(params.title === undefined ? {} : { title: params.title }), ...(params.project === undefined ? {} : { project: params.project }),
      ...(params.recovery === undefined ? {} : { recovery: params.recovery }),
    });
    const row = rowOf((result as { thread?: unknown } | null)?.thread);
    if (row === null) throw unavailable(`${peer.name} sent no thread`, { field: 'machine' });
    this.#applyRows(peer.coreId, agent.id, [{ row }], revision);
    return { thread: this.#withMachine(peer, row) };
  }

  async answer(params: RpcParams<'resident.answer'>): Promise<{ ok: true }> {
    const { agent, peer, result, follow } = await this.#ask(params.threadId, params.machine!, 'resident.answer', 'bot.answer', {
      target: params.target, questionId: params.questionId, optionIds: params.optionIds, ...(params.text === undefined ? {} : { text: params.text }), ...(params.skip === true ? { skip: true } : {}),
    });
    // As here: a thread it answered for goes on its desk.
    const row = rowOf((result as { thread?: unknown } | null)?.thread);
    if (row !== null) follow(row, 'touched');
    else await this.#followAfter(agent, peer, params.target);
    return { ok: true };
  }

  async send(params: RpcParams<'resident.send'>): Promise<{ id: string; status: 'received' }> {
    if (typeof params.requestId !== 'string' || params.requestId.length === 0 || params.requestId.length > 128) throw invalidParams('resident.send.requestId: expected 1 to 128 characters');
    const agent = this.#store.projects.botOf(params.threadId);
    // The same request sends the same letter: that machine takes it once.
    const id = `gb-${createHash('sha256').update(`${agent?.id ?? params.threadId}\n${params.requestId}`).digest('hex').slice(0, 40)}`;
    // The thread goes on the desk as touched: its reply waits for a routine.
    const { result, follow } = await this.#ask(params.threadId, params.machine, 'resident.send', 'bot.send', { target: params.target, text: params.text, id });
    const reply = result as { thread?: unknown; followed?: unknown } | null;
    const row = rowOf(reply?.thread);
    // A machine on an older Boite says nothing of it: the thread is followed as before.
    if (row !== null && reply?.followed !== false) follow(row, 'touched');
    return { id, status: 'received' };
  }

  /**
   * The project of another machine `thread new` names for a bot: `<machine>/<name>`
   * or `<core-id>/<project-id>`, or its name or id there with `--machine`.
   * Null for a project of this machine. The other machine lists its open projects.
   */
  async away(agent: AgentProfile, project: string, machine: string | null): Promise<{ peer: CoordinationPeer; projectId: string } | null> {
    let peer: CoordinationPeer;
    let name: string;
    if (machine !== null) {
      peer = memberNamed(this.#core, machine, 'agent.spawn');
      name = project.trim();
    } else {
      const slash = project.indexOf('/');
      if (slash <= 0) return null;
      const part = project.slice(0, slash).trim();
      const found = this.#core.group.peers().filter(entry => entry.coreId === part || fold(entry.name) === fold(part) || fold(machineArg(this.#core, entry)) === fold(part) || (/^[0-9a-f]{6,}$/.test(part) && entry.coreId.startsWith(part)));
      if (found.length === 0) return null;
      // Two machines by that name: the refusal names them by core id.
      peer = found.length === 1 ? found[0]! : memberNamed(this.#core, part, 'agent.spawn');
      name = project.slice(slash + 1).trim();
    }
    // Read at each try: a sync below lists that machine's projects again.
    let granted = this.grants(agent, peer.coreId);
    const match = () => {
      granted = this.grants(agent, peer.coreId);
      if (granted.includes(name)) return name;
      const found = granted.filter(id => this.#names(peer.coreId).find(entry => entry.id === id)?.name.trim().toLowerCase() === name.toLowerCase());
      if (found.length > 1) throw refused(`agent.spawn.project: ${found.length} projects are named ${name} on ${peer.name}; name one by id: ${found.join(', ')}`, { field: 'project', expected: found });
      return found[0];
    };
    let projectId = match();
    if (projectId === undefined && this.reaches(agent, peer.coreId)) {
      // Its names were never read, or the project was made or renamed since: they are read again once,
      // and a machine that refuses (its groupBots off) or does not answer is named with its reason.
      try { await within(this.sync(peer.coreId), REQUEST_MS, peer.name); }
      catch (error) { if (match() === undefined) throw failure(this.#core, peer, error, startWords(peer)); }
      projectId = match();
    }
    if (projectId !== undefined) return { peer, projectId };
    const at = machineArg(this.#core, peer);
    const mine = granted.map(id => this.label(`${peer.coreId}/${id}`));
    throw refused(`agent.spawn.project: ${name} is not an open project of ${peer.name}; ${mine.length === 0 ? `${at} listed none` : `there it may start threads in ${mine.join(', ')}`}, and here in any project`,
      { field: 'project', machine: at, expected: mine });
  }

  /**
   * `thread new` of a bot in an open project of another machine:
   * that machine checks the lease and starts the thread with `bot.start`,
   * then the thread is on the bot's desk. A lease sync waits for the answer,
   * so none leaves without that thread among the ones the bot follows there.
   */
  async start(threadId: ThreadId, peer: CoordinationPeer, start: StartFields & { project: string }): Promise<AgentSpawn> {
    for (let running = this.#running.get(peer.coreId); running !== undefined; running = this.#running.get(peer.coreId)) await running.catch(() => undefined);
    const job = (async () => {
      const { result, follow } = await this.#ask(threadId, machineArg(this.#core, peer), 'agent.spawn', 'bot.start', { ...start }, startWords(peer));
      if (result && typeof result === 'object' && 'withdrawn' in result && result.withdrawn === true) {
        throw refused(`The thread already started on ${peer.name} before access changed. Do not start it again.`, { field: 'machine', started: true });
      }
      const spawned = result as (AgentSpawn & { row?: unknown }) | null;
      const row = rowOf(spawned?.row);
      if (typeof spawned?.thread?.id !== 'string' || typeof spawned.turnId !== 'string' || spawned.address?.coreId !== peer.coreId || row === null || row.id !== spawned.thread.id) {
        throw unavailable(`${peer.name} gave an answer this machine does not read; update Boite on both machines`, { field: 'machine' });
      }
      follow(row, 'started');
      const { row: _row, ...answer } = spawned;
      return { ...answer, project: typeof answer.project === 'string' ? answer.project : row.project ?? '', machine: machineArg(this.#core, peer) } satisfies AgentSpawn;
    })();
    const slot = job.then(() => undefined, () => undefined);
    this.#running.set(peer.coreId, slot);
    try { return await job; }
    finally { if (this.#running.get(peer.coreId) === slot) this.#running.delete(peer.coreId); }
  }

  /** `boite mochi watch <machine>/<id>`: that machine checks the thread is one of the bot's projects there first. */
  async watch(agent: AgentProfile, machine: string, threadId: ThreadId, watched: boolean): Promise<AgentWatch | null> {
    const peer = memberNamed(this.#core, machine, 'agents.watch');
    if (!watched) { this.unfollow(agent.id, peer.coreId, threadId); return null; }
    const session = this.#store.sessionOf(agent.id);
    if (!session) throw refused(`agents.watch: ${agent.name} has no thread yet`, { field: 'agentId' });
    const { result, follow } = await this.#ask(session.threadId, machine, 'agents.watch', 'bot.thread', { target: threadId });
    const row = rowOf((result as ProjectThreadDetail | null)?.thread);
    if (row === null) throw unavailable(`${peer.name} sent no thread`, { field: 'machine' });
    follow(row, 'followed');
    return this.desk(agent).find(watch => watch.coreId === peer.coreId && watch.threadId === row.id) ?? null;
  }

  async #followAfter(agent: AgentProfile, peer: CoordinationPeer, threadId: ThreadId): Promise<void> {
    const known = this.#follows(agent.id)[`${peer.coreId}/${threadId}`];
    if (known) return;
    try {
      const { result, follow } = await this.#ask(this.#store.sessionOf(agent.id)!.threadId, machineArg(this.#core, peer), 'resident.answer', 'bot.thread', { target: threadId });
      const row = rowOf((result as ProjectThreadDetail | null)?.thread);
      if (row !== null) follow(row, 'touched');
    } catch { /* A legacy host accepted the answer but did not return a row to follow. */ }
  }
}

function cut(text: string): string { return text.length > TEXT_MAX ? `${text.slice(0, TEXT_MAX - 20)}\n[Truncated.]` : text; }

const short = (value: unknown, max: number): string | null => (typeof value === 'string' && value.length > 0 && value.length <= max ? value : null);
const capped = (value: unknown, max: number): string | null => (typeof value === 'string' ? value.slice(0, max) : null);
const count = (value: unknown): number => (typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? Math.min(value, 10_000) : 0);

/**
 * A row as another machine sent it, bounded before it is kept: ids that do
 * not fit are refused, titles and names are cut, so a desk stays small.
 */
function rowOf(value: unknown): ProjectThreadRow | null {
  const raw = value as Record<string, unknown> | null;
  const id = short(raw?.id, 128);
  const status = short(raw?.status, 32);
  if (raw === null || id === null || status === null || typeof raw.title !== 'string' || typeof raw.archived !== 'boolean' || typeof raw.updatedAt !== 'number') return null;
  const projectId = raw.projectId === null ? null : short(raw.projectId, 128);
  if (projectId === null && raw.projectId !== null) return null;
  const pull = raw.pullRequest as Record<string, unknown> | null | undefined;
  const url = short(pull?.url, 2_048);
  const state = pull?.state;
  return {
    id, title: raw.title.slice(0, 300), projectId, project: capped(raw.project, 200), status: status as ProjectThreadRow['status'], archived: raw.archived,
    ...(raw.done === true ? { done: true as const } : {}), branch: capped(raw.branch, 300), questions: count(raw.questions), permissions: count(raw.permissions),
    pullRequest: url !== null && typeof pull?.number === 'number' && (state === 'OPEN' || state === 'CLOSED' || state === 'MERGED') ? { number: pull.number, url, state } : null,
    updatedAt: raw.updatedAt, lastCompletedAt: typeof raw.lastCompletedAt === 'number' ? raw.lastCompletedAt : null,
    ...(typeof raw.folderGone === 'string' ? { folderGone: raw.folderGone.slice(0, 4_096) } : {}),
  };
}

/** How a desk row stands, from the row that machine sent. */
export function rowState(row: ProjectThreadRow): AgentWatch['state'] {
  if (row.archived) return row.done ? 'done' : 'archived';
  if (row.questions > 0 || row.permissions > 0) return 'needs-you';
  if (row.status === 'running' || row.status === 'waiting') return 'working';
  if (row.status === 'queued') return 'queued';
  if (row.status === 'error') return 'failed';
  return 'idle';
}

/** Why a machine did not take a request, in a few words for the desk. */
function describe(peer: CoordinationPeer, error: unknown): string {
  if (error instanceof PeerRefusal) return error.message === GROUP_BOTS_OFF ? `${peer.name} has groupBots off` : `${peer.name} refused: ${error.message}`;
  if (error instanceof PeerGone) return `${peer.name} removed this machine from its group`;
  return `${peer.name} is unreachable: ${messageOf(error)}`;
}

/** What a request words its own way when that machine is too old for it, or away. */
interface Words { old?: string; away?: string }

/** How a bot's `thread new` there fails. */
function startWords(peer: CoordinationPeer): Words {
  return {
    old: `Boite on ${peer.name} is too old to start threads for a mochi of another machine; the owner updates it in Settings, Machines and updates`,
    away: 'the same --request-id later answers the thread if it started there',
  };
}

/** A refusal or an unavailable error a bot can act on, naming the machine. */
function failure(core: Core, peer: CoordinationPeer, error: unknown, words: Words = {}): RpcFailure {
  const machine = machineArg(core, peer);
  if (error instanceof PeerRefusal) {
    if (error.message === GROUP_BOTS_OFF) {
      return refused(`${peer.name} does not let the mochis of the other machines of its group look after its projects; propose the switch to the user with boite settings request groupBots true --machine ${machine} --why "<what you look after there>"`, { field: 'machine', machine, setting: 'groupBots' });
    }
    if (error.message.startsWith('operation: expected')) return refused(words.old ?? `Boite on ${peer.name} is too old to let a mochi of another machine look after its projects; the owner updates it in Settings, Machines and updates`, { field: 'machine', machine });
    return refused(`${machine}: ${error.message}`, { field: 'machine', machine });
  }
  if (error instanceof PeerGone) return refused(`${peer.name} removed this machine from its group`, { field: 'machine', machine });
  return unavailable(`${machine} is unreachable (${messageOf(error)}); ${words.away ?? 'its events reach you once it is back'}`, { field: 'machine', machine });
}
