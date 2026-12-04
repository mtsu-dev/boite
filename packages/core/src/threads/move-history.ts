import type { Message, Turn } from '@boite/contracts';
import { integer, object, oneOf, text } from '../agents/validation.ts';
import { messageExcerpt } from '../continuation.ts';
import { invalidParams } from '../errors.ts';
import { newId } from '../ids.ts';
import type { Journal } from '../journal.ts';

const HISTORY_MAX = 48_000;
const MESSAGES_MAX = 200;

interface MovedMessage { role: Message['role']; text: string; turn: number; at: number }
export interface MoveHistory { messages: MovedMessage[]; omitted: number }

export function moveHistory(journal: Journal, threadId: string, byteLimit = Infinity): MoveHistory {
  const messages: MovedMessage[] = [];
  const turns = new Map<string, number>();
  let size = 0, bytes = 0, omitted = 0;
  for (const message of journal.walkMessages(threadId, { newestFirst: true })) {
    const excerpt = messageExcerpt(message);
    if (!excerpt) continue;
    const weight = byteLimit === Infinity ? 0 : Buffer.byteLength(JSON.stringify(excerpt)) + 100;
    if (omitted > 0 || messages.length >= MESSAGES_MAX || size + excerpt.length > HISTORY_MAX || bytes + weight > byteLimit) { omitted += 1; continue; }
    if (!turns.has(message.turnId)) turns.set(message.turnId, turns.size);
    messages.push({ role: message.role, text: excerpt, turn: turns.get(message.turnId)!, at: message.createdAt });
    size += excerpt.length;
    bytes += weight;
  }
  const last = turns.size - 1;
  return { messages: messages.reverse().map(message => ({ ...message, turn: last - message.turn })), omitted };
}

export function checkMoveHistory(raw: unknown, field: string): MoveHistory {
  object(raw, field);
  if (!Array.isArray(raw.messages) || raw.messages.length > MESSAGES_MAX) throw invalidParams(`${field}.messages: expected at most ${MESSAGES_MAX} messages`);
  let size = 0;
  const messages = raw.messages.map((entry: unknown, index: number): MovedMessage => {
    const key = `${field}.messages[${index}]`;
    object(entry, key);
    const excerpt = text(entry.text, `${key}.text`, HISTORY_MAX);
    size += excerpt.length;
    if (size > HISTORY_MAX) throw invalidParams(`${field}.messages: expected at most ${HISTORY_MAX} characters in all`);
    return {
      role: oneOf(entry.role, `${key}.role`, ['user', 'assistant', 'system']),
      text: excerpt,
      turn: integer(entry.turn, `${key}.turn`, 0, MESSAGES_MAX),
      at: integer(entry.at, `${key}.at`, 0, Number.MAX_SAFE_INTEGER),
    };
  });
  return { messages, omitted: integer(raw.omitted, `${field}.omitted`, 0, Number.MAX_SAFE_INTEGER) };
}

/** Rebuild the carried text as finished turns with no usage and no native session. */
export function movedHistoryRows(threadId: string, history: MoveHistory, across: 'thread' | 'mochi'): { turns: Turn[]; messages: Message[] } {
  const turns = new Map<number, Turn>();
  const messages: Message[] = [];
  for (const moved of history.messages) {
    let turn = turns.get(moved.turn);
    if (turn === undefined) {
      turn = { id: newId('trn_'), threadId, status: 'done', queuedAt: moved.at, startedAt: moved.at, finishedAt: moved.at, usage: null, error: null };
      turns.set(moved.turn, turn);
    }
    turn.finishedAt = Math.max(turn.finishedAt ?? moved.at, moved.at);
    messages.push({ id: newId('msg_'), threadId, turnId: turn.id, role: moved.role, parts: [{ type: 'text', text: moved.text }], state: 'complete', createdAt: moved.at });
  }
  if (history.omitted > 0 && messages.length > 0) {
    messages.unshift({ id: newId('msg_'), threadId, turnId: messages[0]!.turnId, role: 'system', parts: [{ type: 'text', text: `${history.omitted} older messages stayed on the machine this ${across} came from.` }], state: 'complete', createdAt: messages[0]!.createdAt });
  }
  return { turns: [...turns.values()], messages };
}
