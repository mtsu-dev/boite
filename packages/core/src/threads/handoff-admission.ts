import { LIMIT_SWITCH_NO_QUOTA, type ThreadSummary, type Turn, type TurnId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { childMayRetry } from '../delegation/interruption.ts';
import { confirmQuotaResume, PARENT_REFUSED_RESUME, quotaResumeAssignment } from '../delegation/quota-resume.ts';
import { LIMIT_RESUME_REQUEST, RESTART_REQUEST } from '../delegation/restart-cut.ts';
import type { ParentLink } from '../delegation/remote-wire.ts';
import { messageOf } from '../errors.ts';
import type { ThreadStore } from '../threads.ts';
import { ACCOUNT_UNAVAILABLE, ownAccountUsable } from './account-fallback.ts';
import { RESUME_TIMING, userPausedTeam } from './resume.ts';
import type { StartTurnOptions, TurnInput } from './turn-origin.ts';

/** How many restarts back an older continuation is followed to the quota resume it continues. */
const ORIGIN_DEPTH = 16;

/** What the continuation runs on: the model the check confirmed, when it names one. */
type Room = Pick<StartTurnOptions, 'model' | 'quotaBasis'>;
/** `allowed`: undefined while the parent is asked, else its answer. `key`: the parent's assignment and the Stops applied here it was asked for. */
interface Confirmation { key: string; allowed: boolean | undefined }
/**
 * One cut's check: the room for a snapshot of its selection, account and
 * route (`LimitResumes.snapshot`), undefined while it is read and null without
 * any, then the parent's answer asked after it for the same snapshot.
 */
interface Check { snapshot: string; room: Room | null | undefined; confirmation?: Confirmation }

/**
 * Whether a restart's continuation of a cut turn goes now: `start` with its
 * input and options, `wait` until `wake` runs, or `refuse` for good.
 */
export type HandoffDecision =
  | { kind: 'start'; input: TurnInput; options: Pick<StartTurnOptions, 'model' | 'quotaResume' | 'quotaBasis' | 'quotaRoute'> }
  | { kind: 'wait' }
  | { kind: 'refuse'; reason: string };

/**
 * The one admission of a restart's continuation, for a conversation the
 * handoff carries (`RestartHandoff.resume`) and for a subagent it cut
 * (`delegation/restart.ts`). Only a usage limit resume's, or a continuation of
 * one, meets the guards the planner's resume meets when it goes
 * (`ResumePlanner`): automatic resume turned off or a team the user paused
 * refuses it, and so does an account gone or signed out, which no other
 * account stands in for; a start of the user's still preparing goes first; a
 * selection other than the one it ran must have room, read as a switch reads
 * it; and a parent on another machine confirms it last, after that read, for
 * its current assignment, Stops and selection. The read and that answer hold
 * only while the selection, its account's readings and its route stay as they
 * were (`LimitResumes.snapshot`), checked once the read landed and again once
 * the answer did: otherwise both go, and the room is read and the parent
 * asked again, the room of the selection the cut ran included. The
 * continuation runs the model that check confirmed, its history's images
 * checked on it. Each guard is checked again whenever the caller runs after a
 * wait; a Stop committed here after the parent's answer still refuses it.
 */
export class HandoffAdmission {
  readonly #checks = new Map<TurnId, Check>();
  /** Cuts on the selection they ran whose check went stale: their room is read, not taken from the cut. */
  readonly #stale = new Set<TurnId>();
  readonly #core: Core;
  readonly #threads: ThreadStore;

  constructor(core: Core, threads: ThreadStore) {
    this.#core = core; this.#threads = threads;
  }

  /** `build`: the continuation's input, built only when it may start. `wake`: runs the caller again once a wait ended. */
  decide(cut: Turn, thread: ThreadSummary, build: () => TurnInput, wake: () => void): HandoffDecision {
    // A Stop committed with its result policy (`stageChildStop`) decides, even when clearing the cut failed after it.
    if (this.#core.journal.stopRequested(cut.id)) return this.#refuse(cut, 'the subagent was stopped');
    if (!this.quotaOrigin(cut)) return { kind: 'start', input: build(), options: {} };
    if (this.#core.settings.get().autoResumeLimitedThreads === false) return this.#refuse(cut, 'automatic resume was turned off');
    // A subagent's, as the planner's resume (`ResumePlanner`): its team, or the machine its parent runs on, must still let it work, before any read or question.
    if ((thread.parentThreadId || this.#core.delegation.remote.parentOf(thread.id)) && !childMayRetry(this.#core, thread)) return this.#refuse(cut, 'the subagent team no longer accepts work');
    const paused = userPausedTeam(this.#core, thread.id);
    if (paused !== null) return this.#refuse(cut, paused);
    // Checked here: the start never moves the thread to another account (`stayOnAccount`), whose room nobody read.
    if (!ownAccountUsable(this.#core, thread)) return this.#refuse(cut, ACCOUNT_UNAVAILABLE);
    if (this.#core.composer.hasPendingSend(thread.id)) return this.#refuse(cut, 'the user sent a new prompt');
    // The user's prompt goes first if it is admitted. Refused, it leaves the continuation to go, asked and read again.
    if (this.#threads.resumes.awaitStart(thread.id, `handoff:${cut.id}`, wake)) {
      this.#checks.delete(cut.id);
      return { kind: 'wait' };
    }
    const room = this.#room(cut, thread, wake);
    if (room === undefined) return { kind: 'wait' };
    if (room === null) return this.#refuse(cut, LIMIT_SWITCH_NO_QUOTA);
    // Asked last, for the check that read: a Stop or a change of the parent's during the read still refuses it.
    const link = this.#core.delegation.remote.parentOf(thread.id);
    const allowed = link === undefined ? true : this.#confirmed(cut, thread, link, wake);
    if (allowed === undefined) return { kind: 'wait' };
    if (!allowed) return this.#refuse(cut, PARENT_REFUSED_RESUME);
    const input = build();
    // Refused before any receipt, as without room: the caller ends the cut turn the same way.
    try { this.#threads.resumes.historyImagesFit(room.model === undefined ? thread : { ...thread, model: room.model }, input.attachments ?? []); }
    catch (error) { return this.#refuse(cut, messageOf(error)); }
    this.#forget(cut);
    // Checked or read on the route it goes by now: that one is recorded with it.
    const quotaRoute = this.#threads.limitResumes.routeOf(thread.providerId, thread.accountId, room.model ?? thread.model);
    return { kind: 'start', input, options: { ...room, quotaResume: true, quotaRoute } };
  }

  /**
   * A usage limit resume, or a restart's continuation of one. Turns from
   * before `quotaResume` was recorded are known by the model their check
   * confirmed or their request receipt, back through earlier restarts.
   */
  quotaOrigin(turn: Turn, depth = 0): boolean {
    const execution = turn.execution;
    if (execution?.operation !== 'resume') return false;
    if (execution.quotaResume === true || execution.effectiveModel !== undefined) return true;
    const receipts = this.#core.journal.db.query('SELECT request_id FROM turn_requests WHERE thread_id = ? AND turn_id = ?')
      .all(turn.threadId, turn.id) as { request_id: string }[];
    return receipts.some(({ request_id: id }) => {
      if (id.startsWith(LIMIT_RESUME_REQUEST)) return true;
      if (!id.startsWith(RESTART_REQUEST) || depth >= ORIGIN_DEPTH) return false;
      const source = this.#core.journal.getTurn(id.slice(RESTART_REQUEST.length));
      return source !== null && source.threadId === turn.threadId && this.quotaOrigin(source, depth + 1);
    });
  }

  #refuse(cut: Turn, reason: string): HandoffDecision {
    this.#forget(cut);
    return { kind: 'refuse', reason };
  }

  #forget(cut: Turn): void {
    this.#checks.delete(cut.id);
    this.#stale.delete(cut.id);
  }

  /**
   * The answer of a parent on another machine (`confirmQuotaResume`), asked
   * once the room was read, for that check, this child's assignment and the
   * Stops applied here: undefined while it is asked. An answer given for
   * another assignment or Stops is asked again. A parent away drops the check,
   * its room too: after `maxStepMs`, the room is read and the parent asked
   * again, so no reading outlives its absence.
   */
  #confirmed(cut: Turn, thread: ThreadSummary, link: ParentLink, wake: () => void): boolean | undefined {
    const check = this.#checks.get(cut.id)!;
    const key = quotaResumeAssignment(link);
    if (check.confirmation?.key === key) return check.confirmation.allowed;
    const asking: Confirmation = { key, allowed: undefined };
    check.confirmation = asking;
    const current = () => this.#checks.get(cut.id) === check && check.confirmation === asking && !this.#core.stopping && !this.#core.journal.isClosed();
    void confirmQuotaResume(this.#core, link, thread.id).then(allowed => {
      if (!current()) return;
      if (allowed !== null) { asking.allowed = allowed; wake(); return; }
      setTimeout(() => {
        if (!current()) return;
        // Read again even on an unchanged selection: the room read before the absence may be spent.
        this.#stale.add(cut.id);
        this.#checks.delete(cut.id);
        wake();
      }, RESUME_TIMING.limit.maxStepMs).unref?.();
    });
    return undefined;
  }

  /**
   * What the continuation runs on, for the current snapshot (`LimitResumes.snapshot`).
   * On the selection the cut turn ran, the model its check confirmed. On
   * another, what that one's check confirms (`LimitResumes.roomOn`): undefined
   * while it reads, null without room. A check taken under another snapshot,
   * the parent's answer with it, is dropped and the room read, even on the
   * selection the cut ran: its account may have signed in again. A reset basis has
   * no reading to lose and stands on its own route (`sameRoute`).
   */
  #room(cut: Turn, thread: ThreadSummary, wake: () => void): Room | null | undefined {
    const limits = this.#threads.limitResumes;
    const snapshot = limits.snapshot(thread);
    const check = this.#checks.get(cut.id);
    if (check?.snapshot === snapshot) return check.room;
    if (check !== undefined && check.room?.quotaBasis !== 'reset') this.#stale.add(cut.id);
    const execution = cut.execution!;
    const same = execution.providerId === thread.providerId && execution.accountId === thread.accountId && execution.model === thread.model;
    // On another route, or one an older core did not record and a gateway may have changed, the room is read.
    if (!this.#stale.has(cut.id) && same && limits.sameRoute(execution.providerId, execution.accountId, execution.effectiveModel ?? execution.model, execution.quotaRoute)) {
      // Unread, the room is the cut's: a reset basis goes on with it.
      const room: Room = { ...(execution.effectiveModel === undefined ? {} : { model: execution.effectiveModel }), ...(limits.resetBasis(cut) ? { quotaBasis: 'reset' as const } : {}) };
      this.#checks.set(cut.id, { snapshot, room });
      return room;
    }
    const reading: Check = { snapshot, room: undefined };
    this.#checks.set(cut.id, reading);
    void limits.roomOn(thread).catch(() => null).then(room => {
      if (this.#checks.get(cut.id) !== reading || this.#core.stopping || this.#core.journal.isClosed()) return;
      reading.room = room;
      wake();
    });
    return undefined;
  }
}
