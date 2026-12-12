import { inputTokensOf, lastMessagePass } from './mapping.ts';
import type { PassTokens } from './mapping.ts';

/** The rough size of a token, for what a step adds to the context after the last measured request. */
const CHARS_PER_TOKEN = 4;
/**
 * What one image of a tool result adds to the context, in characters at
 * `CHARS_PER_TOKEN`: the model reads an image as about 1,600 tokens at the
 * size the CLI sends, not as its base64.
 */
const IMAGE_CONTEXT_CHARS = 1600 * CHARS_PER_TOKEN;

/**
 * Who measured an API message, weakest first: a snapshot's top-level usage,
 * which sums the passes of a server tool, a snapshot's per-pass usage, which
 * can still be its first pass, and the final usage of its `message_delta`.
 */
const SNAPSHOT_TOTAL = 0;
const SNAPSHOT_PASS = 1;
const DELTA = 2;

/** The main-model passes per-pass usage reports, 0 without it. */
function passesOf(usage: unknown): number {
  const iterations = usage !== null && typeof usage === 'object' ? (usage as { iterations?: unknown }).iterations : undefined;
  return Array.isArray(iterations) ? iterations.filter((entry: unknown) => (entry as { type?: unknown } | null)?.type === 'message').length : 0;
}

/** A server tool's completed result (`advisor_tool_result`, `web_search_tool_result`), not a call still running. */
function isServerResult(block: unknown): boolean {
  const type = (block as { type?: unknown } | null)?.type;
  return typeof type === 'string' && type.endsWith('_tool_result') && type !== 'tool_result';
}

/**
 * The main loop's context as one turn reads it: the input of the last
 * measured API request, the context meter's reading, and the estimate of the
 * next request a step boundary hands over. The caller names each API message;
 * an empty name is never the same message.
 */
export class ContextUsage {
  /** What the last measured request carried, input only: the meter's reading. */
  #measured: number | null = null;
  /** The API message the CLI writes now, null after a reset. */
  #current: string | null = null;
  /**
   * What the current message's request carried: its measure, else the
   * estimate when it began. Null with nothing measured.
   */
  #base: number | null = null;
  /** Who measured the current message, null when nothing did. */
  #authority: number | null = null;
  /**
   * The output of the current message's final pass, which replaces the
   * estimate of its content: the blocks of earlier passes, server tools and
   * their results, are already in that pass's input. Null when unknown.
   */
  #outputTokens: number | null = null;
  /** The current message's own content, in characters. */
  #ownChars = 0;
  /**
   * Its content after its last server tool result, null before one. A later
   * pass read what came before as input, so with several passes and no output
   * this is what the final one wrote.
   */
  #afterServerChars: number | null = null;
  /** A per-pass usage measured several passes. */
  #multiPass = false;
  /** What the CLI wrote after the current message's request: its tool results, in characters. */
  #addedChars = 0;

  get tokens(): number | null { return this.#measured; }

  /** The context the next request carries. Null with nothing measured. */
  estimate(): number | null {
    if (this.#base === null) return null;
    const own = this.#multiPass && this.#afterServerChars !== null ? this.#afterServerChars : this.#ownChars;
    const added = this.#outputTokens === null
      ? Math.ceil((own + this.#addedChars) / CHARS_PER_TOKEN)
      : this.#outputTokens + Math.ceil(this.#addedChars / CHARS_PER_TOKEN);
    return this.#base + added;
  }

  /**
   * No request measured the conversation as it is now: a compaction or a swap
   * leaves `tokens`, a reset null.
   */
  reset(tokens: number | null): void {
    this.#measured = tokens;
    this.#current = null;
    this.#start(tokens);
  }

  /** The final usage a `message_delta` of API message `apiId` reports. */
  noteDelta(apiId: string, usage: unknown): void {
    this.begin(apiId);
    this.#measure(lastMessagePass(usage), DELTA, passesOf(usage));
  }

  /** An assistant snapshot of API message `apiId`: its usage, which never overrides its delta, and its content. */
  noteSnapshot(apiId: string, usage: unknown, content: unknown): void {
    this.begin(apiId, usage);
    this.#ownChars += JSON.stringify(content ?? '').length;
    // The CLI yields a snapshot for each block, so the last server result can come in an earlier one.
    for (const block of Array.isArray(content) ? content : []) {
      if (isServerResult(block)) this.#afterServerChars = 0;
      else if (this.#afterServerChars !== null) this.#afterServerChars += JSON.stringify(block).length;
    }
  }

  /** A tool result the next request carries. */
  noteToolResult(output: string, images: number): void {
    this.#addedChars += output.length + images * IMAGE_CONTEXT_CHARS;
  }

  /** Takes the readings back to what they are now: a snapshot noted as its own message turned out to be the current one's. */
  mark(): () => void {
    const saved = [this.#measured, this.#current, this.#base, this.#authority, this.#outputTokens, this.#ownChars, this.#afterServerChars, this.#multiPass, this.#addedChars] as const;
    return () => {
      [this.#measured, this.#current, this.#base, this.#authority, this.#outputTokens, this.#ownChars, this.#afterServerChars, this.#multiPass, this.#addedChars] = saved;
    };
  }

  /** A reading of the current message, unless a stronger one measured it. */
  #measure(pass: PassTokens | null, authority: number, passes: number): void {
    if (pass === null) return;
    if (this.#authority !== null && authority < this.#authority) return;
    this.#measured = pass.input;
    this.#base = pass.input;
    this.#outputTokens = pass.output;
    this.#authority = authority;
    this.#multiPass = passes > 1;
  }

  /**
   * A request for API message `apiId`, from its `message_start` or its first
   * reading: what the CLI wrote before it is in its input, what it writes from
   * now on is not, a tool result before the first snapshot included.
   */
  begin(apiId: string, usage?: unknown): void {
    if (apiId === '' || apiId !== this.#current) {
      this.#current = apiId;
      this.#start(this.estimate());
    }
    const pass = lastMessagePass(usage);
    const input = pass === null ? inputTokensOf(usage) : null;
    if (pass !== null) this.#measure(pass, SNAPSHOT_PASS, passesOf(usage));
    else if (input !== null) this.#measure({ input, output: null }, SNAPSHOT_TOTAL, 0);
  }

  #start(base: number | null): void {
    this.#base = base;
    this.#authority = null;
    this.#outputTokens = null;
    this.#ownChars = 0;
    this.#afterServerChars = null;
    this.#multiPass = false;
    this.#addedChars = 0;
  }
}
