import type { Message } from '@boite/contracts';

/** Where the parts a closed fold still draws stand in the message the core holds. */
const places = new WeakMap<Message, readonly number[]>();

/** `drawn` is what a fold leaves of a message: its parts stand at `indices` in the whole one. */
export function placeParts(drawn: Message, indices: readonly number[]): void {
  places.set(drawn, indices);
}

/** The place of part `index` of a drawn message in the message the core holds: a fold leaves parts out. */
export function wholePart(drawn: Message, index: number): number {
  return places.get(drawn)?.[index] ?? index;
}

/** Where a drawn message draws part `index` of the message the core holds, -1 when a fold leaves it out. */
export function drawnPart(drawn: Message, index: number): number {
  return places.get(drawn)?.indexOf(index) ?? index;
}
