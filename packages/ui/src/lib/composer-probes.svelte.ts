import { untrack } from 'svelte';
import type { Choice, Store } from './store.svelte';

/**
 * The box's chips ask the core for what they show: the provider's models, on
 * OpenCode a model's efforts, which it names only once a session is on it, and
 * a Claude model in use (`held`: a conversation's, never a draft's) that the
 * list read lacks or names without levels, which Claude Code still runs.
 * Call it while a component initializes; the reads follow the chips.
 */
export function probeChoice(store: () => Store, choice: () => Choice | null, held: () => boolean): void {
  $effect(() => {
    const current = choice(), provider = current ? store().providerOf(current.providerId) : null;
    if (provider?.available && provider.protocol !== 'echo' && current) {
      const owner = store(), id = provider.id, accountId = current.accountId;
      untrack(() => void owner.probeModels(id, accountId));
    }
  });
  $effect(() => {
    const current = choice(), provider = current ? store().providerOf(current.providerId) : null;
    if (!provider?.available || !current?.model) return;
    if (provider.protocol === 'acp' || (provider.protocol === 'claude-sdk' && held() && !store().modelOf(current)?.effort)) {
      const owner = store(), id = provider.id, accountId = current.accountId, model = current.model;
      untrack(() => void owner.probeModelEffort(id, accountId, model));
    }
  });
}
