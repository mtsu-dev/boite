import type { Message, MessagePart } from '@boite/contracts';
import type { Store } from './store.svelte';

/*
 * A command the user runs from the composer, typed after `!`
 * (`terminals.run`): how the box reads it and how the timeline knows its message.
 */

/** A command the user ran from the composer: the tool part of its `system` message. */
export type UserRunPart = Extract<MessagePart, { type: 'tool' }> & { userRun: NonNullable<Extract<MessagePart, { type: 'tool' }>['userRun']> };

/** The command a message holds when the user ran it from the composer (`terminals.run`), else null. */
export function userRunOf(message: Pick<Message, 'role' | 'parts'>): UserRunPart | null {
  if (message.role !== 'system' || message.parts.length !== 1) return null;
  const part = message.parts[0]!;
  return part.type === 'tool' && part.userRun ? part as UserRunPart : null;
}

/** The command line a run part names. */
export function runCommandOf(part: Pick<UserRunPart, 'input'>): string {
  const input = part.input as { command?: unknown } | null;
  return typeof input?.command === 'string' ? input.command : '';
}

/**
 * What follows a `!` that opens the text, the box's way to run a command; null
 * for any other text, so a space before the `!` sends it to the agent as it is.
 */
export function shellCommandOf(text: string): string | null {
  const match = /^!([\s\S]*)$/.exec(text);
  return match ? match[1]!.trim() : null;
}

/** Whether this box can run a command: a thread of its own with a turn, on a machine this window owns. */
export function canRun(store: Pick<Store, 'owner' | 'draft' | 'openThread'>): boolean {
  return store.owner && !store.draft && !!store.openThread && store.openThread.turns.length > 0 && !store.openThread.archived;
}
