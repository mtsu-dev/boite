import type { Message, MessagePart } from './index';
import { IMAGE_INLINE_CHARS, previewFileData, previewFilePart, previewImageData, previewImagePart, type ImagePreviews } from './file-preview.ts';
import { longerThan, previewToolPart } from './message-preview.ts';
import { previewThinkingPart, THINKING_PREVIEW_CHARS } from './thought-title.ts';

/** `,"textDeferred":true,"title":`: what a preview adds besides its two strings. */
const PREVIEW_FIELDS_BYTES = 30;
/** A string's bytes in the page's JSON, quotes and escapes included. */
const jsonBytes = (text: string | null | undefined) => text == null ? 4 : utf8Bytes(JSON.stringify(text));

/** What a client asks a page, and its live events, to leave on the core until it is looked at. */
export interface TransportOptions {
  /**
   * Outputs of finished tool calls: past 256 characters for a call that
   * succeeded, whose folded card draws none of it, past 16 KiB for any other.
   */
  compactTools?: boolean;
  /** Files of a page, read with `messages.attachment`. */
  compactFiles?: boolean;
  /** Large images, read with `messages.attachment`. */
  compactImages?: boolean;
  /**
   * Long tool inputs and heavy tool documents too, read with
   * `messages.toolPart`. Past `MESSAGE_SENT_MAX_BYTES` a message is cut
   * further, so no single message can keep a thread from opening.
   */
  compactToolParts?: boolean;
  /**
   * Keep complete prose and thinking text even when `compactToolParts` defers
   * heavy tool parts, instead of cutting text at `MESSAGE_SENT_MAX_BYTES`. The
   * frame limit (`RPC_MAX_FRAME_BYTES`) still applies.
   */
  fullText?: boolean;
  /**
   * Finished reasoning past `THINKING_INLINE_CHARS` as its first words, read
   * with `messages.thinking`. A streaming message keeps its reasoning whole:
   * its deltas append to it. Ignored with `omitTools`, which renumbers parts.
   */
  compactThinking?: boolean;
  /** Strip thinking text so unchecked reasoning does not consume the frame budget. */
  omitThinking?: boolean;
  /**
   * Drop tool parts (`true`) or only running tool calls (`'running'`) before
   * measuring page/frame budgets, so an active tool output cannot block a read
   * that excludes it.
   */
  omitTools?: boolean | 'running';
}

/**
 * The most serialized UTF-8 bytes one message may weigh in a page asked with
 * `compactToolParts`. Past it every finished tool call and image the client
 * can fetch back is deferred, then the longest texts are cut and say how much
 * (`omitted`). Half the RPC frame: the page's other messages and the
 * snapshot's turns travel in the same answer.
 */
export const MESSAGE_SENT_MAX_BYTES = 8 * 1024 * 1024;

/** Whether the options defer anything at all. */
function compacts(options: TransportOptions): boolean {
  return !!(options.compactTools || options.compactFiles || options.compactImages || options.compactToolParts || options.compactThinking || options.omitThinking || options.omitTools);
}

function omitThinkingParts(message: Message): Message {
  let changed = false;
  const parts = message.parts.map(part => {
    if (part.type !== 'thinking' || !part.text) return part;
    changed = true;
    return { ...part, text: '', omitted: (part.omitted ?? 0) + part.text.length };
  });
  return changed ? { ...message, parts } : message;
}

function previewThinking(message: Message): Message {
  if (message.state === 'streaming') return message;
  let changed = false;
  const parts = message.parts.map(part => {
    if (part.type !== 'thinking') return part;
    const next = previewThinkingPart(part);
    if (next === part) return part;
    // A blank preview could never be opened.
    if (next.text.trim() === '') return part;
    // A preview saves at least a preview's worth of JSON bytes, its fields counted, or the step comes whole:
    // a long title, wide characters or escapes would otherwise trade a few bytes for a round trip on open.
    if (jsonBytes(next.text) + jsonBytes(next.title) + PREVIEW_FIELDS_BYTES > jsonBytes(part.text) - THINKING_PREVIEW_CHARS) return part;
    changed = true;
    return next;
  });
  return changed ? { ...message, parts } : message;
}

function omitToolParts(message: Message, mode: true | 'running'): Message {
  const parts = message.parts.filter(part => part.type !== 'tool' || (mode === 'running' && part.status !== 'running'));
  return parts.length === message.parts.length ? message : { ...message, parts };
}

function toolParts(message: Message, options: { inputs: boolean; strict: boolean; folded: true }): Message {
  let changed = false;
  const parts = message.parts.map(part => {
    if (part.type !== 'tool') return part;
    const next = previewToolPart(part, options);
    if (next !== part) changed = true;
    return next;
  });
  return changed ? { ...message, parts } : message;
}

function project(message: Message, options: TransportOptions, strict: boolean, previews?: ImagePreviews): Message {
  const withoutThinking = options.omitThinking ? omitThinkingParts(message)
    // Dropping tools renumbers parts, and `messages.thinking` reads a stored part by its number: reasoning then comes whole.
    : options.compactThinking && !options.omitTools ? previewThinking(message) : message;
  const base = options.omitTools ? omitToolParts(withoutThinking, options.omitTools) : withoutThinking;
  // A page is history: its cards are drawn folded.
  const tools = options.compactTools || options.compactToolParts
    ? toolParts(base, { inputs: !!options.compactToolParts, strict, folded: true }) : base;
  const files = options.compactFiles ? previewFileData([tools], previews)[0]! : tools;
  return options.compactImages ? previewImageData([files], strict ? 0 : undefined, previews)[0]! : files;
}

/** UTF-8 bytes of `text`, counted without encoding it. A lone surrogate counts as the three bytes of U+FFFD. */
export function utf8Bytes(text: string): number {
  let bytes = text.length;
  for (let index = 0; index < text.length; index++) {
    const code = text.charCodeAt(index);
    if (code < 0x80) continue;
    if (code < 0x800) bytes += 1;
    else if (code >= 0xd800 && code <= 0xdbff && index + 1 < text.length && (text.charCodeAt(index + 1) & 0xfc00) === 0xdc00) { bytes += 2; index++; }
    else bytes += 2;
  }
  return bytes;
}

/**
 * The message's JSON in UTF-8 bytes when it may reach `max`, else 0. A walk
 * that stops early clears almost every message; only one holding over a sixth
 * of `max` in content is serialized and counted.
 */
function heavyBytes(message: Message, max: number): number {
  if (!longerThan(message, Math.floor(max / 6))) return 0;
  const text = JSON.stringify(message);
  return text.length * 3 < max ? 0 : utf8Bytes(text);
}

/**
 * The longest texts of the message cut until it fits `max`, each with the
 * count of characters it lost in `omitted`. Only reached by a message that is
 * still too heavy once everything fetchable was deferred.
 */
function cutTexts(message: Message, bytes: number, max: number): Message {
  let excess = bytes - max + 64 * 1024;
  const parts: MessagePart[] = [...message.parts];
  const order = parts
    .map((part, index) => ({ index, length: part.type === 'text' || part.type === 'thinking' ? part.text.length : 0 }))
    .filter(entry => entry.length > 0)
    .sort((a, b) => b.length - a.length);
  for (const { index } of order) {
    if (excess <= 0) break;
    const part = parts[index]!;
    if (part.type !== 'text' && part.type !== 'thinking') continue;
    // Back from the end by code point, counting UTF-8 bytes: the JSON escapes
    // of what goes only make the cut more generous.
    let keep = part.text.length, removed = 0;
    while (keep > 0 && removed < excess) {
      const code = part.text.charCodeAt(keep - 1);
      const pair = keep > 1 && (code & 0xfc00) === 0xdc00 && (part.text.charCodeAt(keep - 2) & 0xfc00) === 0xd800;
      keep -= pair ? 2 : 1;
      removed += pair ? 4 : code < 0x80 ? 1 : code < 0x800 ? 2 : 3;
    }
    excess -= removed;
    const text = part.text.slice(0, keep);
    const omitted = (part.omitted ?? 0) + part.text.length - keep;
    if (part.type === 'thinking') parts[index] = { ...part, text, omitted };
    else {
      const { displayText, ...rest } = part;
      parts[index] = { ...rest, text, omitted, ...(displayText !== undefined && displayText.length <= keep ? { displayText } : {}) };
    }
  }
  return { ...message, parts };
}

/**
 * One message as a client receives it for these options. With
 * `compactToolParts`, a message still over `MESSAGE_SENT_MAX_BYTES` defers
 * every finished call and image it holds, then cuts its longest texts. Each
 * shape is measured once.
 */
export function projectMessage(message: Message, options: TransportOptions, previews?: ImagePreviews): Message {
  const light = project(message, options, false, previews);
  if (!options.compactToolParts) return light;
  const max = MESSAGE_SENT_MAX_BYTES;
  const lightBytes = heavyBytes(light, max);
  if (lightBytes < max) return light;
  const strict = project(message, options, true, previews);
  if (options.fullText) return strict;
  const strictBytes = strict === light ? lightBytes : heavyBytes(strict, max);
  return strictBytes < max ? strict : cutTexts(strict, strictBytes, max);
}

/** One message as a page carries it for these options, without the wire's bound on its size: for a copy the client keeps. */
export function lightMessage(message: Message, options: TransportOptions): Message {
  return compacts(options) ? project(message, options, false) : message;
}

/** The messages a client receives for these options; `previews` gives a deferred picture its blur. */
export function forTransport(messages: Message[], options: TransportOptions, previews?: ImagePreviews): Message[] {
  if (!compacts(options)) return messages;
  return messages.map(message => projectMessage(message, options, previews));
}

/**
 * A part a live event carries, as a socket whose pages asked these options
 * receives it. A finished tool call keeps the output its open card shows
 * (not folded, unlike a page). A file or a large picture is left on the core
 * as a page leaves it, so a 10 MiB prompt does not reach every open window
 * whole. `role` is its message's: a user's files are all deferred.
 */
export function projectLivePart(part: MessagePart, options: TransportOptions, role: Message['role'], messageId: string, index: number, previews?: ImagePreviews): MessagePart {
  if (part.type === 'tool') return options.compactTools || options.compactToolParts ? previewToolPart(part, { inputs: !!options.compactToolParts }) : part;
  if (part.type === 'file') return options.compactFiles ? previewFilePart(part, role, messageId, index, previews) : part;
  if (part.type === 'image') return options.compactImages ? previewImagePart(part, messageId, index, IMAGE_INLINE_CHARS, previews) : part;
  return part;
}

/** A started message as a socket with these options receives it: its files and large pictures deferred as on a page. */
export function projectLiveMessage(message: Message, options: TransportOptions, previews?: ImagePreviews): Message {
  if (!options.compactFiles && !options.compactImages) return message;
  let changed = false;
  const parts = message.parts.map((part, index) => {
    if (part.type !== 'file' && part.type !== 'image') return part;
    const next = projectLivePart(part, options, message.role, message.id, index, previews);
    if (next !== part) changed = true;
    return next;
  });
  return changed ? { ...message, parts } : message;
}
