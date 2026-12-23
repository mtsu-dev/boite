/**
 * A bot moved to another machine of the group (`agents.move`, `bot.move`).
 * The source sends the whole bot in one sealed request: its profile without
 * what only that machine knows (account, session, thread, record ids), its
 * brain files, routines, settings, waiting facts and the end of its
 * conversation as text excerpts (`messageExcerpt`). The target creates it,
 * a new thread seeded with those excerpts, and the move note its next prompt
 * carries. Only once the target answers that it holds the bot does the source
 * archive the old thread with a line, then drop the profile, its routines,
 * its settings and its brain folder (renamed beside it). Until then the
 * source keeps the bot as it was: a target that refuses, or does not answer,
 * changes nothing here, and the same `requestId` sent again gets the same
 * answer from both ends: a target that already holds the bot for that request
 * answers again, and this machine then finishes its own half. A request sent
 * and not finished is remembered here (`unfinished`), so whoever asked sends
 * that one again rather than a new one.
 *
 * From the snapshot to the end, the bot's wakes are held here (`moving`):
 * nothing runs on it while it travels. Facts filed for it meanwhile go after
 * it: once the target answers, the request is sent again with the facts this
 * machine now holds, and the target files the newer version of each key
 * (`HeldFact.written`). Only then are they dropped here.
 *
 * Every request carries the whole bot. The target keeps a print of each part
 * it applied for that request (`agents:moved-in-parts:`): the same request
 * again, while the bot is there, applies only the parts that changed since,
 * so what the source wrote after a lost answer arrives and what the target
 * wrote meanwhile on an unchanged part stays.
 *
 * The brain folder goes whole, byte for byte (`move-brain.ts`): `bot.move`
 * names its manifest by print, and the manifest and the files travel before
 * it in `bot.move.files` requests, since one sealed request has one bound.
 * The target answers which of them it still lacks (`missing`), writes the
 * brain in one rename once it holds them all, and its receipt names the
 * manifest it holds (`brain`): the source drops nothing before that print is
 * the one it sent. A target older than this (`features.botMoveBrain`) takes
 * only the three files every brain had: a brain that holds only those goes as
 * before (`v: 1`); any other stays here, and the owner is asked to update it.
 *
 * The machine it arrives on answers in `move-in.ts`; the payload both ends
 * read, and the note the bot reads there, are `move-payload.ts`.
 */
import { existsSync, renameSync } from 'node:fs';
import { join } from 'node:path';
import {
  AGENT_OPEN_FILE, MOVE_BRAIN_MAX, moveThreadTitles, type AgentMovePreview, type AgentMoveResult, type AgentProfile, type AgentQueuedMove, type AgentRuntimeConfig, type AgentSession,
  type CoordinationPeer, type Os, type RpcParams, type ThreadSummary, type WorkFolderCount,
} from '@boite/contracts';
import type { Core } from '../core.ts';
import { journalLocked, messageOf, refused, RpcFailure } from '../errors.ts';
import { newId } from '../ids.ts';
import { moveHistory, type MoveHistory } from '../threads/move-history.ts';
import { PeerGone, PeerRefusal } from '../coordination-wire.ts';
import type { ProviderProbe } from '../providers/probe.ts';
import { machineArg, memberNamed } from '../threads/group-spawn.ts';
import { brainCounts, isSha, packPieces, piecesPayload, plainBrain, readBrain } from './move-brain.ts';
import { BotArrivals } from './move-in.ts';
import {
  MOVE_FACTS_MAX, MOVE_PAYLOAD_MAX, MOVED_BRAIN_FILES, print,
  type BotMovePayload, type Missing, type MovedSettings, type MovedTree, type MoveLeft, type Receipt,
} from './move-payload.ts';
import { rootThread } from './spend.ts';
import type { AgentStore } from './store.ts';
import { object, text } from './validation.ts';
import { countWorkFolder, workFolderOf } from './work-folder.ts';

/** How many times one round sends the blobs the target says it lacks, then asks again. */
const MISSING_TRIES = 3;
/** A `bot.move.files` request the target took nothing of, this many times in a row: the move stops there. */
const STALLS_MAX = 3;
/** How many times a move sends what changed while it waited (facts, profile, settings, brain, routines), before it gives up and keeps the bot. */
const MOVE_FACT_ROUNDS = 3;
/** The answer that the target read no `bot.move`: its Boite is older than this feature. */
const OLD_CORE = 'operation: expected';
const MOVED_OUT = 'agents:moved-out:';
/** A request this machine sent and has not finished: `{ agentId, machine }`. */
const MOVING_OUT = 'agents:moving-out:';
/** A move waiting for its bot's turn to end, by bot: an `AgentQueuedMove`. Its `:<agentId>` end goes with the bot's other settings. */
const QUEUED = 'agents:move-queued:';
/** The failures of a waiting move after which the target may hold the bot already: only the same requestId finishes it, so it tries again. */
const UNFINISHED = new Set(['unreachable', 'unread-answer', 'facts-arriving']);

/** What `AgentStore` lends this file: making a thread and forgetting one stay its own. */
export interface MoveHooks {
  createThread(agent: AgentProfile, lost: AgentSession | null): AgentSession;
  forgetThread(threadId: string): void;
}

/** A payload as the source sends it, with the bytes of each blob of its brain by print. */
interface Outgoing { payload: BotMovePayload; blobs: Map<string, Buffer> }

export class BotMoves {
  readonly #core: Core;
  readonly #store: AgentStore;
  readonly #hooks: MoveHooks;
  /** Bots this machine is sending now: a second move of the same bot waits for none and is refused, and their wakes are held. */
  readonly #moving = new Set<string>();
  /** Moves waiting for their bot's turn to end, by bot (`agents:move-queued:`), read back after a restart. */
  readonly #queued = new Map<string, AgentQueuedMove>();
  /** When a waiting move that did not finish tries again, by bot. */
  readonly #retryAt = new Map<string, number>();
  /** How long a waiting move that did not finish waits before it tries again; a test shortens it. */
  retryMs = 30_000;
  /** The machine a bot moves to: `bot.move` and `bot.move.files` from a member. */
  readonly #arrivals: BotArrivals;
  constructor(core: Core, store: AgentStore, hooks: MoveHooks) {
    this.#core = core;
    this.#store = store;
    this.#hooks = hooks;
    for (const row of core.journal.db.query(`SELECT key, value FROM settings WHERE key LIKE '${QUEUED}%'`).all() as { key: string; value: string }[]) {
      try { this.#queued.set(row.key.slice(QUEUED.length), JSON.parse(row.value) as AgentQueuedMove); }
      catch (error) { core.log('warn', `agent move waiting ${row.key}: ${error instanceof Error ? error.message : String(error)}`); }
    }
    this.#arrivals = new BotArrivals(core, store, (agent, lost) => hooks.createThread(agent, lost));
  }

  /** This machine's system, whose names and path lengths a brain arriving here must suit; a test sets another. */
  get os(): Os { return this.#arrivals.os; }
  set os(os: Os) { this.#arrivals.os = os; }

  /** Wired by `modules.ts` once the probe exists: a bot arriving on an account whose models are not read yet reads them. */
  useProbe(probe: ProviderProbe): void { this.#arrivals.useProbe(probe); }

  /** Whether this bot is on its way to another machine, or waits to leave: its routines, events and facts wait (`AgentRuntime.attempt`). */
  moving(agentId: string): boolean { return this.#moving.has(agentId) || this.#queued.has(agentId); }

  /**
   * Whether this bot is being sent now: no letter starts a turn on its thread
   * (`AgentRuntime.admit`). A move that waits lets them in, so the bot reads
   * what its sub-threads answer before it leaves.
   */
  travelling(agentId: string): boolean { return this.#moving.has(agentId); }

  /** Whether this request was sent and not finished: the target may hold the bot, and only the same request finishes it here. */
  unfinished(requestId: string): boolean { return this.#core.journal.getSetting(`${MOVING_OUT}${requestId}`) !== undefined; }

  /** The machine a finished move took this bot to, from its receipt: an archived team restored later follows it. */
  movedTo(agentId: string): string | null {
    // Newest first: a bot that came back and left again went where its last receipt says. A receipt is written once, so its row id orders them.
    const rows = this.#core.journal.db.query('SELECT value FROM settings WHERE key LIKE ? ORDER BY rowid DESC').all(`${MOVED_OUT}%`) as { value: string }[];
    for (const { value } of rows) {
      const done = JSON.parse(value) as AgentMoveResult | null;
      if (done?.agentId === agentId) return done.machine;
    }
    return null;
  }

  // -- the machine it leaves --------------------------------------------------

  /** `agents.move`: the owner sends a bot to another machine of the group. */
  async move(params: RpcParams<'agents.move'>): Promise<AgentMoveResult> {
    object(params, 'params');
    const requestId = params.requestId === undefined ? newId('mov_') : text(params.requestId, 'requestId', 160);
    const done = this.#core.journal.getSetting(`${MOVED_OUT}${requestId}`) as AgentMoveResult | undefined;
    if (done !== undefined) return done;
    const agent = this.#store.records.get('profile', text(params.agentId, 'agentId', 160));
    const peer = memberNamed(this.#core, text(params.machine, 'machine', 200), 'agents.move');
    this.#movable(agent);
    const session = this.#store.sessionOf(agent.id);
    const thread = session === null ? null : this.#core.journal.getThread(session.threadId);
    if (thread !== null) this.#idle(agent, thread);
    // From the snapshot on, nothing wakes the bot here.
    this.#moving.add(agent.id);
    try {
      const history = thread === null ? { messages: [], omitted: 0 } : moveHistory(this.#core.journal, thread.id);
      const outgoing = this.#payload(agent, history, peer, requestId, false);
      const receipt = await this.#send(agent, peer, outgoing);
      const result: AgentMoveResult = { agentId: agent.id, machine: peer.coreId, threadId: receipt.threadId, projectIds: receipt.projectIds, groupProjects: receipt.groupProjects };
      // No await from the last answer to here: a fact filed now would wait for a later tick, after the bot is gone.
      const leaving = this.#store.records.get('profile', agent.id);
      // The owner wrote to the bot while it travelled: its turn ends here, and the same requestId finishes the move after.
      if (thread !== null) this.#idle(leaving, thread, requestId);
      this.#leave(leaving, thread, peer);
      // Its records are gone from here, so no retry starts from them: what is left to write waits out a held journal lock.
      this.#core.journal.unattended.run('agent move', () => {
        this.#forget(leaving, thread);
        this.#core.journal.setSetting(`${MOVED_OUT}${requestId}`, result);
        this.#core.journal.deleteSetting(`${MOVING_OUT}${requestId}`);
      });
      return result;
    } finally { this.#moving.delete(agent.id); }
  }

  /** What refuses a move before anything is read or sent, now or once the bot's turn ends. */
  #movable(agent: AgentProfile): void {
    if (agent.status === 'archived') throw refused(`agents.move: ${agent.name} is archived; restore it before moving it`, { field: 'agentId', expected: 'an active or paused mochi' });
    if (this.#moving.has(agent.id)) throw refused(`agents.move: ${agent.name} is already moving to another machine`, { field: 'agentId', reason: 'moving' });
  }

  /**
   * `agents.move.preview`: what a move would carry and what it would leave,
   * before the owner confirms it. Writes nothing. Without `machine`, names are
   * checked as the strictest system (Windows) reads them.
   */
  preview(params: RpcParams<'agents.move.preview'>): AgentMovePreview {
    object(params, 'params');
    const agent = this.#store.records.get('profile', text(params.agentId, 'agentId', 160));
    const peer = params.machine === undefined ? null : memberNamed(this.#core, text(params.machine, 'machine', 200), 'agents.move.preview');
    const threadId = this.#store.sessionOf(agent.id)?.threadId;
    const thread = threadId === undefined ? null : this.#core.journal.getThread(threadId);
    const history = thread === null ? { messages: [], omitted: 0 } : moveHistory(this.#core.journal, thread.id);
    const empty: AgentMovePreview['brain'] = { files: 0, bytes: 0, notebooks: 0, skills: 0, openItems: 0, runs: 0, others: 0 };
    let brain = empty, plain = true, problem: string | null = null;
    // Its work folder, read once for the window and the payload it checks.
    const work = this.#workFolder(agent.id);
    const desk = this.#desk(agent);
    let left = this.#left(agent, history, false, work, desk);
    const root = this.#store.resident.brainRoot().path;
    const folder = this.#store.resident.brainPath(agent.id);
    try {
      this.#movable(agent);
      if (existsSync(folder)) {
        const read = readBrain(root, folder, this.#osOf(peer), agent.name);
        const open = read.manifest.files.find(file => file.path === AGENT_OPEN_FILE);
        brain = brainCounts(read.manifest.files, open === undefined ? null : read.blobs.get(open.sha)!.toString('utf8'));
        plain = plainBrain(read.manifest.files);
      }
      // What else refuses the move before it starts: too many facts, a payload past its bound.
      left = this.#payload(agent, history, peer, 'preview', false, work).payload.left ?? left;
    } catch (error) { problem = messageOf(error); }
    return { brain, plain, left, problem, threadTitles: moveThreadTitles(desk.values()) };
  }

  /** The system of the machine a move goes to, whose names the brain must suit; unknown or none, the strictest. */
  #osOf(peer: CoordinationPeer | null): Os {
    if (peer === null) return 'windows';
    return this.#core.group.view('owner')?.cores.find(entry => entry.coreId === peer.coreId)?.os ?? 'windows';
  }

  /** Names for the source owner. Deduplicate a thread both followed and entrusted. */
  #desk(agent: AgentProfile): Map<string, string> {
    const desk = new Map(this.#store.projects.watchesOf(agent.id).map(watch => [watch.threadId, watch.thread.title]));
    for (const entry of this.#store.entrusted.list()) {
      if (entry.agentId === agent.id && !desk.has(entry.threadId)) desk.set(entry.threadId, this.#core.journal.getThread(entry.threadId)?.title || entry.threadId);
    }
    for (const watch of this.#store.group.desk(agent)) desk.set(`${watch.coreId}/${watch.threadId}`, watch.title);
    return desk;
  }

  /** What stays on this machine when the bot leaves, counted for the move window and its arrival note. `work`: its work folder as `#workFolder` read it. */
  #left(agent: AgentProfile, history: MoveHistory, picture: boolean, work: WorkFolderCount | null, desk = this.#desk(agent)): MoveLeft {
    const id = agent.id;
    return {
      triggers: this.#store.records.list('trigger').filter(trigger => trigger.agentId === id).length,
      mailboxes: this.#store.mail.list(id).length,
      remote: this.#store.records.list('remote').filter(access => access.agentId === id).length,
      connectors: this.#core.mcp.list().servers.filter(server => server.agents !== undefined && Object.hasOwn(server.agents, id)).length,
      decisions: this.#store.decisions.records(id).length,
      threads: desk.size,
      grants: this.#store.resident.grants().filter(grant => grant.agentIds?.includes(id) === true).length,
      picture,
      merged: this.#store.merges.madeOf(id),
      messages: history.omitted,
      ...(work === null ? {} : { workFolder: { path: workFolderOf(this.#core.dataDir, id), ...work } }),
      // Its routines go, but their commands ran in the work folder that stays: the window and its note name them.
      checks: this.#store.records.list('routine').filter(routine => routine.agentId === id && routine.check?.trim()).map(routine => routine.name),
    };
  }

  /** Its work folder, counted within one look's bound; null when missing or holding no file. */
  #workFolder(agentId: string): WorkFolderCount | null {
    return countWorkFolder(workFolderOf(this.#core.dataDir, agentId));
  }

  // -- a move that waits for the bot's turn to end ------------------------------

  /** `agents.move.queue`: the checks of a move now, the move itself once the bot is idle (`sweep`). */
  queue(params: RpcParams<'agents.move.queue'>): AgentQueuedMove {
    object(params, 'params');
    const requestId = params.requestId === undefined ? newId('mov_') : text(params.requestId, 'requestId', 160);
    const agent = this.#store.records.get('profile', text(params.agentId, 'agentId', 160));
    const peer = memberNamed(this.#core, text(params.machine, 'machine', 200), 'agents.move');
    this.#movable(agent);
    const queued: AgentQueuedMove = { agentId: agent.id, machine: peer.coreId, requestId, at: Date.now() };
    this.#core.journal.setSetting(`${QUEUED}${agent.id}`, queued);
    this.#queued.set(agent.id, queued);
    this.#retryAt.delete(agent.id);
    this.#store.changed();
    return { ...queued };
  }

  /** `agents.move.cancel`: the waiting move is dropped, unless it already started. */
  cancel(params: RpcParams<'agents.move.cancel'>): { cancelled: boolean } {
    object(params, 'params');
    const agentId = text(params.agentId, 'agentId', 160);
    if (!this.#queued.has(agentId) || this.#moving.has(agentId)) return { cancelled: false };
    this.#unqueue(agentId);
    this.#store.changed();
    return { cancelled: true };
  }

  /** The move waiting for this bot's turn to end, for its status. */
  leaving(agentId: string): AgentQueuedMove | null {
    const queued = this.#queued.get(agentId);
    return queued === undefined ? null : { ...queued };
  }

  nextTickAt(now = Date.now()): number | null {
    if (this.#queued.size === 0) return null;
    let earliest = Infinity;
    for (const queued of this.#queued.values()) {
      if (this.#moving.has(queued.agentId)) continue;
      earliest = Math.min(earliest, Math.max(now + 500, this.#retryAt.get(queued.agentId) ?? now + 500));
    }
    return earliest === Infinity ? now + 500 : earliest;
  }

  /** Every scheduler pass: each waiting move whose bot's threads are all idle starts. */
  sweep(): void {
    const now = Date.now();
    for (const queued of [...this.#queued.values()]) {
      if (this.#moving.has(queued.agentId) || (this.#retryAt.get(queued.agentId) ?? 0) > now) continue;
      const agent = this.#store.records.find('profile', queued.agentId);
      // Archived, removed, or gone by a move asked meanwhile: nothing is left to send.
      if (!agent || agent.status === 'archived') { this.#unqueue(queued.agentId); this.#store.changed(); continue; }
      const session = this.#store.sessionOf(agent.id);
      const thread = session === null ? null : this.#core.journal.getThread(session.threadId);
      if (thread !== null && this.#busy(thread) !== undefined) continue;
      void this.#leaveNow(agent, queued).catch(error => this.#core.log('warn', `agents.move: ${agent.name}: ${messageOf(error)}`));
    }
  }

  /** The waiting move, now: `move` marks the bot moving before its first await, so the next pass leaves it alone. */
  async #leaveNow(agent: AgentProfile, queued: AgentQueuedMove): Promise<void> {
    try {
      await this.move({ agentId: agent.id, machine: queued.machine, requestId: queued.requestId });
    } catch (error) {
      const reason = error instanceof RpcFailure ? (error.data as { reason?: unknown } | undefined)?.reason : undefined;
      // A turn the owner started on the way: the move waits for that one too, with the same request.
      if (reason === 'turn-in-flight') return;
      // Nor does a held journal lock say anything against the move: the same request goes again.
      if (journalLocked(error) && this.#queued.has(agent.id)) {
        this.#retryAt.set(agent.id, Date.now() + this.retryMs);
        this.#core.agentRuntime?.nudge(this.retryMs);
        return;
      }
      const message = error instanceof Error ? error.message : String(error);
      if (typeof reason === 'string' && UNFINISHED.has(reason) && this.#queued.get(agent.id)?.requestId === queued.requestId) {
        if (!this.#retryAt.has(agent.id)) this.#core.agentRuntime.line(agent.id, `Not moved yet: ${message}. The move tries again every ${Math.round(this.retryMs / 1000)} seconds until it is cancelled.`);
        this.#retryAt.set(agent.id, Date.now() + this.retryMs);
        this.#core.agentRuntime?.nudge(this.retryMs);
        return;
      }
      this.#unqueue(agent.id);
      if (this.#store.records.find('profile', agent.id) !== null) {
        this.#core.agentRuntime.line(agent.id, `Did not move once its turn ended: ${message}`);
      }
      this.#store.changed();
    }
  }

  #unqueue(agentId: string): void {
    this.#queued.delete(agentId);
    this.#retryAt.delete(agentId);
    if (this.#core.journal.getSetting(`${QUEUED}${agentId}`) !== undefined) this.#core.journal.deleteSetting(`${QUEUED}${agentId}`);
  }

  /**
   * Sends the bot, then again with what changed here while it waited (facts,
   * a rename, settings, brain files, routines), until the target holds the bot
   * as this machine does. A refusal or a silence leaves the bot here. The
   * conversation goes once: the target does not carry it again.
   */
  async #send(agent: AgentProfile, peer: CoordinationPeer, first: Outgoing): Promise<Receipt> {
    let sent = first;
    const requestId = first.payload.requestId;
    const unfinished = `${MOVING_OUT}${requestId}`;
    this.#core.journal.setSetting(unfinished, { agentId: agent.id, machine: peer.coreId });
    let legacy = false;
    // Its work folder as the first request counted it: what is left behind is told once.
    const kept = first.payload.left?.workFolder;
    const work: WorkFolderCount | null = kept === undefined ? null : { files: kept.files, bytes: kept.bytes, more: kept.more };
    for (let round = 0; ; round += 1) {
      if (!legacy && sent.payload.tree !== undefined) {
        try { await this.#upload(peer, requestId, sent.blobs, [...sent.blobs.keys()], true); }
        catch (error) {
          if (!(error instanceof PeerRefusal) || !error.message.startsWith(OLD_CORE)) throw this.#failure(peer, error);
          // A target older than the whole brain: the three files it takes, when they are all there is.
          legacy = true;
          sent = this.#payload(this.#store.records.get('profile', agent.id), sent.payload.history, peer, requestId, true, work);
        }
      }
      const receipt = await this.#round(agent, peer, sent);
      let now: Outgoing;
      try { now = this.#payload(this.#store.records.get('profile', agent.id), sent.payload.history, peer, requestId, legacy, work); }
      catch (error) {
        throw refused(`agents.move: ${agent.name} changed while it moved: ${messageOf(error)}; the mochi stays here, and the same requestId finishes the move once that is fixed`, { field: 'agentId', requestId, reason: 'facts-arriving' });
      }
      // What is left behind is told once, on arrival: a count that changed on the way sends nothing again.
      if (print({ ...now.payload, left: sent.payload.left }) === print(sent.payload)) return receipt;
      if (round + 1 >= MOVE_FACT_ROUNDS) {
        throw refused(`agents.move: ${agent.name} kept changing while it moved (facts, settings, brain or routines); the mochi stays here, and the same requestId tries again without moving it twice`, { field: 'agentId', requestId, reason: 'facts-arriving' });
      }
      sent = { ...now, payload: { ...now.payload, left: sent.payload.left } };
    }
  }

  /**
   * One `bot.move`, and the blobs its target says it lacks before it answers
   * again. A refusal of `bot.move` itself means the target holds no bot for
   * it; anything else may hide one, so the request stays unfinished here.
   */
  async #round(agent: AgentProfile, peer: CoordinationPeer, sent: Outgoing): Promise<Receipt> {
    const { requestId, tree } = sent.payload;
    for (let tries = 0; ; tries += 1) {
      let answer: unknown;
      try { answer = await this.#core.coordination.request(peer, 'bot.move', sent.payload); }
      catch (error) {
        // The target read the request and refused it: it holds no bot for it. A silence may hide one.
        if (error instanceof PeerRefusal) this.#core.journal.deleteSetting(`${MOVING_OUT}${requestId}`);
        throw this.#failure(peer, error);
      }
      const missing = (answer as Partial<Missing> | null)?.missing;
      if (Array.isArray(missing)) {
        if (tree === undefined || missing.length === 0 || !missing.every(sha => typeof sha === 'string' && sent.blobs.has(sha))) {
          throw refused(`agents.move: ${peer.name} asked for brain files this move does not hold; update Boite on both machines, then move the mochi again with the same requestId`, { field: 'machine', requestId, reason: 'unread-answer' });
        }
        if (tries + 1 >= MISSING_TRIES) {
          throw refused(`agents.move: ${peer.name} still lacks ${missing.length} of ${agent.name}'s brain files after ${MISSING_TRIES} tries; the mochi stays here, and the same requestId tries again without moving it twice`, { field: 'machine', requestId, reason: 'unreachable' });
        }
        try { await this.#upload(peer, requestId, sent.blobs, missing as string[], false); }
        catch (error) { throw this.#failure(peer, error); }
        continue;
      }
      const receipt = answer as Partial<Receipt> | null;
      if (receipt?.agentId !== agent.id || typeof receipt.threadId !== 'string' || !Array.isArray(receipt.projectIds) || !Array.isArray(receipt.groupProjects)) {
        throw refused(`agents.move: ${peer.name} gave an answer this machine does not read; update Boite on both machines, then move the mochi again with the same requestId`, { field: 'machine', requestId, reason: 'unread-answer' });
      }
      if (typeof receipt.refused === 'string') {
        throw refused(`agents.move: ${peer.name} holds ${agent.name} for this move but did not take what changed here since: ${receipt.refused}; the mochi stays here, and the same requestId finishes the move once that is fixed`, { field: 'machine', requestId, reason: 'facts-arriving' });
      }
      // The target holds every file of the brain this machine sent, or the bot left it since.
      if (tree !== undefined && receipt.gone !== true && receipt.brain !== tree.manifest) {
        throw refused(`agents.move: ${peer.name} answered without holding ${agent.name}'s whole brain; update Boite on both machines, then move the mochi again with the same requestId`, { field: 'machine', requestId, reason: 'unread-answer' });
      }
      return receipt as Receipt;
    }
  }

  /**
   * Sends the blobs `shas` in `bot.move.files` requests, from where the target
   * says each one is: a piece lost or a target restarted is sent again. `ask`:
   * the target is asked first which it holds already, and how far the others
   * go. Stops when the target takes nothing several times in a row.
   */
  async #upload(peer: CoordinationPeer, requestId: string, blobs: ReadonlyMap<string, Buffer>, shas: readonly string[], ask: boolean): Promise<void> {
    let pending = [...new Set(shas)];
    const from = new Map<string, number>();
    const unread = () => refused(`agents.move: ${peer.name} gave an answer this machine does not read; update Boite on both machines, then move the mochi again with the same requestId`, { field: 'machine', requestId, reason: 'unread-answer' });
    /** Where each blob is on the target, from an answer: held whole, or the bytes it has. */
    const read = (answer: { held?: unknown; at?: unknown } | null): { held: Set<string>; at: Record<string, unknown> } => {
      if (!Array.isArray(answer?.held) || typeof answer.at !== 'object' || answer.at === null) throw unread();
      return { held: new Set(answer.held.filter(isSha)), at: answer.at as Record<string, unknown> };
    };
    const offset = (at: Record<string, unknown>, sha: string): number => {
      const value = at[sha];
      return typeof value === 'number' && Number.isInteger(value) && value >= 0 && value <= blobs.get(sha)!.length ? value : 0;
    };
    if (ask) {
      const answer = read(await this.#core.coordination.request(peer, 'bot.move.files', { v: 1, requestId, ask: pending }) as { held?: unknown; at?: unknown } | null);
      pending = pending.filter(sha => !answer.held.has(sha));
      for (const sha of pending) from.set(sha, offset(answer.at, sha));
    }
    for (let stalls = 0; pending.length > 0;) {
      const pieces = packPieces(pending, blobs, from);
      const answer = read(await this.#core.coordination.request(peer, 'bot.move.files', piecesPayload(requestId, pieces)) as { held?: unknown; at?: unknown } | null);
      let progress = false;
      for (const sha of new Set(pieces.map(piece => piece.sha))) {
        if (answer.held.has(sha)) { pending.splice(pending.indexOf(sha), 1); from.delete(sha); progress = true; continue; }
        const next = offset(answer.at, sha);
        if (next > (from.get(sha) ?? 0)) progress = true;
        from.set(sha, next);
      }
      stalls = progress ? 0 : stalls + 1;
      if (stalls >= STALLS_MAX) {
        throw refused(`agents.move: ${peer.name} took none of the brain's pieces ${STALLS_MAX} times in a row; the mochi stays here, and the same requestId tries again without moving it twice`, { field: 'machine', requestId, reason: 'unreachable' });
      }
    }
  }

  /** The refusal of a brain a target older than `features.botMoveBrain` would take only in part. */
  #needsUpdate(agent: AgentProfile, peer: CoordinationPeer): RpcFailure {
    return refused(`agents.move: update Boite on ${peer.name} to move ${agent.name} there: its brain holds more than its memory and rules (notebooks, skills, its open list or other files), which that version would leave behind; the mochi stays here`, {
      field: 'machine', machine: machineArg(this.#core, peer), expected: 'features.botMoveBrain',
    });
  }

  /** The facts waiting for the bot, as a move carries them. */
  #facts(agent: AgentProfile): BotMovePayload['facts'] {
    // Chat notices refer to local inbox sequences. Leave them queued until this move succeeds.
    const pending = this.#core.agentRuntime.facts(agent.id);
    const facts = agent.builtin === 'contacts' ? pending.filter(f => !f.key.startsWith('contact-chat-')) : pending;
    if (facts.length > MOVE_FACTS_MAX) throw refused(`agents.move: ${facts.length} facts wait for the mochi, more than the ${MOVE_FACTS_MAX} a move carries; let it run once first`, { field: 'agentId', count: facts.length, max: MOVE_FACTS_MAX });
    return facts.map(fact => ({ key: fact.key, text: fact.text, written: fact.written ?? fact.at }));
  }

  /** The bot's thread, or a thread below it, with a turn running or queued; undefined when all are idle. */
  #busy(thread: ThreadSummary): ThreadSummary | undefined {
    const children = this.#core.journal.listChildThreads().filter(child => rootThread(this.#core, child.id) === thread.id);
    return [thread, ...children].find(one => this.#core.threads.isBusy(one.id));
  }

  /**
   * A move waits for the bot's thread and every thread below it to be idle, as
   * `threads.move` does: refuses while one has a turn. `sent`: the
   * target already holds the bot under that requestId, so the refusal names
   * it, and only that id finishes the move without a second bot there.
   */
  #idle(agent: AgentProfile, thread: ThreadSummary, sent?: string): void {
    const busy = this.#busy(thread);
    if (busy === undefined) return;
    const message = busy.id === thread.id
      ? `agents.move: ${agent.name} has a turn running or queued; stop it or let it end before moving the mochi`
      : `agents.move: ${agent.name}'s sub-thread ${busy.id} has a turn running or queued; stop it before moving the mochi`;
    throw refused(sent === undefined ? message : `${message}; the mochi stays here, and the same requestId (${sent}) finishes the move once it ends`, {
      field: 'agentId', threadId: thread.id, busyThreadId: busy.id, reason: 'turn-in-flight', status: busy.status, expected: 'an idle mochi', ...(sent === undefined ? {} : { requestId: sent }),
    });
  }

  /**
   * The bot as a move carries it, read now. `legacy`: for a target older than
   * `features.botMoveBrain`, the three files it takes in the payload itself,
   * refused when the brain holds anything else. `peer` null: the preview's,
   * with no machine named yet. `work`: its work folder, read once per move.
   */
  #payload(agent: AgentProfile, history: MoveHistory, peer: CoordinationPeer | null, requestId: string, legacy: boolean, work = this.#workFolder(agent.id)): Outgoing {
    const self = this.#core.group.selfId();
    const name = this.#core.group.view('owner')?.cores.find(entry => entry.coreId === self)?.name ?? self;
    const projectIds: string[] = [];
    const saved = this.#core.journal.getSetting(`agents:runtime:${agent.id}`) as AgentRuntimeConfig | undefined;
    const settings: MovedSettings | null = saved === undefined ? null : {
      autoMemory: saved.autoMemory !== false, nightlyTidy: saved.nightlyTidy !== false, eventWakes: false, addProjects: saved.addProjects === true, dailyBudgetUsd: saved.dailyBudgetUsd ?? null,
      subagents: { enabled: saved.subagents.enabled, paused: saved.subagents.paused, anyModel: saved.subagents.anyModel !== false },
    };
    // The whole brain folder, read once: its blobs go before the payload, which names its manifest.
    const root = this.#store.resident.brainRoot().path;
    const folder = this.#store.resident.brainPath(agent.id);
    const read = existsSync(folder) ? readBrain(root, folder, this.#osOf(peer), agent.name) : null;
    const brain: BotMovePayload['brain'] = {};
    let tree: MovedTree | undefined;
    if (legacy) {
      if (read !== null && !plainBrain(read.manifest.files)) throw this.#needsUpdate(agent, peer!);
      let weight = 0;
      for (const file of read?.manifest.files ?? []) {
        const content = read!.blobs.get(file.sha)!.toString('utf8');
        weight += Buffer.byteLength(content);
        if (weight > MOVE_BRAIN_MAX) {
          throw refused(`agents.move: brain.${file.path}: ${agent.name}'s brain files come to more than the ${MOVE_BRAIN_MAX} bytes ${peer?.name ?? 'that machine'} takes; update Boite there, or shorten ${join(folder, file.path)} first`, { field: `brain.${file.path}`, path: join(folder, file.path), max: MOVE_BRAIN_MAX });
        }
        brain[file.path as (typeof MOVED_BRAIN_FILES)[number]] = content;
      }
    } else if (read !== null) tree = { manifest: read.sha, files: read.manifest.files.length, bytes: read.bytes };
    const routines = this.#store.records.list('routine').filter(routine => routine.agentId === agent.id).map(routine => ({
      name: routine.name, prompt: routine.prompt, schedule: routine.schedule, enabled: routine.enabled,
      spent: routine.schedule.kind === 'once' && routine.lastScheduledAt !== null,
      ...(routine.check ? { check: routine.check } : {}), ...(routine.builtin ? { builtin: routine.builtin } : {}),
    }));
    const payload: BotMovePayload = {
      v: legacy ? 1 : 2, requestId, from: { coreId: self, name },
      profile: {
        id: agent.id, name: agent.name, domain: agent.domain, instructions: agent.instructions, avatar: agent.avatar, status: agent.status === 'paused' ? 'paused' : 'active',
        ...(agent.builtin === undefined ? {} : { builtin: agent.builtin }), ...(agent.pinned === true ? { pinned: true as const } : {}), projectIds,
        ...(agent.notify === undefined ? {} : { notify: agent.notify }), ...(agent.watchMinutes == null ? {} : { watchMinutes: agent.watchMinutes }),
        ...(agent.rights == null ? {} : { rights: agent.rights }),
        selection: { providerId: agent.selection.providerId, model: agent.selection.model, effort: agent.selection.effort, permissionMode: agent.selection.permissionMode },
        ...(this.#store.pictures.has(agent.avatar) ? { picture: this.#store.pictures.get(agent.avatar).dataUrl } : {}),
      },
      settings, brain, ...(tree === undefined ? {} : { tree }), routines,
      history,
      facts: this.#facts(agent),
    };
    const blobs = read?.blobs ?? new Map<string, Buffer>();
    // The text a bot carries must fit; its picture rides along only in the room left, since the sealed body has one bound
    // (MAX_BODY). One that does not fit stays behind and the bot wears its robot there, unless that machine already holds it.
    const { picture, ...profile } = payload.profile;
    const bytes = Buffer.byteLength(JSON.stringify({ ...payload, profile, left: this.#left(agent, history, false, work) }));
    if (bytes > MOVE_PAYLOAD_MAX) {
      throw refused(`agents.move: ${agent.name} comes to ${bytes} bytes, more than the ${MOVE_PAYLOAD_MAX} a move carries; shorten its instructions${legacy ? ' or its brain files' : ''} first`, { field: 'agentId', bytes, max: MOVE_PAYLOAD_MAX });
    }
    const dropped = picture !== undefined && bytes + Buffer.byteLength(JSON.stringify({ picture })) > MOVE_PAYLOAD_MAX;
    if (dropped) this.#core.log('info', `agent ${agent.id}: its picture is too large to travel with a move; the target machine draws its robot unless it holds the picture`);
    const left = legacy ? {} : { left: this.#left(agent, history, dropped, work) };
    return { payload: { ...payload, ...(dropped ? { profile } : {}), ...left }, blobs };
  }

  /** What a refusal or a silence of the target becomes for the owner. Nothing changed here. */
  #failure(peer: CoordinationPeer, error: unknown): RpcFailure {
    const machine = machineArg(this.#core, peer);
    if (error instanceof RpcFailure) return error;
    if (error instanceof PeerRefusal) {
      if (error.message.startsWith(OLD_CORE)) return refused(`agents.move: update Boite on ${peer.name}; it cannot take a mochi from another machine yet`, { field: 'machine', machine, expected: 'features.botMove' });
      return refused(error.message, { field: 'machine', machine });
    }
    if (error instanceof PeerGone) return refused(`agents.move: ${peer.name} removed this machine from its group`, { field: 'machine', machine });
    return refused(`agents.move: ${peer.name} did not answer (${error instanceof Error ? error.message : String(error)}); the mochi stays here, and the same requestId tries again without moving it twice`, { field: 'machine', machine, reason: 'unreachable' });
  }

  /** The target holds the bot: this machine keeps its thread, archived with a line, and nothing else of it (`#forget`). */
  #leave(agent: AgentProfile, thread: ThreadSummary | null, peer: CoordinationPeer): void {
    if (agent.builtin === 'contacts') {
      for (const contact of this.#core.contacts.list()) this.#core.contacts.messages.deferQueued(contact);
    }
    if (thread !== null) {
      this.#core.agentRuntime.line(agent.id, `Moved to ${peer.name}`);
      if (!thread.archived) this.#core.threads.archive(thread.id, true);
    }
    this.#core.bus.afterCommit(() => {
      this.#store.records.transaction(() => {
        for (const routine of this.#store.records.list('routine').filter(r => r.agentId === agent.id)) this.#store.records.remove('routine', routine.id);
        for (const session of this.#store.records.list('session').filter(s => s.agentId === agent.id)) this.#store.records.remove('session', session.id);
        this.#store.triggers.removeForAgent(agent.id);
        this.#store.remote.removeForAgent(agent.id);
        this.#store.mail.removeForAgent(agent.id);
        this.#store.records.remove('profile', agent.id);
      });
    });
  }

  /** What is left of a bot whose records are gone: its settings, its brain folder's name, what others show of it. Safe to run again. */
  #forget(agent: AgentProfile, thread: ThreadSummary | null): void {
    this.#core.agentRuntime.forget(agent.id);
    this.#unqueue(agent.id);
    // Its settings: every key that ends with the bot's or its thread's id.
    const ends = [`:${agent.id}`, ...(thread === null ? [] : [`:${thread.id}`])];
    const keys = this.#core.journal.db.query("SELECT key FROM settings WHERE key LIKE 'agents:%' OR key LIKE 'group-bots:%' OR key LIKE 'resident-follow:%'").all() as { key: string }[];
    for (const { key } of keys) if (ends.some(end => key.endsWith(end)) && !key.startsWith(MOVED_OUT)) this.#core.journal.deleteSetting(key);
    // The brain stays on disk under another name: nothing the bot wrote is deleted.
    const path = this.#store.resident.brainPath(agent.id);
    if (existsSync(path)) {
      try { renameSync(path, `${path}-moved-${new Date().toISOString().replace(/[:.]/g, '-')}`); }
      catch (error) { this.#core.log('warn', `agent ${agent.id}: its brain folder ${path} stays as it is after the move: ${String(error)}`); }
    }
    if (thread !== null) this.#hooks.forgetThread(thread.id);
    this.#store.group.refreshLeases();
    // The other machines drop its card.
    this.#store.roster.left();
    this.#store.changed();
  }

  // -- the machine it arrives on (`move-in.ts`) -----------------------------------

  /** `bot.move` from a member (`BotArrivals.receive`). */
  receive(peer: CoordinationPeer, raw: unknown): Receipt | Missing { return this.#arrivals.receive(peer, raw); }

  /** `bot.move.files` from a member (`BotArrivals.receiveFiles`). */
  receiveFiles(peer: CoordinationPeer, raw: unknown): { held: string[]; at: Record<string, number> } { return this.#arrivals.receiveFiles(peer, raw); }
}
