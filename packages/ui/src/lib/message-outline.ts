/** The last prompt at or above a row. Prompt and row indexes both follow the drawn order. */
export function promptAtRow(prompts: readonly { id: string }[], positions: ReadonlyMap<string, number>, row: number): string | null {
  let first = 0, end = prompts.length;
  while (first < end) {
    const mid = (first + end) >>> 1;
    if ((positions.get(prompts[mid]!.id) ?? Infinity) <= row) first = mid + 1;
    else end = mid;
  }
  return prompts[first - 1]?.id ?? null;
}

/** Px from one mark to the next while there is room for them all, and the least between two that are seen apart. */
export const MARK_STEP = 8;
const MARK_LEAST = 5;

/** How many marks a rail of this height draws. Prompts whose marks would touch share one. */
export function markCount(prompts: number, height: number): number {
  return Math.min(prompts, Math.floor(height / MARK_LEAST) + 1);
}

/** The mark of a prompt. */
export function markOf(prompt: number, prompts: number, marks: number): number {
  return prompts > 1 ? Math.round(prompt * (marks - 1) / (prompts - 1)) : 0;
}

/** The prompt nearest to a point of the rail, in px from its top. */
export function promptAt(y: number, height: number, prompts: number): number {
  return height > 0 ? Math.round(Math.max(0, Math.min(1, y / height)) * (prompts - 1)) : 0;
}
