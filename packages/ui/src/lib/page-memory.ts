import { onDestroy, untrack } from 'svelte';
import type { Store } from './store.svelte';

const left = new WeakMap<Store, Map<string, unknown>>();

/**
 * What a page that asks the core as it opens held for this machine when it was last left, or null. It comes back
 * whole and asks again behind. Begun from nothing, every opening drew an empty page that filled, and moved, once the
 * core had answered. `now` reads what to keep as the page leaves: null for what would be false by the next opening.
 */
export function recall<T>(store: () => Store, page: string, now: () => T | null): T | null {
  const machine = untrack(store);
  let pages = left.get(machine);
  if (!pages) left.set(machine, pages = new Map());
  const kept = pages;
  onDestroy(() => { kept.set(page, now()); });
  return (kept.get(page) as T | null | undefined) ?? null;
}
