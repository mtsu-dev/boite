import type { SDKAssistantMessage, SDKMessage, SDKResultMessage } from '@anthropic-ai/claude-agent-sdk';
import type { AgentTotals, MessagePart, ToolDocument, ToolStatus, Usage } from '@boite/contracts';
import type { PromptCacheLife, StepBoundary, StepDecision, ToolPatch, TurnContext, TurnRefusal, TurnResult } from '../types.ts';
import { TurnParts } from '../turn-parts.ts';
import { sumUsage } from '../../usage.ts';
import { parseUsageLimitReset } from '../usage-limit.ts';
import {
  agentTotalsOf,
  accountVendor,
  apiErrorReason,
  apiErrorStatusOf,
  apiRefusal,
  cacheLifeOf,
  commandsOf,
  contentBlocks,
  contextWindowOf,
  editDocuments,
  errorSentence,
  FORBIDDEN,
  forbiddenReason,
  mapUsage,
  NOTHING_HELD,
  RejectedWindows,
  subagentOf,
  toolResultOf,
} from './mapping.ts';
import type { HeldUsage, StreamEvent } from './mapping.ts';
import { Chain } from './chain.ts';
import type { ChainEntry } from './chain.ts';
import { ContextUsage } from './context-usage.ts';
import { CONTEXT_FULL, contextFullReason } from './context-full.ts';
import { hookEndPart } from './hooks.ts';
import { noticePart, sessionFallbackModel } from './notices.ts';
import { PROMPT_EFFORT } from './config.ts';
import type { ClaudeSession } from './session.ts';
import { claudeProgress } from './progress.ts';
import { type BlockEntry, type ToolEntry, writesProgressAsThinking } from './turn-entries.ts';
import { spliceClaudeTail } from './splice.ts';

/** What the CLI answers a `resume` whose transcript is gone (CLI 2.1.282, probed offline). */
const MISSING_SESSION = /^No conversation found with session ID: /;

/** The maximum number of consumed prompt UUIDs a Claude SDK result carries. */
const RESULT_PROMPT_IDS_LIMIT = 64;

function resultPromptIds(result: SDKResultMessage): string[] {
  return result.user_message_uuids ?? (result.user_message_uuid === undefined ? [] : [result.user_message_uuid]);
}

type UserMessage = Extract<SDKMessage, { type: 'user' }>;

/** One turn: what it wrote, what it cost, and the promise the scheduler waits on. */
export class ClaudeTurn extends TurnParts {
  /** The key from `message_start`, shared by its delta and snapshots. Empty before a start or after a reset. */
  #apiMessageId = '';
  #anonymousStarts = 0;
  /** The ID that message has: its start's, else the first a snapshot gave while it was open or stopped. */
  #streamId: string | null = null;
  /**
   * Where that message stands: `open` until its `message_stop`, a tool result
   * it ran meanwhile included; `stopped` after, when a late snapshot without
   * an ID is still its own; `passed` once a user frame follows the stop, when
   * only a snapshot carrying one of its streamed tool calls is.
   */
  #stream: 'open' | 'stopped' | 'passed' = 'passed';
  /**
   * A named snapshot with no tool call after that message passed with no ID: its own message, unless a
   * snapshot with its ID and a streamed call claims it as a late block. The readings before it, what it
   * carried and the results of the stream's calls after it, and the chain entry the claim stands at.
   */
  #detour: { id: string; entry: ChainEntry; undo: () => void; snapshots: [unknown, unknown][]; results: [string, number][] } | null = null;
  /** Parts of the current API attempt, until a message_delta confirms its completion. */
  #attemptStart: number | null = null;
  /** Parts of each API message a refusal stopped, `end` set once another starts, until a fallback retracts them. */
  #refused: { start: number; end: number | null }[] = [];
  readonly #tools = new Map<string, ToolEntry>();
  readonly #textBlocks = new Map<number, number>();
  readonly #thinkingBlocks = new Map<number, number>();
  /** Block index to tool id, so an `input_json_delta` reaches the part its block opened. */
  readonly #toolBlocks = new Map<number, string>();
  /**
   * The text and thinking the deltas carried for the current API message, so
   * its `assistant` frame is not written twice. The CLI yields that frame before
   * the next `message_start`, which clears them.
   */
  #streamedText = '';
  #streamedThinking = '';
  /** The API message `streamedText` and `streamedThinking` belong to. */
  #streamedFor = '';
  /** The blocks of the API message `blocksOf` names, in order, and the streamed ones by block index. */
  #blocks: BlockEntry[] = [];
  #blocksOf = '';
  /** API messages the stream opened blocks of: their snapshots log nothing again. */
  readonly #streamedIds = new Set<string>();
  readonly #streamedBlocks = new Map<number, BlockEntry>();
  /** The model the API message being read came from, as its `message_start` said. */
  #apiModel: string | null = null;

  #sessionId: string | null;
  /** The main chain the turn read on its session: what a rewind, a fork or a step boundary resumes at. */
  readonly #chain = new Chain();
  readonly #pendingPromptIds = new Set<string>();
  /** The last measured request and what the CLI wrote since: the meter and the step estimate. */
  readonly #context = new ContextUsage();
  #awaitingReading: boolean;
  #window: number | null = null;
  /** A swap the core gave at a step boundary, until the session hands the turn over (`takeSwap`). */
  #swap: StepDecision['swap'] | null = null;
  /** What the turn used on the sessions it ran on before a swap. */
  #usageBefore: Usage | null = null;
  #usage: Usage | null = null;
  #costBefore: number | null = 0;
  /** The CLI's running token totals before this turn, null when unknown. */
  #heldBefore: HeldUsage | null = NOTHING_HELD;
  #restores: string | null = null;
  /** The CLI's running totals as its result for this turn left them. */
  #agentTotals: AgentTotals | null = null;
  /** The session generation the turn went on to with a swap, which its later totals belong to. */
  #swappedTo: number | null = null;
  /** The lifetime of the last cache write the main loop made in this turn. */
  #cacheLife: PromptCacheLife | null = null;
  /**
   * When the main loop's last API message started: its `message_start`, or the
   * first snapshot of a message that streamed nothing. A little after the
   * request left, by the time to the first token (`TurnResult.cacheAt`).
   */
  #requestAt: number | null = null;
  /** An `authentication_failed` frame waiting for the result that says whether it was a 401 or a 403. */
  #authFrame: { content: unknown } | null = null;
  #status: TurnResult['status'] = 'done';
  #error: string | null = null;
  /** Availability refusal the API error named: `overloaded` or a spent subscription window. */
  #refusal: TurnRefusal | undefined;
  /** The CLI gave up compacting: what every request carries fills the limit (`TurnResult.contextFull`). */
  #contextFull = false;
  /** Rejected rate-limit windows reported by `rate_limit_event`, tracked per window type. */
  readonly #rejected = new RejectedWindows();
  /** The CLI refused to resume: the transcript this turn asked for is gone. */
  sessionLost = false;
  /** The session holding it right now: a stranded turn moves to another one. */
  session: ClaudeSession | null = null;

  constructor(ctx: TurnContext) {
    super(ctx);
    this.#sessionId = ctx.sessionId;
    this.#awaitingReading = ctx.thread.context?.pending === true;
  }

  /** `ultrathink` is not an option of the CLI: the word in the prompt is what asks for it. */
  promptText(): string {
    const text = this.ctx.prompt;
    // A keepalive keeps the word: another thinking budget would miss the cached messages.
    if (this.ctx.turn.execution?.operation === 'compact') return text;
    if (this.ctx.thread.effort !== PROMPT_EFFORT) return text;
    return text.length === 0 ? PROMPT_EFFORT : `${text} ${PROMPT_EFFORT}`;
  }

  noteSession(sessionId: string): void {
    this.#sessionId = sessionId;
  }

  /**
   * The step boundary the turn stands at: its session and last entry, a
   * tool result, and the context the next request carries (the last measured
   * request plus what was written since). Null while a call of `toolIds` has
   * no result yet, or with nothing measured.
   */
  boundary(toolIds: readonly string[] | null, floor: number): StepBoundary | null {
    const estimate = this.#context.estimate();
    const entry = this.#chain.last;
    if (this.#sessionId === null || entry === null || !this.#chain.atResult(toolIds) || estimate === null) return null;
    return { checkpoint: { sessionId: this.#sessionId, entry }, tokens: Math.max(floor, estimate), window: this.#window };
  }

  /** The context the turn's next request carries, as estimated now; null before any reading. */
  get contextEstimate(): number | null {
    return this.#context.estimate();
  }

  /** Resolves at the next chain entry the turn reads, or after `ms`. */
  nextEntry(ms: number): Promise<void> {
    return this.#chain.next(ms);
  }

  get swapping(): boolean {
    return this.#swap !== null;
  }

  beginSwap(swap: StepDecision['swap']): void {
    this.#swap = swap;
  }

  promptSent(id: string): void {
    this.#pendingPromptIds.add(id);
  }

  /** The result names a prompt the CLI folded into the run that just ended. */
  answersPrompt(result: Extract<SDKMessage, { type: 'result' }>): boolean {
    return resultPromptIds(result).some(id => this.#pendingPromptIds.has(id));
  }

  waitsForPromptResult(result: Extract<SDKMessage, { type: 'result' }>): boolean {
    if (this.isStopped || this.failed) return false;
    const answered = resultPromptIds(result);
    // A result naming none of this turn's prompts ends it like an unnamed one: nothing says another is coming.
    if (!answered.some(id => this.#pendingPromptIds.has(id))) return false;
    if (result.user_message_uuids == null || answered.length >= RESULT_PROMPT_IDS_LIMIT) {
      // A legacy or capped result can cover earlier prompts it does not name.
      // The host consumes prompts in send order, including a merged batch.
      const last = answered.findLast(id => this.#pendingPromptIds.has(id));
      if (last !== undefined) for (const id of this.#pendingPromptIds) {
        this.#pendingPromptIds.delete(id);
        if (id === last) break;
      }
    } else {
      for (const id of answered) this.#pendingPromptIds.delete(id);
    }
    return this.#pendingPromptIds.size > 0;
  }

  /**
   * The turn goes on with the compacted session: the CLI that takes it over
   * resumes `swap.sessionId` on the thread's next generation, and its first
   * message is the tail. What the old session measured and used stays behind,
   * its usage summed into the turn's.
   */
  takeSwap(): void {
    const swap = this.#swap;
    if (swap === null) return;
    this.#swap = null;
    const { prompt: _prompt, attachments: _attachments, continuation: _continuation, ...kept } = this.ctx;
    const generation = (kept.thread.sessionGeneration ?? 0) + 1;
    // The old CLI's run is over: its transcript holds the batch the tail ends with.
    const spliced = swap.splice !== undefined && spliceClaudeTail(kept.accountEnv, kept.thread.cwd, swap.splice.from, swap.sessionId);
    if (swap.splice !== undefined) kept.log(spliced ? 'info' : 'warn', spliced ? 'claude: the compacted session took what came after its fork whole' : 'claude: what came after the fork could not join the compacted session\'s transcript; it goes as text');
    // Keep the same turn context with the compacted session and its tail as the prompt.
    this.ctx = {
      ...kept, prompt: spliced ? swap.splice!.prompt : swap.tail, attachments: spliced ? [] : swap.attachments, sessionId: swap.sessionId, resumeAt: null,
      // The CLI resuming the copy restores the totals the copy's compaction left; a copy that
      // reported none leaves the new generation with no finished turn yet (`sessionUsage`).
      sessionBefore: swap.totals ?? { costUsd: 0, tokens: 0 },
      thread: { ...kept.thread, sessionId: swap.sessionId, sessionResumeAt: null, sessionGeneration: generation },
    };
    this.#swappedTo = generation;
    this.#sessionId = swap.sessionId;
    this.#chain.clear();
    this.#pendingPromptIds.clear();
    this.#forgetMeasure(swap.postTokens);
    this.#usageBefore = this.#usage;
    this.#costBefore = 0;
    this.#heldBefore = NOTHING_HELD;
  }

  get failed(): boolean { return this.#status === 'error'; }

  /** Nothing is left of what the turn was opened to adopt: it ends done, no prompt sent, and the log says why. */
  outputGone(): void {
    this.ctx.diagnostic?.('info', 'Nothing is left of what the Claude CLI wrote by itself for this turn (its CLI ended, or an earlier turn took it): the turn ends with no prompt sent', { event: 'driver.wake.gone' });
    this.settle();
  }

  settle(): void {
    if (this.settled) return;
    this.settled = true;
    this.wake();
    if (this.isStopped) this.#status = 'stopped';
    if (this.#status === 'error' && this.#refusal?.kind === 'usage-limit') {
      const resetsAt = this.#rejected.latest() ?? this.#refusal.resetsAt ?? parseUsageLimitReset(this.#error);
      if (resetsAt !== this.#refusal.resetsAt) this.#refusal = { kind: 'usage-limit', resetsAt };
    }
    this.resolve(this.#status, () => ({
      status: this.#status,
      sessionId: this.#sessionId,
      usage: this.#usage,
      error: this.#error ?? undefined,
      promptCache: this.#cacheLife,
      ...(this.#requestAt !== null ? { cacheAt: this.#requestAt } : {}),
      ...(this.sessionLost ? { sessionLost: true } : {}),
      ...(this.#status === 'error' && this.#refusal ? { refusal: this.#refusal } : {}),
      ...(this.#status === 'error' && this.#contextFull ? { contextFull: true as const } : {}),
      ...(this.#sessionId !== null && this.#chain.last !== null ? { checkpoint: { sessionId: this.#sessionId, entry: this.#chain.last } } : {}),
      ...(this.#agentTotals !== null ? { agentTotals: this.#agentTotals } : {}),
    }));
  }

  // -- messages -------------------------------------------------------------

  /** What the CLI process had already charged to earlier turns, the tokens it held and whether it restored them, when this one's result arrived. */
  noteCostBefore(costUsd: number | null, held: HeldUsage | null, restores: string | null): void {
    this.#costBefore = costUsd;
    this.#heldBefore = held;
    this.#restores = restores;
  }

  handle(message: SDKMessage): void {
    if (!this.settled) claudeProgress(this.ctx, message);
    const parent = subagentOf(message);
    if (parent !== null) {
      this.#handleSubagent(message, parent);
      return;
    }
    this.#chain.note(message);
    switch (message.type) {
      case 'stream_event':
        this.#handleStream(message.event as StreamEvent);
        break;
      case 'assistant':
        this.#handleAssistant(message);
        break;
      case 'user':
        this.#handleUser(message);
        break;
      case 'result':
        this.#handleResult(message);
        break;
      case 'system':
        this.#handleSystem(message);
        break;
      case 'tool_use_summary':
        this.#summarizeTools(message.preceding_tool_use_ids, message.summary);
        break;
      case 'rate_limit_event':
        this.#noteRateLimit(message.rate_limit_info as { status?: unknown; resetsAt?: unknown } | null | undefined);
        break;
      case 'conversation_reset':
        this.#resetContext();
        break;
      default:
        break;
    }
  }

  /**
   * `commands_changed`: the CLI relearned its slash commands mid-session.
   * `compact_boundary`: it compacted the conversation, drawn as a divider.
   * `informational` with `prevent_continuation`: one of the user's hooks ended
   * the turn, drawn as a quiet line; the CLI writes nothing else for it.
   * The integrity notices (`notices.ts`): a notice in the thread, and the
   * turn runs on.
   */
  #handleSystem(message: Extract<SDKMessage, { type: 'system' }>): void {
    if (message.subtype === 'api_retry') this.#discardAttempt();
    if (sessionFallbackModel(message) !== null) this.#retractRefused();
    if (message.subtype === 'model_refusal_no_fallback') this.#refused = [];
    if (message.subtype === 'commands_changed') this.ctx.commands(commandsOf(message.commands));
    if (message.subtype === 'informational' && message.prevent_continuation === true) {
      this.part(this.takeIndex(), hookEndPart(message.content));
    }
    const notice = noticePart(message);
    if (notice !== null) this.part(this.takeIndex(), notice);
    if (message.subtype === 'compact_boundary') {
      const meta = message.compact_metadata;
      const postTokens = typeof meta.post_tokens === 'number' ? meta.post_tokens : null;
      this.part(this.takeIndex(), {
        type: 'compaction',
        trigger: meta.trigger === 'manual' ? 'manual' : 'auto',
        preTokens: meta.pre_tokens,
        postTokens,
      });
      // The core moves the meter with the divider. Drop the old reading so the result cannot bring it back.
      this.#forgetMeasure(postTokens);
      this.#window ??= this.ctx.thread.context?.window ?? null;
    }
  }

  /**
   * The CLI discarded the conversation (`/clear`, a plan accepted with a
   * cleared context, a fresh session). Nothing fills the context now: the
   * meter reads zero at once rather than at the next request. The turn keeps
   * no reading of the old conversation, so neither its result nor a step
   * boundary handed to the background compaction brings that count back.
   */
  #resetContext(): void {
    this.#forgetMeasure(null, false);
    this.ctx.context({ tokens: 0, window: this.#window ?? this.ctx.thread.context?.window ?? null });
  }

  /** No request measured the conversation as it is now: a compaction, a reset or a swap. */
  #forgetMeasure(tokens: number | null, awaitingReading = tokens === null): void {
    this.#apiMessageId = '';
    this.#streamId = null;
    this.#stream = 'passed';
    this.#detour = null;
    this.#context.reset(tokens);
    this.#awaitingReading = awaitingReading;
  }

  /**
   * The key of the API message a snapshot names `id`, empty when nothing names it. A late copy of the
   * passed message, by its ID or a streamed call, its calls answered, is no new entry: the chain holds it
   * before their results.
   */
  #messageKey(id: string, content: unknown, usage: unknown): string {
    const calls = contentBlocks(content).flatMap(block => block.type === 'tool_use' ? [block.id ?? ''] : []);
    const joins = this.#apiMessageId !== '' && (this.#stream !== 'passed' || calls.some(call => [...this.#toolBlocks.values()].includes(call)));
    // A start without an ID: the first ID one of its snapshots gives is that message's.
    if (joins && id !== '' && this.#streamId === null) this.#streamId = id;
    const key = id === '' ? (joins ? this.#apiMessageId : '') : id === this.#streamId ? this.#apiMessageId : id;
    const detour = id !== '' && this.#detour?.id === id ? this.#detour : null;
    this.#detour = null;
    if (key !== '' && key === this.#apiMessageId && this.#stream === 'passed') {
      // Its streamed calls name the detour's message, answered or not; only answered ones were chained before.
      detour?.undo();
      for (const [before, blocks] of detour?.snapshots ?? []) this.#context.noteSnapshot(key, before, blocks);
      for (const [output, images] of detour?.results ?? []) this.#context.noteToolResult(output, images);
      if (calls.every(call => this.#chain.answered(call))) this.#chain.restore(detour?.entry ?? this.#chain.before);
    } else if (key === id && id !== '' && calls.length === 0 && this.#stream === 'passed' && this.#streamId === null && this.#apiMessageId !== '') {
      this.#detour = detour ?? { id, entry: this.#chain.before, undo: this.#context.mark(), snapshots: [], results: [] };
      this.#detour.snapshots.push([usage, content]);
    }
    return key;
  }

  /** The first request after a compaction that named no size: the pending meter takes its reading at once. */
  #firstReading(): void {
    const carried = this.#context.tokens;
    if (carried === null || !this.#awaitingReading || this.#swap !== null) return;
    this.#awaitingReading = false;
    this.#window ??= this.ctx.thread.context?.window ?? null;
    this.ctx.context({ tokens: carried, window: this.#window });
  }

  #handleStream(event: StreamEvent): void {
    switch (event.type) {
      case 'message_start':
        // Give each request its own parts so a retry can replace just its failed attempt.
        this.textIndex = null;
        this.thinkingIndex = null;
        const refused = this.#refused.at(-1);
        if (refused) refused.end ??= this.nextIndex;
        this.#attemptStart = this.nextIndex;
        this.#requestAt = Date.now();
        this.#apiMessageId = event.message?.id || `anonymous:${++this.#anonymousStarts}`;
        this.#streamId = event.message?.id || null;
        this.#stream = 'open';
        this.#detour = null;
        this.#context.begin(this.#apiMessageId, this.#awaitingReading ? event.message?.usage : undefined);
        this.#firstReading();
        this.#streamedText = '';
        this.#streamedThinking = '';
        this.#streamedFor = this.#apiMessageId;
        this.#apiModel = event.message?.model ?? null;
        this.#textBlocks.clear();
        this.#thinkingBlocks.clear();
        this.#toolBlocks.clear();
        this.#streamedBlocks.clear();
        this.#startBlocks(this.#apiMessageId);
        break;
      case 'content_block_start': {
        const block = event.content_block;
        if (block === undefined) break;
        this.#streamedIds.add(this.#apiMessageId);
        if (block.type === 'thinking' && event.index !== undefined) {
          const index = this.#openThinkingBlock();
          this.#thinkingBlocks.set(event.index, index);
          this.#streamedBlocks.set(event.index, this.#logBlock('thinking', index, ''));
          break;
        }
        if (block.type === 'tool_use') this.#progressBeforeTool();
        this.#logBlock('other', null, '');
        if (block.type === 'text' && event.index !== undefined) this.#textBlocks.set(event.index, this.openText());
        else if (block.type === 'tool_use' && typeof block.id === 'string') {
          // The input arrives as `input_json_delta` after this: an empty object now,
          // and an empty `inputText` the deltas grow until the parsed input lands.
          if (event.index !== undefined) this.#toolBlocks.set(event.index, block.id);
          this.upsertTool(block.id, block.name ?? 'tool', block.input ?? {}, '');
        }
        // `redacted_thinking` carries no readable text: nothing to show.
        break;
      }
      case 'content_block_delta': {
        // `signature_delta` signs the thinking block; it is not text.
        if (event.delta?.type === 'thinking_delta') {
          const entry = event.index === undefined ? undefined : this.#streamedBlocks.get(event.index);
          if (entry !== undefined) entry.text += event.delta.thinking ?? '';
          this.#streamContent('thinking', event.index, event.delta.thinking ?? '');
          break;
        }
        if (event.delta?.type === 'input_json_delta') {
          const partial = event.delta.partial_json ?? '';
          if (partial.length === 0 || event.index === undefined) break;
          const toolId = this.#toolBlocks.get(event.index);
          const entry = toolId === undefined ? undefined : this.#tools.get(toolId);
          if (entry === undefined) break;
          entry.inputText = (entry.inputText ?? '') + partial;
          this.#write(entry.index, partial);
          break;
        }
        if (event.delta?.type !== 'text_delta') break;
        this.#streamContent('text', event.index, event.delta.text ?? '');
        break;
      }
      case 'message_delta':
        // The CLI can emit assistant snapshots before the final per-pass usage arrives.
        this.#context.noteDelta(this.#apiMessageId, event.usage);
        this.#firstReading();
        // The CLI also synthesizes message_stop when a stream is interrupted.
        if (event.delta?.stop_reason === 'refusal' && this.#attemptStart !== null) this.#refused.push({ start: this.#attemptStart, end: null });
        if (event.delta?.stop_reason) this.#attemptStart = null;
        break;
      case 'message_stop':
        if (this.#stream === 'open') this.#stream = 'stopped';
        break;
      default:
        break;
    }
  }

  /** An interrupted response is replaced on retry; earlier requests and tools remain. */
  #discardAttempt(): void {
    if (this.#attemptStart !== null) this.#blank(this.#attemptStart, this.nextIndex);
    this.#attemptStart = null;
  }

  /** A refusal fallback retracts every message refused since the last one, before the fallback's answer or after it. */
  #retractRefused(): void {
    for (const refused of this.#refused.reverse()) this.#blank(refused.start, refused.end ?? this.nextIndex);
    this.#refused = [];
  }

  /** Blanks parts `start` to `end`; the next part goes at `start` when none follows them. */
  #blank(start: number, end: number): void {
    for (let index = start; index < end; index += 1) this.part(index, { type: 'text', text: '' });
    for (const [id, tool] of this.#tools) if (tool.index >= start && tool.index < end) this.#tools.delete(id);
    if (end !== this.nextIndex) return;
    this.nextIndex = start;
    this.textIndex = null;
    this.thinkingIndex = null;
  }

  #streamContent(kind: 'text' | 'thinking', blockIndex: number | undefined, text: string): void {
    if (!text.length) return;
    const blocks = kind === 'text' ? this.#textBlocks : this.#thinkingBlocks;
    const known = blockIndex === undefined ? undefined : blocks.get(blockIndex);
    const index = known ?? (kind === 'text' ? this.openText() : this.openThinking());
    if (blockIndex !== undefined) blocks.set(blockIndex, index);
    this.#write(index, text);
    if (kind === 'text') this.#streamedText += text;
    else this.#streamedThinking += text;
  }

  /** What the deltas carried for API message `apiId`: nothing once another message started. */
  #streamed(kind: 'text' | 'thinking', apiId: string): string {
    if (apiId !== this.#streamedFor) return '';
    return kind === 'text' ? this.#streamedText : this.#streamedThinking;
  }

  /**
   * What a subagent (the Agent or Task tool) writes, tagged with the tool call
   * that runs it. Its text, thinking and tool calls are its own conversation,
   * which the main message does not show, as an imported transcript drops the
   * sidechain too; the Agent tool's own result is what the main loop reads. Its
   * usage is not the thread's context, and an API error it hits is its own:
   * the main loop recovers or fails on its own result.
   */
  #handleSubagent(message: SDKMessage, parentToolId: string): void {
    if (message.type !== 'assistant' || message.error === undefined) return;
    this.ctx.log('warn', `claude: the subagent of ${parentToolId} hit an error: ${errorSentence(message.error)}`);
  }

  /** A rejected window's reset, tracked per window type for a usage limit failure that follows. */
  #noteRateLimit(info: { status?: unknown; resetsAt?: unknown; rateLimitType?: unknown; overageStatus?: unknown; overageResetsAt?: unknown } | null | undefined): void {
    this.#rejected.note(info);
  }

  #handleAssistant(message: SDKAssistantMessage): void {
    if (message.error !== undefined) {
      const content = (message.message as { content?: unknown } | undefined)?.content;
      // The CLI says `authentication_failed` for a 403 too: the result names the status.
      if (message.error === 'authentication_failed') {
        if (apiErrorStatusOf(message) === FORBIDDEN) this.fail(forbiddenReason(apiErrorReason('unknown', content)));
        else this.#authFrame = { content };
        return;
      }
      const reason = apiErrorReason(message.error, content, accountVendor(this.ctx.thread.model));
      if (this.#status !== 'error') this.#refusal = apiRefusal(message.error, reason, this.#rejected.latest(), this.#rejected.hasRejected);
      this.fail(reason);
      return;
    }
    const body = message.message as { id?: string; model?: string; content?: unknown; usage?: unknown } | undefined;
    const apiId = this.#messageKey(body?.id ?? '', body?.content, body?.usage);
    // A streamed message logged its blocks as they opened; a snapshot alone logs them here.
    const logs = !this.#streamedIds.has(apiId);
    if (logs && apiId !== this.#blocksOf) {
      this.#startBlocks(apiId);
      this.#apiModel = body?.model ?? null;
      this.#requestAt = Date.now();
    }
    this.#context.noteSnapshot(apiId, body?.usage, body?.content);
    this.#firstReading();
    this.#cacheLife = cacheLifeOf(body?.usage) ?? this.#cacheLife;
    for (const block of contentBlocks(body?.content)) {
      if (block.type === 'text') {
        const text = block.text ?? '';
        // With includePartialMessages the deltas already carried this block.
        if (text.length === 0 || this.#streamed('text', apiId).includes(text)) continue;
        if (logs) this.#logBlock('other', null, text);
        this.#write(this.openText(), text);
        continue;
      }
      if (block.type === 'thinking') {
        const thinking = block.thinking ?? '';
        // Same dedupe as text: the deltas already carried this block.
        if (thinking.length === 0 || this.#streamed('thinking', apiId).includes(thinking)) continue;
        const index = this.#openThinkingBlock();
        if (logs) this.#logBlock('thinking', index, thinking);
        this.#write(index, thinking);
        continue;
      }
      if (block.type === 'tool_use' && typeof block.id === 'string') {
        if (logs && !this.#tools.has(block.id)) {
          this.#progressBeforeTool();
          this.#logBlock('other', null, '');
        }
        this.upsertTool(block.id, block.name ?? 'tool', block.input ?? {});
      }
    }
  }

  #handleUser(message: UserMessage): void {
    // After its stop the chain moved past the streamed message; before, the tool ran while it streamed.
    if (this.#stream === 'stopped') this.#stream = 'passed';
    const body = message.message as { content?: unknown } | undefined;
    const results = contentBlocks(body?.content).filter(block => block.type === 'tool_result' && typeof block.tool_use_id === 'string');
    // Results of the stream's own calls are steps of a detour's claim; any other frame makes it a message of its own.
    const streamed = [...this.#toolBlocks.values()];
    if (results.length === 0 || results.some(block => !streamed.includes(block.tool_use_id ?? ''))) this.#detour = null;
    else if (this.#detour !== null) this.#detour.entry = this.#chain.current;
    for (const block of results) {
      if (typeof block.tool_use_id !== 'string') continue;
      const { output, images } = toolResultOf(block.content);
      this.#chain.answer(block.tool_use_id);
      this.#context.noteToolResult(output, images.length);
      this.#detour?.results.push([output, images.length]);
      this.finishTool(block.tool_use_id, output, block.is_error === true ? 'error' : 'done', images);
    }
  }

  #handleResult(message: SDKResultMessage): void {
    const usage = mapUsage(message, this.#costBefore, this.#heldBefore);
    this.#usage = this.#usageBefore === null ? usage : sumUsage(this.#usageBefore, usage);
    this.#usageBefore = this.#usage;
    const totals = agentTotalsOf(message, this.#restores);
    // Totals of the compacted session are what the next turn on its generation resumes from.
    this.#agentTotals = totals !== null && this.#swappedTo !== null ? { ...totals, sessionGeneration: this.#swappedTo } : totals;
    this.#window = contextWindowOf(message, this.ctx.thread.model) ?? this.#window;
    // The run a swap ended measured the old session: the core already reads the compacted one.
    if (this.#swap !== null) return;
    const measured = this.#context.tokens;
    if (measured !== null) this.ctx.context({ tokens: measured, window: this.#window });
    const refused = this.#resumeRefused(message);
    if (refused !== null) {
      this.loseSession(refused);
      return;
    }
    // The CLI answers an interrupt with an error result (`error_during_execution`,
    // `[ede_diagnostic] ...`): that is the stop the user asked for, not a failure.
    // An aborted result Boite did not ask for still fails below.
    if (this.isStopped) return;
    const auth = this.#authFrame;
    this.#authFrame = null;
    if (auth !== null) {
      this.fail(apiErrorStatusOf(message) === FORBIDDEN
        ? forbiddenReason(message.subtype === 'success' && message.result.length > 0 ? message.result : apiErrorReason('unknown', auth.content))
        : apiErrorReason('authentication_failed', auth.content));
    }
    const failure = message.subtype !== 'success'
      ? (message.errors.length > 0 ? message.errors.join('; ') : message.subtype)
      : (message.is_error ? (message.result.length > 0 ? message.result : 'the turn ended on an API error') : null);
    if (failure !== null) {
      if (this.#status !== 'error' && this.#refusal === undefined) {
        this.#refusal = apiRefusal(null, failure, this.#rejected.latest(), this.#rejected.hasRejected);
      }
      this.fail(failure);
    }
  }

  /**
   * The one refusal that means the native session is gone for good: a resume
   * whose transcript the CLI cannot find, before the turn wrote anything. Any
   * other failure keeps the session.
   */
  #resumeRefused(message: SDKResultMessage): string | null {
    if (message.subtype !== 'error_during_execution' || this.ctx.sessionId === null || this.messageId !== null) return null;
    // A resume cut at an entry (a rewind or a fork) that failed before writing
    // anything: whatever the CLI's words, the core must not keep the whole
    // session, which still holds the part the user removed. It starts fresh
    // with the kept history instead.
    if (this.ctx.resumeAt) return message.errors.length > 0 ? message.errors.join('; ') : 'the agent could not resume its session at the cut';
    return message.errors.some((error) => MISSING_SESSION.test(error)) ? message.errors.join('; ') : null;
  }

  // -- parts ----------------------------------------------------------------

  /**
   * Nothing is drawn once the turn has settled: `message.completed` and
   * `turn.finished` are already out, so a part written here lands behind both
   * and reopens a closed message. What used to write one is the `canUseTool`
   * continuation of a CLI that died with its card open.
   */
  override part(index: number, part: MessagePart): void {
    if (this.settled) return;
    super.part(index, part);
  }

  /** The same guard as `part`, for the text and thinking the stream appends. */
  #write(index: number, text: string): void {
    if (this.settled) return;
    this.ctx.emit.delta(this.message(), index, text);
  }

  #startBlocks(apiId: string): void {
    this.#blocks = [];
    this.#blocksOf = apiId;
  }

  #logBlock(kind: BlockEntry['kind'], index: number | null, text: string): BlockEntry {
    const entry = { kind, index, text };
    this.#blocks.push(entry);
    return entry;
  }

  /**
   * A thinking block's part. A model that writes its progress updates as
   * thinking gets one part per block, so the update can turn into text without
   * taking the reasoning before it along; other models keep consecutive blocks
   * in one part.
   */
  #openThinkingBlock(): number {
    if (writesProgressAsThinking(this.#apiModel ?? this.ctx.thread.model)) this.thinkingIndex = null;
    return this.openThinking();
  }

  /**
   * A tool call opens: when the two blocks before it in the same API message
   * are non-empty thinking, on a model that writes its progress updates that
   * way, the second is that update, not reasoning. Its part becomes text in
   * place, so it reads as the agent's narration between tool calls. One
   * thinking block alone before a call is real reasoning and stays folded.
   */
  #progressBeforeTool(): void {
    const [before, last] = this.#blocks.slice(-2);
    if (before?.kind !== 'thinking' || last?.kind !== 'thinking' || last.index === null) return;
    if (before.text.trim().length === 0 || last.text.trim().length === 0) return;
    if (!writesProgressAsThinking(this.#apiModel ?? this.ctx.thread.model)) return;
    this.part(last.index, { type: 'text', text: last.text });
    // The text the next block writes must not land in this part.
    this.textIndex = null;
    this.thinkingIndex = null;
  }

  /**
   * `inputText` is the streamed JSON: an empty string when the block opens, null
   * once `input` is the parsed object, which is what makes the card switch over.
   */
  upsertTool(toolId: string, name: string, input: unknown, inputText: string | null = null): void {
    const entry = this.#tools.get(toolId) ?? this.#newTool(name);
    // A streamed input is half-typed JSON: there is nothing to read a diff out
    // of until the parsed object lands, and then it lands whole.
    const documents = inputText === null ? editDocuments(name, input) : null;
    entry.name = name;
    entry.inputText = inputText;
    this.#tools.set(toolId, entry);
    if (entry.released) {
      // The result came first (a replayed or adopted call): the card keeps its output.
      const all = documents === null ? null : [...documents, ...entry.images];
      this.#patchTool(entry, {
        name, input, inputText,
        ...(all === null ? {} : { documents: all.length > 0 ? all : undefined }),
      });
      return;
    }
    entry.input = input;
    if (documents !== null) entry.documents = documents;
    this.#emitTool(toolId, entry);
  }

  /** The tool's card already carries its parsed input. */
  hasParsedTool(toolId: string): boolean {
    const entry = this.#tools.get(toolId);
    return entry !== undefined && entry.inputText === null;
  }

  /** `images` are the result's own documents, drawn after any the input made. */
  finishTool(toolId: string, output: string, status: ToolStatus, images: ToolDocument[] = []): void {
    const entry = this.#tools.get(toolId) ?? this.#newTool(toolId);
    entry.status = status;
    if (images.length > 0) entry.images = images;
    this.#tools.set(toolId, entry);
    if (entry.released) {
      this.#patchTool(entry, { output, status, ...(images.length > 0 ? { documents: images } : {}) });
      return;
    }
    entry.output = output;
    if (images.length > 0) entry.documents = [...entry.documents, ...images];
    this.#emitTool(toolId, entry);
    // The stored part holds the call now; a written file is not kept a second
    // time for the rest of the turn. Only the result's images stay (`images`).
    if (status !== 'running') {
      entry.released = true;
      entry.input = null;
      entry.output = null;
      entry.documents = [];
    }
  }

  #patchTool(entry: ToolEntry, fields: ToolPatch): void {
    if (this.settled || this.messageId === null) return;
    this.ctx.emit.patchTool(this.messageId, entry.index, fields);
  }

  #newTool(name: string): ToolEntry {
    return {
      index: this.takeIndex(),
      name,
      input: {},
      inputText: null,
      output: null,
      status: 'running',
      documents: [],
      summary: null,
      released: false,
      images: [],
    };
  }

  #emitTool(toolId: string, entry: ToolEntry): void {
    this.part(entry.index, {
      type: 'tool',
      toolId,
      name: entry.name,
      input: entry.input,
      inputText: entry.inputText,
      output: entry.output,
      status: entry.status,
      ...(entry.documents.length > 0 ? { documents: entry.documents } : {}),
      ...(entry.summary === null ? {} : { summary: entry.summary }),
    });
  }

  /**
   * `tool_use_summary`: a line the CLI writes once a batch of calls finished
   * (`CLAUDE_CODE_EMIT_TOOL_USE_SUMMARIES`), naming the calls it covers. Each
   * card it names carries it; the timeline reads it as the batch's label. A call
   * of an earlier turn on the same warm query is not this turn's to redraw.
   */
  #summarizeTools(toolIds: readonly string[], summary: string): void {
    const text = summary.trim();
    if (text.length === 0) return;
    for (const toolId of toolIds) {
      const entry = this.#tools.get(toolId);
      if (entry === undefined || entry.summary === text) continue;
      entry.summary = text;
      if (entry.released) this.#patchTool(entry, { summary: text });
      else this.#emitTool(toolId, entry);
    }
  }

  /**
   * The session this turn ran on cannot serve it: a resume the CLI refused, or
   * a CLI that never finished starting. No error part: the core runs the turn
   * again once on a fresh session with the thread's history, so the
   * conversation shows the answer. A retry that fails the same way ends the
   * turn with `reason`, which the core writes then.
   */
  loseSession(reason: string): void {
    if (this.settled || this.#status === 'error') return;
    this.sessionLost = true;
    this.#status = 'error';
    this.#error = reason;
  }

  fail(reason: string): void {
    if (this.#status === 'error') return;
    // A CLI gone before the result of its `authentication_failed` frame: that frame is the cause.
    const auth = this.#authFrame;
    this.#authFrame = null;
    if (auth !== null) reason = apiErrorReason('authentication_failed', auth.content);
    // The CLI's advice for it names neither the cause nor the file to shrink.
    else if (CONTEXT_FULL.test(reason)) {
      this.#contextFull = true;
      reason = contextFullReason(this.ctx.thread.cwd);
    }
    this.#status = 'error';
    this.#error = reason;
    this.part(this.takeIndex(), { type: 'error', message: reason });
  }
}
