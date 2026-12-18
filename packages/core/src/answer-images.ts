import { isAbsolute } from 'node:path';
import { CHAT_PREVIEW_IMAGES, FenceScan, placeable, placedPath, placementSource, wantedPaths, type Turn } from '@boite/contracts';
import type { Core } from './core.ts';
import { publishAnswerImage } from './artifacts.ts';
import { mediaOf, resolveInside } from './workdir.ts';

// A reply can name arbitrarily many paths. Bound misses as well as successful copies.
const MAX_PATHS = 32;
const MAX_IMAGES = 16;
const MAX_BYTES = 64 * 1024 * 1024;

function* imageLines(reply: string[]): Generator<string> {
  if (!reply.some(part => part.includes('!['))) return;
  // Check the uninterrupted stream too: a marker after ordinary text cannot close a block.
  const stream = new FenceScan();
  const fenced = reply.join('').split('\n').map(line => stream.line(line) || stream.inside);
  let row = 0;
  // A part boundary can start a line or split an opening marker. Never publish
  // a line inside a fence under either reading, even if they disagree.
  const boundary = new FenceScan();
  const reconstructed = new FenceScan();
  let fragment = '';
  for (const part of reply) {
    // A code example can span parts, but the UI also renders each part independently.
    const local = new FenceScan();
    const lines = part.split(/\r?\n/);
    for (const [index, line] of lines.entries()) {
      const marker = boundary.line(line);
      const joined = fragment && line.startsWith(fragment.at(-1)!) ? fragment + line : line;
      const opening = reconstructed.line(joined);
      fragment = index === lines.length - 1 && !reconstructed.inside && /^ {0,3}(`{1,2}|~{1,2})$/.test(joined) ? joined : '';
      if (index > 0) row++;
      if (local.line(line) || local.inside || fenced[row]) continue;
      if (marker || boundary.inside || opening || reconstructed.inside) continue;
      const path = placedPath(line);
      if (path && path.length <= 4096) yield path;
    }
  }
}

// Group aliases before publishing so even a later absolute spelling can place the same copy.
function candidates(cwd: string, reply: string[], copies: ReadonlySet<string>) {
  const sources = new Map<string, string[]>();
  const lines = new Map<string, string[]>();
  // A relative abbreviation may already place an explicit attachment from a deeper folder.
  const attached = [...copies];
  let attempts = 0;
  scan: for (const raw of imageLines(reply)) {
    if (lines.has(raw)) continue;
    const choices: string[] = [];
    for (const path of wantedPaths(raw)) {
      if (!CHAT_PREVIEW_IMAGES.test(mediaOf(path).mime)) continue;
      // Never resolve network paths, device paths, alternate streams or parent traversals.
      if (path.startsWith('//') || /[\x00-\x1f]/.test(path) || path.split('/').includes('..')) continue;
      if (process.platform === 'win32' && path.replace(/^[a-z]:\//i, '').includes(':')) continue;
      try {
        const { relative } = resolveInside(cwd, path, 'answer image');
        if (copies.has(relative) || (!isAbsolute(path) && attached.some(source => source.endsWith('/' + relative)))) break;
        if (++attempts > MAX_PATHS) break scan;
        if (!choices.length) lines.set(raw, choices);
        choices.push(relative);
        const aliases = sources.get(relative) ?? [];
        if (!aliases.includes(path)) aliases.push(path);
        sources.set(relative, aliases);
      } catch { if (++attempts >= MAX_PATHS) break scan; }
    }
  }
  return { lines, sources };
}

/** Only the last assistant reply, after its last tool or compaction. An example in an earlier progress report is not a request to publish. */
export async function publishAnswerImages(core: Core, turn: Turn): Promise<void> {
  const { threadId } = turn;
  const copies = new Set<string>();
  const reply: string[] = [];
  for (const message of core.journal.walkTurnMessages(threadId, turn.id, { blobs: false })) {
    if (message.role !== 'assistant' || message.state !== 'complete') continue;
    const placed = placeable(message);
    if (placed) { copies.add(placementSource(placed)); continue; }
    for (const part of message.parts) {
      if (part.type === 'tool' || part.type === 'compaction') reply.length = 0;
      if (part.type === 'text' && !part.proof) reply.push(part.text);
    }
  }
  const cwd = core.threads.require(threadId).cwd;
  const { lines, sources } = candidates(cwd, reply, copies);
  let bytes = MAX_BYTES, count = 0;
  for (const choices of lines.values()) {
    for (const relative of choices) {
      if (copies.has(relative)) break;
      const aliases = sources.get(relative);
      if (!aliases) continue;
      sources.delete(relative);
      if (count >= MAX_IMAGES || bytes <= 0 || core.stopping || core.threads.require(threadId).cwd !== cwd) return;
      try {
        const image = await publishAnswerImage(core, turn, relative, bytes, aliases);
        if (!image) return;
        copies.add(relative);
        count++;
        const part = image.parts[0];
        if (part?.type === 'artifact') bytes -= part.bytes;
        break;
      } catch {
        // Missing, protected or invalid: keep the ordinary link and try the next path.
      }
    }
  }
}
