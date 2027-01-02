import { foldSearch } from '@boite/contracts';

/** A stretch of a text, by its code units. */
export interface Span { start: number; end: number }

const JOINED = /[\u0152\u0153\u00c6\u00e6]/g;
const apart = (pair: string): string => (pair.toLowerCase() === '\u0153' ? 'oe' : 'ae');

/** Without case, without accents, a joined letter as its two: how a search compares letters. */
export const bareText = (text: string): string => foldSearch(text.replace(JOINED, apart));

/**
 * The same text as `bareText`, each run of white space as one space, with where
 * every code unit of it was written: a fold changes lengths, and a match is
 * painted and quoted in the text itself. `at` is null when they are the same places.
 */
function foldText(text: string): { text: string; at: number[] | null } {
  if (!/[^\x00-\x7f]|\s\s/.test(text)) return { text: text.replace(/\s/g, ' ').toLowerCase(), at: null };
  let folded = '';
  const at: number[] = [];
  let start = 0;
  for (const letter of text) {
    const bare = /\s/.test(letter) ? (folded.endsWith(' ') ? '' : ' ') : letter > '\x7f' ? bareText(letter) : letter.toLowerCase();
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
