import type { Store } from '../lib/store.svelte';

/** A machine lost for longer than a cut nobody has to know of (`ShownConnection`): its page says so, and its client tries again. */
export function lose(store: Store): void {
  store.connection = 'closed';
  store.connection = 'connecting';
}
