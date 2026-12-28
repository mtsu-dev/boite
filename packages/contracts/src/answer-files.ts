import { CHAT_PREVIEW_IMAGES, type Message, type MessagePart } from './messages';
import { inlineGroups } from './markdown-blocks';
import type { InlineView } from './view';

/** A finished turn can append this many image messages after its last text. */
export const MAX_ANSWER_IMAGES = 16;

export type ViewPart = Extract<MessagePart, { type: 'artifact' }> & { view: InlineView };

/** The view a message is, when it is nothing else: `boite view` publishes each one as its own message. */
export function viewPart(message: Message): ViewPart | null {
  if (message.role !== 'assistant') return null;
  const part = message.parts[0];
  return part?.type === 'artifact' && part.view && message.parts.length === 1 ? (part as ViewPart) : null;
}

/** A file `boite attach` published, alone in its message: what a line of the answer can place like a view. */
export type PlacedFilePart = Extract<MessagePart, { type: 'file' | 'artifact' }>;

export function filePart(message: Message): PlacedFilePart | null {
  if (message.role !== 'assistant' || message.parts.length !== 1) return null;
  const part = message.parts[0];
  if (part?.type === 'file') return part.source || part.name ? part : null;
  return part?.type === 'artifact' && !part.view && !part.windowCapture ? part : null;
}

/** A view or a published file: what an answer's line places (`answerPieces`). */
export function placeable(message: Message): ViewPart | PlacedFilePart | null {
  return viewPart(message) ?? filePart(message);
}

/** The path a placeable was published from; a file from an older core only has its name. */
export function placementSource(part: ViewPart | PlacedFilePart): string {
  if (part.type === 'artifact' && part.view) return part.view.source ?? part.name;
  return part.source ?? part.name ?? '';
}

/**
 * A line of an answer that places a view where it stands: `![title](path)`
 * alone on its line, the path the one `boite view` was run on. The angle
 * bracket form takes a path with spaces.
 */
const PLACE = /^ {0,3}!\[[^\]\r\n]*\]\([\t ]*(?:<([^>\r\n]+)>|([^\s()]+))[\t ]*\)[\t ]*$/;

/** Lines that cannot place a file because they are in a fenced block or a multiline code span. */
export function placementCodeLines(lines: string[]): boolean[] {
  const { code, groups } = inlineGroups(lines);
  if (!lines.some(line => line.includes('`'))) return code;

  // Inline code closes at an equal run of backticks in the same paragraph.
  // Index the next matching run so unmatched backticks do not swallow the rest.
  const next = new Map<number, number>();
  const ticks: { row: number; end: number | undefined }[] = [];
  for (let row = lines.length - 1; row >= 0; row--) {
    const line = lines[row]!;
    if (groups[row] === undefined) continue;
    if (groups[row] !== groups[row + 1]) next.clear();
    for (const match of [...line.matchAll(/`+/g)].reverse()) {
      const width = match[0].length;
      let start = match.index;
      while (start && line[start - 1] === '\\') start--;
      // Outside a span a backslash can escape the first tick. Inside, it is literal.
      const opening = width - (match.index - start) % 2;
      ticks.push({ row, end: next.get(opening) });
      next.set(width, ticks.length - 1);
    }
  }
  for (let i = ticks.length - 1; i >= 0; i--) {
    const { row, end } = ticks[i]!;
    if (end === undefined) continue;
    code.fill(true, row + 1, ticks[end]!.row + 1);
    i = end;
  }
  return code;
}

/** The path a line places, or null for any other line. */
export function placedPath(line: string): string | null {
  const match = PLACE.exec(line);
  return match ? (match[1] ?? match[2])!.trim() : null;
}

/** Match local paths as stored by the core. Leave parent traversals visible for rejection. */
function slashes(path: string): string {
  const local = path.replaceAll('\\', '/');
  if (local.startsWith('//')) return '';
  return local.replace(/\/+/g, '/').replace(/(^|\/)(?:\.\/)+/g, '$1');
}

/**
 * The paths a line names: with `%XX` read first, since the CLI prints `%`,
 * `<`, `>`, `:`, line breaks and edge spaces encoded (`placeLine`), then as
 * written. Of the URLs, only `file:///` and `file://localhost/` name a file.
 */
export function wantedPaths(written: string): string[] {
  // `file:///tmp/a.png` and `file:///C:/a.png` are files of the conversation's machine.
  const path = written.replace(/^file:\/\/(?:localhost)?(?=\/[^/])/i, '').replace(/^\/(?=[a-z]:\/)/i, '');
  if (/^[a-z][a-z\d+.-]+:/i.test(path) || path.startsWith('//')) return [];
  let read = path;
  try { read = decodeURIComponent(path); } catch { /* a stray % stays as written */ }
  return [...new Set([slashes(read), slashes(path)])].filter(Boolean);
}

/**
 * The view or file of `views` that `path` places: the file it was published
 * from, written relative to the working directory as the command printed it,
 * or with more or fewer folders in front (an absolute path, the bare file
 * name). The decoded path wins over the path as written, either over a
 * shorter or longer one, and a page over a file published from the same
 * path. A file attached twice is placed by its latest copy.
 */
export function viewAt(views: readonly Message[], path: string): Message | null {
  const wanted = wantedPaths(path);
  if (!wanted.length) return null;
  let best: { message: Message; rank: number; source: string } | null = null;
  for (const message of views) {
    const part = placeable(message);
    const source = part ? slashes(placementSource(part)) : '';
    if (!source) continue;
    // Never let an automatic copy stand in for a missing or rejected path with the same name.
    const paths = part?.type === 'artifact' ? part.answerPaths : undefined;
    const exact = paths ? wanted.findIndex(want => paths.includes(want)) : wanted.indexOf(source);
    if (paths && exact < 0) continue;
    // A named image can be abbreviated, but a longer relative path names a different file.
    // Keep absolute paths and the basename fallback for old attachments without a source.
    const image = part?.source && CHAT_PREVIEW_IMAGES.test(part.mimeType);
    const suffix = wanted.some(want => (!image || /^(?:[a-z]:)?\//i.test(want)) && want.endsWith('/' + source));
    if (exact < 0 && !suffix && !wanted.some(want => source.endsWith('/' + want))) continue;
    const rank = (exact < 0 ? 2 : exact) * 2 + (viewPart(message) ? 0 : 1);
    // When an absolute path matches both icon.png and ui/icon.png, the longer suffix is more specific.
    if (!best || rank < best.rank || (rank === best.rank && (source === best.source || (suffix && source.length > best.source.length)))) {
      best = { message, rank, source };
    }
  }
  return best?.message ?? null;
}
