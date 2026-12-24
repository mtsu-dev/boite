/** The provider list, its reload and dry run, and the model catalog a probe reads. */
import { RpcErrorCode, checkLocalAcpCommand, providerEnabled, subscriptionProxyOf, subscriptionProxyOnly, resolveModelSelection, threadActive, tierOf, type Account, type ModelInfo, type ProviderId, type ProviderSummary, type RpcResult, type Thread } from '@boite/contracts';
import { agentListsModels } from '../agent-listed';
import { claudeModelName } from '../model-label';
import { RpcFailure } from '../client';
import { CLAUDE_MODELS } from './accounts-seed';
import { DSH_GATEWAY_MODELS, MUSE_EFFORT, PI_EFFORT, PROBE_MS, PROBED_MODELS, UPDATABLE_ID } from './providers';
import { checkCliGateway, turnedOff } from './checks';
import { DATA_DIR } from './shared';
import type { FakeContext, FakeMethods } from './context';
import { markBlockedProviders, policyRefusal } from './policy';

const readAt = new WeakMap<ModelInfo[], number>();

/**
 * The core's `modelsFor`: the descriptor's list, after what the last probe of
 * this account read, and a model both list only once.
 */
/**
 * The provider list announced, then the model lists dropped with it, as the
 * core's probe cache drops only the providers whose setup changed.
 */
export function announceProviders(ctx: FakeContext, dropped: readonly ProviderId[]): { loaded: ProviderSummary[]; rejected: [] } {
  for (const id of dropped) dropsOf(ctx).set(id, (dropsOf(ctx).get(id) ?? 0) + 1);
  // The lists read before go too, as the core's probe cache drops them.
  for (const key of [...ctx.modelCatalogs.keys()]) if (dropped.includes(key.split('::')[0]!)) ctx.modelCatalogs.delete(key);
  const result = { loaded: structuredClone(ctx.providers), rejected: [] as [] };
  ctx.emit('providers.updated', structuredClone(result));
  if (dropped.length > 0) ctx.emit('providers.catalogsDropped', { providerIds: [...dropped] });
  return result;
}

/** How many times each provider's lists were dropped: a read started before a drop is outdated, as the core's is. */
const drops = new WeakMap<FakeContext, Map<ProviderId, number>>();
const dropsOf = (ctx: FakeContext): Map<ProviderId, number> => {
  let map = drops.get(ctx);
  if (map === undefined) drops.set(ctx, map = new Map());
  return map;
};

/** What each provider's model list depends on: a change drops that list. */
export function providerSetups(ctx: FakeContext): Map<ProviderId, string> {
  return new Map(ctx.providers.map(provider => [provider.id, JSON.stringify(provider)]));
}

/** The providers whose setup differs between two readings, the removed and added ones included. */
export function changedSetups(before: Map<ProviderId, string>, after: Map<ProviderId, string>): ProviderId[] {
  return [...new Set([...before.keys(), ...after.keys()])].filter(id => before.get(id) !== after.get(id));
}

export function modelsOf(ctx: FakeContext, providerId: string, accountId: string): ModelInfo[] {
  const described = ctx.providers.find(p => p.id === providerId)?.models ?? [];
  const probed = ctx.modelCatalogs.get(providerId + '::' + accountId);
  if (probed === undefined) return described;
  const known = new Set(probed.map((model) => model.id));
  return [...probed, ...described.filter((model) => !known.has(model.id))];
}

export function threadModel(ctx: FakeContext, thread: Pick<Thread, 'providerId' | 'accountId' | 'model'>): ModelInfo | undefined {
  if (!thread.model) return undefined;
  return resolveModelSelection(modelsOf(ctx, thread.providerId, thread.accountId), thread.model)?.model;
}

/** As the core: the tier the speed names, which is `priority` for a `fast` the model no longer lists. */
export function checkSpeed(ctx: FakeContext, providerId: string, accountId: string, model: string | null, speed: string | null): string | null {
  if (speed === null) return null;
  const models = modelsOf(ctx, providerId, accountId);
  const tier = tierOf(resolveModelSelection(models, model)?.model.speeds, speed);
  if (tier === null) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'the model does not offer this speed' });
  return tier;
}

/** Match the core's automatic discovery before a new model, effort or speed is checked. */
export async function discoverSelection(ctx: FakeContext, providerId: string, accountId: string, model: string | null, effort: string | null, speed: string | null, held = false): Promise<void> {
  const provider = ctx.providers.find(p => p.id === providerId);
  if (model === null || !provider || !agentListsModels(provider.protocol)) return;
  const listed = resolveModelSelection(modelsOf(ctx, providerId, accountId), model)?.model;
  const missingEffort = effort !== null && listed?.effort === undefined;
  if ((provider.protocol === 'acp' && missingEffort) || (!ctx.modelCatalogs.has(providerId + '::' + accountId) &&
    (listed === undefined || missingEffort || (speed !== null && listed.speeds === undefined)))) {
    await probe(ctx, providerId, accountId);
  }
  // The thread's own model may be gone from Claude Code's list, which still runs it.
  if (held && provider.protocol === 'claude-sdk' && !resolveModelSelection(modelsOf(ctx, providerId, accountId), model)) {
    await probe(ctx, providerId, accountId, false, model);
  }
}

/** Claude Code launched on a model its list lacks adds that model's row; later reads keep it among the older ones. */
function withFormer(models: ModelInfo[], before: ModelInfo[], model: string | undefined): ModelInfo[] {
  const former = before.filter(row => row.legacy && !models.some(listed => listed.id === row.id));
  const id = model?.replace(/^claude\/(?=claude-)/, '');
  if (id && /^claude-[^/]+$/.test(id) && !resolveModelSelection([...models, ...former], id)) {
    former.push({ id, name: claudeModelName(id), legacy: true, effort: { ...structuredClone(models.find(row => row.id === 'claude-opus-5-6')!.effort!), default: 'high' } });
  }
  return [...models, ...former];
}

/**
 * ACP, Codex and pi probe their own catalogs. Demo models are explicitly
 * named as such; only OpenCode uses the large catalog fixture. `signIn`: the
 * read a sign-in asked for, which `providers.probed` names as the core does.
 * `model`: one the list may lack (`withFormer`).
 */
export async function probe(ctx: FakeContext, providerId: string, accountId: string, signIn = false, model?: string): Promise<RpcResult<'providers.probe'>> {
  const provider = ctx.providers.find((p) => p.id === providerId);
  if (!provider) {
    throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `unknown provider ${providerId}` });
  }
  const account = ctx.accounts.find((a) => a.id === accountId);
  if (!account) throw ctx.notFound('account', accountId);
  if (account.providerId !== providerId) {
    throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'the account belongs to another provider' });
  }
  // The probe starts the agent: a provider turned off lists nothing.
  if (!providerEnabled(provider)) throw turnedOff(provider);
  checkCliGateway(ctx, provider, account);
  const dynamic = agentListsModels(provider.protocol);
  if (dynamic && !provider.available) {
    throw new RpcFailure({ code: RpcErrorCode.Unavailable, message: `${provider.name} is not available on this machine` });
  }
  // As the core: an agent that runs behind the gateway alone lists nothing
  // without it, and with it lists only the gateway's DeepSeek models.
  const gatewayOnly = subscriptionProxyOnly(provider);
  if (gatewayOnly && !subscriptionProxyOf(ctx.settings, provider)) {
    throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${provider.name} runs only through Douane; turn it on in Settings to list its models`, data: { providerId } });
  }
  let models = structuredClone(provider.models);
  const dropsAt = dropsOf(ctx).get(providerId) ?? 0;
  if (gatewayOnly) {
    models = DSH_GATEWAY_MODELS.map(model => structuredClone(model));
    await new Promise((resolve) => setTimeout(resolve, PROBE_MS));
  } else if (dynamic) {
    models = provider.protocol === 'claude-sdk' ? withFormer(structuredClone(CLAUDE_MODELS), ctx.modelCatalogs.get(providerId + '::' + accountId) ?? [], model) : provider.id === UPDATABLE_ID ? structuredClone(PROBED_MODELS) : [
      ...models,
      { id: `${provider.id}-demo`, name: `${provider.name} demo model`, default: false, ...(provider.protocol === 'codex-appserver' ? { media: ['audio' as const], effort: { levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }], default: 'high' }, speeds: [{ id: 'fast', label: 'Fast' }, { id: 'ultrafast', label: 'Ultrafast' }] } : provider.protocol === 'muse' ? { effort: MUSE_EFFORT } : provider.protocol === 'pi' ? { effort: PI_EFFORT, images: false } : {}) }
    ];
    await new Promise((resolve) => setTimeout(resolve, PROBE_MS));
  }
  if ((dropsOf(ctx).get(providerId) ?? 0) !== dropsAt) {
    throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'the provider or account changed during discovery; refresh models' });
  }
  ctx.modelCatalogs.set(providerId + '::' + accountId, models);
  const probedAt = ctx.now();
  readAt.set(models, probedAt);
  ctx.emit('providers.probed', { providerId, accountId, models: structuredClone(models), probedAt, ...(signIn ? { signIn } : {}) });
  return { models, probedAt };
}

/** The core's `accounts.ensureDefaults`: a provider that is here, turned on and has no account gets its default one. */
function ensureDefaults(ctx: FakeContext): void {
  for (const provider of ctx.providers) {
    if (!provider.available || !providerEnabled(provider) || ctx.removedDefaultProviders.has(provider.id) || ctx.accounts.some(account => account.providerId === provider.id)) continue;
    // With no seeded CLI login, a piped sign-in creates only its isolated account.
    if (!provider.alwaysIsolated && provider.login && provider.login.kind !== 'terminal') continue;
    const id = `a-${++ctx.seq}`;
    const account: Account = {
      id, providerId: provider.id, label: 'Default',
      isolationDir: provider.alwaysIsolated ? `${DATA_DIR}/accounts/${id}` : null,
      status: provider.alwaysIsolated ? 'unauthenticated' : 'ok', identity: null, createdAt: ctx.now(),
    };
    ctx.accounts.push(account);
    ctx.emit('accounts.updated', structuredClone(account));
  }
}

export function providerCatalogMethods(ctx: FakeContext) {
  const refreshing = new Map<string, { catalog: ModelInfo[]; read: Promise<RpcResult<'providers.probe'>> }>();
  return {
    // The core's `providers.setEnabled`: the same answer and the same event, and
    // nothing at all when the switch already stands where it is asked to go.
    'providers.setEnabled': async (params) => {
      const provider = ctx.providers.find(entry => entry.id === params.providerId);
      if (!provider) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `unknown provider ${params.providerId}`, data: { providerId: params.providerId } });
      if (typeof params.enabled !== 'boolean') {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'enabled must be true or false', data: { field: 'enabled', expected: 'a boolean' } });
      }
      markBlockedProviders(ctx, ctx.providers);
      // As the core: no switch turns on a provider the admin policy keeps off.
      if (params.enabled && provider.policy) throw policyRefusal(ctx, provider.policy.policy);
      if (providerEnabled(provider) === params.enabled) return { loaded: structuredClone(ctx.providers), rejected: [] };
      provider.enabled = params.enabled;
      // A login the user already has is adopted now, as it is when a provider is installed.
      if (params.enabled) ensureDefaults(ctx);
      const result = announceProviders(ctx, [provider.id]);
      ctx.agents.providersChanged();
      return result;
    },
    'providers.list': async () => {
      return { loaded: structuredClone(markBlockedProviders(ctx, ctx.providers)), rejected: [] };
    },
    'providers.reload': async () => {
      // As the core: a reload that changes no provider tells nobody, so a page
      // that reloads on focus keeps every model list it already read.
      const before = providerSetups(ctx);
      ensureDefaults(ctx);
      markBlockedProviders(ctx, ctx.providers);
      const changed = changedSetups(before, providerSetups(ctx));
      if (changed.length > 0) return announceProviders(ctx, changed);
      return { loaded: structuredClone(ctx.providers), rejected: [] };
    },
    'providers.probe': async (params) => {
      // The fixture catalogue already carries each model's own scale: a probe
      // naming a model answers the same list, with a Claude model it lacks added.
      if (params.model !== undefined && (typeof params.model !== 'string' || params.model.length === 0)) {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'model must be a non-empty string when given', data: { field: 'model', expected: 'a non-empty string' } });
      }
      const key = params.providerId + '::' + params.accountId;
      const cached = ctx.modelCatalogs.get(key);
      const pending = refreshing.get(key);
      if (cached && (params.revalidate || params.refresh)) {
        let read = pending?.catalog === cached ? pending.read : undefined;
        if (!read) {
          read = probe(ctx, params.providerId, params.accountId).finally(() => {
            if (refreshing.get(key)?.read === read) refreshing.delete(key);
          });
          refreshing.set(key, { catalog: cached, read });
        }
        if (params.refresh) return read;
        void read.catch(() => undefined);
        return { models: structuredClone(cached), probedAt: readAt.get(cached) ?? ctx.now() };
      }
      return probe(ctx, params.providerId, params.accountId, false, params.model);
    },
    // The core's `providers/local-command.ts`, on a Windows machine where every
    // program is found: the same checks, ids, refusals and event.
    'providers.addLocal': async (params) => {
      const checked = checkLocalAcpCommand(params, 'windows');
      if (!checked.ok) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: checked.refusal.message, data: { field: checked.refusal.field, expected: checked.refusal.expected } });
      const { id, command } = checked;
      if (ctx.providers.some(entry => entry.id === id)) {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `a provider with the id ${id} already exists`, data: { field: 'name', expected: 'a name no other provider uses', providerId: id } });
      }
      ctx.providers.push({
        id, name: command.name, shortName: command.name, protocol: 'acp', source: 'user', available: true,
        executable: checked.executable.kind === 'file'
          ? checked.executable.value
          : `${DATA_DIR}\\demo\\${checked.executable.value}${checked.executable.value.toLowerCase().endsWith('.exe') ? '' : '.exe'}`,
        models: [{ id: 'default', name: 'Agent default', default: true }],
        capabilities: { approvals: true, hooks: false, checkpoint: false, images: true, planMode: false, resume: true },
        login: false, alwaysIsolated: false, install: null, titles: false, enabled: true, descriptorRevision: `${id}-1`,
      });
      markBlockedProviders(ctx, ctx.providers);
      ensureDefaults(ctx);
      return { providerId: id, ...announceProviders(ctx, [id]) };
    },
    'providers.removeLocal': async (params) => {
      const provider = ctx.providers.find(entry => entry.id === params.providerId);
      if (!provider) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `unknown provider ${params.providerId}`, data: { providerId: params.providerId } });
      if (provider.source !== 'user') {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${provider.name} ships with Boite and cannot be removed; turn it off instead`, data: { providerId: provider.id, field: 'providerId', expected: 'a provider added on this machine' } });
      }
      if ([...ctx.threads.values()].some(thread => thread.providerId === provider.id && threadActive(thread.status))) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: `a turn of ${provider.name} is still running: stop it first`, data: { providerId: provider.id } });
      }
      ctx.providers = ctx.providers.filter(entry => entry.id !== provider.id);
      return announceProviders(ctx, [provider.id]);
    },
  } satisfies Partial<FakeMethods>;
}
