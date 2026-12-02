import { LIMIT_SWITCH_NO_QUOTA, type ThreadSummary, type Turn, type TurnId } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { ThreadStore } from '../threads.ts';
import { LIMIT_RESUME_REQUEST, userPausedTeam } from './resume.ts';
import type { StartTurnOptions, TurnInput } from './turn-origin.ts';

/** What the request id of a restart's continuation starts with, the turn the restart cut after it. */
export const RESTART_REQUEST = 'restart_';

/** How many restarts back an older continuation is followed to the quota resume it continues. */
const ORIGIN_DEPTH = 16;

/** `room`: undefined while the read runs, null when it found none. */
interface RoomRead { key: string; room: { model?: string } | null | undefined }

/**
 * Whether a restart's continuation of a cut turn goes now: `start` with its
 * input and options, `wait` until `wake` runs, or `refuse` for good.
 */
export type HandoffDecision =
  | { kind: 'start'; input: TurnInput; options: Pick<StartTurnOptions, 'model' | 'quotaResume'> }
  | { kind: 'wait' }
  | { kind: 'refuse'; reason: string };

/**
 * The one admission of a restart's continuation, for a conversation the
 * handoff carries (`RestartHandoff.resume`) and for a subagent it cut
 * (`delegation/restart.ts`). Only a usage limit resume's, or a continuation of
 * one, meets the guards the planner's resume meets when it goes
 * (`ResumePlanner`): a team the user paused refuses it, a start of the user's
 * still preparing goes first, and a selection other than the one it ran must
 * have room, read as a switch reads it, before the continuation runs the
 * model that check confirmed, its history's images checked on it. Each guard
 * is asked again whenever the caller runs after a wait, so nothing polls.
 */
export class HandoffAdmission {
  readonly #reads = new Map<TurnId, RoomRead>();
  readonly #core: Core;
  readonly #threads: ThreadStore;

  constructor(core: Core, threads: ThreadStore) {
    this.#core = core; this.#threads = threads;
  }

  /** `build`: the continuation's input, built only when it may start. `wake`: runs the caller again once a wait ended. */
  decide(cut: Turn, thread: ThreadSummary, build: () => TurnInput, wake: () => void): HandoffDecision {
    if (!this.quotaOrigin(cut)) return { kind: 'start', input: build(), options: {} };
    const paused = userPausedTeam(this.#core, thread.id);
    if (paused !== null) return this.#refuse(cut, paused);
    if (this.#core.composer.hasPendingSend(thread.id)) return this.#refuse(cut, 'the user sent a new prompt');
    // The user's prompt goes first if it is admitted. Refused, it leaves the continuation to go, its quota read again.
    if (this.#threads.resumes.awaitStart(thread.id, `handoff:${cut.id}`, wake)) {
      this.#reads.delete(cut.id);
      return { kind: 'wait' };
    }
    const room = this.#room(cut, thread, wake);
    if (room === undefined) return { kind: 'wait' };
    if (room === null) return this.#refuse(cut, LIMIT_SWITCH_NO_QUOTA);
    const input = build();
    this.#threads.resumes.historyImagesFit(room.model === undefined ? thread : { ...thread, model: room.model }, input.attachments ?? []);
    return { kind: 'start', input, options: { ...room, quotaResume: true } };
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
    this.#reads.delete(cut.id);
    return { kind: 'refuse', reason };
  }

  /**
   * What the continuation runs on. On the selection the cut turn ran, the
   * model its check confirmed. On another, what that one's check confirms
   * (`LimitResumes.roomOn`): undefined while it reads, null without room. A
   * read the selection changed under is read again.
   */
  #room(cut: Turn, thread: ThreadSummary, wake: () => void): { model?: string } | null | undefined {
    const execution = cut.execution!;
    if (execution.providerId === thread.providerId && execution.accountId === thread.accountId && execution.model === thread.model) {
      return execution.effectiveModel === undefined ? {} : { model: execution.effectiveModel };
    }
    const key = JSON.stringify([thread.providerId, thread.accountId, thread.model, thread.selectionVersion ?? 0]);
    const read = this.#reads.get(cut.id);
    if (read?.key === key) {
      if (read.room === undefined) return undefined;
      this.#reads.delete(cut.id);
      return read.room;
    }
    const reading: RoomRead = { key, room: undefined };
    this.#reads.set(cut.id, reading);
    void this.#threads.limitResumes.roomOn(thread).catch(() => null).then(room => {
      if (this.#reads.get(cut.id) !== reading || this.#core.stopping || this.#core.journal.isClosed()) return;
      reading.room = room;
      wake();
    });
    return undefined;
  }
}
