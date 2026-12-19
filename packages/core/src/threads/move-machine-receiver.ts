import { lstatSync, realpathSync, statSync } from 'node:fs';
import type { BigIntStats } from 'node:fs';
import type { CoordinationPeer, MoveNotice, Project, ThreadLink, ThreadSummary } from '@boite/contracts';
import { integer, object, oneOf, text } from '../agents/validation.ts';
import { gitRemoteOf } from '../contacts/git-remote.ts';
import type { Core } from '../core.ts';
import { worktreeStart } from '../worktree.ts';
import { messageOf, refused } from '../errors.ts';
import { newId } from '../ids.ts';
import { loggedInAccount } from '../delegation/routes.ts';
import { DraftReservationLedger, type DraftOwnership } from './draft-reservation-ledger.ts';
import { agentHere, GROUP_THREADS_OFF, type GroupStart } from './group-spawn.ts';
import { checkMoveHistory, movedHistoryRows, type MoveHistory } from './move-history.ts';
import {
  checkMoveCandidates, checkMoveGit, checkMoveIdentity, inspectMoveProject, knownMoveCommit, matchesMoveProject, MAX_WORKSPACE_BYTES,
  MOVE_CHUNK_BYTES, placeMoveWorkspace, type MoveGit, type MoveProjectIdentity,
} from './move-workspace.ts';
import { readPatchState, stillAt, type MoveFileState } from './move-workspace-state.ts';
import { MOVE_NOTE_PREFIX } from './records.ts';
import { checkStoredSpeed } from './selection.ts';

const LEASE_MS = 120_000;
const MAX_PENDING = 8;
const CHECKOUT_TIMEOUT_MS = 4_000;
const RECEIPT = 'thread-machine-receipt:';
const TARGET_SEARCH = 'thread-machine-move';

/** `base`: the newest of the source's candidate commits this checkout's repository holds. */
export interface MoveMatch { projectId: string; project: string; head: string | null; base: string | null }
export interface MoveOffer {
  id: string;
  projectId: string;
  identity: MoveProjectIdentity;
  from: ThreadLink;
  agent: GroupStart['agent'];
  workspace: MoveGit | null;
  history: MoveHistory;
}

interface Receipt { thread: ThreadLink }
export type MoveActivation = Receipt | { refused: string };

interface Prepared {
  ownership?: DraftOwnership;
  project: Project;
  thread: ThreadSummary;
  directory: BigIntStats;
  files?: ReadonlyMap<string, MoveFileState>;
  offer: MoveOffer;
  machine: string;
}
interface Incoming {
  parts: Buffer[];
  bytes: number;
  changedAt: number;
  preparation?: Promise<Receipt>;
  prepared?: Prepared;
}

function offerOf(raw: Record<string, unknown>, id: string): MoveOffer {
  const from = raw.from;
  const agent = raw.agent;
  object(from, 'from');
  object(agent, 'agent');
  const nullable = (value: unknown, key: string, max: number) => value === null ? null : text(value, key, max);
  return {
    id, projectId: text(raw.projectId, 'projectId', 160), identity: checkMoveIdentity(raw.identity),
    from: {
      threadId: text(from.threadId, 'from.threadId', 160), projectId: text(from.projectId, 'from.projectId', 160),
      project: text(from.project, 'from.project', 512), title: text(from.title, 'from.title', 512),
    },
    agent: {
      providerId: text(agent.providerId, 'agent.providerId', 128), model: nullable(agent.model, 'agent.model', 200),
      effort: nullable(agent.effort, 'agent.effort', 64), speed: nullable(agent.speed, 'agent.speed', 64),
      // The new agent uses this machine's normal permissions.
      permissionMode: 'default',
    },
    workspace: checkMoveGit(raw.workspace), history: checkMoveHistory(raw.history, 'history'),
  };
}

export class ThreadMoveReceiver {
  readonly #uploads = new Map<string, Incoming>();
  readonly #ledger: DraftReservationLedger;

  constructor(private readonly core: Core, private readonly onPending?: () => void) { this.#ledger = new DraftReservationLedger(core); }

  hasPending(): boolean { return this.#uploads.size > 0; }

  async receive(peer: CoordinationPeer, raw: unknown): Promise<unknown> {
    object(raw, 'thread.move');
    const phase = oneOf(raw.phase, 'phase', ['find', 'chunk', 'prepare', 'activate', 'discard']);
    if (phase === 'find') {
      this.#authorized(peer);
      return this.#find(peer, checkMoveIdentity(raw.identity), checkMoveCandidates(raw.candidates));
    }
    const id = text(raw.id, 'id', 128);
    if (!/^tm_[a-z0-9]+$/.test(id)) throw refused('id: expected a thread move ID');
    const key = `${RECEIPT}${peer.coreId}:${id}`;
    const receipt = this.core.journal.getSetting(key) as MoveActivation | undefined;
    if (receipt) return phase === 'chunk' || phase === 'discard' ? { ok: true } : receipt;
    if (phase === 'activate') return this.#activate(peer, key);
    if (phase === 'discard') {
      this.core.journal.setSetting(key, { refused: 'The source discarded this move' });
      await this.#discard(key);
      return { ok: true };
    }
    this.#authorized(peer);
    const incoming = this.#incoming(key);
    if (phase === 'chunk') return this.#chunk(incoming, raw);
    const offer = offerOf(raw, id);
    if (!incoming.preparation) {
      incoming.preparation = this.#prepare(peer, incoming, offer).catch(error => {
        this.#uploads.delete(key);
        throw error;
      });
    }
    return incoming.preparation;
  }

  #authorized(peer: CoordinationPeer): void {
    if (!this.core.group.peers().some(entry => entry.coreId === peer.coreId)) throw refused('The source machine left the group');
    if (this.core.settings.get().groupThreads !== true) throw refused(GROUP_THREADS_OFF);
  }

  async #find(peer: CoordinationPeer, identity: MoveProjectIdentity, candidates: string[]): Promise<MoveMatch[]> {
    const matches: MoveMatch[] = [];
    for (const project of this.core.journal.listProjects()) {
      if (project.kind === 'drafts' || this.core.projects.isRemoving(project.id)) continue;
      const remote = identity.kind === 'git' && identity.remote ? gitRemoteOf(project.path) : null;
      if (identity.kind === 'git' && identity.remote && remote && identity.remote !== remote) continue;
      try {
        const found = await inspectMoveProject(this.core, project, TARGET_SEARCH);
        if (!matchesMoveProject(identity, found.identity)) continue;
        const base = found.head === null ? null : await knownMoveCommit(this.core, TARGET_SEARCH, project.path, candidates);
        matches.push({ projectId: project.id, project: project.name, head: found.head, base });
      } catch { /* A missing or unreadable checkout cannot take a thread. */ }
    }
    this.#authorized(peer);
    return matches;
  }

  #incoming(key: string): Incoming {
    const existing = this.#uploads.get(key);
    if (existing) { existing.changedAt = Date.now(); return existing; }
    if (this.#uploads.size >= MAX_PENDING) throw refused('This machine is receiving too many thread moves. Try again shortly.');
    const next = { parts: [], bytes: 0, changedAt: Date.now() };
    this.#uploads.set(key, next);
    this.onPending?.();
    return next;
  }

  #chunk(incoming: Incoming, raw: Record<string, unknown>): { ok: true } {
    const index = integer(raw.index, 'index', 0, Math.ceil(MAX_WORKSPACE_BYTES / MOVE_CHUNK_BYTES) - 1);
    const value = text(raw.data, 'data', Math.ceil(MOVE_CHUNK_BYTES / 3) * 4);
    const part = Buffer.from(value, 'base64');
    if (part.length === 0 || part.length > MOVE_CHUNK_BYTES || part.toString('base64') !== value) throw refused('data: expected one Git chunk encoded as base64');
    if (incoming.preparation) return { ok: true };
    if (index < incoming.parts.length && incoming.parts[index]!.equals(part)) return { ok: true };
    if (index !== incoming.parts.length || incoming.bytes + part.length > MAX_WORKSPACE_BYTES) throw refused('Git chunk arrived out of order or exceeds the move size');
    incoming.parts.push(part);
    incoming.bytes += part.length;
    return { ok: true };
  }

  async #prepare(peer: CoordinationPeer, incoming: Incoming, offer: MoveOffer): Promise<Receipt> {
    const project = this.core.projects.require(offer.projectId);
    const id = newId('thr_');
    let ownership: DraftOwnership | undefined;
    try {
      const found = await inspectMoveProject(this.core, project, id);
      if (!matchesMoveProject(offer.identity, found.identity) || (offer.workspace === null) !== (found.head === null)) {
        throw refused('The destination folder no longer matches the source project');
      }
      const route = this.#route(offer.agent);
      const active = () => this.#checkProject(peer, project);
      active();
      const data = Buffer.concat(incoming.parts, incoming.bytes);
      incoming.parts = [];
      incoming.bytes = 0;
      const moved = offer.workspace && await placeMoveWorkspace(this.core, id, project, offer.workspace, data, {
        reserve: (placed, directory) => {
          ownership = {
            threadId: id, project, path: placed.path, branch: placed.branch, base: placed.base, kind: 'worktree',
            imported: { directory, patches: [] },
          };
          return this.#ledger.record(ownership);
        },
        recordPatch: patch => {
          const patches = ownership!.imported!.patches;
          if (patch.after === undefined) patches.push(patch);
          else patches[patches.length - 1] = patch;
          this.#ledger.record(ownership!);
        },
        assertActive: active,
      });
      active();
      const thread = this.core.threads.creation.create(
        { projectId: project.id, title: offer.from.title, ...route, cwd: moved?.cwd ?? project.path },
        { id, branch: moved?.placed.branch ?? null, worktreeStart: worktreeStart(moved?.placed) }, false,
      );
      const directory = statSync(thread.cwd, { bigint: true });
      incoming.prepared = { project, ownership, thread: { ...thread, titleSource: 'user', sessionGeneration: 1 }, directory, files: moved?.files, offer, machine: peer.name };
      incoming.changedAt = Date.now();
      return { thread: this.#link(incoming.prepared) };
    } catch (error) {
      if (ownership) await this.#ledger.cleanup(ownership);
      throw refused(messageOf(error));
    }
  }

  #route(agent: MoveOffer['agent']) {
    const name = this.core.coordination.identity().name;
    const accounts = this.core.accounts.list();
    const available = this.core.providers.available().map(provider => provider.id);
    const providerId = available.includes(agent.providerId) && loggedInAccount(accounts.filter(account => account.providerId === agent.providerId))
      ? agent.providerId : loggedInAccount(accounts.filter(account => available.includes(account.providerId)))?.providerId;
    if (!providerId) throw refused(`No agent is signed in on ${name}`);
    const same = providerId === agent.providerId;
    const route = agentHere(this.core, { agent: same ? agent : { ...agent, providerId, model: null, effort: null, speed: null } }, name);
    try { checkStoredSpeed(this.core.providers.require(providerId), route.accountId, route.model ?? null, route.speed); }
    catch { route.speed = null; }
    return route;
  }

  #checkProject(peer: CoordinationPeer, project: Project): void {
    this.#authorized(peer);
    if (this.core.projects.isRemoving(project.id) || this.core.journal.getProject(project.id)?.path !== project.path || !statSync(project.path, { throwIfNoEntry: false })?.isDirectory()) {
      throw refused('The destination project changed during the move');
    }
  }

  #link(prepared: Prepared): ThreadLink {
    return { threadId: prepared.thread.id, title: prepared.thread.title, projectId: prepared.project.id, project: prepared.project.name };
  }

  #checkoutGit(threadId: string, cwd: string) {
    return (args: string[]) => this.core.worktrees.git(threadId, cwd, args, CHECKOUT_TIMEOUT_MS);
  }

  async #checkoutCheck({ thread, ownership, files, offer }: Prepared): Promise<(() => boolean) | undefined> {
    if (!ownership || !offer.workspace) return () => true;
    const git = this.#checkoutGit(thread.id, thread.cwd);
    const rootGit = this.#checkoutGit(thread.id, ownership.path);
    const index = await rootGit(['rev-parse', '--path-format=absolute', '--git-path', 'index']);
    if (index.code !== 0) return;
    const indexPath = index.stdout.trimEnd();
    const indexStamp = lstatSync(indexPath, { bigint: true });
    if (!indexStamp.isFile()) return;
    const [branch, checkout, state] = await Promise.all([
      git(['symbolic-ref', '-q', 'HEAD']),
      git(['rev-parse', '--show-toplevel', 'HEAD^{commit}']),
      files?.size ? readPatchState(ownership.path, [...files.keys()], rootGit) : undefined,
    ]);
    const output = checkout.stdout.trimEnd().replace(/\r\n/g, '\n');
    const end = output.lastIndexOf('\n');
    const matches = branch.code === 0 && checkout.code === 0
      && branch.stdout.trim() === `refs/heads/${thread.branch}`
      && output.slice(end + 1) === offer.workspace.head
      && (!state || [...state.files].every(([name, entry]) => JSON.stringify(entry) === JSON.stringify(files?.get(name))))
      && realpathSync(output.slice(0, end)) === realpathSync(ownership.path);
    // Git replaces its index on write. Check its generation alongside the file reads
    // immediately before publication, without leaving an index.lock after a process exit.
    if (matches) return () => (state?.stillCurrent() ?? true) && stillAt(indexPath, indexStamp);
  }

  async #activate(peer: CoordinationPeer, key: string): Promise<MoveActivation> {
    const prepared = this.#uploads.get(key)?.prepared;
    if (!prepared) return this.#reject(key, 'The prepared move expired or the destination restarted. Try moving the thread again.');
    const { thread, project, offer, directory } = prepared;
    try { this.#checkProject(peer, project); }
    catch (error) { return this.#reject(key, messageOf(error)); }
    const checkoutCheck = await this.#checkoutCheck(prepared).catch(() => undefined);
    // A concurrent activation or discard may have decided while Git was running.
    const decided = this.core.journal.getSetting(key) as MoveActivation | undefined;
    if (decided) return decided;
    if (this.#uploads.get(key)?.prepared !== prepared) return this.#reject(key, 'The prepared move expired. Try moving the thread again.');
    try {
      this.#checkProject(peer, project);
      const current = statSync(thread.cwd, { bigint: true, throwIfNoEntry: false });
      if (!checkoutCheck || !current?.isDirectory() || (directory.ino !== 0n && (current.ino !== directory.ino || current.dev !== directory.dev))) {
        return this.#reject(key, 'The destination checkout changed during the move');
      }
    } catch (error) { return this.#reject(key, messageOf(error)); }
    const receipt = { thread: this.#link(prepared) };
    const notice: MoveNotice = {
      from: { projectId: offer.from.projectId, name: offer.from.project, cwd: '' },
      to: { projectId: project.id, name: project.name, cwd: thread.cwd }, at: Date.now(),
      note: `This conversation moved from ${JSON.stringify(prepared.machine)}. The working directory is now ${JSON.stringify(thread.cwd)}. The recent messages below came from the other machine. Recheck machine-specific paths and tool results here before using them.\n\n`,
    };
    const published = this.core.bus.afterCommit(() => this.core.journal.db.transaction(() => {
      if (!checkoutCheck()) return false;
      this.core.threads.creation.publish(thread);
      const { turns, messages } = movedHistoryRows(thread.id, offer.history, 'thread');
      for (const turn of turns) this.core.journal.putTurn(turn);
      for (const message of messages) this.core.journal.putMessage(message);
      this.core.journal.setSetting(`${MOVE_NOTE_PREFIX}${thread.id}`, notice);
      this.core.journal.setSetting(key, receipt);
      if (prepared.ownership) this.#ledger.forget(thread.id);
      return true;
    })());
    if (!published) return this.#reject(key, 'The destination checkout changed during the move');
    this.#uploads.delete(key);
    return receipt;
  }

  #reject(key: string, reason: string): MoveActivation {
    // Every later copy of this request must give the same answer, including
    // a delayed delivery through a second group address.
    const receipt = { refused: reason };
    this.core.journal.setSetting(key, receipt);
    void this.#discard(key);
    return receipt;
  }

  async #discard(key: string): Promise<void> {
    const upload = this.#uploads.get(key);
    if (!upload) return;
    try { await upload.preparation; } catch { /* A failed prepare rolls itself back. */ }
    if (this.#uploads.get(key) !== upload) return;
    this.#uploads.delete(key);
    if (upload.prepared?.ownership) await this.#ledger.cleanup(upload.prepared.ownership);
  }

  async sweep(now = Date.now()): Promise<void> {
    for (const [key, incoming] of this.#uploads) {
      if (incoming.changedAt + LEASE_MS < now && (!incoming.preparation || incoming.prepared)) await this.#discard(key);
    }
  }
}
