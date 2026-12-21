import { nativeModelId, resolveModelSelection, tierOf, type ModelFavorites, type ModelInfo, type ProviderId, type ProviderSummary } from '@boite/contracts';
import { BUILT_IN_MODELS, DEFAULT_MODEL_NAMES, INITIAL_MODEL_DEFAULTS, writeModelDefaults, defaultEffortFor, resolveModelDefault, fallbackModelDefault, type ModelDefault, type ModelDefaults } from '../model-defaults';
import { isNamedModel } from '../model-order';
import { connected } from '../provider-setup';
import { modelFavorites, resolveFavorites, type FavoritesTarget, type ResolvedFavorite } from '../model-favorites.svelte';
import { defaultPrefs, writePrefs, type ComposerPrefs } from '../prefs';
import { fill, strings } from '../strings';
import { work, type Profile } from '../work-prefs.svelte';
import type { Choice } from '../store.svelte';
import type { StoreContext } from './context';
import { SvelteMap } from 'svelte/reactivity';
import { sameJson } from './same-json';
import { proxyRevision } from './proxy-revision';
import { agentListsModels } from '../agent-listed';

/**
 * Every model a probe listed on any machine of this client, keyed by provider
 * and native id. An account whose own list was never read here (its machine
 * went out of reach before the picker opened) still names its thread's model
 * and its effort scale from what another account of the same agent answered.
 */
const seenModels = new SvelteMap<string, ModelInfo>();
function providerNativeId(providerId: string, model: string): string {
  if (providerId === 'claude' && model.startsWith('claude/claude-')) return nativeModelId(model);
  if (providerId === 'codex' && model.startsWith('codex/')) return nativeModelId(model);
  return model;
}
const seenKey = (providerId: string, model: string) => `${providerId}::${providerNativeId(providerId, model)}`;
function remember(probed: Record<string, ModelInfo[]>): void {
  for (const [key, models] of Object.entries(probed)) {
    const providerId = key.slice(0, key.indexOf('::'));
    for (const model of models) {
      const id = seenKey(providerId, model.id);
      const held = seenModels.get(id);
      if (held !== model && !(held && sameJson(model, held))) seenModels.set(id, model);
      for (const alias of model.aliases ?? []) seenModels.set(seenKey(providerId, alias.id), model);
    }
  }
}

/** One probe answer per provider and account, the key the core uses too. */
export function probeKey(providerId: ProviderId, accountId: string): string {
  return `${providerId}::${accountId}`;
}

const MODEL_CATALOG_MAX_AGE_MS = 5 * 60_000;
/** A burst of probes writes the model cache once, this long after the first of them. */
export const MODEL_CACHE_WRITE_MS = 1_000;

/** A list under `key` belongs to a dropped provider (`p:<id>`) or account (`a:<id>`) scope. */
function droppedBy(scope: string, key: string): boolean {
  const id = scope.slice(2);
  return scope.startsWith('p:') ? key.startsWith(`${id}::`) : key.endsWith(`::${id}`);
}

/**
 * What the composer runs on: the remembered choice, the per-provider model
 * defaults, the favorites, and what each agent answered `providers.probe` with.
 */

/** A model read in flight, with the drops it was asked under (`epochOf`). */
/** A scale drawn over a list that names none (`Models.#lent`), and whether the copy showed it. */
interface LentScale { effort: NonNullable<ModelInfo['effort']>; kept: boolean }
interface ProbeRequest { request: Promise<void>; reportFailure: boolean; epoch: string; error?: unknown; mayReturnCache?: boolean }
export class Models {
  prefs = $state<ComposerPrefs>(defaultPrefs());
  modelDefaults = $state<ModelDefaults>({});
  draftChoice = $state<Choice | null>(null);
  /** The shared favorites as this machine offers them (`lib/model-favorites.svelte.ts`). */
  favorites = $derived.by((): ResolvedFavorite[] => resolveFavorites(modelFavorites.current.items, this.ctx.store));
  /**
   * What an agent answered `providers.probe` with, keyed `providerId::accountId`.
   * An ACP agent owns its model list; the descriptor only carries `default`.
   * One entry per provider and account the picker has opened this session, which
   * is what bounds it: the pairs exist on the machine, they do not arrive with
   * time, and an account that changes drops its own key.
   */
  #probed = $state<Record<string, ModelInfo[]>>({});
  get probedModels(): Record<string, ModelInfo[]> { return this.#probed; }
  set probedModels(value: Record<string, ModelInfo[]>) {
    const kept = this.#kept;
    if (kept && value[kept.key] !== kept.list) this.#kept = null;
    this.#probed = value;
    remember(this.#answered());
  }
  /**
   * The open conversation's list as the startup copy kept it, offered before
   * hello like a probe's answer (`showKept`) until the machine sends its own.
   * It joins neither `seenModels` nor the models cache: a copy purged at hello
   * leaves no name of it behind.
   */
  #kept: { key: string; list: ModelInfo[] } | null = null;
  /** The lists the machine answered: `probedModels` without the copy's. */
  #answered(): Record<string, ModelInfo[]> {
    const kept = this.#kept;
    return kept ? Object.fromEntries(Object.entries(this.#probed).filter(([key]) => key !== kept.key)) : this.#probed;
  }

  showKept(key: string, list: ModelInfo[]): void {
    this.#kept = { key, list };
    this.#probed = { ...this.#probed, [key]: list };
    this.#kept.list = this.#probed[key]!;
  }

  /**
   * Scales the list shown before (the copy's, the plain cache's or an earlier answer) named and the machine's general
   * list did not, by probe key and model: an ACP agent (OpenCode) names a model's scale only once a session is on it,
   * and a restarted core has forgotten every session but the current one. They are drawn over the machine's list
   * (`modelsOf`), never put in it. One the copy showed (`kept`) is written back only into the copy's own scope; one an
   * answer of the machine or the plain cache named goes into both caches with the list (`answeredOf`), so the next
   * launch draws it again. A general list answered again (the core sends it as an event and as an answer) keeps them;
   * the model's own read, an answer naming its scale or dropping it, a drop of the account's or agent's lists, or a
   * purge of the copy (`dropKept`) ends them.
   */
  #lent = $state<Record<string, Record<string, LentScale>>>({});
  /** The plain models cache's lists as `restoreModels` read them back on this connection. */
  #restored: Record<string, ModelInfo[]> = {};
  #lentViews = new Map<string, { list: ModelInfo[]; lent: Record<string, LentScale>; view: ModelInfo[] }>();

  /**
   * The list shown gives way to the machine's answer: what it showed a scale for and the answer did not is lent. A
   * later answer keeps what was lent and still names no scale, except for `read`, the model that answer read on its own.
   */
  #lend(key: string, before: ModelInfo[], models: ModelInfo[], read?: string): void {
    const providerId = key.slice(0, key.indexOf('::'));
    const held = this.#lent[key];
    // Keyed by model id, which the agent names: no prototype, so `constructor` reads as no scale.
    const lent: Record<string, LentScale> = Object.create(null);
    if (this.ctx.store.providers.find(provider => provider.id === providerId)?.protocol === 'acp') {
      // The list shown is the copy's until the machine's first answer replaces it.
      const kept = this.keeps(key);
      for (const row of models) {
        if (row.effort !== undefined || row.id === read) continue;
        const effort = before.find(model => model.id === row.id)?.effort;
        const shown = held?.[row.id] ?? (effort && { effort, kept: kept && !this.#cacheNames(key, row.id, effort) });
        if (shown) lent[row.id] = shown;
      }
    }
    const ids = Object.keys(lent);
    if (ids.length === 0) { if (held) this.#unlend(key); return; }
    // The same scales lent again draw the same view.
    if (held && ids.length === Object.keys(held).length && ids.every(id => held[id] === lent[id])) return;
    this.#lent = { ...this.#lent, [key]: lent };
  }

  /**
   * The plain models cache, as it was read back at this connection (`restoreModels`), names this scale for this
   * model: then a scale the copy showed is no longer its own.
   */
  #cacheNames(key: string, id: string, effort: NonNullable<ModelInfo['effort']>): boolean {
    const named = this.#restored[key]?.find(row => row.id === id)?.effort;
    return named !== undefined && sameJson(effort, named);
  }

  /** Scales lent under `key`, `keep` choosing which stay and how: none left ends the lend. */
  #relend(key: string, keep: (scale: LentScale, id: string) => LentScale | null): void {
    const held = this.#lent[key];
    if (!held) return;
    const lent: Record<string, LentScale> = Object.create(null);
    let changed = false;
    for (const [id, scale] of Object.entries(held)) {
      const next = keep(scale, id);
      if (next !== scale) changed = true;
      if (next) lent[id] = next;
    }
    if (!changed) return;
    if (Object.keys(lent).length === 0) this.#unlend(key);
    else this.#lent = { ...this.#lent, [key]: lent };
  }

  #unlend(key: string): void {
    const { [key]: _gone, ...rest } = this.#lent;
    this.#lent = rest;
    this.#lentViews.delete(key);
  }

  /** Some scale the copy showed is still drawn over the machine's list under `key`. */
  lends(key: string): boolean {
    return this.#lent[key] !== undefined;
  }

  /** The machine's list under `key` as drawn: with the scales it is lent (`#lent`). */
  #drawn(key: string, list: ModelInfo[]): ModelInfo[] {
    const lent = this.#lent[key];
    if (!lent) return list;
    const held = this.#lentViews.get(key);
    if (held?.list === list && held.lent === lent) return held.view;
    const view = list.map(row => {
      const scale = row.effort === undefined ? lent[row.id] : undefined;
      return scale ? { ...row, effort: scale.effort } : row;
    });
    this.#lentViews.set(key, { list, lent, view });
    return view;
  }

  /** The machine's list under `key` as the caches keep it: with the scales lent by anything but the copy. */
  #written(key: string, list: ModelInfo[]): ModelInfo[] {
    const lent = this.#lent[key];
    if (!lent) return list;
    return list.map(row => {
      const scale = row.effort === undefined ? lent[row.id] : undefined;
      return scale && !scale.kept ? { ...row, effort: scale.effort } : row;
    });
  }

  /** The list the machine answered under `key`, as the caches keep it (`#written`). */
  answeredOf(key: string): ModelInfo[] | undefined {
    const list = this.probedModels[key];
    return list && this.#written(key, list);
  }

  /** Whether the list under `key` is still the copy's: no answer of the machine replaced it. */
  keeps(key: string): boolean {
    return this.#kept?.key === key;
  }

  /** A new client: the lists the last one answered go, the copy's stays while the copy does (`keepKept`). */
  resetProbed(keepKept: boolean): void {
    const kept = keepKept ? this.#kept : null;
    this.#kept = null;
    this.#lent = {};
    this.#lentViews.clear();
    this.#restored = {};
    this.#droppedHere.clear();
    this.#readBack = false;
    // A write the last connection held for its read-back never goes out: it would land under that machine's key with
    // this one's lists.
    this.#stopTimer();
    this.#saveLists = null;
    this.#heldSave = false;
    this.probedModels = {};
    if (kept) this.showKept(kept.key, kept.list);
  }

  /** The copy's list goes with the copy, unless the machine already answered its own. */
  dropKept(key: string): void {
    // Scales the copy lent the machine's list go with it: the list stays as the machine named it, with the scales an
    // answer of the machine or the plain cache lent it.
    this.#relend(key, scale => scale.kept ? null : scale);
    if (this.#kept?.key !== key) return;
    this.#kept = null;
    // The plain cache's list for that account, read back under the machine's agents, stands until the machine answers.
    const cached = this.#restored[key];
    if (cached) this.probedModels = { ...this.#probed, [key]: cached };
    else this.#probed = Object.fromEntries(Object.entries(this.#probed).filter(([other]) => other !== key));
  }

  /**
   * A list the core answered for a provider and account. When it no longer
   * carries a scale the previous one had (an agent updated outside Boite that
   * names scales per session, as OpenCode does), the efforts already asked for
   * on that account may be asked again.
   */
  takeProbed(key: string, models: ModelInfo[], read?: string): void {
    const before = this.probedModels[key] ?? [];
    this.#lend(key, before, models, read);
    // A model the list no longer has is no lost scale: only one still listed without its scale counts.
    if (before.some(model => model.effort !== undefined && models.some(row => row.id === model.id && row.effort === undefined))) {
      for (const attempt of [...this.effortAttempts]) if (attempt.startsWith(`${key}::`)) this.effortAttempts.delete(attempt);
    }
    this.probedModels = { ...this.probedModels, [key]: models };
  }
  probeAttempts = new Set<string>();
  /**
   * The keys whose list came from the connected core itself, by a probe answer
   * or its `providers.probed` event. The core accepts a model from such a list
   * without being asked again; a list restored from storage is not one of them.
   */
  confirmed = new Set<string>();
  probeTimes = new Map<string, number>();
  /** One per-model effort read per provider, account and model, see `probeModelEffort`. */
  effortAttempts = new Set<string>();
  probeRequests = new Map<string, ProbeRequest>();
  /** Bumped when every list goes (a new connection): a read started before answers nothing. */
  probeEpoch = 0;
  /** Bumped per provider (`p:<id>`) or account (`a:<id>`) whose lists alone were dropped. */
  #dropped = new Map<string, number>();

  /** What a read for this provider and account started under: any drop of its lists since outdates it, another's does not. */
  epochOf(providerId: ProviderId, accountId: string): string {
    return `${this.probeEpoch}:${this.#dropped.get(`p:${providerId}`) ?? 0}:${this.#dropped.get(`a:${accountId}`) ?? 0}`;
  }

  /**
   * The provider (`p:<id>`) and account (`a:<id>`) scopes whose lists this connection dropped: the cache's stay out.
   * It covers a drop before the restore; `#dropLists` filtering `#restored` covers one after it. Both orders happen.
   */
  #droppedHere = new Set<string>();
  /** The keys a probe is running for, so the picker can say it is reading. */
  probingModels = $state<string[]>([]);

  constructor(private readonly ctx: StoreContext) {}

  /**
   * Stars or unstars a model of this machine's account, for every machine. The
   * star names the account by label; unstarring removes every shared favorite
   * this row stands for. A paired device reads the favorites and never writes them.
   */
  toggleFavorite(providerId: string, accountId: string, model: ModelInfo): void {
    if (!this.ctx.store.owner) return;
    const shown = this.favorites.find(f => f.providerId === providerId && f.accountId === accountId && f.model.id === model.id && (f.effort ?? model.effort?.default) === model.effort?.default);
    if (shown) { modelFavorites.toggle(null, shown.items); return; }
    // A label is shared with every machine: only the machine's own account gives one, not a row still the copy's.
    const label = this.ctx.connection.startup.isCopyAccount(accountId) ? undefined : this.ctx.store.accountOf(accountId)?.label;
    modelFavorites.toggle({ providerId, model: { id: model.id, name: model.name }, ...(label ? { account: label } : {}) });
  }

  removeFavorite(favorite: ResolvedFavorite): void {
    if (this.ctx.store.owner) modelFavorites.toggle(null, favorite.items);
  }

  /** This machine as the shared favorites reach it; registered while a client is attached. */
  readonly favoritesTarget: FavoritesTarget = {
    settings: () => this.ctx.store.settings,
    writable: () => this.ctx.store.principal === 'owner' && this.ctx.client?.state === 'ready',
    write: async (favorites: ModelFavorites) => {
      const client = this.ctx.client;
      if (!client) return;
      const settings = await client.call('settings.set', { modelFavorites: favorites });
      if (client === this.ctx.client) this.ctx.store.settings = settings;
    },
    // The copy's accounts are not the machine's yet: an old favorite waits for the labels its account list gives.
    accountsReady: () => this.ctx.store.accounts.length > 0 && !this.ctx.connection.startup.holdsCopyAccounts(),
    accountLabel: (accountId, providerId) => {
      const account = this.ctx.store.accountOf(accountId);
      return account?.providerId === providerId ? account.label : null;
    },
  };

  /** This machine's settings or accounts changed: the shared favorites compare with its copy. */
  syncFavorites(): void {
    modelFavorites.sync(this.favoritesTarget);
  }

  #modelCacheKey(): string { return 'boite.models.v1:' + JSON.stringify([this.ctx.store.endpointUrl, this.ctx.store.core?.dataDir]); }
  #saveTimer: ReturnType<typeof setTimeout> | null = null;
  #saveKey = '';
  /** The lists the held write's models were probed under, and their JSON: read at the flush, they could already say
   * what a later `accounts.list` wrote into the same rows (`retainRows`). */
  #saveLists: { providers: unknown; accounts: unknown; json: string } | null = null;
  /** A save asked while the agents were the copy's (`saveModels`). A machine whose providers never list keeps it held
   * for the session: the next launch reads the copy, which `changed` keeps writing, and only this cache misses it. */
  #heldSave = false;

  /** The machine's own providers and accounts are in: a save held under the copy's goes out now. */
  releaseSave(): void {
    if (!this.#heldSave) return;
    this.#heldSave = false;
    this.saveModels();
  }
  #onPageHide: (() => void) | null = null;

  /** Writes the probed models to `localStorage` at most once a `MODEL_CACHE_WRITE_MS`, the state at the end of the
   * burst; leaving the page or detaching the store writes what waits at once, under the lists of when it was asked. */
  saveModels(): void {
    // The startup copy keeps the open conversation's list too: a list that came after its last write is written again.
    this.ctx.connection.startup.changed();
    // Agents drawn from the saved copy are its own, encrypted and scoped: the plain cache waits for the machine's.
    if (this.ctx.connection.startup.holdsCopyAgents()) { this.#heldSave = true; return; }
    const key = this.#modelCacheKey();
    const { providers, accounts } = this.ctx.store;
    const changed = key !== this.#saveKey || providers !== this.#saveLists?.providers || accounts !== this.#saveLists?.accounts;
    // Another machine's cache, or models probed under other lists, is written before this one waits.
    if (this.#saveTimer !== null && changed) this.flushModels();
    this.#saveKey = key;
    // Lists this client has not sent (empty, partial or the last connection's): the read-back with its own captures those.
    if (!this.ctx.connection.agents.loaded()) this.#saveLists = null;
    else if (this.#saveLists === null || changed) this.#saveUnder(providers, accounts);
    if (this.#saveTimer !== null) return;
    this.#saveTimer = setTimeout(() => this.flushModels(), MODEL_CACHE_WRITE_MS);
    if (this.#onPageHide === null && typeof window !== 'undefined') {
      this.#onPageHide = this.#flush;
      window.addEventListener('pagehide', this.#onPageHide);
    }
  }

  #flush = () => this.flushModels();

  #saveUnder(providers: unknown, accounts: unknown): void {
    // The subscription proxy's name too: the core answers lists under it, and no provider or account row shows it.
    this.#saveLists = { providers, accounts, json: `"as":${JSON.stringify(this.#as())},"providers":${JSON.stringify(providers)},"accounts":${JSON.stringify(accounts)},"proxy":${JSON.stringify(proxyRevision(this.ctx.store.settings))}` };
  }

  /** The core and the principal the lists came from: another core behind the same address and data folder has its own. */
  #as(): unknown[] { return [this.ctx.store.core?.coreId ?? null, this.ctx.store.principal ?? null];
  }

  #stopTimer(): void {
    if (this.#saveTimer !== null) clearTimeout(this.#saveTimer);
    this.#saveTimer = null;
    if (this.#onPageHide === null) return;
    window.removeEventListener('pagehide', this.#onPageHide);
    this.#onPageHide = null;
  }

  /** The write `saveModels` holds, now; before this connection read the cache back, it waits for that read. */
  flushModels(): void {
    // Before the read-back or this load's lists, it would lose the other accounts' lists the disk keeps (`restoreModels`).
    if (this.#saveTimer === null || !this.#readBack || this.#saveLists === null) return;
    this.#stopTimer();
    const lists = this.#saveLists;
    this.#saveLists = null;
    // A list read back from the cache that the machine has not answered yet (the one the copy still shows) stays.
    const models = { ...this.#restored, ...Object.fromEntries(Object.entries(this.#answered()).map(([key, list]) => [key, this.#written(key, list)])) };
    try { localStorage.setItem(this.#saveKey, `{${lists.json},"models":${JSON.stringify(models)}}`); }
    catch { /* Storage unavailable: keep the in-memory cache. */ }
  }

  /** Whether this connection read the plain models cache back (`restoreModels`): no write goes out before. */
  #readBack = false;

  restoreModels(): void {
    this.#readBack = true;
    const s = this.ctx.store;
    const key = this.#modelCacheKey();
    let cached: { as?: unknown; providers?: unknown; accounts?: unknown; proxy?: unknown; models?: Record<string, unknown> } | null = null;
    try { cached = JSON.parse(localStorage.getItem(key) ?? 'null'); }
    catch { /* A malformed cache is read again from the agent. */ }
    const same = (field: 'as' | 'providers' | 'accounts' | 'proxy', now: unknown) => sameJson(now, cached?.[field] ?? null);
    if (cached && typeof cached === 'object' && same('as', this.#as()) && same('providers', s.providers) && same('accounts', s.accounts)
      && same('proxy', proxyRevision(s.settings))) {
      // A catalog the machine dropped on this connection stays out: the cache still holds the old one.
      const dropped = [...this.#droppedHere];
      const valid = Object.entries(cached.models ?? {}).filter((entry): entry is [string, ModelInfo[]] =>
        Array.isArray(entry[1]) && entry[1].every(m => typeof m?.id === 'string' && typeof m?.name === 'string'));
      const entries = valid.filter(([listKey]) => !dropped.some(scope => droppedBy(scope, listKey)));
      this.#restored = Object.fromEntries(entries);
      // The disk loses it too, or the next launch would read it back: the drop found nothing of this session to write.
      if (entries.length !== valid.length) this.saveModels();
      // A scale the copy lent that the cache names too is the machine's, as the cache's own would be.
      for (const lentKey of Object.keys(this.#lent)) {
        this.#relend(lentKey, (scale, id) => scale.kept && this.#cacheNames(lentKey, id, scale.effort) ? { ...scale, kept: false } : scale);
      }
      this.probedModels = { ...this.#restored, ...this.probedModels };
    }
    if (this.#saveTimer !== null && this.#saveLists === null) { this.#saveKey = key; this.#saveUnder(s.providers, s.accounts); }
    // A write held for this session goes out now, over the lists just read back: the disk never holds this session's
    // lists alone. A write held back until this read goes out here too, under these lists if it was asked before them.
    this.flushModels();
  }

  /**
   * The models to offer for this instance: the ones the agent listed when a
   * probe already ran. Claude has no descriptor catalog to fall back to.
   */
  modelsOf(providerId: ProviderId, accountId: string | null): ModelInfo[] {
    const probed = accountId ? this.probedModels[probeKey(providerId, accountId)] : undefined;
    if (probed) return this.#drawn(probeKey(providerId, accountId!), probed);
    const provider = this.ctx.store.providerOf(providerId);
    return provider?.protocol === 'claude-sdk' ? [] : provider?.models ?? [];
  }

  /** The model a choice runs on, out of what its own instance offers: what the chips read. */
  modelOf(choice: Choice | null): ModelInfo | null {
    if (!choice) return null;
    const models = this.ctx.store.modelsOf(choice.providerId, choice.accountId);
    const offered = this.#resolve(choice.providerId, models, choice.model, choice.effort)?.model;
    if (offered) return offered;
    const preferred = this.#configured(choice.providerId, choice.accountId) ?? INITIAL_MODEL_DEFAULTS[choice.providerId];
    // Display the configured target before probing, with the built-in effort
    // scale when it is the built-in model. It never joins modelsOf's selectable list.
    if (!choice.model) return null;
    if (choice.model !== preferred?.model) {
      // An account never read here does not refuse its model: its thread keeps the
      // name and effort scale it was started with, as any probe of that agent lists them.
      if (this.probedModels[probeKey(choice.providerId, choice.accountId)]) return null;
      const named = DEFAULT_MODEL_NAMES[providerNativeId(choice.providerId, choice.model)];
      return seenModels.get(seenKey(choice.providerId, choice.model)) ?? (named ? { id: choice.model, name: named } : null);
    }
    const builtIn = BUILT_IN_MODELS[choice.providerId];
    return builtIn?.id === providerNativeId(choice.providerId, choice.model) ? builtIn : { id: choice.model, name: DEFAULT_MODEL_NAMES[choice.model] ?? choice.model };
  }

  #resolve(providerId: string, models: readonly ModelInfo[], id: string | null, effort?: string | null) {
    const resolved = resolveModelSelection(models, id, effort);
    if (resolved || id === null) return resolved;
    const native = providerNativeId(providerId, id);
    const model = models.find(row => providerNativeId(providerId, row.id) === native);
    return model ? { model, effort: effort ?? null, alias: undefined } : undefined;
  }

  /** Resolve a persisted alias without rewriting the thread that holds it. */
  resolvedChoice(choice: Choice): Choice {
    const selected = this.#resolve(choice.providerId, this.modelsOf(choice.providerId, choice.accountId), choice.model, choice.effort);
    return selected ? { ...choice, model: selected.model.id, effort: selected.effort } : choice;
  }

  /** The configured default, under the id this account's catalog lists it as. */
  #configured(providerId: string, accountId?: string | null): ModelDefault | undefined {
    const configured = this.modelDefaults[providerId];
    if (!configured || !accountId) return configured;
    const selected = this.#resolve(providerId, this.modelsOf(providerId, accountId), configured.model, configured.effort);
    if (!selected) return configured;
    const effort = selected.model.effort ? defaultEffortFor(selected.model, selected.effort, selected.alias?.effort) : selected.effort;
    return { model: selected.model.id, effort };
  }

  /**
   * OpenCode names a model's reasoning efforts only once a session is on that
   * model, so the list a probe reads carries none. The composer asks for the
   * model it landed on, once per model, and the effort chip fills in.
   */
  async probeModelEffort(providerId: ProviderId, accountId: string, model: string): Promise<void> {
    const s = this.ctx.store;
    const client = this.ctx.client;
    if (!client || client.state !== 'ready') return;
    const key = `${probeKey(providerId, accountId)}::${model}`;
    const epoch = this.epochOf(providerId, accountId);
    const held = this.probeRequests.get(key);
    if (held && held.epoch === epoch) return held.request;
    if (this.effortAttempts.has(key)) return;
    const pending: ProbeRequest = { request: Promise.resolve(), reportFailure: false, epoch };
    pending.request = (async () => {
      await s.probeModels(providerId, accountId);
      if (client !== this.ctx.client || epoch !== this.epochOf(providerId, accountId)) return;
      const listed = resolveModelSelection(s.modelsOf(providerId, accountId), model)?.model;
      const lent = listed && this.#lent[probeKey(providerId, accountId)]?.[listed.id] !== undefined;
      if (!listed || (listed.effort !== undefined && !lent) || this.effortAttempts.has(key)) return;
      this.effortAttempts.add(key);
      try {
        const { models } = await client.call('providers.probe', { providerId, accountId, model: listed.id });
        if (client !== this.ctx.client || epoch !== this.epochOf(providerId, accountId)) return;
        this.takeProbed(probeKey(providerId, accountId), models, listed.id);
        this.confirmed.add(probeKey(providerId, accountId));
        this.saveModels();
      } catch (error) {
        if (client === this.ctx.client) this.effortAttempts.delete(key);
        console.warn('reading the model efforts failed', error);
      }
    })().finally(() => { if (this.probeRequests.get(key) === pending) this.probeRequests.delete(key); });
    this.probeRequests.set(key, pending);
    return pending.request;
  }

  /**
   * The core already listed this model for this account: a pick can land at
   * once, and a refresh running behind it keeps that list until it answers.
   */
  catalogHas(providerId: ProviderId, accountId: string, model: string): boolean {
    const key = probeKey(providerId, accountId);
    return this.confirmed.has(key) && resolveModelSelection(this.probedModels[key] ?? [], model) !== undefined;
  }

  /** Every list the client holds came from another connection or a reloaded core. */
  forgetConfirmed(): void {
    this.confirmed.clear();
  }

  isProbing(providerId: ProviderId, accountId: string | null): boolean {
    return accountId !== null && this.probingModels.includes(probeKey(providerId, accountId));
  }

  /**
   * The first probe of this instance is running and nothing, live or cached,
   * has answered yet: the picker shows it reading instead of the descriptor's
   * list. A failed probe leaves no selectable Claude placeholders.
   */
  modelsPending(providerId: ProviderId, accountId: string | null): boolean {
    return accountId !== null && !this.probedModels[probeKey(providerId, accountId)] && this.isProbing(providerId, accountId);
  }

  /**
   * Ask the agent what it can run. Reopening after five minutes or after a
   * reload asks the core without forcing a blocking refresh: the core answers
   * immediately from its warm/saved catalog and refreshes behind the answer
   * when stale or changed outside Boite, pushing updates via `providers.probed`.
   * Only an explicit user refresh (`refresh = true`) forces a blocking re-read.
   */
  probeModels(providerId: ProviderId, accountId: string, refresh = false, options: { validate?: boolean; model?: string; look?: boolean } = {}): Promise<void> {
    const client = this.ctx.client;
    const key = probeKey(providerId, accountId);
    // A request the core dropped this list under is refused there: a look since asks again rather than join it.
    const existing = this.probeRequests.get(key);
    // A manual refresh can join cold discovery, but a warm look may answer before the agent does.
    if (existing && existing.epoch === this.epochOf(providerId, accountId) && !(refresh && existing.mayReturnCache)) {
      if (refresh) existing.reportFailure = true;
      return options.validate ? existing.request.then(() => { if (existing.error !== undefined) throw existing.error; }) : existing.request;
    }
    const attempted = this.probeAttempts.has(key);
    const stale = attempted && Date.now() - (this.probeTimes.get(key) ?? 0) >= MODEL_CATALOG_MAX_AGE_MS;
    if (!client) return Promise.resolve();
    // Discovery from a composer drawn before hello (the saved copy's agents) would only fail: the connection asks
    // nothing until it is ready, and the composer asks again when hello brings the machine's own providers.
    if (!refresh && !options.validate && client.state !== 'ready') return Promise.resolve();
    if (!refresh && attempted && !stale && !(options.validate && !this.confirmed.has(key))) {
      if (options.look) this.lookModels(providerId, accountId);
      return Promise.resolve();
    }
    const account = this.ctx.store.accountOf(accountId);
    if (!refresh && (account?.status === 'unauthenticated' || account?.status === 'error')) return Promise.resolve();
    this.probeAttempts.add(key);
    this.probeTimes.set(key, Date.now());
    const revalidate = stale && !options.validate && !refresh;
    const epoch = this.epochOf(providerId, accountId);
    if (!this.probingModels.includes(key)) this.probingModels = [...this.probingModels, key];
    const pending: ProbeRequest = {
      request: Promise.resolve(), reportFailure: refresh, epoch,
      mayReturnCache: !refresh && (revalidate || this.probedModels[key] !== undefined)
    };
    pending.request = (async () => {
      try {
        const before = this.probedModels[key];
        const current = () => client === this.ctx.client && epoch === this.epochOf(providerId, accountId) && this.probeRequests.get(key) === pending;
        let { models } = await client.call('providers.probe', {
          providerId, accountId, ...(refresh ? { refresh } : {}), ...(revalidate ? { revalidate } : {}),
          ...(options.model ? { model: options.model } : {})
        });
        if (!current()) return;
        // A genuine discovery publishes providers.probed before it answers. A first lookup can instead
        // hit a core-only cache. Honor a manual refresh that joined it even on an empty client.
        if (!refresh && pending.reportFailure && this.probedModels[key] === before) {
          ({ models } = await client.call('providers.probe', { providerId, accountId, refresh: true }));
          if (!current()) return;
        } else if (!refresh && !options.model && this.probedModels[key] !== before) return;
        this.takeProbed(key, models, options.model);
        this.confirmed.add(key);
        this.saveModels();
      } catch (error) {
        pending.error = error;
        if (client !== this.ctx.client) return;
        // The account or the descriptors changed while the agent answered: the
        // core refused a stale list, and the next look asks again.
        if (epoch !== this.epochOf(providerId, accountId)) {
          // Unless a look since asked again and holds the attempt.
          if (this.probeRequests.get(key) === pending) this.probeAttempts.delete(key);
        }
        else if (pending.reportFailure) this.ctx.fail(error);
        // Discovery also runs when the composer mounts, before any user action.
        // An agent may still need a login even when its descriptor has no auth check.
        else console.warn('background model discovery failed', error);
      }
      finally {
        if (this.probeRequests.get(key) === pending) {
          this.probeRequests.delete(key);
          this.probingModels = this.probingModels.filter(entry => entry !== key);
        }
      }
    })();
    this.probeRequests.set(key, pending);
    return options.validate ? pending.request.then(() => { if (pending.error !== undefined) throw pending.error; }) : pending.request;
  }

  /**
   * The user looked at a list the core already answered here: the core answers
   * from its cache and reads again behind the answer only when the agent was
   * updated or reconfigured outside Boite; the new list then arrives as
   * `providers.probed`. Without such a list the look would start the agent at
   * every opening, so nothing is asked, nor while a read runs.
   */
  lookModels(providerId: ProviderId, accountId: string): void {
    const client = this.ctx.client;
    const key = probeKey(providerId, accountId);
    if (client?.state !== 'ready' || !this.confirmed.has(key) || this.probeRequests.has(key)) return;
    // As for a probe, an account signed out or failing starts no agent.
    const status = this.ctx.store.accountOf(accountId)?.status;
    if (status === 'unauthenticated' || status === 'error') return;
    // A newer list follows as `providers.probed`; an older core answers it here alone.
    const epoch = this.epochOf(providerId, accountId);
    const before = this.probedModels[key];
    void client.call('providers.probe', { providerId, accountId }).then(({ models }) => {
      if (client === this.ctx.client && epoch === this.epochOf(providerId, accountId)
        && this.probedModels[key] === before && !this.probeRequests.has(key)) this.takeProbed(key, models);
    }).catch(() => undefined);
  }

  defaultModelOf(provider: ProviderSummary, accountId?: string): string | null {
    const models = accountId ? this.ctx.store.modelsOf(provider.id, accountId) : provider.models;
    const configured = this.#configured(provider.id, accountId);
    if (configured) return configured.model;
    // The built-in default is a preference: once the account's own catalog is
    // read and does not list it, the catalog decides.
    if (accountId && this.probedModels[probeKey(provider.id, accountId)]) {
      const fallback = fallbackModelDefault(provider.id, models);
      if (fallback) return fallback.model;
    }
    return INITIAL_MODEL_DEFAULTS[provider.id]?.model ?? resolveModelDefault(provider.id, models, this.modelDefaults)?.model ?? null;
  }

  /** Replace old agent-selected aliases for the next prompt, preserving named choices. */
  composerChoice(choice: Choice): Choice {
    const s = this.ctx.store;
    const offered = s.modelOf(choice);
    if (choice.model && isNamedModel(offered ?? { id: choice.model, name: choice.model })) return this.resolvedChoice(choice);
    const provider = s.providerOf(choice.providerId);
    if (!provider) return choice;
    const model = s.defaultModelOf(provider, choice.accountId);
    return { ...choice, model, effort: s.defaultEffortOf(provider.id, choice.accountId, model), speed: null };
  }

  defaultEffortOf(providerId: string, accountId: string, model: string | null): string | null {
    const s = this.ctx.store;
    const offered = s.modelsOf(providerId, accountId);
    const own = this.#configured(providerId, accountId);
    const selected = this.#resolve(providerId, offered, model);
    if (selected?.effort) return selected.effort;
    const configured = own ?? INITIAL_MODEL_DEFAULTS[providerId];
    if (configured?.model === model && (!offered.some((entry) => entry.id === model) ||
      (s.providerOf(providerId)?.protocol === 'claude-sdk' && !this.probedModels[probeKey(providerId, accountId)]))) return configured.effort;
    const preferred = own
      ? resolveModelDefault(providerId, offered, { ...this.modelDefaults, [providerId]: own }) : fallbackModelDefault(providerId, offered);
    return preferred?.model === model ? preferred.effort : selected?.model.effort?.default ?? null;
  }

  setModelDefault(providerId: string, accountId: string, model: string, effort: string | null): void {
    const selected = this.#resolve(providerId, this.modelsOf(providerId, accountId), model, effort);
    if (!selected || !isNamedModel(selected.model)) return;
    const offered = selected.model;
    const validEffort = defaultEffortFor(offered, selected.effort, selected.alias?.effort);
    this.modelDefaults = { ...this.modelDefaults, [providerId]: { model: offered.id, effort: validEffort } };
    writeModelDefaults(this.modelDefaults);
  }

  /**
   * What the composer opens on: the remembered provider and account when they
   * still exist, else the first available agent that can answer now (an
   * account signed in, or free models that need none) before the built-in
   * test agent, else an available one with an account that may still run.
   * An account nobody signed in to is picked only on the remembered agent, to
   * sign in again; with nothing else the chip reads Connect an AI.
   */
  defaultChoice(): Choice | null {
    const s = this.ctx.store;
    // A provider turned off since the draft or the last send is never what a new prompt opens on.
    if (s.draft && this.draftChoice && s.providerOn(this.draftChoice.providerId)) return this.#offered(this.draftChoice);
    const remembered = this.prefs.providerId && s.providerOn(this.prefs.providerId) ? s.providerOf(this.prefs.providerId) : null;
    const offered = s.offeredProviders;
    const provider =
      (remembered?.available ? remembered : null) ??
      offered.find((p) => p.protocol !== 'echo' && connected(p, s.accountsOf(p.id))) ??
      offered.find((p) => p.available && s.usableAccountOf(p.id) !== null) ??
      null;
    if (!provider) return null;
    // The remembered account while it can run, else one that can, else any to sign in again.
    const account = s.usableAccountOf(provider.id, this.prefs.accountId) ?? s.accountsOf(provider.id)[0];
    if (!account) return null;
    const model = s.defaultModelOf(provider, account.id);
    const effort = s.defaultEffortOf(provider.id, account.id, model);
    return {
      providerId: provider.id,
      accountId: account.id,
      permissionMode: this.prefs.permissionMode,
      model,
      effort,
      speed: tierOf(resolveModelSelection(s.modelsOf(provider.id, account.id), model)?.model.speeds, this.prefs.speed)
    };
  }

  /**
   * The composer moves to this provider's signed-in account, the way a pick in
   * the model picker would: the one just connected when it is named and signed
   * in, else the first signed in. False when it has none yet.
   */
  useProvider(providerId: ProviderId, accountId: string | null = null): boolean {
    const s = this.ctx.store;
    const provider = s.providerOf(providerId);
    // An agent that needs no login runs on an account not signed out, as a turn would.
    const signedIn = s.accountsOf(providerId).filter((a) => a.status === 'ok' || (provider?.signInOptional === true && a.status !== 'unauthenticated'));
    const account = signedIn.find((a) => a.id === accountId) ?? signedIn.find((a) => a.status === 'ok') ?? signedIn[0];
    if (!provider || !provider.available || !s.providerOn(providerId) || !account) return false;
    const model = s.defaultModelOf(provider, account.id);
    s.remember({
      providerId,
      accountId: account.id,
      permissionMode: this.prefs.permissionMode,
      model,
      effort: s.defaultEffortOf(providerId, account.id, model),
      speed: null
    });
    return true;
  }

  /**
   * The tour's question: the preset lands in the device's settings, the
   * everyday answer asks before each action, and a draft still empty on
   * screen moves to where this answer starts.
   */
  applyProfile(profile: Profile): void {
    const s = this.ctx.store;
    work.choose(profile);
    if (profile === 'everyday' && this.prefs.permissionMode !== 'default') {
      this.prefs = { ...this.prefs, permissionMode: 'default' };
      writePrefs(this.prefs);
      if (this.draftChoice) this.draftChoice = { ...this.draftChoice, permissionMode: 'default' };
    }
    if (s.draft && !s.openThread) s.setDraftProject(profile === 'everyday' ? null : s.lastProject());
  }

  remember(choice: Choice): void {
    if (this.ctx.store.draft) this.draftChoice = { ...choice };
    this.prefs = { ...choice };
    writePrefs(this.prefs);
  }

  /**
   * A choice still on the built-in default, moved to what the account's
   * catalog lists once it is read. The composer shows the model the send will
   * use. A default the user configured, or any other model, comes back as is.
   */
  #offered(choice: Choice, catalog?: ModelInfo[]): Choice {
    // A choice saved under a vendor's route is that same model under the id the catalog lists.
    const selected = this.#resolve(choice.providerId, catalog ?? this.modelsOf(choice.providerId, choice.accountId), choice.model, choice.effort);
    if (selected && selected.model.id !== choice.model) return { ...choice, model: selected.model.id, effort: selected.effort };
    if (this.modelDefaults[choice.providerId] || choice.model !== INITIAL_MODEL_DEFAULTS[choice.providerId]?.model) return choice;
    const offered = catalog ?? this.probedModels[probeKey(choice.providerId, choice.accountId)];
    if (!offered || offered.some((model) => model.id === choice.model)) return choice;
    const fallback = fallbackModelDefault(choice.providerId, offered);
    return fallback ? { ...choice, model: fallback.model, effort: fallback.effort, speed: null } : choice;
  }

  /** Validate a draft's choice against the owning core before creating its thread. */
  async prepareDraftChoice(choice: Choice, options: { background?: boolean } = {}): Promise<Choice | null> {
    const s = this.ctx.store;
    const provider = s.providerOf(choice.providerId);
    if (!choice.model || !provider) return choice;
    // The core listed this model on this connection: it accepts it without a
    // second read, which would wait behind a refresh still running.
    const known = this.catalogHas(choice.providerId, choice.accountId, choice.model) &&
      // The machine's own list, not a scale the copy lent it: a lent level is checked by the model's own read.
      (provider.protocol !== 'acp' || choice.effort === null ||
        this.#resolve(provider.id, this.probedModels[probeKey(provider.id, choice.accountId)] ?? s.modelsOf(provider.id, choice.accountId), choice.model)?.model.effort !== undefined);
    if (!known && agentListsModels(provider.protocol)) {
      const client = this.ctx.client;
      if (!client) return null;
      const epoch = this.epochOf(choice.providerId, choice.accountId);
      const unchanged = () => client === this.ctx.client && epoch === this.epochOf(choice.providerId, choice.accountId);
      try {
        // Join the composer's discovery request; typing and Send must not
        // launch a second catalog read while the first one is pending.
        await this.probeModels(choice.providerId, choice.accountId, false, { validate: true,
          ...(provider.protocol === 'acp' && choice.effort !== null ? { model: choice.model } : {}) });
        if (!unchanged()) return null;
        if (provider.protocol === 'acp' && choice.effort !== null) {
          await s.probeModelEffort(choice.providerId, choice.accountId, choice.model);
          if (!unchanged()) return null;
        }

      } catch (error) {
        const current = unchanged();
        // An effort probe can fail for a model the catalog already lists. The
        // draft still starts. Any other probe failure still stops it.
        const known = this.#resolve(provider.id, s.modelsOf(provider.id, choice.accountId), choice.model);
        if (current && provider.protocol === 'acp' && choice.effort !== null && known) return this.resolvedChoice(choice);
        if (current && !options.background) this.ctx.fail(error);
        return null;
      }
    }
    const offered = s.modelsOf(provider.id, choice.accountId);
    if (!this.#resolve(provider.id, offered, choice.model)) {
      // Only the built-in default moves to what the account offers. A default
      // the user configured, or a model he picked, is refused instead.
      const moved = this.#offered(choice, offered);
      if (moved !== choice) return moved;
      if (!options.background) s.error = fill(strings.settings.modelDefaultUnavailable, { model: choice.model, provider: provider.name });
      return null;
    }
    return this.resolvedChoice(choice);
  }

  /** What was probed for these providers, dropped: the core dropped the same lists. */
  dropProviderProbes(providerIds: readonly ProviderId[]): void { this.#dropLists(providerIds.map(id => `p:${id}`)); }

  /** What was probed for one account, dropped: the account itself changed. */
  dropProbes(accountId: string): void { this.#dropLists([`a:${accountId}`]); }

  /** The drops a reload finds the link missed (`AgentLists`): a list answered since it began stays, and no read is
   * outdated, since every read the old link had died with it. Every answer stores a new array and nothing else copies
   * one, so a list still `before`'s own is one the reload did not answer. Scales lent from the old lists go either way. */
  dropMissed(scopes: string[], before: Record<string, ModelInfo[]>): void {
    if (scopes.length > 0) this.#dropLists(scopes, key => this.probedModels[key] === before[key]);
  }

  /** The lists of the `changed` agents that came since `before` (a load's start), under a setup this client never saw:
   * they go from memory. The cache's stay, since its read-back checks them against the lists themselves. */
  dropAnsweredSince(before: Record<string, ModelInfo[]>, changed: (providerId: string) => boolean): void {
    const since = (key: string) => this.probedModels[key] !== undefined && this.probedModels[key] !== before[key];
    const scopes = [...new Set(Object.keys(this.probedModels).filter(since).map(key => key.split('::')[0]!).filter(changed).map(id => `p:${id}`))];
    if (scopes.length > 0) this.#dropLists(scopes, since, false);
  }

  #dropLists(scopes: string[], stale?: (key: string) => boolean, cache = true): void {
    const dropped = (key: string) => scopes.some(scope => droppedBy(scope, key)) && (stale?.(key) ?? true);
    for (const scope of scopes) {
      if (!stale) this.#dropped.set(scope, (this.#dropped.get(scope) ?? 0) + 1);
      if (cache) this.#droppedHere.add(scope);
    }
    if (cache) this.#restored = Object.fromEntries(Object.entries(this.#restored).filter(([key]) => !scopes.some(scope => droppedBy(scope, key))));
    const efforts = scopes.some(scope => scope.startsWith('p:'));
    for (const keys of [this.probeAttempts, this.confirmed, ...(efforts ? [this.effortAttempts] : [])]) for (const key of keys) if (dropped(key)) keys.delete(key);
    for (const key of this.probeTimes.keys()) if (dropped(key)) this.probeTimes.delete(key);
    // A scale lent was the old catalog's, even over a list answered since: the next list must not take it back.
    for (const key of Object.keys(this.#lent)) if (cache ? scopes.some(scope => droppedBy(scope, key)) : dropped(key)) this.#unlend(key);
    const kept = Object.entries(this.probedModels).filter(([key]) => !dropped(key));
    if (kept.length !== Object.keys(this.probedModels).length) {
      this.probedModels = Object.fromEntries(kept);
      this.saveModels();
    }
  }
}
