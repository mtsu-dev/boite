// The message pages the fake's thread reads answer with, cut by the core's count and byte rules.
import { boundedMessageWindow, MESSAGE_PAGE, MESSAGE_PAGE_MAX_BYTES, projectMessage, RPC_MAX_FRAME_BYTES, RpcErrorCode, type Message, type MessageId, type RpcParams, type Thread, type TransportOptions } from '@boite/contracts';
import { RpcFailure } from '../client';

/**
 * Up to `limit` complete messages before `end`, within the serialized byte
 * budget except for one transportable message, with the cursor above them.
 * The core iterates rowids; here it is a slice of the array the fake keeps.
 */
export function pageOf(
  messages: Message[],
  end: number,
  limit: number,
  project?: Projection,
  maxBytes = MESSAGE_PAGE_MAX_BYTES
): { messages: Message[]; before: MessageId | null } {
  let start = end, bytes = 2;
  while (start > 0 && end - start < limit && (start === end || bytes < maxBytes)) {
    const message = messages[start - 1]!;
    const size = sentBytes(message, project);
    const next = bytes + size + (start < end ? 1 : 0);
    if (size >= RPC_MAX_FRAME_BYTES) {
      throw new RpcFailure({ code: RpcErrorCode.Refused,
        message: `message ${message.id} is ${size} serialized UTF-8 bytes; expected a complete message below ${RPC_MAX_FRAME_BYTES} bytes`,
        data: { threadId: message.threadId, messageId: message.id, field: 'messages', bytes: size, max: RPC_MAX_FRAME_BYTES, expected: `a complete message below ${RPC_MAX_FRAME_BYTES} serialized UTF-8 bytes` } });
    }
    if (start < end && next > maxBytes) break;
    bytes = next;
    start -= 1;
  }
  const page = messages.slice(start, end);
  return { messages: page, before: start > 0 ? (page[0]?.id ?? null) : null };
}

/**
 * The core's forward page: at most `limit` within the byte budget, except for
 * one complete legal message. The cursor names its retained edge while more follow.
 */
export function forwardOf(messages: Message[], from: number, limit: number, project: Projection, maxBytes = MESSAGE_PAGE_MAX_BYTES): { messages: Message[]; after: string | null } {
  // Reuse the backward page's byte and single-message rules, iterating from
  // the first newer message instead of from the last older one.
  const candidates = messages.slice(from, from + limit).reverse();
  const page = pageOf(candidates, candidates.length, limit, project, maxBytes).messages.reverse();
  return { messages: page, after: from + page.length < messages.length ? (page.at(-1)?.id ?? null) : null };
}

/**
 * A page retaining the anchor even when the byte budget cuts a short thread.
 */
export function aroundOf(messages: Message[], around: string | undefined, limit: number, project: Projection, maxBytes: number): { messages: Message[]; before: string | null; after: string | null } | null {
  const at = around === undefined ? -1 : messages.findIndex(message => message.id === around);
  if (at < 0) return null;
  const following = messages.length - at;
  const newerCount = following <= limit ? following : Math.ceil(limit / 2);
  const olderCount = limit - newerCount;
  const older = olderCount > 0 ? pageOf(messages, at, olderCount, project, maxBytes)
    : { messages: [], before: at > 0 ? around! : null };
  const newer = forwardOf(messages, at, newerCount, project, maxBytes);
  const candidates = [...older.messages, ...newer.messages];
  const { start, end } = boundedMessageWindow(candidates.map(project), older.messages.length, maxBytes, limit);
  return {
    messages: candidates.slice(start, end),
    before: start > 0 ? candidates[start]!.id : older.before,
    after: end < candidates.length ? candidates[end - 1]!.id : newer.after,
  };
}

export type Projection = (message: Message) => Message;

/** The core's rule: page budgets measure a message as the client receives it. */
export function projection(options: TransportOptions): Projection {
  const cache = new WeakMap<Message, Message>();
  return message => {
    const held = cache.get(message);
    if (held !== undefined) return held;
    const sent = projectMessage(message, options);
    cache.set(message, sent);
    return sent;
  };
}

/** As the core counts it: a read with no projection is internal and never measured. */
export function sentBytes(message: Message, project: Projection | undefined): number {
  return project ? new TextEncoder().encode(JSON.stringify(project(message))).byteLength : 0;
}

export function tailOf(messages: Message[], from: number, limit = MESSAGE_PAGE, project: Projection = message => message): Message[] | null {
  if (messages.length - from > limit) return null;
  let bytes = 2;
  for (let at = from; at < messages.length; at += 1) {
    bytes += sentBytes(messages[at]!, project) + (at > from ? 1 : 0);
    if (bytes > MESSAGE_PAGE_MAX_BYTES) return null;
  }
  return messages.slice(from);
}

/** Opaque fixture proofs. The real core uses native SHA-256 over the same complete message data. */
export function snapshotHash(messages: Message[], options: RpcParams<'threads.get'>): string {
  const json = `${!!options.compactTools}:${!!options.compactFiles}:${!!options.compactImages}:${!!options.compactToolParts}:${options.omitThinking ? 'nt:' : ''}${options.omitTools ? `${options.omitTools}:` : ''}` + JSON.stringify(messages);
  let a = 0x811c9dc5, b = 0x9e3779b9;
  for (let i = 0; i < json.length; i++) {
    a = Math.imul(a ^ json.charCodeAt(i), 0x01000193);
    b = Math.imul(b ^ json.charCodeAt(i), 0x85ebca6b);
  }
  return (a >>> 0).toString(16).padStart(8, '0') + (b >>> 0).toString(16).padStart(8, '0');
}

/** The tool call a client names, as `readToolPart` finds it in the core's journal. */
export function toolOf(thread: Thread, params: { threadId: string; messageId: string; toolId: string }): Extract<Message['parts'][number], { type: 'tool' }> {
  const message = thread.messages.find(message => message.id === params.messageId);
  if (!message) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `message ${params.messageId} is not a message of thread ${params.threadId}` });
  const part = message.parts.find(part => part.type === 'tool' && part.toolId === params.toolId);
  if (!part || part.type !== 'tool') throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `tool ${params.toolId} is not a tool of message ${params.messageId}` });
  return part;
}

/** The fake has no wire; check the same reply envelope before copying a page. */
export function pagingReply<T>(result: T): T {
  const bytes = new TextEncoder().encode(JSON.stringify({ jsonrpc: '2.0', id: 0, result })).byteLength;
  if (bytes > RPC_MAX_FRAME_BYTES) throw new RpcFailure({ code: RpcErrorCode.Refused,
    message: `RPC response exceeds ${RPC_MAX_FRAME_BYTES} serialized UTF-8 bytes; request a smaller result`,
    data: { field: 'response', bytes, max: RPC_MAX_FRAME_BYTES, expected: `a complete RPC response at most ${RPC_MAX_FRAME_BYTES} serialized UTF-8 bytes` } });
  return structuredClone(result);
}
