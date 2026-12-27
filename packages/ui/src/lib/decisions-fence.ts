/**
 * Where a ```decisions fence stands in an answer, without reading its lines:
 * enough to leave it out of the text the timeline draws and of a copy.
 * Reading the lines as choices (`lib/unasked-choices.ts`) needs the native
 * blocks' grammar, which only the conversation views load; the timeline rows
 * and the command palette are part of the boot and go through this file alone.
 */
import type { Message, MessagePart } from '@boite/contracts';
import { closesFence, fenceLanguage, openFence, FenceScan } from './fences';
import { visibleAnswer, type AnswerReader } from './answer-text';

/** A cheap first look: no line opens a `decisions` fence, nothing to cut. */
const MAY_HOLD = /^ {0,3}(?:`{3,}|~{3,})[\t ]*decisions\b/im;

/**
 * `text` without its closed top-level ```decisions fences, and the lines they
 * held in order; `rows` is null when no such fence was closed, and `text` is
 * then the same string. A fence nested in another one or an open one stays.
 */
export function cutDecisions(text: string): { text: string; rows: string[] | null } {
  if (!MAY_HOLD.test(text)) return { text, rows: null };
  const lines = text.split('\n');
  const kept: string[] = [];
  const rows: string[] = [];
  let found = false;
  const outer = new FenceScan();
  for (let index = 0; index < lines.length; index++) {
    const line = lines[index]!;
    const fence = outer.inside ? null : openFence(line);
    if (fence && fenceLanguage(fence).toLowerCase() === 'decisions') {
      let end = index + 1;
      while (end < lines.length && !closesFence(lines[end]!, fence)) end++;
      if (end < lines.length) {
        rows.push(...lines.slice(index + 1, end));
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
  return found ? { text: kept.join('\n').trimEnd(), rows } : { text, rows: null };
}

/** Whether a text part of an answer is done being written: only then do its choices leave the text. A command's proof is drawn whole. */
export function settledText(message: Message, part: Extract<MessagePart, { type: 'text' }>): boolean {
  return message.role === 'assistant' && !part.proof && (message.state !== 'streaming' || part.complete === true);
}

const cuts = new WeakMap<object, { text: string; result: { text: string; rows: string[] | null } }>();

/** `cutDecisions` of one part's text, kept per part while its text stays the same: the timeline reads it on every draw. */
export function partCut(part: { text: string }, shown: string): { text: string; rows: string[] | null } {
  const known = cuts.get(part);
  if (known?.text === shown) return known.result;
  const result = cutDecisions(shown);
  cuts.set(part, { text: shown, result });
  return result;
}

/** One text part of an answer as a copy takes it: as the page shows it, so a settled part's fences, drawn as the note, stay out. */
export const copiedText: AnswerReader = (message, part) => {
  const shown = visibleAnswer(part.text, message.turnId);
  return settledText(message, part) ? partCut(part, shown).text : shown;
};
