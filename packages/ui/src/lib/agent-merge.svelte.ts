import type { AgentMergeInfo, AgentProfile } from '@boite/contracts';
import type { AgentsView } from './agents.svelte';
import { confirm } from './confirm.svelte';
import type { Store } from './store.svelte';
import { fill, strings } from './strings';

/**
 * The merge screen asked from a mochi's menu (`AgentMergeDialog`): the machine
 * whose mochis it lists, and the mochi whose menu opened it, whose face and
 * route the merged one takes (`AgentMergePlan.into`).
 */
export const agentMerge = $state<{ request: { store: Store; agentId: string } | null }>({ request: null });

export function openAgentMerge(store: Store, agentId: string): void {
  agentMerge.request = { store, agentId };
}

export function closeAgentMerge(): void {
  agentMerge.request = null;
}

/** Whether this machine's core merges mochis: an older one lacks the RPCs, and its menus lack the entry. */
export function mergesBots(store: Store): boolean {
  return store.core?.features?.botMerge === true;
}

/** A merge or undo request id, kept while the same click is retried. */
export function mergeRequestId(): string {
  return `merge-${crypto.randomUUID()}`;
}

/** The merged mochi's menu entry: Undo the merge, greyed with the reason while it cannot be undone. */
export function undoReason(merged: AgentMergeInfo): string | null {
  return merged.undo === null ? null : strings.agents.merge.undoBlocked[merged.undo];
}

/**
 * Undoes a merge from the merged mochi's menu, once asked: the mochis it was
 * made of come back, and it is archived. `owner` is the mochi's machine. False
 * when declined or refused, the reason in `report`'s toast.
 */
export async function undoMerge(owner: AgentsView, agent: AgentProfile, merged: AgentMergeInfo, report: Store): Promise<boolean> {
  const words = strings.agents.merge;
  const names = merged.from.map(old => old.name).join(', ');
  const sure = await confirm.ask({
    title: fill(words.undoTitle, { name: agent.name }),
    body: fill(words.undoBody, { name: agent.name, names }),
    confirmLabel: words.undo,
    cancelLabel: strings.common.cancel,
  });
  if (!sure) return false;
  try {
    const client = owner.store.client;
    if (!client) throw new Error(strings.connection.unavailable);
    await client.call('agents.merge.undo', { agentId: agent.id, requestId: mergeRequestId() });
    await owner.refresh();
    return true;
  } catch (error) {
    report.reportError(error, 'minor');
    return false;
  }
}
