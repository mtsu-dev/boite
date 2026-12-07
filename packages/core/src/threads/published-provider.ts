// The descriptor a turn launches its agent from: the one the clients were told of, read where the launch happens.
import type { ProviderDescriptor } from '@boite/contracts';
import { abortable } from '../abortable.ts';
import type { ProviderRegistry } from '../providers/loader.ts';

/**
 * `provider`'s agent as published now, waited for while a reload runs or
 * waits (`signal` ends the wait). The same object while no reload replaced it.
 * Throws when the agent is gone or now speaks another protocol: the driver the
 * turn holds cannot start it.
 */
export async function publishedProvider(
  providers: Pick<ProviderRegistry, 'isPublished' | 'published' | 'get'>, provider: ProviderDescriptor, signal: AbortSignal,
): Promise<ProviderDescriptor> {
  while (!providers.isPublished()) await abortable(providers.published(), signal);
  const now = providers.get(provider.id);
  if (now === undefined || now.protocol !== provider.protocol) throw new Error(`${provider.name} was replaced while the turn waited to start: send it again`);
  return now;
}
