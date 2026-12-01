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
 * The main loop's context as one turn reads it: the input of the last
 * measured API request, the context meter's reading, and what the CLI wrote
 * since, which a step boundary adds to estimate the next request. The caller
 * names each API message; an empty ID is never the same message.
 */
export class ContextUsage {
  #tokens: number | null = null;
  /**
   * What the CLI wrote since the request `tokens` measured, in characters:
   * tool results, and API messages no usage measured. The measured message's
   * own content is `assistantChars`.
   */
  #addedChars = 0;
  /** The content of the API message `tokens` was read from, in characters. */
  #assistantChars = 0;
  /**
   * The output of the final pass of that message, which replaces the estimate
   * of its content: the blocks of earlier passes, server tools and their
   * results, are already in that pass's input. Null when no per-pass usage said.
   */
  #outputTokens: number | null = null;
  /** The API message `tokens` was read from, null after a reset. */
  #measuredFor: string | null = null;
  /** A per-pass usage measured it: a snapshot's top-level usage of the same message does not overwrite it. */
  #measuredExact = false;

  /** What the last measured API request carried, input only: the context meter's reading. */
  get tokens(): number | null { return this.#tokens; }

  /**
   * The context the next request carries: the last measured request plus
   * what was written since. Null with nothing measured.
   */
  estimate(): number | null {
    if (this.#tokens === null) return null;
    const added = this.#outputTokens === null
      ? Math.ceil((this.#assistantChars + this.#addedChars) / CHARS_PER_TOKEN)
      : this.#outputTokens + Math.ceil(this.#addedChars / CHARS_PER_TOKEN);
    return this.#tokens + added;
  }

  /**
   * No request measured the conversation as it is now: a compaction or a swap
   * leaves `tokens`, a reset null.
   */
  reset(tokens: number | null): void {
    this.#tokens = tokens;
    this.#addedChars = 0;
    this.#assistantChars = 0;
    this.#outputTokens = null;
    this.#measuredFor = null;
    this.#measuredExact = false;
  }

  /** The final usage a `message_delta` of API message `apiId` reports. */
  noteDelta(apiId: string, usage: unknown): void {
    this.#note(apiId, lastMessagePass(usage), true);
  }

  /** An assistant snapshot of API message `apiId`: its usage, and its content counted against its measure or after it. */
  noteSnapshot(apiId: string, usage: unknown, content: unknown): void {
    const pass = lastMessagePass(usage);
    const input = pass === null ? inputTokensOf(usage) : null;
    const measured = pass !== null
      ? this.#note(apiId, pass, true)
      : this.#note(apiId, input === null ? null : { input, output: null }, false);
    // The measured message's own content is its output, or the estimate when that is unknown.
    const chars = JSON.stringify(content ?? '').length;
    if (measured) this.#assistantChars += chars;
    else this.#addedChars += chars;
  }

  /** A tool result the next request carries. */
  noteToolResult(output: string, images: number): void {
    this.#addedChars += output.length + images * IMAGE_CONTEXT_CHARS;
  }

  /**
   * A reading of API message `apiId`: its final pass from per-pass usage
   * (`exact`), else the top-level input of a snapshot with a null output.
   * True when `tokens` measures that message.
   */
  #note(apiId: string, pass: PassTokens | null, exact: boolean): boolean {
    const same = apiId !== '' && apiId === this.#measuredFor;
    // The CLI can yield a snapshot of the message after its delta, with the first pass's usage.
    if (pass === null || (same && this.#measuredExact && !exact)) return same;
    if (!same) {
      this.#measuredFor = apiId;
      this.#addedChars = 0;
      this.#assistantChars = 0;
    }
    this.#tokens = pass.input;
    this.#outputTokens = pass.output;
    this.#measuredExact = exact;
    return true;
  }
}
