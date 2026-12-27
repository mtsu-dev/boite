/**
 * The choices an agent made that the user did not ask for: a ```decisions
 * fence of its answer, one line per choice, `what it chose | what the user may
 * have meant instead` (the `agent.decisions` instruction). The fence's lines
 * follow the native blocks' grammar (`lib/native-blocks.ts`).
 *
 * An answer draws them as one quiet note under its body (`UnaskedChoices`),
 * wherever the fence stood: once a text part is settled its fences come out
 * of the text the timeline shows (`shownText` in `lib/timeline-rows.ts`). A
 * part still being written keeps them in place, so the streaming readers only
 * ever see its text grow; the cut when it settles shortens it, which makes
 * them read it again from the start. A fence nested in another one or an open
 * one stays in the text as it was written. A settled fence always leaves it:
 * a line that does not fit the grammar is dropped, and an empty fence draws
 * no note at all.
 */
import type { Message } from '@boite/contracts';
import { cutDecisions, partCut, settledText } from './decisions-fence';
import { visibleAnswer } from './message-display';
import { parseNative } from './native-blocks';

/** The most rows a note lists, whatever the agent wrote: the instruction asks for three at most, the note holds it to that. */
export const MAX_CHOICES = 3;

export interface UnaskedChoice {
  /** What the agent did. */
  chosen: string;
  /** What the user may have meant instead; absent when the agent named none. */
  other?: string;
}

function choicesOf(rows: string[] | null): UnaskedChoice[] {
  const choices: UnaskedChoice[] = [];
  for (const row of rows ?? []) {
    const item = parseNative('decisions', row)?.[0];
    if (item) choices.push({ chosen: item.title, ...(item.detail ? { other: item.detail } : {}) });
  }
  return choices;
}

/** `text` without its closed top-level ```decisions fences (`cutDecisions`), and their choices in order. */
export function splitChoices(text: string): { text: string; choices: UnaskedChoice[] } {
  const cut = cutDecisions(text);
  return { text: cut.text, choices: choicesOf(cut.rows) };
}

const read = new WeakMap<object, { text: string; result: { text: string; choices: UnaskedChoice[] } }>();

/** `splitChoices` of one part's text, kept per part while its text stays the same. */
export function partChoices(part: { text: string }, shown: string): { text: string; choices: UnaskedChoice[] } {
  const known = read.get(part);
  if (known?.text === shown) return known.result;
  const cut = partCut(part, shown);
  const result = { text: cut.text, choices: choicesOf(cut.rows) };
  read.set(part, { text: shown, result });
  return result;
}

/** The first `MAX_CHOICES` choices of a message's settled text parts, in the order it wrote them: what its note lists. */
export function messageChoices(message: Message): UnaskedChoice[] {
  if (message.role !== 'assistant') return [];
  return message.parts.flatMap(part => part.type === 'text' && settledText(message, part) ? partChoices(part, visibleAnswer(part.text, message.turnId)).choices : []).slice(0, MAX_CHOICES);
}
