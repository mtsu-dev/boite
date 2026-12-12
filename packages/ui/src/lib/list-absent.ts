import type { Store } from './store.svelte';
import { mochisListed } from './sidebar-mochis';
import { workspace } from './workspace.svelte';

/**
 * Whether the desktop draws no list column at all: before the first project exists, on every machine shown, the
 * column would hold nothing but its head. Waits for each machine to answer, so a slow connection never hides a
 * list it is about to fill, and a draft (a chat with no folder) keeps it. A phone keeps its drawer.
 */
export function listAbsent(stores: readonly Pick<Store, 'connection' | 'projects' | 'draftEntries' | 'threadListIssue'>[], phone: boolean): boolean {
  return !phone && stores.length > 0
    && stores.every(store => store.connection === 'ready' && !store.threadListIssue && store.projects.length === 0 && store.draftEntries.length === 0);
}

/**
 * Whether the window's desktop draws no list column now: nothing to list on any machine, no mochi at its head, and
 * the user has not asked for it with Ctrl+S or the palette this session (`toggleSidebar`).
 */
export function listGone(store: Store, phone: boolean): boolean {
  const stores = workspace.machinesOr(store).map(machine => machine.store);
  return !store.listAsked && listAbsent(stores, phone) && !mochisListed(stores);
}
