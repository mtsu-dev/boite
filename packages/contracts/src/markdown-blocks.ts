import { openFence } from './fences';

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

export function displayMathBlock(lines: string[], start: number): { tex: string; source: string; end: number } | null {
  const first = (lines[start] ?? '').trim();
  const close = first.startsWith('$$') ? '$$' : first.startsWith('\\[') ? '\\]' : null;
  if (!close) return null;
  for (let end = start; end < lines.length; end++) {
    const line = (lines[end] ?? '').trim();
    if (!line.endsWith(close) || (end === start && line.length < 4)) continue;
    const source = lines.slice(start, end + 1).map(text => text.trim()).join('\n');
    const tex = source.slice(2, -2).trim();
    // `$$a$$ and $$b$$` on one line is two formulas in a paragraph, not one from `a` to `b`.
    if (!tex || tex.includes(close === '$$' ? '$$' : '\\]')) return null;
    return { tex, source, end };
  }
  return null;
}

/** Paragraph boundaries for inline code in answers. A list item can continue on indented lines. */
export function inlineGroups(lines: string[], code: boolean[]): number[] {
  const groups: number[] = [];
  let group = 0, list = false;
  for (let i = 0; i < lines.length; i++) {
    const line = i === 0 || !lines[i - 1]!.trim() ? paragraphStart(lines[i]!) : lines[i]!;
    if (code[i] || !line.trim() || HEADING.test(line) || QUOTE.test(line) || RULE.test(line)) {
      list = false;
      group++;
      continue;
    }
    const math = displayMathBlock(lines, i);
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
  return groups;
}
