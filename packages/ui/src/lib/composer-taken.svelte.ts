import type { Store } from './store.svelte';
import type { QueuedPrompt } from './store/composer.svelte';

/**
 * The queued prompt ArrowUp took back into the box, and its place: Escape returns it there unchanged.
 * Sent again or cleared by hand, the prompt is the box's own: nothing waits to go back. Built while a
 * component starts, which owns the effect that forgets it.
 */
export class TakenPrompt {
  #taken = $state<{ store: Store; key: string; at: number; entry: QueuedPrompt } | null>(null);

  constructor(private readonly place: () => { store: Store; key: string; empty: boolean }) {
    $effect(() => { if (this.here && this.place().empty) this.#taken = null; });
  }

  /** The prompt taken back into the box on screen, none for another thread's or machine's. */
  get here() {
    const taken = this.#taken, place = this.place();
    return taken && taken.store === place.store && taken.key === place.key ? taken : null;
  }

  take(at: number, entry: QueuedPrompt): void {
    const { store, key } = this.place();
    this.#taken = { store, key, at, entry };
  }

  /** `empty` clears the box, then the prompt waits where it was, as it was. False when nothing was taken here. */
  giveBack(empty: () => void): boolean {
    const back = this.here;
    if (!back) return false;
    this.#taken = null;
    empty();
    back.store.returnQueued(back.key, back.at, back.entry);
    return true;
  }
}
