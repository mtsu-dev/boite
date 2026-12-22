import type { Store } from './store.svelte';
import { workspace } from './workspace.svelte';

/** Opens an agent's conversation on the Agents page of its machine. */
export function openResident(store: Store, agentId: string): void {
  workspace.showAgents(store, agentId);
}
