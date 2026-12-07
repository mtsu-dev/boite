// The descriptor a turn launches its agent from: the one the clients were told of, read where the launch happens.
import type { ProviderDescriptor, ThreadId } from '@boite/contracts';
import { abortable } from '../abortable.ts';
import { releaseMoved } from '../drivers/index.ts';
import type { ProviderRegistry } from '../providers/loader.ts';

/**
 * `provider`'s agent as published now, waited for while a reload runs or
 * waits (`signal` ends the wait). The same object while no reload replaced it,
 * returned at once when nothing waits, so a turn that had no wait starts in
 * the step that called it. Throws when the agent is gone or now speaks another
 * protocol: the driver the turn holds cannot start it.
 */
export function publishedProvider(
  providers: Pick<ProviderRegistry, 'isPublished' | 'published' | 'get'>, provider: ProviderDescriptor, signal: AbortSignal,
): ProviderDescriptor | Promise<ProviderDescriptor> {
  if (!providers.isPublished()) return abortable(providers.published(), signal).then(() => publishedProvider(providers, provider, signal));
  const now = providers.get(provider.id);
  if (now === undefined || now.protocol !== provider.protocol) throw new Error(`${provider.name} was replaced while the turn waited to start: send it again`);
  return now;
}

/**
 * Follows the descriptor a turn launches from across reloads: `take(now)` keeps
 * the descriptor published now and answers whether it is another object (the
 * context is built again from it); the thread's warm agent goes only when a
 * reload moved this agent's copy since the turn began or since it last went,
 * not because a reload read the same files again.
 */
export function launchTarget(
  providers: Pick<ProviderRegistry, 'copiesMoved'>, threadId: ThreadId, provider: ProviderDescriptor,
): (now: ProviderDescriptor) => boolean {
  let moved = providers.copiesMoved(provider.id);
  return now => {
    const at = providers.copiesMoved(now.id);
    if (at !== moved) { releaseMoved(threadId); moved = at; }
    const changed = now !== provider;
    provider = now;
    return changed;
  };
}
