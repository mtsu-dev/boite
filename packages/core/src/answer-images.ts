import { isAbsolute } from 'node:path';
import { CHAT_PREVIEW_IMAGES, MAX_ANSWER_IMAGES, placementCodeLines, placeable, placedPath, placementSource, wantedPaths, type Turn } from '@boite/contracts';
import type { Core } from './core.ts';
import { sameTurnExecution } from './threads/turn-settlement.ts';
import { prepareAnswerImage } from './artifacts.ts';
import { mediaOf, resolveInside } from './workdir.ts';

// A reply can name arbitrarily many paths. Bound misses as well as successful copies.
const MAX_PATHS = 32;
const MAX_BYTES = 64 * 1024 * 1024;

function* imageLines(reply: string[]): Generator<string> {
  if (!reply.some(part => part.includes('!['))) return;
  const parts = reply.map(part => part.split(/\r?\n/));
  const flat = parts.flat();
  const boundary = placementCodeLines(flat);
  const stream = parts.length === 1 ? boundary : placementCodeLines(reply.join('').split(/\r?\n/));
  // Also recognize markers split between parts. Keep the same line numbers
  // and apply the same math, table and code rules to the reconstructed text.
  let start = 0, rebuilt: string[] | undefined;
  for (const lines of parts) {
    const last = (rebuilt ?? flat)[start - 1];
    if (last && /^ {0,3}(`{1,2}|~{1,2})$/.test(last) && lines[0]!.startsWith(last.at(-1)!)) {
      rebuilt ??= flat.slice();
      rebuilt[start] = last + lines[0]!;
    }
    start += lines.length;
  }
  const reconstructed = rebuilt && placementCodeLines(rebuilt);
  let row = 0, separate = 0;
  for (const lines of parts) {
    const local = parts.length === 1 ? boundary : placementCodeLines(lines);
    for (const [index, line] of lines.entries()) {
      if (index > 0) row++;
      const at = separate++;
      if (boundary[at] || local[index] || stream[row] || reconstructed?.[at]) continue;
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
export async function prepareAnswerImages(core: Core, turn: Turn) {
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
  const images: Awaited<ReturnType<typeof prepareAnswerImage>>[] = [];
  const eligible = () => {
    if (core.stopping || core.journal.isClosed() || core.sharedAccess.bound(threadId)) return false;
    const thread = core.journal.getThread(threadId);
    return thread?.cwd === cwd && !thread.archived && !core.journal.stopRequested(turn.id)
      && sameTurnExecution(core.journal.getTurn(turn.id), turn);
  };
  let bytes = MAX_BYTES, committed = false;
  const discard = async () => {
    if (!committed) await Promise.all(images.map(image => image.discard()));
  };
  try {
    gallery: for (const choices of lines.values()) {
      for (const relative of choices) {
        if (copies.has(relative)) break;
        const aliases = sources.get(relative);
        if (!aliases) continue;
        sources.delete(relative);
        if (images.length >= MAX_ANSWER_IMAGES || bytes <= 0 || !eligible()) break gallery;
        try {
          const image = await prepareAnswerImage(core, turn, cwd, relative, bytes, aliases);
          images.push(image);
          copies.add(relative);
          bytes -= image.bytes;
          break;
        } catch {
          // Missing, protected or invalid: keep the ordinary link and try the next path.
        }
      }
    }
    if (!images.length) return;
    return {
      stage() {
        if (!eligible()) return;
        for (const image of images) image.stage();
        core.bus.whenCommitted(() => { committed = true; });
      },
      discard,
    };
  } catch (error) {
    await discard();
    throw error;
  }
}
