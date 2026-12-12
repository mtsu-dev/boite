import { RpcErrorCode, type Message, type RpcParams, type RpcResult, type Thread } from '@boite/contracts';
import { RpcFailure } from '../client';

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
