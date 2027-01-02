<script lang="ts">
  import PresenceCard from './presence/PresenceCard.svelte';
  import TelemetrySettings from './TelemetrySettings.svelte';
  import { ArrowLeft, ChevronRight, Monitor } from '@lucide/svelte';
  import CardScope from './CardScope.svelte';
  import { SETTINGS_ICONS, SETTINGS_ICON_SIZE, SETTINGS_ICON_STROKE } from '../lib/settings-icons';
  import type { SettingsTab, Store } from '../lib/store.svelte';
  import { machineName, workspace } from '../lib/workspace.svelte';
  import { fill, strings } from '../lib/strings';
  import { mobileOverlay } from '../lib/mobile-history';
  import { openTour } from '../lib/onboarding.svelte';
  import { ScreenSlide } from '../lib/screen-slide.svelte';
  import AppearancePage from './AppearancePage.svelte';
  import AccountsPage from './AccountsPage.svelte';
  import BrowserPage from './BrowserPage.svelte';
  import AgentRepliesSettings from './AgentRepliesSettings.svelte';
  import ConversationSwitches from './ConversationSwitches.svelte';
  import ExperimentsPage from './ExperimentsPage.svelte';
  import DiagnosticsPage from './DiagnosticsPage.svelte';
  import LimitsPage from './LimitsPage.svelte';
  import ResourcesPage from './ResourcesPage.svelte';
  import QuietCard from './QuietCard.svelte';
  import AgentsAloneCard from './AgentsAloneCard.svelte';
  import TaskManagerLoader from './TaskManagerLoader.svelte';
  import MachinesPage from './MachinesPage.svelte';
  import PhoneSettings from './PhoneSettings.svelte';
  import UsagePage from './UsagePage.svelte';
  import VoiceSettings from './VoiceSettings.svelte';
  import BrainPage from './BrainPage.svelte';
  import McpPage from './McpPage.svelte';
  import PluginsPage from './PluginsPage.svelte';
  import ArchivedThreads from './ArchivedThreads.svelte';
  import DeletedThreads from './DeletedThreads.svelte';
  import ConversationStorageCard from './ConversationStorageCard.svelte';
  import WorktreesCard from './WorktreesCard.svelte';
  import CompactionSettings from './CompactionSettings.svelte';
  import SettingsPageHeader from './SettingsPageHeader.svelte';
  import SettingsSection from './SettingsSection.svelte';
  import CacheKeepaliveSettings from './CacheKeepaliveSettings.svelte';
  import PolicyBanner from './PolicyBanner.svelte';
  import PolicyLock from './PolicyLock.svelte';
  import PolicySettings from './PolicySettings.svelte';
  import { tick, type Snippet } from 'svelte';
  import { revealSettingsCard } from '../lib/settings-flash';
  import { phonePage } from '../lib/settings-tabs';
  import { experimentsShown } from '../lib/experiments.svelte';
  import { PageScope, providePageScope, scopeWords } from '../lib/page-scope.svelte';
  import { readTheme } from '../lib/theme';
  import { activeLocale } from '../lib/i18n.svelte';
  import { voice as voicePrefs } from '../lib/voice-prefs.svelte';

  /**
   * `target` is the machine the header's scope line picked, `store` this window's:
   * the pages of one machine show the target.
   */
  let { store, target = store, pick, notes, search, found, onopenthread }: {
    store: Store;
    target?: Store;
    /** The machine picker inside a scope phrase it is given ("Agent settings apply on [studio v]"), where several machines can be picked. */
    pick?: Snippet<[string]>;
    /** What that machine has to say under the header: the default one it follows. */
    notes?: Snippet;
    /** The desktop's settings search (`SettingsShell.svelte`), the home's first row. */
    search?: Snippet<[boolean]>;
    /** Its results while a query is typed: they take the families' place. */
    found?: Snippet;
    onopenthread?: () => void;
  } = $props();
  /**
   * Home lists the desktop's families (`SETTINGS_FAMILIES`) in the desktop's order
   * under the desktop's names, each page a phone has. General opens an index of its cards: the cards a phone
   * needs from the desktop's long pages, the archive or the keys, get a page
   * of their own, which a jump to the desktop's card (the palette, the project
   * menu) lands on too (`lib/settings-tabs.ts`). Notifications is this
   * phone's own screen, opened from General: it holds while the route that
   * showed it does.
   */
  let local = $state.raw<{ screen: 'phone'; tab: SettingsTab; section: unknown } | null>(null);
  const openLocal = (screen: 'phone') => { local = { screen, tab: store.settingsTab, section: store.settingsSection }; };
  let routed = $derived(phonePage(store.settingsTab, store.settingsSection?.id, store.owner));
  let page = $derived(local && local.tab === store.settingsTab && local.section === store.settingsSection ? local.screen : routed);
  const UNDER: Record<string, 'general'> = {
    phone: 'general', conversations: 'general', archived: 'general', worktrees: 'general'
  };
  /** Home, a group's screen, or a page of a group's index. */
  const depthOf = (screen: string): number => screen === 'home' ? 0 : UNDER[screen] ? 2 : 1;
  let machine = $derived(workspace.machines.find(machine => machine.store === store));
  const titleOf = (page: string): string => page === 'brain' ? strings.brain.heading : page === 'phone' ? strings.mobile.settingsPhone
    : page === 'general' ? strings.settings.tabs.general
    : page === 'advanced' ? strings.settings.tabs.advanced
    : page === 'conversations' ? strings.settings.conversations
    : page === 'accounts' ? strings.settings.tabs.accounts
    : page === 'browser' ? strings.settings.tabs.browser
    : page === 'archived' ? strings.settings.archived.heading
    : page === 'worktrees' ? strings.settings.worktrees.heading
    : page === 'voice' ? strings.speech.heading : page === 'appearance' ? strings.settings.tabs.appearance
    : page === 'usage' ? strings.usage.heading : page === 'limits' ? strings.usage.limits
    : page === 'plugins' ? strings.settings.tabs.plugins
    : page === 'mcp' ? strings.mcp.heading
    : page === 'task-manager' ? strings.taskManager.title
    : page === 'resources' ? strings.settings.tabs.resources
    : page === 'diagnostics' ? strings.diagnostics.heading
    : page === 'experiments' ? strings.settings.tabs.experiments : strings.settings.tabs.machines;
  let detail = $derived(page !== 'home');
  /** The pages that change one machine whole, named in their header. */
  const MACHINE_PAGES = ['accounts', 'plugins', 'mcp', 'brain', 'voice', 'limits', 'advanced', 'resources', 'diagnostics', 'worktrees', 'archived', 'experiments'];
  /**
   * A page of one machine's agent settings says so under its title, the machine's name the picker
   * where there are several; other pages show their title alone.
   */
  const scopeOf = (page: string, template: string): string | null => {
    if (scopes.line === 'device') return strings.settings.scopeDevice;
    if (scopes.line !== 'machine') return null;
    const shown = workspace.machines.find((m) => m.store === target);
    return shown ? fill(template, { machine: machineName(shown) }) : null;
  };
  /** The phone's pages by where they save: on a mixed one (Conversations, with the machine's card) only the card that differs tags itself (`lib/page-scope.svelte.ts`). */
  const DEVICE_PAGES = ['appearance', 'browser', 'conversations'];
  const scopes = providePageScope(new PageScope(
    () => { const said = slide.direction === 'pop' && slide.from ? slide.from : page; return MACHINE_PAGES.includes(said) ? 'machine' : DEVICE_PAGES.includes(said) ? 'device' : null; },
    () => pick
  ));

  /**
   * A page slides in over the screen it opens from and back off it, as the
   * conversation does over the list (MobileNavigation). From one page to
   * another at the same depth, the two tabs of Usage included, the page is
   * simply replaced.
   */
  const slide = new ScreenSlide();
  /**
   * The screen a move deeper or back brought in, slid or not: it shows
   * without the fade a replaced page plays, which after Safari's own swipe
   * back would be a second animation.
   */
  let arrived = $state<string | null>(null);
  slide.follow(() => page, (from, to) => {
    const way = depthOf(to) > depthOf(from) ? 'push' : depthOf(to) < depthOf(from) ? 'pop' : null;
    arrived = way ? to : null;
    return way;
  });
  /**
   * What Home's rows hold now, read again each time Home shows: the theme and
   * the language the app speaks, whether dictation is ready on the machine
   * Voice shows (unknown, no word, on a machine that cannot say).
   */
  let appearance = $derived.by(() => {
    void page;
    // Read through `strings` each time, so the theme word follows a language just picked.
    const words = { system: strings.settings.themeSystem, dark: strings.settings.themeDark, light: strings.settings.themeLight, grain: strings.settings.themeGrain };
    return `${words[readTheme()]} · ${strings.settings.languageNames[activeLocale()]}`;
  });
  let connected = $derived(store.connection === 'ready' && !store.pairingRequired);
  /** The last answer and the machine it came from: shown only while that machine is the one picked and in reach. */
  let voice = $state.raw<{ of: Store; ready: boolean } | null>(null);
  let voiceReady = $derived(voice && voice.of === target && target.connection === 'ready' ? voice.ready : null);
  $effect(() => {
    const client = target.client, of = target;
    if (page !== 'home' || !client || target.connection !== 'ready') return;
    let live = true;
    client.call('speech.status', {}).then((status) => { if (live) voice = { of, ready: status.ready }; }, () => { if (live) voice = null; });
    return () => { live = false; };
  });
  /** During a slide the screen it leaves stays drawn; the one on top comes last, so it paints over the other. */
  let screens = $derived(slide.direction && slide.from ? (slide.direction === 'push' ? [slide.from, page] : [page, slide.from]) : [page]);
  /** Which of `app.css`'s screen keyframes plays on a screen, during a slide. */
  function motionOf(shown: string): string | undefined {
    if (screens.length < 2) return undefined;
    if (slide.direction === 'push') return shown === page ? 'in' : 'under-out';
    return shown === page ? 'under-in' : 'out';
  }
  /** One history entry a level, so Back climbs from a page to its group, then Home. */
  let deeper = $derived(depthOf(page) >= 2);
  $effect(() => { if (detail) return mobileOverlay(() => { local = null; store.showSettings(); }); });
  $effect(() => { if (deeper) return mobileOverlay(back); });
  // A page carries its own header with the way back, and so does the home while it slides: the root's class lets the app
  // drop its own, as `.app:has(...)` would restyle every node. While the home comes back the app's header is there already,
  // unseen, so a second tap on the arrow leaves Settings without waiting for the slide (App.svelte).
  $effect(() => {
    if (!detail && screens.length < 2) return;
    const root = document.documentElement.classList;
    root.add('settings-detail-open');
    root.toggle('settings-home-coming', !detail);
    return () => root.remove('settings-detail-open', 'settings-home-coming');
  });

  $effect(() => {
    if (page === 'phone' && store.connection === 'ready') void store.loadSessions();
  });
  function back() {
    const group = UNDER[page];
    local = null;
    store.showSettings(group);
  }

  // A settings card in a conversation opened this page to show one card: scroll to it and light it up.
  $effect(() => {
    const section = store.settingsSection;
    if (!section?.flash) return;
    void tick().then(() => revealSettingsCard(section.id, true, window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth'));
  });
</script>

<!-- A row says where it leads by its icon and its words, the icon the desktop's nav gives the same entry,
     and what it holds now, when that fits a word, before its chevron. -->
{#snippet row(testid: string, label: string, go: () => void, icon: keyof typeof SETTINGS_ICONS, value?: string)}
  {@const Icon = SETTINGS_ICONS[icon]}
  <button class="ghost row" data-testid={testid} onclick={go}><Icon class="lead" size={SETTINGS_ICON_SIZE} strokeWidth={SETTINGS_ICON_STROKE} aria-hidden="true" /><span class="ui-label">{label}</span>{#if value}<small class="value ui-label" data-testid="{testid}-value">{value}</small>{/if}<ChevronRight size={18} /></button>
{/snippet}

<!-- `settings` gives the detail pages the same grammar as the desktop ones. -->
<div class="mobile-settings settings" class:sliding={screens.length > 1} data-testid="settings" data-corner-anchor="settings" use:slide.attach>
  {#each screens as shown (shown)}
  <div class="settings-screen" class:left={shown !== page} class:arrived={shown === arrived} data-slide={motionOf(shown)}>
  {#if shown === 'home'}
    <!-- During a slide the app's header is away (`settings-detail-open`), as the page carries its own: the home moves with a likeness of it, so neither screen jumps. -->
    {#if screens.length > 1}<div class="home-head" aria-hidden="true" data-testid="mobile-settings-home-head"><span class="ghost icon"><ArrowLeft size={20} /></span><strong>{strings.settings.heading}</strong></div>{/if}
    <!-- The header already says Settings: the screen opens on the desktop's search, then the groups as its nav lists them. -->
    <div class="home" data-testid="mobile-settings-home" inert={shown !== page}>
      {@render search?.(true)}
      {#if found}<div class="found">{@render found()}</div>{:else}
      <PolicyBanner store={target} />
      <!-- The desktop's family heads (lib/settings-tabs.ts `SETTINGS_FAMILIES`), each over its own card of rows. -->
      <section class="family" aria-labelledby="mobile-family-app" data-testid="settings-family" data-family="app">
        <h2 class="family-head ui-label" id="mobile-family-app">{strings.settings.families.app}</h2>
        <div class="rows">
          {@render row('settings-tab-general', strings.settings.tabs.general, () => store.showSettings('general'), 'general')}
          {@render row('settings-tab-voice', strings.speech.heading, () => store.showSettings('voice'), 'voice', !voicePrefs.current.enabled ? strings.settings.homeOff : voiceReady === null ? undefined : voiceReady ? strings.settings.homeOn : strings.settings.homeNotSetUp)}
          {@render row('settings-tab-appearance', strings.settings.tabs.appearance, () => store.showSettings('appearance'), 'appearance', appearance)}
        </div>
      </section>
      <section class="family" aria-labelledby="mobile-family-agents" data-testid="settings-family" data-family="agents">
        <h2 class="family-head ui-label" id="mobile-family-agents">{strings.settings.families.agents}</h2>
        <div class="rows">
          {#if target.owner}{@render row('settings-tab-accounts', strings.settings.tabs.accounts, () => store.showSettings('accounts'), 'accounts')}{/if}
          {#if target.owner}{@render row('settings-tab-plugins', strings.settings.tabs.plugins, () => store.showSettings('plugins'), 'plugins')}{/if}
          {#if target.owner}{@render row('settings-tab-mcp', strings.mcp.heading, () => store.showSettings('mcp'), 'mcp')}{/if}
          {#if target.owner}{@render row('settings-tab-brain', strings.brain.heading, () => store.showSettings('brain'), 'brain')}{/if}
          <!-- Limits and Usage are peers, as on the desktop; their screen keeps both as two tabs. -->
          {@render row('settings-tab-limits', strings.usage.limits, () => store.showSettings('limits'), 'limits')}
          {@render row('settings-tab-usage', strings.usage.heading, () => store.showSettings('usage'), 'usage')}
        </div>
      </section>
      <section class="family" aria-labelledby="mobile-family-connections" data-testid="settings-family" data-family="connections">
        <h2 class="family-head ui-label" id="mobile-family-connections">{strings.settings.families.connections}</h2>
        <div class="rows">
          {#if store.owner}{@render row('settings-tab-browser', strings.settings.tabs.browser, () => store.showSettings('browser'), 'browser')}{/if}
          <!-- Machines carries the machine this phone reaches, a green dot while connected, and the state word otherwise. -->
          <button class="ghost row machine-link" data-testid="mobile-settings-connection" onclick={() => store.showSettings('machines')}>
            <Monitor class="lead" size={SETTINGS_ICON_SIZE} strokeWidth={SETTINGS_ICON_STROKE} aria-hidden="true" /><span class="ui-label">{strings.settings.tabs.machines}</span>
            <small class="value ui-label" data-testid="mobile-settings-connection-value" title={store.pairingRequired ? strings.mobile.pairingRequired : strings.connection[store.connection]}>{#if connected}<span class="dot" aria-hidden="true"></span>{machine ? machineName(machine) : strings.connection.ready}{:else}{store.pairingRequired ? strings.mobile.pairingRequired : strings.connection[store.connection]}{/if}</small><ChevronRight size={18} />
          </button>
        </div>
      </section>
      <section class="family" aria-labelledby="mobile-family-advanced" data-testid="settings-family" data-family="advanced">
        <h2 class="family-head ui-label" id="mobile-family-advanced">{strings.settings.families.advanced}</h2>
        <div class="rows">
          <!-- System holds one card on a phone, the machine's compaction: a paired phone has none to show. -->
          {#if target.owner}{@render row('settings-tab-advanced', strings.settings.tabs.advanced, () => store.showSettings('advanced'), 'advanced')}{/if}
          <!-- The phone follows the desktop app's experiments until it flips one here, and can follow it again from this page. -->
          {#if target.owner}{@render row('settings-tab-resources', strings.settings.tabs.resources, () => store.showSettings('resources'), 'resources')}{/if}
          {@render row('settings-tab-task-manager', strings.taskManager.title, () => store.showSettings('task-manager'), 'task-manager')}
          {#if experimentsShown()}{@render row('settings-tab-experiments', strings.settings.tabs.experiments, () => store.showSettings('experiments'), 'experiments')}{/if}
          <!-- Diagnostics reads the logs, the owner's alone. -->
          {#if target.owner}{@render row('settings-tab-diagnostics', strings.diagnostics.heading, () => store.showSettings('diagnostics'), 'diagnostics')}{/if}
        </div>
      </section>
      <PolicySettings store={target} />
      {/if}
    </div>
  {:else}
    {@const title = titleOf(shown)}
    {@const scopeTemplate = scopeWords(shown)}
    {@const scope = scopeOf(shown, scopeTemplate)}
    <!-- Usage and Limits are one screen on a phone, two tabs of it. -->
    {@const quota = shown === 'usage' || shown === 'limits'}
    <header data-testid="mobile-settings-header" inert={shown !== page}>
      <button class="ghost icon" data-testid="mobile-settings-back" aria-label={strings.mobile.settingsBack} onclick={back}><ArrowLeft size={20} /></button>
      <SettingsPageHeader mobile {title} page={shown} {scope} {scopeTemplate} kind={scopes.line} picker={pick} {quota}
        actions={shown === 'voice' ? voicePolicy : undefined} />
      {#snippet voicePolicy()}<PolicyLock store={target} keys={['dictation']} />{/snippet}
    </header>
    <div class="detail" data-testid="mobile-settings-detail" inert={shown !== page}>
      {#if notes && (MACHINE_PAGES.includes(shown) || shown === 'conversations')}<div class="bar">{@render notes()}</div>{/if}
      {#key target}
      {#if quota}
        <div class="segmented" role="tablist" aria-label={strings.usage.heading} data-testid="mobile-usage-tabs">
          <button type="button" role="tab" class:on={shown === 'limits'} aria-selected={shown === 'limits'} data-testid="mobile-usage-tab-limits" onclick={() => store.showSettings('limits')}><span class="ui-label">{strings.usage.limits}</span></button>
          <button type="button" role="tab" class:on={shown === 'usage'} aria-selected={shown === 'usage'} data-testid="mobile-usage-tab-usage" onclick={() => store.showSettings('usage')}><span class="ui-label">{strings.usage.heading}</span></button>
        </div>
      {/if}
      {#if shown === 'general'}
        <div class="page index" data-testid="mobile-settings-general">
          <div class="rows">
            {@render row('mobile-settings-conversations', strings.settings.conversations, () => store.showSettings('general', 'conversations'), 'conversations')}
            {@render row('mobile-settings-phone', strings.mobile.settingsPhone, () => openLocal('phone'), 'phone')}
            {@render row('mobile-settings-archived', strings.settings.archived.heading, () => store.showSettings('general', 'archived'), 'archived')}
            <!-- The keys agents ask for live under Providers, the windows agents may see under Machines. -->
            {#if store.owner}
              {@render row('mobile-settings-worktrees', strings.settings.worktrees.heading, () => store.showSettings('general', 'worktrees'), 'worktrees')}
            {/if}
          </div>
          <!-- The rich presence and Privacy are a switch or two each: cards at the index's foot, not pages of their own. -->
          {#if store.owner}<PresenceCard {store} />{/if}
          <TelemetrySettings {store} />
          <!-- The tour again, as on the desktop's General: its two phone screens over the conversation. -->
          <SettingsSection id="settings-tour" title={strings.onboarding.label}>
            <div class="switch-row">
              <span class="text"><span>{strings.onboarding.label}</span></span>
              <button type="button" data-testid="settings-tour" onclick={() => { store.showChat(); openTour(); }}><span class="ui-label">{strings.settings.tourReplay}</span></button>
            </div>
          </SettingsSection>
        </div>
      {:else if shown === 'advanced'}
        <div class="page index" data-testid="mobile-settings-advanced">
          <!-- The cards of System a phone carries, under the machine they change: the prompt cache and compaction. -->
          {#if target.owner}
            <CacheKeepaliveSettings store={target} />
            <CompactionSettings store={target} />
          {/if}
        </div>
      {:else if shown === 'accounts' && target.owner}
        <AccountsPage store={target} />
      {:else if shown === 'browser' && store.owner}
        <BrowserPage />
      {:else if shown === 'conversations'}
        <!-- General's Conversations card, the switches this phone keeps; the list groups from its own display options. -->
        <div class="page"><SettingsSection id="settings-conversations" title={strings.settings.inConversation}>
          {#snippet actions()}<CardScope />{/snippet}
          <ConversationSwitches part="conversation" phone />
        </SettingsSection>
          <!-- How agents answer and Quiet change one machine: the header's scope line, or the first one's, holds the picker. -->
          {#if target.owner}<AgentRepliesSettings store={target} /><QuietCard store={target} /><AgentsAloneCard store={target} />{/if}
        </div>
      {:else if shown === 'brain' && target.owner}
        <BrainPage store={target} />
      {:else if shown === 'phone'}
        <div class="page phone-page">
          <!-- Which machine these apply to, once there is a choice, and the connection when it is not working. -->
          {#if workspace.machines.length > 1 || store.connection !== 'ready'}
            <p class="scope" data-testid="mobile-settings-scope">{[workspace.machines.length > 1 ? (machine ? machineName(machine) : store.endpointUrl ?? strings.connection.current) : null, store.connection === 'ready' ? null : strings.connection[store.connection]].filter(Boolean).join(' · ')}</p>
          {/if}
          <PhoneSettings {store} showServerSettings={false} />
        </div>
      {:else if shown === 'voice'}
        <VoiceSettings store={target} readOnly />
      {:else if shown === 'appearance'}
        <AppearancePage {store} phone />
      {:else if shown === 'usage'}
        <UsagePage {store} showTitle={false} {onopenthread} />
      {:else if shown === 'limits'}
        <LimitsPage store={target} showTitle={false} />
      {:else if shown === 'task-manager'}
        <TaskManagerLoader {store} {onopenthread} />
      {:else if shown === 'plugins' && target.owner}
        <PluginsPage store={target} />
      {:else if shown === 'mcp' && target.owner}
        <McpPage store={target} phone />
      {:else if shown === 'experiments'}
        <ExperimentsPage store={target} />
      {:else if shown === 'resources' && target.owner}
        <ResourcesPage store={target} />
      {:else if shown === 'diagnostics' && target.owner}
        <DiagnosticsPage store={target} {onopenthread} />
      {:else if shown === 'worktrees'}
        <div class="page"><WorktreesCard store={target} showTitle={false} /></div>
      {:else if shown === 'archived'}
        <div class="page archived-page">
          <ArchivedThreads store={target} showTitle={false} onopen={onopenthread} />
          <ConversationStorageCard store={target} />
          <DeletedThreads store={target} />
        </div>
      {:else}
        <MachinesPage mobile {onopenthread} {store} showTitle={false} />
      {/if}
      {/key}
    </div>
  {/if}
  </div>
  {/each}
</div>

<style>
  .mobile-settings { position: relative; flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
  .mobile-settings.sliding { overflow: hidden; }
  .settings-screen { position: relative; flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
  /* The screen a slide leaves lies over the same box as the one it opens (lib/screen-slide.svelte.ts). What it holds is
     inert and its ground is not: a tap on it ends there, and the screen it uncovers takes the ones beside it. */
  .settings-screen.left { position: absolute; inset: 0; }
  .settings-screen[data-slide] { background: var(--screen-background, var(--color-background)); animation: screen-in var(--motion-duration) var(--motion-curve) var(--motion-lead) both; }
  .settings-screen:is([data-slide='in'], [data-slide='out']) { box-shadow: var(--shadow-screen); }
  .settings-screen[data-slide='out'] { animation-name: screen-out; }
  .settings-screen[data-slide='under-in'] { animation-name: screen-under-in; }
  .settings-screen[data-slide='under-out'] { animation-name: screen-under-out; }
  .home, .detail { animation: fade var(--dur-2) var(--ease-out-quint) var(--motion-lead); min-height: 0; overflow-x: hidden; overflow-y: auto; overscroll-behavior: contain; }
  .settings-screen:is([data-slide], .arrived) > :is(.home, .detail) { animation: none; }
  .home { padding: var(--space-4); }
  .home > :global(.policy-banner) { margin-bottom: var(--space-5); }
  /* The group's first row is the machine itself: its name over its connection. */
  /* What a row holds now, quieter than its name, shortened before the name is. */
  .row .value { flex: 0 1 auto; max-width: 50%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--text-sm); color: var(--color-muted-foreground); }
  .machine-link .value { display: inline-flex; align-items: center; gap: 6px; }
  .machine-link .dot { flex: none; width: 7px; height: 7px; border-radius: var(--radius-full); background: var(--color-success); }
  p { font-size: var(--text-sm); color: var(--color-muted-foreground); line-height: 1.5; margin: var(--space-2) 0 var(--space-3); }
  /* A family: its head in the meta size over its card of rows, air between two. */
  .family + .family { margin-top: var(--space-5); }
  .family-head { margin: 0 0 var(--space-2) var(--space-1); color: var(--color-subtle); font-size: var(--text-meta); font-weight: var(--weight-title); }
  .rows { border-radius: var(--radius-lg); overflow: hidden; background: var(--color-surface); }
  /* A ghost button is muted; a row title reads like any other settings label. */
  .row { display: flex; align-items: center; width: 100%; height: auto; min-height: 48px; gap: var(--space-3); padding: var(--space-3) var(--space-4); font-size: var(--text-base); font-weight: 400; text-align: left; border-radius: 0; white-space: normal; color: var(--color-foreground); }
  .row + .row { border-top: 1px solid var(--color-border); }
  /* The name keeps its longest word whole: on a 320 px screen the value beside it is the one cut. */
  .row span { flex: 1; min-width: min-content; }
  .row :global(svg) { flex: none; color: var(--color-subtle); }
  /* The screen's one header: the app's own steps aside over a page (App.svelte), so this one takes the top inset. */
  header { flex: none; display: flex; align-items: center; gap: var(--space-2); min-height: 52px; padding: max(var(--space-2), env(safe-area-inset-top)) max(var(--space-3), env(safe-area-inset-right)) var(--space-2) max(var(--space-3), env(safe-area-inset-left)); border-bottom: 1px solid var(--color-border); }
  /* The app's header over the home (MobileNavigation `.mobile-header`), line for line. */
  .home-head { flex: none; display: flex; align-items: center; gap: 10px; min-height: 60px; padding: max(8px, env(safe-area-inset-top)) max(12px, env(safe-area-inset-right)) 8px max(12px, env(safe-area-inset-left)); border-bottom: 1px solid var(--color-border); }
  .home-head strong { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--text-lg); font-weight: 600; letter-spacing: -0.4px; line-height: 1.15; padding-block: 0.15em; margin-block: -0.15em; }
  .home-head .icon { display: inline-flex; align-items: center; justify-content: center; flex: none; width: 44px; height: 44px; margin-left: -10px; color: var(--color-muted-foreground); }
  header .icon { width: 44px; min-height: 44px; }
  .phone-page { padding: var(--space-4); }
  /* Usage and Limits, two tabs of one screen: the app's segmented control, the page's width and a finger's height. */
  .segmented { display: flex; margin: var(--space-4) var(--space-4) 0; }
  .segmented button { flex: 1; min-width: 0; min-height: var(--touch-target); }
  .phone-page :global(.card) { padding: var(--space-4); }
  .detail :global(.page), .detail :global(.machines-page) { padding: var(--space-4); }
  /* The header already names the screen: its first card starts close under it, its title's room and no more;
     a first card without a title (Voice's status) keeps no room for one. */
  .detail > :global(.page) { padding-top: var(--space-2); }
  /* The detail scrolls, and only it: a page that scrolled too under Usage's tabs or a machine's note drew a second bar beside it. */
  .detail > :global(.page) { height: auto; overflow: visible; }
  .detail > :global(.page > :is(header + .card, .card:first-child, header + .settings-stack > .card:first-child)) { margin-top: var(--card-head); }
  .detail > :global(.page > :is(header + .card, .card:first-child, header + .settings-stack > .card:first-child):not(:has(> h2:first-child))) { margin-top: 0; }
  /* Nothing to say, no band. */
  .bar:not(:has(:global(.machine-bar > *))) { display: none; }
  .bar { padding: var(--space-4) var(--space-4) 0; }
  .detail :global([data-testid='experiments-page'] > header) { display: none; }
  /* Their refresh joins the header, at the right end: alone on a row it pushed the cards down. */
  .detail :global(.quota-actions) { position: absolute; top: max(8px, env(safe-area-inset-top)); right: 12px; margin: 0; }
  .detail :global(.quota-actions .refresh) { width: 44px; height: 44px; }
  .detail :global(.switch-row) { flex-wrap: wrap; gap: var(--space-3); }
  /* A row's icon leads it in the grey of the chrome's icons; the chevron at its end stays the quietest. */
  .row :global(svg.lead) { color: var(--color-muted-foreground); }
</style>
