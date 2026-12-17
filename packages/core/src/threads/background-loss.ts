import type { ThreadId, TurnId } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { NativeScheduledJob } from '../drivers/types.ts';
import { messageOf } from '../errors.ts';
import type { ThreadStore } from '../threads.ts';
import type { BackgroundOwner } from './background-history.ts';
import { newId } from '../ids.ts';
import { promptContent, turnInputFingerprint } from './inputs.ts';
import { nativeCommandPrompt } from './operations.ts';

const KEY = 'background-loss:';
const HOLD_KEY = 'background-loss-hold:';
/** How long after a loss the automatic recovery starts, unless a prompt took the notice first. Tests change it. */
export const BACKGROUND_RECOVERY = { delayMs: 250 };
/** A raw prompt can stand in for a task's name: masked whole first, then cut. */
const NAME_MAX = 1200;

function shortName(name: string): string {
  const chars = Array.from(name);
  return chars.length <= NAME_MAX ? name : `${chars.slice(0, NAME_MAX).join('')}... (${chars.length - NAME_MAX} more characters)`;
}

interface LostBatch {
  id: string;
  line: string;
  interruptedTurnId?: TurnId;
  retryFingerprint?: string;
}

export interface BackgroundLossNotice {
  text: string;
  /** The batches the text carries, cleared once a turn that received them settles done. */
  ids: readonly string[];
}

/** One transcript line per exit, carried into the next prompt across restarts. */
export class BackgroundLosses {
  readonly #wakes = new Map<ThreadId, ReturnType<typeof setTimeout>>();

  constructor(private readonly core: Core, private readonly threads: ThreadStore) {}

  /** Called from exit listeners and settlement: a fault here must not stop their cleanup. */
  report(threadId: ThreadId, owner: BackgroundOwner, work: readonly string[], crons: readonly NativeScheduledJob[] = []): void {
    // `afterCommit` runs the write now and rethrows: the rolled-back transaction leaves neither line nor receipt.
    try { this.#report(threadId, owner, work, crons); }
    catch (error) {
      // The names stay out of the log: an error can quote them.
      this.core.log('error', `thread ${threadId}: background work loss could not be recorded (${error instanceof Error ? error.name : typeof error})`, { source: 'threads', threadId });
    }
  }

  #report(threadId: ThreadId, owner: BackgroundOwner, work: readonly string[], crons: readonly NativeScheduledJob[]): void {
    const { core, threads } = this;
    // A shutdown or a restart handoff ends the agent on purpose.
    if (core.stopping || core.draining || core.journal.isClosed() || threads.handoff.active) return;
    const thread = core.journal.getThread(threadId);
    if (!thread || thread.archived || thread.providerId !== owner.providerId || (thread.sessionGeneration ?? 0) !== owner.sessionGeneration) return;
    // A cache ping is no turn of the conversation: the line and the recovery belong to the one before it.
    const turn = core.journal.lastTurn(threadId, true);
    if (!turn) return;
    // A Stop of the turn using this process ends it on purpose. A new turn can be stopped while an earlier process drains.
    if (owner.parentTurnId !== null && core.journal.stopRequested(owner.parentTurnId)) return;
    // The driver leaves out the wakes Boite keeps itself (`ScheduledWakes`).
    const names = [...work, ...crons.map(cron => `scheduled job: ${cron.prompt}`)]
      .map(name => shortName(core.secrets.mask(threadId, name).replace(/\s+/g, ' ').trim()))
      .filter(Boolean);
    if (names.length === 0) return;
    const line = `Background work did not finish before the agent process exited: ${names.map(name => JSON.stringify(name)).join(', ')}.`;
    // The batch shares its transcript line's id: a rewind that cuts the line drops the batch with it.
    const id = newId('msg_');
    const batch: LostBatch = { id, line, ...(turn.status === 'running' ? { interruptedTurnId: turn.id } : {}) };
    core.bus.afterCommit(() => core.journal.db.transaction(() => {
      core.journal.setSetting(KEY + threadId, [...this.#pending(threadId), batch]);
      threads.noteSystem(threadId, turn.id, line, line, 'thread.background.lost', id);
    })());
    // One recovery per ordinary prompt: a loss after it, its own included, waits for the next prompt, so a crash loop cannot feed itself.
    if (this.#wakes.has(threadId) || core.journal.getSetting(HOLD_KEY + threadId) === true || this.#recoveredSince(threadId)) return;
    // A stopped latest turn holds the thread for its user, coordination off included: an earlier process can report
    // after that turn settled, and the line waits for the next prompt.
    if (turn.status === 'stopped' || core.journal.stopRequested(turn.id)) return;
    // A delegated agent's recovery would submit a result to its parent: its next prompt carries the line.
    if (thread.parentThreadId || core.delegation.remote.parentOf(threadId) !== undefined) return;
    const wasBusy = threads.isBusy(threadId);
    const timer = setTimeout(() => {
      this.#wakes.delete(threadId);
      if (core.stopping || core.draining || core.journal.isClosed() || threads.handoff.active || threads.isBusy(threadId)
        || core.coordination.heldByUser(threadId) || !this.owed(threadId)) return;
      // The process can exit between the final result and the core settling it.
      // Interrupted turns already have their own recovery rules.
      if (wasBusy && core.journal.getTurn(turn.id)?.status !== 'done') return;
      if (threads.resumes.planned(threadId)) return;
      const current = core.journal.getThread(threadId);
      if (!current || current.archived) return;
      // An account switch can resume the limited turn even without a reset timer.
      if (threads.resumes.recoveryOf(current)?.kind === 'usage-limit') return;
      try {
        threads.startTurn(threadId, {
          prompt: 'Review the unfinished background work Boite reports. Check its state, restart it where appropriate, or report what did not finish.',
          display: 'Background work recovery',
        }, { kind: 'resume', reason: 'background-loss' });
      } catch (error) {
        core.log('warn', `thread ${threadId}: background work recovery waits for the next prompt: ${messageOf(error)}`);
      }
    }, BACKGROUND_RECOVERY.delayMs);
    timer.unref?.();
    this.#wakes.set(threadId, timer);
  }

  /** Only a regular prompt opens another chance at automatic recovery. */
  #recoveredSince(threadId: ThreadId): boolean {
    const { journal } = this.core;
    const rows = journal.db.query(`
      SELECT id, json_extract(execution, '$.backgroundRecovery') AS recovery FROM turns
      WHERE thread_id = ? AND started_at IS NOT NULL AND (
        json_extract(execution, '$.backgroundRecovery') IS 1 OR (
          json_extract(execution, '$.operation') IS NULL AND json_extract(execution, '$.automatic') IS NOT 1
        )
      )
      ORDER BY queued_at DESC, id DESC
    `).iterate(threadId) as Iterable<{ id: TurnId; recovery: number | null }>;
    for (const row of rows) {
      if (row.recovery === 1) return true;
      const message = journal.lastUserMessage(threadId, row.id);
      const prompt = message?.parts.map(part => part.type === 'text' ? part.text : '').join('') ?? '';
      if (!nativeCommandPrompt(prompt)) return false;
    }
    return false;
  }

  #pending(threadId: ThreadId): readonly LostBatch[] {
    return this.core.journal.getSetting(KEY + threadId) as LostBatch[] | undefined ?? [];
  }

  owed(threadId: ThreadId): boolean {
    return this.#pending(threadId).length > 0;
  }

  notice(threadId: ThreadId, turnId: TurnId, regular: boolean): BackgroundLossNotice | undefined {
    const { bus, journal } = this.core;
    if (regular && !journal.stopRequested(turnId) && journal.getSetting(HOLD_KEY + threadId) === true) {
      journal.deleteSetting(HOLD_KEY + threadId);
    }
    const pending = this.#pending(threadId);
    let batches = pending.filter(batch => batch.retryFingerprint === undefined);
    if (regular && batches.length !== pending.length) {
      // Only resending the cut request restores its crash notice.
      const message = journal.lastUserMessage(threadId, turnId);
      if (message === null) return;
      const { prompt, attachments, previewReferences } = promptContent(message);
      const fingerprint = turnInputFingerprint(prompt, attachments, previewReferences);
      batches = pending.filter(batch => batch.retryFingerprint === undefined || batch.retryFingerprint === fingerprint);
      bus.afterCommit(() => journal.db.transaction(() => {
        for (const batch of batches) {
          if (batch.retryFingerprint === undefined) continue;
          this.threads.noteSystem(threadId, turnId, batch.line, batch.line, 'thread.background.lost', batch.id);
          batch.interruptedTurnId = turnId;
          delete batch.retryFingerprint;
        }
        this.#save(threadId, batches);
      })());
    }
    if (batches.length === 0) return;
    this.cancelWake(threadId);
    return {
      text: `[Boite: ${batches.map(batch => batch.line).join('\n')} Check the work before rerunning it.]\n\n`,
      ids: batches.map(batch => batch.id),
    };
  }

  /** Inside the transaction that settles the turn which received them as done. */
  acknowledge(threadId: ThreadId, ids: ReadonlySet<string>): void {
    if (ids.size === 0) return;
    this.#keep(threadId, batch => !ids.has(batch.id));
  }

  /** Inside the transaction that starts a new conversation; the wake goes once it commits. */
  forget(threadId: ThreadId): void {
    this.#keep(threadId, () => false);
    this.core.journal.deleteSetting(HOLD_KEY + threadId);
    this.core.bus.whenCommitted(() => this.cancelWake(threadId));
  }

  /**
   * Inside a rewind's transaction, once the cut messages are gone: a batch
   * whose line went with them goes too, and one still shown stays owed. A
   * batch recorded before it shared its line's id cannot be placed, so it goes.
   * Reserve notices from the latest prompt's crash for an identical retry,
   * which restores their lines on the new turn. Cancel the wake on commit.
   */
  forgetCut(threadId: ThreadId, retry?: { failed: TurnId; fingerprint: string }): void {
    this.#keep(threadId, batch => {
      if (this.core.journal.getMessage(batch.id)?.threadId === threadId) return true;
      if (retry === undefined || batch.interruptedTurnId !== retry.failed) return false;
      batch.retryFingerprint = retry.fingerprint;
      return true;
    });
    this.core.bus.whenCommitted(() => this.cancelWake(threadId));
  }

  #keep(threadId: ThreadId, kept: (batch: LostBatch) => boolean): void {
    this.#save(threadId, this.#pending(threadId).filter(kept));
  }

  #save(threadId: ThreadId, batches: readonly LostBatch[]): void {
    if (batches.length > 0) this.core.journal.setSetting(KEY + threadId, batches);
    else this.core.journal.deleteSetting(KEY + threadId);
  }

  /** Stopped and not prompted since: what holds a BoiteOS job wake when coordination is off (`job-wakes.ts`). */
  held(threadId: ThreadId): boolean {
    return this.core.journal.getSetting(HOLD_KEY + threadId) === true;
  }

  /** Stop holds recovery until a regular prompt, even when coordination is off. */
  hold(threadId: ThreadId): boolean {
    this.core.journal.setSetting(HOLD_KEY + threadId, true);
    return this.cancelWake(threadId);
  }

  cancelWake(threadId: ThreadId): boolean {
    const timer = this.#wakes.get(threadId);
    if (!timer) return false;
    clearTimeout(timer);
    this.#wakes.delete(threadId);
    return true;
  }

  close(): void {
    for (const threadId of this.#wakes.keys()) this.cancelWake(threadId);
  }
}
