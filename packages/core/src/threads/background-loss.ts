import type { ThreadId, ThreadWake } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { NativeScheduledJob } from '../drivers/types.ts';
import { messageOf } from '../errors.ts';
import type { ThreadStore } from '../threads.ts';
import type { BackgroundOwner } from './background-history.ts';
import { newId } from '../ids.ts';

const KEY = 'background-loss:';
const WAKE_DELAY_MS = 250;

/** Claude stores ScheduleWakeup as a one-shot cron in the CLI's local time. */
function mirroredCron(crons: readonly NativeScheduledJob[], wake: ThreadWake | null): number {
  if (!wake) return -1;
  // The tool reports the remaining seconds rounded, while its target is exactly on the minute.
  const at = new Date(Math.round(wake.at / 60_000) * 60_000);
  const schedule = `${at.getMinutes()} ${at.getHours()} * * *`;
  return crons.findIndex(cron => {
    if (cron.recurring || cron.schedule !== schedule) return false;
    if (cron.prompt === wake.prompt) return true;
    const clipped = /\u2026 \[\+(\d+) chars\]$/.exec(cron.prompt);
    return clipped !== null && clipped.index + Number(clipped[1]) === wake.prompt.length
      && wake.prompt.startsWith(cron.prompt.slice(0, clipped.index));
  });
}

interface LostBatch {
  id: string;
  line: string;
}

export interface BackgroundLossNotice {
  text: string;
  acknowledge(): void;
}

/** One transcript line per exit, carried into the next prompt across restarts. */
export class BackgroundLosses {
  readonly #wakes = new Map<ThreadId, ReturnType<typeof setTimeout>>();

  constructor(private readonly core: Core, private readonly threads: ThreadStore) {}

  report(threadId: ThreadId, owner: BackgroundOwner, work: readonly string[], crons: readonly NativeScheduledJob[] = []): void {
    const { core, threads } = this;
    if (core.stopping || core.journal.isClosed()) return;
    const thread = core.journal.getThread(threadId);
    if (!thread || thread.archived || thread.providerId !== owner.providerId || (thread.sessionGeneration ?? 0) !== owner.sessionGeneration) return;
    const turn = core.journal.lastTurn(threadId);
    if (!turn || turn.status === 'stopped') return;
    const mirrored = crons.length ? mirroredCron(crons, core.wakes.of(threadId)) : -1;
    const names = [...work, ...crons.filter((_, index) => index !== mirrored).map(cron => `scheduled job: ${cron.prompt}`)]
      .map(name => core.secrets.mask(threadId, name).replace(/\s+/g, ' ').trim())
      .filter(Boolean);
    if (names.length === 0) return;
    const line = `Background work did not finish before the agent process exited: ${names.map(name => JSON.stringify(name)).join(', ')}.`;
    core.bus.afterCommit(() => core.journal.db.transaction(() => {
      core.journal.setSetting(KEY + threadId, [...this.#pending(threadId), { id: newId('msg_'), line }]);
      threads.noteSystem(threadId, turn.id, line, line, 'thread.background.lost');
    })());
    if (turn.execution?.backgroundRecovery || this.#wakes.has(threadId)) return;
    const wasBusy = threads.isBusy(threadId);
    const timer = setTimeout(() => {
      this.#wakes.delete(threadId);
      if (core.stopping || core.journal.isClosed() || threads.isBusy(threadId) || core.coordination.heldByUser(threadId)
        || !this.owed(threadId)) return;
      // The process can exit between the final result and the core settling it.
      // Interrupted turns already have their own recovery rules.
      if (wasBusy && core.journal.getTurn(turn.id)?.status !== 'done') return;
      if (threads.resumes.planned(threadId)) return;
      if (core.journal.getThread(threadId)?.archived !== false) return;
      try {
        threads.startTurn(threadId, {
          prompt: 'Review the unfinished background work Boite reports. Check its state, restart it where appropriate, or report what did not finish.',
          display: 'Background work recovery',
        }, { kind: 'resume', reason: 'background-loss' });
      } catch (error) {
        core.log('warn', `thread ${threadId}: background work recovery waits for the next prompt: ${messageOf(error)}`);
      }
    }, WAKE_DELAY_MS);
    timer.unref?.();
    this.#wakes.set(threadId, timer);
  }

  #pending(threadId: ThreadId): readonly LostBatch[] {
    return this.core.journal.getSetting(KEY + threadId) as LostBatch[] | undefined ?? [];
  }

  owed(threadId: ThreadId): boolean {
    return this.#pending(threadId).length > 0;
  }

  notice(threadId: ThreadId): BackgroundLossNotice | undefined {
    const batches = this.#pending(threadId);
    if (batches.length === 0) return;
    this.cancelWake(threadId);
    return {
      text: `[Boite: ${batches.map(batch => batch.line).join('\n')} Check the work before rerunning it.]\n\n`,
      acknowledge: () => {
        const ids = new Set(batches.map(batch => batch.id));
        const left = this.#pending(threadId).filter(batch => !ids.has(batch.id));
        if (left.length > 0) this.core.journal.setSetting(KEY + threadId, left);
        else this.core.journal.deleteSetting(KEY + threadId);
      },
    };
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
