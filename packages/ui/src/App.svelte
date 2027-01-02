<script lang="ts">
  import { watchProjectThreadView } from './lib/project-thread-view.svelte';
  import { desktopShell, MOBILE_BUILD } from './lib/shell-platform';
  import { errorText } from './lib/errors';
  import { watchZoomWheel } from './lib/zoom';
  import { onMount, setContext, untrack } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { opensFromLink, readStoredEndpoint, shellStarting, takeNotificationTarget } from './lib/endpoint';
  import { agentBrowserActivity } from './lib/agent-browser-watch.svelte';
  import { watchDevices } from './lib/device-watch';
  import { watchScreens } from './lib/screen-watch';
  import { watchWindows } from './lib/window-watch';
  import { browserProfiles } from './lib/browser-profiles.svelte';
  import Toasts from './components/Toasts.svelte';
  import { closeThreadExport, threadExport } from './lib/thread-export-request.svelte';
  import { closeSnoozePicker, snoozePicker } from './lib/snooze-request.svelte';
  import { agentMerge, closeAgentMerge } from './lib/agent-merge.svelte';
  import { coordinationRequest } from './lib/coordination-request.svelte';
  import { movePicker } from './lib/thread-move.svelte';
  import ErrorToast from './components/ErrorToast.svelte';
  import Notice from './components/Notice.svelte';
  import { CircleAlert } from '@lucide/svelte';
  import { toastSlot } from './lib/notify-corner';
  import Deferred from './components/Deferred.svelte';
  import { inbox } from './lib/inbox.svelte';
  import { activityPage } from './lib/activity-page';
  import ConfirmDialog from './components/ConfirmDialog.svelte';
  import ContextMenu from './components/ContextMenu.svelte';
  import MoveProjectPicker from './components/MoveProjectPicker.svelte';
  import MoveMachinePicker from './components/MoveMachinePicker.svelte';
  import DragGhost from './components/DragGhost.svelte';
  import DropOverlay from './components/DropOverlay.svelte';

  import TitleBar from './components/TitleBar.svelte';
  import MachineStatus from './components/MachineStatus.svelte';
  import { Closing } from './lib/closing.svelte';
  import { chatFocus, focusComposer } from './lib/focus';
  import { handleAppKey } from './lib/app-keys';
  import { confirm } from './lib/confirm.svelte';
  import { startGlass } from './lib/glass';
  import { installExternalLinks } from './lib/links';
  import { installDropNavigationGuard } from './lib/drop-navigation';
  import QuitHint from './components/QuitHint.svelte';
  import { closingStores, confirmedQuitHold, desktopQuit, installQuitGuard } from './lib/shell-quit';
  import { notificationWords, onNotificationOpen, storeNotificationWords, storeWorkerLocale } from './lib/notify';
  import { strings } from './lib/strings';
  import { activeLocale } from './lib/i18n.svelte';
  import { retryOrReload } from './lib/retry-load';
  import { warmOfflineConversations } from './lib/sw';
  import { experimentOn } from './lib/experiments.svelte';
  import { featureOn } from './lib/features.svelte';
  import { contactsShown, contactsViews } from './lib/contacts-views.svelte';
  import { whipEntry } from './lib/whip-entry.svelte';
  import { presenceEntry } from './lib/presence-entry.svelte';
  import { presenceWanted } from './lib/presence-switch';
  import { sendTrayLabels } from './lib/tray-labels';
  import { keepChoicesFile } from './lib/choices-file';
  import { rightPanel } from './lib/right-panel.svelte';
  import { workspace } from './lib/workspace.svelte';
  import DictationElsewhere from './components/DictationElsewhere.svelte';
  import { listGone as listGoneOf } from './lib/list-absent';
  import { visibleSidebarWidth } from './lib/prefs';
  import { hostLocalAgentBrowser } from './lib/agent-browser-host.svelte';
  import { tourRequested, tourSeen } from './lib/onboarding.svelte';
  import { needsAnAI } from './lib/first-run';
  import { whenIdle } from './lib/idle';
  import { scheduleIdlePrefetch, warmPages } from './lib/prefetch';
  import { parts, prefetchParts } from './lib/deferred-parts';
  import { LazyComponent } from './lib/lazy-component.svelte';
  import { appViews } from './lib/app-views';
  import { holdPaletteKeys } from './lib/palette-typeahead';
  import { settingsShell as lazySettingsShell, agentsLayout as lazyAgentsLayout, incidentsPage } from './lib/navigation-views';
  import { mobileNavigation } from './lib/mobile-navigation';
  import { keepPhonePlace, startupFrame } from './lib/mobile-chrome.svelte';
  import { voice } from './lib/voice-prefs.svelte';
  import { startTheme } from './lib/theme';
  import { appName, appUpdater } from './lib/app-update.svelte';
  import { reportDesktopUpdates } from './lib/desktop-update.svelte';
  import { showUpdateNotice, watchUpdates } from './lib/update-watch';
  import ColdOverlay from './components/ColdOverlay.svelte';
  import MobileConnect from './components/MobileConnect.svelte';
  import MobilePairing from './components/MobilePairing.svelte';
  import { attentionCount, syncAppBadge } from './lib/badge';
  import { startViewport } from './lib/viewport';
  import { watchRest } from './lib/at-rest';
  import { watchPace } from './lib/pace';
  import { watchLoopPhase } from './lib/loop-phase';
  import { WsClient } from './lib/client';
  import { watchAbsence, watchWake } from './lib/ws-client-utils';
  import { listenForInstall } from './lib/pwa';
  import { settingsOrigin } from './lib/settings-origin.svelte';
  import { mobileOverlay } from './lib/mobile-history';
  import { startViewHistory } from './lib/view-history.svelte';
  import { agentAutoLink } from './lib/agent-links.svelte';
  import ThreadPreparation from './components/ThreadPreparation.svelte';
  import ChatCard from './components/ChatCard.svelte';
  import { followActivityReturn } from './lib/activity-return.svelte';
  import { followAgentDirectories } from './lib/agent-directory.svelte';
  import { contactsShownAnywhere } from './lib/contacts-anywhere';
  import { contactsParts } from './lib/contacts-entry';
  import { isMac } from './lib/keybindings';
  import { agentsChat, chatCovers, coverOnFullscreen, keepScreenOn, openConversationWorks } from './lib/keep-screen-on.svelte';

  let store = $derived(workspace.active);
  const inShell = desktopShell();
  // The phone's navigation (`lib/mobile-navigation.ts`). A failed fetch (offline,
  // cold cache) lets the app draw with a bar that says so and retries, by hand,
  // when the core answers again or when the browser is back online.
  function loadMobileNavigation(): void {
    if (!inShell) void mobileNavigation.load().catch(() => undefined);
  }
  // The microphone sits in the composer's first frame: its chunk starts with the app too.
  if (voice.current.enabled) void parts.Dictation.load().catch(() => undefined);
  // The id alone: the full conversation replacing the row a click drew must not start the watchers again.
  const watchedThreadId = $derived(store.openThread?.id);
  // A simulator or emulator the agent opens shows up in the panel, here and on a phone (docs/internals/devices.md); so do a desktop window it watches and its own screen.
  $effect(() => {
    const threadId = watchedThreadId;
    void store.connection;
    const stops = threadId && store.client?.state === 'ready' ? [watchDevices(store, threadId), watchWindows(store, threadId), watchScreens(store, threadId)] : [];
    return () => stops.forEach((stop) => stop());
  });
  const narrow = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');
  const desktopStartup = !MOBILE_BUILD && (inShell || !narrow.current);
  const sidebar = new LazyComponent(() => import('./components/Sidebar.svelte'));
  let columnBuilt = false, listColumn = $derived(columnBuilt ||= inShell || !narrow.current || store.sidebarOpen);
  const chatView = new LazyComponent(() => import('./components/ChatView.svelte'));
  const agentsLayout = lazyAgentsLayout;
  let desktopViewsSettled = $state(!desktopStartup);
  let appRoot = $state<HTMLDivElement | undefined>(undefined);
  let mobileScreen = $state<'chat' | 'threads' | 'activity'>('chat'), mobileTabs = $state(false);
  let waitForMobileNavigation = $state(!inShell && narrow.current);
  const startup = startupFrame(workspace, mobileNavigation, inShell, () => narrow.current,
    () => desktopViewsSettled, () => waitForMobileNavigation, () => { mobileScreen = 'threads'; });
  // A reload of a phone's tab reopens the conversation or the Settings page it showed.
  if (!inShell) keepPhonePlace(workspace, () => narrow.current, () => mobileScreen, () => { mobileScreen = 'chat'; });
  const browserActivity = agentBrowserActivity(() => store, () => {
    if (!inShell && narrow.current) mobileScreen = 'chat';
  });
  setContext(agentBrowserActivity, browserActivity);
  const mobileRecovery = $derived(startup.recovery);
  const earlyPairing = $derived(startup.earlyPairing);
  const wideRecovery = $derived(startup.wideRecovery);
  const booted = $derived(startup.booted);
  const frameReady = $derived(startup.ready);
  watchProjectThreadView(() => workspace.machinesOr(store));
  // A resize can load the phone's header without tearing down the already open page.
  $effect(() => {
    if (!narrow.current && booted) waitForMobileNavigation = false;
  });
  $effect(() => {
    if (!inShell && !MOBILE_BUILD && booted && workspace.machinesOr(store).some(({ store: machine }) => machine.client instanceof WsClient && machine.connection === 'ready')) {
      return warmOfflineConversations();
    }
  });
  // A core at something long that it does once before it serves: the start says so rather than only "Starting".
  const LONG_STARTS = ['compacting', 'importing'] as const;
  let longStart = $state<typeof LONG_STARTS[number] | undefined>(undefined);
  $effect(() => {
    if (!inShell || booted) { longStart = undefined; return; }
    let live = true;
    const look = () => void shellStarting().then(starting => { if (live) longStart = LONG_STARTS.find(phase => phase === starting?.phase); });
    look();
    const timer = setInterval(look, 1000);
    return () => { live = false; clearInterval(timer); };
  });
  if (desktopStartup || !narrow.current || readStoredEndpoint() || opensFromLink()) {
    if (!inShell && narrow.current) loadMobileNavigation();
    if (desktopStartup) void activityPage.load().catch(() => undefined);
    const views = desktopStartup ? [sidebar, chatView, agentsLayout] : (!inShell && narrow.current) ? [chatView] : [sidebar, chatView];
    // Connect the core while the desktop's views load, then draw them together.
    void Promise.allSettled(views.map(view => view.load())).then(() => { desktopViewsSettled = true; });
  }
  $effect(() => {
    if (!inShell && narrow.current && store.booted && !earlyPairing) untrack(loadMobileNavigation);
  });
  const settingsReturn = settingsOrigin(() => store, () => !inShell && narrow.current && booted && !mobileRecovery);
  // Settings lies over the chat it was opened from, at every width: coming back draws nothing again, and a live
  // view in the conversation keeps its frame, which loses all state once detached. Other pages are not kept.
  const settingsOverChat = $derived(store.page === 'settings' && settingsReturn.from === 'chat');
  // Its panel and its terminal are not kept on a desktop: they hold native views and streams, and answer keys.
  const panelsAway = $derived(settingsOverChat && (inShell || !narrow.current));
  // What is open in the chat closes and the keyboard leaves it; the composer has it again after (lib/focus.ts).
  const moveFocus = chatFocus(() => store.page === 'chat' && (inShell || !narrow.current));
  $effect(() => moveFocus(settingsOverChat));
  const chatCovered = $derived(settingsOverChat || (!inShell && narrow.current && store.page === 'chat' && (mobileScreen !== 'chat' || mobileRecovery)));
  let documentVisible = $state(!document.hidden);
  // What the first screen does not draw stays out of the first chunk: the right
  // panel and its six surfaces, the palette and the two dialogs were a third of
  // it. Each loads the moment it is asked for, and the rest once the app has
  // booted and is idle, so a key pressed a second later finds them and the service
  // worker has them for a phone that loses its link. The tour is the same case
  // taken further: a device draws it once, then only when asked.
  type AppView = keyof typeof appViews;
  const requested = new Set<AppView>();
  let terminalShown = $derived(store.openThread !== null && store.owner && store.terminalShown(store.openThread.id));
  function need(name: AppView): void {
    if (appViews[name].current || requested.has(name)) return;
    requested.add(name);
    void appViews[name].load()
      // Offline with a cold cache: the next ask tries again. A dialog that was
      // asked for is closed and said to be missing, or its open state would
      // hold the keyboard for something that never draws.
      .catch(() => {
        requested.delete(name);
        if (name === 'ProjectPicker' && store.projectPickerOpen) store.projectPickerOpen = false;
        else if (name === 'ImportDialog' && store.imports) store.closeImports();
        else if (name === 'ExportThreadDialog' && threadExport.request) closeThreadExport();
        else if (name === 'SnoozeDialog' && snoozePicker.request) closeSnoozePicker();
        else if (name === 'AgentMergeDialog' && agentMerge.request) closeAgentMerge();
        else if (name === 'ConnectFlow' && store.connectDialog) store.closeConnect();
        else if (name === 'CommandPalette' && store.paletteOpen) store.paletteOpen = false;
        else return;
        store.error = strings.phone.dialogOffline;
      });
  }
  // Once the first load has landed rather than against it, and the rest only on a
  // link that can spare the bytes (lib/prefetch.ts). The plugin update notice reads its own list, so it loads on any link, as does the analytics question that waits for a quiet moment.
  $effect(() => {
    if (!booted || earlyPairing) return;
    return scheduleIdlePrefetch({
      names: Object.keys(appViews) as AppView[],
      tourSeen: tourSeen(),
      owner: store.owner,
      narrow: () => narrow.current,
      loading: () => store.loadingThreadId !== null,
      whenIdle,
      need,
      onImmediate: () => { need('PluginUiHost'); need('PluginUpdateNotice'); if (store.owner) need('TelemetryAsk'); },
      onFinished: () => { prefetchParts(); warmPages(store, experimentOn('resident-agents')); },
    });
  });
  // With the first open thread, so the corner is there before a stop lands in it; a stop elsewhere asks for it too.
  $effect(() => { if (store.openThread || store.memoryStop) need('MemoryCorner'); });
  // The Whip's control, then its rope, and the rich presence of this computer, the first time their switches are on (lib/whip-entry.svelte.ts, lib/presence-switch.ts).
  // The presence's switch is the setting of the core this app started; a device that had the experiment on carries it there first.
  $effect(() => {
    if (store.booted && featureOn('whip')) whipEntry.need(error => { store.error = String(error); });
    if (store.booted && inShell && presenceWanted()) presenceEntry.need();
  });
  // Browser profiles live on this computer, whichever machine is in view: they
  // are kept by the core this shell started (lib/browser-profiles.svelte.ts).
  $effect(() => {
    browserProfiles.source = workspace.machines.find((machine) => machine.store.localCore)?.store ?? store;
  });
  hostLocalAgentBrowser();
  const SettingsShell = $derived(lazySettingsShell.current);
  // Switched off with the page open: every machine goes back to its chat, so
  // switching it on again does not reopen a page nobody navigated to.
  $effect(() => {
    for (const { store } of workspace.machines) {
      if (store.page === 'agents' && !experimentOn('resident-agents')) store.showChat();
      if (store.page === 'incidents' && (!store.incidentPage || !experimentOn('incidents'))) store.showChat();
    }
  });
  const contacts = contactsViews(() => store, () => workspace.machines, () => narrow.current);
  let settingsLoadError = $state('');
  $effect(() => {
    if (store.page !== 'settings' || SettingsShell) return;
    settingsLoadError = '';
    void lazySettingsShell.load()
      .catch(() => { settingsLoadError = strings.phone.settingsOffline; });
  });

  // A drawer left open before a reload or a reconnect opens again, with its tabs and splits.
  $effect(() => {
    const open = store.openThread;
    if (open !== null && store.owner && store.connection === 'ready') untrack(() => store.restoreTerminal(open.id));
  });

  // Asked for before the idle prefetch got to it: fetch it now. `need` fetches each part once.
  $effect(() => {
    if (panelShown) need('RightPanel');
    if (terminalShown) { need('TerminalDrawer'); need('TerminalView'); }
    if (store.paletteOpen) need('CommandPalette');
    if (store.projectPickerOpen) {
      need('ProjectPicker');
      // Its code may still be on its way: the keys typed meanwhile wait for its Folder field (lib/palette-typeahead.ts).
      if (!appViews.ProjectPicker.current) untrack(() => holdPaletteKeys(() => store.projectPickerOpen, () => { store.projectPickerOpen = false; }));
    }
    if (store.imports) { if (experimentOn('session-import')) need('ImportDialog'); else store.closeImports(); } // turned off from the desktop: closed, no key held
    if (threadExport.request) need('ExportThreadDialog');
    if (snoozePicker.request) need('SnoozeDialog');
    if (agentMerge.request) need('AgentMergeDialog');
    if (store.connectDialog) need('ConnectFlow');
    if (tour) need('Onboarding');
  });

  $effect(() => showUpdateNotice(store));
  // This computer's own setting decides whether the window's updater installs by itself.
  $effect(() => { appUpdater.autoInstall = workspace.machines.find((machine) => machine.store.localCore)?.store.settings?.autoInstallUpdates === true; });

  onMount(() => {
    const stopViewport = startViewport(), stopFullscreen = coverOnFullscreen();
    const stopRest = watchRest(), stopPace = watchPace();
    const stopLoopPhase = watchLoopPhase();
    const stopInstall = listenForInstall();
    const stopAutoLink = agentAutoLink.start();
    // Another machine of the group reads this computer's app updates from its core.
    const stopDesktopReport = reportDesktopUpdates(() => workspace.machines.map((machine) => machine.store));
    const stopUpdates = watchUpdates(() => workspace.machines.map((machine) => machine.store));
    /** `away`: how long the page was gone, in ms; `remoteOnly`: the shell's own core and a page on its machine are left alone. */
    const resume = (away = 0, remoteOnly = false) => {
      if (!document.hidden) workspace.resumeMachines({ away, remoteOnly });
    };
    const visibility = () => { documentVisible = !document.hidden; };
    // How long the page stayed away tells `resume()` whether to open a new socket at once.
    const stopAbsence = watchAbsence((away) => resume(away));
    const online = () => resume(Infinity); // The sockets of the network that went away are checked as after a long absence.
    // The system slept with the page in sight, a laptop closed on the app: every remote socket is checked as after that long away.
    const stopWake = watchWake((slept) => resume(slept, true));
    const offline = () => { for (const machine of workspace.machines) if (machine.store.client instanceof WsClient) machine.store.client.offline(); };
    document.addEventListener('visibilitychange', visibility);
    window.addEventListener('online', online);
    window.addEventListener('offline', offline);
    const notification = (event: MessageEvent) => { if (workspace.workerMessage(event.data)) mobileScreen = 'chat'; };
    navigator.serviceWorker?.addEventListener('message', notification);
    return () => {
      stopViewport(); stopFullscreen();
      stopRest(); stopPace();
      stopLoopPhase();
      stopAutoLink();
      stopDesktopReport();
      stopInstall();
      stopUpdates();
      stopWake();
      stopAbsence();
      document.removeEventListener('visibilitychange', visibility);
      window.removeEventListener('online', online);
      window.removeEventListener('offline', offline);
      navigator.serviceWorker?.removeEventListener('message', notification);
    };
  });

  // The overlays of this file leave the way they arrived: one `--dur-2`
  // playing the reverse animation, then out of the DOM on `animationend`.
  const scrim = new Closing();
  const panelSlot = new Closing();
  const terminalSlot = new Closing();
  // Ctrl+Q quits the shell after a hold or a double press, never on one slip:
  // the hint shows for as long as the key is down. Only the shell has a
  // process to quit; a browser tab keeps its own Ctrl+Q.
  const quitHint = new Closing();
  let quitting = $state(false);
  const requestQuit = desktopQuit(() => closingStores(workspace.machines, workspace.primary), () => { quitting = true; });
  onMount(() => { if (inShell) return installQuitGuard(() => requestQuit({ reveal: true }), error => { store.error = String(error); }); });
  // The `zoom-wheel` chord, unbound by default, zooms the interface as `Ctrl+=` does (`lib/zoom.ts`), and
  // follows the Keyboard page and the file as the keys do; a browser tab keeps its own wheel.
  $effect(() => {
    const chord = store.bindings['zoom-wheel'].chord;
    return untrack(() => watchZoomWheel(chord, error => { store.error = errorText(error); }));
  });
  const quitHold = inShell
    ? confirmedQuitHold(() => requestQuit({ reveal: false }), {
        onHolding: (holding) => {
          if (holding) quitHint.show();
          else quitHint.hide();
        },
        hasQuit: () => quitting,
        failed: error => { store.error = String(error); }
      })
    : null;

  $effect(() => {
    if (store.sidebarOpen) scrim.show();
    else scrim.hide();
  });

  /**
   * The thread the right panel belongs to: the chat's open thread, or on the
   * Agents page the agent's own; an ordinary thread left open behind the
   * Agents page has no panel there.
   */
  const panelThread = $derived(store.page === 'agents' ? (store.openThread?.agentSessionId ? store.openThread : null) : store.openThread);
  const panelShown = $derived(store.panelOpen && panelThread !== null);
  // The panel slides when it is opened or shut beside the conversation on screen. With another conversation or page it
  // is there or gone at once: a slide would move the whole chat again as it is read. So is one whose code was not there
  // yet: its stand-in holds its room, and a slide would give that room back to take it again. A phone's covers the screen.
  const panelAt = $derived(`${store.page} ${panelThread?.id}`);
  let panelWas = '', panelStill = $state(true);
  $effect.pre(() => {
    const moved = panelAt !== panelWas;
    panelWas = panelAt;
    if (panelShown) panelSlot.show(); else if (moved) panelSlot.drop(); else panelSlot.hide();
    panelStill = moved || (panelShown && untrack(() => !narrow.current && !appViews.RightPanel.current));
  });
  $effect(() => {
    if (terminalShown) terminalSlot.show();
    else {
      // The drawer goes inert as it leaves, which drops the focus on `<body>`:
      // the keyboard goes back to the composer first.
      if (document.activeElement?.closest('[data-testid=terminal-drawer]')) focusComposer();
      terminalSlot.hide();
    }
  });

  // On a phone the panel covers the chat: Back shuts it.
  $effect(() => {
    if (panelSlot.open) return mobileOverlay(() => store.panel.hide());
  });
  // This device's screen stays lit while the conversation in sight works, the app in front and connected (`lib/keep-screen-on.svelte.ts`).
  // A dialog over it (`modal`: export, linked threads, a confirmation, a project picker) or the search palette waits on the user, who has the turn.
  const panelCovers = $derived(narrow.current ? panelSlot.open : rightPanel.maximized && !rightPanel.floating && store.panelOpen);
  $effect(() => keepScreenOn.want(documentVisible && store.connection === 'ready' && store.caughtUp && !modal && !store.paletteOpen && !panelCovers && chatCovers.open === 0 && (store.page === 'chat' ? !chatCovered : store.page === 'agents' && agentsChat.shown) && openConversationWorks(store)));

  // The native tray menu, in the UI's language at start and after each change (lib/tray-labels.ts).
  $effect(() => { if (inShell) sendTrayLabels(); });

  // A copy of this app's choices beside the core's data (lib/choices-file.ts).
  $effect(() => { if (inShell) return keepChoicesFile(); });

  // The same for a push: the service worker shows the core's generic notices
  // in the words this page left it, written again when the language changes.
  $effect(() => {
    if (inShell) return;
    void storeNotificationWords(notificationWords());
    void storeWorkerLocale(activeLocale());
  });

  // Every http(s) link the UI shows goes to the system browser, once, from here.
  // The listener sits on the body, not the app root: the connect dialog, the
  // onboarding and the other overlays render beside `.app`, and the sign-in
  // link of the connect dialog did nothing in the shell when only `.app` listened.
  $effect(() => {
    const root = appRoot;
    if (!root) return;
    const stopLinks = installExternalLinks(root.ownerDocument.body);
    const stopDrops = installDropNavigationGuard(root);
    return () => { stopLinks(); stopDrops(); };
  });

  // What wants the user rides the document title, so the taskbar and a browser
  // tab say "(2) Boite" while the window is somewhere behind: the threads of
  // every connected machine that wait on an answer or finished unread. The
  // installed app's icon badge carries the same count.
  $effect(() => {
    const stores = workspace.machinesOr(store).map((machine) => machine.store);
    const count = attentionCount(stores);
    const name = appName();
    document.title = count > 0 ? `(${count}) ${name}` : name;
    if (!inShell) syncAppBadge(count);
  });

  onMount(() => {
    // A notification tapped with no window open: taken off the address at
    // once, so a reload during the boot does not jump there again.
    const tapped = takeNotificationTarget();
    if (tapped.thread !== null || tapped.limits) startup.skipList();
    const stopSettingsSync = workspace.settingsSync.start();
    const stopGroupLinks = workspace.groups.start();
    void workspace.bootAt(tapped);
    // The stored theme, and the OS one while the setting reads `system`.
    const stopTheme = startTheme();
    // The stored window material, which only the shell wears.
    startGlass();
    // A click on a toast opens the thread it was about.
    const stopToasts = onNotificationOpen((threadId) => void workspace.openNotification(threadId));
    // A mouse's back and forward buttons walk the threads, drafts and settings tabs shown.
    const stopViewHistory = startViewHistory();
    let unlisten: (() => void) | undefined;
    let disposed = false;
    let stopTray: (() => void) | undefined;
    if (inShell) {
      const traySettings = async (tab: 'accounts' | 'limits') => {
        const local = workspace.machines.find((machine) => machine.store.localCore)?.store;
        if (!local) return;
        await workspace.select(local);
        if (workspace.active === local) local.showSettings(tab);
      };
      void import('@tauri-apps/api/event').then(async ({ listen }) => {
        const stops = await Promise.all([
          listen('tray://providers', () => void traySettings('accounts')),
          listen('tray://limits', () => void traySettings('limits')),
        ]);
        const stop = () => stops.forEach((off) => off());
        if (disposed) stop(); else stopTray = stop;
      });
      // The shell delivers each dropped path. A folder becomes a project and a file goes to the draft.
      void import('./lib/native-drop').then(async ({ listenNativeDrop }) => {
        const stop = await listenNativeDrop(workspace);
        if (disposed) stop(); else unlisten = stop;
      });
    }
    return () => {
      disposed = true;
      unlisten?.();
      stopTray?.();
      stopViewHistory();
      stopTheme();
      stopToasts();
      quitHold?.dispose();
      stopSettingsSync();
      stopGroupLinks();
      workspace.close();
    };
  });

  function onkeyup(event: KeyboardEvent) {
    // Whichever half of the chord lifts first ends the hold.
    if (quitHold && (event.key.toLowerCase() === 'q' || event.key === 'Control' || event.key === 'Meta')) {
      quitHold.release();
    }
  }

  function onblur() {
    quitHold?.release();
  }

  /*
   * The tour opens by itself the first time Boite runs on this device, and on
   * request afterwards. It waits for a core: its screens carry real switches,
   * and half of them would be dead against a connection that is not there.
   */
  /**
   * A folded column standing in the body, the one case where the chat card or
   * the Agents card keeps a left gap: both lists fold together (RailFrame). A class rather than `.body:has(> .sidebar.collapsed)`:
   * that selector made every node a streaming answer or a scroll mounted
   * anywhere below restyle the body, right before the list read its layout.
   */
  /**
   * The desktop's left edge: the list column (the mochis at its head, then the
   * threads, on the chat and the Mochis pages; or the Settings pages, which
   * never fold). It reaches the window's top, so the main column's bar starts
   * right of it.
   */
  let desktopReady = $derived(frameReady && !wideRecovery);
  // A phone-width window keeps its own navigation: the column's foot and the mochis at its head are a wide window's.
  let wideDesktop = $derived(desktopReady && !narrow.current);
  let macEdge = $derived(desktopReady && inShell && isMac());
  // Acting from Activity opens a thread; the root lives as long as the desktop frame, so it walks the way back.
  followActivityReturn();
  // Every machine's mochi directory stays live for the mochis at the sidebar's head and the palette's search.
  followAgentDirectories(() => workspace.machinesOr(store).map(machine => machine.store), () => wideDesktop && experimentOn('resident-agents'));
  let contactsAnywhere = $derived(contactsShownAnywhere(store));
  let ContactRequestNotice = $state<typeof import('./components/home/ContactRequestNotice.svelte').default>();
  $effect(() => {
    if (!contactsParts || !wideDesktop || !contactsAnywhere || ContactRequestNotice) return;
    void contactsParts.ContactRequestNotice().then(module => { ContactRequestNotice = module.default; }).catch(() => {});
  });
  // Before the first project the desktop draws no list column (lib/list-absent.ts): it counts as folded, with no toggle.
  // Mochis keep it, since it lists them at its head, and so does Ctrl+S or the palette.
  let listGone = $derived.by(() => {
    if (store.page === 'settings') return false;
    return listGoneOf(store, narrow.current);
  });
  let footShown = $derived(wideDesktop && !store.sidebarCollapsed && store.page !== 'settings' && !listGone);
  let listFolded = $derived((store.sidebarCollapsed || listGone) && store.page !== 'settings');
  let barLeft = $derived(!desktopReady ? '0px' : listFolded ? 'var(--frame-gap)'
    : `calc(${visibleSidebarWidth({ sidebarWidth: store.sidebarWidth, agentsSidebarWidth: store.agentsSidebarWidth, page: 'chat' })}px + var(--frame-gap))`);
  let sidebarFolded = $derived(listFolded && frameReady);
  // A machine with no AI shows its one action first: the tour waits for something to show.
  let tour = $derived(store.booted && store.connection === 'ready' && (tourRequested() || (!tourSeen() && !needsAnAI(store))));

  /** A modal holds app shortcuts. The tour is no modal: the workspace beside it keeps its keys and its message box. */
  let modal = $derived(confirm.current !== null || (store.imports !== null && experimentOn('session-import')) || threadExport.request !== null || snoozePicker.request !== null || agentMerge.request !== null || coordinationRequest.threadId !== null || store.projectPickerOpen || movePicker.popover.open || (store.connectDialog !== null && appViews.ConnectFlow.current !== undefined));

  /** The keyboard table also drives palette hints and tooltips. Quit hold stays fixed. */
  function onkeydown(event: KeyboardEvent) {
    handleAppKey(event, { store, inShell, modal, quitHold });
  }

</script>

<svelte:window {onkeydown} {onkeyup} {onblur} ononline={() => { if (mobileNavigation.failed) loadMobileNavigation(); }} />

{#each workspace.machines as machine (machine.id)}
  <ThreadPreparation store={machine.store} visible={machine.store === store && documentVisible && (inShell || mobileScreen === 'chat')} />
{/each}
{#if !workspace.machines.some(machine => machine.store === store)}
  <ThreadPreparation {store} visible={documentVisible && (inShell || mobileScreen === 'chat')} />
{/if}

{#snippet agentsCard()}
  <Deferred part={agentsLayout}>{#snippet pending()}<main><div class="thread-chat framed">{@render loadingFrame()}</div></main>{/snippet}{#snippet children(AgentsLayout)}<AgentsLayout {store} panel={panelSlot} showPanel={(panelShown || panelSlot.shown) && panelThread !== null} still={panelStill} RightPanel={appViews.RightPanel.current} panelFailure={appViews.RightPanel.failed ? () => need('RightPanel') : undefined} />{/snippet}</Deferred>
{/snippet}

<!-- A phone lists its threads in its own screen (MobileNavigation.svelte): there this is a drawer, built once it opens. -->
{#snippet threadList()}{#if listColumn}<Deferred part={sidebar} floating={narrow.current}>{#snippet children(Sidebar)}<Sidebar {store} />{/snippet}</Deferred>{/if}{/snippet}
<div class="app" class:shell={inShell} class:ready={frameReady} class:phone-chat={!inShell && !mobileRecovery && store.page === 'chat' && mobileScreen === 'chat'} class:off-chat={!inShell && store.page !== 'chat'} class:tabbed={!inShell && mobileTabs} class:mac-edge={macEdge} class:quitting style:--bar-left={barLeft} bind:this={appRoot}>
  {#if desktopReady && !footShown}<div class="visually-hidden"><MachineStatus {store} /></div>{/if}
  {#if wideDesktop && contactsAnywhere && ContactRequestNotice}<ContactRequestNotice {store} />{/if}
  {#if !inShell && frameReady}
    {#if earlyPairing}
      <MobilePairing {store} onpaired={() => { mobileScreen = 'threads'; }} />
    {:else if mobileNavigation.current}
      {@const MobileNavigation = mobileNavigation.current}
      <MobileNavigation {store} recover={mobileRecovery} onleavesettings={settingsReturn.leave} bind:screen={mobileScreen} bind:tabbed={mobileTabs} />
    {:else if narrow.current && mobileNavigation.failed}
      <p class="mobile-navigation-failed" role="alert" data-testid="mobile-navigation-failed">
        <span>{strings.parts.navigationFailed}</span>
        <button type="button" data-testid="mobile-navigation-retry" onclick={() => void retryOrReload(() => mobileNavigation.load())}>{strings.common.retry}</button>
      </p>
    {/if}
  {/if}
  <TitleBar {store} edge={!desktopReady || listFolded} listless={listGone} desktop={desktopReady} />

  <div class="body" class:under-settings={settingsOverChat} class:mobile-covered={!inShell && store.page === 'chat' && (mobileScreen !== 'chat' || mobileRecovery)} class:panel-maximized={(store.page === 'chat' || store.page === 'agents') && rightPanel.maximized && !rightPanel.floating && store.panelOpen} class:sidebar-folded={sidebarFolded} class:touring={tour && appViews.Onboarding.current !== undefined}>
    {#if !frameReady}
      <p class="empty boot" class:long={longStart !== undefined}>{longStart === undefined ? strings.app.loading : strings.app[longStart]}</p>
    {:else if earlyPairing}
      <!-- Pairing uses the phone's header and list slots above. -->
    {:else if wideRecovery}
      <div class="wide-recovery" data-testid="wide-recovery"><MobileConnect {store} onpaired={() => {}} /></div>
    {:else if store.page === 'settings' && !settingsOverChat}
      <!-- Settings alone: its layer below takes the page. -->
    {:else if store.connection === 'closed' && !store.core}
      {@render threadList()}
      <div class="notice framed">
        <h1>{strings.app.noEndpointTitle}</h1>
        <p class="muted">{strings.app.noEndpointBody}</p>
        <button type="button" class="primary" data-preload-view="settings" onclick={() => store.showSettings()}>
          {strings.app.openSettings}
        </button>
      </div>
    {:else}
      <!-- A phone's Mochis screen is their list, then one's conversation over it (AgentsRail.svelte), with no thread list.
           The card below stays one block across the 720 px line, so a window resized keeps the open mochi's sheet or form. -->
      {#if !(store.page === 'agents' && experimentOn('resident-agents') && narrow.current)}
        {@render threadList()}
      {/if}
      {#if store.page === 'agents' && experimentOn('resident-agents')}
      <!-- A desktop opens a mochi's conversation in the card beside the sidebar, which keeps the threads and lists the mochis at its head. -->
      {@render agentsCard()}
      {:else}
      {#if scrim.shown}
        <button
          type="button"
          class="scrim"
          class:closing={scrim.closing}
          aria-label={strings.common.close}
          use:scrim.attach
          onanimationend={scrim.end}
          onclick={() => (store.sidebarOpen = false)}
        ></button>
      {/if}
      {#if store.page === 'incidents' && store.incidentPage && experimentOn('incidents')}
        {@const projectId = store.incidentPage.projectId}
        <main><div class="thread-chat framed">
          <Deferred part={incidentsPage}>{#snippet children(IncidentsPage)}
            {#key store}{#key projectId}<IncidentsPage {store} {projectId} onopenthread={() => { mobileScreen = 'chat'; }} />{/key}{/key}
          {/snippet}</Deferred>
        </div></main>
      {:else if store.page === 'home' && contactsShown(store)}
        <!-- Contacts take the chat's card; the list column turns to its Contacts side (Sidebar.svelte). -->
        <main><div class="thread-chat framed">
          {#if contacts.HomePage}{#key store}<contacts.HomePage {store} />{/key}{:else}<p class="empty">{contacts.homeError || strings.app.loading}</p>{/if}
        </div></main>
      {:else}
      <main>
        <div class="thread-chat framed">
          <ChatCard {store} activity={inbox.open && (inShell || !narrow.current)} covered={chatCovered} {chatView} />
        </div>
        {#if !panelsAway && (terminalShown || terminalSlot.shown) && store.openThread && appViews.TerminalDrawer.current}
          {@const TerminalDrawer = appViews.TerminalDrawer.current}
          {#key store}
            {#key store.openThread.id}
              <TerminalDrawer {store} threadId={store.openThread.id} cwd={store.openThread.cwd}
                view={appViews.TerminalView.current}
                closing={terminalSlot.closing} attach={terminalSlot.attach} onexit={terminalSlot.end} />
            {/key}
          {/key}
        {:else if terminalShown && !panelsAway}<div class="cold-drawer framed">{@render loadingFrame("TerminalDrawer")}</div>
        {/if}
      </main>
      {#if !panelsAway && (panelShown || panelSlot.shown) && store.openThread && appViews.RightPanel.current}
        {@const RightPanel = appViews.RightPanel.current}
        {#key store}
          <RightPanel
            {store}
            panel={store.panel}
            still={panelStill}
            closing={panelSlot.closing}
            attach={panelSlot.attach}
            onexit={panelSlot.end}
          />
        {/key}
      {:else if panelShown && !panelsAway}<aside class="cold-panel framed" style:width={`${rightPanel.width}px`}>{@render loadingFrame("RightPanel")}</aside>
      {/if}
      {/if}
      <!-- Not keyed on the machine: the column lists every machine's contacts, and a new one would slide in again.
           Not on the Contacts page: the list column's Contacts side holds the same rows there. -->
      {#if contacts.ContactsRail && contactsShown(store) && !narrow.current && store.page !== 'home' && store.page !== 'incidents'}<contacts.ContactsRail {store} />{/if}
      {/if}
    {/if}
    <!-- One place for Settings at every width: a resize that turns it into a layer over the chat, or back, keeps it
         built, so its screens keep their history entries in the order they were opened. Its pages' list takes the
         thread list's column, connected or not. -->
    {#if booted && store.page === 'settings'}
      <div class="settings-layer" class:over={settingsOverChat}>
        {#if SettingsShell}<SettingsShell {store} onopenthread={() => { mobileScreen = 'chat'; }} />{:else}<p class="empty">{settingsLoadError || strings.app.loading}</p>{/if}
      </div>
    {/if}
  </div>

  {#if store.dropping}
    <DropOverlay kind={store.dropping} />
  {/if}

  <QuitHint {quitHint} />

  <!-- A missing or revoked phone pairing has its own recovery screen. -->
  <ErrorToast {store} pairingScreen={!inShell && (narrow.current || wideRecovery) && store.pairingRequired} inSight={documentVisible && store.page === 'chat' && (inShell || mobileScreen === 'chat') ? store.openThread?.id : null} onopen={() => { mobileScreen = 'chat'; }} />
  {#if inShell && store.canForceCoreRestart}
    <div class="toast-slot" use:toastSlot>
      <Notice icon={CircleAlert} tone="danger" floating role="alert" detail={strings.errors.coreUnresponsive} testid="core-recovery">
        {#snippet actions()}
          <button type="button" class="small" onclick={() => void store.forceCoreRestart()}>{strings.errors.forceCoreRestart}</button>
        {/snippet}
      </Notice>
    </div>
  {/if}
  <Toasts onerror={(error) => (store.error = errorText(error))} />
  <DictationElsewhere covered={chatCovered || panelCovers || (store.page === 'agents' && !agentsChat.shown)} onopen={() => { mobileScreen = 'chat'; if (panelCovers && narrow.current) store.panel.hide(); else if (panelCovers) rightPanel.maximized = false; }} />
  {#if (store.page === 'chat' || store.memoryStop) && appViews.MemoryCorner.current}{@const MemoryCorner = appViews.MemoryCorner.current}<MemoryCorner {store} chat={store.page === 'chat'} />{/if}
  {#if store.booted && featureOn('whip') && whipEntry.overlay}{@const WhipOverlay = whipEntry.overlay}<WhipOverlay {store} onerror={(error) => (store.error = errorText(error))} />{/if}
</div>

{#snippet loadingFrame(name?: AppView)}
  {#if name && appViews[name].failed}
    <p class="empty" role="alert">{strings.parts.failed} <button type="button" onclick={() => need(name)}>{strings.common.retry}</button></p>
  {:else}
    <p class="empty loading-notice" role="status" aria-busy="true">{strings.parts.loading}</p>
  {/if}
{/snippet}

<ContextMenu />
<MoveProjectPicker />
<MoveMachinePicker />
<DragGhost />
{#if tour && appViews.Onboarding.current}{@const Onboarding = appViews.Onboarding.current}<Onboarding {store} />{:else if appViews.PluginUpdateNotice.current}{@const PluginUpdateNotice = appViews.PluginUpdateNotice.current}<PluginUpdateNotice />{/if}
{#if appViews.TelemetryAsk.current}{@const TelemetryAsk = appViews.TelemetryAsk.current}<TelemetryAsk {store} covered={modal || store.paletteOpen} touring={tour} />{/if}
{#if appViews.PluginUiHost.current}{@const PluginUiHost = appViews.PluginUiHost.current}<PluginUiHost />{/if}
{#if appViews.ProjectPicker.current}{@const ProjectPicker = appViews.ProjectPicker.current}<ProjectPicker {store} />{:else if store.projectPickerOpen}<ColdOverlay />{/if}
<ConfirmDialog />
{#if store.imports && experimentOn('session-import')}
  {#if appViews.ImportDialog.current}{@const ImportDialog = appViews.ImportDialog.current}<ImportDialog {store} />{:else}<ColdOverlay />{/if}
{/if}
{#if threadExport.request && appViews.ExportThreadDialog.current}{@const ExportThreadDialog = appViews.ExportThreadDialog.current}{#key threadExport.request}<ExportThreadDialog {...threadExport.request} onclose={closeThreadExport} />{/key}{:else if threadExport.request}<ColdOverlay />{/if}
{#if snoozePicker.request && appViews.SnoozeDialog.current}{@const SnoozeDialog = appViews.SnoozeDialog.current}{#key snoozePicker.request}<SnoozeDialog {...snoozePicker.request} onclose={closeSnoozePicker} />{/key}{:else if snoozePicker.request}<ColdOverlay />{/if}
{#if agentMerge.request && appViews.AgentMergeDialog.current}
  {@const AgentMergeDialog = appViews.AgentMergeDialog.current}
  {#key agentMerge.request}<AgentMergeDialog {...agentMerge.request} onclose={closeAgentMerge} />{/key}
{:else if agentMerge.request}
  <ColdOverlay />
{/if}
{#if appViews.ConnectFlow.current}{@const ConnectFlow = appViews.ConnectFlow.current}<ConnectFlow {store} />{:else if store.connectDialog}<ColdOverlay />{/if}
{#if appViews.CommandPalette.current}{@const CommandPalette = appViews.CommandPalette.current}<CommandPalette {store} listShown={!inShell && narrow.current && mobileScreen !== 'chat'} onopen={() => { mobileScreen = 'chat'; }} />{:else if store.paletteOpen}<ColdOverlay />{/if}

<style>
  .app {
    display: flex;
    flex-direction: column;
    height: 100%;
    position: relative;
  }

  /* The whole app arriving is a fade: nothing inside it should look shifted. */
  .app.ready {
    animation: fade var(--dur-3) var(--ease-out-quint) var(--motion-lead);
  }

  /* Settings lays out as the body's own child, unless it covers the chat it was opened from. */
  .settings-layer { display: contents; }
  /* Settings over the chat it keeps: the chat is skipped like under the list, the layer takes the body's box. */
  .body.under-settings > :global(:not(.settings-layer)) { visibility: hidden; pointer-events: none; content-visibility: hidden; }
  .settings-layer.over { position: absolute; inset: 0; display: flex; min-height: 0; padding: inherit; box-sizing: border-box; }

  .body {
    display: flex;
    flex: 1;
    min-height: 0;
    position: relative;
  }

  main {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .cold-panel { flex: none; max-width: 45%; }
  .cold-drawer { min-height: 8rem; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .cold-panel { position: absolute; inset: 0; width: 100% !important; max-width: none; z-index: 5; }
  }

  /* A size container: the composer's docked cards cap themselves on this card's height (ThreadDecision), not the
     window's, so a drawer that takes half the window leaves the message box in view. */
  .thread-chat {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    container: chat / size;
  }

  /* The frame: the cards keep `--frame-gap` from the window's right and bottom
     edges and from each other. The list column on the left stands on the frame, so
     only a folded column (RailFrame) leaves the chat or Agents card a left gap
     to keep itself. */
  @media (min-width: 961px), (min-width: 721px) and (min-height: 501px), (min-width: 721px) and (pointer: fine) {
    .body {
      gap: var(--frame-gap);
      padding: 0 var(--frame-gap) var(--frame-gap) 0;
    }

    /* The list column climbs over the bar's band to the window's top; the bar
       starts right of it (`--bar-left`). */
    .body > :global(.rail) { margin-top: calc(-1 * var(--titlebar)); }
    /* On macOS, the traffic lights sit in the top-left corner over the list column or Settings nav. */
    .app.mac-edge .body > :global(.rail),
    .app.mac-edge .body :global(.settings > nav) { padding-top: var(--titlebar); }

    .body.sidebar-folded {
      padding-left: var(--frame-gap);
    }
  }

  /* Maximized, the panel takes the room and the chat column keeps none, not
     even its edge or the gap beside it. */
  .body.panel-maximized main {
    flex: none;
    width: 0;
    overflow: hidden;
    border: none;
    box-shadow: none;
    margin-right: calc(-1 * var(--frame-gap));
  }

  .boot {
    margin: auto;
  }
  .boot.long { max-width: 360px; padding: 0 24px; text-align: center; }

  .wide-recovery { flex: 1; min-width: 0; display: flex; overflow-x: hidden; overflow-y: auto; padding: 16px 24px; }
  .notice {
    flex: 1;
    min-width: 0;
    padding: 40px;
    text-align: center;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
  }

  .scrim {
    display: none;
  }

  /* The last frame before the process goes: nothing under the pointer answers. */
  .app.quitting {
    pointer-events: none;
    opacity: 0.6;
    transition: opacity var(--dur-2) var(--ease-out-quint);
  }

  .mobile-navigation-failed { display: none; }

  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    /* The navigation's place when its chunk did not load: it says so, with a retry. */
    .app:not(.shell) .mobile-navigation-failed { display: flex; grid-row: 1; grid-column: 1; align-items: center; gap: 10px; margin: 0; min-height: 60px; padding: max(8px, env(safe-area-inset-top)) max(12px, env(safe-area-inset-right)) 8px max(12px, env(safe-area-inset-left)); border-bottom: 1px solid var(--color-border); color: var(--color-danger); }
    .mobile-navigation-failed button { flex: none; min-height: 44px; padding: 0 14px; border-radius: var(--radius-md); }
    /* Safari scrolls the document to reveal a focused field even with overflow
       hidden. Anchor the app to the viewport so its header does not leave with it. */
    .app:not(.shell) { position: fixed; left: 0; right: 0; display: grid; grid-template-rows: auto minmax(0, 1fr) auto; grid-template-columns: minmax(0, 1fr); height: var(--app-height, 100dvh); top: var(--app-top, 0px); overflow: hidden; }
    .app:not(.shell) :global(.titlebar) { display: none; grid-row: 2; grid-column: 1; }
    .app:not(.shell) .body { grid-row: 2; grid-column: 1; }
    /* A settings page brings its own header, with the way back: one header a screen, never two stacked. */
    :global(:root.settings-detail-open) .app:not(.shell) > :global(.mobile-header) { display: none; }
    /* While Settings' home slides back in, its arrow answers from where it will stand (MobileSettings.svelte). */
    :global(:root.settings-home-coming) .app:not(.shell) > :global(.mobile-header) { display: flex; position: absolute; inset: 0 0 auto; z-index: 1; opacity: 0; pointer-events: none; }
    :global(:root.settings-home-coming) .app:not(.shell) > :global(.mobile-header > .back) { pointer-events: auto; }
    /* The header owns the top safe area; pages keep clear of the home indicator, unless the bottom bar (tabbed) does. */
    .app.off-chat:not(.tabbed) .body { padding-bottom: env(safe-area-inset-bottom, 0px); box-sizing: border-box; }
    /* Skips layout and paint of the chat streaming behind the list; its DOM, state and scroll stay as they were.
       Skipped content does not advance its animations, so the switch waits for the exits the cover started
       (a menu closing) to end, and lifts at once on return. */
    .body.mobile-covered { visibility: hidden; pointer-events: none; content-visibility: hidden; transition: content-visibility 0s var(--dur-whip) allow-discrete; }
    .scrim {
      display: block;
      position: fixed;
      inset: var(--titlebar) 0 0;
      z-index: 20;
      border: none;
      border-radius: 0;
      background: var(--color-scrim);
      height: auto;
      padding: 0;
      animation: fade var(--dur-2) var(--ease-out-quint) var(--motion-lead);
    }

    .scrim.closing {
      animation-name: fade-out;
      pointer-events: none;
    }
  }
</style>
