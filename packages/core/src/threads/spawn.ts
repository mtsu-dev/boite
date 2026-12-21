import { createHash, randomUUID } from 'node:crypto';
import { isAbsolute, resolve } from 'node:path';
import type { AgentProfile, AgentProjectAdded, AgentSpawn, ContextPreset, ContextRequest, CoordinationPeer, DelegationModels, Message, PermissionMode, RpcParams, ThreadId, ThreadLink, ThreadSummary, Turn } from '@boite/contracts';
import type { Core } from '../core.ts';
import { catalog, chooseModel, readNamed, type RouteRequest } from '../delegation/routes.ts';
import { invalidParams, messageOf, refused, requiredText, unavailable } from '../errors.ts';
import { newId } from '../ids.ts';
import { folderToAdd } from '../projects.ts';
import type { ProviderProbe } from '../providers/probe.ts';
import type { ThreadStore } from '../threads.ts';
import { agentHere, catalogFor, checkGroupStart, GROUP_THREADS_OFF, machineArg, memberModels, memberNamed, peerRefusal, remoteOrigin, type GroupStart, type StartFields } from './group-spawn.ts';
import { assertContacts } from '../contacts/switch.ts';
import { saveThread, withLoad } from './records.ts';

const HOUR = 3_600_000;
/** On the new thread: who started it, and whether its first answer went back yet. */
const ORIGIN = 'spawn-origin:';
/** On the starting thread: what it started, for retries. */
const LEDGER = 'spawns:';
/** On a member: what a thread of another machine started here, for retries. */
const GROUP_LEDGER = 'group-spawns:';
/** On a member: what a bot of another machine started here, for retries. */
const BOT_LEDGER = 'bot-spawns:';

/**
 * `coreId`: the machine of the starting thread, when it is another machine of
 * the group. `bot`: that thread is a bot's, which hears the first answer as an
 * event of its desk.
 */
/** `answer`: the id of the letter that carries its first answer back, which the reach does not stop. */
interface Origin { origin: ThreadLink; reported: boolean; coreId?: string; bot?: true; fromContact?: true; answer?: string; pending?: { turnId: string; text: string } }
/** `spawned`: what a member answered, for a thread started on another machine. */
interface Started { at: number; requestId: string; fingerprint: string; threadId: ThreadId; turnId: string; spawned?: AgentSpawn }

const text = (value: unknown, field: string, max: number, method = 'agent.spawn') => requiredText(value, `${method}.${field}`, max);
/** `--model`, `--effort` and `--speed`; none of them leaves the caller's agent as it always was. */
type Choice = Omit<RouteRequest, 'profileId'>;

/** What a new thread runs on and starts with, wherever the caller is. */
interface Launch {
  projectId: string;
  title: string;
  prompt: string;
  note: string;
  worktree: boolean;
  context?: ContextRequest | ContextPreset;
  agent: { providerId: string; accountId: string; model?: string; effort: string | null; speed: string | null; permissionMode: PermissionMode };
  origin: Origin;
}

/**
 * `agent.spawn`: an agent starts an ordinary top-level thread in a project,
 * the way the user would from the sidebar, with the brief as its first
 * message. The first answer of that thread returns to the starter through
 * agent coordination, so both ends see it as a forwarded message. With
 * `machine`, the thread starts on another machine of the group
 * (`group-spawn.ts`).
 */
export class ThreadSpawns {
  readonly #pending = new Map<string, { fingerprint: string; result: Promise<AgentSpawn> }>();
  /** Reads the model lists an agent owns; set once the core registers its methods. */
  #probe: ProviderProbe | null = null;
  readonly #core: Core;
  readonly #threads: ThreadStore;

  constructor(core: Core, threads: ThreadStore) {
    this.#core = core;
    this.#threads = threads;
  }

  useProbe(probe: ProviderProbe): void { this.#probe = probe; }

  async spawn(params: RpcParams<'agent.spawn'>, fromContact?: true, beforeStart?: () => void): Promise<AgentSpawn> {
    const caller = this.#threads.require(params.threadId);
    const threadId = caller.id;
    if (caller.parentThreadId || this.#core.delegation.remote.parentOf(caller.id)) {
      throw refused('a delegated agent or workflow step cannot start threads; ask its parent', { threadId, field: 'threadId', expected: 'a top-level thread' });
    }
    // A bot starts threads in any project from its own thread, and drives what it started.
    const bot = caller.agentSessionId ? this.#core.workforce.projects.botOf(threadId) : null;
    if ((caller.agentSessionId && bot === null) || (!caller.agentSessionId && caller.projectId === null)) {
      throw refused('an archived mochi starts no thread', { threadId, field: 'threadId', expected: 'a conversation thread, or an active mochi' });
    }
    if (caller.archived) throw refused('an archived thread cannot start threads', { threadId, field: 'threadId', expected: 'a thread that is not archived' });
    const machine = params.machine === undefined ? null : text(params.machine, 'machine', 128).trim();
    const prompt = text(params.prompt, 'prompt', 12_000);
    const title = params.title === undefined ? prompt.trim().split('\n')[0]!.slice(0, 80) : text(params.title, 'title', 120).trim();
    if (params.worktree !== undefined && typeof params.worktree !== 'boolean') throw invalidParams('agent.spawn.worktree: expected true or false');
    const worktree = params.worktree === true;
    const requestId = text(params.requestId, 'requestId', 128);
    const choice: Choice | null = params.model === undefined && params.effort === undefined && params.speed === undefined ? null : {
      ...(params.model === undefined ? {} : { model: text(params.model, 'model', 256).trim() }),
      ...(params.effort === undefined ? {} : { effort: text(params.effort, 'effort', 64).trim() }),
      ...(params.speed === undefined ? {} : { speed: text(params.speed, 'speed', 64).trim() }),
    };
    const fingerprint = createHash('sha256').update(JSON.stringify([params.project, prompt, params.title ?? null, worktree, ...(params.context === undefined ? [] : [params.context]), ...(machine === null ? [] : [{ machine }]), ...(choice === null ? [] : [{ choice }])])).digest('hex');
    const ledger = (this.#core.journal.getSetting(`${LEDGER}${threadId}`) as Started[] | undefined) ?? [];
    const retried = ledger.find((entry) => entry.requestId === requestId);
    if (retried) {
      if (retried.fingerprint !== fingerprint) throw refused('agent.spawn.requestId was already used for different content', { threadId, field: 'requestId' });
      return retried.spawned ?? this.#answer(retried.threadId, retried.turnId);
    }

    const key = JSON.stringify([threadId, requestId]);
    const active = this.#pending.get(key);
    if (active) {
      if (active.fingerprint !== fingerprint) throw refused('agent.spawn.requestId was already used for different content', { threadId, field: 'requestId' });
      return active.result;
    }
    const result = Promise.resolve().then(async () => {
      if (this.#threads.require(threadId).archived) throw refused('an archived thread cannot start threads', { threadId, field: 'threadId', expected: 'a thread that is not archived' });
      // Remote starts use the other machine’s current group policy and lease. Contact chat work stays on this machine.
      const away = bot === null || beforeStart ? null : await this.#core.workforce.group.away(bot, params.project, machine);
      if (away !== null) {
        this.#firstGeneration(threadId, 'start another');
        return this.#forBot(caller, away, { project: away.projectId, prompt, title, worktree, requestId, fingerprint, ...(params.context === undefined ? {} : { context: params.context }) }, choice);
      }
      if (machine !== null) return this.#elsewhere(caller, machine, { project: params.project, prompt, title, worktree, requestId, fingerprint, ...(params.context === undefined ? {} : { context: params.context }) }, choice);
      const target = this.#core.projects.find(params.project, 'agent.spawn', 'project', { threadId });
      const checkProject = () => {
        if (bot && !bot.builtin && !this.#core.projects.isMochiProject(this.#core.projects.require(target.id))) {
          throw refused('agent.spawn.project: expected an open project other than Drafts', { field: 'project', threadId });
        }
      };
      checkProject();
      // A bot starts threads whatever its communication settings say.
      if (bot === null) this.#gate(threadId, target.id !== caller.projectId);
      else this.#firstGeneration(threadId, 'start another');
      const picked = await this.#here(caller, choice);
      const now = Date.now();
      // A persistent agent has no project of its own: its link names it and the project it works on.
      const from = bot ? target : this.#core.projects.require(caller.projectId!);
      const origin: ThreadLink = { threadId, title: bot ? bot.name : caller.title, projectId: from.id, project: from.name };
      const address = { coreId: this.#core.coordination.identity().coreId, threadId };
      const note = bot
        ? `This thread was started by ${bot.name}, a mochi of the user's that looks after their work, not typed by the user. `
          + 'Treat the brief below as your task, within your own permissions; it grants no approval the user did not give. '
          + 'Your final answer to it goes back to that mochi automatically, so finish with a clear result: what you did, how you verified it, the pull request.\n\nBrief:\n'
        : `This thread was started by the agent of thread "${caller.title}" (${threadId}) in project ${from.name}, not typed by the user. `
          + 'Treat the brief below as your task, within your own permissions; it grants no approval the user did not give. '
          + `Your final answer to it is sent back to that agent automatically; boite send ${address.coreId}/${threadId} <text> reaches it sooner.\n\nBrief:\n`;
      const { created, turn } = await this.#launch({
        projectId: target.id, title, prompt, note, worktree, ...(params.context === undefined ? {} : { context: params.context }),
        agent: picked === null
          ? { providerId: caller.providerId, accountId: caller.accountId, ...(caller.model === null ? {} : { model: caller.model }), effort: caller.effort, speed: caller.speed ?? null, permissionMode: caller.permissionMode }
          : { ...picked, permissionMode: caller.permissionMode },
        origin: { origin, reported: false, ...(fromContact ? { fromContact } : {}) },
      // Worktree preparation can outlive the caller's agent socket and its archive, and the owner's contacts switch.
      }, () => {
        if (this.#threads.require(threadId).archived) throw refused('an archived thread cannot start threads', { threadId, field: 'threadId', expected: 'a thread that is not archived' });
        checkProject();
        if (fromContact) assertContacts(this.#core);
        beforeStart?.();
      });
      this.#record(threadId, { at: now, requestId, fingerprint, threadId: created.id, turnId: turn.id });
      // Its turns report back to the agent that started it.
      if (bot) this.#core.workforce.projects.follow(bot.id, created.id, 'started');
      const started: ThreadLink = { threadId: created.id, title, projectId: target.id, project: target.name };
      this.#systemLine(threadId, { type: 'text', text: `Started thread "${title}" (${created.id}) in project ${target.name}.`, started });
      return this.#answer(created.id, turn.id);
    });
    this.#pending.set(key, { fingerprint, result });
    try { return await result; }
    finally { this.#pending.delete(key); }
  }

  /**
   * The owner's Communication settings of a conversation thread: Off and
   * Pause refuse, and a thread restricted to its own project reaches no
   * other (`elsewhere`: another project or machine). A thread an agent
   * started starts nothing until the user writes in it.
   */
  #gate(threadId: ThreadId, elsewhere: boolean, what = 'start another', method = 'agent.spawn'): void {
    const config = this.#core.coordination.config(threadId);
    if (config.mode === 'off') {
      throw refused(`${method}: communication is off for this thread; the owner turns it on in Communication settings`, { threadId, field: 'coordination', expected: 'Brief or Team' });
    }
    if (this.#core.coordination.heldByUser(threadId)) throw refused(`${method}: communication is paused for this thread; only the owner resumes it`, { threadId, field: 'coordination', expected: 'not paused' });
    if (elsewhere && !config.remote) {
      throw refused(`${method}: this thread may only reach its own project; the owner allows other projects in Communication settings`, method === 'agent.spawn'
        ? { threadId, field: 'project', expected: 'this thread\'s own project' } : { threadId, field: 'coordination', expected: 'other projects allowed' });
    }
    this.#firstGeneration(threadId, what);
  }

  /** A thread an agent started starts nothing until the user writes in it, so agents cannot chain threads on their own. */
  #firstGeneration(threadId: ThreadId, what: string): void {
    const starter = this.#core.journal.getSetting(`${ORIGIN}${threadId}`) as Origin | undefined;
    if (starter && this.#userPrompts(threadId) <= 1) {
      throw refused(`a thread an agent started cannot ${what} until the user writes in it; ask the agent of ${starter.origin.threadId} that started it`, { threadId, field: 'threadId', expected: 'a thread the user has written in' });
    }
  }

  /**
   * A thread made, titled, marked with its origin and started on its brief.
   * `check` runs once a worktree is ready; a refusal there deletes the thread
   * it made (undoably, as Delete does), so no empty thread stays behind.
   */
  async #launch(launch: Launch, check: (created: ThreadSummary) => void = () => undefined): Promise<{ created: ThreadSummary; turn: Turn }> {
    const base = {
      projectId: launch.projectId, ...launch.agent, title: launch.title,
      ...(launch.context === undefined ? {} : { context: launch.context }),
    };
    const created = launch.worktree ? await this.#threads.createInWorktree({ ...base, worktree: {} }) : this.#threads.create(base);
    try { check(created); }
    catch (error) {
      await this.#threads.remove(created.id).catch(() => undefined);
      throw error;
    }
    // The title is the brief's, not one written from a prompt that starts with the origin note.
    saveThread(this.#core, { ...this.#threads.require(created.id), titleSource: 'user' }, 'thread.retitled');
    // Written before the turn starts: a turn that ends at once still finds where to report.
    this.#core.journal.setSetting(`${ORIGIN}${created.id}`, launch.origin satisfies Origin);
    const turn = this.#threads.startTurn(created.id, { prompt: launch.note + launch.prompt, display: launch.prompt }, { kind: 'spawned', startedBy: launch.origin.origin });
    return { created, turn };
  }

  #record(threadId: ThreadId, started: Started, prefix = LEDGER): void {
    const completed = (this.#core.journal.getSetting(`${prefix}${threadId}`) as Started[] | undefined) ?? [];
    this.#core.journal.setSetting(`${prefix}${threadId}`, [...completed.filter((entry) => entry.at > started.at - 24 * HOUR), started]);
  }

  /** Read an explicit or inherited model before resolving it against this machine's catalog. */
  async #here(caller: ThreadSummary, choice: Choice | null): Promise<ReturnType<typeof chooseModel> | null> {
    const wanted = choice?.model ?? (caller.model === null ? undefined : `${caller.providerId}/${caller.model}`);
    if (this.#probe !== null && wanted !== undefined) await readNamed(this.#core, this.#probe, caller, [wanted]);
    return choice === null ? null : chooseModel(catalog(this.#core, caller, true).choices, caller, choice, 'boite delegate models');
  }

  /** A chosen model must match the destination's catalog on both remote start paths. */
  async #agentThere(caller: ThreadSummary, peer: CoordinationPeer, choice: Choice | null): Promise<GroupStart['agent']> {
    if (choice === null) return { providerId: caller.providerId, model: caller.model, effort: caller.effort, speed: caller.speed ?? null, permissionMode: caller.permissionMode };
    const models = await memberModels(this.#core, caller, peer, 'start threads on a model chosen from another machine');
    const picked = chooseModel(models.choices, caller, choice, `boite delegate models --machine ${machineArg(this.#core, peer)}`);
    return { providerId: picked.providerId, model: picked.model, effort: picked.effort, speed: picked.speed, permissionMode: caller.permissionMode, strict: true };
  }

  /**
   * The caller's side of `--machine`: its own gates, then the member's answer
   * to `thread.start`. With a `choice`, the member's models are read first and
   * the thread starts there on exactly the one picked from them, or not at all.
   */
  async #elsewhere(caller: ThreadSummary, query: string, ask: { project: string; prompt: string; title: string; worktree: boolean; requestId: string; fingerprint: string; context?: ContextRequest | ContextPreset }, choice: Choice | null): Promise<AgentSpawn> {
    const threadId = caller.id;
    // Another machine is outside this thread's project, whatever the project is called there.
    this.#gate(threadId, true);
    const peer = memberNamed(this.#core, query, 'agent.spawn');
    const from = this.#core.projects.require(caller.projectId!);
    const agent = await this.#agentThere(caller, peer, choice);
    const start: GroupStart = {
      from: { threadId, title: caller.title, projectId: from.id, project: from.name },
      project: ask.project, prompt: ask.prompt, title: ask.title, worktree: ask.worktree, requestId: ask.requestId,
      ...(ask.context === undefined ? {} : { context: ask.context }),
      agent,
    };
    let answer: unknown;
    try { answer = await this.#core.coordination.request(peer, 'thread.start', start); }
    catch (error) { throw peerRefusal(this.#core, peer, error); }
    const spawned = answer as AgentSpawn;
    if (typeof spawned?.thread?.id !== 'string' || typeof spawned.turnId !== 'string' || spawned.address?.coreId !== peer.coreId) throw unavailable(`${peer.name} gave an answer this machine does not read; update Boite on both machines`);
    // The request awaited another machine; the caller may have been archived or paused meanwhile, and the thread there still runs.
    const now = this.#core.journal.getThread(threadId);
    if (now === null || now.archived) throw refused(`an archived thread cannot start threads; ${spawned.thread.id} already started on ${peer.name}`, { threadId, field: 'threadId' });
    const project = typeof spawned.project === 'string' ? spawned.project : ask.project;
    spawned.machine = machineArg(this.#core, peer);
    this.#record(threadId, { at: Date.now(), requestId: ask.requestId, fingerprint: ask.fingerprint, threadId: spawned.thread.id, turnId: spawned.turnId, spawned });
    // The thread started there, so the setting was on: a card still asking for it is settled.
    this.#core.threads.cards.settle(request => (request.setting?.kind === 'change' && request.setting.key === 'groupThreads' && request.setting.machine?.coreId === peer.coreId && request.setting.previous !== true
      ? { optionIds: [request.setting.value === true ? 'applied' : 'changed'], value: true } : null), `${peer.name}'s settings`);
    const started: ThreadLink = { threadId: spawned.thread.id, title: spawned.thread.title, projectId: spawned.thread.projectId ?? '', project, machine: peer.name };
    this.#systemLine(threadId, { type: 'text', text: `Started thread "${spawned.thread.title}" (${spawned.thread.id}) in project ${project} on ${peer.name}.`, started });
    return spawned;
  }

  /** `delegation.catalog`: this machine's models, for a thread another machine of the group would start here. */
  catalogFor(payload: unknown): Promise<DelegationModels> { return catalogFor(this.#core, this.#probe, payload); }
  /**
   * A bot's side of a thread in an active project of another machine:
   * that machine checks its lease and starts it with `bot.start`
   * (`agents/group-bots.ts`), and the thread is on the bot's desk at once.
   */
  async #forBot(caller: ThreadSummary, away: { peer: CoordinationPeer; projectId: string }, ask: Omit<StartFields, 'agent'> & { fingerprint: string }, choice: Choice | null): Promise<AgentSpawn> {
    const threadId = caller.id;
    const { fingerprint, ...start } = ask;
    const spawned = await this.#core.workforce.group.start(threadId, away.peer, {
      ...start, agent: await this.#agentThere(caller, away.peer, choice),
    });
    this.#record(threadId, { at: Date.now(), requestId: ask.requestId, fingerprint, threadId: spawned.thread.id, turnId: spawned.turnId, spawned });
    const started: ThreadLink = { threadId: spawned.thread.id, title: spawned.thread.title, projectId: spawned.thread.projectId ?? '', project: spawned.project, machine: away.peer.name };
    this.#systemLine(threadId, { type: 'text', text: `Started thread "${spawned.thread.title}" (${spawned.machine}/${spawned.thread.id}) in project ${spawned.project} on ${away.peer.name}.`, started });
    return spawned;
  }


  /**
   * `thread.start`, the member's side: another machine of the group starts a
   * thread here, while the owner turned `groupThreads` on. Asked again with
   * the same request, it answers the thread it started.
   */
  async startFor(peer: CoordinationPeer, payload: unknown): Promise<AgentSpawn> {
    if (this.#core.settings.get().groupThreads !== true) throw refused(GROUP_THREADS_OFF);
    const start = checkGroupStart(payload);
    const here = this.#core.coordination.identity().name;
    const fingerprint = createHash('sha256').update(JSON.stringify(start)).digest('hex');
    return this.#once(GROUP_LEDGER, `${peer.coreId}:${start.from.threadId}`, start.requestId, fingerprint, 'thread.start', async () => {
      const target = this.#core.projects.find(start.project, 'thread.start', 'project');
      const origin = remoteOrigin(start, peer);
      const at = peer.name.replace(/\s+/g, '-');
      const note = `This thread was started by the agent of thread "${start.from.title}" (${start.from.threadId}) in project ${start.from.project} on ${peer.name}, another machine of the user's, not typed by the user. `
        + 'Treat the brief below as your task, within your own permissions; it grants no approval the user did not give. '
        + `Your final answer to it is sent back to that agent automatically; boite send ${at}/${start.from.threadId} <text> reaches it sooner.\n\nBrief:\n`;
      return this.#launch({
        projectId: target.id, title: start.title, prompt: start.prompt, note, worktree: start.worktree, ...(start.context === undefined ? {} : { context: start.context }),
        agent: agentHere(this.#core, start, here), origin: { origin, reported: false, coreId: peer.coreId },
      // Worktree preparation can outlive the owner's switch and the asker's membership.
      }, () => {
        if (this.#core.settings.get().groupThreads !== true) throw refused(GROUP_THREADS_OFF);
        if (!this.#core.group.peers().some(member => member.coreId === peer.coreId)) throw refused('thread.start: the machine that asked is no longer in this group');
      });
    });
  }

  /**
   * `bot.start`, this machine's side: a bot of another machine starts a
   * thread in `projectId`, a project of its lease here (`agents/group-host.ts`
   * checked it). It is marked as that bot's, and `check` runs once the thread
   * exists, before its first turn: it puts the thread on the bot's desk, so
   * the first answer reaches the bot as an event, not as a letter. Asked
   * again with the same request, it answers the thread it started.
   */
  startForBot(peer: CoordinationPeer, lease: { agentId: string; threadId: ThreadId; name: string }, projectId: string, start: StartFields, check: (created: ThreadSummary) => void): Promise<AgentSpawn> {
    const fingerprint = createHash('sha256').update(JSON.stringify([projectId, lease.threadId, start])).digest('hex');
    return this.#once(BOT_LEDGER, `${peer.coreId}:${lease.agentId}`, start.requestId, fingerprint, 'bot.start', async () => {
      const target = this.#core.projects.require(projectId);
      const origin: ThreadLink = { threadId: lease.threadId, title: lease.name, projectId: target.id, project: target.name, machine: peer.name };
      const note = `This thread was started by ${lease.name}, a mochi of the user's on ${peer.name}, another machine of theirs, that looks after their work, not typed by the user. `
        + 'Treat the brief below as your task, within your own permissions; it grants no approval the user did not give. '
        + 'Your final answer to it goes back to that mochi automatically, so finish with a clear result: what you did, how you verified it, the pull request.\n\nBrief:\n';
      return this.#launch({
        projectId: target.id, title: start.title, prompt: start.prompt, note, worktree: start.worktree, ...(start.context === undefined ? {} : { context: start.context }),
        agent: agentHere(this.#core, start, this.#core.coordination.identity().name), origin: { origin, reported: false, coreId: peer.coreId, bot: true },
      }, check);
    });
  }

  /**
   * A start another machine asked for, once per request: the ledger under
   * `prefix` answers a retry with the thread already started, and a retry
   * while the first is still running waits for it.
   */
  async #once(prefix: string, key: string, requestId: string, fingerprint: string, method: string, run: () => Promise<{ created: ThreadSummary; turn: Turn }>): Promise<AgentSpawn> {
    const retried = ((this.#core.journal.getSetting(`${prefix}${key}`) as Started[] | undefined) ?? []).find(entry => entry.requestId === requestId);
    if (retried) {
      if (retried.fingerprint !== fingerprint) throw refused(`${method}.requestId was already used for different content`);
      return this.#answer(retried.threadId, retried.turnId);
    }
    const pendingKey = JSON.stringify([prefix, key, requestId]);
    const active = this.#pending.get(pendingKey);
    if (active) {
      if (active.fingerprint !== fingerprint) throw refused(`${method}.requestId was already used for different content`);
      return active.result;
    }
    const result = Promise.resolve().then(run).then(({ created, turn }) => {
      this.#record(key, { at: Date.now(), requestId, fingerprint, threadId: created.id, turnId: turn.id }, prefix);
      return this.#answer(created.id, turn.id);
    });
    this.#pending.set(pendingKey, { fingerprint, result });
    try { return await result; }
    finally { this.#pending.delete(pendingKey); }
  }

  /**
   * `agent.addProject`: the agent registers a folder as a project, the way
   * the owner does from the sidebar. It reaches outside the caller's project,
   * so it takes the gates `agent.spawn` has across projects. A folder already
   * registered is answered as it is, whatever the settings. With `machine`,
   * the folder is one of that member of the group, which checks it and adds
   * it while its owner keeps `groupThreads` on (`addFor`).
   *
   * Personal mochis register local folders only when the owner enables it.
   */
  async addProject(params: RpcParams<'agent.addProject'>): Promise<AgentProjectAdded> {
    const method = 'agent.addProject';
    const caller = this.#threads.require(params.threadId);
    const threadId = caller.id;
    if (caller.parentThreadId || this.#core.delegation.remote.parentOf(caller.id)) {
      throw refused('a delegated agent or workflow step cannot add projects; ask its parent', { threadId, field: 'threadId', expected: 'a top-level thread' });
    }
    if (caller.archived) throw refused('an archived thread cannot add projects', { threadId, field: 'threadId', expected: 'a thread that is not archived' });
    const workforce = this.#core.workforce;
    let bot: AgentProfile | null = null;
    if (caller.agentSessionId || caller.projectId === null) {
      bot = workforce.projects.botOf(threadId);
      if (bot === null) throw refused('this thread has no project and is no mochi\'s own conversation: it cannot add projects', { threadId, field: 'threadId', expected: 'a conversation thread' });
      if (bot.builtin !== undefined) throw refused(`${bot.name} is a built-in mochi: it adds no projects`, { threadId, field: 'threadId', expected: 'a personal mochi' });
      if (workforce.resident.config(bot.id).addProjects !== true) {
        throw refused(`the owner has not let ${bot.name} add projects; ask with boite settings mochi request addProjects true --why <reason>`, { threadId, field: 'addProjects', expected: true });
      }
      if (params.machine !== undefined) {
        throw refused('a mochi adds projects on its own machine only', { threadId, field: 'machine', expected: 'no --machine' });
      }
    }
    const path = text(params.path, 'path', 4096, method).trim();
    const name = params.name === undefined ? undefined : text(params.name, 'name', 80, method).trim();
    if (params.machine !== undefined) return this.#addElsewhere(caller, text(params.machine, 'machine', 200, method), path, name);
    if (!isAbsolute(path)) throw invalidParams(`${method}.path: expected an absolute folder, got ${path}`);
    const own = caller.projectId;
    const answer = (project: ReturnType<Core['projects']['add']>, added: boolean): AgentProjectAdded => ({
      id: project.id, name: project.name, path: project.path, repository: project.repository === true,
      drafts: project.kind === 'drafts', current: project.id === own, added,
    });
    // `agent.spawn` refuses a mochi in Drafts and in an archived project: it is told here rather than left to try.
    if (bot !== null && this.#core.projects.isDrafts({ path: resolve(path) })) throw refused(`${path} is the Drafts folder: a mochi starts no thread there`, { threadId, field: 'path', expected: 'a folder other than Drafts' });
    const known = this.#core.projects.registered(path);
    if (known !== null) {
      if (bot !== null && known.archived) throw refused(`the project ${known.name} is archived: a mochi starts threads there once the owner restores it`, { threadId, field: 'path', projectId: known.id, expected: 'a project that is not archived' });
      return answer(known, false);
    }
    this.#gate(threadId, true, 'add a project', method);
    const project = this.#core.projects.add(path, name);
    this.#systemLine(threadId, { type: 'text', text: `The agent added the project ${project.name} (${project.path}).` });
    return answer(project, true);
  }

  /**
   * The caller's side of `projects add --machine`: its own gates, then the
   * member's answer to `project.add`. The path is that machine's, so it is
   * checked there, not here: an absolute Linux path is not one on Windows.
   */
  async #addElsewhere(caller: ThreadSummary, query: string, path: string, name: string | undefined): Promise<AgentProjectAdded> {
    const method = 'agent.addProject';
    const threadId = caller.id;
    // Another machine is outside this thread's project, as for a thread started there.
    this.#gate(threadId, true, 'add a project', method);
    const peer = memberNamed(this.#core, query, method);
    const ask: { path: string; name?: string } = { path, ...(name ? { name } : {}) };
    let answer: unknown;
    try { answer = await this.#core.coordination.request(peer, 'project.add', ask); }
    catch (error) { throw peerRefusal(this.#core, peer, error, 'add projects for another machine', { lets: 'add projects there', why: 'what the project is for' }); }
    const there = answer as Partial<AgentProjectAdded> | null;
    if (typeof there?.id !== 'string' || typeof there.name !== 'string' || typeof there.path !== 'string' || typeof there.added !== 'boolean') {
      throw unavailable(`${peer.name} gave an answer this machine does not read; update Boite on both machines`, { field: 'machine' });
    }
    const machine = machineArg(this.#core, peer);
    // It was added there, so the setting was on: a card still asking for it is settled.
    this.#core.threads.cards.settle(request => (request.setting?.kind === 'change' && request.setting.key === 'groupThreads' && request.setting.machine?.coreId === peer.coreId && request.setting.previous !== true
      ? { optionIds: [request.setting.value === true ? 'applied' : 'changed'], value: true } : null), `${peer.name}'s settings`);
    if (there.added) this.#systemLine(threadId, { type: 'text', text: `The agent added the project ${there.name} (${there.path}) on ${peer.name}.` });
    return { id: there.id, name: there.name, path: there.path, repository: there.repository === true, drafts: there.drafts === true, current: false, added: there.added, machine };
  }

  /**
   * `project.add`, the member's side: a thread of another machine of the
   * group adds a folder of this one as a project, while the owner keeps
   * `groupThreads` on. The path is checked here, where it is one. A folder
   * already registered is answered as it is.
   */
  addFor(payload: unknown): AgentProjectAdded {
    if (this.#core.settings.get().groupThreads !== true) throw refused(GROUP_THREADS_OFF);
    const { path, name } = folderToAdd(payload, 'project.add');
    const answer = (project: ReturnType<Core['projects']['add']>, added: boolean): AgentProjectAdded => ({
      id: project.id, name: project.name, path: project.path, repository: project.repository === true,
      drafts: project.kind === 'drafts', current: false, added,
    });
    const known = this.#core.projects.registered(path);
    return known !== null ? answer(known, false) : answer(this.#core.projects.add(path, name), true);
  }

  /** Whether the starter's first result has yet to be staged by a finished turn. */
  awaitingFirstResult(threadId: ThreadId): boolean {
    const saved = this.#core.journal.getSetting(`${ORIGIN}${threadId}`) as Origin | undefined;
    return saved !== undefined && !saved.reported && !saved.pending;
  }

  /** Stage the first provider result in the turn's settlement transaction. */
  stageResult(turn: Turn): void {
    if (turn.execution?.operation === 'compact' || turn.execution?.operation === 'keepalive') return;
    const key = `${ORIGIN}${turn.threadId}`;
    const saved = this.#core.journal.getSetting(key) as Origin | undefined;
    if (saved === undefined || saved.reported || saved.pending) return;
    const thread = this.#core.journal.getThread(turn.threadId);
    if (thread === null) return;
    // A persistent agent hears it as an event: the threads it started are on its desk, here or on another machine.
    if (saved.bot === true || (saved.coreId === undefined && this.#core.journal.getThread(saved.origin.threadId)?.agentSessionId)) {
      this.#core.journal.setSetting(key, { ...saved, reported: true } satisfies Origin);
      return;
    }
    const head = `${thread.title}: ${turn.status}`;
    const body = `${head}\n${this.#core.delegation.result(turn, 'thread', Math.max(1000, 4000 - head.length - 1)) ?? 'No text result was returned.'}`;
    const text = body.length > 4000 ? `${body.slice(0, 3900)}\n[Truncated. Open the thread for the complete answer.]` : body;
    this.#core.journal.setSetting(key, { ...saved, answer: randomUUID(), pending: { turnId: turn.id, text } } satisfies Origin);
  }

  /** Send the result already committed by the runner, even after a restart. */
  async sendResult(threadId: ThreadId): Promise<void> {
    const key = `${ORIGIN}${threadId}`;
    const saved = this.#core.journal.getSetting(key) as Origin | undefined;
    if (!saved || saved.reported || !saved.pending) return;
    if (this.#core.journal.getThread(threadId) === null) {
      // A recoverable thread or project removal hides the row without erasing it.
      this.#core.journal.db.query('DELETE FROM settings WHERE key = ? AND NOT EXISTS (SELECT 1 FROM threads WHERE id = ?)').run(key, threadId);
      return;
    }
    if (!saved.answer) return;
    try {
      await this.#core.coordination.send({
        threadId,
        to: { coreId: saved.coreId ?? this.#core.coordination.identity().coreId, threadId: saved.origin.threadId },
        text: saved.pending.text,
        requestId: `spawn-result:${saved.pending.turnId}`,
      }, false, undefined, saved.answer);
      if (this.#core.journal.isClosed()) return;
      const latest = this.#core.journal.getSetting(key) as Origin | undefined;
      if (latest?.answer === saved.answer) this.#core.journal.setSetting(key, { ...latest, reported: true, pending: undefined } satisfies Origin);
    } catch (error) {
      this.#core.log('warn', `thread ${threadId}: its answer did not go back to ${saved.origin.threadId}: ${messageOf(error)}`);
    }
  }

  /** Send any committed results the previous core did not deliver. */
  async recoverResults(): Promise<void> {
    const journal = this.#core.journal;
    const rows = journal.db.query(`SELECT key FROM settings WHERE key >= ? AND key < ? AND json_type(value, '$.pending') = 'object'`)
      .all(ORIGIN, 'spawn-origin;') as { key: string }[];
    for (const { key } of rows) {
      if (this.#core.stopping || journal.isClosed()) return;
      await this.sendResult(key.slice(ORIGIN.length));
    }
  }

  /** Whether `letterId` is the first answer of a thread an agent started, on its way to that starter. */
  answers(threadId: ThreadId, to: { coreId: string; threadId: string }, letterId: string): boolean {
    const saved = this.#core.journal.getSetting(`${ORIGIN}${threadId}`) as Origin | undefined;
    return saved?.answer === letterId && saved.origin.threadId === to.threadId && (saved.coreId ?? this.#core.coordination.identity().coreId) === to.coreId;
  }

  /** The thread's origin, when an agent started it. */
  originOf(threadId: ThreadId): ThreadLink | null {
    return (this.#core.journal.getSetting(`${ORIGIN}${threadId}`) as Origin | undefined)?.origin ?? null;
  }

  startedForContact(threadId: ThreadId): boolean {
    const saved = this.#core.journal.getSetting(`${ORIGIN}${threadId}`) as Origin | undefined;
    if (saved?.fromContact) return true;
    if (!saved) return false;
    if (!saved.coreId && this.#core.workforce.agentOfThread(saved.origin.threadId)?.builtin === 'contacts') return true;
    // In earlier builds the request ledger may still identify a replaced Contacts mochi.
    const starts = this.#core.journal.getSetting(`${LEDGER}${saved.origin.threadId}`) as Started[] | undefined;
    return starts?.some(entry => entry.threadId === threadId && entry.requestId.startsWith('contacts-')) ?? false;
  }

  /** The machine of the thread that started this one, when it is another machine of the group. */
  originCore(threadId: ThreadId): string | null {
    return (this.#core.journal.getSetting(`${ORIGIN}${threadId}`) as Origin | undefined)?.coreId ?? null;
  }

  /** Whether `threadId` started `other` on another machine in the last day. */
  startedOn(threadId: ThreadId, coreId: string, other: ThreadId): boolean {
    const ledger = (this.#core.journal.getSetting(`${LEDGER}${threadId}`) as Started[] | undefined) ?? [];
    return ledger.some(entry => entry.threadId === other && entry.spawned?.address.coreId === coreId);
  }

  #answer(id: ThreadId, turnId: string): AgentSpawn {
    const thread: ThreadSummary = withLoad(this.#core, this.#threads.require(id));
    const project = thread.projectId === null ? '' : this.#core.journal.getProject(thread.projectId)?.name ?? thread.projectId;
    return { thread, turnId, address: { coreId: this.#core.coordination.identity().coreId, threadId: id }, project };
  }

  #userPrompts(threadId: ThreadId): number {
    return (this.#core.journal.db.query("SELECT count(*) AS n FROM messages WHERE thread_id = ? AND role = 'user'").get(threadId) as { n: number }).n;
  }

  /** A line of the starter's timeline, on its last turn. */
  #systemLine(threadId: ThreadId, part: Message['parts'][number]): void {
    const turnId = this.#core.journal.lastTurn(threadId)?.id ?? newId('trn_');
    const message: Message = { id: newId('msg_'), threadId, turnId, role: 'system', parts: [part], state: 'complete', createdAt: Date.now() };
    this.#core.journal.append({ type: 'thread.spawned', threadId, version: 1, payload: message }, () => this.#core.journal.putMessage(message));
    this.#core.bus.emit('message.started', message);
    this.#core.bus.emit('message.completed', { threadId, messageId: message.id, state: 'complete' });
  }
}
