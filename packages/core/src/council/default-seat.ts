import { councilSeat, type ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { accountFor, providersNamed } from '../delegation/routes.ts';
import { modelsFor } from '../threads/selection.ts';

/**
 * The route a default member runs on, out of what its provider lists now
 * (`councilSeat`): its own when that provider has no account or no list, which
 * the member's check refuses with the reason.
 */
export function defaultSeat(core: Core, parent: ThreadSummary, route: string): string {
  const providerId = providersNamed(core, route)?.[0];
  const account = providerId === undefined ? undefined : accountFor(core, parent, providerId);
  if (account === undefined) return route;
  const seat = councilSeat(route.slice(account.providerId.length + 1), modelsFor(core.providers.require(account.providerId), account.id));
  return seat === null ? route : `${account.providerId}/${seat}`;
}
