import type { ThreadSummary } from '@boite/contracts';
import type { Store } from './store.svelte';
import { workspace } from './workspace.svelte';
import { threadTabs, type ThreadTab } from './thread-tabs.svelte';

/**
 * What ties the tabs above the chat (`thread-tabs.svelte.ts`) to the machines:
 * a tab names its machine by its workspace id, and every action goes through
 * that machine's own store.
 */

export function machineIdOf(store: Store): string {
  return workspace.machines.find(machine => machine.store === store)?.id ?? store.endpointUrl ?? 'local';
}

export function storeOfTab(tab: ThreadTab): Store | undefined {
  return workspace.machines.find(machine => machine.id === tab.machine)?.store
    ?? (machineIdOf(workspace.primary) === tab.machine ? workspace.primary : undefined);
}

/** A tab holds a conversation of the chat: a mochi's opens on its own page, an incognito one lives on its own screen only. */
export function tabbable(store: Store, thread: Pick<ThreadSummary, 'incognito' | 'agentSessionId' | 'teamId' | 'archived'>): boolean {
  return !thread.incognito && !thread.archived && store.pageOf(thread) === 'chat';
}

/** The conversation the chat shows, as a tab; null for a draft or another page. */
export function tabOnScreen(): ThreadTab | null {
  const store = workspace.active;
  const thread = store.openThread;
  if (store.page !== 'chat' || !thread || !tabbable(store, thread)) return null;
  return { machine: machineIdOf(store), thread: thread.id };
}

export function isTab(store: Store, threadId: string): boolean {
  return threadTabs.has({ machine: machineIdOf(store), thread: threadId });
}

/**
 * The thread opens in a tab beside the one on screen, which stays. With no
 * conversation on screen there is nothing to keep: it opens the usual way.
 */
export function openInTab(store: Store, threadId: string): void {
  const current = tabOnScreen();
  const tab = { machine: machineIdOf(store), thread: threadId };
  if (!current) { void workspace.select(store, threadId); return; }
  threadTabs.openBeside(current, tab);
}

export function showTab(tab: ThreadTab): void {
  const store = storeOfTab(tab);
  if (store) void workspace.select(store, tab.thread);
}

/** Closing the tab on screen shows its neighbour. */
export function closeTab(tab: ThreadTab): void {
  const next = threadTabs.close(tab, tabOnScreen());
  if (next) showTab(next);
}
