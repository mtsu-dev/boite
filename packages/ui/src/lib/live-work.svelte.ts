import { untrack } from 'svelte';
import type { Message } from '@boite/contracts';
import { chatPrefs } from './chat-prefs.svelte';
import { NO_STEPS, gist, nowOf, partShows, stepsSince, thoughtOf, type Now, type Runs } from './live-work';
import { publishedFile } from './message-order';
import { viewPart } from './inline-view';
import { PartFold } from './part-fold.svelte';

/** Whether a message shows words or steps, as those of the agent do and a card of the core's does not. A word more of it rereads nothing. */
const goesOn = new PartFold<boolean>(false, (sum, part) => sum || (part.type === 'text' || part.type === 'thinking' || part.type === 'tool') && partShows(part), (sum, block) => sum || block);

/**
 * The answer that what a turn at work is at stands under: its last one with
 * words or steps. What it published and each card (a council, a question, a
 * window) has a message of its own, while it goes on in the one before. Null
 * before its first word or step.
 */
export function workingAnswer(timeline: readonly Message[], turnId: string | null): string | null {
  if (turnId === null) return null;
  return timeline.findLast(message => message.turnId === turnId && message.role === 'assistant' && !publishedFile(message) && !viewPart(message) && goesOn.of(message))?.id ?? null;
}

/** Calls `then` with the turn that was at work (`work`) once it no longer is, before the page draws it without its steps. */
export function whenWorkEnds(work: () => string | null, then: (turnId: string) => void): void {
  const now = $derived(work());
  let before: string | null = null;
  $effect.pre(() => {
    const ended = before === now ? null : before;
    before = now;
    if (ended) untrack(() => then(ended));
  });
}

const same = (a: Now, b: Now) => a.does === b.does && a.answered === b.answered && a.besides === b.besides && a.apart.size === b.apart.size && a.asks.length === b.asks.length &&
  a.asks.every((index, at) => index === b.asks[at]) && [...a.apart].every(index => b.apart.has(index));

/** What one message of a turn at work shows under its last sentence (`Now`). A word more of a thought changes `says` alone, and only until its lines are full. */
export class LiveWork {
  readonly #message: () => Message;
  readonly #runs: () => Runs | null;
  #since = $derived.by(() => { const runs = this.#runs(); return runs ? stepsSince(runs, this.#message().parts, chatPrefs.groupChanges) : NO_STEPS; });
  /** The thought being written, -1 with none. */
  writing = $derived.by(() => {
    const { state, parts } = this.#message();
    const last = state === 'streaming' ? parts.at(-1) : undefined;
    return last?.type === 'thinking' && last.finishedAt == null ? parts.length - 1 : -1;
  });
  /** The thought that says what the turn thinks, -1 with none. */
  thought = $derived.by(() => thoughtOf(this.#message().parts, this.#since.steps, this.writing));
  /** What it says. */
  says = $derived.by(() => { const part = this.#message().parts[this.thought]; return part?.type === 'thinking' ? gist(part, this.thought !== this.writing) : ''; });
  #before: Now | null = null;
  /** Null when the turn is at nothing here: it spoke last, or goes on elsewhere. */
  now = $derived.by(() => {
    if (!this.#since.steps.length) return this.#before = null;
    const next = nowOf(this.#message().parts, this.#since, this.writing, this.thought);
    if (next.does < 0 && this.thought < 0 && !next.asks.length) return this.#before = null;
    return this.#before = this.#before && same(this.#before, next) ? this.#before : next;
  });

  /** `runs`: those of the row that draws the end of the message, null when the turn's steps are not counted there. */
  constructor(message: () => Message, runs: () => Runs | null) {
    this.#message = message;
    this.#runs = runs;
  }
}
