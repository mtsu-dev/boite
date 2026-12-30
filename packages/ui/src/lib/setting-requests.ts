/**
 * What a settings card says: a setting's name, its value as a person reads
 * it, and where it sits in Settings. The card itself is
 * `components/SettingRequestCard.svelte`; the checks it shares with the core
 * are in `packages/contracts/src/setting-requests.ts`, the core's cards in
 * `packages/core/src/threads/cards.ts`.
 */
import { CONVERSATION_STORAGE, COORDINATION_REACH, EXPERIMENT_STAGES, REQUESTABLE_SETTINGS, experimentOf, experimentOfSetting, isExperimentId, settingExperimentKey, storageCleanupOf, type ConversationStorage, type StorageCleanup, type AutoCompactMoment, type ExperimentalSetting, type ProviderSummary, type RequestableKey, type RequestableSetting, type SettingAsk, type SettingCardAsk } from '@boite/contracts';
import { experimentCopy } from './experiment-copy';
import { movedTo, settingsDestination, type SettingsTab } from './settings-tabs';
import { formatLocale } from './i18n.svelte';
import { fill, strings } from './strings';
import { formatTokens } from './format';

const UNITS: Partial<Record<string, { unit: string; display: 'short' | 'long' }>> = {
  threadDoneRetentionDays: { unit: 'day', display: 'long' },
  threadDeletionRetentionDays: { unit: 'day', display: 'long' },
  agentCpuCapPercent: { unit: 'percent', display: 'short' },
  agentMemoryBudgetPercent: { unit: 'percent', display: 'short' },
  threadMemoryCapMb: { unit: 'megabyte', display: 'short' },
  memoryReserveMb: { unit: 'megabyte', display: 'short' },
  warmProcessMinutes: { unit: 'minute', display: 'short' },
};

/**
 * The experiments that left the Experiments page, for a card asked about one
 * before: the name the user knows it by now, and whether a switch is left.
 */
function graduated(key: string): { title: string; switched: boolean } | null {
  const id = key.startsWith('experiment.') ? key.slice('experiment.'.length) : null;
  if (id === 'open-chat-links') return { title: strings.features.openChatLinks.title, switched: true };
  if (id === 'preview-comments') return { title: strings.features.previewComments.title, switched: true };
  if (id === 'edge-scrollbars') return { title: strings.features.edgeScrollbars.title, switched: true };
  if (id === 'whip') return { title: strings.features.whip.title, switched: true };
  if (id === 'background-compaction') return { title: strings.settings.backgroundCompaction, switched: true };
  if (id === 'discord-presence') return { title: strings.presence.title, switched: true };
  if (id === 'press-preload') return { title: strings.settingRequest.loadOnPress, switched: false };
  // Finished since: on in every build, with no switch (`EXPERIMENT_STAGES`).
  if (id === 'resident-agents') return { title: strings.agents.heading, switched: false };
  if (id === 'theme-grain') return { title: strings.settings.themeGrain, switched: false };
  if (id === 'pinned-quotas') return { title: strings.quotas.pin, switched: false };
  if (id === 'prompt-cache') return { title: strings.settingRequest.promptCacheTimer, switched: false };
  if (id === 'recording-indicators') return { title: strings.settingRequest.recordingActions, switched: false };
  if (id === 'debates') return { title: strings.council.salon, switched: false };
  const known = experimentOf(key);
  if (known !== null && EXPERIMENT_STAGES[known] === 'release') return { title: strings.settingRequest.formerExperiment, switched: false };
  return null;
}

/** The name of a setting that `conversationStorage` replaced, for a card asked about one before. */
const replaced = (key: string): string | undefined => (strings.settingRequest.older as Record<string, string>)[key];

/** What a card about a graduated experiment says instead of offering Apply. */
export function retiredHint(key: string): string {
  const former = graduated(key);
  // Still an experiment, on a machine whose build runs none.
  if (former === null && (experimentOf(key) !== null || experimentOfSetting(key) !== null)) return strings.settingRequest.retiredRelease;
  return former?.switched === false ? strings.settingRequest.retiredAlwaysOn : strings.settingRequest.retired;
}

/** The card's title, in the dock's row and on the card. */
export function settingHeading(setting: SettingCardAsk): string {
  const words = strings.settingRequest;
  if (setting.kind === 'bot') return strings.botRequest.heading;
  if (setting.kind === 'open') return setting.plugin ? words.headingPlugin : words.headingOpen;
  return setting.sensitive ? words.headingSensitive : words.heading;
}

export function settingLabel(key: RequestableKey): string {
  const experiment = experimentOf(key) ?? experimentOfSetting(key);
  const former = graduated(key);
  if (former !== null) return former.title;
  if (experiment !== null) return experimentCopy()[experiment]?.title ?? key;
  return strings.settingRequest.keys[key as RequestableSetting] ?? replaced(key) ?? key;
}

/** What the setting does, as the Settings page explains it; null where the card's name says enough. */
export function settingHint(key: RequestableKey): string | null {
  if (key === 'backgroundCompaction') return strings.settings.backgroundCompactionHint;
  if (key === 'discordPresence') return strings.presence.hint;
  const experiment = experimentOf(key) ?? experimentOfSetting(key);
  return experiment === null ? null : experimentCopy()[experiment]?.hint ?? null;
}

/**
 * What a setting does, as its Settings page explains it: the muted line under
 * it and its hint, joined. Null where the page says nothing more than its
 * name. `boite state settings` reads the English of this table, which
 * `packages/contracts/src/setting-help.ts` holds (setting-help.test.ts keeps
 * the two the same).
 */
export function settingHelp(key: RequestableKey): string | null {
  const experiment = experimentOf(key) ?? experimentOfSetting(key);
  const hint = experiment === null ? null : experimentCopy()[experiment]?.hint;
  if (experiment !== null) return hint ? sentences([hint]) : null;
  const s = strings.settings;
  const effects = s.effects;
  const worktrees = s.worktrees, alone = strings.agentsAlone;
  // Every setting an agent reads has its page's words: a new one fails to compile until it has them.
  const parts: Record<Exclude<RequestableSetting, ExperimentalSetting>, readonly string[]> = {
    asyncQuestions: [effects.asyncQuestions],
    shortAnswers: [effects.shortAnswers, s.shortAnswersHint],
    toolSummaries: [effects.toolSummaries, s.toolSummariesHint],
    titleModel: [s.titleModelHint],
    conversationStorage: CONVERSATION_STORAGE.map(kept => `${s.storage.choices[kept]}: ${s.storage.effects[kept]}`),
    storageCleanup: [worktrees.cleanupHint, worktrees.keepWhenHint, worktrees.idleDaysHint, worktrees.scratchFoldersHint, worktrees.scratchDaysHint, worktrees.scratchKeepHint],
    worktreeStorage: [`${worktrees.storageProject}: ${worktrees.storageProjectHint} .boite/worktrees`, `${worktrees.storageShared}: ${worktrees.storageSharedHint}`, worktrees.storageNewOnly],
    focusGuard: [effects.focusGuard],
    muteAgents: [effects.muteAgents],
    agentCpuCapPercent: [s.agentCpuCapHint],
    agentMemoryBudgetPercent: [s.agentMemoryBudgetHint],
    threadMemoryCapMb: [s.threadMemoryCapHint],
    memoryReserveMb: [s.memoryReserveHint],
    memoryProtection: [effects.memoryProtection, s.memoryProtectionHint],
    reapOrphans: [effects.reapOrphans, s.reapOrphansHint],
    autoUpdateHarnesses: [effects.harnessAutoUpdate, strings.harnessUpdates.autoHint],
    autoInstallUpdates: [effects.appAutoInstall, strings.appUpdate.autoInstallHint],
    listenOnLan: [effects.listenOnLan, s.listenOnLanHint],
    publicUrl: [strings.phone.publicUrlHint],
    browserOrigins: [strings.machines.browserOriginsHint],
    warmProcessMinutes: [s.warmProcessMinutesHint],
    autoCompact: [effects.autoCompact, s.autoCompactHint],
    backgroundCompaction: [effects.backgroundCompaction, s.backgroundCompactionHint],
    compactionByType: [s.compactionInheritanceHint],
    compactionSummary: [s.compactionSummaryHint],
    autoResumeLimitedThreads: [effects.autoResume, strings.quotas.autoResumeHint],
    cacheKeepalive: [effects.cacheKeepalive, s.cacheKeepaliveHint],
    groupThreads: [strings.machines.groupThreadsHint],
    groupBots: [strings.machines.groupBotsHint],
    groupBuilds: [strings.machines.groupBuildsHint],
    discordPresence: [strings.presence.effect, strings.presence.hint],
    agentBotCreation: [`${alone.bots}: ${alone.botsEffect}`],
    coordinationReach: COORDINATION_REACH.map(step => `${alone.steps[step]}: ${alone.effects[step]}`),
  };
  const text = parts[key as keyof typeof parts];
  return text === undefined || text.length === 0 ? null : sentences(text);
}

/** Parts read as sentences: the muted line under a switch has no final stop, the hint after it does. */
function sentences(parts: readonly string[]): string {
  return parts.map(part => (/[.!?:]$/.test(part.trim()) ? part.trim() : `${part.trim()}.`)).join(' ');
}

/** A value as the card shows it: `60 %`, `On`, `512 MB`, `In D:/worktrees`. */
export function settingValueText(key: RequestableKey, value: unknown, providers: readonly ProviderSummary[] = []): string {
  const words = strings.settingRequest;
  if (value === null || value === undefined) return words.none;
  if (typeof value === 'boolean') return value ? words.on : words.off;
  if (typeof value === 'number') {
    const zero = (words.zero as Record<string, string>)[key];
    if (value === 0 && zero !== undefined) return zero;
    const unit = UNITS[key];
    return new Intl.NumberFormat(formatLocale(), unit ? { style: 'unit', unit: unit.unit, unitDisplay: unit.display } : {}).format(value);
  }
  if (key === 'coordinationReach' && typeof value === 'string' && value in strings.agentsAlone.steps) return strings.agentsAlone.steps[value as keyof typeof strings.agentsAlone.steps];
  if (key === 'conversationStorage' && typeof value === 'string' && value in strings.settings.storage.choices) return strings.settings.storage.choices[value as ConversationStorage];
  if (key === 'agentBotCreation' && typeof value === 'string' && value in strings.agentsAlone.values) return strings.agentsAlone.values[value as keyof typeof strings.agentsAlone.values];
  if (typeof value === 'string') return value;
  if (Array.isArray(value)) return value.length === 0 ? words.none : value.map(String).join(', ');
  const object = value as Record<string, unknown>;
  // Of an older card about the files of agents.
  if (replaced(key) !== undefined && typeof object.mode === 'string') return (words.olderModes as Record<string, string>)[object.mode] ?? object.mode;
  if (key === 'worktreeStorage') {
    const directory = typeof object.directory === 'string' ? object.directory : null;
    return object.mode === 'shared' && directory !== null ? fill(words.worktreeShared, { dir: directory }) : words.worktreeProject;
  }
  if (key === 'storageCleanup') {
    const cleanup = storageCleanupOf({ storageCleanup: object as Partial<StorageCleanup> as StorageCleanup });
    const worktrees = strings.settings.worktrees;
    return fill(words.cleanupSummary, {
      keep: cleanup.worktreeKeepWhen === 'any-local-files' ? worktrees.keepAnyFile : worktrees.keepUncommitted,
      idle: cleanup.worktreeIdleDays === 0 ? words.cleanupIdleNever : fill(words.cleanupIdleAfter, { days: String(cleanup.worktreeIdleDays) }),
      folders: cleanup.scratchFolders.length === 0 ? words.none : cleanup.scratchFolders.join(', '),
      scratch: String(cleanup.scratchAfterDays),
    });
  }
  if (key === 'titleModel' && typeof object.model === 'string') {
    const provider = providers.find((entry) => entry.id === object.providerId);
    return provider ? `${provider.name} · ${object.model}` : object.model;
  }
  if (key === 'autoCompact') {
    const size = typeof object.tokens === 'number' ? fill(words.compactAt, { tokens: formatTokens(object.tokens) }) : words.compactAny;
    const names: Record<AutoCompactMoment, string> = {
      'turn-end': strings.settings.autoCompactTurnEnd,
      background: strings.settings.autoCompactBackground,
      'cache-expiry': strings.settings.autoCompactCacheExpiry,
    };
    const moments = Array.isArray(object.moments) ? (object.moments as AutoCompactMoment[]).map((moment) => names[moment] ?? moment) : [];
    return [size, ...moments].join(' · ');
  }
  return JSON.stringify(value);
}

export function settingsPageLabel(page: SettingsTab): string {
  const tabs = strings.settings.tabs;
  const labels: Record<SettingsTab, string> = {
    home: tabs.home,
    general: tabs.general,
    appearance: tabs.appearance,
    keyboard: tabs.keyboard,
    voice: strings.speech.heading,
    accounts: tabs.accounts,
    browser: tabs.browser,
    plugins: tabs.plugins,
    mcp: strings.mcp.heading,
    brain: strings.brain.heading,
    usage: tabs.usage,
    limits: strings.usage.limits,
    'task-manager': strings.taskManager.title,
    resources: tabs.resources,
    machines: tabs.machines,
    advanced: tabs.advanced,
    diagnostics: tabs.diagnostics,
    experiments: tabs.experiments,
  };
  return labels[page];
}

/** A card's name on its page, when the app names it; a provider's card by the provider's name. */
export function settingsSectionLabel(section: string, providers: readonly ProviderSummary[] = []): string | null {
  if (section.startsWith('provider-')) return providers.find((provider) => provider.id === section.slice('provider-'.length))?.name ?? null;
  if (isExperimentId(section)) return experimentCopy()[section]?.title ?? null;
  const settings = strings.settings;
  const labels: Record<string, string> = {
    'thread-list': settings.threadList,
    conversations: settings.inConversation,
    notifications: settings.notificationsHeading,
    archived: settings.archived.heading,
    'conversation-storage': settings.storage.heading,
    worktrees: settings.worktrees.heading,
    app: settings.app,
    privacy: strings.telemetry.heading,
    'discord-presence': strings.presence.title,
    theme: settings.display,
    reading: settings.reading,
    workspace: settings.workspace,
    buttons: strings.controls.heading,
    'brain-folder': strings.brain.folder,
    hooks: strings.hooks.heading,
    quiet: strings.protection.quiet,
    limits: strings.protection.limits,
    tasks: strings.protection.tasks,
    'limit-resume': strings.quotas.autoResume,
    'agents-alone': strings.agentsAlone.heading,
    'agent-replies': strings.settings.agentReplies,
    machines: strings.machines.heading,
    updates: strings.appUpdate.updates,
    'agent-updates': strings.harnessUpdates.heading,
    phone: strings.phone.heading,
    execution: settings.execution,
    origins: strings.machines.browserOrigins,
    'auto-compact': settings.autoCompact,
    'background-compaction': settings.backgroundCompaction,
    'cache-keepalive': settings.cacheKeepalive,
  };
  return labels[section] ?? null;
}

/** Whether Settings draws the page or card a request names. */
export function settingsReachable({ page, section }: ReturnType<typeof settingPlace>, client: { owner: boolean; phone: boolean }): boolean {
  return settingsDestination(page, section, client);
}

/** The current Settings location of a card that may name an older route. */
export function settingPlace(asked: SettingAsk): { page: SettingsTab; section: SettingAsk['section'] } {
  const key = asked.kind === 'change' ? settingExperimentKey(asked.key) : null;
  const { page, section } = key === null ? asked : REQUESTABLE_SETTINGS[key];
  return { page: movedTo(page, section) ?? page, section };
}

/** `Resources › Limits`, the trail under a card. */
export function settingPlaceText(asked: SettingAsk, providers: readonly ProviderSummary[] = []): string {
  const setting = settingPlace(asked);
  const section = setting.section === null ? null : settingsSectionLabel(setting.section, providers);
  return [settingsPageLabel(setting.page), section].filter((part): part is string => part !== null).join(' › ');
}
