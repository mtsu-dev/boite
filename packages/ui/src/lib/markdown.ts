import { inline, mathHtml } from './markdown-inline';
import { FenceScan, closesFence, fenceLanguage, openFence, type Fence } from './fences';
import { workerIdle } from './worker-idle';
/**
 * The markdown an agent answer needs: paragraphs, headings, nested and task
 * lists, block quotes, tables, rules, fenced and inline code, bold, italic,
 * strikethrough, links. Inline structure follows CommonMark; rendered text and
 * attributes are escaped. No images: a `data:` picture arrives as a tool document,
 * and an answer never fetches a remote one.
 *
 * A closed ```` ```mermaid ```` or ```` ```view ```` block and math between
 * `$$…$$`, `\[…\]`, `\(…\)` or in a ```` ```math ```` block become marked
 * elements that hold their source (`md-mermaid`, `md-view`, `md-math`);
 * so do ```` ```steps ````, ```` ```options ````, ```` ```bars ````,
 * ```` ```stats ```` and ```` ```decisions ```` in rich rendering (`md-native`).
 * `lib/rich-markdown.ts` draws them once they are in the page. A ```` ```html ````
 * block stays code. A single `$` is never math: prices and `$PATH` stay text.
 */

function escape(text: string): string {
  return text
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}


// A closing run of `#` after a space is not part of the title.
export const HEADING = /^(#{1,6})\s+(.+?)(?:\s+#+)?\s*$/;

/** The anchor a heading titled `title` gets: what a `#fragment` link to it names. */
function headingId(title: string): string {
  return title.toLowerCase().replace(/[^\p{L}\p{N}_ -]/gu, '').trim().replace(/\s+/g, '-');
}

/**
 * Where the heading whose anchor is `id` starts in `text`, -1 when none: a
 * link to it in one slice of an answer cut in rows (lib/timeline-rows.ts)
 * opens the slice that holds it, read on the whole answer as it is now.
 */
export function headingAt(text: string, id: string): number {
  const fences = new FenceScan();
  for (let start = 0; start < text.length;) {
    const end = text.indexOf('\n', start);
    // A quoted heading is rendered with its anchor too (`readQuote`): its marks come off first.
    let line = text.slice(start, end < 0 ? undefined : end);
    for (let quoted = QUOTE.exec(line); quoted; quoted = QUOTE.exec(line)) line = quoted[1] ?? '';
    if (!fences.line(line) && !fences.inside) {
      const heading = HEADING.exec(line);
      if (heading && headingId(heading[2] ?? '') === id) return start;
    }
    if (end < 0) break;
    start = end + 1;
  }
  return -1;
}
export const RULE = /^\s*(?:-{3,}|\*{3,}|_{3,})\s*$/;
export const ITEM = /^(\s*)(?:[-*+]|(\d+)([.)]))\s+(.*)\r?$/;
export const LIST_CONT = /^\s{2,}\S/;
const TASK = /^\[([ xX])\]\s+(.*)$/;
/** A quoted line: its text is a document of its own once the mark is off (`readQuote`). */
export const QUOTE = /^\s*>\s?(.*)$/;
const TABLE_DELIMITER = /^\s*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|?\s*$/;

export interface ListMarker {
  indent: number;
  delimiter: string | undefined;
}

interface ListLine extends ListMarker {
  ordinal: string | undefined;
  text: string;
}

export function listLine(line: string): ListLine | null {
  const item = ITEM.exec(line);
  return item ? { indent: item[1]!.length, ordinal: item[2], delimiter: item[3], text: item[4]! } : null;
}

export function continuesOrderedList(list: ListMarker, item: ListMarker): boolean {
  return list.delimiter !== undefined
    && (item.indent > list.indent || (item.indent === list.indent && item.delimiter === list.delimiter));
}

/** Strip outside space without changing the nesting of a list or the indent of a fence. */
export function blockText(text: string): string {
  const block = text.replace(/^(?:[ \t]*\r?\n)+/, '').trimEnd();
  const cut = block.indexOf('\n');
  const first = cut < 0 ? block : block.slice(0, cut);
  return openFence(first.trimStart()) || ITEM.test(first) ? block : block.trimStart();
}

interface ListItem extends ListLine {
  task: 'open' | 'done' | null;
  /** What follows the item's first fenced block, in source order: a fenced block or a run of text. */
  after: (string | (() => string))[];
  children: ListItem[];
}

function renderItems(items: ListItem[], rich = false): string {
  const html: string[] = [];
  let tag: 'ul' | 'ol' | undefined;
  let delimiter: string | undefined;
  for (const item of items) {
    if (!tag || item.delimiter !== delimiter) {
      if (tag) html.push(`</${tag}>`);
      delimiter = item.delimiter;
      tag = delimiter === undefined ? 'ul' : 'ol';
      const start = item.ordinal !== undefined && Number(item.ordinal) !== 1 ? ` start="${item.ordinal}"` : '';
      html.push(`<${tag}${start}>`);
    }
    const nested = item.children.length > 0 ? renderItems(item.children, rich) : '';
    const content = inline(item.text, rich) + item.after.map(part => (typeof part === 'string' ? inline(part, rich) : part())).join('');
    if (item.task === null) html.push(`<li>${content}${nested}</li>`);
    else {
      const checked = item.task === 'done' ? ' checked' : '';
      html.push(`<li class="task"><input type="checkbox" disabled${checked}> ${content}${nested}</li>`);
    }
  }
  if (tag) html.push(`</${tag}>`);
  return html.join('');
}

/** Cells of one table row, the outer pipes optional, a `\|` kept as a pipe. */
function cells(line: string): string[] {
  const trimmed = line.trim().replace(/^\|/, '').replace(/\|$/, '');
  const split: string[] = [];
  let start = 0;
  for (let index = trimmed.indexOf('|'); index !== -1; index = trimmed.indexOf('|', index + 1)) {
    if (trimmed[index - 1] === '\\') continue;
    split.push(trimmed.slice(start, index));
    start = index + 1;
  }
  split.push(trimmed.slice(start));
  return split.map((cell) => cell.replaceAll('\\|', '|').trim());
}

function alignments(line: string): (string | null)[] {
  return cells(line).map((cell) => {
    const left = cell.startsWith(':');
    const right = cell.endsWith(':');
    if (left && right) return 'center';
    if (right) return 'right';
    if (left) return 'left';
    return null;
  });
}

function renderTable(head: string, delimiter: string, body: string[], rich = false): string {
  const aligns = alignments(delimiter);
  const cell = (text: string, index: number, tag: 'th' | 'td'): string => {
    const align = aligns[index];
    return `<${tag}${align ? ` style="text-align:${align}"` : ''}>${inline(text, rich)}</${tag}>`;
  };
  const width = Math.max(cells(head).length, aligns.length);
  const row = (line: string, tag: 'th' | 'td'): string => {
    const values = cells(line);
    while (values.length < width) values.push('');
    return `<tr>${values.slice(0, width).map((value, index) => cell(value, index, tag)).join('')}</tr>`;
  };
  const rows = body.map((line) => row(line, 'td')).join('');
  return `<table><thead>${row(head, 'th')}</thead><tbody>${rows}</tbody></table>`;
}

/**
 * Finished blocks by source. A message the window mounts again as a scroll
 * brings it back, or a paragraph above the one an answer is still writing, is
 * not parsed a second time. Bounded by the characters it holds, oldest first.
 */
const rendered = new Map<string, string>();
const RENDERED_CHARS = 4_000_000;
let renderedChars = 0;

// The same fence can be streamed without controls, then read in either language.
function blockPrefix(rich: boolean, copyLabel?: string): string {
  return (rich ? 'r' : 'p') + (copyLabel === undefined ? '-' : copyLabel.length + ':' + copyLabel);
}

/** `renderMarkdown` for a block that will not change again. */
export function renderBlock(source: string, rich = false, copyLabel?: string): string {
  const key = blockPrefix(rich, copyLabel) + source;
  const known = rendered.get(key);
  if (known !== undefined) {
    rendered.delete(key);
    rendered.set(key, known);
    return known;
  }
  const html = renderMarkdown(source, rich, copyLabel);
  keep(key, html);
  return html;
}

/** Keeps `html` for a block, oldest first out past `RENDERED_CHARS`: what `renderBlock` and a prepared page both fill. */
function keep(key: string, html: string): void {
  rendered.set(key, html);
  renderedChars += key.length + html.length;
  for (const [oldest, value] of rendered) {
    if (renderedChars <= RENDERED_CHARS || rendered.size === 1) break;
    rendered.delete(oldest);
    renderedChars -= oldest.length + value.length;
  }
}

/** How long a page waits for the worker before its rows render here, as they did before it. */
export const PREPARE_WAIT_MS = 50;

/** The worker, made on the first page worth preparing; null once it could not start. */
let preparer: Worker | null | undefined;
let lastPrepare = 0;
const preparing = new Map<number, (html: string[] | null) => void>();
const idle = workerIdle(() => stopPreparer(undefined));

function stopPreparer(next: null | undefined): void {
  idle.stop();
  preparer?.terminate();
  preparer = next;
  const waiting = [...preparing.values()];
  preparing.clear();
  for (const done of waiting) done(null);
}

function prepareWorker(): Worker | null {
  if (preparer !== undefined) return preparer;
  if (typeof Worker === 'undefined') return preparer = null;
  try {
    preparer = new Worker(new URL('./markdown-prepare.worker.ts', import.meta.url), { type: 'module' });
  } catch {
    return preparer = null;
  }
  const active = preparer;
  active.onmessage = ({ data }: MessageEvent<{ id: number; html?: string[] }>) => {
    if (preparer !== active) return;
    const done = preparing.get(data.id);
    preparing.delete(data.id);
    idle.touch();
    done?.(data.html ?? null);
  };
  // A worker that failed to load answers nothing: the rows render here, as without one.
  active.onerror = (event) => {
    event.preventDefault();
    if (preparer === active) stopPreparer(null);
  };
  return preparer;
}

/**
 * Renders the finished blocks of a page of history in a worker and keeps their
 * HTML in the block cache, so the rows that draw them later only insert it.
 * Answers how the page went: `worker` when its HTML came back within `wait`
 * ms, `here` when there is no worker or it was slower, the rows then rendering
 * their blocks on the main thread as `renderBlock` always did (an answer that
 * comes later still fills the cache), `known` when every block was cached.
 */
export function prepareBlocks(sources: readonly string[], rich = false, copyLabel?: string, wait = PREPARE_WAIT_MS, make: () => Worker | null = prepareWorker): Promise<'worker' | 'here' | 'known'> {
  const prefix = blockPrefix(rich, copyLabel);
  const blocks = [...new Set(sources)].filter((source) => !rendered.has(prefix + source));
  if (blocks.length === 0) return Promise.resolve('known');
  const away = make();
  if (!away) return Promise.resolve('here');
  return new Promise((settle) => {
    const id = ++lastPrepare;
    const late = setTimeout(() => settle('here'), wait);
    preparing.set(id, (html) => {
      clearTimeout(late);
      if (html) blocks.forEach((block, index) => { const value = html[index]; if (value !== undefined && !rendered.has(prefix + block)) keep(prefix + block, value); });
      settle(html ? 'worker' : 'here');
    });
    if (away === preparer) idle.touch();
    try { away.postMessage({ id, blocks, rich, copyLabel }); }
    catch {
      if (away === preparer) stopPreparer(null);
      else { preparing.get(id)?.(null); preparing.delete(id); }
    }
  });
}

/** Whether `renderBlock` has this block's HTML already. */
export function knownBlock(source: string, rich = false, copyLabel?: string): boolean {
  return rendered.has(blockPrefix(rich, copyLabel) + source);
}

export function renderMarkdown(source: string, rich = false, copyLabel?: string): string {
  const html: string[] = [];
  walkMarkdown(source, rich, html, null, copyLabel);
  return html.join('');
}

interface OrderedListTail {
  startLine: number;
  marker: ListMarker;
}

/** Locate the list that can continue in the next paragraph, using the rendering grammar. */
export function trailingOrderedList(source: string, previous: ListMarker | null): OrderedListTail | null {
  return walkMarkdown(source, false, null, previous);
}

function walkMarkdown(source: string, rich: boolean, html: string[] | null, previous: ListMarker | null = null, copyLabel?: string): OrderedListTail | null {
  const lines = source.replaceAll('\r\n', '\n').split('\n');
  let paragraph: string[] = [];
  const list = html ? new MarkdownList(rich) : null;
  let root = previous;
  let listStart = 0;
  let blank = false;

  const flushParagraph = (): void => {
    if (!html || paragraph.length === 0) return;
    html.push(`<p>${inline(paragraph.join('\n'), rich)}</p>`);
    paragraph = [];
  };
  const flushList = (): void => {
    root = null;
    if (html && list) html.push(list.flush());
  };
  const flushAll = (): void => {
    flushParagraph();
    flushList();
  };

  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index] ?? '';
    if (line.trim() === '') {
      flushParagraph();
      blank = true;
      continue;
    }
    const item = listLine(line);
    if (blank && !(root && item && continuesOrderedList(root, item))) flushList();
    blank = false;

    // An indented line under an open item belongs to the item, a fence included: there it
    // stays code, never a drawing, so streaming has nothing to hold back (`DrawingScan`).
    const followsItem = root !== null && LIST_CONT.test(line);
    const fence = readFence(lines, index, rich, copyLabel, !followsItem);
    if (fence && followsItem) {
      list?.appendBlock(fence.html);
      index = fence.end;
      continue;
    }
    if (fence) {
      flushAll();
      html?.push(fence.html());
      index = fence.end;
      continue;
    }

    const math = readDisplayMath(lines, index);
    if (math) {
      flushAll();
      html?.push(math.html());
      index = math.end;
      continue;
    }

    if (RULE.test(line)) {
      flushAll();
      html?.push('<hr>');
      continue;
    }

    const heading = HEADING.exec(line);
    if (heading) {
      flushAll();
      if (html) {
        const level = Math.min(6, (heading[1]?.length ?? 1) + 2);
        const title = heading[2] ?? '';
        const id = rich ? ` id="${escape(headingId(title))}"` : '';
        html.push(`<h${level}${id}>${inline(title, rich)}</h${level}>`);
      }
      continue;
    }

    const quote = readQuote(lines, index, rich, copyLabel);
    if (quote) {
      flushAll();
      html?.push(quote.html());
      index = quote.end;
      continue;
    }

    // A table is a row, a delimiter row, then rows until a blank or a line with no pipe.
    const table = readTable(lines, index, rich);
    if (table) {
      flushAll();
      html?.push(table.html());
      index = table.end;
      continue;
    }

    if (item) {
      flushParagraph();
      if (!root || item.indent <= root.indent) {
        if (!root || item.delimiter !== root.delimiter) listStart = index;
        root = item;
      }
      list?.add(item);
      continue;
    }

    // Indented text under an item continues that item.
    if (followsItem) {
      list?.appendText(line);
      continue;
    }

    flushList();
    if (html) paragraph.push(line);
  }

  const tail = root?.delimiter === undefined ? null
    : { startLine: listStart, marker: { indent: root.indent, delimiter: root.delimiter } };
  flushAll();
  return tail;
}

interface Block { html: () => string; end: number }

/** A fenced block under the grammar of `lib/fences.ts`, its code shifted left by the opening line's indent. */
function readFence(lines: string[], start: number, rich: boolean, copyLabel?: string, drawn = true): Block | null {
  const fence = openFence(lines[start] ?? '');
  if (!fence) return null;
  let end = start + 1;
  while (end < lines.length && !closesFence(lines[end] ?? '', fence)) end++;
  return { html: () => renderFence(lines, start, end, fence, rich, copyLabel, drawn), end };
}

function renderFence(lines: string[], start: number, end: number, fence: Fence, rich: boolean, copyLabel?: string, drawn = true): string {
  const outdent = new RegExp(`^ {0,${fence.indent}}`);
  const source = lines.slice(start + 1, end).map(line => line.replace(outdent, '')).join('\n');
  // Only a closed block is drawn: one still being written stays code.
  const closed = drawn && end < lines.length;
  const name = fenceLanguage(fence);
  const kind = name.toLowerCase();
  if (closed && kind === 'math' && source.trim()) {
    return mathHtml('div', source.trim(), lines.slice(start, end + 1).join('\n'), true);
  }
  const language = name ? ` data-language="${escape(name)}"` : '';
  const pre = `<pre${language}><code>${escape(source)}</code></pre>`;
  const mark = fence.marker === '```' ? '' : ` data-fence="${escape(fence.marker)}"`;
  if (closed && (kind === 'mermaid' || kind === 'view') && source.trim()) return `<div class="md-${kind}"${mark} data-source="${escape(source)}">${pre}</div>`;
  if (closed && rich && NATIVE.has(kind) && source.trim()) return `<div class="md-native md-native-${kind}" data-kind="${kind}"${mark} data-source="${escape(source)}">${pre}</div>`;
  if (copyLabel === undefined) return pre;
  const label = escape(copyLabel);
  return `<div class="code-block">${pre}<button type="button" class="ghost small copy" title="${label}" data-testid="code-copy">${label}</button></div>`;
}

/** The blocks `lib/native-blocks.ts` draws from plain lines; without rich rendering they stay code. */
const NATIVE = new Set(['steps', 'options', 'bars', 'stats', 'decisions']);

/**
 * A formula on lines of its own: `$$` or `\[` opens it at the start of a
 * line and its closing mark ends a line, the same one or a later one. With no
 * closing mark, the lines stay text.
 */
function readDisplayMath(lines: string[], start: number): Block | null {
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
    return { html: () => mathHtml('div', tex, source, true), end };
  }
  return null;
}

function readQuote(lines: string[], start: number, rich: boolean, copyLabel?: string): Block | null {
  const quoted: string[] = [];
  let cursor = start;
  while (cursor < lines.length) {
    const match = QUOTE.exec(lines[cursor] ?? '');
    if (!match) break;
    quoted.push(match[1] ?? '');
    cursor++;
  }
  return quoted.length ? { html: () => `<blockquote>${renderMarkdown(quoted.join('\n'), rich, copyLabel)}</blockquote>`, end: cursor - 1 } : null;
}

function readTable(lines: string[], start: number, rich: boolean): Block | null {
  const head = lines[start] ?? '';
  const delimiter = lines[start + 1] ?? '';
  if (!head.includes('|') || !TABLE_DELIMITER.test(delimiter) || ITEM.test(head)) return null;
  const body: string[] = [];
  let cursor = start + 2;
  while (cursor < lines.length) {
    const line = lines[cursor] ?? '';
    if (!line.trim() || !line.includes('|')) break;
    body.push(line);
    cursor++;
  }
  return { html: () => renderTable(head, delimiter, body, rich), end: cursor - 1 };
}

/** Open ancestors retain the list nesting while blocks consume source lines. */
class MarkdownList {
  constructor(private readonly rich: boolean) {}
  private items: ListItem[] = [];
  private stack: ListItem[] = [];

  add(item: ListLine): void {
    const task = TASK.exec(item.text);
    const entry: ListItem = {
      ...item,
      text: task ? task[2]! : item.text,
      task: task ? (task[1] === ' ' ? 'open' : 'done') : null,
      after: [],
      children: [],
    };
    while (this.stack.length && this.stack[this.stack.length - 1]!.indent >= entry.indent) this.stack.pop();
    const parent = this.stack[this.stack.length - 1];
    if (parent) parent.children.push(entry);
    else this.items.push(entry);
    this.stack.push(entry);
  }

  appendBlock(html: () => string): void {
    this.stack[this.stack.length - 1]!.after.push(html);
  }

  appendText(line: string): void {
    const item = this.stack[this.stack.length - 1]!;
    const last = item.after.length - 1;
    if (last < 0) item.text += ` ${line.trim()}`;
    else if (typeof item.after[last] === 'string') item.after[last] += ` ${line.trim()}`;
    else item.after.push(line.trim());
  }

  flush(): string {
    const html = this.items.length ? renderItems(this.items, this.rich) : '';
    this.items = [];
    this.stack = [];
    return html;
  }
}
