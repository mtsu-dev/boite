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
import type { Message, MessagePart } from '@boite/contracts';
import { closesFence, fenceLanguage, openFence, FenceScan } from './fences';
import { visibleAnswer, type AnswerReader } from './message-display';
import { parseNative } from './native-blocks';

/** The most rows a note lists, whatever the agent wrote: the instruction asks for three at most, the note holds it to that. */
export const MAX_CHOICES = 3;

export interface UnaskedChoice {
  /** What the agent did. */
  chosen: string;
  /** What the user may have meant instead; absent when the agent named none. */
  other?: string;
}

/** A cheap first look: no line opens a `decisions` fence, nothing to cut. */
const MAY_HOLD = /^ {0,3}(?:`{3,}|~{3,})[\t ]*decisions\b/im;

/** `text` without its closed top-level ```decisions fences, and their choices in order. */
export function splitChoices(text: string): { text: string; choices: UnaskedChoice[] } {
  if (!MAY_HOLD.test(text)) return { text, choices: [] };
  const lines = text.split('\n');
  const kept: string[] = [];
  const choices: UnaskedChoice[] = [];
  let found = false;
  const outer = new FenceScan();
  for (let index = 0; index < lines.length; index++) {
    const line = lines[index]!;
    const fence = outer.inside ? null : openFence(line);
    if (fence && fenceLanguage(fence).toLowerCase() === 'decisions') {
      let end = index + 1;
      while (end < lines.length && !closesFence(lines[end]!, fence)) end++;
      if (end < lines.length) {
        for (const row of lines.slice(index + 1, end)) {
          const item = parseNative('decisions', row)?.[0];
          if (item) choices.push({ chosen: item.title, ...(item.detail ? { other: item.detail } : {}) });
        }
        found = true;
        // The blank line the fence stood after goes with it, so two paragraphs keep one gap.
        if (kept.length && kept.at(-1)!.trim() === '' && (lines[end + 1] ?? '').trim() === '') kept.pop();
        index = end;
        continue;
      }
    }
    outer.line(line);
    kept.push(line);
  }
  return found ? { text: kept.join('\n').trimEnd(), choices } : { text, choices };
}

/** Whether a text part of an answer is done being written: only then do its choices leave the text. A command's proof is drawn whole. */
export function settledText(message: Message, part: Extract<MessagePart, { type: 'text' }>): boolean {
  return message.role === 'assistant' && !part.proof && (message.state !== 'streaming' || part.complete === true);
}

const read = new WeakMap<object, { text: string; result: { text: string; choices: UnaskedChoice[] } }>();

/** `splitChoices` of one part's text, kept per part while its text stays the same. */
export function partChoices(part: { text: string }, shown: string): { text: string; choices: UnaskedChoice[] } {
  const known = read.get(part);
  if (known?.text === shown) return known.result;
  const result = splitChoices(shown);
  read.set(part, { text: shown, result });
  return result;
}

/** The first `MAX_CHOICES` choices of a message's settled text parts, in the order it wrote them: what its note lists. */
export function messageChoices(message: Message): UnaskedChoice[] {
  if (message.role !== 'assistant') return [];
  return message.parts.flatMap(part => part.type === 'text' && settledText(message, part) ? partChoices(part, visibleAnswer(part.text)).choices : []).slice(0, MAX_CHOICES);
}


/** One text part of an answer as a copy takes it: as the page shows it, so a settled part's fences, drawn as the note, stay out. */
export const copiedText: AnswerReader = (message, part) => {
  const shown = visibleAnswer(part.text);
  return settledText(message, part) ? partChoices(part, shown).text : shown;
};
