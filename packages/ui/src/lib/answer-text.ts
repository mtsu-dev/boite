import type { Message, MessagePart } from '@boite/contracts';
import { FenceScan } from './fences';

export { ITEM, placedPath } from '@boite/contracts';

/** Undo proofPart's Markdown envelope only on a marked proof. Its last fenced line is the result. */
export function readProof(text: string) {
  const fence = /^`{3,}(?=\n)/.exec(text)?.[0];
  if (!fence) return null;
  const end = text.indexOf(`\n${fence}\n\n`, fence.length);
  if (end < 0) return null;
  const split = text.lastIndexOf('\n', end - 1);
  const note = text.slice(end + fence.length + 3);
  if (split <= fence.length + 1 || split + 1 === end || !note) return null;
  return { command: text.slice(fence.length + 1, split), line: text.slice(split + 1, end), note };
}

/** Older cores journalled the whole goal instruction as a user message. */
export function visibleUserText(text: string): string {
  const legacy = /^Work toward this goal: ([\s\S]*?)\r?\nContinue until the objective is achieved\./.exec(text);
  return legacy ? `/goal ${legacy[1]}` : text;
}

export function promptText(part: Extract<MessagePart, { type: 'text' }>): string {
  return part.displayText ?? visibleUserText(part.text);
}

/** The turns of the persistent agents' own threads drawn so far (`TurnFolds.build`): elsewhere `[quiet]` is a word like any other. */
const marking = new Set<string>();
export const marksQuiet = (turnId: string): unknown => marking.add(turnId);

/** The mark a persistent agent opens an answer with when it has nothing for the user: for the core, never to read. */
const QUIET_MARK = /^\s*(\*\*|__|`|)\[quiet\]\1[ \t:]*/i;
/** The same on the last line of a report. The words after it stay. */
const QUIET_SIGN_OFF = /(\n[ \t]*)(\*\*|__|`|)\[quiet\]\2[ \t:]*(?=[^\n]*\s*$)/i;

/** Hide protocol-only lines, including a marker that is still streaming. `turnId`: the turn that wrote it. */
export function visibleAnswer(whole: string, turnId?: string | null): string {
  const unmarked = turnId && marking.has(turnId) ? whole.replace(QUIET_MARK, '').replace(QUIET_SIGN_OFF, '$1') : whole;
  // An answer that is the mark alone would leave nothing to read under its author.
  const text = unmarked.trim() ? unmarked : whole;
  // Only the last line that is not blank can hold the marker, so the regex reads
  // from the break before it rather than trying every offset of the answer.
  const from = Math.max(0, text.trimEnd().lastIndexOf('\n'));
  const tail = /(?:^|\n)([\t ]*\[BOITE[^\r\n]*?)[\t ]*(?:\r?\n[\t ]*)*$/.exec(text.slice(from));
  if (!tail) return text;
  const marker = tail[1]!.trim();
  if (!['[BOITE_GOAL_COMPLETE]', '[BOITE_GOAL_BLOCKED]'].some(value => value.startsWith(marker))) return text;
  const index = from + tail.index;
  const start = index + (text[index] === '\n' ? 1 : 0);
  // A terminal marker inside an unfinished fenced example is still answer content.
  const fences = new FenceScan();
  for (const line of text.slice(0, start).split('\n')) fences.line(line);
  return fences.inside ? text : text.slice(0, start);
}

/** How a copy reads one text part of an answer: `copiedText` in `lib/decisions-fence.ts`, which leaves out what the note drew. */
export type AnswerReader = (message: Message, part: Extract<MessagePart, { type: 'text' }>) => string;

/** A text part without its protocol marker, nothing else cut. */
export const markerless: AnswerReader = (message, part) => visibleAnswer(part.text, message.turnId);

/** Whether the agent wrote any copyable answer text in `turnId`. */
export function hasTurnAnswer(messages: readonly Message[], turnId: string, read: AnswerReader): boolean {
  for (const message of messages) {
    if (message.turnId !== turnId || message.role !== 'assistant') continue;
    for (const part of message.parts) if (part.type === 'text' && read(message, part).trim()) return true;
  }
  return false;
}

/** Everything the agent wrote in one turn, its tool cards left out: what a copy of the answer takes. */
export function turnAnswer(messages: readonly Message[], turnId: string, read: AnswerReader): string {
  return messages
    .filter((message) => message.turnId === turnId && message.role === 'assistant')
    .flatMap((message) => message.parts.flatMap((part) => (part.type === 'text' ? [read(message, part).trim()] : [])))
    .filter(Boolean)
    .join('\n\n');
}

/** The newest turn's answer that has any text, or the empty string. */
export function lastAnswer(messages: readonly Message[], read: AnswerReader): string {
  // A turn with no text is read once, however many messages it spans.
  const seen = new Set<string>();
  for (let i = messages.length - 1; i >= 0; i--) {
    const message = messages[i]!;
    if (message.role !== 'assistant' || message.turnId === null || seen.has(message.turnId)) continue;
    seen.add(message.turnId);
    const text = turnAnswer(messages, message.turnId, read);
    if (text) return text;
  }
  return '';
}
