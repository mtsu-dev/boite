import type { AgentCreation } from './agent-create.ts';
import type { QuestionAnswer, QuestionOption, Settings, ThreadId } from './index.ts';
import { readPluginSource, sameRepository, type PluginSourceInput } from './plugin-source.ts';
import { EXPERIMENT_IDS, EXPERIMENT_SETTINGS, experimentOfSetting, experimentRefusal, experimentStartRefusal, featureRuns, isExperimentId, isSettingExperiment, listedExperiments, type ExperimentId, type ExperimentalSetting } from './experiments.ts';

/*
 * An agent helping the user set Boite up: it reads the settings, then asks for
 * a change with a card in the conversation (`boite settings request`) or
 * points at a Settings page (`boite settings open`). The card never writes
 * anything itself. Apply calls `settings.set`, which only the owner reaches,
 * and the core settles the card when the value it asked about changes, from
 * the card or from the page. This also covers experiments switched by a
 * machine setting. For an app experiment, the device reports its flip in
 * `client.preferences` and the core settles the card on that report.
 */

/** The languages the app speaks (`docs/internals/language.md`). */
export const APP_LANGUAGES = ['en', 'fr'] as const;
export type AppLanguage = (typeof APP_LANGUAGES)[number];

/** A setting key as an agent names it for an experiment: `experiment.resident-agents`. */
export type ExperimentSettingKey = `experiment.${ExperimentId}`;

/**
 * What an app tells its core about itself, after each hello and on every
 * change (`client.preferences`), so an agent reads the screen the user reads:
 * the language, the experiments on, and the names it gives settings.
 */
export interface ClientPreferences {
  /**
   * This app's own id, random and kept on the device (`boite.appId`), the same
   * across reconnects: a flip made while offline still reads as a flip.
   */
  app: string;
  language: AppLanguage;
  experiments: ExperimentId[];
  /**
   * The names the app shows, in its language: a requestable key, an
   * `experiment.<id>`, or a Settings page id. A key the app leaves out reads
   * as the key itself.
   */
  labels: Record<string, string>;
}

export const CLIENT_LABELS_MAX = 120;
export const CLIENT_APP_PATTERN = /^[A-Za-z0-9_-]{8,64}$/;
export const CLIENT_LABEL_CHARS = 120;
/** The longest experiments list a report may carry: an app older or newer than this core names ids it does not know, which are dropped. */
const CLIENT_EXPERIMENTS_MAX = 32;

/** A report checked, or why it is refused. Labels lose control characters and keep the known keys only. */
export function checkClientPreferences(params: unknown): { ok: true; preferences: ClientPreferences } | { ok: false; message: string; field: string } {
  const given = (params ?? {}) as Partial<Record<keyof ClientPreferences, unknown>>;
  if (typeof given.app !== 'string' || !CLIENT_APP_PATTERN.test(given.app)) return { ok: false, message: 'app must be 8 to 64 letters, digits, dashes or underscores', field: 'app' };
  if (!(APP_LANGUAGES as readonly unknown[]).includes(given.language)) return { ok: false, message: `language must be one of ${APP_LANGUAGES.join(', ')}`, field: 'language' };
  if (!Array.isArray(given.experiments) || given.experiments.length > CLIENT_EXPERIMENTS_MAX) return { ok: false, message: `experiments must be a list of at most ${CLIENT_EXPERIMENTS_MAX} experiment ids`, field: 'experiments' };
  // A newer app may ship an experiment this core does not know, an older one an experiment since finished: it is left out, not refused.
  const experiments = EXPERIMENT_IDS.filter(id => (given.experiments as unknown[]).includes(id));
  const raw = given.labels ?? {};
  if (raw === null || typeof raw !== 'object' || Array.isArray(raw) || Object.keys(raw).length > CLIENT_LABELS_MAX) return { ok: false, message: `labels must map at most ${CLIENT_LABELS_MAX} keys to names`, field: 'labels' };
  const known = new Set<string>([...REQUESTABLE_SETTING_KEYS, ...EXPERIMENT_IDS.map(id => `experiment.${id}`), ...SETTINGS_PAGES]);
  const labels: Record<string, string> = {};
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    if (!known.has(key) || typeof value !== 'string') continue;
    // A label lands inside a line the agent reads.
    const clean = value.replace(/[\p{C}\p{Zl}\p{Zp}]/gu, ' ').trim().slice(0, CLIENT_LABEL_CHARS);
    if (clean.length > 0) labels[key] = clean;
  }
  return { ok: true, preferences: { app: given.app, language: given.language as AppLanguage, experiments, labels } };
}

export function sameClientPreferences(a: ClientPreferences | null, b: ClientPreferences | null): boolean {
  return canonical(a) === canonical(b);
}

/** The Settings pages a card can open, under the ids the app's navigation uses. */
export const SETTINGS_PAGES = [
  'general', 'appearance', 'keyboard', 'voice', 'accounts', 'plugins', 'brain',
  'usage', 'limits', 'task-manager', 'resources', 'machines', 'advanced', 'experiments',
] as const;
export type SettingsPage = (typeof SETTINGS_PAGES)[number];

/** Where one setting is drawn, and whether its card may apply it in one click. */
export interface SettingPlace {
  page: SettingsPage;
  /** The card's anchor on that page, `settings-<section>` in the DOM. */
  section: string;
  /**
   * The card offers no Apply: it opens the page, where the setting sits beside
   * its explanation. Network reach, the guards that keep agents quiet, history
   * retention and where worktrees are written.
   */
  sensitive: boolean;
}

/** The card of Settings > General that holds what agents may do alone. */
export const AGENTS_ALONE_SECTION = 'agents-alone';

/**
 * The settings an agent may read and ask about. Credentials, account ids and
 * browser profiles are left out: an agent has no reason to read them.
 */
export const REQUESTABLE_SETTINGS = {
  asyncQuestions: { page: 'general', section: 'conversations', sensitive: false },
  shortAnswers: { page: 'general', section: 'conversations', sensitive: false },
  toolSummaries: { page: 'general', section: 'conversations', sensitive: false },
  titleModel: { page: 'general', section: 'conversations', sensitive: false },
  threadDoneRetentionDays: { page: 'general', section: 'archived', sensitive: true },
  threadDeletionRetentionDays: { page: 'general', section: 'archived', sensitive: true },
  transcriptStorage: { page: 'general', section: 'transcripts', sensitive: true },
  worktreeStorage: { page: 'general', section: 'worktrees', sensitive: true },
  storageCleanup: { page: 'general', section: 'worktrees', sensitive: true },
  focusGuard: { page: 'general', section: 'quiet', sensitive: true },
  muteAgents: { page: 'general', section: 'quiet', sensitive: true },
  agentCpuCapPercent: { page: 'resources', section: 'limits', sensitive: false },
  agentMemoryBudgetPercent: { page: 'resources', section: 'limits', sensitive: false },
  threadMemoryCapMb: { page: 'resources', section: 'limits', sensitive: false },
  memoryReserveMb: { page: 'resources', section: 'limits', sensitive: false },
  memoryProtection: { page: 'resources', section: 'limits', sensitive: true },
  reapOrphans: { page: 'resources', section: 'tasks', sensitive: false },
  autoUpdateHarnesses: { page: 'accounts', section: 'agent-updates', sensitive: false },
  autoInstallUpdates: { page: 'machines', section: 'updates', sensitive: false },
  listenOnLan: { page: 'advanced', section: 'phone', sensitive: true },
  publicUrl: { page: 'advanced', section: 'phone', sensitive: true },
  browserOrigins: { page: 'advanced', section: 'origins', sensitive: true },
  warmProcessMinutes: { page: 'advanced', section: 'execution', sensitive: false },
  autoCompact: { page: 'advanced', section: 'auto-compact', sensitive: false },
  compactionByType: { page: 'advanced', section: 'auto-compact', sensitive: false },
  compactionSummary: { page: 'advanced', section: 'auto-compact', sensitive: false },
  autoResumeLimitedThreads: { page: 'limits', section: 'limit-resume', sensitive: false },
  cacheKeepalive: { page: 'advanced', section: 'cache-keepalive', sensitive: false },
  backgroundCompaction: { page: 'advanced', section: 'background-compaction', sensitive: false },
  deviceStream: { page: 'experiments', section: 'device-stream', sensitive: false },
  codexComputerUse: { page: 'experiments', section: 'codex-computer-use', sensitive: false },
  dexterPointer: { page: 'experiments', section: 'dexter-pointer', sensitive: false },
  decisionsNote: { page: 'experiments', section: 'decisions-note', sensitive: false },
  incidents: { page: 'experiments', section: 'incidents', sensitive: false },
  panelApps: { page: 'experiments', section: 'panel-apps', sensitive: false },
  // It opens a mochi to an agent outside this machine: the card opens the page, where the switch sits beside its explanation.
  remoteAccess: { page: 'experiments', section: 'remote-access', sensitive: true },
  discordPresence: { page: 'general', section: 'discord-presence', sensitive: false },
  groupThreads: { page: 'machines', section: 'machines', sensitive: false },
  groupBots: { page: 'machines', section: 'machines', sensitive: false },
  groupBuilds: { page: 'machines', section: 'machines', sensitive: false },
  agentBotCreation: { page: 'general', section: AGENTS_ALONE_SECTION, sensitive: false },
  coordinationReach: { page: 'general', section: AGENTS_ALONE_SECTION, sensitive: false },
  // It opens this machine to other people's Boites: the card opens the page, where the switch sits beside its explanation.
  contacts: { page: 'experiments', section: 'contacts', sensitive: true },
} as const satisfies Partial<Record<keyof Settings, SettingPlace>>;

export type RequestableSetting = keyof typeof REQUESTABLE_SETTINGS;
export const REQUESTABLE_SETTING_KEYS = Object.keys(REQUESTABLE_SETTINGS) as RequestableSetting[];

export function isRequestableSetting(key: unknown): key is RequestableSetting {
  return typeof key === 'string' && Object.hasOwn(REQUESTABLE_SETTINGS, key);
}

/**
 * The settings a card may ask about on another machine of the group
 * (`boite settings request <key> <value> --machine <name>`): what that machine
 * lets the others do there. Apply writes it on that machine.
 */
export const MACHINE_SETTINGS = ['groupThreads', 'groupBots', 'groupBuilds'] as const satisfies readonly RequestableSetting[];
export type MachineSetting = (typeof MACHINE_SETTINGS)[number];

export function isMachineSetting(key: unknown): key is MachineSetting {
  return typeof key === 'string' && (MACHINE_SETTINGS as readonly string[]).includes(key);
}

/** The other machine of the group a card is about: its core id, and its name when the card was asked. */
export interface SettingMachine {
  coreId: string;
  name: string;
}

export function isSettingsPage(page: unknown): page is SettingsPage {
  return typeof page === 'string' && (SETTINGS_PAGES as readonly string[]).includes(page);
}

/** A section anchor as the app writes them: lowercase words joined by dashes. */
export const SETTINGS_SECTION_PATTERN = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;

/** A key a card may change: a core setting, or an experiment of the user's app. */
export type RequestableKey = RequestableSetting | ExperimentSettingKey;

export function experimentOf(key: string): ExperimentId | null {
  const id = key.startsWith('experiment.') ? key.slice('experiment.'.length) : null;
  return isExperimentId(id) ? id : null;
}

/** The machine switch a request names, including cards saved with the older experiment key. */
export function settingExperimentKey(key: string): ExperimentalSetting | null {
  const id = experimentOf(key) ?? experimentOfSetting(key);
  return id !== null && isSettingExperiment(id) ? EXPERIMENT_SETTINGS[id] : null;
}

/**
 * Experiments that became an owner setting as they left the Experiments page:
 * a request that still names the old `experiment.<id>` key asks about the
 * setting. A card saved with the old key stays a card about a finished
 * experiment, which the app answers as such.
 */
export const FORMER_EXPERIMENT_SETTINGS: Readonly<Record<string, RequestableSetting>> = {
  'discord-presence': 'discordPresence',
  'background-compaction': 'backgroundCompaction',
};

/** The owner setting an old `experiment.<id>` key now names, or null. */
export function formerExperimentSetting(key: string): RequestableSetting | null {
  const id = key.startsWith('experiment.') ? key.slice('experiment.'.length) : null;
  return id !== null && Object.hasOwn(FORMER_EXPERIMENT_SETTINGS, id) ? FORMER_EXPERIMENT_SETTINGS[id] ?? null : null;
}

/**
 * True for any `experiment.<id>` key, shipped or since graduated: a card
 * asked about a switch this build no longer lists is still a device's switch,
 * which a core setting never settles and `settings.set` never writes.
 */
export function isExperimentKey(key: string): boolean {
  return key.startsWith('experiment.');
}

/** One readable setting, as `agent.settings` lists it. */
export interface SettingReading extends SettingPlace {
  key: RequestableKey;
  /** The value now; null where the core keeps none and uses its default. */
  value: unknown;
  /** Its name in the user's app, in the app's language, when the app said it. */
  label?: string;
}

/** `agent.settings`: the app the user last used, then every readable setting. */
export interface SettingsReading {
  /** The app the user last used: its language and the computer or phone it runs on. Null before any app reported. */
  app: { language: AppLanguage; device: string | null; client: 'shell' | 'pwa' | null } | null;
  settings: SettingReading[];
}

/**
 * What a settings card carries, beside the question's text, which is the
 * agent's reason. `change` proposes a value for one key; `open` only points at
 * a page, for what is not a single value: a provider login, a pairing.
 */
export type SettingAsk =
  | {
      kind: 'change';
      /** A core setting, or `experiment.<id>`: a switch of the app the user last used. */
      key: RequestableKey;
      /** The proposed value, as `settings.set` would store it. */
      value: unknown;
      /** The value when the agent asked, null when unset. The card settles when the setting leaves it. */
      previous: unknown;
      page: SettingsPage;
      section: string;
      sensitive: boolean;
      /** An experiment's card: the app whose switch it was asked from (`ClientPreferences.app`). */
      app?: string;
      /** A card about another machine of the group: Apply writes it there (`MACHINE_SETTINGS`). */
      machine?: SettingMachine;
    }
  | {
      kind: 'open';
      page: SettingsPage;
      section: string | null;
      /**
       * A plugin to preview (`boite plugin add`): Preview opens Settings >
       * Plugins with this repository read, where the owner installs it or not.
       */
      plugin?: PluginSourceInput;
    };

/** What a question's `setting` holds: a settings card, or the card of a bot an agent asked to create. */
export type SettingCardAsk = SettingAsk | BotAsk;

/**
 * A bot a thread's agent asked to create while `agentBotCreation` is `ask`
 * (`agents.create`). Approve is the owner's `agents.create.approve`, which
 * creates it as the call would have; the only option is to decline.
 */
export interface BotAsk {
  kind: 'bot';
  /** The bot as the call was checked: Approve saves it, checked again. */
  bot: AgentCreation;
  /** Legacy project names on old creation cards. New cards send an empty list. */
  projects: string[];
  /** Its model as the model picker names it. */
  model: string;
}

/** The card `agents.create` draws, with the one option the user answers with. */
export function botCard(bot: AgentCreation, projects: string[], model: string): { text: string; setting: BotAsk; options: QuestionOption[] } {
  return { text: `Create the mochi ${JSON.stringify(bot.name)}, which runs with full access to this machine`, setting: { kind: 'bot', bot, projects, model }, options: [{ id: 'refuse', label: 'Decline' }] };
}

export const SETTING_REASON_MAX = 500;

/**
 * Params of `settings.request`: a change of one key, or a page to open.
 * `machine` names another machine of the group, by its name or a core id
 * prefix, for a key of `MACHINE_SETTINGS`.
 */
export type SettingRequestParams = { threadId: ThreadId; reason: string } & (
  | { key: string; value: unknown; machine?: string; page?: never; section?: never }
  | { page: string; section?: string | null; plugin?: { url: string; ref?: string | null }; key?: never; value?: never; machine?: never }
);

/** The card of Settings > Plugins that reads a repository. */
export const PLUGIN_ADD_SECTION = 'plugins-add';

/** What a missing key means, for the keys the core's defaults leave out. */
const MISSING: Partial<Record<RequestableSetting, unknown>> = {
  asyncQuestions: true,
  autoInstallUpdates: false,
  autoResumeLimitedThreads: true,
  cacheKeepalive: null,
  backgroundCompaction: false,
  deviceStream: false,
  codexComputerUse: false,
  dexterPointer: false,
  decisionsNote: false,
  incidents: false,
  panelApps: false,
  remoteAccess: false,
  discordPresence: false,
  groupThreads: false,
  groupBots: false,
  groupBuilds: false,
  agentBotCreation: 'ask',
  coordinationReach: 'project',
  contacts: false,
  shortAnswers: true,
  toolSummaries: false,
  titleModel: null,
  autoCompact: null,
  compactionByType: {},
  compactionSummary: null,
  publicUrl: null,
  browserOrigins: [],
};

/** The value a setting has in effect: a missing key reads as its default, null when it has none. */
export function effectiveSetting(settings: Settings, key: RequestableSetting): unknown {
  const value = settings[key] === undefined ? (MISSING[key] ?? null) : settings[key];
  // A copy of a list or an object: a card keeps it, and a caller that sorts or
  // pushes must change neither the settings nor the default. Settings are JSON.
  return value !== null && typeof value === 'object' ? JSON.parse(JSON.stringify(value)) : value;
}

/** A key's value in effect: a core setting, or whether the app has the experiment on; null when no app reported. */
export function currentSetting(key: RequestableKey, settings: Settings, client: ClientPreferences | null): unknown {
  const machine = settingExperimentKey(key);
  if (machine !== null) return effectiveSetting(settings, machine);
  const experiment = experimentOf(key);
  if (experiment === null) return effectiveSetting(settings, key as RequestableSetting);
  return client === null ? null : client.experiments.includes(experiment);
}

function experimentPlace(id: ExperimentId): SettingPlace {
  return { page: 'experiments', section: id, sensitive: false };
}

/** The requestable keys visible on a machine's build, before any app reports. Without a fleet it has no `groupBuilds`. */
function machineSettingKeys(version?: string, fleet = true): RequestableSetting[] {
  return REQUESTABLE_SETTING_KEYS.filter(key => {
    if (key === 'groupBuilds' && !fleet) return false;
    const id = experimentOfSetting(key);
    return id === null || version === undefined || featureRuns(id, version);
  });
}

function appExperimentIds(version?: string): ExperimentId[] {
  return (version === undefined ? EXPERIMENT_IDS : listedExperiments(version)).filter(id => !isSettingExperiment(id));
}

/** Every readable setting, an app's experiments after the core's settings once an app reported them. */
export function readSettings(settings: Settings, client: ClientPreferences | null = null, version?: string, fleet = true): SettingReading[] {
  const labelled = (key: RequestableKey): { label?: string } => (client?.labels[key] === undefined ? {} : { label: client.labels[key] });
  const core: SettingReading[] = machineSettingKeys(version, fleet).map(key => ({ key, value: effectiveSetting(settings, key), ...REQUESTABLE_SETTINGS[key], ...labelled(key) }));
  if (client === null) return core;
  // With the build's version, only the switches that build shows: a finished feature or one a Release lacks is not a setting.
  return [...core, ...appExperimentIds(version).map(id => {
    const key: ExperimentSettingKey = `experiment.${id}`;
    return { key, value: client.experiments.includes(id), ...experimentPlace(id), ...labelled(key) };
  })];
}

/** Same JSON whatever the order of an object's keys; undefined reads as null. */
export function sameSetting(a: unknown, b: unknown): boolean {
  return canonical(a) === canonical(b);
}

function canonical(value: unknown): string {
  if (value === undefined || value === null) return 'null';
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`;
  if (typeof value === 'object') {
    const entries = Object.entries(value as Record<string, unknown>).filter(([, item]) => item !== undefined).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
    return `{${entries.map(([name, item]) => `${JSON.stringify(name)}:${canonical(item)}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

export type SettingRequestCheck =
  | { ok: true; reason: string; setting: SettingAsk; options: QuestionOption[] }
  | { ok: false; message: string; data: Record<string, unknown> };

/** A patch as `settings.set` would store it, or its refusal. */
export type SettingNormalizer = (patch: Partial<Settings>) => { ok: true; patch: Partial<Settings> } | { ok: false; message: string; field: string };

/**
 * `settings.request` checked, by the core and the in-memory client alike.
 * `normalize` is the store's own validation; `open` lists the change cards
 * the thread already has open, one per key and machine at most. For a card
 * about another machine, `machine` names it and `settings` holds the value
 * that machine reported for the key. `fleet` is whether this machine has one.
 */
export function checkSettingRequest(params: SettingRequestParams, settings: Settings, normalize: SettingNormalizer, open: readonly SettingCardAsk[], client: ClientPreferences | null = null, machine: SettingMachine | null = null, version?: string, fleet = true): SettingRequestCheck {
  const reason = typeof params.reason === 'string' ? params.reason.trim() : '';
  if (reason.length === 0 || reason.length > SETTING_REASON_MAX) return { ok: false, message: `reason must hold 1 to ${SETTING_REASON_MAX} characters`, data: { field: 'reason' } };
  const hasKey = params.key !== undefined;
  if (hasKey === (params.page !== undefined)) return { ok: false, message: 'settings.request takes a key and a value, or a page', data: { field: 'key', expected: 'key or page' } };
  if (!hasKey) {
    const { page, section } = params;
    if (!isSettingsPage(page)) return { ok: false, message: `${String(page)} is not a Settings page`, data: { field: 'page', expected: SETTINGS_PAGES } };
    if (params.plugin !== undefined) return pluginCard(params, reason, open);
    if (section !== undefined && section !== null && (typeof section !== 'string' || section.length > 64 || !SETTINGS_SECTION_PATTERN.test(section))) {
      return { ok: false, message: 'section must be a card anchor of lowercase words joined by dashes', data: { field: 'section', expected: 'such as limits or provider-claude' } };
    }
    return {
      ok: true, reason, setting: { kind: 'open', page, section: typeof section === 'string' ? section : null },
      options: [{ id: 'open', label: 'Open Settings' }, { id: 'refuse', label: 'Dismiss' }],
    };
  }
  const { key: requested, value } = params;
  const key = typeof requested === 'string' ? settingExperimentKey(requested) ?? formerExperimentSetting(requested) ?? requested : requested;
  if (machine !== null && !isMachineSetting(key)) {
    return { ok: false, message: `${String(key)} is this machine's own; a card for another machine asks about ${MACHINE_SETTINGS.join(', ')}`, data: { field: 'key', expected: MACHINE_SETTINGS } };
  }
  const experiment = typeof key === 'string' ? experimentOf(key) : null;
  if (!isRequestableSetting(key) && experiment === null) {
    const keys = [...machineSettingKeys(version, fleet), ...appExperimentIds(version).map(id => `experiment.${id}`)];
    return { ok: false, message: `${String(key)} is not a setting an agent may ask about; the keys are ${keys.join(', ')}`, data: { field: 'key', expected: keys } };
  }
  if (value === undefined) return { ok: false, message: 'a change needs a value', data: { field: 'value' } };
  let proposed: unknown;
  let place: SettingPlace;
  if (experiment !== null) {
    if (typeof value !== 'boolean') return { ok: false, message: 'an experiment is true or false', data: { field: 'value', expected: 'true or false' } };
    // The build that answers decides: a finished feature has no switch, and a Release runs no experiment.
    const unavailable = version === undefined ? null : experimentRefusal(experiment, version);
    if (unavailable !== null) return { ok: false, message: unavailable, data: { field: 'key', key } };
    if (client === null) return { ok: false, message: 'no Boite app has reported its experiments yet; ask the user to open the app', data: { field: 'key', key } };
    proposed = value;
    place = experimentPlace(experiment);
  } else {
    const id = experimentOfSetting(key as RequestableSetting);
    const unavailable = id === null || version === undefined ? null : experimentStartRefusal(id, version);
    if (unavailable !== null) return { ok: false, message: unavailable, data: { field: 'key', key, reason: 'experiment-off' } };
    if (key === 'groupBuilds' && machine === null && !fleet) return { ok: false, message: 'this machine has no fleet, so it cannot run the builds of other machines', data: { field: 'key', key } };
    const normalized = normalize({ [key]: value } as Partial<Settings>);
    if (!normalized.ok) return { ok: false, message: normalized.message, data: { field: 'value', setting: normalized.field } };
    proposed = normalized.patch[key as RequestableSetting] ?? null;
    place = REQUESTABLE_SETTINGS[key as RequestableSetting];
  }
  const settingKey = key as RequestableKey;
  const previous = currentSetting(settingKey, settings, client);
  const where = machine === null ? '' : ` on ${machine.name}`;
  if (sameSetting(proposed, previous)) return { ok: false, message: `${key} is already ${JSON.stringify(previous)}${where}`, data: { field: 'value', key } };
  if (open.some(card => card.kind === 'change' && (settingExperimentKey(card.key) ?? card.key) === key && (card.machine?.coreId ?? null) === (machine?.coreId ?? null))) {
    return { ok: false, message: `a card asking about ${key}${where} is already open in this thread`, data: { field: 'key', key } };
  }
  return {
    ok: true, reason,
    setting: { kind: 'change', key: settingKey, value: proposed, previous, ...place, ...(experiment !== null && client !== null ? { app: client.app } : {}), ...(machine === null ? {} : { machine: { ...machine } }) },
    // Applied is never an answer: the core says it when the value moves.
    options: [{ id: 'refuse', label: 'Refuse' }],
  };
}

/**
 * A card that opens a plugin's preview. The repository is read as the
 * Plugins page reads it, so a URL the page would refuse never reaches a card,
 * and one thread holds one card per repository.
 */
function pluginCard(params: Extract<SettingRequestParams, { page: string }>, reason: string, open: readonly SettingCardAsk[]): SettingRequestCheck {
  if (params.page !== 'plugins') return { ok: false, message: 'a plugin card opens the plugins page', data: { field: 'page', expected: ['plugins'] } };
  const given = params.plugin as unknown;
  if (given === null || typeof given !== 'object' || Array.isArray(given)) return { ok: false, message: 'plugin must be { url, ref? }', data: { field: 'plugin', expected: '{ url, ref? }' } };
  const { url, ref } = given as { url?: unknown; ref?: unknown };
  const read = readPluginSource(url, ref);
  if (!read.ok) return { ok: false, message: read.message, data: { field: `plugin.${read.field}`, expected: read.expected } };
  if (open.some(card => card.kind === 'open' && card.plugin !== undefined && sameRepository(card.plugin.url, read.url))) {
    return { ok: false, message: `a card about the plugin at ${read.url} is already open in this thread`, data: { field: 'plugin.url', url: read.url } };
  }
  return {
    ok: true, reason, setting: { kind: 'open', page: 'plugins', section: PLUGIN_ADD_SECTION, plugin: { url: read.url, ref: read.ref, ...(read.page === undefined ? {} : { page: read.page }) } },
    options: [{ id: 'open', label: 'Preview' }, { id: 'refuse', label: 'Dismiss' }],
  };
}

/**
 * The answer a change card about a core setting settles with once the
 * settings changed, or null while its setting still holds the value it was
 * asked from. App experiment cards settle separately (`settledExperiment`).
 */
export function settledSetting(setting: SettingCardAsk, settings: Settings, version?: string): QuestionAnswer | null {
  if (setting.kind !== 'change' || setting.machine !== undefined) return null;
  const key = settingExperimentKey(setting.key) ?? setting.key;
  if (!isRequestableSetting(key)) return null;
  const id = experimentOfSetting(key);
  if (id !== null && version !== undefined && !featureRuns(id, version)) return null;
  const now = effectiveSetting(settings, key);
  if (sameSetting(now, setting.previous)) return null;
  return { optionIds: [sameSetting(now, setting.value) ? 'applied' : 'changed'], value: now };
}

/**
 * The answer a card about another machine settles with once that machine
 * said its setting changed (`value`), or null while it holds the value the
 * card was asked from, or the card is about another machine or key.
 */
export function settledMachineSetting(setting: SettingCardAsk, coreId: string, key: string, value: unknown): QuestionAnswer | null {
  if (setting.kind !== 'change' || setting.machine?.coreId !== coreId || setting.key !== key) return null;
  if (sameSetting(value, setting.previous)) return null;
  return { optionIds: [sameSetting(value, setting.value) ? 'applied' : 'changed'], value };
}

/**
 * The answer an experiment's card settles with when an app reports, or null.
 * It settles when that app flipped the switch since its last report (`before`,
 * null when the core has none), or when the app it was asked from reports a
 * value other than the one it was asked from: a flip made offline or across a
 * restart. Another app that merely had a different value, a language change
 * or a core setting moving settles nothing.
 */
export function settledExperiment(setting: SettingCardAsk, report: ClientPreferences, before: readonly ExperimentId[] | null): QuestionAnswer | null {
  if (setting.kind !== 'change') return null;
  const id = experimentOf(setting.key);
  if (id === null || isSettingExperiment(id)) return null;
  const on = report.experiments.includes(id);
  const flipped = before !== null && before.includes(id) !== on;
  const fromAsker = setting.app === report.app && on !== setting.previous;
  if (!flipped && !fromAsker) return null;
  return { optionIds: [on === setting.value ? 'applied' : 'changed'], value: on };
}

/** What the agent reads once its card settles, under the quoted reason. */
export function settingAnswerText(setting: SettingCardAsk, answer: QuestionAnswer): string {
  const outcome = answer.optionIds[0];
  if (setting.kind === 'bot') {
    const name = JSON.stringify(setting.bot.name);
    if (outcome !== 'applied') return `declined: the user did not create the mochi ${name}; nothing was created`;
    const made = (answer.value ?? {}) as { agentId?: string; threadId?: string | null };
    return `approved: the mochi ${name} exists (${made.agentId ?? 'id unknown'})${made.threadId ? `; its conversation is ${made.threadId}, and boite send ${made.threadId} <text> writes to it` : ''}`;
  }
  if (setting.kind === 'open' && setting.plugin !== undefined) {
    const source = `${setting.plugin.url}${setting.plugin.ref === null ? '' : ` at ${setting.plugin.ref}`}`;
    return outcome === 'open'
      ? `opened: the user is reading the preview of ${source} in Settings > Plugins; installing it is their click there, and no message follows`
      : `dismissed: the user did not preview ${source}`;
  }
  if (setting.kind === 'open') {
    const where = setting.section === null ? setting.page : `${setting.page}#${setting.section}`;
    return outcome === 'open' ? `opened: the user opened Settings at ${where}` : `dismissed: the user did not open Settings at ${where}`;
  }
  const json = (value: unknown): string => JSON.stringify(value ?? null);
  const where = setting.machine === undefined ? '' : ` on ${setting.machine.name}`;
  if (outcome === 'applied') return `applied: ${setting.key} is now ${json(answer.value)}${where}`;
  if (outcome === 'changed') return `changed: the user set ${setting.key} to ${json(answer.value)}${where}, not ${json(setting.value)}`;
  return `refused: ${setting.key} stays ${json(setting.previous)}${where}`;
}
