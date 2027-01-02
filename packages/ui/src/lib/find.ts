import { messageMatchRanges, type Message, type MessageSearchTerm } from '@boite/contracts';
import { promptText, readProof, visibleAnswer } from './answer-text';
import { planOf } from './plan';
import { choicesLabel } from './choices-label';
import { settledText } from './decisions-fence';
import { messageChoices, partChoices } from './unasked-choices';
import { fill, strings } from './strings';

/**
 * One occurrence of the query: in which message, which one there counting from
 * 0, in which of its parts and where in that part's shown text, so a long
 * message the timeline cut in several rows, or a long answer cut in slices, is
 * opened on the row that draws it.
 */
export interface FindHit {
  messageId: string;
  nth: number;
  part: number;
  at: number;
}

/** Default lowercasing expands dotted I into i plus a combining dot. Keep one code unit so excerpts and DOM ranges index the original text. */
function findText(text: string): string {
  return text.replaceAll('\u0130', 'I').toLowerCase();
}

function occurrences(text: string, needle: string): number[] {
  if (!needle) return [];
  const hay = findText(text);
  const found: number[] = [];
  for (let at = hay.indexOf(needle); at >= 0; at = hay.indexOf(needle, at + needle.length)) found.push(at);
  return found;
}

/**
 * What each part of a message shows as text, in the order the page draws it:
 * the prompt, or the answer without its hidden markers, a plan card's
 * plan and a council card's title. Other tool cards are folded to one line and left out.
 */
function readable(message: Message): { part: number; text: string; command?: string }[] {
  const read = message.parts.flatMap((part, index): { part: number; text: string; command?: string }[] => {
    if (part.type === 'text') {
      const shown = message.role === 'user' ? promptText(part) : visibleAnswer(part.text, message.turnId);
      // Offsets in the text the rows cut (`shownText`): a settled answer's choices left it for the note.
      const text = settledText(message, part) ? partChoices(part, shown).text : shown;
      const proof = part.proof && message.role === 'assistant' ? readProof(text) : null;
      return [proof ? { part: index, text: `${proof.line}\n${proof.note}`, command: proof.command } : { part: index, text }];
    }
    if (part.type === 'tool') {
      const plan = planOf(part.name, part.input);
      return plan === null ? [] : [{ part: index, text: plan }];
    }
    if (part.type === 'council' || part.type === 'debate') return [{ part: index, text: fill(strings.council.title, { topic: part.topic }) }];
    return [];
  });
  // The note under the answer reads after its last part, so it counts as the part past them: its own entry, never
  // merged with a proof's or missing when the message ends on a tool, on the row that draws the message's end.
  const choices = messageChoices(message);
  // As drawn: the pill's count, then each choice and its other reading; the "or" between them is not read (`data-find-skip`).
  if (choices.length) read.push({ part: message.parts.length, text: [choicesLabel(choices.length), ...choices.flatMap(choice => (choice.other ? [choice.chosen, choice.other] : [choice.chosen]))].join('\n') });
  return read;
}

/**
 * Every occurrence of `query` in the thread, oldest first, without case. It
 * reads the messages, not the page, so a match in a message the window has not
 * drawn is still counted and can be jumped to.
 */
export function findHits(messages: readonly Message[], query: string): FindHit[] {
  const needle = findText(query.trim());
  if (!needle) return [];
  // A query is one line, so no occurrence spans two parts: counted part by part, they are the message's.
  return messages.flatMap((message) => {
    let nth = 0;
    return readable(message).flatMap(({ part, text }) =>
      occurrences(text, needle).map((at) => ({ messageId: message.id, nth: nth++, part, at })));
  });
}

/**
 * The words around one occurrence, for the find bar's list: a few words
 * before it, the match as written, a line's worth after it, on one line, cut
 * at word ends with an ellipsis where the text goes on.
 */
export function findExcerpt(message: Message, hit: Pick<FindHit, 'part' | 'at'>, query: string, before = 28, after = 72): { lead: string; match: string; tail: string } {
  const text = readable(message).find((entry) => entry.part === hit.part)?.text ?? '';
  const length = query.trim().length;
  const flat = (value: string) => value.replace(/\s+/g, ' ');
  let start = Math.max(0, hit.at - before);
  if (start > 0) { const space = text.indexOf(' ', start); if (space >= 0 && space < hit.at) start = space + 1; }
  let end = Math.min(text.length, hit.at + length + after);
  if (end < text.length) { const space = text.lastIndexOf(' ', end); if (space > hit.at + length) end = space; }
  return {
    lead: (start > 0 ? '…' : '') + flat(text.slice(start, hit.at)).trimStart(),
    match: text.slice(hit.at, hit.at + length),
    tail: flat(text.slice(hit.at + length, end)).trimEnd() + (end < text.length ? '…' : ''),
  };
}

/** What the page draws and a search does not read: marks of its own, and a table's header drawn again where a long table is cut. */
const SKIPPED = '[data-find-skip], .headed > .paragraph:first-child thead';

/** The ranges of `query` in the text drawn under `root`, without case, in reading order. */
export function findRanges(root: Node, query: string): Range[] {
  const needle = findText(query.trim());
  if (!needle) return [];
  const ranges: Range[] = [];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const text = findText(node.nodeValue ?? '');
    const first = text.indexOf(needle);
    if (first < 0 || node.parentElement?.closest(`.proof-output, .proof button, .proof .command, ${SKIPPED}`)) continue;
    for (let at = first; at >= 0; at = text.indexOf(needle, at + needle.length)) {
      const range = document.createRange();
      range.setStart(node, at);
      range.setEnd(node, at + needle.length);
      ranges.push(range);
    }
  }
  return ranges;
}

const ALL = 'boite-find';
const CURRENT = 'boite-find-current';
const MESSAGE_SEARCH = 'boite-message-search';

/** Palette results can name a command that the in-thread search leaves folded. */
export const revealProof = new WeakMap<HTMLElement, () => Promise<void>>();

/** The folds whose text stays in the page while closed (`data-fold`), each with what opens it: the note under an answer. */
export const revealFold = new WeakMap<HTMLElement, () => void>();

/** Opens the closed fold a match lands in, so the words found are seen; whether one opened. */
export function unfold(words: Range): boolean {
  const start = words.startContainer;
  const fold = (start instanceof Element ? start : start.parentElement)?.closest<HTMLElement>('[data-fold]');
  const open = fold && revealFold.get(fold);
  if (!open) return false;
  open();
  return true;
}

export function messageSearchPosition(message: Message, terms: MessageSearchTerm[]): { part: number; offset: number; command?: true } | undefined {
  for (const { part, text, command } of readable(message)) {
    const first = messageMatchRanges(text, terms)[0];
    if (command && terms.some(term => !messageMatchRanges(text, [term]).length && messageMatchRanges(command, [term]).length)) {
      return { part, offset: 0, command: true };
    }
    if (first) return { part, offset: first.start };
  }
}

/**
 * Marks a search's words in a row's text and returns the first, for the caller to bring into view: a long message
 * opens at its top, its words screens below. A part inside another matched part is read once, with it.
 */
export function paintMessageSearch(root: HTMLElement, terms: MessageSearchTerm[], selector = '[data-testid="text-part"], .part[data-kind="text"], .part[data-kind="choices"]'): Range | null {
  const ranges: Range[] = [];
  for (const part of root.querySelectorAll(selector)) {
    const outer = part.parentElement?.closest(selector);
    if (outer && root.contains(outer)) continue;
    const nodes: { node: Node; start: number; end: number }[] = [];
    let text = '';
    const walker = document.createTreeWalker(part, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const value = node.nodeValue ?? '';
      if (!value || node.parentElement?.closest(`.proof-output, .proof button, ${SKIPPED}`)) continue;
      nodes.push({ node, start: text.length, end: text.length + value.length });
      text += value;
    }
    let cursor = 0;
    for (const { start, end } of messageMatchRanges(text, terms)) {
      while (nodes[cursor]!.end <= start) cursor++;
      const first = nodes[cursor]!;
      while (nodes[cursor]!.end < end) cursor++;
      const last = nodes[cursor]!;
      const range = document.createRange();
      range.setStart(first.node, start - first.start);
      range.setEnd(last.node, end - last.start);
      ranges.push(range);
    }
  }
  if (typeof CSS !== 'undefined' && 'highlights' in CSS && typeof Highlight !== 'undefined') {
    if (ranges.length) CSS.highlights.set(MESSAGE_SEARCH, new Highlight(...ranges));
    else CSS.highlights.delete(MESSAGE_SEARCH);
  }
  return ranges[0] ?? null;
}

export function clearMessageSearch(): void {
  if (typeof CSS !== 'undefined' && 'highlights' in CSS) CSS.highlights.delete(MESSAGE_SEARCH);
}

/** Paints the matches with the CSS highlight API, which leaves the DOM alone. A browser without it paints nothing. */
export function paintFind(all: Range[], current: Range | null): void {
  const registry = typeof CSS !== 'undefined' && 'highlights' in CSS ? CSS.highlights : null;
  if (!registry || typeof Highlight === 'undefined') return;
  registry.set(ALL, new Highlight(...all));
  if (current) registry.set(CURRENT, new Highlight(current));
  else registry.delete(CURRENT);
}

export function clearFind(): void {
  const registry = typeof CSS !== 'undefined' && 'highlights' in CSS ? CSS.highlights : null;
  registry?.delete(ALL);
  registry?.delete(CURRENT);
}
