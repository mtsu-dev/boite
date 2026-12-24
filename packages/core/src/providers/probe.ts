import { accountProvider, isAgyCli, requireAgy } from './antigravity-cli.ts';
import { providerOffFailure } from '../policy.ts';
import { resolveModelSelection, subscriptionProxyOnly, subscriptionProxyName, SUBSCRIPTION_PROXY_KIND_PROVIDERS, type AccountId, type ModelInfo, type ProviderId, type RpcEvents, type RpcParams, type RpcResult, type ThreadId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { discardProbes, forgetProbes, getDriver, holdModels, probedModelsOf, probeModels, readModelsOf, refreshProbes, rememberExternalModels, settleRefresh } from '../drivers/index.ts';
import { launchTemp, type LaunchTemp } from '../drivers/launch-temp.ts';
import { publicModel } from '../drivers/model-capabilities.ts';
import { mergeProxyModels, readSubscriptionProxyModels, savedRowOffered } from '../subscription-proxy.ts';
import { invalidParams, refused } from '../errors.ts';
import { logMessageOf } from '../log-errors.ts';
import { accountCatalogIdentity } from './catalog-identity.ts';
import { candidatePrograms, pendingCommandVersion, profileFor } from './resolve.ts';
import { catalogDropsOf, countCatalogDrop, forgetSavedCatalog, readLegacyNativeList, readNativeList, readSavedCatalog, saveCatalog, saveNativeList, savedCatalogContext } from './saved-catalogs.ts';

/** Per core, the accounts whose sign-in asked for their list, each under the token of that request. */
const signInReads = new WeakMap<Core, Map<string, symbol>>();

/**
 * Marks the account's next list read as the one its sign-in asked for:
 * `providers.probed` says so (`signIn`), and clients open the composer on the
 * provider's default model. The read that answers takes the mark; the returned
 * call drops it if none did.
 */
export function markSignInRead(core: Core, providerId: ProviderId, accountId: AccountId): () => void {
  const key = JSON.stringify([providerId, accountId]);
  const token = Symbol(key);
  let marks = signInReads.get(core);
  if (marks === undefined) signInReads.set(core, marks = new Map());
  marks.set(key, token);
  return () => { if (marks.get(key) === token) marks.delete(key); };
}

/** True once for the read that answers a sign-in (`markSignInRead`). */
function takeSignInRead(core: Core, providerId: ProviderId, accountId: AccountId): boolean {
  return signInReads.get(core)?.delete(JSON.stringify([providerId, accountId])) ?? false;
}

/** The synthetic thread a probe process runs under, so the trace shows it like a login. */
export function probeThreadId(providerId: ProviderId, accountId: AccountId): ThreadId {
  return `probe:${providerId}:${accountId}`;
}

/**
 * Claude, ACP, Codex and pi list models through one temporary process.
 * Echo uses its descriptor. The probe's empty working directory
 * keeps project instructions and the core's journal outside that session.
 *
 * The caller is answered as soon as the models are read. Stopping the process
 * and removing its directory, up to a second more for Claude, land in
 * `cleanups`: the account's next probe waits for them, the picker does not.
 */
async function probeProvider(
  core: Core,
  providerId: ProviderId,
  accountId: AccountId,
  isCurrent: () => boolean,
  cleanups: Promise<void>[],
  natives: Map<string, ModelInfo[]>,
  model?: string,
  read: ReadOptions = {},
): Promise<{ result: RpcResult<'providers.probe'>; partial: boolean }> {
  const { moved, identity, wholeList } = read;
  const provider = core.providers.require(providerId);
  const account = core.accounts.require(accountId);
  if (account.providerId !== provider.id) {
    throw refused('the account belongs to another provider', {
      accountId,
      accountProviderId: account.providerId,
      providerId: provider.id,
    });
  }
  // The probe starts the agent: a provider turned off lists nothing.
  if (!core.providers.enabled(provider.id)) {
    throw providerOffFailure(provider.name, core.providers.policyBlock(provider.id), { providerId: provider.id });
  }

  if (isAgyCli(account)) requireAgy(core, provider);
  const proxyModels = await readSubscriptionProxyModels(core, provider);
  // An agent that runs behind the gateway alone has nothing to list, and nothing to start, without it.
  if (proxyModels === null && subscriptionProxyOnly(provider)) throw refused(gatewayOnly(provider.id, provider.name), { providerId: provider.id });
  const checkMoved = moved === undefined ? undefined : () => { if (moved()) throw new CatalogMoved(); };
  if (proxyModels !== null) return probeThroughGateway(core, provider, accountId, isCurrent, cleanups, natives, proxyModels, model, checkMoved, identity, wholeList);
  try {
    const piContext = provider.protocol === 'pi' ? savedCatalogContext(core, provider.id, accountId) : null;
    const checkCatalog = piContext === null ? checkMoved : () => {
      checkMoved?.();
      if (piContext.key === savedCatalogContext(core, provider.id, accountId)?.key) return;
      if (isCurrent()) getDriver('pi').forgetProbes?.({ providerId, accountId });
      throw refused("pi's models.json changed during discovery; refresh models");
    };
    const native = await probeNative(core, provider, account.id, cleanups, model, checkCatalog, identity);
    const { probedAt } = native;
    const models = native.models.map(publicModel);
    core.accounts.require(account.id);
    if (!isCurrent()) throw refused('the provider or account changed during discovery; refresh models');
    // Checked again here for a driver that keeps its list without asking.
    checkCatalog?.();
    if (piContext !== null) {
      // Save under the input that was read even if the file changes again after the validation.
      try { saveCatalog(core, provider.id, accountId, { models, probedAt }, true, piContext.key); }
      catch (error) { core.log('warn', `saving the ${provider.id} model list: ${logMessageOf(error)}`); }
    }
    // Read under the new login (`isCurrent`), so it answers a sign-in that asked for it.
    const signIn = takeSignInRead(core, provider.id, account.id);
    core.bus.emit('providers.probed', { providerId: provider.id, accountId: account.id, models, probedAt, ...(signIn ? { signIn } : {}) });
    return { result: { models, probedAt }, partial: false };
  } catch (error) {
    if (!(error instanceof CatalogMoved)) core.logs.record('warn', logMessageOf(error), { source: provider.id, event: 'provider.probeFailed', threadId: probeThreadId(provider.id, account.id) });
    throw error;
  }
}

/** Why an agent that runs behind a subscription proxy alone lists nothing: which gateway it needs. */
function gatewayOnly(providerId: ProviderId, name: string): string {
  const kinds = Object.entries(SUBSCRIPTION_PROXY_KIND_PROVIDERS).filter(([, ids]) => ids.includes(providerId)).map(([kind]) => subscriptionProxyName(kind as keyof typeof SUBSCRIPTION_PROXY_KIND_PROVIDERS));
  return `${name} runs only through ${kinds.join(' or ') || 'a subscription proxy'}; turn it on in Settings to list its models`;
}

/**
 * The agent's program or model configuration changed while it answered: what
 * it read is not published, cached or saved, and one read starts again.
 */
class CatalogMoved extends Error {
  constructor() { super('the agent or its model configuration changed during discovery'); }
}

interface ReadOptions {
  /** Whether the agent's program or model configuration changed since the read began. */
  moved?: () => boolean;
  /** The identity the read started under: a warm host started under another one does not answer it. */
  identity?: string;
  /** A request for one model that reads the agent's whole list, after a change: it is kept like a list read. */
  wholeList?: boolean;
}

/** Keep the native reading with its provenance, scoped to the account and gateway. */
async function probeThroughGateway(
  core: Core, provider: ReturnType<Core['providers']['require']>, accountId: AccountId,
  isCurrent: () => boolean, cleanups: Promise<void>[], natives: Map<string, ModelInfo[]>, proxyModels: ModelInfo[], model?: string,
  checkMoved?: () => void,
  identity?: string,
  wholeList = false,
): Promise<{ result: RpcResult<'providers.probe'>; partial: boolean }> {
  const lane = JSON.stringify([provider.id, accountId]);
  const proxyOnly = subscriptionProxyOnly(provider);
  let native: ModelInfo[] | null = null;
  try { native = (await probeNative(core, provider, accountId, cleanups, model, checkMoved, identity)).models; }
  catch (error) {
    if (error instanceof CatalogMoved || proxyOnly) throw error;
    core.logs.record('warn', logMessageOf(error), { source: provider.id, event: 'provider.probeFailed', threadId: probeThreadId(provider.id, accountId) });
  }
  if (!isCurrent()) throw refused('the subscription proxy changed during discovery; refresh models');
  // A native read that failed while the agent changed is read again too, before the fallback is published.
  checkMoved?.();
  if (!proxyOnly && native !== null && (model === undefined || wholeList)) {
    natives.set(lane, native);
    try { saveNativeList(core, provider.id, accountId, native); }
    catch (error) { core.log('warn', `saving the ${provider.id} agent list: ${logMessageOf(error)}`); }
  }
  const kept = native ?? natives.get(lane) ?? readNativeList(core, provider.id, accountId) ?? readLegacyNativeList(core, provider.id, accountId);
  // The gateway's reading is the whole list of an agent that runs behind it alone: whatever the agent says it knows stays out.
  const models = proxyOnly ? proxyModels : mergeProxyModels(kept ?? [], proxyModels, provider.protocol);
  const probedAt = Date.now();
  rememberExternalModels(provider.protocol, provider.id, accountId, models);
  core.bus.emit('providers.probed', { providerId: provider.id, accountId, models, probedAt });
  return { result: { models, probedAt }, partial: native === null };
}

/**
 * One temporary agent process lists its models; every path stops it and
 * removes its directory, in a cleanup pushed to `cleanups` rather than awaited.
 */
async function probeNative(
  core: Core,
  provider: ReturnType<Core['providers']['require']>,
  accountId: AccountId,
  cleanups: Promise<void>[],
  model?: string,
  checkCatalog?: () => void,
  identity?: string,
): Promise<{ models: ModelInfo[]; probedAt: number }> {
  const account = core.accounts.require(accountId);
  provider = accountProvider(core, provider, account);
  const threadId = probeThreadId(provider.id, account.id);
  const cleanupContext = { source: provider.id, event: 'provider.probeCleanup', threadId };
  const log = (message: string): void => core.log('warn', `probing ${provider.id}: ${message}`, cleanupContext);
  // The account owns the probe: removing it stops this process and waits for it.
  // A probe runs the same executable a turn would, so its children hold the same lease.
  const operation = core.accounts.operations.open(account.id, provider.id, threadId, log);
  let temp: LaunchTemp | null = null;
  try {
    temp = launchTemp(provider, account.isolationDir);
    const accountEnv = core.accounts.accountEnv(account, provider);
    const { models, probedAt } = await probeModels(provider.protocol, {
      provider,
      accountId: account.id,
      accountEnv: temp === null ? accountEnv : { ...accountEnv, ...temp.env },
      cwd: operation.scratch('boite-probe-'),
      catalogThread: core.drafts.catalogThread(provider.id, account.id)
        ?? core.threads.list({}).find(thread => thread.providerId === provider.id && thread.accountId === account.id && core.threads.focus.viewed(thread.id)),
      // A thread's warm agent started before the program changed still runs the old one.
      ...(identity === undefined ? {} : { catalogIdentity: identity }),
      ...(model === undefined ? {} : { model }),
      checkCatalog,
      spawnChild: operation.spawnChild,
      killTree: operation.killTree,
      letExit: operation.letExit,
      log: (level, message, context) => {
        core.log(level, message, { ...context, source: provider.id, event: 'provider.probe', threadId });
      },
    });
    return { models, probedAt };
  } finally {
    // A descendant can hold the directory after the direct child closed. Neither
    // waiting for it nor removing the directory may replace the models just read.
    cleanups.push(operation.close().then(() => temp?.dispose(log)));
  }
}

/**
 * Past this age, a list served from the cache is read again in the background.
 * An agent updated or reconfigured outside Boite does not wait for it: a list
 * served under another `catalogIdentity` than the one its read started under
 * is read again behind the answer at once.
 */
export const STALE_CATALOG_MS = 6 * 60 * 60 * 1000;
/** After a read that failed, or reached the gateway without the agent, the next background read waits this long. */
export const RETRY_CATALOG_MS = 5 * 60 * 1000;

export type ProviderProbe = (params: RpcParams<'providers.probe'>) => Promise<RpcResult<'providers.probe'>>;

export function registerProbeMethods(core: Core): ProviderProbe {
  /** Bumped at every providers list announced, which outdates every probe. */
  let revision = 0;
  /** Bumped when the subscription proxy changes. */
  let proxyRevision = 0;
  let proxyConfig = JSON.stringify(core.settings.get().subscriptionProxy);
  /** Bumped per account: another account signing in says nothing about this one's models. */
  const accountRevisions = new Map<AccountId, number>();
  const accountRevision = (accountId: AccountId): number => accountRevisions.get(accountId) ?? 0;
  const bumpAccount = (accountId: AccountId): void => {
    accountRevisions.set(accountId, accountRevision(accountId) + 1);
  };
  const pending = new Map<string, Promise<RpcResult<'providers.probe'>>>();
  // Whether a read under way was outdated since it started: the core refuses it, so a request made since joins none.
  const outdatedReads = new WeakMap<Promise<RpcResult<'providers.probe'>>, () => boolean>();
  const joinable = (key: string) => {
    const request = pending.get(key);
    return request === undefined || outdatedReads.get(request)?.() === true ? undefined : request;
  };
  /** When each account's list was last read, for an answer served from the cache. Dropped with the catalog. */
  const answered = new Map<string, number>();
  /** When each account's list is next read in the background, by this core's clock: an agent's `probedAt` may be its own. */
  const nextReadAt = new Map<string, number>();
  /** The agent's own last list per account, kept for a gateway read the agent failed. */
  const natives = new Map<string, ModelInfo[]>();
  /**
   * The program and configuration each account's last read started under
   * (`catalogIdentity`), failed reads included, so one change starts one read.
   */
  const readUnder = new Map<string, string>();
  /** The list each account's last read answered, shown while a driver that dropped it on a change reads again. */
  const shown = new Map<string, RpcResult<'providers.probe'>['models']>();
  /** Accounts whose last read failed: their last list still answers until a read succeeds. */
  const failed = new Set<string>();
  const forgetAnswered = (accountId?: AccountId, providerId?: ProviderId): void => {
    for (const map of [answered, nextReadAt, natives, readUnder, shown, failed]) {
      for (const lane of map.keys()) {
        const [laneProvider, laneAccount] = JSON.parse(lane) as string[];
        if ((accountId === undefined || laneAccount === accountId) && (providerId === undefined || laneProvider === providerId)) map.delete(lane);
      }
    }
  };
  /**
   * A provider's descriptor as a list read depends on it. A reload re-reads
   * every descriptor into new objects, so an unchanged one is told apart by
   * its content; the object itself also counts, for one edited in place.
   */
  type DescriptorAt = { object: ReturnType<Core['providers']['get']>; content: string | undefined };
  const descriptorAt = (providerId: ProviderId): DescriptorAt => {
    const object = core.providers.get(providerId);
    return { object, content: object === undefined ? undefined : JSON.stringify(object) };
  };
  const sameDescriptor = (before: DescriptorAt, now: DescriptorAt): boolean =>
    before.object === now.object || (before.content !== undefined && before.content === now.content);
  /** What a providers list announces about one provider that its lists depend on: its descriptor, its switch and the policy on it. */
  type Setup = { descriptor: DescriptorAt; enabled: boolean; policy: string };
  const setupOf = (providerId: ProviderId): Setup => ({
    descriptor: descriptorAt(providerId),
    enabled: core.providers.enabled(providerId),
    policy: JSON.stringify(core.providers.policyBlock(providerId) ?? null),
  });
  const sameSetupAs = (before: Setup | undefined, now: Setup | undefined): boolean =>
    before !== undefined && now !== undefined && sameDescriptor(before.descriptor, now.descriptor)
    && before.enabled === now.enabled && before.policy === now.policy;
  /** Each provider's setup at the last list announced. */
  let announcedSetups = new Map<ProviderId, Setup>();
  const setupsNow = (ids: Iterable<ProviderId>): Map<ProviderId, Setup> => new Map([...ids].map(id => [id, setupOf(id)]));
  announcedSetups = setupsNow(core.providers.list().loaded.map(provider => provider.id));
  /** What the account's list would be read from now; null when the provider or the account is gone. */
  const identityOf = (providerId: ProviderId, accountId: AccountId): string | null => {
    const provider = core.providers.get(providerId);
    const account = core.journal.getAccount(accountId);
    if (provider === undefined || account === null || account.providerId !== providerId) return null;
    // A file the core cannot stat counts as missing; an error here must not cost the answer.
    try { return accountCatalogIdentity(core, provider, account); } catch (error) {
      core.log('warn', `reading what the ${providerId} model list depends on: ${logMessageOf(error)}`);
      return null;
    }
  };
  /** Whether the program or a model source changed since the account's last read started. A lane never read is due anyway. */
  const changedSinceRead = (providerId: ProviderId, accountId: AccountId, lane: string): boolean => {
    const before = readUnder.get(lane);
    return before !== undefined && identityOf(providerId, accountId) !== before;
  };

  /** The last probe of each provider and account, settled or not: the next one waits for it. */
  const lanes = new Map<string, Promise<void>>();

  function cachedCatalog(providerId: ProviderId, accountId: AccountId, lane: string): RpcResult<'providers.probe'> | null {
    const provider = core.providers.require(providerId);
    const known = answered.get(lane);
    if (known !== undefined) {
      const models = probedModelsOf(provider.protocol, providerId, accountId);
      if (models !== null) return { models: models.map(publicModel), probedAt: known };
      // pi drops its list as soon as its models.json changes. The last one
      // still answers the look, as for any other agent, while the read behind
      // it runs, and after that read failed until a read succeeds;
      // validation does not accept it meanwhile.
      const last = shown.get(lane);
      return last !== undefined && (failed.has(lane) || changedSinceRead(providerId, accountId, lane)) ? { models: last, probedAt: known } : null;
    }
    // A list from sign-in or from a turn takes precedence over the saved one.
    if (!core.providers.enabled(providerId) || readModelsOf(provider.protocol, providerId, accountId) !== null) return null;
    const saved = readSavedCatalog(core, providerId, accountId);
    if (saved === null) return null;
    const models = saved.models.filter(row => savedRowOffered(core, provider, row.id));
    // Validation accepts the advertised list while a fresh read is in flight.
    holdModels(providerId, accountId, models, provider.protocol === 'pi'
      ? () => saved.context === savedCatalogContext(core, providerId, accountId)?.key : undefined);
    return { models, probedAt: saved.probedAt };
  }

  /**
   * The identity a read starts under, taken just before the agent starts. It
   * waits for a version read in flight, since a program not read yet resolves
   * to nothing, and for the copy of the user's shared files an isolated account
   * gets before every spawn, so it names what the agent is about to read. A
   * provider turned off starts neither.
   */
  const identityBeforeRead = async (providerId: ProviderId, accountId: AccountId): Promise<string | null> => {
    // A reload that came while this read waited in its lane or on a version must announce first: the read starts under
    // the setup the clients are told of, and a reload after this point outdates it (`isCurrent`).
    do {
      await core.providers.published();
      const profile = profileFor(core.providers.require(providerId));
      if (profile !== undefined && core.providers.enabled(providerId)) {
        // A read can pass the profile on to a candidate not read yet, or find its program replaced while it ran:
        // that read is waited for too, twice per program at most: one rewritten on every read never holds the probe for ever.
        for (let left = 2 * candidatePrograms(profile), read = pendingCommandVersion(profile); read !== undefined && left > 0; left--, read = pendingCommandVersion(profile)) {
          await read.catch(() => undefined);
        }
      }
    } while (!core.providers.isPublished());
    const provider = core.providers.require(providerId);
    const profile = profileFor(provider);
    if (profile !== undefined && core.providers.enabled(providerId)) {
      const account = core.journal.getAccount(accountId);
      // The probe's own spawn reports what could not be prepared.
      if (account !== null && account.providerId === providerId) try { core.accounts.prepare(account, provider); } catch { /* reported by the spawn */ }
    }
    return identityOf(providerId, accountId);
  };

  const remember = (lane: string, identity: string | null): void => {
    if (identity === null) readUnder.delete(lane);
    else readUnder.set(lane, identity);
  };

  // A read asked while a reload runs waits for its announce: it answers under the setup the clients are told of.
  const probe: ProviderProbe = async (params) => {
    await core.providers.published();
    return read(params, false);
  };
  /** Lanes whose look-started refresh a refresh request joined: it reads whatever it finds. */
  const asked = new Set<string>();

  /**
   * `behind`: the refresh a look started behind its answer. It waits in the
   * account's lane behind any read already running there, so it checks again
   * when its turn comes whether that read left anything to refresh.
   */
  const read = (params: RpcParams<'providers.probe'>, behind: boolean): Promise<RpcResult<'providers.probe'>> => {
    const { providerId, accountId, model, refresh } = params;
    if (model !== undefined && (typeof model !== 'string' || model.length === 0)) {
      throw invalidParams('model must be a non-empty string when given', { field: 'model', expected: 'a non-empty string' });
    }
    const lane = JSON.stringify([providerId, accountId]);
    const keyOf = (forModel: string | null, kind: boolean | 'behind') => JSON.stringify([providerId, accountId, forModel, kind]);
    const key = keyOf(model ?? null, behind ? 'behind' : refresh === true);
    const due = () => Date.now() >= (nextReadAt.get(lane) ?? 0) || changedSinceRead(providerId, accountId, lane);
    // A picker can display a saved list. A resumed turn needs effort metadata
    // confirmed by this core, even if a picker has already loaded that list.
    if (!refresh && (model === undefined || (answered.has(lane) && !failed.has(lane) && !due()))) {
      const cached = cachedCatalog(providerId, accountId, lane);
      if (cached !== null && (model === undefined || resolveModelSelection(cached.models, model)?.model.effort !== undefined)) {
        // A stale list answers immediately while one background refresh reads the new one.
        // So does a list read under another program or configuration than stands now.
        if (!joinable(keyOf(null, true))) {
          // A picker reopening after five minutes requests a read even before the core's own deadline.
          if (params.revalidate) asked.add(lane);
          if (!joinable(keyOf(null, 'behind')) && (params.revalidate || due())) {
            void read({ providerId, accountId, refresh: true }, true).catch(() => undefined);
          }
        }
        return Promise.resolve(cached);
      }
    }
    // A request made after a change waits behind the read that change outdated, in the account's lane, and reads again.
    const existing = joinable(key);
    if (existing) return existing;
    // A refresh asked while a look's refresh waits or reads joins it, and makes sure it reads.
    const behindRead = refresh && !behind && model === undefined ? joinable(keyOf(null, 'behind')) : undefined;
    if (behindRead) {
      asked.add(lane);
      return behindRead;
    }
    // One probe at a time per account: they share a synthetic thread, so the
    // `killTree` that ends one would take a second one's process with it, and a
    // refresh would drop the cache entry the other is still filling. The lane
    // holds until the process has exited; the caller is answered before that.
    const before = lanes.get(lane) ?? Promise.resolve();
    const cleanups: Promise<void>[] = [];
    const request = before.then(async () => {
      // A reload may have loaded a setup while this waited in the lane: nothing below reads one no client was told of.
      while (!core.providers.isPublished()) await core.providers.published();
      // A read ahead in the lane (a request for one model after a change) may have been that refresh.
      if (behind && !asked.has(lane) && !due()) {
        const cached = cachedCatalog(providerId, accountId, lane);
        if (cached !== null) {
          // A refresh arriving before finally runs must not join this cache-only answer.
          if (pending.get(key) === request) pending.delete(key);
          return cached;
        }
      }
      // Meta discovery can connect Muse and invalidate its old account catalog.
      // Settle that change before recording the revision this probe belongs to.
      if (params.providerId === 'muse') await core.quotas.gateway.read();
      const protocol = core.providers.require(params.providerId).protocol;
      if (params.refresh) {
        const piContext = protocol === 'pi' ? savedCatalogContext(core, providerId, accountId)?.key : undefined;
        refreshProbes(protocol, providerId, accountId, piContext === undefined ? undefined
          : () => piContext === savedCatalogContext(core, providerId, accountId)?.key);
      }
      // A list this read holds answers pi's model checks only while pi's models.json is still the one this read started under.
      const lastContext = protocol === 'pi' ? savedCatalogContext(core, providerId, accountId)?.key : undefined;
      const lastValid = protocol === 'pi' ? () => lastContext !== undefined && lastContext === savedCatalogContext(core, providerId, accountId)?.key : undefined;
      // A request for one model reads behind what the driver kept once the agent changed since.
      // That list answers model checks until a read succeeds, as behind a refresh.
      const heldForModel = !refresh && model !== undefined && changedSinceRead(providerId, accountId, lane)
        ? probedModelsOf(protocol, providerId, accountId) : undefined;
      if (heldForModel !== undefined) {
        discardProbes(protocol, providerId, accountId);
        if (heldForModel !== null) holdModels(providerId, accountId, heldForModel, lastValid);
      }
      // A list a sign-in left with the driver names no program it came from.
      const unreadNow = () => !refresh && model === undefined && !answered.has(lane) && readModelsOf(protocol, providerId, accountId) !== null;
      let unread = unreadNow();
      // Taken once the first identity is known: descriptors re-read while it
      // waited on a version are what that identity, and this read, describe.
      let startedAtRevision = revision;
      let startedAtAccount = accountRevision(params.accountId);
      // A list announced after a version read, this agent's or another's,
      // keeps this provider's descriptor, its switch, the proxy and the
      // account: the read stands under it, and a change of this agent's
      // program or configuration is caught by its identity instead.
      let descriptor = descriptorAt(providerId);
      let proxyAt = proxyRevision;
      // A drop of this provider's lists, by an update from Boite or a switch turned off and on again, may leave every stamp as it was: a read started before it is outdated.
      let dropsAt = catalogDropsOf(core, providerId);
      const sameSetup = () => sameDescriptor(descriptor, descriptorAt(providerId)) && core.providers.enabled(providerId)
        && proxyRevision === proxyAt && accountRevision(params.accountId) === startedAtAccount;
      // A descriptor a reload loaded and has not announced yet outdates the read too: its list would be kept under that setup.
      const isCurrent = () => catalogDropsOf(core, providerId) === dropsAt && sameDescriptor(descriptor, descriptorAt(providerId))
        && ((revision === startedAtRevision && accountRevision(params.accountId) === startedAtAccount) || sameSetup());
      const outdated = () => !isCurrent();
      outdatedReads.set(request, outdated);
      // What a read across a drop left with the driver describes the lists dropped: the read behind it in the lane starts the agent again.
      // Any other change keeps the driver's list, which a sign-in may have just left there.
      const forgetOutdated = () => { if (catalogDropsOf(core, providerId) !== dropsAt) discardProbes(protocol, providerId, accountId); };
      let identity: string | null = null;
      // A request for one model that reads the agent after a change, before it
      // or while it answered, reads its whole list: that read stands for the
      // refresh the change calls for. pi reads only part of its list then.
      let wholeList = heldForModel !== undefined && protocol !== 'pi';
      // The list this read replaces answers model checks while a read the agent moved under is read again, and after it fails.
      let lastList = heldForModel ?? probedModelsOf(protocol, providerId, accountId);
      let heldOnMove = false;
      // A read whose program or configuration moved while the agent answered
      // is dropped and read once more, from a new process. A second move drops
      // that read too and fails like any read: the list held behind it stays,
      // and the next look after the retry delay, or after another change, reads
      // again. An agent that rewrites its own configuration on every run never
      // gets a list it read mid-change published.
      const attempt = async (retry: boolean): Promise<{ result: RpcResult<'providers.probe'>; partial: boolean }> => {
        identity = await identityBeforeRead(providerId, accountId);
        if (!retry) {
          // A drop, a sign-in or another change while the version was read outdated that list: what is left replaces it.
          if (outdated()) lastList = probedModelsOf(protocol, providerId, accountId);
          unread = unreadNow(); // A sign-in may have left its list meanwhile.
          // A refresh reads the agent: a list a sign-in left during the wait goes, the one held behind the refresh stays.
          if (refresh && readModelsOf(protocol, providerId, accountId) !== null) discardProbes(protocol, providerId, accountId);
          startedAtRevision = revision;
          startedAtAccount = accountRevision(params.accountId);
          descriptor = descriptorAt(providerId);
          proxyAt = proxyRevision;
          dropsAt = catalogDropsOf(core, providerId);
        } else {
          if (outdated()) throw refused('the provider or account changed during discovery; refresh models');
          startedAtRevision = revision;
        }
        const startedWith = identity;
        const moved = startedWith === null ? undefined : () => identityOf(providerId, accountId) !== startedWith;
        try {
          return await probeProvider(core, params.providerId, params.accountId, isCurrent, cleanups, natives, params.model,
            { moved, wholeList, ...(startedWith === null ? {} : { identity: startedWith }) });
        } catch (error) {
          // A driver may notice the change first and fail in its own words (pi's models.json).
          if (!(error instanceof CatalogMoved) && moved?.() !== true) throw error;
          // A read the account or the descriptors outdated meanwhile touches neither what replaced it nor the agent again.
          if (outdated()) throw refused('the provider or account changed during discovery; refresh models');
          discardProbes(protocol, providerId, accountId);
          if (lastList !== null) { holdModels(providerId, accountId, lastList, lastValid); heldOnMove = true; }
          if (model !== undefined && protocol !== 'pi') wholeList = true;
          if (retry) {
            identity = identityOf(providerId, accountId);
            throw refused('the agent or its model configuration changed twice during discovery; refresh models');
          }
          // The next agent runs under the same synthetic thread: the last one is gone first.
          await Promise.all(cleanups).catch(() => undefined);
          if (outdated()) throw refused('the provider or account changed during discovery; refresh models');
          return attempt(true);
        }
      };
      return attempt(false).then(({ result, partial }) => {
        if (!isCurrent()) { forgetOutdated(); return result; }
        const completePiList = protocol === 'pi' && !partial;
        // A request for one model after a change read the agent's whole list: it stands for the read a look would start.
        const readAfterChange = (heldForModel !== undefined || wholeList) && readModelsOf(protocol, providerId, accountId) !== null;
        if (refresh || completePiList || readAfterChange || (heldOnMove && readModelsOf(protocol, providerId, accountId) !== null)) settleRefresh(providerId, accountId);
        if (model === undefined || completePiList || readAfterChange) {
          answered.set(lane, result.probedAt);
          shown.set(lane, result.models);
          failed.delete(lane);
          nextReadAt.set(lane, Date.now() + (partial ? RETRY_CATALOG_MS : STALE_CATALOG_MS));
          remember(lane, unread ? null : identity);
          // The driver answered from that list without starting the agent: one read behind it says what it runs now.
          if (unread) void probe({ providerId, accountId, refresh: true }).catch(() => undefined);
        }
        return result;
      }, (error) => {
        forgetOutdated();
        if ((model === undefined || heldForModel !== undefined || wholeList) && isCurrent()) {
          nextReadAt.set(lane, Date.now() + RETRY_CATALOG_MS);
          failed.add(lane);
          remember(lane, identity);
        }
        throw error;
      });
    }).finally(() => {
      if (pending.get(key) === request) {
        pending.delete(key);
        if (behind) asked.delete(lane);
      }
    });
    pending.set(key, request);
    const settled = request.then(() => undefined, () => undefined).then(() => Promise.all(cleanups)).then(() => undefined, () => undefined);
    lanes.set(lane, settled);
    void settled.then(() => {
      if (lanes.get(lane) === settled) lanes.delete(lane);
    });
    return request;
  };
  core.router.register('providers.probe', probe);

  core.bus.onAny((name, payload) => {
    if (name === 'providers.probed') {
      const { providerId, accountId, models, probedAt } = payload as RpcEvents['providers.probed'];
      // pi saves with the configuration it captured before discovery.
      if (core.providers.get(providerId)?.protocol === 'pi') return;
      // A failed write costs the next start its instant list, never this answer.
      try { saveCatalog(core, providerId, accountId, { models, probedAt }, true); }
      catch (error) { core.log('warn', `saving the ${providerId} model list: ${logMessageOf(error)}`); }
      return;
    }
    if (name === 'settings.updated') {
      const nextProxy = JSON.stringify((payload as RpcEvents['settings.updated']).subscriptionProxy);
      if (nextProxy === proxyConfig) return;
      proxyConfig = nextProxy;
      revision++;
      proxyRevision++;
      forgetProbes();
      forgetAnswered();
      return;
    }
    // Descriptors re-read, a switch or the policy changed: what an agent listed
    // before says nothing now. A list announced for another provider, or only
    // because a version read found something, leaves the others' lists: a
    // change of an agent's own program or configuration shows in its identity.
    if (name === 'providers.updated') {
      revision++;
      const next = setupsNow((payload as RpcEvents['providers.updated']).loaded.map(provider => provider.id));
      const dropped: ProviderId[] = [];
      for (const id of new Set([...announcedSetups.keys(), ...next.keys()])) {
        if (sameSetupAs(announcedSetups.get(id), next.get(id))) continue;
        countCatalogDrop(core, id);
        forgetProbes({ providerId: id });
        forgetAnswered(undefined, id);
        dropped.push(id);
      }
      announcedSetups = next;
      // Clients drop the same lists, and keep the others' as the core does.
      // Sent once this list has reached every listener, so a client hears it first.
      if (dropped.length > 0) queueMicrotask(() => core.bus.emit('providers.catalogsDropped', { providerIds: dropped }));
      return;
    }
    // Lists dropped where the core changed an agent itself, an update from
    // Boite: what this provider answered is gone with them. The drop above
    // hears its own event too, which forgets nothing more.
    if (name === 'providers.catalogsDropped') {
      for (const id of (payload as RpcEvents['providers.catalogsDropped']).providerIds) forgetAnswered(undefined, id);
      return;
    }
    // An account whose login or isolation changed may list other models.
    if (name === 'accounts.updated') {
      const account = payload as RpcEvents['accounts.updated'];
      bumpAccount(account.id);
      forgetProbes({ providerId: account.providerId, accountId: account.id });
      forgetAnswered(account.id);
      // A sign-in can reach another account under the same identity, or none
      // the core can read: only a list read after it stands for the next start.
      forgetSavedCatalog(core, account.id);
      return;
    }
    if (name === 'accounts.removed') {
      const { accountId } = payload as RpcEvents['accounts.removed'];
      bumpAccount(accountId);
      forgetProbes({ accountId });
      forgetAnswered(accountId);
      forgetSavedCatalog(core, accountId);
    }
  });
  return probe;
}
