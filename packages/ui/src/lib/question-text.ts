/**
 * What an agent asks, cut in two: the question itself, which is the title of
 * its card and all that a line has room for, and what stands under it, as
 * Markdown. The core keeps the text as it was given; only what is shown is
 * cut. `crates/api/src/questions/told.rs` cuts the same way, and both are
 * held to `question-text.cases.json`.
 */
export type QuestionText = { head: string; body: string };

/** A line this short is all title. */
const TITLE = 160;
/** A sentence longer than this is no title for the rest: the whole text stands as one. */
const SENTENCE = 200;
const OPENS = '"\'“‘«„';
/** Words that end with a point and end no sentence. */
const SHORT = ['m', 'mr', 'mrs', 'dr', 'st', 'vs', 'cf', 'ex', 'fig', 'p'];

type Step = { at: number; text: number };

const long = (text: string): number => [...text].length;
const isSpace = (letter: string | undefined): boolean => letter !== undefined && /\s/.test(letter);

/** Which characters of a line stand in backticks. */
function coded(line: string): boolean[] {
  const inside = new Array<boolean>(line.length).fill(false);
  const runs = [...line.matchAll(/`+/g)];
  for (let open = 0; open < runs.length; open++) {
    const close = runs.findIndex((run, index) => index > open && run[0].length === runs[open]![0].length);
    if (close < 0) continue;
    inside.fill(true, runs[open]!.index, runs[close]!.index + runs[close]![0].length);
    open = close;
  }
  return inside;
}

/** The steps written inside a line, "1) ... 2) ...": where each begins, and where its words do. None when there is only one. */
function steps(line: string): Step[] {
  const code = coded(line);
  let sign = '', found: Step[] = [];
  for (const mark of line.matchAll(/(\d+)([.)])(?=\s)/g)) {
    const at = mark.index, number = Number(mark[1]);
    if (code[at] || (at > 0 && !isSpace(line[at - 1]))) continue;
    const before = line.slice(0, at);
    // One after a word is what the sentence ends with: "I did step 1. Now".
    const ends = mark[2] === '.' && /[\p{Alphabetic}\p{N}]\s*$/u.test(before);
    const isOpen = before.split('**').length % 2 === 0;
    // A "1." that nothing followed was no step.
    if (number === 1 && found.length < 2 && !ends && !isOpen) [sign, found] = [mark[2]!, []];
    if (number === found.length + 1 && mark[2] === sign) found.push({ at, text: at + mark[0].length });
  }
  return found.length > 1 ? found : [];
}

/** Whether the word before a point only looks like the end of a sentence: "1.", "e.g.", "M.". */
function goesOn(before: string): boolean {
  const word = before.split(/\s/).at(-1)!.replace(/^[^\p{L}\p{N}]+/u, '').toLowerCase();
  return /^\d{1,2}$/.test(word) || SHORT.includes(word) || /^\p{L}(\.\p{L})+$/u.test(word);
}

/** Where the title of a line ends: its first sentence, or a question soon after. */
function sentence(line: string): number {
  const code = coded(line);
  let first = 0;
  for (const mark of line.matchAll(/[.?!:](?=\s+(\S))/gu)) {
    const end = mark.index + 1, next = mark[1]!;
    if (code[mark.index] || !(/[\p{Lu}\p{N}]/u.test(next) || OPENS.includes(next))) continue;
    if (mark[0] === '.' && goesOn(line.slice(0, mark.index))) continue;
    // Bold that is still open would lose its end.
    if (line.slice(0, end).split('**').length % 2 === 0) continue;
    const size = long(line.slice(0, end));
    if (first === 0 && size > SENTENCE) break;
    if (first > 0 && size > TITLE) break;
    first ||= end;
    if (mark[0] === '?') return end;
  }
  return first || line.length;
}

/** A line without what makes it a title or an item in Markdown. */
function bare(line: string, keepsNumber: boolean): string {
  let plain = line.trim().replace(/^#{1,6}\s+/, '').replace(/^[-*+]\s+/, '');
  if (!keepsNumber) plain = plain.replace(/^1[.)]\s+/, '');
  const strong = /^\*\*(.+)\*\*$/.exec(plain);
  return strong && !strong[1]!.includes('**') ? strong[1]!.trim() : plain;
}

/** The steps of a line, each on a line of its own. */
const listed = (line: string, found: Step[]): string[] =>
  found.map((step, index) => `${index + 1}. ${line.slice(step.text, found[index + 1]?.at).trim()}`);

const numbered = (line: string, number: string): boolean => new RegExp(`^\\s*${number}[.)]\\s`).test(line);

/** What stands under the title, its steps as lists. */
function laid(lines: string[]): string {
  // What is written as a list already keeps its items, whatever is counted in them.
  const isList = lines.some((line) => numbered(line, '2'));
  const out: string[] = [];
  let fence = false;
  for (const line of lines) {
    const fenced = /^\s*(```|~~~)/.test(line);
    if (fenced) fence = !fence;
    const kept = fence || fenced || /^\s*[|>#]/.test(line) || (isList && numbered(line, '[1-9]\\d{0,8}'));
    const found = kept ? [] : steps(line);
    if (found.length === 0) { out.push(line); continue; }
    const before = line.slice(0, found[0]!.at).trim();
    if (before) out.push(before);
    out.push('', ...listed(line, found), '');
  }
  return out.join('\n').replace(/^\n+/, '').trimEnd();
}

export function questionText(text: string): QuestionText {
  const whole = text.replaceAll('\r\n', '\n').trim();
  const [line = '', ...lines] = whole.split('\n');
  if (/^(```|~~~|\|)/.test(line)) return { head: whole, body: '' };
  const found = steps(line);
  // A mark before them is no title.
  if (found[0] && /^[-*+# ]*$/.test(line.slice(0, found[0].at))) {
    // All of it is steps: the first is the title, and keeps its number since the others go on under it.
    const [head, ...others] = listed(line, found);
    return { head: head!, body: laid([...others, '', ...lines]) };
  }
  const end = lines.length > 0 || long(line) <= TITLE ? line.length : sentence(line);
  const cut = Math.min(end, found[0]?.at ?? line.length);
  const keepsNumber = lines.length === 0 || !numbered(line, '1') || lines.some((one) => numbered(one, '2'));
  return { head: bare(line.slice(0, cut), keepsNumber), body: laid([line.slice(cut).trim(), ...lines]) };
}

/** The question alone, for what tells it in a line. */
export const questionHead = (text: string): string => questionText(text).head;
