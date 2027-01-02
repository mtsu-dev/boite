<script lang="ts">
  import EmptyState from './EmptyState.svelte';
  import SearchField from './SearchField.svelte';
  import { desktopShell } from '../lib/shell-platform';
  import { keepScreenOn } from '../lib/keep-screen-on.svelte';
  import { hasMaterialChoice, supportedGlass } from '../lib/glass';
  import { archivedMachine } from '../lib/archived-view.svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { tick } from 'svelte';
  import MobileSettings from './MobileSettings.svelte';
  import BrainPage from './BrainPage.svelte';
  import SettingsPageHeader from './SettingsPageHeader.svelte';
  import PolicyLock from './PolicyLock.svelte';
  import { ChevronDown, ChevronLeft, ChevronRight } from '@lucide/svelte';
  import { SETTINGS_ICONS, SETTINGS_ICON_SIZE, SETTINGS_ICON_STROKE } from '../lib/settings-icons';
  import KeyboardPage from './KeyboardPage.svelte';
  import LimitsPage from './LimitsPage.svelte';
  import McpPage from './McpPage.svelte';
  import PluginsPage from './PluginsPage.svelte';
  import { COMMAND_GROUPS } from '../lib/keybindings';
  import { experimentOn, experimentsListed, experimentsShown } from '../lib/experiments.svelte';
  import { experimentCopy } from '../lib/experiment-copy';
  import { fill, strings } from '../lib/strings';
  import type { SettingsTab, Store } from '../lib/store.svelte';
  import AccountsPage from './AccountsPage.svelte';
  import BrowserPage from './BrowserPage.svelte';
  import AdvancedSettings from './AdvancedSettings.svelte';
  import AppearancePage from './AppearancePage.svelte';
  import ExperimentsPage from './ExperimentsPage.svelte';
  import DiagnosticsPage from './DiagnosticsPage.svelte';
  import GeneralSettings from './GeneralSettings.svelte';
  import PolicyBanner from './PolicyBanner.svelte';
  import MachinesPage from './MachinesPage.svelte';
  import ResourcesPage from './ResourcesPage.svelte';
  import TaskManagerLoader from './TaskManagerLoader.svelte';
  import SettingsHome from './SettingsHome.svelte';
  import UsagePage from './UsagePage.svelte';
  import VoiceSettings from './VoiceSettings.svelte';
  import { providerGroups } from '../lib/provider-family';
  import { GATEWAY_SECTION } from '../lib/provider-setup';
  import { isThisPC, listedName, machineName, workspace } from '../lib/workspace.svelte';
  import { insideTauri } from '../lib/endpoint';
  import SettingsMachineBar from './SettingsMachineBar.svelte';
  import Menu from './Menu.svelte';
  import MachineIcon from './MachineIcon.svelte';
  import { untrack } from 'svelte';
  import { focusSettingsControl, revealSettingsCard } from '../lib/settings-flash';
  import { desktopPage, desktopSettings, familyOf, machinePage, movedTo, navOf, ownerOnly, pageScopeOf, phonePage, SETTINGS_FAMILIES } from '../lib/settings-tabs';
  import { PageScope, providePageScope, scopeWords } from '../lib/page-scope.svelte';
  import { titleSlot } from '../lib/title-slot.svelte';
  import { moreBelow } from '../lib/scroll-cue';

  let { store, onopenthread }: { store: Store; onopenthread?: () => void } = $props();

  /**
   * The pages that change one machine (`machinePage`) take it from the bar
   * above them; the others are this window's (appearance), the whole group's (machines) or
   * pick their own (usage, which also reads every machine).
   */
  /** Machines this window controls, and the window's own whatever its role there. */
  let choices = $derived(workspace.machines.filter((machine) => machine.store === store || machine.store === pinned || (machine.store.connection === 'ready' && machine.store.owner)));
  /** The machine an archive request picked: it stays in the bar while its archive is read, even once it drops. */
  let pinned = $state<Store | null>(null);
  let picked = $state<string | null>(null);
  /**
   * Until one is picked, a page shows the machine this window runs on, not the
   * one of the open thread: Settings opened from a thread of a server still
   * changes this PC first. A phone or a browser, which is no machine, opens on
   * the machine it booted on.
   */
  let chosen = $derived(choices.find((machine) => machine.id === picked)
    ?? choices.find(isThisPC)
    ?? choices.find((machine) => machine.store === workspace.primary)
    ?? choices.find((machine) => machine.store === store));
  /** The page shown: the route's own, or Home where this window may not open it. */
  let tab = $derived(desktopPage(store.settingsTab, store.owner));
  let target = $derived(machinePage(tab) ? chosen?.store ?? store : store);
  /** A shortcut from something of the open thread's machine (a project's worktrees, an agent's request, a limit alert) opens on that machine. */
  $effect(() => {
    if (store.settingsHere === 0) return;
    untrack(() => { picked = choices.find((machine) => machine.store === store)?.id ?? picked; });
  });
  /** A plugin card's Preview reads the repository on the card's machine, where the agent that asked runs. */
  $effect(() => {
    if (!store.pluginSource) return;
    untrack(() => { picked = choices.find((machine) => machine.store === store)?.id ?? picked; });
  });
  /** The archive opened from a project or a list of another machine shows that machine's (lib/archived-view.svelte.ts). */
  $effect(() => {
    const machine = archivedMachine.store;
    if (!machine) return;
    untrack(() => {
      archivedMachine.store = null;
      // A request another page overtook, picked while Settings loaded, moves no machine.
      if (store.page !== 'settings' || store.settingsTab !== 'general' || store.settingsSection?.id !== 'archived') return;
      // From the machines, not the bar: one that dropped while Settings loaded is pinned back into it.
      const choice = workspace.machines.find((entry) => entry.store === machine);
      if (!choice) return;
      picked = choice.id;
      pinned = choice.store === store ? null : choice.store;
    });
  });
  /** Leaving General or picking another machine lets the pinned one go: away, it leaves the bar. */
  $effect(() => {
    if (pinned && (store.page !== 'settings' || store.settingsTab !== 'general' || chosen?.store !== pinned)) untrack(() => { pinned = null; });
  });
  /** The bar when there is a machine to pick or a default machine to speak of. */
  let bar = $derived(machinePage(tab) && chosen !== undefined && (choices.length > 1 || chosen.store.group?.settingsHome !== undefined));
  /** The policy banner stands above the page, so the panel scrolls both on one column, as under the bar. */
  let banner = $derived(target.policy?.present === true && target.policy.problems.length > 0);
  /**
   * A page reads the card it was asked to show off its own machine's layout:
   * on another machine than the window's, that layout follows the window's.
   */
  $effect(() => {
    const machine = target, tab = store.settingsTab, section = store.settingsSection;
    if (machine === store) return;
    untrack(() => { machine.settingsTab = tab; machine.settingsSection = section; });
  });
  /** A card that moved (Workspace to General, Windows and sound to General): a link to its old page lands on its new one. */
  $effect(() => {
    const section = store.settingsSection;
    const page = section && movedTo(store.settingsTab, section.id);
    if (page && section) untrack(() => store.showSettings(page, section.id, { flash: section.flash === true, ...(section.project ? { project: section.project } : {}) }));
  });
  const narrow = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');
  const inShell = desktopShell();
  const HomeIcon = SETTINGS_ICONS.home;

  /** A page as the nav names it. */
  type Tab = { id: SettingsTab; label: string };
  /** One place the search can land: a page, or a card on it. `also`: everyday words that find it, never shown. */
  type SettingsEntry = { tab: SettingsTab; section: string | null; label: string; trail: string; family: string; also?: string };

  // Derived, not built once: the nav is written in the language the app is
  // speaking, and the language changes without a reload. Each entry wears its
  // icon (`SETTINGS_ICONS`), so the list scans by shape as well as by word.
  let all = $derived<Tab[]>([
    { id: 'general', label: strings.settings.tabs.general },
    { id: 'appearance', label: strings.settings.tabs.appearance },
    { id: 'keyboard', label: strings.settings.tabs.keyboard },
    { id: 'voice', label: strings.speech.heading },
    { id: 'accounts', label: strings.settings.tabs.accounts },
    { id: 'plugins', label: strings.settings.tabs.plugins },
    { id: 'mcp', label: strings.mcp.heading },
    { id: 'browser', label: strings.settings.tabs.browser },
    { id: 'brain', label: strings.brain.heading },
    { id: 'usage', label: strings.settings.tabs.usage },
    { id: 'limits', label: strings.usage.limits },
    { id: 'task-manager', label: strings.taskManager.title },
    { id: 'resources', label: strings.settings.tabs.resources },
    { id: 'machines', label: strings.settings.tabs.machines },
    { id: 'advanced', label: strings.settings.tabs.advanced },
    { id: 'diagnostics', label: strings.settings.tabs.diagnostics },
    { id: 'experiments', label: strings.settings.tabs.experiments }
  ]);

  let providerList = $derived(providerGroups(store.providers, store.shownAccounts()));

  let children: Partial<Record<SettingsTab, { id: string; label: string; also?: string }[]>> = $derived({
    general: [
      { id: 'thread-list', label: strings.settings.threadList },
      { id: 'conversations', label: strings.settings.inConversation },
      { id: 'notifications', label: strings.settings.notificationsHeading },
      ...(store.owner ? [{ id: 'agent-replies', label: strings.settings.agentReplies }] : []),
      ...(store.owner ? [{ id: 'quiet', label: strings.protection.quiet }] : []),
      ...(store.owner ? [{ id: 'agents-alone', label: strings.agentsAlone.heading }] : []),
      { id: 'workspace', label: strings.settings.workspace },
      { id: 'archived', label: strings.settings.archived.heading },
      ...(store.owner && target.settings?.conversationStorage !== undefined ? [{ id: 'conversation-storage', label: strings.settings.storage.heading }] : []),
      ...(store.owner ? [{ id: 'thread-retention', label: strings.settings.deleted.heading }] : []),
      ...(store.owner ? [{ id: 'worktrees', label: strings.settings.worktrees.heading }] : []),
      { id: 'app', label: strings.settings.app },
      ...(store.owner ? [{ id: 'discord-presence', label: strings.presence.title }] : []),
      ...(store.owner ? [{ id: 'privacy', label: strings.telemetry.heading, also: strings.settings.searchWords.privacy }] : []),
      ...(target.policy?.present ? [{ id: 'policy', label: strings.policy.heading }] : [])
    ],
    // The buttons' card is a desktop's (AppearancePage.svelte): a phone's search does not lead to it.
    appearance: [{ id: 'theme', label: strings.settings.display }, { id: 'reading', label: strings.settings.reading }, ...(desktopSettings(narrow.current) ? [{ id: 'buttons', label: strings.controls.heading }] : [])],
    keyboard: [
      ...COMMAND_GROUPS.map((group) => ({ id: `keys-${group.id}`, label: strings.keyboard.groups[group.id] })),
      { id: 'keybinding-file', label: strings.keyboard.file }
    ],
    brain: [{ id: 'brain-folder', label: strings.brain.folder }, { id: 'hooks', label: strings.hooks.heading }],
    // The page's order: connected providers first, then the ones still to add.
    accounts: [
      ...[...providerList.connected, ...providerList.rest, ...providerList.off].map((row) => ({ id: `provider-${row.id}`, label: row.name })),
      ...(store.owner ? [{ id: GATEWAY_SECTION, label: strings.subscriptionProxy.heading }] : []),
      { id: 'agent-updates', label: strings.harnessUpdates.heading },
      { id: 'secrets', label: strings.secrets.heading }
    ],
    browser: [{ id: 'browser-profiles', label: strings.browserProfiles.card }],
    usage: [
      { id: 'usage-overview', label: strings.usage.overview },
      { id: 'usage-chart', label: strings.usage.chart },
      { id: 'usage-threads', label: strings.usage.threads },
      { id: 'usage-projects', label: strings.usage.projects },
      { id: 'usage-breakdown', label: strings.usage.breakdown }
    ],
    limits: [{ id: 'limit-resume', label: strings.quotas.autoResume }],
    resources: [
      { id: 'limits', label: strings.protection.limits },
      { id: 'tasks', label: strings.protection.tasks }
    ],
    machines: [
      { id: 'updates', label: strings.appUpdate.updates },
      { id: 'machines', label: strings.machines.heading },
      ...(store.owner ? [{ id: 'windows', label: strings.windows.settings.allowedHeading }, { id: 'window-exclusions', label: strings.windows.settings.exclusionsHeading }] : [])
    ],
    advanced: [
      ...(store.owner ? [
        { id: 'execution', label: strings.settings.execution }, { id: 'cache-keepalive', label: strings.settings.cacheKeepalive },
        { id: 'auto-compact', label: strings.settings.autoCompact }, { id: 'background-compaction', label: strings.settings.backgroundCompaction },
        { id: 'phone', label: strings.phone.heading }, { id: 'origins', label: strings.machines.browserOrigins }
      ] : []),
      ...(desktopSettings(narrow.current) ? [{ id: 'details', label: strings.settings.terminalAndScrollbars }] : []),
      { id: 'core', label: strings.settings.core }
    ],
    experiments: experimentsListed().map((id) => ({ id, label: experimentCopy()[id]?.title ?? id })),
    diagnostics: [
      { id: 'diagnostics-status', label: strings.diagnostics.status },
      { id: 'diagnostics-problems', label: strings.diagnostics.problems },
      { id: 'diagnostics-log', label: strings.diagnostics.log },
      { id: 'diagnostics-agents', label: strings.diagnostics.agentAccess }
    ]
  });

  // Experiments is a page only where the primary machine's build runs them: a Release has none, in the nav or in the search.
  let tabs = $derived(all.filter((tab) => (store.owner || !ownerOnly(tab.id)) && (tab.id !== 'experiments' || experimentsShown())));
  /**
   * The nav's families (`SETTINGS_FAMILIES`), the same list a phone and
   * Home's tiles show, each page a peer inside its family (`navOf`): two
   * levels, the nav and the page, nothing between. A family this window has
   * no page of is left out.
   */
  let families = $derived(SETTINGS_FAMILIES
    .map((family) => ({ id: family.id, label: strings.settings.families[family.id], pages: navOf(family.id, store.owner).flatMap((id) => tabs.filter((entry) => entry.id === id)) }))
    .filter((family) => family.pages.length > 0));

  /** One title per screen, at the top of its card: the page's own name, as the nav lists it. */
  let title = $derived(tab === 'home' ? strings.settings.tabs.home : tabs.find((entry) => entry.id === tab)?.label ?? '');
  let scopePicks = $derived(bar && choices.length > 1 && chosen !== undefined);
  /**
   * Where the page's settings apply, said once under the title, for most of
   * its cards ("Saved on this device", "Agent settings apply on studio", the
   * name the picker where there are several); a card that differs says its
   * own at its head, the first machine one then holding the picker.
   */
  const scopes = providePageScope(new PageScope(() => pageScopeOf(tab), () => (scopePicks ? scopePicker : undefined)));
  let scopeKind = $derived(scopes.line ?? (scopePicks && !scopes.hasMachineCard ? 'machine' : null));
  let scopeTemplate = $derived(scopeWords(tab));
  let scope = $derived.by((): string | null => {
    if (scopeKind === 'device') return strings.settings.scopeDevice;
    if (scopeKind !== 'machine') return null;
    const machine = workspace.machines.find((m) => m.store === target);
    return machine ? fill(scopeTemplate, { machine: machineName(machine) }) : null;
  });

  /**
   * On a desktop the card carries the screen's one title, a step over the
   * cards' own, as a phone's screen does; the bar above stays empty but for a
   * page's buttons (UsagePage.svelte). The list's head leads back to the
   * threads, as the bots column's does (SideHead.svelte); the rail's gear
   * and the nav's first entry open Settings' home: no extra Back button.
   */
  $effect(() => {
    if (!desktopSettings(narrow.current)) return;
    titleSlot.current = blank;
    return () => { if (titleSlot.current === blank) titleSlot.current = null; };
  });

  // The material row shows only where the shell offers a choice (AppearancePage.svelte): the search finds it there alone.
  let materialChoice = $state(false);
  $effect(() => {
    let live = true;
    void supportedGlass().then((supported) => { if (live) materialChoice = hasMaterialChoice(supported); });
    return () => { live = false; };
  });

  /**
   * Single settings the search also finds, each with the card it sits on:
   * people look for "network" or "accent", not for the card's title. A fourth
   * part is what else finds it: its choices, and the everyday words for it.
   */
  let settingsWords = $derived<[SettingsTab, string | null, string, string?][]>([
    ['general', 'thread-list', strings.settings.groupWorkingThreads],
    ['general', 'thread-list', strings.settings.groupOtherProjects],
    ['general', 'notifications', strings.settings.notifications],
    ['general', 'agent-replies', strings.settings.asyncQuestions],
    ['general', 'agent-replies', strings.settings.toolSummaries],
    ['general', 'agent-replies', strings.settings.promptSuggestions],
    ['general', 'agent-replies', strings.settings.titleModel],
    ['general', 'conversations', strings.features.chatArtifacts.title],
    ...(inShell ? [['general', 'conversations', strings.features.openChatLinks.title] as [SettingsTab, string, string]] : []),
    ['general', 'conversations', strings.features.previewComments.title],
    ['browser', 'browser-profiles', strings.browserProfiles.heading],
    ...(store.owner ? [['machines', 'window-exclusions', strings.windows.settings.addLabel]] as [SettingsTab, string, string][] : []),
    ...(store.owner && target.settings?.conversationStorage !== undefined ? [['general', 'conversation-storage', strings.settings.storage.keep]] as [SettingsTab, string, string][] : []),
    // The switch lives in the shell's own card: a browser has no tray.
    ...(inShell ? [['general', 'app', strings.settings.closeToTray] as [SettingsTab, string, string]] : []),
    ...(inShell ? [['general', 'app', strings.settings.launchAtLogin] as [SettingsTab, string, string]] : []),
    ['general', 'app', strings.onboarding.label],
    ['appearance', 'theme', strings.settings.theme, `${strings.settings.themeSystem} ${strings.settings.themeDark} ${strings.settings.themeLight} ${strings.settings.themeGrain} ${strings.settings.searchWords.theme}`],
    ['appearance', 'theme', strings.settings.colors.title],
    ['appearance', 'theme', strings.settings.chatWidth],
    ['appearance', 'theme', strings.settings.accent],
    ...(materialChoice ? [['appearance', 'theme', strings.settings.material] as [SettingsTab, string, string]] : []),
    ['appearance', 'theme', strings.settings.language],
    ['appearance', 'theme', strings.settings.clock],
    ['appearance', 'theme', strings.features.whip.title],
    ...(experimentOn('draft-backdrop') ? [['appearance', 'theme', strings.settings.backdrop] as [SettingsTab, string, string]] : []),
    ['advanced', 'details', strings.features.edgeScrollbars.title],
    ['advanced', 'details', strings.settings.terminalCursor],
    ['appearance', 'reading', strings.settings.font],
    ['appearance', 'reading', strings.settings.monoFont],
    ...(inShell ? [['appearance', 'reading', strings.settings.zoom] as [SettingsTab, string, string]] : []),
    ['general', 'workspace', strings.settings.startIn],
    ['general', 'workspace', strings.settings.panelStart],
    ['general', 'conversations', strings.settings.groupChanges],
    ['general', 'conversations', strings.settings.expandDiffs],
    ['general', 'conversations', strings.settings.typingCorrection],
    ['general', 'conversations', strings.settings.coldResume],
    ...(keepScreenOn.available ? [['general', 'conversations', strings.settings.keepScreenOn] as [SettingsTab, string, string]] : []),
    ['general', 'app', strings.settings.terminalGpu],
    // The buttons people most often look for by name, the ones the old developer switch hid.
    ['appearance', 'buttons', strings.terminal.title],
    ['appearance', 'buttons', strings.rightPanel.trace],
    ['machines', 'updates', strings.appUpdate.heading],
    ['machines', 'updates', strings.appUpdate.channel],
    ['accounts', 'agent-updates', strings.harnessUpdates.auto],
    ['accounts', 'agent-updates', strings.harnessUpdates.heading],
    ['machines', 'updates', strings.serverUpdate.updates],
    ['general', 'quiet', strings.settings.focusGuard],
    ['general', 'quiet', strings.settings.muteAgents],
    ['general', 'agents-alone', strings.agentsAlone.reach],
    ['general', 'agents-alone', strings.agentsAlone.bots],
    ...(store.core?.features?.resumeAfterAbsence ? [['general', 'agents-alone', strings.agentsAlone.outage] as [SettingsTab, string, string]] : []),
    ['general', 'discord-presence', strings.presence.show],
    ['general', 'discord-presence', strings.presence.showProjects],
    ['resources', 'limits', strings.settings.memoryProtection],
    ['resources', 'tasks', strings.settings.reapOrphans],
    ['resources', 'tasks', strings.settings.keepAwake],
    ['advanced', 'phone', strings.settings.listenOnLan],
    // What the Machines page draws for this window: the group's controls for its owner, the main machine in a browser with a choice.
    ...(store.owner ? [['machines', 'machines', strings.group.addDevice], ['machines', 'machines', strings.machines.home]] as [SettingsTab, string, string][] : []),
    ['advanced', 'phone', strings.phone.publicUrl],
    ...(!insideTauri() && workspace.machines.length > 1 ? [['machines', 'machines', strings.machines.main]] as [SettingsTab, string, string][] : []),
    ['advanced', 'execution', strings.settings.warmProcessMinutes],
    ['voice', null, strings.speech.enabled, strings.settings.searchWords.voice],
    ['voice', null, strings.speech.microphone, strings.settings.searchWords.voice],
    ['limits', 'limit-resume', strings.quotas.autoResume],
    ['diagnostics', 'diagnostics-status', strings.diagnostics.export],
    ['diagnostics', 'diagnostics-status', strings.diagnostics.report],
    ['diagnostics', 'diagnostics-log', strings.diagnostics.search],
    ['accounts', 'secrets', strings.secrets.search]
  ]);

  /** Every page, every section the nav names and the settings above: what the nav's search looks through. */
  let entries = $derived<SettingsEntry[]>(tabs.flatMap((entry) => {
    const sections = children[entry.id] ?? [];
    const words = settingsWords.filter(([tab, section]) => tab === entry.id && (section === null || sections.some((child) => child.id === section)));
    // "agents" finds Providers and Limits: a family's name is searched, never shown in a result.
    const home = familyOf(entry.id);
    const family = home ? strings.settings.families[home] : '';
    return [
      { tab: entry.id, section: null, label: entry.label, trail: '', family },
      ...sections.map((child) => ({ tab: entry.id, section: child.id, label: child.label, trail: entry.label, family, also: child.also })),
      ...words.map(([, section, label, also]) => ({
        tab: entry.id,
        section,
        label,
        trail: [entry.label, sections.find((child) => child.id === section)?.label].filter(Boolean).join(' · '),
        family,
        also
      }))
    ];
  // A word that repeats its section's own name ("Updates" under Updates) is one result, not two: two of one key broke the list.
  }).filter((entry, index, all) => all.findIndex((other) => other.tab === entry.tab && other.section === entry.section && other.label === entry.label) === index));

  const motion = (): ScrollBehavior => (window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth');

  /**
   * The search heads the nav, Home included: while it holds words, the card
   * lists what they find in place of the page; a result, a tile or a nav entry
   * opens its page and empties it.
   */
  let query = $state('');
  let field = $state<HTMLInputElement>();
  /** The result Enter opens: the arrows move it, a new query puts it back on top. */
  let active = $state(0);
  /** "Clavier" finds "clavier", "Récents" finds "recents": case and accents never decide a match. */
  const fold = (text: string): string => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
  /** A phone finds only what it can open: a desktop page it lacks (Keyboard, Plugins) would land on Home. */
  let reachable = $derived(desktopSettings(narrow.current) ? entries : entries.filter((entry) => phonePage(entry.tab, entry.section, store.owner) !== 'home'));
  let results = $derived.by(() => {
    const words = fold(query).split(/\s+/).filter(Boolean);
    if (words.length === 0) return [];
    return reachable.filter((entry) => {
      const text = fold(`${entry.label} ${entry.trail} ${entry.family} ${entry.also ?? ''}`);
      // Every match is listed: the page scrolls, and a cap would hide whole pages' worth.
      return words.every((word) => text.includes(word));
    });
  });
  let searching = $derived(query.trim() !== '');

  /** The card whose first control takes the keyboard once its page shows: a setting found by Enter. */
  let focusFound: string | null = null;
  /** A found setting opens its page at the card that holds it, lit up, as a link from a conversation does. */
  function open(entry: SettingsEntry, keyboard = false) {
    query = '';
    focusFound = keyboard ? entry.section : null;
    store.showSettings(entry.tab, entry.section, { flash: entry.section !== null });
  }

  function go(page: SettingsTab) {
    query = '';
    store.showSettings(page);
  }

  // The gear opens Settings to be searched: the keyboard lands in the field. A
  // touch screen would answer with its keyboard over the page, so it waits for a tap.
  $effect(() => {
    if (untrack(() => store.settingsTab) === 'home' && window.matchMedia('(hover: hover) and (pointer: fine)').matches) field?.focus({ preventScroll: true });
  });

  function onkey(event: KeyboardEvent) {
    const picked = results[Math.min(active, results.length - 1)];
    if (event.key === 'Enter' && picked) {
      event.preventDefault();
      open(picked, true);
    } else if ((event.key === 'ArrowDown' || event.key === 'ArrowUp') && results.length > 0) {
      event.preventDefault();
      active = (Math.min(active, results.length - 1) + (event.key === 'ArrowDown' ? 1 : results.length - 1)) % results.length;
    } else if (event.key === 'Escape' && query) {
      event.preventDefault();
      event.stopPropagation();
      query = '';
    } else if (event.key === 'Escape' && !event.isComposing) {
      // Settings opens with the keyboard in this field: an empty one leaves, as Escape does elsewhere on the page (lib/app-keys.ts).
      event.preventDefault();
      event.stopPropagation();
      store.showChat();
      store.sidebarCollapsed = false;
    }
  }

  // A caller can name a card before this lazy settings subtree is mounted.
  // Effects run after its DOM is present, so the normal navigation path can
  // perform the first scroll without timing guesses in the caller.
  $effect(() => {
    const route = store.settingsTab, section = store.settingsSection;
    const id = tab === route ? section?.id : undefined;
    if (!id) return;
    void section?.request;
    let live = true;
    void tick().then(() => {
      if (!live) return;
      revealSettingsCard(id, section?.flash === true, motion());
      if (focusFound === id) { focusFound = null; focusSettingsControl(id); }
    });
    return () => { live = false; };
  });
</script>

{#snippet blank()}<span class="crumb" aria-hidden="true"></span>{/snippet}

<!-- A scope phrase with its machine as the picker, "Agent settings apply on [studio v]": it says where they apply and switches it. -->
{#snippet scopePicker(template: string)}
  {@const scopeWords = template.split('{machine}')}
  {#if chosen}
    {#if scopeWords[0]?.trim()}<span class="ui-label">{scopeWords[0].trim()}</span>{/if}
    <Menu items={choices.map((entry) => ({ id: entry.id, label: listedName(entry), active: entry === chosen }))} label={strings.machines.pick} placement="bottom" variant="text" testid="settings-machine" onpick={(id) => { picked = id; }}>
      <MachineIcon icon={chosen.icon} os={chosen.store.core?.os} size={14} /><span class="pick-name ui-label">{listedName(chosen)}</span><ChevronDown size={13} aria-hidden="true" />
    </Menu>
    {#if scopeWords[1]?.trim()}<span class="ui-label">{scopeWords[1].trim()}</span>{/if}
  {/if}
{/snippet}
<!-- The search of Settings' home: it finds every page, card and single setting. The phone's home opens on the same field. -->
{#snippet searchField(phone: boolean)}
  <div class="search" class:phone data-testid="settings-home">
    <SearchField bind:input={field} bind:value={query} oninput={() => (active = 0)}
      placeholder={strings.settings.search} data-testid="settings-search" onkeydown={onkey} />
  </div>
{/snippet}
{#snippet searchResults()}
  {#if results.length === 0}
    <EmptyState compact line={strings.settings.searchEmpty} testid="settings-search-empty" />
  {:else}
    <div class="card flush results" data-testid="settings-search-results">
      {#each results as entry, index (`${entry.tab}:${entry.section}:${entry.label}`)}
        <button type="button" class="ghost result" class:active={index === Math.min(active, results.length - 1)} data-testid="settings-search-result" onpointermove={() => (active = index)} onclick={() => open(entry)}>
          <span class="label ui-label">{entry.label}</span>
          {#if entry.trail}<span class="trail ui-label">{entry.trail}</span>{/if}
          <ChevronRight size={15} />
        </button>
      {/each}
    </div>
  {/if}
{/snippet}
<!-- Under a title whose scope line is the picker: only the bar's notes (follows, default machine). -->
{#snippet machineNotes()}
  {#if chosen}<SettingsMachineBar machine={chosen} />{/if}
{/snippet}

{#if !desktopSettings(narrow.current)}
  <MobileSettings {store} {target} pick={scopePicks ? scopePicker : undefined} notes={bar ? machineNotes : undefined} search={searchField} found={searching ? searchResults : undefined} {onopenthread} />
{:else}
<div class="settings" data-testid="settings">
  <nav aria-label={strings.settings.heading}>
    <!-- The list's head leads back to the threads, like the bots column's; the rail's gear opens Settings' home. -->
    <button type="button" class="ghost title" data-testid="settings-back" title={strings.settings.back} aria-label={strings.settings.back} onclick={() => { store.showChat(); store.sidebarCollapsed = false; }}>
      <ChevronLeft size={18} aria-hidden="true" /><span class="ui-label">{strings.settings.heading}</span>
    </button>
    {@render searchField(false)}
    <!-- Only the pages scroll: the way back and the search stay at the column's head in a short window. -->
    <div class="pages" {@attach moreBelow}>
    <!-- Home, the page Settings opens on: one tile per page (SettingsHome.svelte). -->
    <button type="button" class="ghost tab home" class:active={!searching && tab === 'home'} data-testid="settings-tab-home" aria-current={!searching && tab === 'home' ? 'page' : undefined} onclick={() => go('home')}>
      <HomeIcon size={SETTINGS_ICON_SIZE} strokeWidth={SETTINGS_ICON_STROKE} aria-hidden="true" />
      <span class="ui-label">{strings.settings.tabs.home}</span>
    </button>
    <!-- The pages under their family heads, as on a phone, every page a peer of its family. -->
    {#each families as family (family.id)}
      <div class="family" role="group" aria-label={family.label} data-testid="settings-family" data-family={family.id}>
        <p class="family-head" aria-hidden="true">{family.label}</p>
        {#each family.pages as page (page.id)}
          {@const here = !searching && tab === page.id}
          {@const Icon = SETTINGS_ICONS[page.id as keyof typeof SETTINGS_ICONS]}
          <button
            type="button"
            class="ghost tab"
            class:active={here}
            data-testid="settings-tab-{page.id}"
            aria-current={here ? 'page' : undefined}
            onclick={() => go(page.id)}
          >
            {#if Icon}<Icon size={SETTINGS_ICON_SIZE} strokeWidth={SETTINGS_ICON_STROKE} aria-hidden="true" />{/if}
            <span class="ui-label">{page.label}</span>
          </button>
        {/each}
      </div>
    {/each}
    </div>
  </nav>

  <!-- The panel is keyed on the tab, so switching tabs fades the new page in
       rather than swapping it in one frame. -->
  {#key tab}
    <section class="framed" data-corner-anchor="settings" {@attach moreBelow}>
      {#if searching}
        <div class="found">{@render searchResults()}</div>
      {:else}
        <header class="screen" data-testid="settings-crumb">
          <SettingsPageHeader {title} page={tab} {scope} {scopeTemplate} kind={scopeKind} picker={scopePicks ? scopePicker : undefined}
            actions={tab === 'voice' ? voicePolicy : undefined} />
          {#snippet voicePolicy()}<PolicyLock store={target} keys={['dictation']} />{/snippet}
        </header>
        {#if bar}{@render machineNotes()}{/if}
        {#key target}
        <PolicyBanner store={target} />
        {#if tab === 'home'}<SettingsHome {store} target={chosen?.store ?? store} {families} onopen={go} />{/if}
        {@render view(tab)}
        {/key}
      {/if}
    </section>
  {/key}
</div>
{/if}

{#snippet view(page: SettingsTab)}
      {#if page === 'brain'}
        <BrainPage store={target} />
      {:else if page === 'voice'}
        <VoiceSettings store={target} />
      {:else if page === 'general'}
        <GeneralSettings store={target} here={store} whole={picked !== null} />
      {:else if page === 'machines'}
        <MachinesPage {onopenthread} {store} showTitle={false} />
      {:else if page === 'advanced'}
        <AdvancedSettings store={target} />
      {:else if page === 'appearance'}
        <AppearancePage {store} />
      {:else if page === 'keyboard'}
        <KeyboardPage store={target} />
      {:else if page === 'accounts'}
        <AccountsPage store={target} />
      {:else if page === 'browser'}
        <BrowserPage />
      {:else if page === 'usage'}
        <UsagePage {store} showTitle={false} {onopenthread} />
      {:else if page === 'limits'}
        <LimitsPage store={target} showTitle={false} />
      {:else if page === 'task-manager'}
        <TaskManagerLoader {store} {onopenthread} />
      {:else if page === 'plugins'}
        <PluginsPage store={target} />
      {:else if page === 'mcp'}
        <McpPage store={target} />
      {:else if page === 'experiments'}
        <ExperimentsPage store={target} />
      {:else if page === 'diagnostics'}
        <DiagnosticsPage store={target} {onopenthread} />
      {:else if page === 'resources'}
        <ResourcesPage store={target} />
      {/if}
{/snippet}

<style>
  /* The panel scrolls title, bar and page together, on one column. */
  .framed { scrollbar-gutter: stable both-edges; }
  /* A card the page scrolls to lands below the pinned title, not under it. */
  .framed:has(> .screen) { scroll-padding-top: calc(var(--settings-title) * 1.2 + var(--space-3) * 2 + var(--space-4)); }
  .framed > :global(.machine-bar) { padding: 24px var(--settings-gutter) 0; }
  .framed > :global(.page) { height: auto; overflow: visible; padding-top: 20px; }
  .framed > :global(.policy-banner) { margin: 24px var(--settings-gutter) 0; }
  @media (min-width: 961px), (min-width: 721px) and (min-height: 501px), (min-width: 721px) and (pointer: fine) {
    .framed > :global(.machine-bar) { padding-inline: max(var(--settings-gutter), calc((100% - var(--settings-width)) / 2)); max-width: none; }
    .framed > :global(.policy-banner) { margin-inline: max(var(--settings-gutter), calc((100% - var(--settings-width)) / 2)); }
  }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .framed > :global(.machine-bar) { padding: 16px 16px 0; }
    .framed > :global(.page) { padding-top: 16px; }
    .framed > :global(.policy-banner) { margin: 16px 16px 0; }
  }
  .tab span { flex: 1; text-align: left; }
  .tab { gap: 10px; }
  .tab :global(svg) { flex: none; width: 16px; height: 16px; color: var(--color-subtle); transition: color var(--dur-2); }
  .tab.active :global(svg) { color: var(--color-accent); }
  /* A family: its head in the meta size over its entries, and a step of air between two families.
     Rows a list row tall: every page of the four families fits a 900 px window without scrolling. */
  .family { display: flex; flex-direction: column; gap: 1px; }
  .family + .family, .tab.home + .family { margin-top: var(--space-4); }
  .family-head { margin: 0; padding: 0 var(--space-3) var(--space-1); color: var(--color-subtle); font-size: var(--text-meta); font-weight: var(--weight-title); line-height: 1.3; }

  .search { flex: none; margin-bottom: var(--space-2); }
  .search.phone { width: auto; margin-bottom: var(--space-5); }
  /* What the search finds, in the page's column. */
  .found { padding: var(--space-8) max(var(--settings-gutter), calc((100% - var(--settings-width)) / 2)); }
  .results { display: grid; }
  .result {
    display: flex;
    min-width: 0;
    align-items: center;
    justify-content: flex-start;
    gap: var(--space-3);
    height: auto;
    min-height: var(--row);
    padding: var(--space-2) var(--space-4);
    border-radius: 0;
    color: var(--color-foreground);
    text-align: left;
  }
  /* The row Enter opens: a stronger fill than a hover, and the accent along its edge so it reads as chosen. */
  button.result.active { background: var(--color-active); box-shadow: inset 2px 0 0 var(--color-accent); }
  .result + .result { border-top: 1px solid var(--color-border); }
  /* A button keeps its text on one line: a long setting wraps here instead of running under its trail. */
  .result .label { flex: 0 1 auto; max-width: 60%; white-space: normal; overflow-wrap: anywhere; }
  .result .trail { flex: 1; min-width: 0; font-size: var(--text-sm); color: var(--color-muted-foreground); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .result :global(svg) { flex: none; color: var(--color-subtle); }
  /* A phone puts the page and section under the setting, at the row's full width, so each row cuts it at the same place. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .result { display: grid; grid-template-columns: minmax(0, 1fr) auto; column-gap: var(--space-3); row-gap: 2px; }
    .result .label { max-width: none; }
    .result .trail { grid-row: 2; grid-column: 1; }
    .result :global(svg) { grid-row: 1 / span 2; grid-column: 2; }
  }

  .framed > :global([data-testid='experiments-page'] > header) { display: none; }
  .framed > :global(.page > .quota-actions) { justify-content: flex-end; }

  /* The pages' list is a column of its own width, on the chrome: every page's name fits it,
     so it does not follow the thread list's, which a long title can pull to a third of the
     window. The page stands in the inset card beside it, as in the rest of the frame. */
  .settings {
    display: flex;
    flex: 1;
    gap: var(--frame-gap);
    min-height: 0;
    min-width: 0;
  }

  nav {
    width: var(--settings-nav);
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: 0 0 0 var(--frame-gap);
  }
  .pages { flex: 1; min-height: 0; display: flex; flex-direction: column; gap: 1px; padding-bottom: 12px; overflow-x: hidden; overflow-y: auto; }

  /* The thread list's head: same height, size and inset, so the switch reads as one column changing.
     It leads back to the threads (SideHead.svelte's back title), so it only lights under the pointer. */
  .title { flex: none; justify-content: flex-start; gap: 4px; height: 40px; margin: 14px 0 8px; padding: 0 10px 0 6px; font-size: var(--text-lg); font-weight: 600; letter-spacing: -0.015em; color: var(--color-subtle); }
  .title .ui-label { color: var(--color-foreground); }
  .title:hover:not(:disabled) { background: var(--color-hover); color: var(--color-foreground); }

  .crumb { flex: 1; min-width: 0; }
  /* The screen's one title, at the top of its card in the settings column, one step over a card's. */
  .screen { display: flex; flex-direction: column; align-items: flex-start; padding: var(--space-8) max(var(--settings-gutter), calc((100% - var(--settings-width)) / 2)) var(--space-3); }
  /* The title and its scope stay at the top while the page scrolls under them: the band above the title
     scrolls away, a step of it stays. Over the card's own fades, on its ground. */
  .screen { position: sticky; top: calc(var(--space-3) - var(--space-8)); z-index: 4; background: var(--color-background); }
  @supports (animation-timeline: scroll()) {
    .screen::after {
      content: '';
      position: absolute;
      inset: 100% 0 auto;
      height: var(--scroll-edge);
      background: linear-gradient(to bottom, var(--color-background), transparent);
      pointer-events: none;
      opacity: 0;
      animation: scroll-edge-in linear both;
      animation-timeline: scroll(nearest block);
      animation-range: 0 calc(var(--space-8) - var(--space-3));
    }
  }
  /* The first card's title follows the screen's title at the normal step, with no empty band between. */
  .screen ~ :global(.page) { padding-top: var(--space-1); }
  .screen ~ :global(.page > .card:first-child:has(> h2:first-child)),
  .screen ~ :global(.page > header:first-child + .card:has(> h2:first-child)) { margin-top: var(--card-head); }

  .tab {
    justify-content: flex-start;
    width: 100%;
    position: relative;
    min-height: var(--row);
    height: auto;
    padding: 5px 12px;
    white-space: normal;
    font-size: var(--text-head);
    line-height: 1.3;
    color: var(--color-muted-foreground);
  }
  /* The pages' list scrolls, so a ring drawn outside a row is cut at the window's edge: it is drawn inside. */
  .tab:focus-visible, .title:focus-visible { outline-offset: -2px; }
  /* The open page shows by its fill and its icon's accent, never by a bar on the row's side. */

  /* A full width row does not shrink under the finger, it fills one step more. */
  .tab:active:not(:disabled) {
    transform: none;
    background: color-mix(in srgb, var(--color-surface-3) 85%, var(--color-foreground));
  }

  .tab.active {
    background: var(--color-active);
    color: var(--color-foreground);
    font-weight: 500;
  }

  section {
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
    animation: fade var(--dur-2) var(--ease-out-quint) var(--motion-lead);
  }

  /* Up to the window's top, like the thread list (App.svelte's bar starts right of it). */
  @media (min-width: 961px), (min-width: 721px) and (min-height: 501px), (min-width: 721px) and (pointer: fine) {
    nav { margin-top: calc(-1 * var(--titlebar)); }
  }

  /* A narrow desktop window (a phone-sized browser gets MobileSettings) keeps the pages' list a
     column, narrower: every page stays in view under its family and named in full, wrapping where
     a name is long, and the list scrolls on its own rather than hiding most pages in a clipped row. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    nav { width: var(--settings-nav-narrow); padding: 0 4px; }
    .tab { gap: 8px; padding: 5px 8px; font-size: var(--text-sm); }
    .family-head { padding-inline: 8px; }
    .title { margin-top: 8px; }
  }
</style>
