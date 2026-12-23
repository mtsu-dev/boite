import { MESSAGE_PAGE, MESSAGE_PAGE_MAX, MESSAGE_PAGE_MAX_BYTES, boundedMessageWindow, pageBytes, pageBytesProblem, resumeAnchor, snapshotOptionsProblem } from '@boite/contracts';
import type { Message, MessageSync, RpcParams, Thread, ThreadSummary, Turn } from '@boite/contracts';
import type { Core } from '../core';
import type { Journal } from '../journal';
import { invalidParams, refused } from '../errors';
import type { AgentState } from './agent-state';
import { readMemoryEvents } from './memory-read';
import { attachmentProofs, previewDigests } from '../journal/attachment-previews';
import { pageTransport } from './transport';
import { contactHistoryHold } from '../contacts/letter-scopes';

type PageTransport = ReturnType<typeof pageTransport>;
type Options = Pick<RpcParams<'threads.get'>, 'limit' | 'maxBytes' | 'compactTools' | 'compactFiles' | 'compactImages' | 'compactToolParts' | 'compactThinking' | 'omitThinking' | 'omitTools' | 'around' | 'sync' | 'open'>;

const optionsKey = (options: Options) =>
  `${!!options.compactTools}:${!!options.compactFiles}:${!!options.compactImages}:${!!options.compactToolParts}:${options.compactThinking ? 'ct:' : ''}${options.omitThinking ? 'nt:' : ''}${options.omitTools ? `${options.omitTools}:` : ''}`;

// A deferred part hashes its stored digest, so a hidden change still invalidates a proof.
// Only message parts carry preview digests, so rewrite only affected parts and keep JSON.stringify on its fast path.
function withPartDigests(messages: Message[]): Message[] {
  let changed = false;
  const out = messages.map((message) => {
    let partsChanged = false;
    const parts = message.parts.map((part) => {
      if (part === null || typeof part !== 'object') return part;
      const digest = previewDigests.get(part);
      if (digest === undefined) return part;
      partsChanged = true;
      const attachment = attachmentProofs.get(part);
      return attachment === undefined ? { ...part, outputDigest: digest } : { ...attachment, dataDigest: digest };
    });
    if (!partsChanged) return message;
    changed = true;
    return { ...message, parts };
  });
  return changed ? out : messages;
}

/** Over the rows as read, deferred content included: the same rows read with other options are another proof. */
const hash = (messages: Message[], key: string) => new Bun.CryptoHasher('sha256')
  .update(key)
  .update(JSON.stringify(withPartDigests(messages)))
  .digest('base64url');

interface CachedResume {
  dbStamp: string;
  proof: MessageSync;
  tailCount: number;
  tailTurns: Turn[];
  anchorOffset: number;
}
const PROOF_CACHE_MAX = 256;
const proofCaches = new WeakMap<Journal, Map<string, CachedResume>>();

function proofCacheOf(journal: Journal): Map<string, CachedResume> {
  let cache = proofCaches.get(journal);
  if (!cache) proofCaches.set(journal, cache = new Map());
  return cache;
}

function sameProof(a: MessageSync, b: MessageSync): boolean {
  if (a.from !== b.from || a.hash !== b.hash) return false;
  if (!a.prefix && !b.prefix) return true;
  return !!a.prefix && !!b.prefix && a.prefix.first === b.prefix.first && a.prefix.count === b.prefix.count && a.prefix.hash === b.prefix.hash;
}

function rememberProof(journal: Journal, cacheKey: string, entry: CachedResume): void {
  const cache = proofCacheOf(journal);
  cache.delete(cacheKey);
  cache.set(cacheKey, entry);
  if (cache.size > PROOF_CACHE_MAX) cache.delete(cache.keys().next().value!);
}

/** Validate new options before an opening can change the socket or unread state. */
function checkSnapshotOptions(options: Options): void {
  const problem = snapshotOptionsProblem(options) ?? pageBytesProblem(options.maxBytes);
  if (problem) throw invalidParams(`threads.get.${problem.field}: expected ${problem.expected}`, problem);
}

const limitOf = (options: Options): number => Math.min(Math.max(1, Math.trunc(options.limit ?? MESSAGE_PAGE)), MESSAGE_PAGE_MAX);

/** The proof of what the client holds after `after`, when nothing was written to the thread since. */
export function heldResume(core: Core, threadId: string, after: string | undefined, options: Options): CachedResume | undefined {
  const known = options.sync && options.sync !== true ? options.sync : undefined;
  if (!known || after === undefined || core.journal.db.inTransaction || core.journal.hasOpenMessagesFor(threadId)) return undefined;
  const cached = proofCaches.get(core.journal)?.get(`${threadId}\0${optionsKey(options)}`);
  return cached && limitOf(options) >= cached.tailCount && sameProof(cached.proof, known) && cached.proof.from === after
    && cached.dbStamp === core.journal.threadStamp(threadId) ? cached : undefined;
}

/** A full resume tail or a bounded page. Proofs include the unseen suffix of tool previews. */
export function threadSnapshot(core: Core, thread: ThreadSummary, after: string | undefined, options: Options, state: AgentState): Thread {
  checkSnapshotOptions(options);
  const asked = options.limit ?? MESSAGE_PAGE;
  if (!Number.isFinite(asked)) throw refused('threads.get limit must be a finite number', { limit: options.limit });
  const limit = limitOf(options);
  // The snapshot contains buffered text for this thread; later events contain only subsequent text.
  core.journal.flushDeltasFor(thread.id);
  core.bus.flush();
  const key = optionsKey(options);
  const known = options.sync && options.sync !== true ? options.sync : undefined;
  const canCache = options.sync && !core.journal.db.inTransaction && !core.journal.hasOpenMessagesFor(thread.id);
  const stamp = canCache ? core.journal.threadStamp(thread.id) : null;
  const cacheKey = `${thread.id}\0${key}`;
  const cached = heldResume(core, thread.id, after, options);
  if (cached !== undefined && after !== undefined) {
    return {
      ...thread,
      messagesFrom: after,
      messagesSync: cached.proof,
      messagesUnchanged: true as const,
      messages: [],
      memoryEvents: readMemoryEvents(core.journal, thread.id),
      commands: state.commands.get(thread.id) ?? [],
      background: state.background.get(thread.id) ?? [],
      suggestion: state.suggestions.get(thread.id) ?? null,
      backgroundHistory: state.backgroundHistory.list(thread.id),
      activity: core.activity.get(thread.id),
      messagesBefore: null,
      messageOffset: cached.anchorOffset,
      turns: [...cached.tailTurns],
      ...contactHistoryHold(core, thread.id),
    };
  }
  const from = after === undefined ? null : core.journal.messageRowid(thread.id, after);
  // Budgets apply to what the client receives, so compacted parts never block
  // a page. The proof covers the stored rows, deferred content included.
  const transport = pageTransport({
    compactTools: options.compactTools, compactFiles: options.compactFiles,
    compactImages: options.compactImages, compactToolParts: options.compactToolParts,
    compactThinking: options.compactThinking, omitThinking: options.omitThinking, omitTools: options.omitTools,
  }, options.compactImages ? core.media.lookup(thread.id) : undefined);
  const prefix = known?.prefix;
  const precedingPage = from === null || !prefix ? undefined : prefix.count === 0 ? { messages: [], sent: [] } :
    core.journal.listMessagePage(thread.id, { ...transport, beforeRowid: from, limit: prefix.count });
  const preceding = precedingPage?.messages;
  const verified = !prefix || (preceding && known?.from === after && prefix.count === preceding.length
    && prefix.first === (preceding[0]?.id ?? after) && prefix.hash === hash(preceding, key));
  const tail = from === null || !verified ? null : core.journal.listMessagesFrom(thread.id, from, limit, transport.project, transport);
  // A tail is what the client misses, whole; only a page is cut to `maxBytes`.
  const page = tail === null ? pageAround(core, thread.id, options.around, limit, transport, pageBytes(options.maxBytes)) : { ...tail, before: null, after: null };
  const turns = core.journal.listTurnsFor(thread.id, page.messages.map(message => message.turnId));
  const anchor = options.sync ? resumeAnchor({ messages: page.messages, turns }) : null;
  const anchorIndex = anchor === null ? -1 : page.messages.findIndex(message => message.id === anchor);
  const heldPrefix = tail === null ? page.messages.slice(0, anchorIndex) : preceding && [...preceding, ...page.messages.slice(0, anchorIndex)];
  const reusePrefixHash = tail !== null && anchorIndex === 0 && verified && prefix !== undefined;
  const proof: MessageSync | undefined = anchor === null ? undefined : {
    from: anchor, hash: hash(page.messages.slice(anchorIndex), key),
    ...(heldPrefix && heldPrefix.length <= MESSAGE_PAGE_MAX ? {
      prefix: { first: heldPrefix[0]?.id ?? anchor, count: heldPrefix.length, hash: reusePrefixHash ? prefix.hash : hash(heldPrefix, key) },
    } : {}),
  };
  const unchanged = tail !== null && after !== undefined && known?.from === after &&
    known.hash === (proof?.from === after ? proof.hash : hash(tail.messages, key));
  const messageOffset = positionOf(core, thread.id, tail === null ? page.messages[0]?.id : after);
  if (proof && stamp !== null && (page.after === null || page.after === undefined) && core.journal.threadStamp(thread.id) === stamp) {
    const tailMessages = anchorIndex === 0 ? page.messages : page.messages.slice(anchorIndex);
    const tailSent = anchorIndex === 0 ? page.sent : page.sent.slice(anchorIndex);
    // `listMessagesFrom` rejects even a single message above MESSAGE_PAGE_MAX_BYTES; match that cap before caching.
    const fitsResumeTail = tail !== null || tailSent.length !== 1 || Buffer.byteLength(JSON.stringify(tailSent[0])) + 2 <= MESSAGE_PAGE_MAX_BYTES;
    // When the anchor advances across a resume, preceding + moved prefix can exceed MESSAGE_PAGE_MAX_BYTES;
    // uncached `listMessagePage` would cut a multi-message prefix above that ceiling and reject the proof.
    let fitsPrefix = true;
    if (proof.prefix && tail !== null && anchorIndex > 0 && precedingPage) {
      const heldPrefixSent = [...precedingPage.sent, ...page.sent.slice(0, anchorIndex)];
      if (heldPrefixSent.length > 1) fitsPrefix = Buffer.byteLength(JSON.stringify(heldPrefixSent)) <= MESSAGE_PAGE_MAX_BYTES;
    }
    if (fitsResumeTail && fitsPrefix) {
      const tailTurnIds = new Set(tailMessages.map(message => message.turnId));
      const tailTurns = anchorIndex === 0 ? turns : turns.filter(turn => tailTurnIds.has(turn.id) || turn.status === 'running' || turn.status === 'queued');
      rememberProof(core.journal, cacheKey, {
        dbStamp: stamp,
        proof,
        tailCount: tailMessages.length,
        tailTurns,
        anchorOffset: messageOffset + anchorIndex,
      });
    }
  }
  return {
    ...thread,
    ...(tail === null || after === undefined ? {} : { messagesFrom: after }),
    ...(proof ? { messagesSync: proof } : {}),
    ...(unchanged ? { messagesUnchanged: true as const } : {}),
    messages: unchanged ? [] : page.sent,
    memoryEvents: readMemoryEvents(core.journal, thread.id),
    commands: state.commands.get(thread.id) ?? [],
    background: state.background.get(thread.id) ?? [],
    suggestion: state.suggestions.get(thread.id) ?? null,
    backgroundHistory: state.backgroundHistory.list(thread.id),
    activity: core.activity.get(thread.id),
    messagesBefore: page.before,
    ...(page.after === null ? {} : { messagesAfter: page.after }),
    messageOffset,
    turns,
    ...contactHistoryHold(core, thread.id),
  };
}

/** How many messages of the thread come before `messageId`: 0 for none or an unknown one. */
function positionOf(core: Core, threadId: string, messageId: string | undefined): number {
  const rowid = messageId === undefined ? null : core.journal.messageRowid(threadId, messageId);
  return rowid === null ? 0 : core.journal.countMessagesBefore(threadId, rowid);
}

/**
 * The last page, unless `around` names a message. Read from that anchor in
 * both directions so a byte cut cannot replace it with the end of the thread.
 */
function pageAround(core: Core, threadId: string, around: string | undefined, limit: number, transport: PageTransport, maxBytes: number): { messages: Message[]; sent: Message[]; before: string | null; after: string | null } {
  const journal = core.journal;
  const rowid = around === undefined ? null : journal.messageRowid(threadId, around);
  if (rowid === null) return { ...journal.listMessagePage(threadId, { ...transport, limit, maxBytes }), after: null };
  const following = journal.countMessagesFrom(threadId, rowid);
  const newerCount = following <= limit ? following : Math.ceil(limit / 2);
  const olderCount = limit - newerCount;
  const older = olderCount > 0
    ? journal.listMessagePage(threadId, { ...transport, beforeRowid: rowid, limit: olderCount, maxBytes })
    : { messages: [], sent: [], before: journal.countMessagesBefore(threadId, rowid) > 0 ? around! : null };
  const newer = journal.listMessagesForward(threadId, rowid, newerCount, transport.project, transport, maxBytes);
  const messages = [...older.messages, ...newer.messages], sent = [...older.sent, ...newer.sent];
  const { start, end } = boundedMessageWindow(sent, older.messages.length, maxBytes, limit);
  return {
    messages: messages.slice(start, end), sent: sent.slice(start, end),
    before: start > 0 ? messages[start]!.id : older.before,
    after: end < messages.length ? messages[end - 1]!.id : newer.after,
  };
}

/** A page of `messages.list`, with the turns its messages belong to and where its first message sits. */
export interface MessagePage { messages: Message[]; before: string | null; after?: string | null; turns: Turn[]; offset: number }

/**
 * One page of messages older than `before`, oldest first inside the page,
 * newer than `after`, or from position `from` on. A cursor that is not a
 * message of that thread, or a position that is not a whole number from 0 up,
 * is refused by name rather than answered with an empty page, and so is a
 * call with more than one of them or none.
 */
export function messagePage(core: Core, params: RpcParams<'messages.list'>): MessagePage {
  if ([params.before, params.after, params.from].filter(value => value !== undefined).length !== 1) {
    throw refused('messages.list takes exactly one of before, for older messages, after, for newer ones, or from, a position', {
      threadId: params.threadId, field: 'before', expected: 'one of before, after or from',
    });
  }
  const bad = pageBytesProblem(params.maxBytes);
  if (bad) throw invalidParams(`messages.list.${bad.field}: expected ${bad.expected}`, bad);
  if (params.from !== undefined) return pageFrom(core, params, params.from);
  const cursor = (params.before ?? params.after)!;
  const rowid = core.journal.messageRowid(params.threadId, cursor);
  if (rowid === null) {
    throw refused(`message ${cursor} is not a message of thread ${params.threadId}`, {
      threadId: params.threadId,
      ...(params.before === undefined ? { after: cursor } : { before: cursor }),
    });
  }
  const limit = Math.min(Math.max(1, Math.trunc(params.limit ?? MESSAGE_PAGE)), MESSAGE_PAGE_MAX);
  const transport = pageTransport(params, params.compactImages ? core.media.lookup(params.threadId) : undefined);
  const turns = (stored: Message[]) => core.journal.listTurnsFor(params.threadId, stored.map((message) => message.turnId));
  const maxBytes = pageBytes(params.maxBytes);
  if (params.before === undefined) {
    const page = core.journal.listMessagesForward(params.threadId, rowid + 1, limit, transport.project, transport, maxBytes);
    return { messages: page.sent, before: null, after: page.after, turns: turns(page.messages), offset: core.journal.countMessagesBefore(params.threadId, rowid + 1) };
  }
  const page = core.journal.listMessagePage(params.threadId, { ...transport, beforeRowid: rowid, limit, maxBytes });
  return { messages: page.sent, before: page.before, turns: turns(page.messages), offset: positionOf(core, params.threadId, page.messages[0]?.id) };
}

/**
 * The messages from position `from` on, within the same count and byte
 * budget, with the cursors on either side: `before` while older messages
 * exist, `after` while newer ones do. Past the last message, an empty page.
 */
function pageFrom(core: Core, params: RpcParams<'messages.list'>, from: number): MessagePage {
  if (!Number.isSafeInteger(from) || from < 0) {
    throw invalidParams('messages.list.from: expected a whole number from 0 up, the position of a message in the thread', { field: 'from', expected: 'a whole number from 0 up' });
  }
  const rowid = core.journal.rowidAt(params.threadId, from);
  if (rowid === null) return { messages: [], before: null, after: null, turns: [], offset: from };
  const limit = Math.min(Math.max(1, Math.trunc(params.limit ?? MESSAGE_PAGE)), MESSAGE_PAGE_MAX);
  const transport = pageTransport(params, params.compactImages ? core.media.lookup(params.threadId) : undefined);
  const page = core.journal.listMessagesForward(params.threadId, rowid, limit, transport.project, transport, pageBytes(params.maxBytes));
  return {
    messages: page.sent,
    before: from > 0 ? (page.messages[0]?.id ?? null) : null,
    after: page.after,
    turns: core.journal.listTurnsFor(params.threadId, page.messages.map((message) => message.turnId)),
    offset: from,
  };
}
