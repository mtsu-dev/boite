import { FenceScan, openFence } from './fences';

export const HEADING = /^(#{1,6})\s+(\S.*)/;
export const RULE = /^\s*(?:-{3,}|\*{3,}|_{3,})\s*$/;
export const ITEM = /^(\s*)(?:[-*+]|(\d+)([.)]))\s+(.*)/;
export const LIST_CONT = /^\s{2,}\S/;
/** A quoted line: its text is a document of its own once the mark is off (readQuote). */
export const QUOTE = /^\s*>\s?(.*)/;

export function tableDelimiter(line: string): boolean {
  const cells = line.trim().replace(/^\||\|$/g, '').split('|');
  return cells.every(cell => /^:?-+:?$/.test(cell.trim()));
}

// Keep the indent that determines list nesting or the opening of a fence.
export function paragraphStart(line: string): string {
  const trimmed = line.trimStart();
  return openFence(trimmed) || ITEM.test(line) ? line : trimmed;
}

// Readers visit lines in order. Remember each delimiter's next occurrence,
// including a failed search, so unfinished formulas never rescan the tail.
export function displayMathReader(lines: string[]) {
  const dollars = { token: '$$', row: -1, closes: false };
  const brackets = { token: '\\]', row: -1, closes: false };
  return (start: number) => {
    const first = lines[start]!.trim();
    const marker = first.startsWith('$$') ? dollars : first.startsWith('\\[') ? brackets : null;
    if (!marker) return null;
    const { token } = marker;
    let end = start;
    if (first.length < 4 || !first.endsWith(token)) {
      if (first.slice(2).includes(token)) return null;
      if (marker.row <= start) {
        marker.closes = false;
        for (marker.row = start + 1; marker.row < lines.length; marker.row++) {
          const line = lines[marker.row]!.trim();
          if (!line.includes(token)) continue;
          // An internal delimiter rules out a single display formula.
          marker.closes = line.endsWith(token) && !line.slice(0, -2).includes(token);
          break;
        }
      }
      if (!marker.closes) return null;
      end = marker.row;
    }
    const source = lines.slice(start, end + 1).map(text => text.trim()).join('\n');
    const tex = source.slice(2, -2).trim();
    return tex && !tex.includes(token) ? { tex, source, end } : null;
  };
}

/** Paragraph boundaries for inline code in answers. A list item can continue on indented lines. */
export function inlineGroups(lines: string[]) {
  const code = Array<boolean>(lines.length).fill(false);
  const fences = new FenceScan();
  const groups: number[] = [];
  const readMath = displayMathReader(lines);
  let group = 0, list = false;
  for (let i = 0; i < lines.length; i++) {
    const line = i === 0 || !lines[i - 1]!.trim() ? paragraphStart(lines[i]!) : lines[i]!;
    // Consume a whole block before interpreting any more markers.
    code[i] = fences.line(lines[i]!) || fences.inside;
    if (code[i] || !line.trim() || HEADING.test(line) || QUOTE.test(line) || RULE.test(line)) {
      list = false;
      group++;
      continue;
    }
    const math = readMath(i);
    if (math) {
      code.fill(true, i, math.end + 1);
      i = math.end;
      list = false;
      group++;
      continue;
    }
    const item = ITEM.test(line);
    if (!item && line.includes('|') && tableDelimiter(lines[i + 1] ?? '')) {
      i++;
      while (lines[i + 1]?.includes('|')) i++;
      list = false;
      group++;
      continue;
    }
    if (item) { group++; list = true; }
    else if (list && !LIST_CONT.test(line)) { group++; list = false; }
    groups[i] = group;
  }
  return { code, groups };
}
