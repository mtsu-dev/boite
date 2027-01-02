import { foldSearch, RpcErrorCode, type Message, type MessagePart, type RpcParams, type RpcResult, type Thread } from '@boite/contracts';
import { RpcFailure } from '../client';
import { planOf } from '../plan';

/** The tool call a client names, as `readToolPart` finds it in the core's journal. */
export function toolOf(thread: Thread, params: { threadId: string; messageId: string; toolId: string }): Extract<Message['parts'][number], { type: 'tool' }> {
  const message = thread.messages.find(message => message.id === params.messageId);
  if (!message) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `message ${params.messageId} is not a message of thread ${params.threadId}` });
  const part = message.parts.find(part => part.type === 'tool' && part.toolId === params.toolId);
  if (!part || part.type !== 'tool') throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `tool ${params.toolId} is not a tool of message ${params.messageId}` });
  return part;
}

/** The whole reasoning step a page sent as its preview, as `readThinking` finds it in the core's journal. */
export function thinkingOf(thread: Thread, params: RpcParams<'messages.thinking'>): RpcResult<'messages.thinking'> {
  if (!Number.isSafeInteger(params.partIndex) || params.partIndex < 0) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'messages.thinking.partIndex: expected a whole number from 0 up, the index of the part in its message', data: { field: 'partIndex' } });
  const message = thread.messages.find(message => message.id === params.messageId);
  if (!message) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `message ${params.messageId} is not a message of thread ${params.threadId}`, data: { threadId: params.threadId, messageId: params.messageId } });
  const part = message.parts[params.partIndex];
  if (part?.type !== 'thinking') throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `part ${params.partIndex} of message ${params.messageId} is not reasoning`, data: { messageId: params.messageId, partIndex: params.partIndex } });
  return { text: part.text };
}

const NOTHING: MessagePart = { type: 'thinking', text: '' };
/** How many bytes of messages end an answer, as in the core. */
const FOUND_BYTES = 256 * 1024;

/** The words of a part that a page shows, null for a part with none to look for. */
function saidBy(part: MessagePart): string | null {
  if (part.type === 'text') return part.displayText ?? part.text;
  if (part.type === 'council' || part.type === 'debate') return part.topic;
  return part.type === 'tool' ? planOf(part.name, part.input) : null;
}

/** Without case, accents or joined letters, nor the Markdown marks that may cut a word in two. */
const bare = (text: string): string => foldSearch(text).replaceAll('\u0153', 'oe').replaceAll('\u00e6', 'ae').replace(/[*_~`\\]/g, '');

/** The messages that hold every word of the query, the newest first across answers: what `messages.find` of the core reads. */
export function findingsOf(thread: Thread, { query, before }: RpcParams<'messages.find'>): RpcResult<'messages.find'> {
  let at = before === undefined ? thread.messages.length : thread.messages.findIndex(message => message.id === before);
  if (at < 0) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `message ${before} is not a message of thread ${thread.id}`, data: { threadId: thread.id, before } });
  const words = query.split(/[^\p{L}\p{N}\p{M}]+/u).map(bare).filter(Boolean);
  const messages: Message[] = [], offsets: number[] = [];
  let bytes = 0;
  while (query.trim() && at > 0 && bytes < FOUND_BYTES) {
    const message = thread.messages[--at]!;
    const said = message.parts.map(saidBy);
    const text = bare(said.filter(words => words !== null).join('\n'));
    if (said.every(words => words === null) || !words.every(word => text.includes(word))) continue;
    const sent = { ...message, parts: message.parts.map((part, index) => said[index] === null ? NOTHING : part) };
    bytes += JSON.stringify(sent).length;
    messages.unshift(sent);
    offsets.unshift(at);
  }
  return { messages, offsets, before: query.trim() && at > 0 ? thread.messages[at]!.id : null };
}
