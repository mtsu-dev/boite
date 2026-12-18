import { CHAT_PREVIEW_IMAGES, FenceScan, placeable, placedPath, viewAt, wantedPaths, type Message, type Turn } from '@boite/contracts';
import type { Core } from './core.ts';
import { publishAnswerImage } from './artifacts.ts';
import { mediaOf, resolveInside } from './workdir.ts';

// A reply can name arbitrarily many paths. Bound misses as well as successful copies.
const MAX_PATHS = 32;
const MAX_IMAGES = 16;
const MAX_BYTES = 64 * 1024 * 1024;

function* imageLines(text: string): Generator<string> {
  if (!text.includes('![')) return;
  const scan = new FenceScan();
  for (const line of text.split(/\r?\n/)) {
    if (scan.line(line) || scan.inside) continue;
    const path = placedPath(line);
    if (path && path.length <= 4096) yield path;
  }
}

/** Only the last assistant reply, after its last tool. An example in an earlier progress report is not a request to publish. */
export async function publishAnswerImages(core: Core, turn: Turn): Promise<void> {
  const { threadId } = turn;
  const attached: Message[] = [];
  let reply: string[] = [];
  for (const message of core.journal.walkTurnMessages(threadId, turn.id, { blobs: false })) {
    if (message.role !== 'assistant' || message.state !== 'complete') continue;
    if (placeable(message)) { attached.push(message); continue; }
    const text: string[] = [];
    for (const part of message.parts) {
      if (part.type === 'tool') { reply = []; text.length = 0; }
      if (part.type === 'text' && !part.proof && part.text.trim()) text.push(part.text);
    }
    if (text.length) reply = text;
  }
  const cwd = core.threads.require(threadId).cwd;
  const copies = new Set<string>();
  const tried = new Set<string>();
  let bytes = MAX_BYTES, count = 0;
  for (const text of reply) for (const raw of imageLines(text)) {
    // An explicitly attached file wins even when the answer uses its shorter name.
    if (viewAt(attached, raw)) continue;
    for (const path of wantedPaths(raw)) {
      if (tried.has(path)) break;
      if (!CHAT_PREVIEW_IMAGES.test(mediaOf(path).mime)) continue;
      // Never resolve network paths, device paths, alternate streams or parent traversals.
      if (path.startsWith('//') || /[\x00-\x1f:]/.test(path.replace(/^[a-z]:\//i, '')) || path.split('/').includes('..')) continue;
      if (tried.size >= MAX_PATHS || count >= MAX_IMAGES || bytes <= 0 || core.stopping) return;
      tried.add(path);
      try {
        const { relative } = resolveInside(cwd, path, 'answer image');
        if (copies.has(relative)) break;
        const image = await publishAnswerImage(core, turn, path, bytes);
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
