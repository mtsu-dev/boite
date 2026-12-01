import type { ThreadId, ThreadWake } from '@boite/contracts';
import { SAME_WAKE_MS } from './scheduled-wakes.ts';
import type { Core } from '../core.ts';
import type { NativeScheduledJob } from '../drivers/types.ts';
import { messageOf } from '../errors.ts';
import type { ThreadStore } from '../threads.ts';
import type { BackgroundOwner } from './background-history.ts';
import { newId } from '../ids.ts';
import { userStopKey } from './turn-settlement.ts';

const KEY = 'background-loss:';
const WAKE_DELAY_MS = 250;
/** A raw prompt can stand in for a task's name: masked whole first, then cut. */
const NAME_MAX = 1200;

function shortName(name: string): string {
  const chars = Array.from(name);
  return chars.length <= NAME_MAX ? name : `${chars.slice(0, NAME_MAX).join('')}... (${chars.length - NAME_MAX} more characters)`;
}

const DAY_MS = 86_400_000;

/**
 * Claude stores ScheduleWakeup as a one-shot cron in the CLI's local time, on the minute.
 * Each wake Boite mirrors, pending or cancelled since, claims the closest such job with its prompt.
 */
function mirroredCrons(crons: readonly NativeScheduledJob[], wakes: readonly ThreadWake[]): Set<number> {
  const claimed = new Set<number>();
  for (const wake of wakes) {
    const at = new Date(wake.at);
    const wakeMinute = (at.getHours() * 60 + at.getMinutes()) * 60_000 + at.getSeconds() * 1000 + at.getMilliseconds();
    let best = -1;
    let bestGap = Infinity;
    crons.forEach((cron, index) => {
      const time = /^(\d{1,2}) (\d{1,2}) \* \* \*$/.exec(cron.schedule);
      if (claimed.has(index) || cron.recurring || time === null || !samePrompt(cron.prompt, wake.prompt)) return;
      const minute = (Number(time[2]) * 60 + Number(time[1])) * 60_000;
      const gap = Math.min(Math.abs(minute - wakeMinute), DAY_MS - Math.abs(minute - wakeMinute));
      if (gap <= SAME_WAKE_MS && gap < bestGap) [best, bestGap] = [index, gap];
    });
    if (best >= 0) claimed.add(best);
  }
  return claimed;
}

function samePrompt(job: string, wake: string): boolean {
  if (job === wake) return true;
  const clipped = /\u2026 \[\+(\d+) chars\]$/.exec(job);
  return clipped !== null && clipped.index + Number(clipped[1]) === wake.length && wake.startsWith(job.slice(0, clipped.index));
}

interface LostBatch {
  id: string;
  line: string;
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

  report(threadId: ThreadId, owner: BackgroundOwner, work: readonly string[], crons: readonly NativeScheduledJob[] = []): void {
    const { core, threads } = this;
    // A shutdown or a restart handoff ends the agent on purpose.
    if (core.stopping || core.draining || core.journal.isClosed() || threads.handoff.active) return;
    const thread = core.journal.getThread(threadId);
    if (!thread || thread.archived || thread.providerId !== owner.providerId || (thread.sessionGeneration ?? 0) !== owner.sessionGeneration) return;
    // A cache ping is no turn of the conversation: the line and the recovery belong to the one before it.
    const turn = core.journal.lastTurn(threadId, true);
    if (!turn) return;
    // An explicit Stop on its way ends the process on purpose. A later exit can still lose work that outlived a Stop.
    if (turn.status === 'running' && core.journal.getSetting(userStopKey(turn.id)) === true) return;
    const mirrored = crons.length ? mirroredCrons(crons, core.wakes.mirrored(threadId)) : new Set<number>();
    const names = [...work, ...crons.filter((_, index) => !mirrored.has(index)).map(cron => `scheduled job: ${cron.prompt}`)]
      .map(name => shortName(core.secrets.mask(threadId, name).replace(/\s+/g, ' ').trim()))
      .filter(Boolean);
    if (names.length === 0) return;
    const line = `Background work did not finish before the agent process exited: ${names.map(name => JSON.stringify(name)).join(', ')}.`;
    core.bus.afterCommit(() => core.journal.db.transaction(() => {
      core.journal.setSetting(KEY + threadId, [...this.#pending(threadId), { id: newId('msg_'), line }]);
      threads.noteSystem(threadId, turn.id, line, line, 'thread.background.lost');
    })());
    // A recovery that failed or crashed does not start itself again; one that answered leaves later losses their own.
    if ((turn.execution?.backgroundRecovery && turn.status !== 'done') || this.#wakes.has(threadId)) return;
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
      ids: batches.map(batch => batch.id),
    };
  }

  /** Inside the transaction that settles the turn which received them as done. */
  acknowledge(threadId: ThreadId, ids: ReadonlySet<string>): void {
    if (ids.size === 0) return;
    const left = this.#pending(threadId).filter(batch => !ids.has(batch.id));
    if (left.length > 0) this.core.journal.setSetting(KEY + threadId, left);
    else this.core.journal.deleteSetting(KEY + threadId);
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
