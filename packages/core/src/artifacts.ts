import { open, mkdir, rename, unlink, readFile } from 'node:fs/promises';
import { constants } from 'node:fs';
import { basename, join } from 'node:path';
import { randomUUID } from 'node:crypto';
import { ARTIFACT_MAX_BYTES, ATTACHMENT_MAX_BYTES, CHAT_PREVIEW_IMAGES, FILE_ROUTE, VIEW_ROUTE, ProofInputError, chatPreviewSizeProblem, imageSize, proofMessage, proofPart, type Turn, type ArtifactContent, type Message, type MessagePart, type RpcParams } from '@boite/contracts';
import type { Core } from './core.ts';
import { existingInside, mediaOf } from './workdir.ts';
import { invalidParams, notFound, refused } from './errors.ts';
import { newId } from './ids.ts';
import type { SharedFilePermit } from './contacts/access-policy.ts';

const tooLarge = (path: string) => refused('artifacts.publish file must be at most 512 MB', { path });

/** Reserve the image's box now. Pixel decoding starts only after its message commits. */
function dimensions(header: Uint8Array) {
  return imageSize(Buffer.from(header.subarray(0, 256 * 1024)).toString('base64')) ?? {};
}

/** A capture already encoded by the core, stored with the same lifecycle as a published file. */
export async function snapshotWindowCapture(core: Core, name: string, bytes: Uint8Array): Promise<{ part: Extract<MessagePart, { type: 'artifact' }>; discard(): Promise<void> }> {
  if (bytes.length > ARTIFACT_MAX_BYTES) throw tooLarge(name);
  const id = randomUUID();
  const directory = join(core.dataDir, 'artifacts');
  await mkdir(directory, { recursive: true });
  const path = join(directory, id);
  const descriptor = await open(path, 'wx');
  const discard = () => unlink(path).catch(() => {});
  try {
    try { await descriptor.writeFile(bytes); } finally { await descriptor.close(); }
  } catch (error) {
    await discard();
    throw error;
  }
  const meta = dimensions(bytes);
  return { part: { type: 'artifact', id, mimeType: 'image/png', name, bytes: bytes.length, ...meta, windowCapture: true }, discard };
}

// The extension selects a preview renderer, but cannot by itself authorize an implicit copy.
function imageHeader(mime: string, data: Buffer, size: number): boolean {
  const head = data.toString('latin1', 0, 16);
  switch (mime) {
    case 'image/png': return head.startsWith('\x89PNG\r\n\x1a\n');
    case 'image/jpeg': return head.startsWith('\xff\xd8\xff');
    case 'image/gif': return /^GIF8[79]a/.test(head);
    case 'image/webp': return head.startsWith('RIFF') && head.slice(8, 12) === 'WEBP';
    case 'image/avif': {
      if (head.slice(4, 8) !== 'ftyp') return false;
      const end = data.readUInt32BE(0);
      if (end < 16 || end > size || end % 4 !== 0) return false;
      // The major brand is followed by a minor version, then compatible brands.
      for (let offset = 8; offset + 4 <= Math.min(end, data.length, 4096); offset += 4) {
        if (offset === 12) continue;
        const brand = data.toString('latin1', offset, offset + 4);
        if (brand === 'avif' || brand === 'avis') return true;
      }
      return false;
    }
    case 'image/bmp': {
      if (!head.startsWith('BM') || data.length < 26 || data.readUInt32LE(2) !== size) return false;
      const pixels = data.readUInt32LE(10);
      const dib = data.readUInt32LE(14);
      return dib >= 12 && pixels >= 14 + dib && pixels < size;
    }
    default: return false;
  }
}

/** Copy in bounded chunks; even a source that grows during the copy cannot exceed the cap. */
async function snapshot(core: Core, cwd: string, path: string, permit?: SharedFilePermit, imageBudget?: number): Promise<{ part: MessagePart; stored: string | null }> {
  const found = existingInside(cwd, path, 'file', 'artifacts.publish path');
  const limit = imageBudget ?? ARTIFACT_MAX_BYTES;
  if (found.stats.size > limit) throw tooLarge(path);
  const source = await open(found.absolute, constants.O_RDONLY | (constants.O_NONBLOCK ?? 0));
  const id = randomUUID();
  const directory = join(core.dataDir, 'artifacts');
  const temporary = join(directory, `${id}.partial`);
  const destination = join(directory, id);
  let completed = false;
  try {
    const opened = await source.stat({ bigint: true });
    permit?.opened?.(found.real, opened);
    if (!opened.isFile() || opened.dev !== found.stats.dev || opened.ino !== found.stats.ino) {
      throw refused('artifacts.publish path changed while opening; try again', { path });
    }
    await mkdir(directory, { recursive: true });
    const output = await open(temporary, 'wx');
    let total = 0;
    let pdfSignature = false;
    const mime = mediaOf(found.relative).mime;
    let size: ReturnType<typeof dimensions> | undefined;
    try {
      const buffer = Buffer.alloc(1024 * 1024);
      let tail = '';
      for (;;) {
        const { bytesRead } = await source.read(buffer, 0, buffer.length, null);
        if (total === 0 && imageBudget !== undefined && !imageHeader(mime, buffer.subarray(0, bytesRead), Number(found.stats.size))) {
          throw refused('Expected an image signature', { path });
        }
        if (!bytesRead) break;
        if (permit) {
          const text = buffer.subarray(0, bytesRead).toString('utf8');
          permit.inspect(tail + text); tail = text.slice(-512);
        }
        if (total === 0) {
          pdfSignature = buffer.subarray(0, Math.min(5, bytesRead)).toString() === '%PDF-';
          if (CHAT_PREVIEW_IMAGES.test(mime) && (imageBudget !== undefined || Number(found.stats.size) > ATTACHMENT_MAX_BYTES)) {
            size = dimensions(buffer.subarray(0, bytesRead));
          }
        }
        total += bytesRead;
        if (total > limit) throw tooLarge(path);
        let written = 0;
        while (written < bytesRead) {
          const result = await output.write(buffer, written, bytesRead - written, null);
          if (result.bytesWritten === 0) throw new Error('artifacts.publish could not write its snapshot');
          written += result.bytesWritten;
        }
      }
      await output.sync();
    } finally { await output.close(); }
    const name = basename(found.absolute);
    permit?.check();
    const mimeType = /\.pdf$/i.test(name)
      ? pdfSignature ? 'application/pdf' : 'application/octet-stream'
      : mime;
    // A gallery can contain many small images. Keep automatic copies off the message wire.
    if (imageBudget === undefined && total <= ATTACHMENT_MAX_BYTES) {
      const data = (await readFile(temporary)).toString('base64');
      return { part: { type: 'file', name, mimeType, data, source: found.relative }, stored: null };
    }
    await rename(temporary, destination);
    completed = true;
    return { part: { type: 'artifact', id, name, mimeType, bytes: total, ...size, source: found.relative }, stored: destination };
  } finally {
    await source.close();
    if (!completed) await unlink(temporary).catch(() => {});
  }
}

/** Snapshots survive edits, removal of the source, and core restarts. */
export async function publishArtifact(core: Core, params: RpcParams<'artifacts.publish'>): Promise<Message> {
  return publish(core, params.threadId, params.path, []);
}

export async function publishProof(core: Core, params: RpcParams<'artifacts.prove'>): Promise<Message> {
  core.sharedAccess.denyTool(params.threadId);
  const { threadId, messageId } = params;
  core.threads.require(threadId);
  let proof: MessagePart;
  try {
    const source = messageId === undefined
      ? proofMessage(params.line, core.journal.walkMessages(threadId, { newestFirst: true }))
      : core.journal.getMessage(messageId, threadId);
    if (!source) {
      throw notFound(`message ${messageId} is not a message of thread ${threadId}`, { messageId });
    }
    proof = proofPart({ ...params, messageId: source.id }, source.parts, { latest: messageId === undefined });
  } catch (error) {
    if (error instanceof ProofInputError) throw invalidParams(error.message, { field: error.field });
    throw error;
  }
  return publish(core, threadId, params.path, [core.secrets.maskPart(threadId, proof)]);
}

function recordArtifact(core: Core, turn: Turn, parts: MessagePart[], permit?: SharedFilePermit): Message {
  const { threadId } = turn;
  const message: Message = {
    id: newId('msg_'), threadId, turnId: turn.id, role: 'assistant', state: 'complete', createdAt: Date.now(), parts,
  };
  core.sharedAccess.published(threadId, message.id, [permit]);
  core.journal.append({ type: 'artifact.published', threadId, version: 1, payload: message }, () => core.journal.putMessage(message));
  return message;
}

function announceArtifact(core: Core, message: Message): void {
  core.bus.emit('message.started', message);
  core.bus.emit('message.completed', { threadId: message.threadId, messageId: message.id, state: 'complete' });
}

/** Prepare bytes only. The gallery enters the journal and the bus with the successful turn. */
export async function prepareAnswerImage(core: Core, turn: Turn, cwd: string, path: string, bytes: number, answerPaths: string[]) {
  const permit = core.sharedAccess.file(turn.threadId, path, 'publish');
  const { part, stored } = await snapshot(core, cwd, path, permit, bytes);
  if (!stored || part.type !== 'artifact') throw new Error('Expected an image snapshot');
  part.answerPaths = answerPaths;
  return {
    bytes: part.bytes,
    stage() {
      permit?.check();
      announceArtifact(core, recordArtifact(core, turn, [part], permit));
    },
    discard: () => unlink(stored).catch(() => {}),
  };
}

async function publish(core: Core, threadId: string, path: string | undefined, parts: MessagePart[]): Promise<Message> {
  const method = parts.length ? 'artifacts.prove' : 'artifacts.publish';
  const thread = core.threads.require(threadId);
  const permit = path === undefined ? undefined : core.sharedAccess.file(thread.id, path, 'publish');
  if (thread.archived) throw refused(`${method} needs an active thread`, { threadId });
  const turn = core.journal.lastTurn(thread.id);
  if (!turn) throw refused(`${method} needs a thread with a turn`, { threadId });
  if (path === undefined && !parts.length) throw invalidParams('artifacts.publish.path: expected a file path', { field: 'path' });
  const file = path === undefined ? undefined : await snapshot(core, thread.cwd, path, permit);
  let committed = false;
  try {
    if (core.threads.require(thread.id).archived) throw refused(`${method} needs an active thread`, { threadId });
    permit?.check();
    const message = recordArtifact(core, turn, file ? [...parts, file.part] : parts, permit);
    committed = true;
    if (core.threads.runner.handles.has(thread.id) && core.journal.getTurn(turn.id)?.status === 'running') {
      core.threads.runner.answerAfter.set(turn.id, message.createdAt);
    }
    announceArtifact(core, message);
    return message;
  } finally {
    if (!committed && file?.stored) await unlink(file.stored).catch(() => {});
  }
}

/** Authorization names the message as well as the thread; an id alone is never a file capability. */
export async function readArtifact(core: Core, params: RpcParams<'artifacts.read'>): Promise<ArtifactContent> {
  const problem = chatPreviewSizeProblem(params.previewMax);
  if (problem) throw invalidParams(`artifacts.read.previewMax: expected one of ${problem.expected}`, problem);
  const thread = core.threads.require(params.threadId);
  const message = core.journal.getMessage(params.messageId);
  const part = message?.threadId === params.threadId
    ? message.parts.find((p) => p.type === 'artifact' && p.id === params.artifactId) : null;
  if (part?.type !== 'artifact' || !/^[a-f0-9-]{36}$/.test(part.id)) throw refused('artifacts.read needs an artifact from this message and thread');
  const permit = core.sharedAccess.publication(params.threadId, params.messageId);
  const found = existingInside(join(core.dataDir, 'artifacts'), part.id, 'file', 'artifacts.read snapshot');
  if (params.previewMax !== undefined) {
    const parent = thread.parentThreadId ? core.journal.getThread(thread.parentThreadId) : null;
    const copy = await core.media.chatPreview(thread.id, message!.id, message!.parts.indexOf(part), params.previewMax,
      () => CHAT_PREVIEW_IMAGES.test(part.mimeType) ? { data: Bun.file(found.absolute), mimeType: part.mimeType } : null,
      { ticket: params.ticket !== false, permit, noStore: thread.incognito || parent?.incognito });
    return { name: part.name, mimeType: copy.mimeType, bytes: part.bytes, url: copy.url ?? (copy.data ? `data:${copy.mimeType};base64,${copy.data}` : '') };
  }
  if (params.view) {
    if (!part.view) throw refused('artifacts.read view needs an artifact published with boite view');
    // A page keeps the address it was loaded from: each frame takes a ticket of its own.
    const ticket = core.fileTickets.mint(found.absolute, part.mimeType, Date.now(), part.name, undefined, true, permit);
    return { url: `${VIEW_ROUTE}/${ticket}`, name: part.name, bytes: part.bytes, mimeType: part.mimeType };
  }
  const ticket = !permit && typeof params.renew === 'string' && core.fileTickets.renew(params.renew, found.absolute)
    ? params.renew : core.fileTickets.mint(found.absolute, part.mimeType, Date.now(), part.name, undefined, false, permit);
  return { url: `${FILE_ROUTE}/${ticket}`, name: part.name, bytes: part.bytes, mimeType: part.mimeType };
}
