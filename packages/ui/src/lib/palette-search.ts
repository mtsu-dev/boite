import { foldSearch, foldsInPlace, originalSearchRange, type SearchRange } from '@boite/contracts';

export type FieldName = 'title' | 'project' | 'model' | 'branch' | 'pr' | 'machine' | 'parent' | 'status' | 'keywords';
export type ThreadField = { field: FieldName; text: string };
export type MatchHint = { field: Exclude<FieldName, 'title'>; text: string; ranges: SearchRange[] };

const penalties: Record<FieldName, number> = { title: 0, project: 9, model: 15, branch: 22, pr: 22, machine: 28, parent: 30, status: 34, keywords: 34 };

interface Word extends SearchRange { value: string }
function wordsOf(text: string, folded = foldSearch(text)): Word[] {
  const pattern = /[\p{Lu}]?[\p{Ll}\p{M}]+|\p{Lu}+(?=\p{Lu}\p{Ll}|[^\p{L}]|$)|\p{N}+|\p{L}+/gu;
  const aligned = foldsInPlace(text, folded);
  const words: Word[] = [];
  for (let match = pattern.exec(text); match; match = pattern.exec(text)) {
    const start = match.index, end = start + match[0].length;
    words.push({ value: aligned ? folded.slice(start, end) : foldSearch(match[0]), start, end });
  }
  return words;
}

/** A text a thread is found by. It keeps its words from one letter typed to the next, and `shared` ones serve many threads. */
export class SearchText implements ThreadField {
  #folded?: string;
  #words?: Word[];
  constructor(readonly field: FieldName, readonly text: string, readonly shared = false) {}
  get folded(): string { return this.#folded ??= foldSearch(this.text); }
  get words(): readonly Word[] { return this.#words ??= wordsOf(this.text, this.folded); }
}

function oneEdit(a: string, b: string): boolean {
  if (a.length < 3 || Math.abs(a.length - b.length) > 1) return false;
  const firstSwap = a[0] === b[1] && a[1] === b[0] && a.slice(2) === b.slice(2);
  if (a[0] !== b[0]) return firstSwap;
  let i = 1;
  while (i < a.length && a[i] === b[i]) i++;
  if (a.length < b.length) return a.slice(i) === b.slice(i + 1);
  if (a.length > b.length) return a.slice(i + 1) === b.slice(i);
  return a.slice(i + 1) === b.slice(i + 1)
    || (a[i] === b[i + 1] && a[i + 1] === b[i] && a.slice(i + 2) === b.slice(i + 2));
}

interface FieldMatch extends SearchRange { score: number; /** A word of it is only found one letter away. */ typo?: boolean }
const rangeOf = ({ start, end }: FieldMatch): SearchRange => ({ start, end });
/** What an exact phrase is worth, before its field's penalty: nothing lands better. */
const BEST_SCORE = 115;
/** What a word one letter away is worth. */
const TYPO_SCORE = 67;
/** A word looked for. A pure number names a PR (or another number) exactly. */
interface Token { value: string; number: boolean }
interface Term { needle: string; exact: boolean; tokens: Token[] }

function matchTerm({ needle, exact, tokens }: Term, text: SearchText): FieldMatch | null {
  if (!exact && tokens.length === 1 && tokens[0]!.value === needle) return bestWord(tokens[0]!, text);
  const literal = text.folded.indexOf(needle);
  if (literal >= 0) return { score: exact ? BEST_SCORE : 108, ...originalSearchRange(text.text, text.folded, literal, literal + needle.length) };
  if (exact || tokens.length === 0) return null;
  const parts: FieldMatch[] = [];
  for (const token of tokens) {
    const part = bestWord(token, text);
    if (!part) return null;
    parts.push(part);
  }
  return {
    score: Math.min(...parts.map(part => part.score)) - 5,
    start: Math.min(...parts.map(part => part.start)), end: Math.max(...parts.map(part => part.end)),
    typo: parts.some(part => part.typo),
  };
}

function bestWord({ value: needle, number }: Token, text: SearchText): FieldMatch | null {
  // One letter is never a typo of another, nor several words joined.
  if (needle.length === 1 && !text.folded.includes(needle)) return null;
  const { words } = text;
  let best: FieldMatch | null = null;
  for (let index = 0; index < words.length; index++) {
    const word = words[index]!, { value } = word;
    // The start of a word is found: a longer one lands no better.
    if (best && best.score >= 90 && value.length > needle.length) continue;
    if (value === needle) {
      if (index === 0) return { score: 105, start: word.start, end: word.end };
      if (!best || best.score < 100) best = { score: 100, start: word.start, end: word.end };
    } else if (!number) {
      const at = value.indexOf(needle);
      const score = at > 0 ? 72 : at < 0 ? TYPO_SCORE : index === 0 ? 94 : 90;
      if ((!best || best.score < score) && (at >= 0 || oneEdit(needle, value))) {
        const { start, end } = at < 0 ? { start: 0, end: word.end - word.start } : originalSearchRange(text.text.slice(word.start, word.end), value, at, at + needle.length);
        best = { score, start: word.start + start, end: word.start + end, typo: at < 0 };
      }
      let joined = value;
      for (let next = index + 1; next < words.length && joined.length < needle.length && needle.startsWith(joined); next++) {
        const tail = words[next]!;
        joined += tail.value;
        if (joined === needle && (!best || best.score < 93)) best = { score: 93, start: word.start, end: tail.end };
      }
    }
  }
  return best;
}

export function mergeSearchRanges(ranges: SearchRange[]): SearchRange[] {
  const merged: SearchRange[] = [];
  for (const { start, end } of ranges.sort((a, b) => a.start - b.start || b.end - a.end)) {
    const last = merged.at(-1);
    if (last && last.end >= start) last.end = Math.max(last.end, end);
    else merged.push({ start, end });
  }
  return merged;
}

export interface ThreadMatch { titleRanges: SearchRange[]; matchHint?: MatchHint }

/** What a query finds in the conversations: how well each answers, then, for the few that are drawn, where. Null when a word is nowhere. */
export class ThreadMatcher {
  readonly #terms: readonly Term[];
  readonly #shared: readonly Map<SearchText, FieldMatch | null>[];

  constructor(query: string) {
    this.#terms = Array.from(query.matchAll(/"([^"]*)"|([^\s"]+)/gu), (match): Term => {
      const raw = (match[1] ?? match[2] ?? '').trim().replace(/^#(?=\d)/u, '');
      return { needle: foldSearch(raw), exact: match[1] !== undefined, tokens: wordsOf(raw).map(({ value }) => ({ value, number: /^\d+$/u.test(value) })) };
    }).filter(term => term.needle.length > 0);
    this.#shared = this.#terms.map(() => new Map());
  }

  #answer(term: number, text: SearchText): FieldMatch | null {
    if (!text.shared) return matchTerm(this.#terms[term]!, text);
    const known = this.#shared[term]!;
    let match = known.get(text);
    if (match === undefined) known.set(text, match = matchTerm(this.#terms[term]!, text));
    return match;
  }

  /** The text a word lands in best, the first of equals. */
  #best(term: number, texts: readonly SearchText[]): { text: SearchText; match: FieldMatch; score: number } | null {
    let found: SearchText | undefined, match: FieldMatch | undefined, score = -Infinity;
    for (const text of texts) {
      const penalty = penalties[text.field];
      if (BEST_SCORE - penalty <= score) continue;
      const answer = this.#answer(term, text);
      if (answer && answer.score - penalty > score) { found = text; match = answer; score = answer.score - penalty; }
    }
    return found && match ? { text: found, match, score } : null;
  }

  score(texts: readonly SearchText[]): number | null {
    let sum = 0;
    for (let term = 0; term < this.#terms.length; term++) {
      const best = this.#best(term, texts);
      if (!best) return null;
      sum += best.score;
    }
    return this.#terms.length === 0 ? null : sum / this.#terms.length;
  }

  /** A word of the query is only found one letter away. */
  guessed(texts: readonly SearchText[]): boolean {
    return this.#terms.some((_, term) => this.#best(term, texts)?.match.typo);
  }

  match(texts: readonly SearchText[]): ThreadMatch | null {
    const titles = texts.filter(text => text.field === 'title'), titleRanges: SearchRange[] = [];
    let hint: MatchHint | undefined;
    for (let term = 0; term < this.#terms.length; term++) {
      const best = this.#best(term, texts), title = this.#best(term, titles);
      if (!best) return null;
      const { field, text } = best.text;
      if (title && (field === 'title' || title.score >= 90)) titleRanges.push(rangeOf(title.match));
      else if (hint?.field === field && hint.text === text) hint.ranges.push(rangeOf(best.match));
      else if (field !== 'title' && (!hint || hint.field === 'project')) hint = { field, text, ranges: [rangeOf(best.match)] };
    }
    return this.#terms.length === 0 ? null : { titleRanges: mergeSearchRanges(titleRanges), ...(hint ? { matchHint: { ...hint, ranges: mergeSearchRanges(hint.ranges) } } : {}) };
  }
}

export function matchThreadFields(query: string, fields: readonly ThreadField[]): ThreadMatch | null {
  return new ThreadMatcher(query).match(fields.map(({ field, text }) => new SearchText(field, text)));
}
