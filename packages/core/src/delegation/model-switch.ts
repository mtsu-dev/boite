/**
 * `boite thread model --now` on a parent's running delegate (`AgentModelRequests`
 * in contracts): once the owner approved the change, the delegate's turn stops,
 * that stop is no result for its parent, and the same conversation goes on with
 * a note on the model it runs on then.
 */
import type { Turn } from '@boite/contracts';
import type { Core } from '../core.ts';
import { taskTurn } from './completion.ts';
import { childBusy } from './members.ts';

export class ModelSwitches {
  /** Delegate → the turn a switch stopped, until its continuation goes or is given up. */
  readonly #cut = new Map<string, string>();
  /** Turns a switch stopped whose end is not yet seen by `Delegation`. */
  readonly #ending = new Set<string>();

  constructor(private readonly core: Core) {}

  /** Stops the delegate's running turn for a switch. A turn someone else is stopping stays theirs; a queued one runs. */
  interrupt(childId: string): boolean {
    const turnId = this.core.scheduler.stopTarget(childId);
    if (turnId === undefined || this.core.journal.getTurn(turnId)?.status !== 'running' || this.core.journal.stopRequested(turnId)) return false;
    this.#cut.set(childId, turnId);
    this.#ending.add(turnId);
    if (this.core.scheduler.stop(childId)) return true;
    // No handle to stop yet: the turn runs on, and the next settle tries again or the change applies when it ends.
    this.#cut.delete(childId);
    this.#ending.delete(turnId);
    return false;
  }

  /** True when this end is a switch's own stop: its parent gets no result, the delegate goes on. */
  absorbs(turn: Turn): boolean {
    if (!this.#ending.delete(turn.id)) return false;
    // An owner's or parent's Stop marks the turn first (`stageChildStop`) and stays final.
    if (turn.status === 'stopped' && !this.core.journal.stopRequested(turn.id)) return true;
    if (this.#cut.get(turn.threadId) === turn.id) this.#cut.delete(turn.threadId);
    return false;
  }

  /**
   * The continuation of a delegate a switch stopped, once the change applied or
   * was declined: null when nothing it stopped still waits for one.
   */
  continuation(childId: string, switched: boolean, stoppedSince: boolean): { requestId: string; text: string } | null {
    const turnId = this.#cut.get(childId);
    this.#cut.delete(childId);
    const child = this.core.journal.getThread(childId);
    const last = taskTurn(this.core, childId);
    if (turnId === undefined || stoppedSince || !child || child.archived || last?.id !== turnId || last.status !== 'stopped' || childBusy(this.core, child)) return null;
    const runs = `${child.providerId}/${child.model ?? 'default'} (${child.effort ?? 'default'} effort)`;
    const why = switched ? `Your parent switched your model to ${runs} and stopped your last turn for it.`
      : `Your parent stopped your last turn to switch your model, but the switch did not happen: you still run on ${runs}.`;
    return { requestId: `model:${turnId}`, text: `${why} Continue your task from where it stopped: check what is already done before redoing anything, then finish and end with your result.` };
  }
}
