import type { Message, MessageId, MessageRole, ThreadId, ThreadProgress, ThreadSummary, Turn, TurnId } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { EmitSink } from '../drivers/types.ts';
import { newId } from '../ids.ts';
import { nextContext } from './agent-state.ts';
import { forgetBrainContext } from './brain-context.ts';
import { forgetCoordinationGuide } from './coordination-context.ts';
import { followNewSession } from '../agents/new-session.ts';

/**
 * What the agent is asked for in place of `/compact`. The user's own summary
 * instructions (`compactionSummary`) follow it.
 */
export const SUMMARY_PROMPT = `Boite is compacting this conversation. Your session ends after this answer: a new one starts from the summary you write now, followed by the messages that come after it. Do not call any tool and do not go on with the work.

Write a detailed summary of the conversation so far, complete enough that the new session can continue without the earlier messages:
1. The user's requests and intent, with every explicit instruction, constraint and preference, quoted where the wording matters.
2. Key technical concepts, decisions taken and why.
3. Files and code examined or changed, with their paths and the snippets the next steps need.
4. Errors met and how they were fixed, and what the user corrected.
5. What is done, what is left, the work in progress at this moment and the exact next step.

Answer with the summary only.`;

/** Said on the turn when the agent answered without a summary: nothing was compacted. */
export const NO_SUMMARY = 'The agent wrote no summary, so the conversation was not compacted.';

/** One part of the hidden answer: its text, or a tool call that ends what came before it. */
interface Entry { tool: boolean; text: string }

/** What a running compaction by summary collected, by turn. */
interface Collected { preTokens: number | null; entries: Entry[] }

/**
 * A finished compaction by summary, as the settlement takes it. `committed`:
 * the write that moved the thread to a fresh session committed. A failed
 * attempt is rolled back, and the turn may then settle another way (a Stop).
 */
export interface SummaryOutcome { summary: string; preTokens: number | null; committed?: true }

/**
 * Compaction for an agent with no compaction of its own, such as Antigravity,
 * which advertises no `/compact` over ACP. The compact turn asks the agent for
 * a summary instead (`SUMMARY_PROMPT`). The answer never shows: its text,
 * thinking and tool cards go to `sink`, which keeps the text, and the thread
 * shows the progress of a compaction. Once the turn settles done, the turn
 * gets the same divider as a native compaction, which holds the summary
 * (masked like any message) and is not drawn, and the thread moves to a fresh
 * session, which reads the summary and then the messages after the divider
 * (`continuationInput`). A fork copies the divider with its summary; a rewind
 * that removes it leaves the one before it in force. An answer without text compacts nothing and fails the
 * turn (`NO_SUMMARY`).
 */
export class SummaryCompaction {
  readonly #turns = new Map<TurnId, Collected>();

  constructor(private readonly core: Core) {}

  /**
   * Whether this thread's compact turn goes through a summary: an ACP agent
   * whose session listed its commands without `compact`. Until it lists them
   * (they are held in memory, so a restart forgets them) the core cannot tell
   * and refuses to compact (`ThreadStore.compactRefusal`).
   */
  bySummary(thread: Pick<ThreadSummary, 'id' | 'providerId'>): boolean {
    const commands = this.core.threads.agentState.commands.get(thread.id);
    return this.core.providers.get(thread.providerId)?.protocol === 'acp' && commands !== undefined
      && !commands.some(command => command.name === 'compact');
  }

  /** The prompt the agent gets, the user's summary instructions included. */
  prompt(instructions: string | null): string {
    return instructions ? `${SUMMARY_PROMPT}\n\nThe user's instructions for this summary:\n${instructions}` : SUMMARY_PROMPT;
  }

  /**
   * The emit sink of the compact turn `turnId`: assistant text is kept, not
   * written; thinking and tool cards are dropped. An error, a notice, a hook
   * or a permission card still reaches the thread, since the user must see a
   * failure and may have to answer a card. A context built again for the same
   * turn (a retry on a fresh session) starts collecting anew.
   */
  sink(real: EmitSink, turnId: TurnId, preTokens: number | null, progress: (phase: ThreadProgress['phase']) => void): EmitSink {
    const collected: Collected = { preTokens, entries: [] };
    this.#turns.set(turnId, collected);
    interface Hidden { role: MessageRole; slots: Map<number, Entry | null>; real: MessageId | null; shown: Map<number, number> }
    const messages = new Map<MessageId, Hidden>();
    return {
      startMessage: role => {
        const id = newId('msg_');
        messages.set(id, { role, slots: new Map(), real: null, shown: new Map() });
        return id;
      },
      delta: (messageId, partIndex, text) => {
        const entry = messages.get(messageId)?.slots.get(partIndex);
        if (entry && !entry.tool) entry.text += text;
        progress('compacting');
      },
      part: (messageId, partIndex, part) => {
        const message = messages.get(messageId);
        if (message === undefined) return;
        progress('compacting');
        if (part.type === 'error' || part.type === 'notice' || part.type === 'hook' || part.type === 'permission') {
          message.real ??= real.startMessage('assistant');
          let index = message.shown.get(partIndex);
          if (index === undefined) { index = message.shown.size; message.shown.set(partIndex, index); }
          real.part(message.real, index, part);
          return;
        }
        if (message.role !== 'assistant' || (part.type !== 'text' && part.type !== 'tool')) {
          message.slots.set(partIndex, message.slots.get(partIndex) ?? null);
          return;
        }
        let entry = message.slots.get(partIndex);
        if (entry === undefined || entry === null) {
          entry = { tool: part.type === 'tool', text: '' };
          message.slots.set(partIndex, entry);
          collected.entries.push(entry);
        }
        if (part.type === 'text') entry.text = part.text;
      },
      patchTool: () => {},
      complete: (messageId, state) => {
        const shown = messages.get(messageId)?.real;
        if (shown) real.complete(shown, state);
      },
    };
  }

  /**
   * What the compact turn `turnId` collected, once its driver returned, or
   * null when it was no compaction by summary. The summary is the text after
   * the last tool call, so a preamble before a call stays out.
   */
  take(turnId: TurnId): { summary: string; preTokens: number | null } | null {
    const collected = this.#turns.get(turnId);
    if (collected === undefined) return null;
    this.#turns.delete(turnId);
    const last = collected.entries.findLastIndex(entry => entry.tool);
    const summary = collected.entries.slice(last + 1).map(entry => entry.text.trim()).filter(Boolean).join('\n\n');
    return { summary, preTokens: collected.preTokens };
  }

  /**
   * In the transaction that settles the done compact turn `finished`, on the
   * session it ran on: its divider with the summary, and `current` moved to a
   * fresh session with a pending meter, as a native compaction leaves it.
   * Nothing of the old session may come back: not a session another account
   * left, a background copy's tail or a context block it read. Queued turns
   * follow the new session. All of it is written in that transaction; what
   * lives outside it waits for `applied`.
   */
  stage(finished: Turn, current: ThreadSummary, outcome: SummaryOutcome): ThreadSummary {
    const core = this.core;
    const threadId = current.id;
    const summary = core.secrets.mask(threadId, outcome.summary);
    const message: Message = {
      id: newId('msg_'), threadId, turnId: finished.id, role: 'assistant',
      parts: [{ type: 'compaction', trigger: finished.execution?.automatic ? 'auto' : 'manual', preTokens: outcome.preTokens, postTokens: null, summary }],
      state: 'complete', createdAt: Date.now(),
    };
    core.journal.append({ type: 'thread.compactedBySummary', threadId, version: 1, payload: { messageId: message.id, turnId: finished.id, chars: summary.length } }, () => {
      core.journal.putMessage(message);
      for (const prefix of ['account-sessions:', 'compaction-tail:', 'agents:context:']) core.journal.deleteSetting(`${prefix}${threadId}`);
    });
    forgetBrainContext(core, threadId);
    core.bus.emit('message.started', message);
    core.bus.emit('message.completed', { threadId, messageId: message.id, state: 'complete' });
    const generation = (current.sessionGeneration ?? 0) + 1;
    followNewSession(core, threadId, generation);
    core.bus.whenCommitted(() => { outcome.committed = true; });
    const pending = nextContext(current.context, { tokens: 0, window: null, pending: true, ...(outcome.preTokens !== null ? { before: outcome.preTokens } : {}) });
    return { ...current, sessionId: null, sessionResumeAt: null, sessionGeneration: generation, promptCache: null, context: pending ?? current.context };
  }

  /**
   * After the settlement, when the write `stage` made committed: the warm
   * process, the coordination guide it was sent and the plans made for the
   * old session go.
   */
  applied(threadId: ThreadId, outcome: SummaryOutcome): void {
    if (!outcome.committed) return;
    forgetCoordinationGuide(this.core, threadId);
    this.core.threads.autoCompact.cancel(threadId);
    this.core.threads.cacheKeepalive.cancel(threadId);
    this.core.threads.releaseAgent(threadId);
    this.core.log('info', `thread ${threadId}: compacted by summary, the next turn starts a fresh session`, { source: 'threads', threadId });
  }
}
