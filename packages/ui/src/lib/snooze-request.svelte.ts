import type { ThreadSummary } from '@boite/contracts';
import type { Store } from './store.svelte';

/** The thread whose date and time the snooze dialog asks, on the Store that owns it. */
export const snoozePicker = $state<{ request: { store: Store; thread: ThreadSummary } | null }>({ request: null });

export function openSnoozePicker(store: Store, thread: ThreadSummary): void {
  snoozePicker.request = { store, thread };
}

export function closeSnoozePicker(): void {
  snoozePicker.request = null;
}
