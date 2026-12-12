/**
 * The machine a bot moves to (`bot.move`, `bot.move.files`, `move.ts`): the
 * payload checked, the whole brain staged and written in one rename, the bot
 * created with its thread, routines, facts and move note, and the same request
 * again applying only what the source changed since.
 */
import { randomBytes } from 'node:crypto';
import { rmSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { AGENT_OPEN_FILE, isAgentPicture, resolveModelSelection, type AgentProfile, type AgentRuntimeConfig, type AgentSelection, type AgentSession, type CoordinationPeer, type MoveNotice, type Os, type ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf, refused } from '../errors.ts';
import type { ProviderProbe } from '../providers/probe.ts';
import { movedHistoryRows } from '../threads/move-history.ts';
import { machineArg } from '../threads/group-spawn.ts';
import { defaultModel, knownModels } from '../threads/selection.ts';
import { MOVE_NOTE_PREFIX, withLoad } from '../threads/records.ts';
import { rewriteBrainFile } from './brain-files.ts';
import { defaultAccount, BUILTIN_TEXT } from './builtin.ts';
import { remoteGrant } from './group-bots.ts';
import {
  BrainStaging, brainCounts, brainEntryPrint, hostOs, makeBrainFolder, placeBrain, readManifest, readPieces, removeBrainEntry, tooLong, WINDOWS_FULL_PATH_MAX, writeBrainEntry, wrongSize,
  type BrainManifest,
} from './move-brain.ts';
import {
  MOVED_BRAIN_FILES, moveNote, print, readPayload, withoutRoute,
  type Applied, type BotMovePayload, type Missing, type MovedFact, type MovedRoutine, type MovedSettings, type MovedTree, type Receipt,
} from './move-payload.ts';
import { nextOccurrence } from './routines.ts';
import type { AgentStore } from './store.ts';
import { object, text } from './validation.ts';

/** Where the target stages the brains arriving, under its data folder. */
const MOVES_IN = 'agent-moves-in';
/** A moved brain being written beside its place: the temporary folder, removed at start when a stop left it. */
const PLACING = 'agents:move-placing:';
const MOVED_IN = 'agents:moved-in:';
const MOVED_IN_PARTS = 'agents:moved-in-parts:';

export class BotArrivals {
  readonly #core: Core;
  readonly #store: AgentStore;
  /** Makes the moved bot's thread: `AgentStore` keeps that its own. */
  readonly #createThread: (agent: AgentProfile, lost: AgentSession | null) => AgentSession;
  /** This machine's system, whose names and path lengths a brain arriving here must suit; a test sets another. */
  os: Os = hostOs();
  /** The brains arriving here, staged until their move writes them. */
  readonly #staging: BrainStaging;
  /** Reads an account's models when none is known here yet; wired by `modules.ts` through `BotMoves.useProbe`. */
  #probe: ProviderProbe | null = null;
  constructor(core: Core, store: AgentStore, createThread: (agent: AgentProfile, lost: AgentSession | null) => AgentSession) {
    this.#core = core;
    this.#store = store;
    this.#createThread = createThread;
    // Brains a stop left half arrived: their source sends what is missing again, and a half-written folder goes.
    this.#staging = new BrainStaging(join(core.dataDir, MOVES_IN));
    try { this.#staging.clear(); } catch (error) { core.log('warn', `agent moves arriving: ${messageOf(error)}`); }
    for (const row of core.journal.db.query(`SELECT key, value FROM settings WHERE key LIKE '${PLACING}%'`).all() as { key: string; value: string }[]) {
      try { rmSync(JSON.parse(row.value) as string, { recursive: true, force: true }); core.journal.deleteSetting(row.key); }
      catch (error) { core.log('warn', `agent move ${row.key} left unfinished: ${messageOf(error)}`); }
    }
  }

  useProbe(probe: ProviderProbe): void { this.#probe = probe; }

  /**
   * `bot.move` from a member: the bot is created here, or the answer it got
   * the first time for that request. Synchronous, so the same request reaching
   * several addresses at once is handled once. `missing`: blobs of the brain
   * it names that are not staged here yet; nothing was written.
   */
  receive(peer: CoordinationPeer, raw: unknown): Receipt | Missing {
    object(raw, 'bot.move');
    const requestId = text(raw.requestId, 'bot.move.requestId', 160);
    const key = `${MOVED_IN}${peer.coreId}:${requestId}`;
    const done = this.#core.journal.getSetting(key) as Receipt | undefined;
    const self = this.#core.group.selfId();
    const here = this.#core.group.view('owner')?.cores.find(entry => entry.coreId === self)?.name ?? self;
    if (done !== undefined) {
      if (this.#store.records.find('profile', done.agentId) === null) return { ...done, gone: true };
      // The same request again, while the bot is still here: what the source changed since it first asked joins it.
      // Never a refusal: the source would read that this machine holds no bot for the request.
      try {
        const payload = readPayload(raw);
        if (payload.from.coreId !== peer.coreId) throw refused('bot.move.from.coreId: a machine moves only its own mochis', { field: 'from.coreId', expected: peer.coreId });
        return this.#update(peer, payload, key, done, here);
      } catch (error) {
        const message = messageOf(error);
        this.#core.log('warn', `agent ${done.agentId}: what ${peer.name} changed since it moved here was not taken: ${message}`);
        return { ...done, refused: message };
      }
    }
    const payload = readPayload(raw);
    if (payload.from.coreId !== peer.coreId) throw refused('bot.move.from.coreId: a machine moves only its own mochis', { field: 'from.coreId', expected: peer.coreId });
    try { return this.#create(peer, payload, key, self, here); }
    catch (error) {
      // Refused: the source keeps the bot, and what it staged here goes.
      this.#staging.drop(peer.coreId, requestId);
      throw error;
    }
  }

  /**
   * `bot.move.files` from a member: which blobs of a moved brain this machine
   * still lacks (`ask`), or pieces of them, staged until its `bot.move`.
   * Synchronous, as `receive`. A blob the move wrote here already counts as
   * held: the source sends only what changed since.
   */
  receiveFiles(peer: CoordinationPeer, raw: unknown): { held: string[]; at: Record<string, number> } {
    const { requestId, ask, pieces } = readPieces(raw);
    if (ask === null) return this.#staging.put(peer.coreId, requestId, pieces);
    const applied = this.#core.journal.getSetting(`${MOVED_IN_PARTS}${peer.coreId}:${requestId}`) as Partial<Applied> | undefined;
    return this.#staging.ask(peer.coreId, requestId, ask, new Set(Object.values(applied?.files ?? {})));
  }

  /**
   * The manifest a request names, checked for this machine, or the blobs it
   * still lacks: the manifest first, then each file not `held` at that print
   * (path to print, as the request wrote them here). Each file is the size
   * the manifest lists, which the caps and counts read: measured once staged,
   * or as `sizes` (print to size) knows it once written.
   */
  #tree(peer: CoordinationPeer, requestId: string, tree: MovedTree, held: Readonly<Record<string, string>>, sizes: Readonly<Record<string, number>>): { manifest: BrainManifest } | Missing {
    const data = this.#staging.blob(peer.coreId, requestId, tree.manifest);
    if (data === null) return { missing: [tree.manifest] };
    const manifest = readManifest(data, this.os);
    if (manifest.files.length !== tree.files || manifest.files.reduce((sum, file) => sum + file.size, 0) !== tree.bytes) {
      throw refused('bot.move.brain: its manifest does not list the files the move counts; move the mochi again', { field: 'brain.manifest' });
    }
    const need = (file: BrainManifest['files'][number]) => held[file.path] !== file.sha;
    const missing = [...new Set(manifest.files.filter(need).map(file => file.sha))].filter(sha => !this.#staging.has(peer.coreId, requestId, sha));
    if (missing.length > 0) return { missing };
    for (const file of manifest.files) {
      const size = need(file) ? this.#staging.size(peer.coreId, requestId, file.sha) : sizes[file.sha];
      if (size !== null && size !== undefined && size !== file.size) throw wrongSize(file, size);
    }
    return { manifest };
  }

  /** A staged blob, checked again; refused when it changed since it was staged. */
  #blob(peer: CoordinationPeer, requestId: string, sha: string): Buffer {
    const data = this.#staging.blob(peer.coreId, requestId, sha);
    if (data === null) throw refused('bot.move.brain: a file of the brain changed while it waited here; move the mochi again with the same requestId', { field: 'brain', sha });
    return data;
  }

  /** Writes a moved brain at its place here, all of it or nothing (`placeBrain`), and answers that place. */
  #placeTree(peer: CoordinationPeer, requestId: string, moved: BotMovePayload['profile'], manifest: BrainManifest, here: string): string {
    const root = this.#store.resident.brainRoot().path;
    const path = this.#store.resident.reserveBrain(moved.id, moved.name);
    const temp = join(dirname(path), `.${basename(path)}.${randomBytes(4).toString('hex')}.tmp`);
    try {
      if (this.os === 'windows') {
        // An empty folder too, which no file's path names.
        const entries = [...manifest.files, ...manifest.folders.map(folder => ({ path: folder }))];
        const long = tooLong(temp, entries) ?? tooLong(path, entries);
        if (long !== null) {
          throw refused(`bot.move.brain: ${long.path} would be ${long.length} characters long under ${path} on ${here}, past the ${WINDOWS_FULL_PATH_MAX} Windows tools read; shorten its name on the machine it comes from, or choose a shorter folder for the brains here`, {
            field: 'brain', path: long.path, max: WINDOWS_FULL_PATH_MAX,
          });
        }
      }
      this.#core.journal.setSetting(`${PLACING}${moved.id}`, temp);
      try { placeBrain(root, path, temp, manifest, sha => this.#blob(peer, requestId, sha)); }
      finally { this.#core.journal.deleteSetting(`${PLACING}${moved.id}`); }
      return path;
    } catch (error) {
      this.#store.resident.releaseBrain(moved.id);
      throw error;
    }
  }

  /** The bot of a first request for it: created here with its thread, brain, routines, facts and move note. */
  #create(peer: CoordinationPeer, payload: BotMovePayload, key: string, self: string, here: string): Receipt | Missing {
    const moved = payload.profile;
    if (this.#store.records.find('profile', moved.id) !== null) {
      throw refused(`agents.move: ${here} already holds a mochi ${moved.id}; it came by another move or was never removed there`, { field: 'agentId' });
    }
    if (moved.builtin !== undefined && this.#store.builtins.live(moved.builtin) !== null) {
      throw refused(`agents.move: ${here} already has its own ${moved.builtin} mochi; reset or pause one of them, a machine runs one of each built-in mochi`, { field: 'agentId', builtin: moved.builtin });
    }
    const selection = this.#route(moved.selection, moved.name, here);
    let manifest: BrainManifest | null = null;
    if (payload.tree !== undefined) {
      const staged = this.#tree(peer, payload.requestId, payload.tree, {}, {});
      if ('missing' in staged) return staged;
      manifest = staged.manifest;
    }
    const brainPath = manifest === null ? null : this.#placeTree(peer, payload.requestId, moved, manifest, here);
    try {
      return this.#adopt(peer, payload, key, self, here, selection, manifest);
    } catch (error) {
      // Its brain goes with it when the bot was not written: the source keeps it whole.
      if (brainPath !== null && this.#store.records.find('profile', moved.id) === null) {
        rmSync(brainPath, { recursive: true, force: true });
        this.#store.resident.releaseBrain(moved.id);
      }
      throw error;
    }
  }

  #adopt(peer: CoordinationPeer, payload: BotMovePayload, key: string, self: string, here: string, selection: AgentSelection, manifest: BrainManifest | null): Receipt {
    const moved = payload.profile;
    const placed = this.#place(peer, moved);
    const profile = this.#store.records.adopt('profile', moved.id, { ...placed.value, selection });
    const applied: Applied = { profile: print(withoutRoute(moved)), route: print(moved.selection), settings: print(payload.settings), routines: print(payload.routines), brain: {}, facts: {} };
    // Carried facts wait for its next turn: filed before its settings, they wake nothing on arrival.
    this.#deliver(profile.id, payload.facts, applied);
    if (payload.settings !== null) this.#settings(profile.id, selection, payload.settings);
    const session = this.#createThread(profile, null);
    this.#brain(profile.id, payload.brain, applied);
    if (manifest !== null) {
      applied.files = Object.fromEntries(manifest.files.map(file => [file.path, file.sha]));
      applied.sizes = Object.fromEntries(manifest.files.map(file => [file.sha, file.size]));
      applied.manifest = payload.tree!.manifest;
    }
    const now = Date.now();
    this.#routines(profile.id, payload.routines, now);
    const thread = this.#seed(session.threadId, payload.history);
    const open = manifest?.files.find(file => file.path === AGENT_OPEN_FILE);
    const fromOs = this.#core.group.view('owner')?.cores.find(entry => entry.coreId === peer.coreId)?.os;
    const notice: MoveNotice = {
      from: { projectId: payload.from.coreId, name: peer.name, cwd: `${peer.name}:${thread.cwd}` },
      to: { projectId: self, name: here, cwd: thread.cwd },
      note: moveNote({
        from: peer.name, to: here, at: now, machine: machineArg(this.#core, peer), left: payload.left, os: { from: fromOs, to: this.os },
        brain: manifest === null ? null : brainCounts(manifest.files, open === undefined ? null : this.#blob(peer, payload.requestId, open.sha).toString('utf8')),
      }),
      at: now,
    };
    this.#core.journal.setSetting(`${MOVE_NOTE_PREFIX}${thread.id}`, notice);
    this.#store.group.profileChanged(null, profile);
    const receipt: Receipt = { agentId: profile.id, threadId: thread.id, projectIds: placed.projectIds, groupProjects: placed.groupProjects, ...(applied.manifest === undefined ? {} : { brain: applied.manifest }) };
    this.#core.journal.setSetting(`${MOVED_IN_PARTS}${peer.coreId}:${payload.requestId}`, applied);
    this.#core.journal.setSetting(key, receipt);
    this.#staging.drop(peer.coreId, payload.requestId);
    this.#store.changed();
    return receipt;
  }

  /**
   * The same request while the bot is here: each part whose print differs
   * from the one this machine applied for that request is applied again (the
   * source changed it after the first try), the others keep what this machine
   * holds. The conversation is not carried again. Blobs of the brain it lacks
   * are asked for first, before any part is applied.
   */
  #update(peer: CoordinationPeer, payload: BotMovePayload, key: string, done: Receipt, here: string): Receipt | Missing {
    const partsKey = `${MOVED_IN_PARTS}${peer.coreId}:${payload.requestId}`;
    const saved = this.#core.journal.getSetting(partsKey) as Partial<Applied> | undefined;
    const applied: Applied = { profile: '', route: '', settings: '', routines: '', brain: {}, facts: {}, ...saved };
    if (payload.tree !== undefined && applied.manifest !== payload.tree.manifest) {
      const tree = this.#tree(peer, payload.requestId, payload.tree, applied.files ?? {}, applied.sizes ?? {});
      if ('missing' in tree) return tree;
      try { this.#rewriteTree(peer, payload.requestId, done.agentId, tree.manifest, applied); }
      finally { this.#core.journal.setSetting(partsKey, applied); }
      applied.manifest = payload.tree.manifest;
      this.#staging.drop(peer.coreId, payload.requestId);
    }
    try { return { ...this.#updateParts(peer, payload, key, done, here, applied), ...(applied.manifest === undefined ? {} : { brain: applied.manifest }) }; }
    finally { this.#core.journal.setSetting(partsKey, applied); }
  }

  /**
   * The brain of the bot here brought to the source's newer manifest: a file
   * whose print is the one applied for the request keeps what this machine
   * wrote since; any other is written as the source holds it. A file the
   * source removed goes here too, unless this machine changed it since.
   * `applied.files` follows each write, so a failure part way resumes there.
   */
  #rewriteTree(peer: CoordinationPeer, requestId: string, agentId: string, manifest: BrainManifest, applied: Applied): void {
    const root = this.#store.resident.brainRoot().path;
    const brain = this.#store.resident.brain(agentId).path;
    const before = applied.files ?? {};
    const changed = manifest.files.filter(file => before[file.path] !== file.sha);
    if (this.os === 'windows') {
      const long = tooLong(brain, [...changed, ...manifest.folders.map(folder => ({ path: folder }))]);
      if (long !== null) throw refused(`bot.move.brain: ${long.path} would be ${long.length} characters long under ${brain}, past the ${WINDOWS_FULL_PATH_MAX} Windows tools read; shorten its name on the machine it comes from`, { field: 'brain', path: long.path, max: WINDOWS_FULL_PATH_MAX });
    }
    const files = { ...before };
    applied.files = files;
    applied.sizes = Object.fromEntries(manifest.files.map(file => [file.sha, file.size]));
    for (const folder of manifest.folders) makeBrainFolder(root, brain, folder);
    for (const file of changed) {
      const data = this.#blob(peer, requestId, file.sha);
      // A file a source older than the whole brain carried: unchanged there since, it keeps what this machine wrote.
      const legacy = before[file.path] === undefined ? applied.brain[file.path] : undefined;
      if (legacy === undefined || legacy !== print(data.toString('utf8'))) writeBrainEntry(root, brain, file.path, data);
      files[file.path] = file.sha;
    }
    const listed = new Set(manifest.files.map(file => file.path));
    for (const [path, sha] of Object.entries(before)) {
      if (listed.has(path)) continue;
      if (brainEntryPrint(root, brain, path) === sha) removeBrainEntry(root, brain, path);
      delete files[path];
    }
  }

  /** The parts of an update besides the brain folder: profile, route, settings, routines, the three files of a `v: 1` request, facts. */
  #updateParts(peer: CoordinationPeer, payload: BotMovePayload, key: string, done: Receipt, here: string, applied: Applied): Receipt {
    const before = this.#store.records.get('profile', done.agentId);
    let receipt = done;
    const profilePrint = print(withoutRoute(payload.profile)), routePrint = print(payload.profile.selection);
    if (applied.profile !== profilePrint || applied.route !== routePrint) {
      let selection = before.selection;
      if (applied.route !== routePrint) {
        // A route this machine cannot run keeps the one the bot has here.
        try { selection = this.#route(payload.profile.selection, payload.profile.name, here); }
        catch (error) { this.#core.log('warn', `agent ${before.id}: keeps its route here after a move update: ${error instanceof Error ? error.message : String(error)}`); }
      }
      const placed = applied.profile !== profilePrint ? this.#place(peer, payload.profile) : null;
      const { id: _id, revision: _revision, createdAt: _created, updatedAt: _updated, ...kept } = before;
      // The source's profile replaces the pin and when it writes with the rest: unpinned there while it moved, it is unpinned here.
      const { pinned: _pinned, notify: _notify, watchMinutes: _watch, rights: _rights, ...unpinned } = kept;
      const current = placed === null ? kept : unpinned;
      const after = this.#store.records.update('profile', before.id, before.revision, { ...current, ...placed?.value, selection });
      this.#store.group.profileChanged(before, after);
      if (placed !== null) {
        receipt = { ...done, projectIds: placed.projectIds, groupProjects: placed.groupProjects };
        this.#core.journal.setSetting(key, receipt);
      }
      applied.profile = profilePrint;
      applied.route = routePrint;
    }
    const agent = this.#store.records.get('profile', before.id);
    const rerouted = JSON.stringify(before.selection) !== JSON.stringify(agent.selection);
    const settingsPrint = print(payload.settings);
    if (applied.settings !== settingsPrint || rerouted) {
      // The runtime policy names the route: a new route rewrites it even when the other settings stayed.
      const current = this.#store.resident.config(agent.id);
      const settings = payload.settings ?? { autoMemory: current.autoMemory !== false, nightlyTidy: current.nightlyTidy !== false, eventWakes: current.eventWakes ?? false, addProjects: current.addProjects === true, dailyBudgetUsd: current.dailyBudgetUsd ?? null,
        subagents: { enabled: current.subagents.enabled, paused: current.subagents.paused, anyModel: current.subagents.anyModel !== false } };
      this.#settings(agent.id, agent.selection, settings);
      applied.settings = settingsPrint;
      this.#syncThread(agent, rerouted);
    }
    const routinesPrint = print(payload.routines);
    if (applied.routines !== routinesPrint) {
      this.#store.records.transaction(() => {
        for (const routine of this.#store.records.list('routine').filter(r => r.agentId === agent.id)) this.#store.records.remove('routine', routine.id);
        this.#routines(agent.id, payload.routines, Date.now());
      });
      applied.routines = routinesPrint;
    }
    this.#brain(agent.id, payload.brain, applied);
    this.#deliver(agent.id, payload.facts, applied);
    this.#store.changed();
    return receipt;
  }

  /** The moved profile as this machine holds it: its projects seen from here, a built-in's text as this version ships it. */
  #place(peer: CoordinationPeer, moved: BotMovePayload['profile']): { value: Omit<AgentProfile, 'id' | 'revision' | 'createdAt' | 'updatedAt' | 'selection'>; projectIds: string[]; groupProjects: string[] } {
    const self = this.#core.group.selfId();
    // A project of this machine is local again; one it does not have, or drafts, stays behind.
    const projectIds = moved.projectIds.flatMap(id => {
      const grant = remoteGrant(id);
      if (grant?.coreId === self) return [];
      if (grant !== null) return [id];
      const project = this.#core.projects.list().find(entry => entry.id === id);
      return project !== undefined && project.kind !== 'drafts' ? [id] : [];
    });
    const groupProjects = projectIds.filter(id => remoteGrant(id)?.coreId === peer.coreId);
    const shipped = moved.builtin === undefined ? undefined : BUILTIN_TEXT[moved.builtin];
    return {
      value: {
        name: moved.name, domain: shipped?.domain ?? moved.domain, instructions: shipped?.instructions ?? moved.instructions, avatar: this.#picture(moved),
        status: moved.status, projectIds, ...(moved.builtin === undefined ? {} : { builtin: moved.builtin }), ...(moved.pinned === true ? { pinned: true } : {}),
        ...(moved.notify === undefined ? {} : { notify: moved.notify }), ...(moved.watchMinutes === undefined ? {} : { watchMinutes: moved.watchMinutes }),
        ...(moved.rights === undefined ? {} : { rights: moved.rights }),
      },
      projectIds, groupProjects,
    };
  }

  /**
   * The avatar a moved bot wears here: its picture stored on this machine, or
   * the robot its id draws when the picture did not come or is refused.
   */
  #picture(moved: BotMovePayload['profile']): string {
    if (!isAgentPicture(moved.avatar)) return moved.avatar;
    if (moved.picture !== undefined) {
      try { return this.#store.pictures.put(moved.picture).avatar; }
      catch (error) { this.#core.log('warn', `agent ${moved.id}: its picture stays behind after a move: ${error instanceof Error ? error.message : String(error)}`); }
    }
    return this.#store.pictures.has(moved.avatar) ? moved.avatar : '';
  }

  /** The bot's live thread follows an update: its route when it changed, and its delegation from the runtime policy. */
  #syncThread(agent: AgentProfile, rerouted: boolean): void {
    const threadId = this.#store.sessionOf(agent.id)?.threadId;
    if (!threadId || this.#core.journal.getThread(threadId)?.archived !== false) return;
    const { accountId, model, effort, permissionMode } = agent.selection;
    try {
      if (rerouted) this.#core.threads.update({ threadId, accountId, model, effort, permissionMode });
      this.#core.delegation.configure(threadId, this.#store.resident.config(agent.id).subagents);
    } catch (error) { this.#core.log('warn', `agent ${agent.id}: its thread kept its route or delegation after a move update: ${error instanceof Error ? error.message : String(error)}`); }
  }

  #settings(agentId: string, selection: AgentSelection, settings: MovedSettings): void {
    const config: AgentRuntimeConfig = {
      defaultRoute: selection, allowedRoutes: [{ ...selection, model: selection.model!, id: 'default', name: 'Default' }],
      subagents: { ...settings.subagents, profiles: [] },
      autoMemory: settings.autoMemory, nightlyTidy: settings.nightlyTidy !== false, eventWakes: settings.eventWakes, addProjects: settings.addProjects, dailyBudgetUsd: settings.dailyBudgetUsd,
    };
    this.#core.journal.setSetting(`agents:runtime:${agentId}`, config);
  }

  /** Writes each carried brain file whose print differs from the one applied for the request. */
  #brain(agentId: string, files: BotMovePayload['brain'], applied: Applied): void {
    const brain = this.#store.resident.brain(agentId);
    const root = this.#store.resident.brainRoot().path;
    for (const file of MOVED_BRAIN_FILES) {
      const content = files[file];
      if (content === undefined || applied.brain[file] === print(content)) continue;
      rewriteBrainFile(root, join(brain.path, file), content);
      applied.brain[file] = print(content);
    }
  }

  #routines(agentId: string, routines: MovedRoutine[], now: number): void {
    for (const routine of routines) {
      const enabled = routine.enabled && !routine.spent;
      this.#store.records.create('routine', {
        agentId, name: routine.name, prompt: routine.prompt, schedule: routine.schedule, enabled,
        nextAt: !enabled ? null : routine.schedule.kind === 'once' ? routine.schedule.at : nextOccurrence(routine.schedule, now),
        lastTurnId: null, lastScheduledAt: routine.spent ? (routine.schedule as { at: number }).at : null, lastOutcome: null,
        // Its check comes along and starts from nothing seen: the same command may print something else on this machine.
        check: routine.check ?? null, checkSeen: null, ...(routine.builtin ? { builtin: routine.builtin } : {}),
      });
    }
  }

  /**
   * Files each carried fact newer than the version of its key this machine
   * filed for the request: a key set back to an earlier text is newer still,
   * and a version the bot already read here is not told twice.
   */
  #deliver(agentId: string, facts: MovedFact[], applied: Applied): void {
    for (const fact of facts) {
      if (fact.written <= (applied.facts[fact.key] ?? -1)) continue;
      this.#core.agentRuntime.fact(agentId, { key: fact.key, text: fact.text, urgent: false, replace: true, threadIds: [] });
      applied.facts[fact.key] = fact.written;
    }
  }

  /**
   * The same provider on this machine's signed-in account for it, with the
   * model and level it ran when this machine lists them; else this machine's
   * default route. Refused before anything is written when nothing can run it.
   * After a restart an agent that lists its own models has none in memory: the
   * list its last read saved stands for it (`knownModels`). With none saved
   * either, the list is read now and the move is refused until it is there.
   */
  #route(wanted: BotMovePayload['profile']['selection'], name: string, here: string): AgentSelection {
    const same = defaultAccount(this.#core, wanted.providerId);
    const account = same ?? defaultAccount(this.#core);
    if (account === undefined) throw refused(`agents.move: ${here} has no signed-in account to run ${name}; sign in there first`, { field: 'machine', expected: 'a signed-in account' });
    const descriptor = this.#core.providers.require(account.providerId);
    const known = knownModels(this.#core, descriptor, account.id);
    const listed = known ?? descriptor.models;
    let model = defaultModel(descriptor) ?? listed.find(entry => entry.default === true)?.id ?? listed[0]?.id ?? null;
    let effort: string | null = null;
    const selected = same === undefined ? undefined : resolveModelSelection(listed, wanted.model, wanted.effort);
    if (selected) {
      model = selected.model.id;
      effort = selected.model.effort?.levels.some(level => level.id === selected.effort) === true ? selected.effort : null;
    }
    if (model !== null) return { providerId: account.providerId, accountId: account.id, model, effort, permissionMode: wanted.permissionMode };
    if (known === null) {
      const probe = this.#probe;
      if (probe !== null) {
        probe({ providerId: descriptor.id, accountId: account.id })
          .catch(error => this.#core.log('warn', `agents.move: reading the models of ${descriptor.name} for ${name}: ${messageOf(error)}`));
      }
      const next = probe === null ? `open the model picker there so it reads them, then move ${name} again` : `it is reading them now, so move ${name} again in a moment`;
      throw refused(`agents.move: ${here} has not read the models ${descriptor.name} offers there since it started; ${next}`, { field: 'machine', providerId: descriptor.id, reason: 'models-unread' });
    }
    throw refused(`agents.move: ${here} lists no model of ${descriptor.name} to run ${name}; check ${descriptor.name} in Settings > Providers there`, { field: 'machine', providerId: descriptor.id });
  }

  /** The carried excerpts as finished turns of the new thread, which its first turn sends to a fresh session (`continuationInput`). */
  #seed(threadId: string, history: BotMovePayload['history']): ThreadSummary {
    const thread = this.#core.threads.require(threadId);
    const { turns, messages } = movedHistoryRows(threadId, history, 'mochi');
    // Generation 1 with no session: the first turn carries this history to a fresh session, as a fork does.
    const next: ThreadSummary = { ...thread, sessionId: null, sessionGeneration: 1, updatedAt: Date.now() };
    this.#core.journal.append({ type: 'thread.moved.in', threadId, version: 1, payload: { turns: turns.length, messages: messages.length } }, () => {
      for (const turn of turns) this.#core.journal.putTurn(turn);
      for (const message of messages) this.#core.journal.putMessage(message);
      this.#core.journal.putThread(next);
    });
    const summary = withLoad(this.#core, this.#core.threads.require(threadId));
    this.#core.bus.emit('thread.updated', summary);
    return summary;
  }
}
