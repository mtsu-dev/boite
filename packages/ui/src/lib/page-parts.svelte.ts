import { untrack } from 'svelte';
import { painted, whenIdle } from './idle';

/** Runs `build` once the picture being prepared is on the screen and the page is idle. Returns the cancel. */
function behind(build: () => void): () => void {
  let cancel: (() => void) | undefined, left = false;
  void painted().then(() => { if (!left) cancel = whenIdle(build, { timeout: 300, fallback: 0 }); });
  return () => { left = true; cancel?.(); };
}

/**
 * A page several windows tall, in parts from its top: the picture that opens
 * it holds the parts the window shows, and each of the others is built behind
 * the one before it. `heights` is the least each part takes, in px. `whole`
 * asks for all of them at once: a link to a card has to find it.
 */
export class PageParts {
  #built = $state(0);

  constructor(heights: readonly number[], whole: () => boolean) {
    const count = heights.length;
    let tall = 0;
    this.#built = untrack(whole) ? count : heights.filter(height => (tall += height) - height < innerHeight).length;
    $effect(() => {
      if (this.#built >= count) return;
      if (whole()) { this.#built = count; return; }
      return behind(() => { this.#built += 1; });
    });
  }

  /** Whether the part at `index` is built. */
  has(index: number): boolean {
    return index < this.#built;
  }
}
