import { MESSAGE_PAGE, RpcErrorCode, threadActive, type Message, type Thread, type ThreadUnrewind, type Turn } from '@boite/contracts';
import { RpcFailure } from '../client';
import type { FakeContext } from './context';
import { pageOf, pagingReply } from './message-pages';

/** What the core's `threads/rewind-hold.ts` keeps of a rewind with `keep`, as the fake holds it. */
interface FakeHold {
  messageId: string;
  messages: Message[];
  turns: Turn[];
  before: Pick<Thread, 'sessionId' | 'context' | 'promptCache' | 'moveNote' | 'status'>;
  /** The session generation the cut left, and its last message. */
  generation: number;
  lastKept: string | null;
}

const holds = new WeakMap<FakeContext, Map<string, FakeHold>>();

function heldOf(ctx: FakeContext): Map<string, FakeHold> {
  let held = holds.get(ctx);
  if (!held) holds.set(ctx, held = new Map());
  return held;
}

/** Before a rewind cuts `thread` at `at`: with `keep`, what it removes is held; without, an earlier hold goes. */
export function holdFakeRewind(ctx: FakeContext, thread: Thread, at: number, keep: boolean): () => void {
  heldOf(ctx).delete(thread.id);
  if (!keep) return () => {};
  const messages = thread.messages.slice(at);
  const turnIds = new Set(messages.map(message => message.turnId));
  const turns = thread.turns.filter(turn => turnIds.has(turn.id));
  const before = { sessionId: thread.sessionId, context: thread.context, promptCache: thread.promptCache, moveNote: thread.moveNote, status: thread.status };
  // Called once the cut is written: the generation and last message it left.
  return () => heldOf(ctx).set(thread.id, { messageId: messages[0]!.id, messages, turns, before, generation: thread.sessionGeneration ?? 0, lastKept: thread.messages.at(-1)?.id ?? null });
}

/** `threads.unrewind`, with the core's refusals. The fake writes no files, so none come back. */
export function fakeUnrewind(ctx: FakeContext, thread: Thread, messageId: string): ThreadUnrewind {
  const held = heldOf(ctx).get(thread.id);
  const refuse = (message: string, data: Record<string, unknown>) => { throw new RpcFailure({ code: RpcErrorCode.Refused, message, data: { threadId: thread.id, ...data } }); };
  if (!held || held.messageId !== messageId) refuse('nothing to put back: the conversation sent another message, or the core restarted, since this undo', { field: 'messageId', messageId, expected: 'the message the last /undo of this conversation removed' });
  if (thread.archived) refuse('cannot put back an exchange in an archived conversation', { field: 'threadId', expected: 'a conversation that is not archived' });
  if (threadActive(thread.status) || ctx.inFlight.has(thread.id)) refuse('this conversation has a turn running or queued; put the exchange back once it is done', { reason: 'turn-in-flight', status: thread.status, expected: 'an idle conversation' });
  if ((thread.sessionGeneration ?? 0) !== held!.generation || (thread.messages.at(-1)?.id ?? null) !== held!.lastKept) {
    heldOf(ctx).delete(thread.id);
    refuse('nothing to put back: the conversation changed since this undo', { field: 'messageId', messageId, expected: 'the conversation as the undo left it' });
  }
  heldOf(ctx).delete(thread.id);
  thread.messages.push(...held!.messages);
  const known = new Set(thread.turns.map(turn => turn.id));
  thread.turns.push(...held!.turns.filter(turn => !known.has(turn.id)));
  Object.assign(thread, held!.before, { sessionGeneration: (thread.sessionGeneration ?? 0) + 1, status: threadActive(held!.before.status) ? 'idle' : held!.before.status });
  ctx.emitToThread(thread.id, 'message.restored', { threadId: thread.id, messageId });
  ctx.touch(thread);
  const page = pageOf(thread.messages, thread.messages.length, MESSAGE_PAGE);
  return pagingReply({ thread: { ...thread, messages: page.messages, messagesBefore: page.before, messageOffset: thread.messages.length - page.messages.length }, files: { status: 'unchanged' as const, count: 0 } });
}
