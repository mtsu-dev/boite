import type { Message, ThreadId, TurnId } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { TurnHandle } from '../drivers/types.ts';
import { journalLocked, messageOf } from '../errors.ts';
import { isAgentHeld } from '../agents/runtime.ts';
import type { ThreadStore } from '../threads.ts';
import { MemoryNotices } from './memory-notices.ts';
import { newId } from '../ids.ts';
import { withLoad } from './records.ts';

const ANSWERS = 'deferred-answers:';
type SavedAnswers = { held: string[]; consumed?: string; idleTurn?: string | null };

/**
 * What reaches an agent outside a prompt the user typed: answers to
 * asynchronous questions, steered in or held for the next turn, and the
 * turns an agent opens by itself when background work finishes.
 */
export class DeferredInput {
  readonly memory: MemoryNotices;
  /**
   * Answers to asynchronous questions that could not reach the agent yet: a
   * turn was running with no way to steer it, or queued. They go out together
   * as the next prompt once that turn finished.
   */
  readonly deferredAnswers = new Map<ThreadId, string[]>();
  /**
   * Held text already written into the journal, waiting for the prompt that
   * carries it. It leaves `deferredAnswers` so a stopped start cannot journal
   * the same answer again, and so the pending bubble does not sit beside it.
   */
  readonly consumed = new Map<ThreadId, string>();
  /** A driver asked for a background turn while the thread's last turn was still closing. */
  readonly pendingWakes = new Map<ThreadId, string>();
  /** The last turn each agent opened by itself, until its first attempt takes what the agent wrote. */
  readonly ownTurns = new Map<ThreadId, TurnId>();
  /** What background work wrote while a persistent agent was held (paused, out of budget): one turn once it may run. */
  readonly #heldWakes = new Map<ThreadId, string[]>();
  readonly #flushing = new Map<ThreadId, boolean>();
  readonly #uncertain = new WeakSet<TurnHandle>();

  readonly #core: Core;
  readonly #threads: ThreadStore;

  constructor(core: Core, threads: ThreadStore) {
    this.#core = core;
    this.#threads = threads;
    this.memory = new MemoryNotices(core, threads);
    const rows = core.journal.db.query('SELECT key FROM settings WHERE key >= ? AND key < ?').all(ANSWERS, 'deferred-answers;') as { key: string }[];
    for (const { key } of rows) {
      const threadId = key.slice(ANSWERS.length);
      const saved = core.journal.getSetting(key) as SavedAnswers;
      if (saved.held.length) this.deferredAnswers.set(threadId, saved.held);
      if (saved.consumed) this.consumed.set(threadId, saved.consumed);
    }
  }

  /** Part of the commit that answers the card, before any attempt at native input. */
  saveAnswer(threadId: ThreadId, text: string): void {
    const idleTurn = this.#threads.isBusy(threadId) || this.#threads.runner.steering.has(threadId)
      ? undefined : this.#core.journal.lastTurn(threadId)?.id ?? null;
    this.#save(threadId, [...(this.deferredAnswers.get(threadId) ?? []), text], this.consumed.get(threadId), idleTurn);
  }

  #save(threadId: ThreadId, held: string[], consumed = this.consumed.get(threadId), idleTurn?: string | null): void {
    const journal = this.#core.journal;
    if (held.length || consumed) journal.setSetting(ANSWERS + threadId, { held, consumed, idleTurn } satisfies SavedAnswers);
    else journal.deleteSetting(ANSWERS + threadId);
  }

  /** Retry an idle card's dispatch or the flush after a successful turn. */
  recoverAnswers(): void {
    const journal = this.#core.journal;
    // A refused admission puts its answer back for the next prompt.
    for (const threadId of [...this.deferredAnswers.keys()]) {
      const saved = journal.getSetting(ANSWERS + threadId) as SavedAnswers | undefined;
      const last = journal.lastTurn(threadId);
      if (saved && (last?.status === 'done' || saved.idleTurn === (last?.id ?? null))) this.flushDeferred(threadId);
    }
  }

  /**
   * An asynchronous answer on its way to the agent: steered into the running
   * turn when the driver can, held while a turn is busy and cannot take it, or
   * sent as a prompt of its own when the thread is idle.
   */
  deliverAnswer(threadId: ThreadId, text: string): void {
    this.#defer(threadId, text);
    void this.flushRunning(threadId);
    if (!this.#threads.runner.handles.has(threadId)) this.flushDeferred(threadId);
  }

  /** Drain answers and memory notices after any owner releases native steering. */
  async flushRunning(threadId: ThreadId): Promise<void> {
    if (this.#core.stopping) return;
    if (this.#flushing.has(threadId)) {
      this.#flushing.set(threadId, true);
      return;
    }
    if (this.#threads.runner.steering.has(threadId)) return;
    this.#flushing.set(threadId, true);
    try {
      while (this.#flushing.get(threadId) && !this.#core.stopping) {
        this.#flushing.set(threadId, false);
        if (this.deferredAnswers.get(threadId)?.length) await this.#steerAnswers(threadId);
        await this.memory.flushRunning(threadId);
      }
    } finally {
      this.#flushing.delete(threadId);
    }
  }

  async #steerAnswers(threadId: ThreadId): Promise<void> {
    const core = this.#core;
    const answers = this.deferredAnswers;
    const runner = this.#threads.runner;
    const handle = runner.handles.get(threadId);
    // Answers are user input; Claude keeps system coordination on a separate tool hook.
    const submit = handle?.steerUser?.bind(handle) ?? handle?.steer?.bind(handle);
    if (!handle || !submit || this.#uncertain.has(handle) || runner.steering.has(threadId) || !answers.get(threadId)?.length) return;
    const turn = core.journal.runningTurn(threadId);
    if (turn?.execution?.operation === 'compact' || turn?.execution?.operation === 'keepalive') return;
    const turnId = turn?.id;
    const steering = runner.beginSteering(threadId, handle);
    if (!steering) return;
    let recorded = false;
    try {
      while (!core.stopping && runner.handles.get(threadId) === handle) {
        const text = answers.get(threadId)?.[0];
        if (text === undefined) break;
        recorded = false;
        const accepted = () => {
          if (recorded || core.stopping || steering.signal.aborted) return;
          const current = answers.get(threadId);
          if (current?.[0] !== text) return;
          const held = current.slice(1);
          if (turnId) runner.answerAfter.set(turnId, this.#recordAnswer(threadId, turnId, text, Date.now(), () => this.#save(threadId, held)));
          else this.#save(threadId, held);
          if (held.length) answers.set(threadId, held);
          if (!held.length) answers.delete(threadId);
          recorded = true;
          this.#changed(threadId);
        };
        if (await steering.send(submit, text, undefined, accepted)) accepted();
        if (!recorded) break;
      }
    } catch (error) {
      // A transport may have sent the text before it lost the acknowledgement.
      if (!recorded) this.#uncertain.add(handle);
      if (!core.stopping && !steering.signal.aborted) core.log('warn', `thread ${threadId}: steering an async answer failed, it waits for the next turn: ${messageOf(error)}`);
    } finally {
      steering.release();
      // A late rejection must not undo Stop or retry a failed turn.
      if (!core.stopping && !runner.handles.has(threadId) && turnId && core.journal.getTurn(turnId)?.status === 'done') this.flushDeferred(threadId);
    }
  }

  #defer(threadId: ThreadId, text: string): void {
    this.deferredAnswers.set(threadId, [...(this.deferredAnswers.get(threadId) ?? []), text]);
    this.#changed(threadId);
  }

  #changed(threadId: ThreadId): void {
    const thread = this.#core.journal.getThread(threadId);
    if (thread) this.#core.bus.emit('thread.updated', withLoad(this.#core, thread));
  }

  #recordAnswer(threadId: ThreadId, turnId: string, text: string, createdAt: number, consume: () => void): number {
    const core = this.#core;
    const message: Message = { id: newId('msg_'), threadId, turnId, role: 'user', state: 'complete', createdAt, parts: [{ type: 'text', text }] };
    core.bus.afterCommit(() => core.journal.append({ type: 'message.started', threadId, version: 1, payload: message }, () => {
      core.journal.putMessage(message);
      consume();
      // An answer that joins a running turn is his next message, as it is when it starts a turn: a pause the core
      // applied ends in the same commit, or a lock met between the two would have the recorded answer sent again.
      core.coordination.resumeForUser(threadId);
    }));
    core.bus.emit('message.started', message);
    core.bus.emit('message.completed', { threadId, messageId: message.id, state: 'complete' });
    return createdAt;
  }

  /** Journal held answers before the manual prompt that will carry them. */
  recordHeldBeforePrompt(threadId: ThreadId, turnId: string, promptAt: number): void {
    if (this.#threads.runner.steering.has(threadId)) return;
    const held = this.deferredAnswers.get(threadId);
    if (!held?.length) return;
    const text = held.join('\n\n');
    const previous = this.consumed.get(threadId);
    const consumed = previous ? `${previous}\n\n${text}` : text;
    this.#recordAnswer(threadId, turnId, text, promptAt - 1, () => this.#save(threadId, [], consumed));
    this.#core.bus.whenCommitted(() => {
      this.deferredAnswers.delete(threadId);
      this.consumed.set(threadId, consumed);
      this.#changed(threadId);
    });
  }

  /** The held answers as one prompt, when the thread can take one. */
  flushDeferred(threadId: ThreadId): void {
    if (this.#core.stopping) return;
    const answers = this.deferredAnswers;
    const held = answers.get(threadId);
    const thread = this.#core.journal.getThread(threadId);
    if (held === undefined || thread === null || thread.archived) return;
    if (this.#threads.isBusy(threadId) || this.#threads.runner.steering.has(threadId)) return;
    answers.delete(threadId);
    let admitted = false;
    try {
      this.#threads.startTurn(threadId, held.join('\n\n'), undefined, { persistAdmission: () => {
        this.#save(threadId, []);
        return () => { admitted = true; };
      } });
    } catch (error) {
      if (admitted) this.#core.log('warn', `thread ${threadId}: async answers were journaled but turn startup failed: ${messageOf(error)}`);
      else {
        // Kept for the next prompt the user sends, which carries them first.
        answers.set(threadId, held);
        this.#core.log('warn', `thread ${threadId}: async answers wait for the next prompt: ${messageOf(error)}`);
      }
    }
    this.#changed(threadId);
  }

  /**
   * The held answers for the running turn to read at a tool boundary. While
   * native input is unavailable, PostToolUse supplies the answer so it does
   * not wait for the turn to end.
   */
  takeForRunningTurn(threadId: ThreadId): string | null {
    const memory = this.memory.take(threadId);
    if (memory) return memory;
    // A native steer already owns delivery until its acknowledgement arrives.
    if (this.#threads.runner.steering.has(threadId)) return null;
    const held = this.deferredAnswers.get(threadId);
    if (held === undefined) return null;
    const turnId = this.#core.journal.runningTurn(threadId)?.id;
    if (!turnId) return null;
    this.#threads.runner.answerAfter.set(turnId, this.#recordAnswer(threadId, turnId, held.join('\n\n'), Date.now(), () => this.#save(threadId, [])));
    this.deferredAnswers.delete(threadId);
    this.#changed(threadId);
    return `The user answered while you were working:\n\n${held.join('\n\n')}`;
  }

  /** What was held and never sent: it goes in front of the next prompt. */
  takeDeferred(threadId: ThreadId): string {
    if (this.#threads.runner.steering.has(threadId)) return '';
    const consumed = this.consumed.get(threadId);
    const held = this.deferredAnswers.get(threadId);
    const turnId = this.#core.journal.runningTurn(threadId)?.id;
    const clear = () => this.#core.journal.deleteSetting(ANSWERS + threadId);
    if (held?.length && turnId) this.#recordAnswer(threadId, turnId, held.join('\n\n'), Date.now(), clear);
    else if (consumed || held) clear();
    this.consumed.delete(threadId);
    if (held !== undefined) {
      this.deferredAnswers.delete(threadId);
      this.#changed(threadId);
    }
    const text = [consumed, held?.length ? held.join('\n\n') : undefined].filter((part): part is string => part !== undefined && part.length > 0).join('\n\n');
    return text.length > 0 ? `${text}\n\n` : '';
  }

  /** Whether the agent opened this turn by itself. True once: a later attempt has its prompt to send. */
  takeOwnTurn(threadId: ThreadId, turnId: TurnId): boolean {
    return this.ownTurns.get(threadId) === turnId && this.ownTurns.delete(threadId);
  }

  /** Opens the turn a busy thread or a held journal lock put off. A prompt accepted meanwhile took its output and left nothing here. */
  wakePending(threadId: ThreadId): void {
    this.#core.journal.unattended.run('background wake', () => {
      const text = this.pendingWakes.get(threadId);
      if (text === undefined) return;
      this.pendingWakes.delete(threadId);
      this.wake(threadId, text);
    });
  }

  /**
   * The agent went on by itself once the turn ended: a background shell it
   * started finished. A turn opens for what it writes next; when the thread is
   * busy the running turn takes that output instead.
   */
  wake(threadId: ThreadId, text: string, display?: string): void {
    const thread = this.#core.journal.getThread(threadId);
    if (thread === null || thread.archived) return;
    if (this.#threads.isBusy(threadId)) {
      // The turn that ended is still being saved: open this one right after it.
      this.pendingWakes.set(threadId, text);
      return;
    }
    let admitted = false;
    try {
      this.#threads.startTurn(threadId, display === undefined ? text : { prompt: text, display }, { kind: 'background' }, { persistAdmission: turn => () => {
        admitted = true;
        this.ownTurns.set(threadId, turn.id);
      } });
    } catch (error) {
      // A held journal lock puts the turn off.
      if (journalLocked(error) && !admitted) {
        this.pendingWakes.set(threadId, text);
        this.wakePending(threadId);
        return;
      }
      if (isAgentHeld(error)) {
        this.#heldWakes.set(threadId, [...this.#heldWakes.get(threadId) ?? [], text]);
        this.#core.agentRuntime.whenAdmitted(threadId, 'background', () => {
          const held = this.#heldWakes.get(threadId) ?? [];
          this.#heldWakes.delete(threadId);
          if (held.length) this.wake(threadId, held.join('\n\n'));
        });
        return;
      }
      this.#core.log('warn', `thread ${threadId}: the agent resumed on its own but no turn could open: ${messageOf(error)}`);
    }
  }
}
