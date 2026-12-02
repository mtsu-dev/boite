import type { SDKMessage } from '@anthropic-ai/claude-agent-sdk';
import { contentBlocks } from './mapping.ts';

/** An entry of the chain, and whether it is a tool result. */
export type ChainEntry = readonly [uuid: string | null, isResult: boolean];

/**
 * The main chain a turn reads on its session: the last entry the CLI wrote,
 * the tool calls a result entry answered, and the waits for the next entry.
 */
export class Chain {
  /**
   * The uuid of the last main-chain entry the CLI wrote for this turn: an
   * assistant message, a tool result, a compaction boundary. What a later
   * rewind or fork resumes at (`resumeSessionAt`).
   */
  #last: string | null = null;
  /** The last entry is a tool result: a step boundary, with no tool in flight. */
  #isResult = false;
  /** The last entry before the frame the turn reads now. */
  #before: ChainEntry = [null, false];
  /** The tool calls whose result entry the turn read on its current session. */
  readonly #answered = new Set<string>();
  #waiters: (() => void)[] = [];

  get last(): string | null { return this.#last; }
  get before(): ChainEntry { return this.#before; }
  get current(): ChainEntry { return [this.#last, this.#isResult]; }

  /** The last entry is a tool result, and the turn read one for each call of `toolIds`. */
  atResult(toolIds: readonly string[] | null): boolean {
    return this.#last !== null && this.#isResult && (toolIds === null || toolIds.every(id => this.#answered.has(id)));
  }

  answered(toolId: string): boolean { return this.#answered.has(toolId); }

  answer(toolId: string): void { this.#answered.add(toolId); }

  /** Only what the transcript chains: a streamed delta, a result or an init is no entry of it. */
  note(message: SDKMessage): void {
    const chained = message.type === 'assistant' || message.type === 'user' || (message.type === 'system' && message.subtype === 'compact_boundary');
    const uuid = (message as { uuid?: unknown }).uuid;
    this.#before = [this.#last, this.#isResult];
    if (!chained || typeof uuid !== 'string' || uuid.length === 0) return;
    this.#last = uuid;
    this.#isResult = message.type === 'user'
      && contentBlocks((message.message as { content?: unknown } | undefined)?.content).some(block => block.type === 'tool_result');
    for (const wake of this.#waiters.splice(0)) wake();
  }

  /** What the turn read since `entry` copied entries the chain already held before it: the chain stands there. */
  restore(entry: ChainEntry): void {
    [this.#last, this.#isResult] = entry;
  }

  /** Another session: the turn read nothing of it yet. */
  clear(): void {
    this.#last = null;
    this.#isResult = false;
    this.#answered.clear();
  }

  /** Resolves at the next chain entry the turn reads, or after `ms`. */
  next(ms: number): Promise<void> {
    return new Promise((resolve) => {
      const wake = (): void => { clearTimeout(timer); resolve(); };
      // A wait that ends on its timer leaves the queue, so no later entry wakes it.
      const timer = setTimeout(() => { this.#waiters = this.#waiters.filter(waiter => waiter !== wake); resolve(); }, Math.max(0, ms));
      this.#waiters.push(wake);
    });
  }
}
