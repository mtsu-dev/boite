import type { Message } from '@boite/contracts';

/**
 * The room a conversation keeps under its last prompt, so the answer fills it instead of pushing the prompt up. A
 * prompt sent here takes the whole view, until its agent works. One that begins without a gesture, from the queue or
 * another device, takes the room its answer begins in: the reader may still be on the answer before it.
 */

/** What an answer takes under its prompt with its first line: the gap, its agent's name, a line in its bubble, the turn's line. */
const FIRST_LINE_PX = 166;

/** Whether the last message is a prompt that begins a turn, and nothing has answered it. */
export function beganAlone(messages: readonly Message[]): boolean {
  const last = messages.at(-1);
  return last?.role === 'user' && messages.at(-2)?.turnId !== last.turnId;
}

/** Whether the prompt at `at` keeps its room: a follow-up takes it back, and so does the agent's work under a prompt sent here. */
export function keepsRoom(messages: readonly Message[], at: number, began: boolean): boolean {
  const turnId = messages[at]!.turnId;
  return messages.slice(at + 1).every(({ role, turnId: of, parts }) => role !== 'user' && of === turnId && (began || !parts.some(({ type }) => type === 'thinking' || type === 'tool')));
}

/** How far below the top of its row an answer that begins reaches. The turn's line stands under the prompt until then. */
export function answerBegun(row: HTMLElement): number {
  const prompt = row.querySelector('[data-testid=turn-summary]')?.previousElementSibling ?? row;
  return prompt.getBoundingClientRect().bottom - row.getBoundingClientRect().top + FIRST_LINE_PX;
}

/** What an answer's dots take under its last words (`TypingIndicator.svelte`), with the gap over them. */
const DOTS_PX = 28;

/**
 * An answer's dots leave as its last word is said. In a list held to its end every line would come down by their
 * height, just as the reader is on them: the dots leave their room under it instead, until something takes it.
 * Not on a phone, whose line under the turn grows by its buttons in the same picture and takes most of that room.
 */
export class DotsRoom {
  /** How tall the column was with its dots, 0 once what came after them filled their room. */
  #tall = 0;

  /** Called each time the list takes its end. A prompt's own room, while any is `left`, holds the lines where they are. */
  keep(column: HTMLElement, left: boolean): void {
    const tall = column.offsetHeight;
    if (!left && column.querySelector('[data-testid="typing-indicator"]')) this.#tall = tall;
    else if (left || tall >= this.#tall) this.#tall = 0;
    const kept = this.#tall && Math.min(DOTS_PX, this.#tall - tall), margin = kept ? `${kept}px` : '';
    if (column.style.marginBottom !== margin) column.style.marginBottom = margin;
  }
}
