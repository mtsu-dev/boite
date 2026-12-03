/**
 * Where `boite mochi remember` puts its line in MEMORY.md or a notebook with
 * `--replace` or `--section`, for the core (`agents/memory.ts`,
 * `agents/notebooks.ts`) and the in-memory client alike. Without either, the
 * line goes at the end and neither calls this. Also the notebooks' names and
 * limits, and what `agents.memory.recall` answers.
 */

/** The matching lines a refused `--replace` cites, and how much of each. */
const CITED_MAX = 10;
const CITED_CHARS = 200;

/** What one `boite mochi remember` line may hold, in MEMORY.md or a notebook. */
export const AGENT_NOTE_MAX = 1_000;

/**
 * What one notebook of a mochi's brain (`notebooks/<name>.md`) may hold, in
 * characters. A turn never reads it by itself, so it holds twice what
 * MEMORY.md does: another mochi's whole MEMORY.md fits in one.
 */
export const AGENT_NOTEBOOK_MAX = 32_000;
/** The notebooks one mochi keeps. */
export const AGENT_NOTEBOOKS_MAX = 30;
/** A notebook's name, in characters. */
export const AGENT_NOTEBOOK_NAME_MAX = 40;
/** The hits `agents.memory.recall` answers by default, and at most. */
export const AGENT_RECALL_DEFAULT = 20;
export const AGENT_RECALL_MAX = 100;

/** One notebook of a mochi's brain, as `agents.notebooks.list` lists it. */
export interface AgentNotebook {
  /** Its name: the file `notebooks/<name>.md` of the brain. */
  name: string;
  /** What it covers: its first heading or first line, less its name, cut short; '' when it says nothing more. */
  about: string;
  characters: number;
  path: string;
  updatedAt: number;
}
export interface AgentNotebookText extends AgentNotebook { text: string }

/** One excerpt `agents.memory.recall` found, with where it comes from and when. */
export interface AgentRecallHit {
  /** A notebook's line, a line of `memories-archive.md`, a message of the mochi's earlier conversations, or a final answer of a thread on its desk. */
  source: 'notebook' | 'archive' | 'conversation' | 'desk';
  /** The notebook's name, or the thread's id. */
  where: string;
  /** A desk thread's title: data from that thread. */
  title?: string;
  role?: 'user' | 'assistant';
  /** The message's time, or the day its line or the heading above it carries; null when nothing dates it. */
  at: number | null;
  snippet: string;
  score: number;
}

/** Device names Windows reserves in every folder: `con.md` cannot be created there. */
const RESERVED = /^(con|prn|aux|nul|com\d|lpt\d)$/;

/**
 * The notebook `raw` names: trimmed, lowercase, spaces made hyphens; letters,
 * digits, `-` and `_` only, so no path separator, dot or drive letter reaches
 * the file name. Refused with what is expected otherwise.
 */
export function notebookName(raw: string): { name: string } | { refused: string } {
  const name = raw.normalize('NFC').trim().toLowerCase().replace(/\s+/g, '-');
  const expected = `a notebook name of 1 to ${AGENT_NOTEBOOK_NAME_MAX} letters, digits, - or _, starting with a letter or digit`;
  if (!name || name.length > AGENT_NOTEBOOK_NAME_MAX || !/^[\p{L}\p{N}][\p{L}\p{M}\p{N}_-]*$/u.test(name)) return { refused: `domain: expected ${expected}, got ${JSON.stringify(raw.slice(0, 80))}` };
  if (RESERVED.test(name)) return { refused: `domain: ${JSON.stringify(name)} is a name Windows reserves; choose another` };
  return { name };
}

export interface MemoryPlacement {
  /** The start of the one line the new one replaces; zero or several such lines refuse the note. */
  replace?: string;
  /** The heading the new line goes under, `## <title>`; missing, the line goes at the end. */
  section?: string;
}

export type MemoryNoted =
  | { memory: string; replaced: string | null; section: boolean }
  | { refused: string; field: 'replace' | 'section' };

/** A note's own words: `- 2026-11-15 Nightly locale` reads `Nightly locale`. */
function noteWords(line: string): string {
  return line.replace(/^\s*[-*+]\s+/, '').replace(/^\d{4}-\d{2}-\d{2}:?\s+/, '');
}

const HEADING = /^(#{1,6})\s+(.*?)[\s#]*$/;

/** The line of the first heading `title` names (`Suivi`, `## Suivi` and `suivi` alike), or -1. */
export function memoryHeading(lines: readonly string[], title: string): number {
  const wanted = title.trim().replace(/^#+\s*/, '').toLowerCase();
  return wanted ? lines.findIndex(line => HEADING.exec(line)?.[2]?.toLowerCase() === wanted) : -1;
}

/**
 * MEMORY.md with `entry` (one line, no newline) placed. A line matches
 * `replace` when it starts with it, or its words do once its bullet and date
 * are left out; headings never match.
 */
export function placeMemoryNote(memory: string, entry: string, placement: MemoryPlacement, file = 'MEMORY.md', reader = 'boite mochi memory'): MemoryNoted {
  const lines = memory.length ? memory.replace(/\n$/, '').split('\n') : [];
  let at = lines.length;
  let replaced: string | null = null;
  if (placement.replace !== undefined) {
    const start = placement.replace.trim();
    if (!start) return { refused: '--replace needs the start of the line to replace', field: 'replace' };
    const found = lines.flatMap((line, index) => !HEADING.test(line) && (line.trimStart().startsWith(start) || noteWords(line).startsWith(start)) ? [index] : []);
    if (found.length === 0) return { refused: `no line of ${file} starts with ${JSON.stringify(start)}; nothing was written (${reader} reads the file)`, field: 'replace' };
    if (found.length > 1) {
      const cited = found.slice(0, CITED_MAX).map(index => `  ${JSON.stringify(lines[index]!.slice(0, CITED_CHARS))}`);
      const more = found.length > CITED_MAX ? [`  and ${found.length - CITED_MAX} more`] : [];
      return { refused: [`${found.length} lines of ${file} start with ${JSON.stringify(start)}; nothing was written. Give more of the start of the one to replace:`, ...cited, ...more].join('\n'), field: 'replace' };
    }
    at = found[0]!;
    replaced = lines[at]!;
    lines.splice(at, 1);
  }
  let section = false;
  if (placement.section !== undefined) {
    if (!placement.section.trim().replace(/^#+\s*/, '')) return { refused: '--section needs the title of a heading', field: 'section' };
    const heading = memoryHeading(lines, placement.section);
    if (heading < 0) at = lines.length;
    else {
      section = true;
      const level = HEADING.exec(lines[heading]!)![1]!.length;
      // The section runs to the next heading of its level or above; the line goes after its last nonblank line.
      let end = heading + 1;
      while (end < lines.length && !((HEADING.exec(lines[end]!)?.[1]?.length ?? 7) <= level)) end += 1;
      while (end > heading + 1 && !lines[end - 1]!.trim()) end -= 1;
      at = end;
    }
  }
  lines.splice(at, 0, entry);
  return { memory: `${lines.join('\n')}\n`, replaced, section };
}

