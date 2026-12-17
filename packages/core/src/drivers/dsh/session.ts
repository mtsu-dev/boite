import { DSH_CONTEXT_WINDOW, DSH_GATEWAY_ROUTE, type ThreadId } from '@boite/contracts';
import { createHash } from 'node:crypto';
import { messageOf } from '../../errors.ts';
import { IdleTimer } from '../idle-timer.ts';
import { SessionRetention } from '../session-retention.ts';
import { isRecord } from '../stdio.ts';
import type { SessionContext, TurnHandle } from '../types.ts';
import { preset, selection } from './profile.ts';
import { DshPeer } from './rpc.ts';
import { contentBlocks, DshTurn } from './turn.ts';

export function setupKey(ctx: SessionContext): string {
  const thread = ctx.thread;
  return createHash('sha256').update(JSON.stringify([
    ctx.account.id, ctx.accountEnv, thread.cwd, thread.permissionMode, thread.model, thread.effort, thread.contextMode,
    ctx.mcpRevision, ctx.mochi, ctx.protectedExecution !== undefined, ctx.backgroundCompaction?.(), ctx.autoCompactTokens?.(), ctx.compactionSummary?.(),
  ])).digest('hex');
}

export class DshSession {
  readonly #retention = new SessionRetention();
  readonly #idle = new IdleTimer(() => this.close());
  readonly #opening: Promise<DshPeer>;
  readonly #ended = Promise.withResolvers<void>();
  readonly gone = this.#ended.promise;
  #peer?: DshPeer;
  #turn: DshTurn | null = null;
  #closed = false;
  #missing = false;
  #warmMs: number;
  #sessionId: string | null;
  readonly id: ThreadId;

  constructor(ctx: SessionContext, readonly key: string, previous: Promise<void> | undefined, private readonly ended: (session: DshSession) => void) {
    this.id = ctx.thread.id;
    this.#warmMs = ctx.warmProcessMinutes * 60000;
    this.#sessionId = ctx.sessionId;
    this.#opening = this.open(ctx, previous);
    void this.#opening.catch(() => this.close());
  }

  private async open(ctx: SessionContext, previous?: Promise<void>) {
    await previous;
    if (this.#closed) throw Error('dsh session closed');
    if (ctx.thread.model && ctx.thread.model !== DSH_GATEWAY_ROUTE) throw Error('dsh only runs DeepSeek Flash on OpenCode Go');
    if (ctx.protectedExecution) throw Error('dsh does not support protected execution');
    const peer = this.#peer = new DshPeer(ctx, () => this.close());
    await peer.initialize(ctx.thread.effort);
    if (ctx.sessionId) {
      if (ctx.resumeAt) {
        this.#sessionId = crypto.randomUUID();
        await peer.call('boite/fork', { sessionId: ctx.sessionId, at: Number(ctx.resumeAt), into: this.#sessionId });
      }
      const result = await peer.call('session/resume', { sessionId: this.#sessionId, permissionMode: preset(ctx.thread.permissionMode) });
      this.#missing = result.missing === true;
    }
    ctx.finishStartup?.();
    ctx.diagnostic?.('info', 'dsh SDK ready', { event: 'driver.session.ready' });
    return peer;
  }

  busy() { return this.#turn !== null; }

  usable(ctx: SessionContext, key: string) {
    return !this.#closed && !this.#missing && this.key === key && !ctx.resumeAt && this.#sessionId === ctx.sessionId
      && this.#retention.reusable(ctx.warmProcessMinutes * 60000, this.#warmMs);
  }

  setViewed(viewed: boolean) {
    this.#retention.setViewed(viewed);
    this.idle();
  }

  async prepare(forTurn = false) {
    this.#retention.prepare(forTurn);
    await this.#opening;
    this.idle();
  }

  private idle() {
    this.#idle.clear();
    if (this.#closed || this.busy() || this.#retention.viewed) return;
    const ms = this.#retention.idleMs(this.#warmMs);
    if (ms > 0) this.#idle.arm(ms);
    else this.close();
  }

  close() {
    if (this.#closed) return;
    this.#closed = true;
    this.#idle.clear();
    this.#peer?.close();
    this.ended(this);
    void this.#opening.catch(() => {}).then(() => this.#peer?.gone).then(() => this.#ended.resolve());
  }

  attach(turn: DshTurn): TurnHandle {
    if (this.busy()) throw Error('dsh is busy');
    this.#turn = turn;
    this.#idle.clear();
    this.#warmMs = turn.ctx.warmProcessMinutes * 60000;
    this.#retention.beginTurn();
    const run = this.run(turn).catch(error => {
      this.close();
      turn.finish({ error: messageOf(error) });
    }).finally(() => {
      if (this.#peer) this.#peer.turn = null;
      this.#turn = null;
      this.idle();
    });
    return {
      done: run.then(() => turn.done), settingsReady: turn.ready.promise,
      get outputRevision() { return turn.revision; },
      stop: () => {
        if (turn.settled || turn.isStopped) return;
        turn.markStopped();
        if (!this.#peer || !turn.accepted || turn.manual) return this.close();
        void this.#peer.call('boite/stop', { sessionId: turn.sessionId }, { timeoutMs: 2000, writeKind: 'stop' }).catch(() => this.close());
        const deadline = setTimeout(() => this.close(), 5000);
        void turn.done.then(() => clearTimeout(deadline));
      },
      steer: async (message, attachments, accepted, signal) => {
        if (!this.#peer || !turn.accepted || turn.completed || turn.error || turn.settled || turn.isStopped || turn.manual || signal?.aborted) return false;
        const receipt = turn.steering = this.#peer.call('boite/steer', { sessionId: turn.sessionId, contentBlocks: contentBlocks(message, attachments) },
          { signal, writeKind: 'steer', onAccepted: value => { if (isRecord(value) && value.accepted === true) accepted?.(); } });
        try { return (await receipt).accepted === true; }
        finally { if (turn.steering === receipt) turn.steering = undefined; }
      },
      applySettings: async (change, signal) => {
        if (!this.#peer || turn.settled || turn.isStopped || turn.manual || change.effort === undefined) return {};
        await this.#peer.call('boite/effort', { sessionId: turn.sessionId, selection: selection(change.effort) }, { signal });
        return { effort: change.effort };
      },
    };
  }

  private async run(turn: DshTurn) {
    const peer = await this.#opening;
    if (turn.isStopped || this.#closed) return turn.finish({ error: 'dsh closed before prompt' });
    if (this.#missing) return turn.finish({ sessionLost: true, error: 'dsh session no longer exists' });
    const ctx = turn.ctx;
    peer.turn = turn;
    const sessionId = this.#sessionId ?? crypto.randomUUID();
    turn.sessionId = sessionId;
    if (turn.manual) {
      const response = await peer.call('session/query', { sessionId, contentBlocks: contentBlocks('/compact') });
      const result = isRecord(response.execution) ? response.execution.result : null;
      if (!isRecord(result) || result.kind !== 'success') throw Error(isRecord(result) ? String(result.text) : 'Expected a dsh compact command');
      if (!turn.compacted) turn.part(turn.takeIndex(), { type: 'notice', notice: { kind: 'nothing_to_compact' }, detail: String(result.text) });
    } else {
      const receipt = await peer.call('session/prompt', { sessionId, contentBlocks: contentBlocks(ctx.prompt, ctx.attachments) });
      if (typeof receipt.messageId !== 'string') throw Error('dsh did not accept the prompt');
      turn.accepted = true;
      ctx.sessionAccepted?.(sessionId);
      turn.ready.resolve(true);
      ctx.inputReady?.();
    }
    this.#sessionId = sessionId;
    const state = await peer.call('session/wait', { sessionId });
    // A tool result can trigger queue delivery just before turn/end. Let the
    // SDK reject that late steer before settlement cancels its receipt.
    if (turn.steering) await turn.steering.catch(() => {});
    if (!turn.manual && !turn.completed && !turn.error && !turn.isStopped) throw Error('dsh ended without a turn result');
    if (typeof state.tokens === 'number' && state.tokens > 0) ctx.context({ tokens: state.tokens, window: DSH_CONTEXT_WINDOW });
    const entry = state.entry;
    turn.finish({ checkpoint: typeof entry === 'string' && /^\d+$/.test(entry) ? { sessionId, entry } : undefined });
  }
}
