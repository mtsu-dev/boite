import { agentDefaultsToWrite, browserUserAgentIsWhole, contactsDefaultToWrite, checkSettingsPatch, defaultSettings, experimentalSettingRefusal, followedPatch, holdExperimentalSettings, keepLaterFavorites, keepStoredExperimentalSettings, readSettings, withBoiteInstruction, withConversationStorage, mergedStorage, MACHINE_SETTINGS, subscriptionProxyOf, type AdminPolicy, type ProviderDescriptor, type Settings, type SubscriptionProxy } from '@boite/contracts';
import { HAS_FLEET } from './builds.ts';
import type { Core } from './core.ts';
import { writesTitles } from './drivers/index.ts';
import { invalidParams, refused } from './errors.ts';
import { DOUANE_PLUGIN } from './plugins/gateway.ts';
import { prepareLocalProxyKey } from './subscription-proxy-auth.ts';
import { announceMachineSetting } from './threads/group-spawn.ts';
import { contactsKept } from './contacts/switch.ts';
import { isAbsolute, resolve } from 'node:path';

export const DEFAULT_SETTINGS = defaultSettings();

/**
 * Defaults a save of another setting leaves out of the store: their key stays
 * missing until the user saves them, so missing keeps meaning "never touched"
 * and a later default still reaches that install. A saved null is a choice.
 */
const UNSAVED_DEFAULTS = ['autoCompact', 'conversationStorage'] as const satisfies readonly (keyof Settings)[];

/** When this machine last turned from keeping everything to thirty days. */
const TURNED = 'thirty-days';

export class SettingsStore {
  readonly #core: Core;

  constructor(core: Core) {
    this.#core = core;
  }

  /**
   * The settings in force: the user's, with what the admin policy locks read
   * over them, and the ones that are experiments off in a Release
   * (`holdExperimentalSettings`).
   */
  get(): Settings {
    return this.#overlay(this.stored());
  }

  /**
   * The settings in force with the experiments as saved: what a following
   * machine compares the home's values with, and what the home hands the copy
   * (`settings.get` with `stored`), so a Release never passes its "off" on.
   */
  unheld(): Settings {
    const saved = this.stored();
    return { ...saved, ...this.#core.policy.lockedSettings(saved) };
  }

  /** The user's own choices as saved; a policy that goes away gives them back untouched. */
  stored(): Settings {
    return this.#settled(this.#raw(), this.#isSaved('conversationStorage'));
  }

  /** Until the choice is made, this core still runs the whole mode somebody picked for the files of agents. */
  #settled(settings: Settings, isChosen: boolean): Settings {
    const next = withConversationStorage(settings, isChosen);
    if (!isChosen && settings.transcriptStorage !== undefined) next.transcriptStorage = settings.transcriptStorage;
    return next;
  }

  #isSaved(key: keyof Settings): boolean {
    const raw = this.#core.journal.getSetting('settings');
    return typeof raw === 'object' && raw !== null && Object.hasOwn(raw, key);
  }

  /** The same, before the older settings of conversations are read as the choice that took their place. */
  #raw(): Settings {
    const stored = this.#core.journal.getSetting('settings');
    if (typeof stored !== 'object' || stored === null) return defaultSettings();
    const patch = { ...stored } as Partial<Settings>;
    Reflect.deleteProperty(patch, 'maxConcurrentTurns');
    Reflect.deleteProperty(patch, 'perAccountConcurrency');
    // A whole User-Agent saved as a suffix, before `browserUserAgentError` refused one, sent the
    // browser's own twice; read as the replacement it meant, so the list saves again as it is.
    if (Array.isArray(patch.browserProfiles) && patch.browserProfiles.some(profile => profile.userAgent?.mode === 'suffix' && browserUserAgentIsWhole(profile.userAgent.value))) {
      patch.browserProfiles = patch.browserProfiles.map(profile => profile.userAgent?.mode === 'suffix' && browserUserAgentIsWhole(profile.userAgent.value)
        ? { ...profile, userAgent: { mode: 'replace', value: profile.userAgent.value } } : profile);
    }
    return { ...defaultSettings(), ...patch };
  }

  /**
   * The first start that knows `agentBotCreation` and `coordinationReach`
   * stores them, once: closed on a new data directory, open (what agents did
   * before) on one whose journal existed before this start, and `contacts`:
   * on only where a contact is already kept. A stored value is never
   * rewritten, so no later default moves an install.
   */
  seedAgentDefaults(journalExisted: boolean): void {
    const stored = this.#core.journal.getSetting('settings');
    this.#seed(stored, agentDefaultsToWrite(stored, journalExisted), { journalExisted });
  }

  /**
   * `contacts` the same way, once, after the group is restored: on where a
   * contact is already kept, directly or through the group
   * (`contacts/switch.ts`), off anywhere else.
   */
  seedContacts(): void {
    const stored = this.#core.journal.getSetting('settings');
    this.#seed(stored, contactsDefaultToWrite(stored, contactsKept(this.#core)), {});
  }

  #seed(stored: unknown, missing: Record<string, boolean | string>, data: Record<string, boolean>): void {
    if (Object.keys(missing).length === 0) return;
    this.#core.journal.setSetting('settings', { ...(typeof stored === 'object' && stored !== null ? stored : {}), ...missing });
    this.#core.logs.info(`Agent defaults stored: ${Object.entries(missing).map(([key, value]) => `${key} ${value}`).join(', ')}`, { source: 'settings', event: 'settings.agent-defaults', data: { ...missing, ...data } });
  }

  /** Whether conversations in the trash may be erased after `days`: a choice made by mistake erases nothing for as long. */
  erasesAfter(days: number): boolean {
    const turned = this.#core.journal.getSetting(TURNED);
    return typeof turned !== 'number' || turned <= Date.now() - days * 86_400_000;
  }

  #overlay(settings: Settings): Settings {
    const locked = this.#core.policy.lockedSettings(settings);
    return holdExperimentalSettings(Object.keys(locked).length === 0 ? settings : { ...settings, ...locked }, this.#core.version);
  }

  /**
   * The patch as `set` would store it, or the refusal `set` would throw. A
   * settings card checks its proposed value here before it is drawn. A patch
   * `followed` from the group's settings home may hold an experiment a Release
   * keeps off: it is saved as the home has it and read as off here.
   */
  normalize(patch: Partial<Settings>, followed = false): Partial<Settings> {
    // Shared with the in-memory client: a pasted address is stored as its bare origin.
    const checked = checkSettingsPatch(patch);
    if (!checked.ok) throw invalidParams(checked.message, { field: checked.field });
    const experiment = followed ? null : experimentalSettingRefusal(checked.patch, this.#core.version);
    if (experiment !== null) throw refused(experiment.message, { field: experiment.key });
    const locked = this.#core.policy.settingsRefusal(checked.patch, this.get());
    if (locked !== null) throw locked;
    const storage = checked.patch.worktreeStorage;
    if (storage?.directory) {
      if (!isAbsolute(storage.directory) || (process.platform === 'win32' && !/^(?:[a-z]:[\\/]|\\\\)/i.test(storage.directory))) {
        throw invalidParams('worktreeStorage.directory must be an absolute folder path on this machine', { field: 'worktreeStorage' });
      }
      storage.directory = resolve(storage.directory);
    }
    // Local mode: Douane's kind and the Douane plugin's loopback URLs, whatever the client sent.
    const proxy = checked.patch.subscriptionProxy;
    if (proxy?.mode === 'local') checked.patch.subscriptionProxy = localProxy(proxy, this.#core.plugins.gateways.port(DOUANE_PLUGIN));
    const titleModel = checked.patch.titleModel;
    if (titleModel !== undefined && titleModel !== null) {
      const provider = this.#core.providers.get(titleModel.providerId);
      if (provider === undefined || !writesTitles(provider.protocol)) {
        throw invalidParams(`titleModel names ${titleModel.providerId}, which is not a loaded provider that writes titles`, {
          field: 'titleModel',
          expected: 'a provider whose summary has titles: true',
        });
      }
    }
    return checked.patch;
  }

  /** The Douane plugin listens on another port: a proxy in local mode follows it. */
  followGateway(port: number): void {
    const proxy = this.get().subscriptionProxy;
    if (proxy?.mode !== 'local') return;
    // The policy holds the proxy off: saving it now would store that over the user's choice.
    if (this.stored().subscriptionProxy?.enabled !== proxy.enabled) return;
    const next = localProxy(proxy, port);
    if (next.baseUrl !== proxy.baseUrl || next.dashboardUrl !== proxy.dashboardUrl || next.kind !== proxy.kind) this.set({ subscriptionProxy: next });
  }

  set(patch: Partial<Settings>, persistPrivate?: () => void, followed = false): Settings {
    const saved = this.stored();
    const previous = this.#overlay(saved);
    const normalized = this.normalize(patch, followed);
    // A Release only shows the experiments as off: a save that hands that back is not a choice, the copy from the settings home is.
    const checked = keepLaterFavorites(previous, followed ? normalized : keepStoredExperimentalSettings(normalized, this.#core.version));
    // Once the choice is made, an older app that sends the days it replaced changes nothing.
    const merged = mergedStorage(this.#raw(), this.#withoutHeld(saved, checked), this.#isSaved('conversationStorage'));
    const kept = this.#settled(merged.settings, merged.isChosen);
    const next = this.#overlay(kept);
    const written = { ...(merged.isChosen ? kept : merged.settings) };
    for (const key of UNSAVED_DEFAULTS) {
      const isSaved = Object.hasOwn(checked, key) || this.#isSaved(key) || (key === 'conversationStorage' && merged.isChosen);
      if (!isSaved) Reflect.deleteProperty(written, key);
    }
    this.#core.journal.append({ type: 'settings.changed', threadId: null, version: 1, payload: next }, () => {
      // Private credentials share the transaction, never its public event payload.
      persistPrivate?.();
      this.#core.journal.setSetting('settings', written);
      if (previous.conversationStorage === 'persistent' && next.conversationStorage === 'thirty-days') this.#core.journal.setSetting(TURNED, Date.now());
    });
    logSettingsChange(this.#core, previous, next);
    this.#core.scheduler.onSettingsChanged();
    this.#core.procs.applySettings(next);
    this.#core.bus.emit('settings.updated', next);
    this.#core.threads.cards.settleSettings(next);
    for (const key of MACHINE_SETTINGS) {
      if ((previous[key] === true) === (next[key] === true)) continue;
      // Turned off, the bots of the other machines lose this machine's projects before anyone hears of it.
      if (key === 'groupBots') this.#core.workforce.groupHost.allowedChanged(next[key] === true);
      announceMachineSetting(this.#core, key, next[key] === true);
    }
    if (checked.subscriptionProxy !== undefined) this.#recheckProxied(previous, next);
    this.#core.group.settingsChanged();
    return next;
  }

  #recheckProxied(previous: Settings, next: Settings): void {
    // Only an account the gateway answered for before or answers for now: a
    // refusal kept on any other one came from its own sign-in, and a proxy
    // that never served it has nothing to say about it. Cleared now: a refusal
    // recorded after this change is the agent's own, and stays. Judged on the
    // setup the clients were told of: a reload that may yet fail does not decide.
    const served = (provider: ProviderDescriptor | undefined) => subscriptionProxyOf(previous, provider) !== null || subscriptionProxyOf(next, provider) !== null;
    const rechecked = new Set<string>();
    // Refusals of the other accounts, with how many this core had recorded: a reload that passes may yet serve them.
    const held = new Map<string, number>();
    for (const account of this.#core.accounts.list()) {
      const mark = `account-auth-rejected:${account.id}`;
      if (!served(this.#core.providers.announcedDescriptor(account.providerId))) {
        if (this.#core.journal.getSetting(mark) === true) held.set(account.id, this.#core.accounts.refusalsRecorded(account.id));
        continue;
      }
      rechecked.add(account.id);
      this.#core.journal.deleteSetting(mark);
    }
    // The checks and default accounts wait between reloads: an account made for a provider a running reload loaded
    // and has not announced would outlive its failure.
    void this.#core.providers.betweenReloads(() => {
      if (this.#core.stopping || this.#core.journal.isClosed()) return;
      // A reload announced meanwhile made the gateway, as it stands now, serve an agent it did not at the change: a
      // refusal from before the change goes as the others did, one recorded since stays. A gateway turned off again
      // meanwhile serves none of them.
      const now = this.#core.settings.get();
      for (const account of this.#core.accounts.list()) {
        const count = held.get(account.id);
        if (count === undefined || subscriptionProxyOf(now, this.#core.providers.get(account.providerId)) === null || this.#core.accounts.refusalsRecorded(account.id) !== count) continue;
        rechecked.add(account.id);
        this.#core.journal.deleteSetting(`account-auth-rejected:${account.id}`);
      }
      for (const account of this.#core.accounts.list()) if (rechecked.has(account.id)) this.#core.accounts.check(account.id, true);
      // A provider the gateway starts serving needs an account to name, as it gets at startup: its last one may be gone.
      if (this.#core.providers.available().some(provider => subscriptionProxyOf(previous, provider) === null && subscriptionProxyOf(next, provider) !== null)) {
        this.#core.accounts.ensureDefaults();
      }
    }).catch((error: unknown) => this.#core.log('error', `accounts after a gateway change: ${error instanceof Error ? error.message : String(error)}`));
  }

  /** A value the policy holds anyway is not the user's choice: the saved one stays for when the policy lifts. */
  #withoutHeld(saved: Settings, patch: Partial<Settings>): Partial<Settings> {
    const held = this.#core.policy.lockedSettings(saved);
    const kept = { ...patch };
    for (const key of ['listenOnLan', 'autoInstallUpdates', 'autoUpdateHarnesses', 'groupThreads', 'groupBots', 'groupBuilds'] as const) {
      if (key in held) Reflect.deleteProperty(kept, key);
    }
    const proxy = kept.subscriptionProxy;
    // Switched off where the policy would hold it off anyway: the saved switch stays on.
    if (proxy && !proxy.enabled && saved.subscriptionProxy?.enabled && this.#core.policy.lockedSettings({ ...saved, subscriptionProxy: { ...proxy, enabled: true } }).subscriptionProxy) {
      kept.subscriptionProxy = { ...proxy, enabled: true };
    }
    return kept;
  }

  /** The admin policy changed what it locks: everything that follows a setting hears of the new value. */
  policyChanged(before: AdminPolicy): void {
    const saved = this.stored();
    const previous = holdExperimentalSettings({ ...saved, ...this.#core.policy.lockedSettings(saved, before) }, this.#core.version);
    const next = this.get();
    if (JSON.stringify(previous) === JSON.stringify(next)) return;
    this.#core.scheduler.onSettingsChanged();
    this.#core.procs.applySettings(next);
    this.#core.bus.emit('settings.updated', next);
    this.#core.threads.cards.settleSettings(next);
    for (const key of MACHINE_SETTINGS) {
      if ((previous[key] === true) === (next[key] === true)) continue;
      if (key === 'groupBots') this.#core.workforce.groupHost.allowedChanged(next[key] === true);
      announceMachineSetting(this.#core, key, next[key] === true);
    }
    if (JSON.stringify(previous.subscriptionProxy) !== JSON.stringify(next.subscriptionProxy)) this.#recheckProxied(previous, next);
    this.#core.group.settingsChanged();
  }
}

/** The proxy in local mode as stored: Douane's kind and the plugin's loopback API and dashboard. */
export function localProxy(proxy: SubscriptionProxy, port: number): SubscriptionProxy {
  return { ...proxy, kind: 'douane', mode: 'local', baseUrl: `http://127.0.0.1:${port}/v1`, dashboardUrl: `http://127.0.0.1:${port}/admin/` };
}

export function registerSettingsMethods(core: Core): void {
  core.router.register('settings.get', (params) => params?.stored === true ? core.settings.unheld() : core.settings.get());
  core.router.register('settings.set', async (params) => {
    core.settings.set(params);
    if (params.subscriptionProxy !== undefined) await prepareLocalProxyKey(core);
    return core.settings.get();
  });
  // One read and one write in the same turn of the event loop, like `settings.follow`: a block saved from another window stays.
  core.router.register('settings.boiteInstruction', (params) => {
    const next = withBoiteInstruction(core.settings.get().boiteInstructions, params);
    if (!next.ok) throw invalidParams(next.message, { field: next.field });
    core.settings.set({ boiteInstructions: next.value });
    return core.settings.get();
  });
  // One read and one write in the same turn of the event loop: no save from another window lands between them.
  core.router.register('settings.follow', (params) => {
    const patch: unknown = params?.patch;
    if (typeof patch !== 'object' || patch === null || Array.isArray(patch)) throw invalidParams('patch: expected an object of settings', { field: 'patch' });
    // Against the experiments as saved: a Release reads them as off, and would otherwise take the home's value again at every copy.
    const followed = followedPatch(core.settings.unheld(), patch);
    return Object.keys(followed).length === 0 ? core.settings.get() : core.settings.set(followed, undefined, true);
  });
  core.router.register('agent.settings', () => ({ app: core.clients.app(), settings: readSettings(core.settings.get(), core.clients.current(), core.version, HAS_FLEET) }));
  core.router.register('client.preferences', (params, ctx) => {
    core.clients.report(ctx.connection, params);
    return { ok: true, desktop: core.clients.desktopExperiments(), desktopChosen: core.clients.desktopChosen() } as const;
  });
  core.router.register('settings.request', (params) => core.threads.cards.requestSetting(params));
}

/**
 * Which settings changed, by key. A boolean or a number keeps its new value,
 * since it explains behavior and holds nothing personal; anything else (a
 * path, an address, a model, a list) is named only.
 */
function logSettingsChange(core: Core, previous: Settings, next: Settings): void {
  const changed = (Object.keys(next) as (keyof Settings)[]).filter(key => JSON.stringify(previous[key]) !== JSON.stringify(next[key]));
  if (changed.length === 0) return;
  const data: Record<string, string | number | boolean | null> = { keys: changed.join(',').slice(0, 300) };
  for (const key of changed.slice(0, 15)) {
    const value = next[key];
    if (typeof value === 'boolean' || typeof value === 'number') data[String(key).slice(0, 40)] = value;
  }
  core.logs.info(`Settings changed: ${changed.join(', ')}`, { source: 'settings', event: 'settings.changed', data });
}
