import { PLUGIN_ADD_SECTION, parseGroupRelayUrl, type QuotaAlert, type ThreadId } from '@boite/contracts';
import { mobileApp } from '../shell-platform';
import { copyByCommand } from '../clipboard';
import { servesThisPage } from '../endpoint';
import {
  notificationCore,
  pushCovers,
  pushHomeClient,
  pushPreferences,
  readPushHome,
  readNotificationKinds,
  deviceKind,
  reconcileDecisions,
  withdrawDecision,
  readNotifications,
  requestNotificationPermission,
  samePushPreferences,
  sendNotification,
  shouldNotify,
  toastFor,
  limitToast,
  limitsKey,
  writeNotificationKinds,
  writeNotifications,
  type NotifyKind
} from '../notify';
import { PUSH_ENABLED_KEY } from '../pwa';
import type { Client } from '../client';
import { experimentOn } from '../experiments.svelte';
import type { DropKind } from '../native-drop';
import { AGENTS_SIDEBAR_MAX, clampSidebar, SIDEBAR_DEFAULT, writeLayout } from '../prefs';
import { rightPanel, type BoundPanel } from '../right-panel.svelte';
import { strings } from '../strings';
import type { Page, SettingsTab, Store } from '../store.svelte';
import type { StoreContext } from './context';
import { contactsShown } from '../contacts-rail.svelte';

/** The switch and its kinds are this device's whichever machine is shown: one state every Store's Layout reads. */
const device = $state({ on: readNotifications(), kinds: readNotificationKinds() });

/** The Store on screen, set by the workspace; without one, a Store says a device notice itself. */
let noticeStore: (() => Pick<Store, 'deviceNotice'>) | null = null;

/** Where a notice about the whole device goes, whichever machine's Store found it: the view on screen. */
export function showDeviceNotices(pick: (() => Pick<Store, 'deviceNotice'>) | null): void {
  noticeStore = pick;
}

/** What the window shows around the chat: the page, the sidebar, the palette, the panel, the toasts. */
/** What opens over an agent's conversation: its settings, or its brain (instructions and memory). */
export type AgentPane = 'settings' | 'brain';

export class Layout {
  projectPickerOpen = $state(false);
  /** Toasts for threads the user is not looking at, from every machine: the device's switch. */
  get notifications(): boolean { return device.on; }
  set notifications(value: boolean) { device.on = value; }
  /** The kinds of toast and push this device keeps, under that switch. */
  get notificationKinds(): NotifyKind[] { return device.kinds; }
  /** The command palette, `Ctrl+K`. */
  paletteOpen = $state(false);
  /** Set by the palette's Rename: the chat header opens its title field and clears it. */
  renameRequested = $state(false);
  /** The find bar over the open thread, and a count each ask bumps so a second Ctrl+F refocuses it. */
  findOpen = $state(false);
  findRequest = $state(0);
  messageSearchJump = $state<{ threadId: string; messageId: string; query: string } | null>(null);
  /** Bumped to open the draft's project dropdown from the keyboard. */
  projectChoiceRequest = $state(0);
  /** A composer chord asked from the palette, with a serial each ask bumps: the open composer runs it once. */
  composerRequest = $state<{ command: 'stash' | 'send-and-draft'; pending: boolean }>({ command: 'stash', pending: false });
  page = $state<Page>('chat');
  settingsTab = $state<SettingsTab>('home');
  /** A settings card requested before its lazy page exists, with a fresh key for repeated asks. */
  /** The card Settings scrolls to; `flash` lights it up once, for a settings card that pointed at it. */
  settingsSection = $state<{ id: string; request: number; flash?: boolean; project?: string } | null>(null);
  /** Counts the openings asked on this store's machine (`showSettings`'s `here`), 0 after any other. */
  settingsHere = $state(0);
  /** The phone drawer. */
  sidebarOpen = $state(false);
  /** The desktop sidebar's remembered folded state. */
  sidebarCollapsed = $state(false);
  /** Ctrl+S or the palette asked for the column while it had nothing to list yet (lib/list-absent.ts): it stays for the session. */
  listAsked = $state(false);
  sidebarWidth = $state(SIDEBAR_DEFAULT);
  /** Optional width chosen specifically on the Mochis page, kept separate so it never alters the thread list. */
  agentsSidebarWidth = $state<number | null>(null);
  /** What a drag from the system over the window would do: add a project or attach files. */
  dropping = $state<DropKind | false>(false);
  search = $state('');
  /** The agent an outside link asked the Agents page to open, with a fresh key for repeated asks; the page takes it once. */
  agentsTarget = $state<{ agentId: string; request: number; pane?: AgentPane } | null>(null);
  /** The repository a plugin card asked Settings > Plugins to read, with a fresh key for repeated asks; the page takes it once. */
  pluginSource = $state<{ url: string; ref: string | null; request: number } | null>(null);
  /** The contact the Contacts page shows, by core id; null shows the page that adds one. */
  contact = $state<string | null>(null);

  constructor(private readonly ctx: StoreContext) {}

  // -------------------------------------------------------------------------
  // Layout
  // -------------------------------------------------------------------------

  #saveLayout(): void {
    writeLayout({
      sidebarWidth: this.sidebarWidth,
      sidebarCollapsed: this.sidebarCollapsed,
      ...(this.agentsSidebarWidth !== null ? { agentsSidebarWidth: this.agentsSidebarWidth } : {})
    });
  }

  setSidebarWidth(width: number): void {
    this.sidebarWidth = clampSidebar(width);
    this.#saveLayout();
  }

  setAgentsSidebarWidth(width: number | null): void {
    this.agentsSidebarWidth = width === null ? null : clampSidebar(width, AGENTS_SIDEBAR_MAX);
    this.#saveLayout();
  }

  /** `absent`: the desktop draws no column yet, so the first ask shows it unfolded instead of flipping a state nobody sees. */
  toggleSidebar(absent = false): void {
    if (absent) this.listAsked = true;
    this.sidebarCollapsed = absent ? false : !this.sidebarCollapsed;
    this.#saveLayout();
  }

  async copy(text: string, options?: { reportFailure?: boolean; within?: HTMLElement }): Promise<boolean> {
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    const navigation = this.ctx.threads.openGeneration;
    try {
      const clipboard = navigator.clipboard;
      if (clipboard) {
        await clipboard.writeText(text);
        return true;
      }
      if (copyByCommand(text, options?.within)) return true;
    } catch {
      // Report the failure below if the view still owns the action.
    }
    if (options?.reportFailure !== false && this.ctx.client === client && this.ctx.clientGeneration === clientGeneration && this.ctx.threads.openGeneration === navigation)
      this.ctx.store.reportError(strings.errors.clipboard, 'minor');
    return false;
  }

  // -------------------------------------------------------------------------
  // Navigation
  // -------------------------------------------------------------------------

  /**
   * Settings open on the computer the window runs on. `here` is for a shortcut from something
   * of this machine (a project's worktrees, an agent's request, a limit alert): the page opens on this store's machine.
   * `project` names the project a shortcut came from, for a section that is not that project's own.
   */
  showSettings(tab: SettingsTab = 'home', section: string | null = null, options: { flash?: boolean; here?: boolean; project?: string } = {}): void {
    this.ctx.threads.invalidateNavigation();
    this.settingsTab = tab;
    this.settingsSection = section === null
      ? null
      : { id: section, request: (this.settingsSection?.request ?? 0) + 1, ...(options.flash ? { flash: true } : {}), ...(options.project ? { project: options.project } : {}) };
    this.settingsHere = options.here ? this.settingsHere + 1 : 0;
    this.page = 'settings';
    if (tab === 'resources') void this.ctx.store.refreshResources();
  }

  /**
   * Settings > Plugins with `source` read, as a plugin card's Preview asks
   * (`boite plugin add`). A file or folder page goes in as the link itself,
   * so the core settles where its `<ref>/<path>` ends; any other ref is exact.
   */
  showPluginPreview(source: { url: string; ref: string | null; page?: string }): void {
    const asked = source.page === undefined ? { url: source.url, ref: source.ref } : { url: source.page, ref: null };
    this.pluginSource = { ...asked, request: (this.pluginSource?.request ?? 0) + 1 };
    this.showSettings('plugins', PLUGIN_ADD_SECTION, { flash: true });
  }

  /**
   * On leaving a mochi, return to the last ordinary chat.
   */
  showChat(): void {
    this.ctx.threads.invalidateNavigation();
    this.page = 'chat';
    if (this.#readAgain('chat')) return;
    const open = this.ctx.threads.openThread;
    if (!open?.agentSessionId) return;
    const back = this.ctx.threads.lastChatThreadId;
    const row = back ? this.ctx.threads.threads.find(t => t.id === back && !t.archived) : undefined;
    if (row) void this.ctx.store.open(row.id);
    else void this.ctx.projects.openWhereLeft();
  }

  /**
   * The Agents page is an experiment: with it off, nothing leads there.
   * `agentId` opens that agent's thread there; `pane` opens its settings or
   * its brain over the conversation.
   */
  showAgents(agentId: string | null = null, pane?: AgentPane): void {
    if (!experimentOn('resident-agents')) return;
    this.ctx.threads.invalidateNavigation();
    if (agentId) this.agentsTarget = { agentId, request: (this.agentsTarget?.request ?? 0) + 1, ...(pane ? { pane } : {}) };
    this.page = 'agents';
    this.sidebarOpen = false;
    if (!agentId) this.#readAgain('agents');
  }

  /**
   * A reread given up on the way (another page opened during a reconnect)
   * leaves the conversation this page shows again a copy that may predate the
   * gap: it is read again. True when this page's conversation is being read.
   */
  #readAgain(page: 'chat' | 'agents'): boolean {
    const open = this.ctx.threads.openThread, s = this.ctx.store;
    if (!open || this.ctx.threads.pageOf(open) !== page || s.connection !== 'ready' || s.caughtUp) return false;
    void s.open(open.id, false);
    return true;
  }

  /** A null project opens all projects. The source disambiguates a selection there. */
  incidentPage = $state<{ projectId: string | null; incidentId?: number; source?: string; filter?: string } | null>(null);

  showIncidents(projectId: string | null = null, incidentId?: number, scope?: { source?: string; filter?: string }): void {
    if (!experimentOn('incidents') || projectId === '') return;
    if (projectId === null && incidentId !== undefined && !scope?.source) return;
    if (incidentId !== undefined && (!Number.isSafeInteger(incidentId) || incidentId < 1)) return;
    this.ctx.threads.invalidateNavigation();
    this.incidentPage = { projectId, incidentId, source: scope?.source, filter: scope?.filter };
    this.page = 'incidents';
    this.sidebarOpen = false;
  }

  /** The Contacts page: one contact, or with none the way to add one. An experiment too: with it off, nothing leads there. */
  showHome(contact: string | null = null): void {
    if (!contactsShown(this.ctx.store)) return;
    this.ctx.threads.invalidateNavigation();
    this.contact = contact;
    this.page = 'home';
    this.sidebarOpen = false;
  }

  /** The right panel of the thread that is open, surfaces and all. */
  get panel(): BoundPanel {
    const s = this.ctx.store;
    return rightPanel.for(s.openThread ? s.threadKey(s.openThread.id) : null);
  }

  /** Whether that panel is showing. The chat header's button reads it. */
  get panelOpen(): boolean {
    return this.ctx.store.panel.isOpen;
  }

  /**
   * The header's Panel button: the panel itself, open or shut. An empty panel
   * opens on the surface this device starts with, else on its launcher.
   */
  togglePanel(): void {
    const s = this.ctx.store;
    s.panel.toggle(s.openProject?.repository !== false);
  }

  // -------------------------------------------------------------------------
  // Notifications
  // -------------------------------------------------------------------------

  /** A replay shares the same delivery. Withdrawal waits for that delivery to finish. */
  #notices = new Map<string, Promise<void>>();

  /** A relay shares its host's origin, but never its thread or decision IDs. */
  #route() {
    const s = this.ctx.store;
    const relay = s.endpointUrl ? parseGroupRelayUrl(s.endpointUrl) : null;
    const origin = !relay && s.endpointUrl ? new URL(s.endpointUrl).origin : undefined;
    const core = relay?.coreId ?? notificationCore(s);
    return { origin, core, viaGroup: !!relay || (core !== undefined && s.group !== null && origin !== location.origin) };
  }

  reconcile(current: () => boolean): void {
    const s = this.ctx.store;
    const { origin, core } = this.#route();
    void reconcileDecisions(origin, core, id => !current() ||
      [s.pendingQuestions, s.pendingPermissions, s.pendingSecrets].some(rows => rows.some(row => row.id === id)));
  }

  withdraw(threadId: string, requestId: string): void {
    const s = this.ctx.store;
    const { origin, core } = this.#route();
    const key = s.threadKey(threadId);
    const pending = this.#notices.get('request-' + requestId);
    void Promise.resolve(pending).then(() => withdrawDecision(key, origin, core, requestId));
  }

  notify(kind: NotifyKind, threadId: ThreadId, detail: string | null | (() => Promise<string | null>), eventId?: string, requestId?: string): void {
    kind = deviceKind(kind);
    if (eventId && this.#notices.has(eventId)) return;
    const s = this.ctx.store;
    const go = shouldNotify({
      kind,
      threadId,
      openThreadId: s.visible && s.page === 'chat' ? s.openThread?.id ?? null : null,
      focused: typeof document !== 'undefined' && document.hasFocus() && document.visibilityState === 'visible',
      enabled: readNotifications(),
      kinds: readNotificationKinds()
    });
    if (!go) return;
    const title = s.threads.find((t) => t.id === threadId)?.title ?? strings.app.name;
    const { origin, core, viaGroup } = this.#route();
    const key = s.threadKey(threadId);
    const delivered = (async () => {
      // A push already brings this one to the device: this page's core, or a member forwarding to the device's push home.
      if (await pushCovers(origin, viaGroup)) return;
      const body = typeof detail === 'function' ? await detail().catch(() => null) : detail;
      if (kind === 'direct' && !body) return;
      if (!await sendNotification({ ...toastFor(kind, key, title, body), ...(requestId ? { requestId } : {}), coreThreadId: threadId, origin, ...(core === undefined ? {} : { core }) })) this.notificationsUnavailable();
    })();
    if (eventId) {
      this.#notices.set(eventId, delivered);
      if (this.#notices.size > 2048) this.#notices.delete(this.#notices.keys().next().value!);
    }
  }

  /**
   * A limit alert, whatever is on screen: it belongs to no thread. A click
   * opens Settings, Limits, on the machine that sent it.
   */
  notifyLimit(alert: QuotaAlert): void {
    if (!readNotifications() || !readNotificationKinds().includes('limits')) return;
    const s = this.ctx.store;
    const { origin, core, viaGroup } = this.#route();
    void (async () => {
      if (await pushCovers(origin, viaGroup)) return;
      if (!await sendNotification({ ...limitToast(alert, limitsKey(s.machineId)), origin, ...(core === undefined ? {} : { core }) })) this.notificationsUnavailable();
    })();
  }

  /** The switch of the Background card; the platform prompt comes with the first turn-on. */
  async setNotifications(enabled: boolean): Promise<void> {
    this.notifications = enabled;
    writeNotifications(enabled);
    this.syncPushKinds();
    if (!enabled) return;
    const answer = await requestNotificationPermission();
    if (answer === 'unavailable') this.notificationsUnavailable();
    else if (answer === 'denied') this.deviceNotice(() => strings.settings.notificationsDenied);
  }

  /**
   * The desktop shell cannot show a toast on this machine (a Linux desktop
   * without `notify-send`): the switch goes off and the user hears it once,
   * rather than a switch that stays on and shows nothing. The switch is the
   * device's, so the view on screen hears it, even when a machine in the
   * background tried to send.
   */
  private notificationsUnavailable(): void {
    if (!readNotifications()) return;
    this.notifications = false;
    writeNotifications(false);
    this.syncPushKinds();
    this.deviceNotice(() => strings.settings.notificationsUnavailable);
  }

  /** Said once and minor: the switch already went off, so the card clears itself instead of staying over the page. */
  private deviceNotice(text: () => string): void {
    (noticeStore?.() ?? this.ctx.store).deviceNotice(text, 'minor');
  }

  /** One kind's switch, under the main one. */
  setNotificationKind(kind: NotifyKind, on: boolean): void {
    const kinds = readNotificationKinds().filter((k) => k !== kind);
    writeNotificationKinds(on ? [...kinds, kind] : kinds);
    device.kinds = readNotificationKinds();
    this.syncPushKinds();
  }

  /**
   * The core sends this device's pushes, so it hears the device's choice: the
   * push home, the machine holding the subscription, whichever one is shown.
   * A subscription older than that record goes by the shown machine when it
   * may hold it. The phone's settings screen checks again on `push.status`.
   */
  private syncPushKinds(): void {
    try {
      if (localStorage.getItem(PUSH_ENABLED_KEY) !== 'on') return;
    } catch {
      return;
    }
    const home = readPushHome();
    const client = home !== null ? pushHomeClient(home) : this.mayHoldPush() ? this.ctx.store.client : null;
    void client?.call('push.kinds', pushPreferences()).catch(() => undefined);
  }

  /**
   * On a paired device, once its core answers: a subscription saved before a
   * kind existed (Limits) lacks it, so the device's choice is sent again. The
   * Phone app settings do the same when they open.
   */
  checkPushKinds(client: Pick<Client, 'call'>): void {
    try {
      if (localStorage.getItem(PUSH_ENABLED_KEY) !== 'on') return;
    } catch {
      return;
    }
    const home = readPushHome();
    if (home !== null ? home !== (this.ctx.store.endpointUrl ?? '') : !this.mayHoldPush()) return;
    void client.call('push.status', {}).then((result) => {
      if (result.subscribed && !samePushPreferences(result)) return client.call('push.kinds', pushPreferences());
    }).catch(() => undefined);
  }

  /** The shown machine is one this page subscribes on: the one serving it, or any on the Android app's page. */
  private mayHoldPush(): boolean {
    const s = this.ctx.store;
    const relay = s.endpointUrl === null ? null : parseGroupRelayUrl(s.endpointUrl);
    if (relay !== null && servesThisPage(relay.member)) return false;
    return mobileApp() || !s.endpointUrl || servesThisPage(s.endpointUrl);
  }
}
