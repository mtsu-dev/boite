import { ITEM, LIST_CONT } from './markdown';
import { closesFence, fenceLanguage, openFence, type Fence } from './fences';

/** Complete lines drawn together: a new word lays out this many at most, whatever was written before them. */
const SETTLED_LINES = 16;
const CODE = '`[^`\\n]+`';
/** A `code` span, or `*`, `**` or `***` round words and code, closed on their line. No lookbehind: Safari before 16.4 has none. */
const CLOSED = new RegExp(`${CODE}|(\\*{1,3})(?![\\s*])(?:[^*\`\\\\\\n]|${CODE})+\\1(?![*\\p{L}\\p{N}])`, 'gu');
const STUCK = /[*\\\p{L}\p{N}]$/u;

/**
 * Cuts what a line closed in itself out of it, as the odd pieces: what its finished block draws the same. Marks that
 * touch a letter outside of them, or a space inside, wait for the block, whose grammar alone can tell.
 */
function cut(text: string): string[] {
  const pieces: string[] = [];
  let from = 0;
  CLOSED.lastIndex = 0;
  for (let found = CLOSED.exec(text); found; found = CLOSED.exec(text)) {
    const [span, marks] = found, at = found.index;
    if (marks && (STUCK.test(text.slice(Math.max(0, at - 2), at)) || /\s/.test(span.at(-marks.length - 1)!))) { CLOSED.lastIndex = at + marks.length; continue; }
    pieces.push(text.slice(from, at), span);
    from = CLOSED.lastIndex;
  }
  return [...pieces, text.slice(from)];
}

/** A line that may still close a fence. */
const MARKS = /^\s*(`+|~+)\s*$/;

/** A stretch of the block an answer is writing: text as it was typed, or the code of a fence. */
export interface DraftPart {
  /** The language of a fence ('' when it names none), or null for text. */
  fence: string | null;
  /** Its lines in runs, of which only the last still changes. A run is cut at its closed spans (`cut`), the odd pieces. */
  runs: string[][];
}

/**
 * The unfinished block of an answer as it is drawn while it grows, read a
 * complete line at a time. Without it, every word of a block of 2,000 lines
 * laid all of them out again. A fence that opens at the margin is code from its
 * first line, as its finished block will be: under a list item or in a quote it stays text.
 */
export class DraftParts {
  #closed: DraftPart[] = [];
  #settled: string[][] = [];
  #fence: Fence | null = null;
  /** Whether `#fence` is drawn as code, or is lines of a list item. */
  #code = false;
  #inList = false;
  #read = 0;
  #from = 0;
  #lines = 0;

  /** `text` starts with every complete line it had at the last call. */
  read(text: string): DraftPart[] {
    for (let end = text.indexOf('\n', this.#read); end >= 0; end = text.indexOf('\n', this.#read)) this.#line(text, this.#read, end + 1);
    const line = text.slice(this.#read);
    // A line that may open or close a fence waits for its end: its marks are not content.
    const marks = this.#code ? MARKS.exec(line)?.[1]?.[0] === this.#fence!.marker[0] : this.#opens(line) !== null;
    const tail = text.slice(this.#from, marks ? this.#read : undefined).trimEnd();
    if (!this.#code && !this.#settled.length && !tail) return this.#closed.slice();
    return [...this.#closed, this.#part(tail)];
  }

  #line(text: string, start: number, next: number): void {
    const line = text.slice(start, next - 1);
    this.#read = next;
    if (this.#fence) {
      if (closesFence(line, this.#fence)) {
        if (this.#code) { this.#close(text.slice(this.#from, start), next); return; }
        this.#fence = null;
      }
    } else {
      const fence = this.#opens(line);
      if (fence) {
        if (this.#settled.length || start > this.#from) this.#close(text.slice(this.#from, start), next);
        this.#from = next;
        this.#fence = fence;
        this.#code = true;
        return;
      }
      this.#fence = openFence(line);
      this.#inList = ITEM.test(line) || (this.#inList && LIST_CONT.test(line));
    }
    this.#lines += 1;
    if (this.#lines < SETTLED_LINES) return;
    this.#settled.push(this.#pieces(text.slice(this.#from, next)));
    this.#from = next;
    this.#lines = 0;
  }

  /** The fence this line opens at the margin. */
  #opens(line: string): Fence | null {
    return this.#fence || ITEM.test(line) || (this.#inList && LIST_CONT.test(line)) ? null : openFence(line);
  }

  #close(rest: string, next: number): void {
    this.#closed.push(this.#part(rest.trimEnd()));
    this.#settled = [];
    this.#fence = null;
    this.#code = this.#inList = false;
    this.#from = next;
    this.#lines = 0;
  }

  #part(tail: string): DraftPart {
    return { fence: this.#code ? fenceLanguage(this.#fence!) : null, runs: [...this.#settled, this.#pieces(tail)] };
  }

  #pieces(lines: string): string[] {
    const text = lines.replaceAll('\r\n', '\n');
    if (!this.#code) return cut(text);
    return [this.#fence!.indent ? text.replace(new RegExp(`^ {0,${this.#fence!.indent}}`, 'gm'), '') : text];
  }
}
