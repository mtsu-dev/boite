/** The council methods (`docs/internals/council.md`). Who may call which is in `access.ts`. */
import { COUNCIL_DEFAULT_EFFORT } from '@boite/contracts';
import type { Core } from '../core.ts';
import { accountFor, catalog, hasNamedModel, PROBE_TIMEOUT_MS, providersNamed } from '../delegation/routes.ts';
import { invalidParams } from '../errors.ts';
import { defaultSeat } from './default-seat.ts';
import type { ProviderProbe } from '../providers/probe.ts';
import { needsModelDiscovery, PROBED_PROTOCOLS } from '../threads/selection.ts';

/**
 * What the members' checks read, before they run. As `delegate spawn` does, the
 * lists of the providers named. A route naming its provider and missing from the
 * list may only be missing from one an earlier core saved, which stands until a
 * fresh read settles. ACP writes a model's effort scale only once a session is
 * on it. A read that fails is left to the member's own check, which says why.
 * `timeoutMs` keeps the call well inside the CLI's wait: past it the reads go on
 * for a retry, and a caller that gave up never leaves a council it did not get.
 * `defaults`: the models are the default members, whose scale is the one of the
 * model that takes the seat. Returns the routes a read is still owed for, which
 * the member's check says.
 */
export async function prepareMembers(core: Core, probe: ProviderProbe, threadId: string, models: string[], timeoutMs = PROBE_TIMEOUT_MS, defaults = false): Promise<Set<string>> {
  await core.delegation.prepareRoutes(threadId, probe, models);
  const parent = core.threads.require(threadId);
  const unread = new Set<string>();
  const read = async (model: string, request: Parameters<ProviderProbe>[0]) => { unread.add(model); try { await probe(request); } finally { unread.delete(model); } };
  const reads = Promise.allSettled(models.map(async model => {
    const providerId = providersNamed(core, model)?.[0];
    const account = providerId === undefined ? undefined : accountFor(core, parent, providerId);
    if (account !== undefined && PROBED_PROTOCOLS.includes(core.providers.require(account.providerId).protocol)
      && !hasNamedModel(catalog(core, parent, true).choices, model)) {
      await read(model, { providerId: account.providerId, accountId: account.id, refresh: true });
    }
    const seat = defaults ? defaultSeat(core, parent, model) : model;
    const route = core.delegation.resolve(parent.id, { profileId: null, model: seat });
    const provider = core.providers.require(route.providerId);
    if (provider.protocol === 'acp' && route.model !== null && needsModelDiscovery(provider, route.accountId, route.model, COUNCIL_DEFAULT_EFFORT, null)) {
      await read(seat, { providerId: route.providerId, accountId: route.accountId, model: route.model });
    }
  }));
  let timer: ReturnType<typeof setTimeout> | undefined;
  await Promise.race([reads, new Promise(resolve => { timer = setTimeout(resolve, timeoutMs); })]);
  clearTimeout(timer);
  return unread;
}

export function registerCouncil(core: Core, probe: ProviderProbe): void {
  const object = <T>(params: T | undefined | null): T => {
    if (params === null || typeof params !== 'object') throw invalidParams('params: expected an object');
    return params;
  };
  core.router.register('council.start', async params => {
    const body = object(params);
    const { parent, routes, named, known } = core.council.admit(body);
    if (known) return known;
    return core.council.start(body, await prepareMembers(core, probe, parent.id, routes, PROBE_TIMEOUT_MS, !named));
  });
  core.router.register('council.again', (params, ctx) => core.council.again(object(params), ctx.connection.identity.principal));
  core.router.register('council.list', params => core.council.list(object(params ?? {})));
  core.router.register('council.get', params => core.council.get(object(params)));
  core.router.register('council.table', (params, ctx) => core.council.table(object(params), ctx.connection.identity.principal));
  core.router.register('council.post', params => core.council.post(object(params)));
  core.router.register('council.closeRound', params => core.council.closeRound(object(params)));
  core.router.register('council.stop', (params, ctx) => core.council.stop(object(params), ctx.connection.identity.principal));
}
