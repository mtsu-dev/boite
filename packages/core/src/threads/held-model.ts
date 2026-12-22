import type { ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { ProviderProbe } from '../providers/probe.ts';
import { selectionFor } from './selection.ts';

/**
 * Claude Code still runs a model its list dropped, and names it only when
 * launched on it. Read the one a conversation is already on, so a new effort
 * or speed is checked against it, also when a gateway lists it without levels.
 * Any other model is the list's to offer.
 */
export async function readHeldModel(core: Core, probe: ProviderProbe, { providerId, accountId, model }: Pick<ThreadSummary, 'providerId' | 'accountId' | 'model'>): Promise<void> {
  const provider = core.providers.require(providerId);
  if (provider.protocol !== 'claude-sdk' || model === null || selectionFor(provider, accountId, model)?.model.effort !== undefined) return;
  await probe({ providerId, accountId, model });
}
