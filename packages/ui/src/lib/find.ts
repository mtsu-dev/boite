import { messageMatchRanges, type Message, type MessageSearchTerm } from '@boite/contracts';
import { promptText, readProof, visibleAnswer } from './answer-text';
import { featureOn } from './features.svelte';
import { bareText, drawnLines, needleOf, occurrences, UNREAD } from './find-text';
import { renderMarkdown } from './markdown';
import { paragraphBlocks } from './message-display';
import { planOf } from './plan';
import { choicesLabel } from './choices-label';
import { settledText } from './decisions-fence';
import { messageChoices, partChoices } from './unasked-choices';
import { fill, strings } from './strings';
import { sliceText, textSlices } from './timeline-rows';

/**
 * One occurrence of the query: in which message, which one there counting from
 * 0, in which of its parts and about where in that part's shown text: in the
 * slice that draws it, so a long message the timeline cut in several rows, or
 * a long answer cut in slices, is opened on the right row.
 */
export interface FindHit {
  messageId: string;
  nth: number;
  part: number;
  at: number;
}

/** Between two texts drawn apart: no query holds it, so no match runs from one to the other. */
const BREAK = '\0';

/**
 * What each part of a message shows as text, in the order the page draws it:
 * the prompt, or the answer without its hidden markers, a plan card's
 * plan and a council card's title. Other tool cards are folded to one line and left out.
 * From `markdown` on, the text is drawn as Markdown; without it, as it is written.
 */
interface Readable { part: number; text: string; markdown?: number; command?: string }
function readable(message: Message): Readable[] {
  const read = message.parts.flatMap((part, index): Readable[] => {
    if (part.type === 'text') {
      const shown = message.role === 'user' ? promptText(part) : visibleAnswer(part.text, message.turnId);
      // Offsets in the text the rows cut (`shownText`): a settled answer's choices left it for the note.
      const text = settledText(message, part) ? partChoices(part, shown).text : shown;
      const proof = part.proof && message.role === 'assistant' ? readProof(text) : null;
      return [proof ? { part: index, text: `${proof.line}${BREAK}${proof.note}`, markdown: proof.line.length + 1, command: proof.command }
        : { part: index, text, ...(message.role === 'user' ? {} : { markdown: 0 }) }];
    }
    if (part.type === 'tool') {
      const plan = planOf(part.name, part.input);
      return plan === null ? [] : [{ part: index, text: plan, markdown: 0 }];
    }
    if (part.type === 'council' || part.type === 'debate') return [{ part: index, text: fill(strings.council.title, { topic: part.topic }) }];
    return [];
  });
  // The note under the answer reads after its last part, so it counts as the part past them: its own entry, never
  // merged with a proof's or missing when the message ends on a tool, on the row that draws the message's end.
  const choices = messageChoices(message);
  // As drawn: the pill's count, then each choice and its other reading; the "or" between them is not read (`data-find-skip`).
  if (choices.length) read.push({ part: message.parts.length, text: [choicesLabel(choices.length), ...choices.flatMap(choice => (choice.other ? [choice.chosen, choice.other] : [choice.chosen]))].join(BREAK) });
  return read;
}

/** The words Markdown blocks draw, by source: a search of a streaming answer starts over at each word it writes. */
const drawn = new Map<string, string>();
const DRAWN_CHARS = 8_000_000;
let drawnChars = 0;

/** `headed`: the block starts with a table's header drawn again (`TextSlice.head`), which is not read twice. */
function drawnBlock(source: string, rich: boolean, headed: boolean): string {
  const key = (rich ? 'r' : 'p') + (headed ? 'h' : '') + '\n' + source;
  let text = drawn.get(key);
  if (text === undefined) {
    // A template's content is inert: nothing in it loads or runs.
    const template = document.createElement('template');
    template.innerHTML = renderMarkdown(source, rich, strings.common.copy);
    text = drawnLines(template.content, headed ? `${UNREAD}, thead` : UNREAD).map((line) => line.text).join(BREAK);
    drawnChars += key.length + text.length;
    if (drawnChars > DRAWN_CHARS) { drawn.clear(); drawnChars = key.length + text.length; }
    drawn.set(key, text);
  }
  return text;
}

/** One occurrence: where it is in `text`, the drawn text that holds it, and where that stands in the part (`FindHit.at`). */
interface Match { part: number; at: number; text: string; start: number; end: number }

/** The occurrences of `needle` in what a message draws, in reading order: a phrase runs across bold and links, and the address of a link is on no page. */
function matches(message: Message, needle: string): Match[] {
  const words = needle.match(/[\p{L}\p{N}]+/gu) ?? [];
  return readable(message).flatMap(({ part, text, markdown }) => {
    const plain = text.slice(0, markdown ?? text.length);
    const found: Match[] = occurrences(plain, needle).map(({ start, end }) => ({ part, at: start, text: plain, start, end }));
    if (markdown === undefined) return found;
    // Marks only split words and hide some: a text without the query's words is not drawn to be searched.
    const source = text.slice(markdown), bare = bareText(source).replace(/[*_~`\\]/g, '');
    if (!words.every((word) => bare.includes(word))) return found;
    const rich = featureOn('chat-artifacts') || featureOn('open-chat-links');
    for (const slice of textSlices(source)) {
      const drawnText = paragraphBlocks(sliceText(source, slice), false).map((block, index) => drawnBlock(block, rich, !!slice.head && index === 0)).join(BREAK);
      // Drawn and written lengths differ: the place only has to stay within the slice, whose row draws it.
      const last = (slice.end ?? source.length) - 1;
      for (const { start, end } of occurrences(drawnText, needle)) found.push({ part, at: markdown + Math.min(slice.start + start, last), text: drawnText, start, end });
    }
    return found;
  });
}

/**
 * Every occurrence of `query` in the thread, oldest first, without case or accents. It
 * reads the messages, not the page, so a match in a message the window has not
 * drawn is still counted and can be jumped to.
 */
export function findHits(messages: readonly Message[], query: string): FindHit[] {
  const needle = needleOf(query);
  if (!needle) return [];
  return messages.flatMap((message) => matches(message, needle).map(({ part, at }, nth) => ({ messageId: message.id, nth, part, at })));
}

export interface Excerpt { lead: string; match: string; tail: string }

/**
 * The words around each occurrence in a message, for the find bar's list: a
 * few words before it, the match as drawn, a line's worth after it, on one
 * line, cut at word ends with an ellipsis where the text goes on. The message
 * is searched once for all of them.
 */
export function findExcerpts(message: Message, query: string): (hit: Pick<FindHit, 'nth'>) => Excerpt {
  const found = matches(message, needleOf(query));
  return ({ nth }) => found[nth] ? excerpt(found[nth]) : { lead: '', match: '', tail: '' };
}

function excerpt(found: Match, before = 28, after = 72): Excerpt {
  const { text, start: from, end: to } = found;
  const flat = (value: string) => value.replace(/[\s\0]+/g, ' ');
  let start = Math.max(0, from - before);
  if (start > 0) { const space = text.indexOf(' ', start); if (space >= 0 && space < from) start = space + 1; }
  let end = Math.min(text.length, to + after);
  if (end < text.length) { const space = text.lastIndexOf(' ', end); if (space > to) end = space; }
  return {
    lead: (start > 0 ? '…' : '') + flat(text.slice(start, from)).trimStart(),
    match: text.slice(from, to),
    tail: flat(text.slice(to, end)).trimEnd() + (end < text.length ? '…' : ''),
  };
}

/** The ranges of `query` in the text drawn under `root`, without case or accents, in reading order. */
export function findRanges(root: Node, query: string): Range[] {
  const needle = needleOf(query);
  if (!needle) return [];
  const ranges: Range[] = [];
  for (const { text, nodes } of drawnLines(root, `${UNREAD}, .proof .command`)) {
    let at = 0;
    for (const { start, end } of occurrences(text, needle)) {
      while (at + 1 < nodes.length && nodes[at + 1]!.start <= start) at += 1;
      let last = at;
      while (last + 1 < nodes.length && nodes[last + 1]!.start < end) last += 1;
      const range = document.createRange();
      range.setStart(nodes[at]!.node, start - nodes[at]!.start);
      range.setEnd(nodes[last]!.node, end - nodes[last]!.start);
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
      if (!value || node.parentElement?.closest(UNREAD)) continue;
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
