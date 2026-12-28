import type { Message } from '@boite/contracts';

/** Where the parts a closed fold still draws stand in the message the core holds. */
const places = new WeakMap<Message, { indices: readonly number[]; count: number }>();

/** `drawn` is what a fold leaves of a message: its parts stand at `indices` among the `count` of the whole one. */
export function placeParts(drawn: Message, indices: readonly number[], count: number): void {
  places.set(drawn, { indices, count });
}

/** Whether the last part a message draws is the last the core holds: a fold can leave out what the agent went on to. */
export function endsWhole(drawn: Message): boolean {
  const place = places.get(drawn);
  return !place || place.indices.at(-1) === place.count - 1;
}

/** The place of part `index` of a drawn message in the message the core holds: a fold leaves parts out. */
export function wholePart(drawn: Message, index: number): number {
  return places.get(drawn)?.indices[index] ?? index;
}

/** Where a drawn message draws part `index` of the message the core holds, -1 when a fold leaves it out. The place past the last part, where a note under the answer stands, is always drawn. */
export function drawnPart(drawn: Message, index: number): number {
  const place = places.get(drawn);
  return !place ? index : index === place.count ? place.indices.length : place.indices.indexOf(index);
}
