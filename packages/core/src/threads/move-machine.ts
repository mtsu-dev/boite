import type { CoordinationPeer, RpcParams, ThreadMachineMove, ThreadMoveMachine, ThreadSummary } from '@boite/contracts';
import { text } from '../agents/validation.ts';
import type { Core } from '../core.ts';
import { setTimeout as delay } from 'node:timers/promises';
import { PeerBusy, THREAD_MOVE_WORK_MS } from '../coordination-wire.ts';
import { messageOf, refused, RpcFailure } from '../errors.ts';
import { newId } from '../ids.ts';
import type { ThreadStore } from '../threads.ts';
import { requireAgent } from './agentless.ts';
import { memberNamed, peerRefusal } from './group-spawn.ts';
import { moveHistory } from './move-history.ts';
import { ThreadMoveReceiver, type MoveActivation, type MoveMatch, type MoveOffer } from './move-machine-receiver.ts';
import { checkMoveCommit, inspectMoveProject, MOVE_CHUNK_BYTES, moveCandidates, packMoveWorkspace, type MoveProjectIdentity } from './move-workspace.ts';
import { withLoad } from './records.ts';

const OUT = 'thread-machine-out:';
const RETRY_MS = 15_000;

interface Outgoing { id: string; view: ThreadMachineMove }

/**
 * The destination prepares a checkout and conversation without publishing
 * either thread or receipt. The source then journals its own read-only state
 * before asking the destination to publish. A lost activation reply can
 * only retry that activation; a signed rejection fences any late delivery.
 */
export class ThreadMachineMoves {
  readonly receiver: ThreadMoveReceiver;
  readonly #working = new Set<string>();
  readonly #folderRecoveries = new Map<string, number>();
  #timer: ReturnType<typeof setInterval> | null = null;
  #ticking = false;
  /** Aborted when the core drains or closes: a move waiting out a quota stops there and resumes after the restart. */
  readonly #closing = new AbortController();
  /** How a move waits out the destination's quota; a test moves its clock instead. */
  wait = (ms: number, signal: AbortSignal): Promise<void> => delay(ms, undefined, { signal });
  /**
   * How long `threads.moveToMachine` waits for the transfer before answering
   * with the state journaled so far: under the 120 s a client gives an RPC
   * (`client.ts`, the UI's `ws-client.ts`), while a large move can spend 50 s
   * searching, 50 s preparing and a quota minute between. The transfer goes
   * on and `thread.updated` carries its end; a test shortens it.
   */
  replyMs = 90_000;

  constructor(private readonly core: Core, private readonly threads: ThreadStore) {
    this.receiver = new ThreadMoveReceiver(core, () => this.#arm());
  }

  start(): void {
    if (this.#hasPending()) this.#arm();
  }

  #hasPending(): boolean {
    if (this.receiver.hasPending()) return true;
    if (this.core.journal.isClosed()) return false;
    const rows = this.core.journal.db
      .query("SELECT key, value FROM settings WHERE key >= 'thread-machine-out:' AND key < 'thread-machine-out;'")
      .all() as { key: string; value: string }[];
    for (const row of rows) {
      try {
        const status = (JSON.parse(row.value) as Outgoing | undefined)?.view?.status;
        if (status === 'waiting' || status === 'moving' || status === 'confirming') return true;
      } catch { /* ignore malformed entry */ }
    }
    return false;
  }

  #arm(): void {
    if (this.#timer !== null || this.#closing.signal.aborted) return;
    this.#timer = setInterval(() => {
      void this.recover().catch(error => this.core.log('warn', `Thread move recovery: ${messageOf(error)}`));
    }, RETRY_MS);
    this.#timer.unref();
  }

  #disarm(): void {
    if (this.#timer !== null) clearInterval(this.#timer);
    this.#timer = null;
  }

  close(): void {
    this.#disarm();
    this.#closing.abort();
  }

  async recover(): Promise<void> {
    if (this.#ticking || this.core.stopping) return;
    this.#ticking = true;
    try {
      await this.#tick();
      if (!this.#hasPending()) this.#disarm();
    } finally { this.#ticking = false; }
  }

  #record(threadId: string): Outgoing | undefined {
    return this.core.journal.getSetting(`${OUT}${threadId}`) as Outgoing | undefined;
  }

  state(threadId: string): ThreadMachineMove | null { return this.#record(threadId)?.view ?? null; }

  blocked(threadId: string): string | null {
    const state = this.state(threadId);
    if (state?.status === 'moved') return `This thread moved to ${state.target.machine} and is read-only here`;
    if (state?.status === 'moving' || state?.status === 'confirming') return `This thread is moving to ${state.target.machine}`;
    return null;
  }

  assertWritable(threadId: string): void {
    const reason = this.blocked(threadId);
    if (reason) throw refused(reason, { threadId });
  }

  /** Folder recovery can await Git before it updates the thread that a move would capture. */
  async duringFolderRecovery<T>(threadId: string, recover: () => Promise<T>): Promise<T> {
    this.#folderRecoveries.set(threadId, (this.#folderRecoveries.get(threadId) ?? 0) + 1);
    try { return await recover(); }
    finally {
      const active = this.#folderRecoveries.get(threadId)!;
      if (active === 1) this.#folderRecoveries.delete(threadId);
      else this.#folderRecoveries.set(threadId, active - 1);
    }
  }

  /**
   * Archive, pin and delete stay fenced only while the transfer runs or awaits
   * its confirmation: the destination may already be live. Once moved, the
   * read-only source is managed like any thread and keeps its link, so a
   * restored copy still refuses turns.
   */
  assertManageable(threadId: string): void {
    const state = this.state(threadId);
    if (state?.status === 'moving' || state?.status === 'confirming') throw refused(`This thread is moving to ${state.target.machine}`, { threadId });
  }

  /** A queued message would otherwise wait, paused, on a source that can no longer send it. */
  #assertNoQueue(threadId: string): void {
    if (this.core.composer.hasQueuedInput(threadId)) throw refused('Send or clear the queued messages before moving this thread', { threadId });
  }

  #announce(threadId: string): ThreadSummary {
    const thread = withLoad(this.core, this.threads.require(threadId));
    this.core.bus.emit('thread.updated', thread);
    return thread;
  }

  #save(threadId: string, id: string, view: ThreadMachineMove): ThreadSummary {
    this.core.journal.setSetting(`${OUT}${threadId}`, { id, view } satisfies Outgoing);
    if (view.status === 'waiting' || view.status === 'moving' || view.status === 'confirming') this.#arm();
    if (view.status === 'failed') { this.core.wakes.resumeDue(threadId); this.core.jobWakes.resume(threadId); }
    return this.#announce(threadId);
  }

  #clear(threadId: string): ThreadSummary {
    this.core.journal.deleteSetting(`${OUT}${threadId}`);
    if (!this.#hasPending()) this.#disarm();
    return this.#announce(threadId);
  }

  cancelForInput(threadId: string): void {
    if (this.state(threadId)?.status === 'waiting') this.#clear(threadId);
  }

  forgetOnArchive(threadId: string): void {
    const status = this.state(threadId)?.status;
    if (status === 'waiting' || status === 'proposed' || status === 'failed') {
      this.core.journal.deleteSetting(`${OUT}${threadId}`);
    }
  }

  cancel(threadId: string): ThreadSummary {
    this.threads.require(threadId);
    this.assertWritable(threadId);
    return this.#clear(threadId);
  }

  propose(threadId: string, reason: unknown): { ok: true } {
    this.#source(threadId);
    if (this.state(threadId)?.status === 'waiting') throw refused('The owner already chose a destination');
    this.#save(threadId, newId('tm_'), { status: 'proposed', reason: text(reason, 'reason', 500) });
    return { ok: true };
  }

  async machines(threadId: string): Promise<ThreadMoveMachine[]> {
    const { project } = this.#source(threadId);
    const peers = this.core.group.peers();
    if (!peers.length) return [];
    const { identity } = await inspectMoveProject(this.core, project, threadId);
    const found = await Promise.all(peers.map(async peer => {
      try {
        return (await this.#matches(peer, identity)).map(match => ({
          coreId: peer.coreId, machine: peer.name, projectId: match.projectId, project: match.project,
        }));
      } catch { return []; }
    }));
    return found.flat();
  }

  async move({ threadId, coreId, projectId }: RpcParams<'threads.moveToMachine'>): Promise<ThreadSummary> {
    const peer = memberNamed(this.core, text(coreId, 'coreId', 200), 'threads.moveToMachine');
    if (peer.coreId !== coreId) throw refused('coreId: pick a machine of this group');
    const requestedProject = text(projectId, 'projectId', 160);
    const current = this.#record(threadId);
    if (current?.view.status === 'confirming' && current.view.target.coreId === coreId && current.view.target.projectId === requestedProject) {
      return this.#reply(threadId, this.#run(threadId, current));
    }
    this.#source(threadId);
    if (this.#folderRecoveries.has(threadId)) throw refused('Wait for folder recovery to finish before moving this thread', { threadId });
    this.#assertNoQueue(threadId);
    const id = newId('tm_');
    const target = { coreId, machine: peer.name, projectId: requestedProject, project: '' };
    if (this.threads.isBusy(threadId)) return this.#save(threadId, id, { status: 'waiting', target });
    this.#save(threadId, id, { status: 'moving', target });
    return this.#reply(threadId, this.#run(threadId, { id, view: { status: 'moving', target } }));
  }

  /** The thread once the transfer ends, or as journaled when it outlasts `replyMs`; a late failure is logged, the journal already holds it. */
  async #reply(threadId: string, running: Promise<void>): Promise<ThreadSummary> {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<'late'>(resolve => { timer = setTimeout(() => resolve('late'), this.replyMs); });
    try {
      if (await Promise.race([running, late]) === 'late') running.catch(error => this.core.log('warn', `Thread move: ${messageOf(error)}`));
    } finally { clearTimeout(timer); }
    return this.#announce(threadId);
  }

  /** After the turn has settled, before any wake or queued input can open another. */
  async applyWaiting(threadId: string): Promise<void> {
    const record = this.#record(threadId);
    if (record?.view.status !== 'waiting' || this.threads.isBusy(threadId)) return;
    await this.#run(threadId, record);
  }

  async #tick(): Promise<void> {
    await this.receiver.sweep();
    const records = this.core.journal.db.query("SELECT key, value FROM settings WHERE key >= 'thread-machine-out:' AND key < 'thread-machine-out;' AND json_extract(value, '$.view.status') IN ('waiting', 'moving', 'confirming')").all() as { key: string }[];
    for (const { key } of records) {
      if (this.core.stopping) return;
      const threadId = key.slice(OUT.length);
      if (!this.core.journal.getThread(threadId)) continue;
      const record = this.#record(threadId);
      if (record?.view.status === 'waiting') await this.applyWaiting(threadId);
      else if (record?.view.status === 'confirming') await this.#run(threadId, record);
      else if (record?.view.status === 'moving' && !this.#working.has(threadId)) {
        // A restart before handover may have left a prepared copy with different files.
        // Only a confirming record may reuse the old destination receipt.
        const { target } = record.view;
        const peer = this.core.group.peers().find(entry => entry.coreId === target.coreId);
        if (peer) await this.core.coordination.request(peer, 'thread.move', { phase: 'discard', id: record.id }, { signal: this.#closing.signal }).catch(() => undefined);
        await this.#run(threadId, { ...record, id: newId('tm_') });
      }
    }
  }

  #source(threadId: string, transferring = false) {
    const thread = requireAgent(this.threads, threadId);
    if (!transferring) this.assertWritable(threadId);
    if (!thread.projectId || thread.archived || thread.incognito || thread.agentSessionId || thread.parentThreadId || thread.councilId || this.threads.isRemoving(threadId) || this.core.delegation.remote.parentOf(threadId)) {
      throw refused('Only an active project conversation can move between machines', { threadId });
    }
    const project = this.core.projects.require(thread.projectId);
    if (project.kind === 'drafts' || this.core.projects.isRemoving(project.id)) throw refused('This conversation has no available project to move');
    this.core.sharedAccess.assertTurn(threadId);
    this.core.sharedCompute.assertTurn(threadId);
    return { thread, project };
  }

  #settled(thread: ThreadSummary): void {
    const id = thread.id;
    const children = this.core.journal.listChildren(id, thread.projectId);
    const work = [thread, ...children].some(child => this.threads.isBusy(child.id) || this.threads.agentState.background.get(child.id)?.length || this.threads.sideQuestions.answering(child.id));
    const remoteWork = this.core.delegation.remote.members(id).some(child => ['queued', 'running', 'waiting'].includes(child.thread.status));
    if ([thread, ...children].some(child => this.core.terminals.hasThreadShell(child.id))) throw refused('Close the open terminals before moving this thread');
    if (this.threads.isRewinding(id)) throw refused('Wait for the message edit to finish before moving this thread');
    this.#assertNoQueue(id);
    if (work || remoteWork || this.core.workflows.active(id) || this.threads.moves.pendingOf(id)) throw refused('Stop the background work, subagents or other move before moving this thread');
  }

  /** `ms`: the picker keeps the ordinary deadline; the move's own search, Git or not, gets `THREAD_MOVE_WORK_MS`. */
  async #matches(peer: CoordinationPeer, identity: MoveProjectIdentity, candidates: string[] = [], ms?: number): Promise<MoveMatch[]> {
    const result = await this.core.coordination.request(peer, 'thread.move', { phase: 'find', identity, candidates }, { ms, signal: this.#closing.signal });
    if (!Array.isArray(result) || !result.every(match => typeof match?.projectId === 'string' && typeof match?.project === 'string')) {
      throw refused('The destination returned an unreadable project list');
    }
    return result.map(match => {
      const base = match.base == null ? null : checkMoveCommit(match.base, 'project.base');
      // Only a commit this source named can be the base its bundle leaves out.
      return { ...match, head: match.head === null ? null : checkMoveCommit(match.head, 'project.head'), base: base && candidates.includes(base) ? base : null };
    });
  }

  async #run(threadId: string, record: Outgoing): Promise<void> {
    if (this.#working.has(threadId) || !('target' in record.view) || this.core.stopping) return;
    this.#working.add(threadId);
    const { id, view } = record;
    let target = record.view.target;
    const peer = this.core.group.peers().find(entry => entry.coreId === target.coreId);
    try {
      if (view.status === 'confirming') { await this.#activate(threadId, id, target, peer); return; }
      if (!peer) throw refused('The destination machine left the group');
      this.#save(threadId, id, { status: 'moving', target });
      await this.core.terminals.ready;
      const { thread, project } = this.#source(threadId, true);
      this.#settled(thread);
      const { identity } = await inspectMoveProject(this.core, project, threadId);
      // The destination may have advanced past what this checkout fetched: it
      // names the newest of these commits it holds, and the bundle starts there.
      const candidates = identity.kind === 'git' ? await moveCandidates(this.core, threadId, thread.cwd) : [];
      const match = (await this.#matches(peer, identity, candidates, THREAD_MOVE_WORK_MS)).find(item => item.projectId === target.projectId);
      if (!match) throw refused('The destination no longer has a matching project');
      target = { ...target, project: match.project };
      this.#save(threadId, id, { status: 'moving', target });
      this.threads.releaseAgent(threadId);
      const packed = identity.kind === 'git' ? await packMoveWorkspace(this.core, threadId, project, thread.cwd, match.base ?? match.head) : null;
      if (packed) await this.#sendWorkspace(peer, id, packed.data);
      const { providerId, model, effort, speed } = thread;
      const offer: MoveOffer = {
        id, projectId: target.projectId, identity,
        from: { threadId, title: thread.title, projectId: project.id, project: project.name },
        agent: { providerId, model, effort, speed: speed ?? null, permissionMode: 'default' },
        workspace: packed?.workspace ?? null, history: moveHistory(this.core.journal, threadId, 120_000),
      };
      const prepared = await this.#upload(peer, { phase: 'prepare', ...offer });
      if (this.core.stopping) return;
      if (!this.#isReceipt(prepared, target)) throw refused('The destination did not prepare a thread');
      const now = this.#source(threadId, true);
      this.#settled(now.thread);
      // This write is the handover boundary. From here on even a restarted
      // source cannot run another turn unless the destination rejects it.
      this.#save(threadId, id, { status: 'confirming', target, reason: '' });
      await this.#activate(threadId, id, target, peer);
    } catch (error) {
      // A stop leaves the move as it was journaled: the next core's recovery runs it again.
      if (this.core.stopping || this.#closing.signal.aborted || this.core.journal.isClosed()) return;
      const reason = messageOf(peer && !(error instanceof RpcFailure) ? peerRefusal(this.core, peer, error, 'move conversations from another machine', {
        lets: 'receive moved threads', why: 'why the thread should move',
      }) : error);
      if (this.state(threadId)?.status === 'confirming') this.#save(threadId, id, { status: 'confirming', target, reason });
      else if (this.core.journal.getThread(threadId)) {
        this.#save(threadId, id, { status: 'failed', target, reason });
        if (peer) void this.core.coordination.request(peer, 'thread.move', { phase: 'discard', id }, { signal: this.#closing.signal }).catch(() => undefined);
      }
    } finally { this.#working.delete(threadId); }
  }

  async #sendWorkspace(peer: CoordinationPeer, id: string, data: Buffer): Promise<void> {
    for (let offset = 0; offset < data.length; offset += MOVE_CHUNK_BYTES) {
      const part = data.subarray(offset, offset + MOVE_CHUNK_BYTES);
      await this.#upload(peer, { phase: 'chunk', id, index: offset / MOVE_CHUNK_BYTES, data: part.toString('base64') });
    }
  }

  /**
   * A large workspace can spend the destination's requests for the minute. A
   * signed quota refusal says the destination did nothing with this request,
   * so the same phase is asked once more when that minute ends, well inside
   * the lease the destination keeps on the upload. The quota stays whole: a
   * second refusal fails the move.
   */
  async #upload(peer: CoordinationPeer, payload: Record<string, unknown>): Promise<unknown> {
    const signal = this.#closing.signal;
    try { return await this.core.coordination.request(peer, 'thread.move', payload, { signal }); }
    catch (error) {
      if (!(error instanceof PeerBusy) || this.core.stopping || this.#closing.signal.aborted) throw error;
      await this.wait(error.retryMs, this.#closing.signal);
      if (this.core.stopping || this.#closing.signal.aborted) throw error;
      return this.core.coordination.request(peer, 'thread.move', payload, { signal });
    }
  }

  #isReceipt(raw: unknown, target: ThreadMoveMachine): raw is Extract<MoveActivation, { thread: unknown }> {
    const link = (raw as Partial<Extract<MoveActivation, { thread: unknown }>> | null)?.thread;
    return typeof link?.threadId === 'string' && typeof link.title === 'string' && typeof link.project === 'string' && link.projectId === target.projectId;
  }

  async #activate(threadId: string, id: string, target: ThreadMoveMachine, peer?: CoordinationPeer): Promise<void> {
    if (!peer) throw refused('The destination left the group before confirming the move');
    // Called off by a drain or close, the reply is unknown: the move stays confirming and the next core asks again.
    const reply = await this.core.coordination.request(peer, 'thread.move', { phase: 'activate', id }, { signal: this.#closing.signal }) as MoveActivation;
    if (this.core.journal.isClosed()) return;
    if (this.#isReceipt(reply, target)) {
      this.#save(threadId, id, { status: 'moved', target, thread: { ...reply.thread, machine: target.machine } });
      this.core.wakes.cancel(threadId, 'the thread moved to another machine');
      return;
    }
    const reason = (reply as { refused?: unknown } | null)?.refused;
    if (typeof reason !== 'string') throw refused('The destination has not confirmed the move yet');
    this.#save(threadId, id, { status: 'failed', target, reason });
  }
}
