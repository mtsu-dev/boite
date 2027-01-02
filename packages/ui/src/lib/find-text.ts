import { foldSearch } from '@boite/contracts';

/** A stretch of a text, by its code units. */
export interface Span { start: number; end: number }

const JOINED = /[\u0152\u0153\u00c6\u00e6]/g;
const apart = (pair: string): string => (pair.toLowerCase() === '\u0153' ? 'oe' : 'ae');

/** Without case, without accents, a joined letter as its two, a final sigma as any other: how a search compares letters. */
export const bareText = (text: string): string => foldSearch(text.replace(JOINED, apart)).replace(/\u03c2/g, '\u03c3');

/**
 * The same text as `bareText`, each run of white space as one space, with where
 * every code unit of it was written: a fold changes lengths, and a match is
 * painted and quoted in the text itself. `at` is null when they are the same places.
 */
function foldText(text: string): { text: string; at: number[] | null } {
  if (!/[^\x00-\x7f]|\s\s/.test(text)) return { text: text.replace(/\s/g, ' ').toLowerCase(), at: null };
  let folded = '';
  const at: number[] = [];
  let start = 0, spaced = false;
  for (const letter of text) {
    const space = /\s/.test(letter);
    const bare = space ? (spaced ? '' : ' ') : letter > '\x7f' ? bareText(letter) : letter.toLowerCase();
    spaced = space;
    for (let unit = 0; unit < bare.length; unit += 1) at.push(start);
    folded += bare;
    start += letter.length;
  }
  return { text: folded, at };
}

/** What `occurrences` looks for: the query on one line, folded. Empty for a query that says nothing. */
export const needleOf = (query: string): string => foldText(query.trim()).text;

/** Every place `needle` (`needleOf`) stands in `text`, as written there, its accents with it. */
export function occurrences(text: string, needle: string): Span[] {
  // Most texts hold no match: the places of their letters are worked out for those that do.
  if (!needle || !bareText(text).replace(/\s+/g, ' ').includes(needle)) return [];
  const { text: hay, at } = foldText(text);
  const found: Span[] = [];
  for (let from = hay.indexOf(needle); from >= 0; from = hay.indexOf(needle, from + needle.length)) {
    let to = from + needle.length;
    if (!at) { found.push({ start: from, end: to }); continue; }
    // Half of a joined letter is the whole sign on the page.
    while (to < at.length && at[to] === at[to - 1]) to += 1;
    found.push({ start: at[from]!, end: at[to] ?? text.length });
  }
  return found;
}

/**
 * What the page draws that a search leaves out: what a click opens, the controls in the text, a table's header drawn
 * again where a long table is cut, a formula, a diagram or a page, and the one of a block's drawing and its source that is hidden.
 */
export const UNREAD = '.proof-output, .proof button, .code-block > .copy, [data-find-skip], .headed > .paragraph:first-child thead, .md-math, .md-mermaid, .md-view, .md-diagram-bar, .md-native[data-view="diagram"] > pre, .md-native[data-view="code"] > .md-native-figure';
/** The elements whose words run on from those around them: any other starts a line of its own. */
const RUNS_ON = 'a, abbr, b, bdi, code, del, em, i, kbd, mark, s, small, span, strong, sub, sup, u, .incident-link';

interface DrawnLine { text: string; nodes: { node: Node; start: number }[] }

/** The text drawn under `root`, block by block: words in bold or in a link belong to the sentence they stand in. */
export function drawnLines(root: Node, unread = UNREAD): DrawnLine[] {
  const lines: DrawnLine[] = [];
  let block: Element | null | undefined;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (node instanceof Element) {
      if (node.localName === 'br' || node.matches(unread)) block = undefined;
      continue;
    }
    const text = node.nodeValue;
    if (!text || node.parentElement?.closest(unread)) continue;
    let around = node.parentElement;
    while (around && around !== root && around.matches(RUNS_ON)) around = around.parentElement;
    if (block === undefined || around !== block) lines.push({ text: '', nodes: [] });
    block = around;
    const line = lines.at(-1)!;
    line.nodes.push({ node, start: line.text.length });
    line.text += text;
  }
  return lines;
}
