import { untrack } from 'svelte';
import { startDiagnosticsReport } from './diagnostics-report';
import { RpcErrorCode, type AgentShape, type Message, type MessageId, type RpcParams, type ThreadId, type ThreadSummary } from '@boite/contracts';
import type { Client } from './client';
import { hasUnsentDraft } from './composer-queue';
import { RpcFailure, wasClosed, wasDropped, wasUnreachable } from './rpc-error';
import { strings } from './strings';
import { followDesktopOf } from './experiments';
import { modelFavorites } from './model-favorites.svelte';
import { readLayout, readPrefs } from './prefs';
import { watchIncognito } from './store/incognito.svelte';
import { watchPanelApps } from './panel-apps.svelte';
import { watchIdlePreloads } from './store/thread-preload-watch.svelte';
import { markRead as markThreadsRead } from './store/mark-read';
import type { Accounts } from './store/accounts.svelte';
import type { Composer } from './store/composer.svelte';
import type { Connection } from './store/connection.svelte';
import { StoreContext } from './store/context';
import type { Delegation } from './store/delegation.svelte';
import { listen } from './store/events';
import { loadAttachments } from './store/reading-pages.svelte';
import { releaseOlder } from './store/live-end';
import type { Imports } from './store/imports.svelte';
import type { Layout } from './store/layout.svelte';
import type { Models } from './store/models.svelte';
import type { Pairing } from './store/pairing.svelte';
import type { Projects } from './store/projects.svelte';
import type { HeldSecrets, Requests } from './store/requests.svelte';
import type { CoreSettings } from './store/settings.svelte';
import type { Terminals } from './store/terminals.svelte';
import type { DisplayImages } from './store/display-images';
import type { Threads } from './store/threads.svelte';
import type { Workbench } from './store/workbench.svelte';
import type { Workflows } from './store/workflows.svelte';
import type { Draft } from './store/types';

export type Page = 'chat' | 'settings' | 'agents' | 'home' | 'incidents';
export type { SettingsTab } from './settings-tabs';
export type { Choice, Draft, FileAnswer, LoginState, PickPatch } from './store/types';

/** What the toast says, and how long it stays. */
type ShownError = { operation?: string; threadId?: string | null; message: () => string /* read when shown: it follows the language */; severity: 'minor' | 'major'; offline: boolean; unreachable?: boolean; device?: true };

/**
 * The state of one machine's UI and every action on it, the object components
 * read. It holds no domain logic of its own: each property and method below
 * reads or calls the part of `store/` that owns it, which keeps the `$state`
 * of that part reactive through these accessors. The parts call each other's
 * public methods through this facade, so a spy on the Store sees them.
 */
export class Store {
  readonly #ctx = new StoreContext(this);
  machineId = '';
  visible = $state(true);
  #errors = $state.raw<ShownError[]>([]);
  get #error(): ShownError | undefined { return this.#errors.at(-1); }
  get errorThreadId(): string | null { return this.#error?.threadId ?? null; }
  set errorThreadId(value: string | null) {
    if (this.#error) this.#errors = [...this.#errors.slice(0, -1), { ...this.#error, threadId: value }];
  }

  get error(): string | null { return this.#error?.message() ?? null; }
  /** The error is a notice about this device (`deviceNotice`), not about the machine: Machines and updates leaves it to the toast. */
  get errorDevice(): boolean { return this.#error?.device === true; }
  get errorSeverity(): 'minor' | 'major' { return this.errorOffline ? 'minor' : this.#error?.severity ?? 'major'; }
  /** Hidden while the offline state or a saved copy shows; a machine that never answered, with no copy found, shows its toast. */
  get errorOffline(): boolean { return (this.#error?.offline || (this.#error?.unreachable === true && (this.offlineCopy || this.#ctx.connection.startup.reading > 0))) ?? false; }
  set error(value: string | null) { this.#raise(value === null ? null : { message: () => value, severity: 'major', offline: false }); }
  #raise(entry: ShownError | null): void {
    // Reporting a failed draft write must not subscribe the write effect to the notices it raises.
    this.#errors = untrack(() => {
      if (!entry) return this.#errors.slice(0, -1);
      const remaining = this.#errors.filter(old => entry.operation ? old.operation !== entry.operation
        : old.operation || old.message() !== entry.message());
      return [...remaining.slice(-19), entry];
    });
  }

  /** Only the operation that recovered may withdraw its notice. The log remains untouched. */
  recovered(operation: string): void {
    const cleared = (entry: ShownError) => entry.operation === operation || (operation === 'connection' && entry.offline);
    const errors = untrack(() => this.#errors);
    if (errors.some(cleared)) this.#errors = errors.filter(entry => !cleared(entry));
  }

  threadFailure(threadId: string, turnId: string, title: string): void {
    this.#raise({ message: () => title, severity: 'major', offline: false, threadId, operation: 'turn:' + turnId });
  }

  /** A conversation in sight says its failed turns itself, on their error cards. */
  failuresSeen(threadId: string): void {
    const seen = (entry: ShownError) => entry.threadId === threadId && entry.operation?.startsWith('turn:');
    const errors = untrack(() => this.#errors);
    if (errors.some(seen)) this.#errors = errors.filter(entry => !seen(entry));
  }

  /** A notice about this device shown on this machine's view, read again when the app's language changes. */
  deviceNotice(text: () => string, severity: 'minor' | 'major' = 'major'): void { this.#raise({ message: text, severity, offline: false, device: true }); }

  /**
   * Only explicitly minor action failures expire; unknown failures remain
   * visible. A call that failed because its machine is gone says only what the
   * machine's offline state already shows, so it is minor too, and so is a
   * machine out of reach whose saved copy shows and says so (`errorOffline`).
   */
  reportError(error: unknown, severity: 'minor' | 'major' = 'major', operation?: string): void {
    const offline = wasClosed(error) || (wasDropped(error) && this.connection !== 'ready');
    this.#raise({ operation: operation ?? (offline ? 'connection' : undefined), message: () => this.#ctx.reason(error), severity: offline ? 'minor' : severity, offline, ...(wasUnreachable(error) ? { unreachable: true } : {}) });
  }

  threadKey(id: string): string { return this.machineId ? JSON.stringify([this.machineId, id]) : id; }

  get client(): Client | null { return this.#ctx.client; }
  get clientGeneration(): number { return this.#ctx.clientGeneration; }
  get navigationGeneration(): number { return this.#ctx.threads.navigationGeneration; }
  /** `navigationGeneration` without the moves the app makes alone (`automatic`): a pending tap gives way only to the user's. */
  get userNavigation(): number { return this.#ctx.threads.navigationGeneration - this.#automaticMoves; }
  #automaticMoves = 0;
  #moving = false;
  /** Runs `move`, a landing the app chooses alone: what it navigates synchronously is not the user's. */
  automatic<T>(move: () => T): T {
    const outer = !this.#moving, before = this.#ctx.threads.navigationGeneration;
    this.#moving = true;
    try { return move(); } finally {
      if (outer) {
        this.#moving = false;
        this.#automaticMoves += this.#ctx.threads.navigationGeneration - before;
      }
    }
  }
  get shared() { return this.#ctx.shared; }
  get serverUpdater() { return this.#ctx.serverUpdater; }
  /** The draft preparation whose new worktree exists now, or null. */
  preparedFolder(draft: Draft | null): string | null { return this.#ctx.draftStartup.preparedFolder(draft); }
  goingUp(data: string): { sent: number; total: number } | null { return this.#ctx.draftStartup.uploads.going(data); }

  // -------------------------------------------------------------------------
  // Wiring
  // -------------------------------------------------------------------------

  attach(client: Client, keepStartup = false): void {
    const ctx = this.#ctx;
    if (!keepStartup) { this.detach(); this.#errors = []; }
    ctx.threads.readingThreads.clear();
    ctx.displayImages.clear();
    this.readingPositions.clear();
    ctx.composer.pendingSends.clear();
    ctx.composer.staged = {};
    this.logins = {};
    ctx.accounts.loginChanges.clear();
    this.terminalThreads = [];
    this.loginTerminals = [];
    ctx.client = client;
    ctx.models.resetProbed(keepStartup);
    ctx.models.probeEpoch++;
    ctx.models.probeAttempts.clear();
    ctx.models.forgetConfirmed();
    ctx.models.probeTimes.clear();
    ctx.models.effortAttempts.clear();
    ctx.models.probeRequests.clear();
    this.probingModels = [];
    this.connection = client.state;
    this.prefs = readPrefs();
    const layout = readLayout();
    this.sidebarWidth = layout.sidebarWidth;
    this.agentsSidebarWidth = layout.agentsSidebarWidth ?? null;
    this.sidebarCollapsed = layout.sidebarCollapsed;
    listen(ctx, client);
    ctx.off.push(modelFavorites.register(ctx.models.favoritesTarget));
    ctx.off.push(ctx.sync.watch());
    ctx.off.push(ctx.draftStartup.watch());
    ctx.off.push(watchIncognito(ctx));
    if (typeof __BOITE_HAS_PANEL_APPS__ === 'undefined' || __BOITE_HAS_PANEL_APPS__) ctx.off.push(watchPanelApps(this, client));
    ctx.off.push(watchIdlePreloads(ctx));
    ctx.off.push(ctx.threads.readingWeights.watch());
    // Each machine hears about this window's own failures. Unit tests drive
    // fake timers through stores by the hundred, so the reporter stays out of them.
    if (import.meta.env.MODE !== 'test') ctx.off.push(startDiagnosticsReport(client));
  }
  detach(): void {
    const ctx = this.#ctx;
    ctx.threads.releaseCaches(this.machineId);
    ctx.displayImages.clear();
    ctx.shared.reset();
    ctx.requests.resetSecrets();
    ctx.clientGeneration++;
    ctx.settings.brainCommands = [];
    ctx.models.flushModels();
    // A write still waiting for its page would land after the machine went.
    ctx.threads.snapshots.stop();
    ctx.connection.startup.stop();
    void this.automatic(() => ctx.threads.unsubscribe());
    ctx.threads.loadingThreadId = null;
    this.retitling = [];
    ctx.serverUpdater.reset();
    ctx.terminals.dropSessions();
    ctx.drafts.stop();
    ctx.sync.stop();
    ctx.workbench.resetMemory();
    ctx.delegation.coordinationEpoch++;
    this.coordination = null;
    this.coordinationDirectory = null;
    this.coordinationLoading = false;
    this.coordinationError = null;
    ctx.delegation.delegationEpoch++;
    ctx.delegation.delegationSelectionEpoch++;
    ctx.delegation.delegationConfigureEpoch++;
    this.delegation = null;
    this.delegationThread = null;
    this.delegationSelectedAgentId = null;
    this.delegationLoading = false;
    this.delegationError = null;
    ctx.workflows.reset();
    for (const off of ctx.off) off();
    ctx.off = [];
    ctx.composer.inputBoundaries = {};
    ctx.client = null;
    ctx.connection.threadListIssue = null;
    ctx.threads.subscribedThreadId = null;
    ctx.delegation.delegationSubscribedThreadId = null;
  }
  // -------------------------------------------------------------------------
  // Connection: store/connection.svelte.ts
  // -------------------------------------------------------------------------

  get connection() { return this.#ctx.connection.connection; }
  get threadListIssue() { return this.#ctx.connection.threadListIssue; }
  set connection(value) { this.#ctx.connection.connection = value; }
  /** What the page draws of `connection`: a cut under a second is not told. */
  get connectionShown() { return this.#ctx.connection.shown.current; }
  get returns() { return this.#ctx.connection.returns; }
  get caughtUp() { return this.#ctx.connection.caughtUp; }
  get core() { return this.#ctx.connection.core; }
  set core(value) { this.#ctx.connection.core = value; }
  get clockOffset() { return this.#ctx.connection.clockOffset; }
  get principal() { return this.#ctx.connection.principal; }
  set principal(value) { this.#ctx.connection.principal = value; }
  get link() { return this.#ctx.connection.link; }
  get endpointUrl() { return this.#ctx.connection.endpointUrl; }
  set endpointUrl(value) { this.#ctx.connection.endpointUrl = value; }
  get attached() { return this.#ctx.connection.attached; }
  get paired() { return this.#ctx.connection.paired; }
  get pairingRequired() { return this.#ctx.connection.pairingRequired; }
  set paired(value) { this.#ctx.connection.paired = value; }
  get localCore() { return this.#ctx.connection.localCore; }
  set localCore(value) { this.#ctx.connection.localCore = value; }
  get canForceCoreRestart() { return this.#ctx.connection.recovery.canForceRestart; }
  forceCoreRestart() { return this.#ctx.connection.recovery.forceRestart(); }
  get localEndpointUrl() { return this.#ctx.connection.localEndpointUrl; }
  set localEndpointUrl(value) { this.#ctx.connection.localEndpointUrl = value; }
  get environments() { return this.#ctx.connection.environments; }
  set environments(value) { this.#ctx.connection.environments = value; }
  get machineStates() { return this.#ctx.connection.machineStates; }
  set machineStates(value) { this.#ctx.connection.machineStates = value; }
  get booted() { return this.#ctx.connection.booted; }
  get startupListPainted() { return this.#ctx.connection.startup.painted; }
  /** What shows of this machine is the copy kept on this device, under its cached identity, with no hello yet: read-only. */
  get offlineCopy() { return this.#ctx.connection.startup.identity !== null && this.#ctx.connection.connection !== 'ready'; }
  /** A page read from the copy, still shown after the hello until the machine's page replaces it: read-only too. */
  fromCopy(threadId: string): boolean { return this.#ctx.connection.startup.copied.has(threadId); }
  get offlineCopyNotice() { return this.offlineCopy && this.#ctx.connection.startup.overdue; } // Shown past `COPY_NOTICE_MS`: the notice says so.
  copyAsOf(threadId: string | undefined): number | undefined { return this.#ctx.connection.startup.asOf(threadId); }
  get startupProjectIdentity() { return this.#ctx.connection.startup.projectIdentity; }
  get startupCoreId() { return this.#ctx.connection.startup.identity?.machine; }
  get startupHistory() { return this.#ctx.connection.startup.history; }
  rememberStartupHistory(projects: readonly string[], rows: ThreadSummary[]): void { this.#ctx.connection.startup.rememberHistory(projects, rows); }
  rememberStartupList(): void { this.#ctx.connection.startup.changed(); }
  purgeLocalSnapshots(keep?: ReadonlySet<string>): Promise<void> { return this.#ctx.connection.startup.purgeLocal(keep); }
  set booted(value) { this.#ctx.connection.booted = value; }
  get owner(): boolean { return this.#ctx.connection.owner; }
  get addsProjects(): boolean { return this.#ctx.connection.addsProjects; }
  get pickerAvailable(): boolean { return this.#ctx.connection.pickerAvailable; }

  suspend(...args: Parameters<Connection['suspend']>) { return this.#ctx.connection.suspend(...args); }
  connectEndpoint(...args: Parameters<Connection['connectEndpoint']>) { return this.#ctx.connection.connectEndpoint(...args); }
  /** A remembered machine the boot has not reached: drawn from this device's copy, with no client and no request. */
  previewEndpoint(endpoint: Parameters<Connection['connectEndpoint']>[0]): Promise<boolean> {
    this.#ctx.connection.endpointUrl = endpoint.url;
    return this.#ctx.connection.startup.preview(endpoint);
  }
  boot(...args: Parameters<Connection['boot']>) { return this.#ctx.connection.boot(...args); }
  keepShellCopy(...args: Parameters<Connection['keepShellCopy']>) { return this.#ctx.connection.keepShellCopy(...args); }
  connect(...args: Parameters<Connection['connect']>) { return this.#ctx.connection.connect(...args); }
  connectTo(...args: Parameters<Connection['connectTo']>) { return this.#ctx.connection.connectTo(...args); }
  switchEnvironment(...args: Parameters<Connection['switchEnvironment']>) { return this.#ctx.connection.switchEnvironment(...args); }
  forgetEnvironment(...args: Parameters<Connection['forgetEnvironment']>) { return this.#ctx.connection.forgetEnvironment(...args); }
  pairWith(...args: Parameters<Connection['pairWith']>) { return this.#ctx.connection.pairWith(...args); }
  useLocalCore(...args: Parameters<Connection['useLocalCore']>) { return this.#ctx.connection.useLocalCore(...args); }
  reload(...args: Parameters<Connection['reload']>) { return this.#ctx.connection.reload(...args); }
  retryThreadList() { return this.#ctx.connection.retryThreadList(); }

  // -------------------------------------------------------------------------
  // Pairing: store/pairing.svelte.ts
  // -------------------------------------------------------------------------

  get deviceInvite() { return this.#ctx.pairing.deviceInvite; }
  set deviceInvite(value) { this.#ctx.pairing.deviceInvite = value; }
  get sessions() { return this.#ctx.pairing.sessions; }
  set sessions(value) { this.#ctx.pairing.sessions = value; }

  addDevice() { return this.#ctx.pairing.addDevice(); }
  closeDeviceInvite() { return this.#ctx.pairing.closeDeviceInvite(); }
  cancelDeviceInvite() { return this.#ctx.pairing.cancelDeviceInvite(); }
  revokeDevice(id: string) { return this.#ctx.pairing.revokeDevice(id); }
  loadSessions(...args: Parameters<Pairing['loadSessions']>) { return this.#ctx.pairing.loadSessions(...args); }
  revokeSession(...args: Parameters<Pairing['revokeSession']>) { return this.#ctx.pairing.revokeSession(...args); }
  get group() { return this.#ctx.pairing.group; }
  set group(value) { this.#ctx.pairing.group = value; }
  get groupKnown() { return this.#ctx.pairing.groupKnown; }
  set groupKnown(value) { this.#ctx.pairing.groupKnown = value; }
  get ungrouped() { return this.#ctx.pairing.ungrouped; }
  set ungrouped(value) { this.#ctx.pairing.ungrouped = value; }
  loadGroup(...args: Parameters<Pairing['loadGroup']>) { return this.#ctx.pairing.loadGroup(...args); }
  createGroup(...args: Parameters<Pairing['createGroup']>) { return this.#ctx.pairing.createGroup(...args); }
  renameGroup(...args: Parameters<Pairing['renameGroup']>) { return this.#ctx.pairing.renameGroup(...args); }
  setSettingsHome(...args: Parameters<Pairing['setSettingsHome']>) { return this.#ctx.pairing.setSettingsHome(...args); }
  setBotsHome(...args: Parameters<Pairing['setBotsHome']>) { return this.#ctx.pairing.setBotsHome(...args); }
  joinGroup(...args: Parameters<Pairing['joinGroup']>) { return this.#ctx.pairing.joinGroup(...args); }
  leaveGroup(...args: Parameters<Pairing['leaveGroup']>) { return this.#ctx.pairing.leaveGroup(...args); }
  removeFromGroup(...args: Parameters<Pairing['removeFromGroup']>) { return this.#ctx.pairing.removeFromGroup(...args); }

  // -------------------------------------------------------------------------
  // Layout, navigation and notifications: store/layout.svelte.ts
  // -------------------------------------------------------------------------

  get projectPickerOpen() { return this.#ctx.layout.projectPickerOpen; }
  set projectPickerOpen(value) { this.#ctx.layout.projectPickerOpen = value; }
  get notifications() { return this.#ctx.layout.notifications; }
  set notifications(value) { this.#ctx.layout.notifications = value; }
  get notificationKinds() { return this.#ctx.layout.notificationKinds; }
  get paletteOpen() { return this.#ctx.layout.paletteOpen; }
  set paletteOpen(value) { this.#ctx.layout.paletteOpen = value; }
  get renameRequested() { return this.#ctx.layout.renameRequested; }
  set renameRequested(value) { this.#ctx.layout.renameRequested = value; }
  get findOpen() { return this.#ctx.layout.findOpen; }
  set findOpen(value) { this.#ctx.layout.findOpen = value; }
  get findRequest() { return this.#ctx.layout.findRequest; }
  set findRequest(value) { this.#ctx.layout.findRequest = value; }
  get messageSearchJump() { return this.#ctx.layout.messageSearchJump; }
  set messageSearchJump(value) { this.#ctx.layout.messageSearchJump = value; }
  get projectChoiceRequest() { return this.#ctx.layout.projectChoiceRequest; }
  set projectChoiceRequest(value) { this.#ctx.layout.projectChoiceRequest = value; }
  get composerRequest() { return this.#ctx.layout.composerRequest; }
  set composerRequest(value) { this.#ctx.layout.composerRequest = value; }
  get page() { return this.#ctx.layout.page; }
  set page(value) { this.#ctx.layout.page = value; }
  get settingsTab() { return this.#ctx.layout.settingsTab; }
  set settingsTab(value) { this.#ctx.layout.settingsTab = value; }
  get settingsSection() { return this.#ctx.layout.settingsSection; }
  set settingsSection(value) { this.#ctx.layout.settingsSection = value; }
  get settingsHere() { return this.#ctx.layout.settingsHere; }
  get pluginSource() { return this.#ctx.layout.pluginSource; }
  set pluginSource(value) { this.#ctx.layout.pluginSource = value; }
  showPluginPreview(...args: Parameters<Layout['showPluginPreview']>) { return this.#ctx.layout.showPluginPreview(...args); }
  get agentsTarget() { return this.#ctx.layout.agentsTarget; }
  set agentsTarget(value) { this.#ctx.layout.agentsTarget = value; }
  get incidentPage() { return this.#ctx.layout.incidentPage; }
  showIncidents(...args: Parameters<Layout['showIncidents']>) { this.#ctx.layout.showIncidents(...args); }
  get contact() { return this.#ctx.layout.contact; }
  get sidebarOpen() { return this.#ctx.layout.sidebarOpen; }
  set sidebarOpen(value) { this.#ctx.layout.sidebarOpen = value; }
  get sidebarCollapsed() { return this.#ctx.layout.sidebarCollapsed; }
  set sidebarCollapsed(value) { this.#ctx.layout.sidebarCollapsed = value; }
  get listAsked() { return this.#ctx.layout.listAsked; }
  get sidebarWidth() { return this.#ctx.layout.sidebarWidth; }
  set sidebarWidth(value) { this.#ctx.layout.sidebarWidth = value; }
  get agentsSidebarWidth() { return this.#ctx.layout.agentsSidebarWidth; }
  set agentsSidebarWidth(value) { this.#ctx.layout.agentsSidebarWidth = value; }
  get dropping() { return this.#ctx.layout.dropping; }
  set dropping(value) { this.#ctx.layout.dropping = value; }
  get search() { return this.#ctx.layout.search; }
  set search(value) { this.#ctx.layout.search = value; }
  get panel() { return this.#ctx.layout.panel; }
  get panelOpen(): boolean { return this.#ctx.layout.panelOpen; }

  setSidebarWidth(...args: Parameters<Layout['setSidebarWidth']>) { return this.#ctx.layout.setSidebarWidth(...args); }
  setAgentsSidebarWidth(...args: Parameters<Layout['setAgentsSidebarWidth']>) { return this.#ctx.layout.setAgentsSidebarWidth(...args); }
  toggleSidebar(...args: Parameters<Layout['toggleSidebar']>) { return this.#ctx.layout.toggleSidebar(...args); }
  copy(...args: Parameters<Layout['copy']>) { return this.#ctx.layout.copy(...args); }
  showSettings(...args: Parameters<Layout['showSettings']>) { return this.#ctx.layout.showSettings(...args); }
  showChat(...args: Parameters<Layout['showChat']>) { return this.#ctx.layout.showChat(...args); }
  showAgents(...args: Parameters<Layout['showAgents']>) { return this.#ctx.layout.showAgents(...args); }
  showHome(contact: string | null = null) { return this.#ctx.layout.showHome(contact); }
  togglePanel(...args: Parameters<Layout['togglePanel']>) { return this.#ctx.layout.togglePanel(...args); }
  setNotifications(...args: Parameters<Layout['setNotifications']>) { return this.#ctx.layout.setNotifications(...args); }
  setNotificationKind(...args: Parameters<Layout['setNotificationKind']>) { return this.#ctx.layout.setNotificationKind(...args); }

  // -------------------------------------------------------------------------
  // Core settings, keyboard and telemetry: store/settings.svelte.ts
  // -------------------------------------------------------------------------

  get scheduler() { return this.#ctx.settings.scheduler; }
  set scheduler(value) { this.#ctx.settings.scheduler = value; }
  get brainCommands() { return this.#ctx.settings.brainCommands; }
  loadBrainCommands() { return this.#ctx.settings.loadBrainCommands(); }
  get settings() { return this.#ctx.settings.settings; }
  set settings(value) { this.#ctx.settings.settings = value; }
  get policy() { return this.#ctx.settings.policy; }
  set policy(value) { this.#ctx.settings.policy = value; }
  get keybindings() { return this.#ctx.settings.keybindings; }
  set keybindings(value) { this.#ctx.settings.keybindings = value; }
  get bindings() { return this.#ctx.settings.bindings; }
  saveSettings(...args: Parameters<CoreSettings['saveSettings']>) { return this.#ctx.settings.saveSettings(...args); }
  saveBoiteInstruction(...args: Parameters<CoreSettings['saveBoiteInstruction']>) { return this.#ctx.settings.saveBoiteInstruction(...args); }
  get settingsHome() { return this.#ctx.settings.settingsHome; }
  kept(...args: Parameters<CoreSettings['kept']>) { return this.#ctx.settings.kept(...args); }
  keep(...args: Parameters<CoreSettings['keep']>) { return this.#ctx.settings.keep(...args); }
  followHome(...args: Parameters<CoreSettings['followHome']>) { return this.#ctx.settings.followHome(...args); }
  commandForKey(...args: Parameters<CoreSettings['commandForKey']>) { return this.#ctx.settings.commandForKey(...args); }
  isKey(...args: Parameters<CoreSettings['isKey']>) { return this.#ctx.settings.isKey(...args); }
  keyLabel(...args: Parameters<CoreSettings['keyLabel']>) { return this.#ctx.settings.keyLabel(...args); }
  setKeybinding(...args: Parameters<CoreSettings['setKeybinding']>) { return this.#ctx.settings.setKeybinding(...args); }
  resetKeybindings(...args: Parameters<CoreSettings['resetKeybindings']>) { return this.#ctx.settings.resetKeybindings(...args); }
  keyHint(...args: Parameters<CoreSettings['keyHint']>) { return this.#ctx.settings.keyHint(...args); }
  telemetryState(...args: Parameters<CoreSettings['telemetryState']>) { return this.#ctx.settings.telemetryState(...args); }
  configureTelemetry(...args: Parameters<CoreSettings['configureTelemetry']>) { return this.#ctx.settings.configureTelemetry(...args); }
  retryTelemetryDeletion(...args: Parameters<CoreSettings['retryTelemetryDeletion']>) { return this.#ctx.settings.retryTelemetryDeletion(...args); }
  exportTelemetry(...args: Parameters<CoreSettings['exportTelemetry']>) { return this.#ctx.settings.exportTelemetry(...args); }

  // -------------------------------------------------------------------------
  // Terminals: store/terminals.svelte.ts
  // -------------------------------------------------------------------------

  get terminalThreads() { return this.#ctx.terminals.terminalThreads; }
  set terminalThreads(value) { this.#ctx.terminals.terminalThreads = value; }
  get loginTerminals() { return this.#ctx.terminals.loginTerminals; }
  set loginTerminals(value) { this.#ctx.terminals.loginTerminals = value; }

  terminalShown(...args: Parameters<Terminals['terminalShown']>) { return this.#ctx.terminals.terminalShown(...args); }
  terminalSession(...args: Parameters<Terminals['terminalSession']>) { return this.#ctx.terminals.terminalSession(...args); }
  toggleTerminal(...args: Parameters<Terminals['toggleTerminal']>) { return this.#ctx.terminals.toggleTerminal(...args); }
  hideTerminal(...args: Parameters<Terminals['hideTerminal']>) { return this.#ctx.terminals.hideTerminal(...args); }
  openTerminal(...args: Parameters<Terminals['openTerminal']>) { return this.#ctx.terminals.openTerminal(...args); }
  loginTerminal(...args: Parameters<Terminals['loginTerminal']>) { return this.#ctx.terminals.loginTerminal(...args); }
  showLoginTerminal(...args: Parameters<Terminals['showLoginTerminal']>) { return this.#ctx.terminals.showLoginTerminal(...args); }
  hideLoginTerminal(...args: Parameters<Terminals['hideLoginTerminal']>) { return this.#ctx.terminals.hideLoginTerminal(...args); }
  writeTerminal(...args: Parameters<Terminals['writeTerminal']>) { return this.#ctx.terminals.writeTerminal(...args); }
  resizeTerminal(...args: Parameters<Terminals['resizeTerminal']>) { return this.#ctx.terminals.resizeTerminal(...args); }
  closeTerminal(...args: Parameters<Terminals['closeTerminal']>) { return this.#ctx.terminals.closeTerminal(...args); }
  terminalLayout(...args: Parameters<Terminals['terminalLayout']>) { return this.#ctx.terminals.terminalLayout(...args); }
  terminalsMultiple(...args: Parameters<Terminals['terminalsMultiple']>) { return this.#ctx.terminals.terminalsMultiple(...args); }
  restoreTerminal(...args: Parameters<Terminals['restoreTerminal']>) { return this.#ctx.terminals.restoreTerminal(...args); }
  newTerminal(...args: Parameters<Terminals['newTerminal']>) { return this.#ctx.terminals.newTerminal(...args); }
  splitTerminal(...args: Parameters<Terminals['splitTerminal']>) { return this.#ctx.terminals.splitTerminal(...args); }
  terminalLimit(...args: Parameters<Terminals['terminalLimit']>) { return this.#ctx.terminals.terminalLimit(...args); }
  focusTerminal(...args: Parameters<Terminals['focusTerminal']>) { return this.#ctx.terminals.focusTerminal(...args); }
  resizeTerminalPanes(...args: Parameters<Terminals['resizeTerminalPanes']>) { return this.#ctx.terminals.resizeTerminalPanes(...args); }
  closeTerminalTab(...args: Parameters<Terminals['closeTerminalTab']>) { return this.#ctx.terminals.closeTerminalTab(...args); }
  terminalExited(...args: Parameters<Terminals['terminalExited']>) { return this.#ctx.terminals.terminalExited(...args); }
  focusShell(...args: Parameters<Terminals['focusShell']>) { return this.#ctx.terminals.focusShell(...args); }
  terminalCommand(...args: Parameters<Terminals['terminalCommand']>) { return this.#ctx.terminals.terminalCommand(...args); }
  terminalScreen(...args: Parameters<Terminals['session']>) { return this.#ctx.terminals.session(...args); }
  terminalHistory(...args: Parameters<Terminals['terminalHistory']>) { return this.#ctx.terminals.terminalHistory(...args); }

  // -------------------------------------------------------------------------
  // Models and the composer's choice: store/models.svelte.ts
  // -------------------------------------------------------------------------

  get prefs() { return this.#ctx.models.prefs; }
  set prefs(value) { this.#ctx.models.prefs = value; }
  get draftChoice() { return this.#ctx.models.draftChoice; }
  set draftChoice(value) { this.#ctx.models.draftChoice = value; }
  get favorites() { return this.#ctx.models.favorites; }
  get probedModels() { return this.#ctx.models.probedModels; }
  set probedModels(value) { this.#ctx.models.probedModels = value; }
  get probingModels() { return this.#ctx.models.probingModels; }
  set probingModels(value) { this.#ctx.models.probingModels = value; }

  toggleFavorite(...args: Parameters<Models['toggleFavorite']>) { return this.#ctx.models.toggleFavorite(...args); }
  removeFavorite(...args: Parameters<Models['removeFavorite']>) { return this.#ctx.models.removeFavorite(...args); }
  modelsOf(...args: Parameters<Models['modelsOf']>) { return this.#ctx.models.modelsOf(...args); }
  resolvedChoice(...args: Parameters<Models['resolvedChoice']>) { return this.#ctx.models.resolvedChoice(...args); }
  modelOf(...args: Parameters<Models['modelOf']>) { return this.#ctx.models.modelOf(...args); }
  probeModelEffort(...args: Parameters<Models['probeModelEffort']>) { return this.#ctx.models.probeModelEffort(...args); }
  isProbing(...args: Parameters<Models['isProbing']>) { return this.#ctx.models.isProbing(...args); }
  catalogHas(...args: Parameters<Models['catalogHas']>) { return this.#ctx.models.catalogHas(...args); }
  catalogKnown(...args: Parameters<Models['catalogKnown']>) { return this.#ctx.models.catalogKnown(...args); }
  modelsPending(...args: Parameters<Models['modelsPending']>) { return this.#ctx.models.modelsPending(...args); }
  probeModels(...args: Parameters<Models['probeModels']>) { return this.#ctx.models.probeModels(...args); }
  lookModels(...args: Parameters<Models['lookModels']>) { return this.#ctx.models.lookModels(...args); }
  defaultModelOf(...args: Parameters<Models['defaultModelOf']>) { return this.#ctx.models.defaultModelOf(...args); }
  composerChoice(...args: Parameters<Models['composerChoice']>) { return this.#ctx.models.composerChoice(...args); }
  defaultEffortOf(...args: Parameters<Models['defaultEffortOf']>) { return this.#ctx.models.defaultEffortOf(...args); }
  defaultChoice(...args: Parameters<Models['defaultChoice']>) { return this.#ctx.models.defaultChoice(...args); }
  useProvider(...args: Parameters<Models['useProvider']>) { return this.#ctx.models.useProvider(...args); }
  applyProfile(...args: Parameters<Models['applyProfile']>) { return this.#ctx.models.applyProfile(...args); }
  remember(...args: Parameters<Models['remember']>) { return this.#ctx.models.remember(...args); }
  prepareDraftChoice(...args: Parameters<Models['prepareDraftChoice']>) { return this.#ctx.models.prepareDraftChoice(...args); }

  // -------------------------------------------------------------------------
  // Providers, accounts and managed installs: store/accounts.svelte.ts
  // -------------------------------------------------------------------------

  get connectDialog() { return this.#ctx.accounts.connectDialog; }
  set connectDialog(value) { this.#ctx.accounts.connectDialog = value; }
  get providers() { return this.#ctx.accounts.providers; }
  set providers(value) { this.#ctx.accounts.providers = value; }
  get rejectedProviders() { return this.#ctx.accounts.rejectedProviders; }
  set rejectedProviders(value) { this.#ctx.accounts.rejectedProviders = value; }
  get installStates() { return this.#ctx.accounts.installStates; }
  set installStates(value) { this.#ctx.accounts.installStates = value; }
  get harnessUpdates() { return this.#ctx.accounts.harnessUpdates; }
  set harnessUpdates(value) { this.#ctx.accounts.harnessUpdates = value; }
  get accounts() { return this.#ctx.accounts.accounts; }
  set accounts(value) { this.#ctx.accounts.accounts = value; }
  get logins() { return this.#ctx.accounts.logins; }
  set logins(value) { this.#ctx.accounts.logins = value; }

  accountsOf(...args: Parameters<Accounts['accountsOf']>) { return this.#ctx.accounts.accountsOf(...args); }
  usableAccountOf(...args: Parameters<Accounts['usableAccountOf']>) { return this.#ctx.accounts.usableAccountOf(...args); }
  gatewayOf(...args: Parameters<Accounts['gatewayOf']>) { return this.#ctx.accounts.gatewayOf(...args); }
  shownAccounts() { return this.#ctx.accounts.shownAccounts(); }
  providerOf(...args: Parameters<Accounts['providerOf']>) { return this.#ctx.accounts.providerOf(...args); }
  get offeredProviders() { return this.#ctx.accounts.offeredProviders; }
  providerOn(...args: Parameters<Accounts['providerOn']>) { return this.#ctx.accounts.providerOn(...args); }
  setProviderEnabled(...args: Parameters<Accounts['setProviderEnabled']>) { return this.#ctx.accounts.setProviderEnabled(...args); }
  installOf(...args: Parameters<Accounts['installOf']>) { return this.#ctx.accounts.installOf(...args); }
  accountOf(...args: Parameters<Accounts['accountOf']>) { return this.#ctx.accounts.accountOf(...args); }
  openConnect(...args: Parameters<Accounts['openConnect']>) { return this.#ctx.accounts.openConnect(...args); }
  closeConnect(...args: Parameters<Accounts['closeConnect']>) { return this.#ctx.accounts.closeConnect(...args); }
  addAccount(...args: Parameters<Accounts['addAccount']>) { return this.#ctx.accounts.addAccount(...args); }
  accountThreads(...args: Parameters<Accounts['accountThreads']>) { return this.#ctx.accounts.accountThreads(...args); }
  removeAccount(...args: Parameters<Accounts['removeAccount']>) { return this.#ctx.accounts.removeAccount(...args); }
  cancelLogin(...args: Parameters<Accounts['cancelLogin']>) { return this.#ctx.accounts.cancelLogin(...args); }
  dismissLogin(...args: Parameters<Accounts['dismissLogin']>) { return this.#ctx.accounts.dismissLogin(...args); }
  loginAccount(...args: Parameters<Accounts['loginAccount']>) { return this.#ctx.accounts.loginAccount(...args); }
  sendLoginInput(...args: Parameters<Accounts['sendLoginInput']>) { return this.#ctx.accounts.sendLoginInput(...args); }
  renameAccount(...args: Parameters<Accounts['renameAccount']>) { return this.#ctx.accounts.renameAccount(...args); }
  checkAccount(...args: Parameters<Accounts['checkAccount']>) { return this.#ctx.accounts.checkAccount(...args); }
  reloadProviders(...args: Parameters<Accounts['reloadProviders']>) { return this.#ctx.accounts.reloadProviders(...args); }
  loadHarnessUpdates(...args: Parameters<Accounts['loadHarnessUpdates']>) { return this.#ctx.accounts.loadHarnessUpdates(...args); }
  freshenHarnessUpdates(...args: Parameters<Accounts['freshenHarnessUpdates']>) { return this.#ctx.accounts.freshenHarnessUpdates(...args); }
  updateHarness(...args: Parameters<Accounts['updateHarness']>) { return this.#ctx.accounts.updateHarness(...args); }
  skipHarnessUpdate(...args: Parameters<Accounts['skipHarnessUpdate']>) { return this.#ctx.accounts.skipHarnessUpdate(...args); }
  installProvider(...args: Parameters<Accounts['installProvider']>) { return this.#ctx.accounts.installProvider(...args); }
  cancelInstall(...args: Parameters<Accounts['cancelInstall']>) { return this.#ctx.accounts.cancelInstall(...args); }
  uninstallProvider(...args: Parameters<Accounts['uninstallProvider']>) { return this.#ctx.accounts.uninstallProvider(...args); }
  addLocalProvider(...args: Parameters<Accounts['addLocalProvider']>) { return this.#ctx.accounts.addLocalProvider(...args); }
  removeLocalProvider(...args: Parameters<Accounts['removeLocalProvider']>) { return this.#ctx.accounts.removeLocalProvider(...args); }

  // -------------------------------------------------------------------------
  // Projects and the draft: store/projects.svelte.ts
  // -------------------------------------------------------------------------

  get projects() { return this.#ctx.projects.projects; }
  set projects(value) { this.#ctx.projects.projects = value; this.#ctx.connection.startup.changed(); }
  get draft() { return this.#ctx.projects.draft; }
  set draft(value) { this.#ctx.projects.draft = value; }
  get collapsedProjects() { return this.#ctx.projects.collapsedProjects; }
  set collapsedProjects(value) { this.#ctx.projects.collapsedProjects = value; }
  get openProject() { return this.#ctx.projects.openProject; }
  get draftsProject() { return this.#ctx.projects.draftsProject; }
  get draftInDrafts(): boolean { return this.#ctx.projects.draftInDrafts; }

  isCollapsed(...args: Parameters<Projects['isCollapsed']>) { return this.#ctx.projects.isCollapsed(...args); }
  toggleProject(...args: Parameters<Projects['toggleProject']>) { return this.#ctx.projects.toggleProject(...args); }
  lastProject(...args: Parameters<Projects['lastProject']>) { return this.#ctx.projects.lastProject(...args); }
  openLanding(...args: Parameters<Projects['openLanding']>) { return this.#ctx.projects.openLanding(...args); }
  openWhereLeft(...args: Parameters<Projects['openWhereLeft']>) { return this.#ctx.projects.openWhereLeft(...args); }
  pickProject(...args: Parameters<Projects['pickProject']>) { return this.#ctx.projects.pickProject(...args); }
  browseProjects(...args: Parameters<Projects['browseProjects']>) { return this.#ctx.projects.browseProjects(...args); }
  addProject(...args: Parameters<Projects['addProject']>) { return this.#ctx.projects.addProject(...args); }
  addProjects(...args: Parameters<Projects['addProjects']>) { return this.#ctx.projects.addProjects(...args); }
  removeProject(...args: Parameters<Projects['removeProject']>) { return this.#ctx.projects.removeProject(...args); }
  renameProject(...args: Parameters<Projects['renameProject']>) { return this.#ctx.projects.renameProject(...args); }
  get projectCategories() { return this.#ctx.projects.projectCategories; }
  set projectCategories(value) { this.#ctx.projects.projectCategories = value; this.#ctx.connection.startup.changed(); }
  addProjectCategory(...args: Parameters<Projects['addProjectCategory']>) { return this.#ctx.projects.addProjectCategory(...args); }
  renameProjectCategory(...args: Parameters<Projects['renameProjectCategory']>) { return this.#ctx.projects.renameProjectCategory(...args); }
  removeProjectCategory(...args: Parameters<Projects['removeProjectCategory']>) { return this.#ctx.projects.removeProjectCategory(...args); }
  orderProjectCategories(...args: Parameters<Projects['orderProjectCategories']>) { return this.#ctx.projects.orderProjectCategories(...args); }
  setProjectCategory(...args: Parameters<Projects['setProjectCategory']>) { return this.#ctx.projects.setProjectCategory(...args); }
  refreshProjects() { return this.#ctx.projects.refreshProjects(); }
  archiveProject(...args: Parameters<Projects['archiveProject']>) { return this.#ctx.projects.archiveProject(...args); }
  projectIconUrl(...args: Parameters<Projects['projectIconUrl']>) { return this.#ctx.projects.projectIconUrl(...args); }
  loadProjectIcon(...args: Parameters<Projects['loadProjectIcon']>) { return this.#ctx.projects.loadProjectIcon(...args); }
  setProjectWorktreeDefault(...args: Parameters<Projects['setProjectWorktreeDefault']>) { return this.#ctx.projects.setProjectWorktreeDefault(...args); }
  projectAutoArchiveMergedPrBusy(...args: Parameters<Projects['projectAutoArchiveMergedPrBusy']>) { return this.#ctx.projects.projectAutoArchiveMergedPrBusy(...args); }
  setProjectAutoArchiveMergedPr(...args: Parameters<Projects['setProjectAutoArchiveMergedPr']>) { return this.#ctx.projects.setProjectAutoArchiveMergedPr(...args); }
  projectAutoRemoveWorktreesBusy(...args: Parameters<Projects['projectAutoRemoveWorktreesBusy']>) { return this.#ctx.projects.projectAutoRemoveWorktreesBusy(...args); }
  setProjectAutoRemoveWorktrees(...args: Parameters<Projects['setProjectAutoRemoveWorktrees']>) { return this.#ctx.projects.setProjectAutoRemoveWorktrees(...args); }
  refreshProjectIcon(...args: Parameters<Projects['refreshProjectIcon']>) { return this.#ctx.projects.refreshProjectIcon(...args); }
  startDraft(...args: Parameters<Projects['startDraft']>) { return this.#ctx.projects.startDraft(...args); }
  setDraftProject(...args: Parameters<Projects['setDraftProject']>) { return this.#ctx.projects.setDraftProject(...args); }
  setDraftIncognito(...args: Parameters<Projects['setDraftIncognito']>) { return this.#ctx.projects.setDraftIncognito(...args); }
  setDraftWorktree(...args: Parameters<Projects['setDraftWorktree']>) { return this.#ctx.projects.setDraftWorktree(...args); }

  // -------------------------------------------------------------------------
  // Threads: store/threads.svelte.ts and store/imports.svelte.ts
  // -------------------------------------------------------------------------

  get threads() { return this.#ctx.threads.threads; }
  set threads(value) { this.#ctx.threads.threads = value; this.#ctx.connection.startup.changed(); }
  get openThread() { return this.#ctx.threads.openThread; }
  get subscribedThreadId() { return this.#ctx.threads.subscribedThreadId; }
  /** Where a thread opens: an agent's own on the Agents page, any other in the chat. */
  pageOf(thread: Parameters<Threads['pageOf']>[0]) { return this.#ctx.threads.pageOf(thread); }
  set openThread(value) { this.#ctx.threads.openThread = value; this.#ctx.connection.startup.changed(); }
  get loadingOlder() { return this.#ctx.threads.loadingOlder; }
  set loadingOlder(value) { this.#ctx.threads.loadingOlder = value; }
  get retitling() { return this.#ctx.threads.retitling; }
  set retitling(value) { this.#ctx.threads.retitling = value; }
  get readingPositions() { return this.#ctx.threads.readingPositions; }
  get unreadCount(): number { return this.#ctx.threads.unreadCount; }
  get busy(): boolean { return this.#ctx.threads.busy; }
  get messagesBefore() { return this.#ctx.threads.messagesBefore; }
  get imports() { return this.#ctx.imports.imports; }
  set imports(value) { this.#ctx.imports.imports = value; }

  get glances() { return this.#ctx.threads.glances; }
  glancesOf(...args: Parameters<Threads['glancesOf']>) { return this.#ctx.threads.glancesOf(...args); }
  rowOf(threadId: ThreadId) { return this.#ctx.threads.rowOf(threadId); }
  /** The state every list says of a conversation: its own, its helpers' and the requests held for it. Null at rest. */
  stateOf(threadId: ThreadId) { return this.#ctx.threads.glances.of(threadId)?.listed ?? null; }
  threadsOf(...args: Parameters<Threads['threadsOf']>) { return this.#ctx.threads.threadsOf(...args); }
  moveBlocked(threadId: ThreadId) { return this.#ctx.threads.moveBlocked(threadId); }
  subagents(threadId: ThreadId) { return this.#ctx.threads.subagents(threadId); }
  subagentQuestions(threadId: ThreadId) { return this.#ctx.threads.subagentQuestions(threadId); }
  compact(...args: Parameters<Threads['compact']>) { return this.#ctx.threads.compact(...args); }
  rewind(...args: Parameters<Threads['rewind']>) { return this.#ctx.threads.rewind(...args); }
  unrewind(...args: Parameters<Threads['unrewind']>) { return this.#ctx.threads.unrewind(...args); }
  get rewinding() { return this.#ctx.threads.rewinding; } // Per thread, the message a rewind in flight removes; the timeline already hides it.
  forkSideQuestion(...args: Parameters<Threads['forkSideQuestion']>) { return this.#ctx.threads.forkSideQuestion(...args); }
  mergeBack(...args: Parameters<Threads['mergeBack']>) { return this.#ctx.threads.mergeBack(...args); }
  fork(...args: Parameters<Threads['fork']>) { return this.#ctx.threads.fork(...args); }
  /** Reads ahead (`IdlePreloads`) stop for an open and wait for the next idle moment after it. */
  open(...args: Parameters<Threads['open']>) { const resume = this.#ctx.threads.preloads.idle.pause(); return this.#ctx.threads.open(...args).finally(resume); }
  preload(threadId: ThreadId) { return this.#ctx.threads.preloads.preload(threadId); }
  previewAgentThread(threadId: ThreadId) { return this.#ctx.threads.previewAgentThread(threadId); }
  loadToolOutput(...args: Parameters<Threads['loadToolOutput']>) { return this.#ctx.threads.loadToolOutput(...args); }
  acquireToolOutput(...args: Parameters<Threads['acquireToolOutput']>) { return this.#ctx.threads.acquireToolOutput(...args); }
  /** A card shows a running call of `threadId`: a phone streams its live output until the release (`store/stream-channels.ts`). */
  watchLiveOutput(threadId: ThreadId): () => void { return this.#ctx.streams.watch(threadId); }
  loadMessageAttachment(...args: Parameters<Threads['loadMessageAttachment']>) { return this.#ctx.threads.loadMessageAttachment(...args); }
  /** The rest of a reasoning step its page sent as a preview (`textDeferred`). */
  loadThinking(...args: Parameters<Threads['loadThinking']>) { return this.#ctx.threads.loadThinking(...args); }
  /** The light copy of a deferred picture the timeline draws (`store/display-images.ts`); the original stays with `loadMessageAttachment`. */
  loadDisplayImage(...args: Parameters<DisplayImages['load']>) { return this.#ctx.displayImages.load(...args); }
  /** A deferred video or audio attachment as a file URL, without putting its bytes in the message. */
  loadMediaAttachment(...args: Parameters<DisplayImages['original']>) { return this.#ctx.displayImages.original(...args); }
  /** A copy whose address stopped loading, asked again by the next `loadDisplayImage`. */
  forgetDisplayImage(...args: Parameters<DisplayImages['forget']>) { this.#ctx.displayImages.forget(...args); }
  /** An artifact preview whose address stopped loading, asked again by the next `readArtifact`. */
  forgetArtifactPreview(...args: Parameters<DisplayImages['forgetArtifactPreview']>) { this.#ctx.displayImages.forgetArtifactPreview(...args); }
  get showThreadLoading() { return this.loadingThreadId !== null && !this.#ctx.threads.readingSnapshot; }
  get loadingThreadId() { return this.#ctx.threads.loadingThreadId; }
  /** How much of the loading thread arrived, against the core's total; null until the first slice. */
  get loadingBytes() { return this.#ctx.threads.loadingBytes; }
  /** The cursor below a window opened around a reading position, null at the thread's end. */
  get messagesAfter() { return this.#ctx.threads.openThread?.messagesAfter ?? null; }
  get loadingNewer() { return this.#ctx.threads.newer.loading; }
  loadNewer() { return this.#ctx.threads.newer.loadNewer(); }
  loadLatest() { return this.#ctx.threads.newer.loadLatest(); }
  /** Where `messages` of `threadId` sit in it and what is missing between them (`lib/store/message-positions`). */
  messagePlacement(threadId: string, messages: readonly Message[]) {
    return this.timelineRows(threadId, messages)?.placement ?? this.#ctx.positions.placement(threadId, messages);
  }
  timelineRows(threadId: string, timeline: readonly Message[]) {
    const open = this.#ctx.threads.openThread;
    if (open?.id === threadId && open.messages === timeline) return this.#ctx.threads.timelineRows.get(open);
  }
  get loadingRange() { return this.#ctx.positions.loading; }
  rangeSettled() { return this.#ctx.positions.settled(); }
  loadRange(from: number, limit: number, landing?: () => void, below?: MessageId) { return this.#ctx.positions.loadRange(from, limit, landing, below); }
  loadAttachments(threadId: ThreadId, message: Message) { return loadAttachments(this.#ctx, threadId, message); }
  loadOlder(...args: Parameters<Threads['loadOlder']>) { return this.#ctx.threads.loadOlder(...args); }
  releaseOlder(threadId: ThreadId, near?: () => number, weights = this.#ctx.threads.readingWeights) { return releaseOlder(this.#ctx, threadId, near, weights); }
  createThread(...args: Parameters<Threads['createThread']>) { return this.#ctx.threads.createThread(...args); }
  update(...args: Parameters<Threads['update']>) { return this.#ctx.threads.update(...args); }
  recoverTurn(...args: Parameters<Threads['recoverTurn']>) { return this.#ctx.threads.recoverTurn(...args); }
  async resumeTurn(params: RpcParams<'turns.resume'>): Promise<void> {
    const { client, clientGeneration, threads } = this.#ctx;
    if (!client) return;
    try {
      const turn = await client.call('turns.resume', params);
      if (this.#ctx.currentClient(client, clientGeneration)) threads.upsertTurn(params.threadId, turn);
    } catch (error) {
      if (this.#ctx.currentClient(client, clientGeneration) && this.openThread?.id === params.threadId) this.#ctx.fail(error);
    }
  }
  /** Gives up the retry the core planned for the thread; its row's `retry` clears with the core's update. */
  async cancelRetry(threadId: ThreadId) {
    const client = this.#ctx.client;
    if (!client) return;
    try { await client.call('turns.cancelRetry', { threadId }); } catch (error) { this.#ctx.fail(error); }
  }
  threadCapabilities(...args: Parameters<Threads['capabilities']>) { return this.#ctx.threads.capabilities(...args); }
  draftImages(...args: Parameters<Threads['draftImages']>) { return this.#ctx.threads.draftImages(...args); }
  async threadExportMessages(threadId: ThreadId, options: import('./thread-export').ExportOptions, signal: AbortSignal, onProgress?: (progress: import('./thread-export').ExportProgress) => void): Promise<Message[]> {
    const { client, clientGeneration } = this.#ctx;
    if (!client) throw new Error(strings.threadExport.notConnected);
    const { loadAllThreadMessages } = await import('./thread-export');
    const messages = await loadAllThreadMessages(client, threadId, options, signal, this.core?.features, onProgress);
    if (!this.#ctx.currentClient(client, clientGeneration)) throw new Error(strings.threadExport.connectionChanged);
    return messages;
  }
  previewAccountSwitch(...args: Parameters<Threads['previewAccountSwitch']>) { return this.#ctx.threads.previewAccountSwitch(...args); }
  threadStats(...args: Parameters<Threads['stats']>) { return this.#ctx.threads.stats(...args); }
  /** What the thread's last Claude request carried, read from its transcript on this store's machine. */
  agentShape(threadId: ThreadId): Promise<AgentShape> {
    const client = this.#ctx.client;
    if (!client) return Promise.reject(new RpcFailure({ code: RpcErrorCode.Internal, message: 'not connected' }));
    return client.call('threads.agentShape', { threadId });
  }
  setPermissionMode(...args: Parameters<Threads['setPermissionMode']>) { return this.#ctx.threads.setPermissionMode(...args); }
  rename(...args: Parameters<Threads['rename']>) { return this.#ctx.threads.rename(...args); }
  retitle(...args: Parameters<Threads['retitle']>) { return this.#ctx.threads.retitle(...args); }
  pin(...args: Parameters<Threads['pin']>) { return this.#ctx.threads.pin(...args); }
  markRead(requests: readonly RpcParams<'threads.markRead'>[]) { return markThreadsRead(this.#ctx, requests); }
  trustContactHistory(...args: Parameters<Threads['trustContactHistory']>) { return this.#ctx.threads.trustContactHistory(...args); }
  move(...args: Parameters<Threads['move']>) { return this.#ctx.threads.move(...args); }
  cancelMove(...args: Parameters<Threads['cancelMove']>) { return this.#ctx.threads.cancelMove(...args); }
  moveToMachine(...args: Parameters<Threads['moveToMachine']>) { return this.#ctx.threads.moveToMachine(...args); }
  cancelMachineMove(...args: Parameters<Threads['cancelMachineMove']>) { return this.#ctx.threads.cancelMachineMove(...args); }
  archive(...args: Parameters<Threads['archive']>) { return this.#ctx.threads.archive(...args); }
  removeThread(...args: Parameters<Threads['removeThread']>) { return this.#ctx.threads.removeThread(...args); }
  restoreDeletedThread(...args: Parameters<Threads['restoreDeletedThread']>) { return this.#ctx.threads.restoreDeletedThread(...args); }
  openImports(...args: Parameters<Imports['openImports']>) { return this.#ctx.imports.openImports(...args); }
  closeImports(...args: Parameters<Imports['closeImports']>) { return this.#ctx.imports.closeImports(...args); }
  importSession(...args: Parameters<Imports['importSession']>) { return this.#ctx.imports.importSession(...args); }

  // The composer and the send path: store/composer.svelte.ts

  get composerStates() { return this.#ctx.composer.composerStates; }
  get draftEntries() { return this.#ctx.drafts.entries; }
  discardDraft(id: string) { return this.#ctx.drafts.discard(id); }
  draftInput(id: string) { return this.#ctx.drafts.input(id); }
  holdDraft(id: string, speaks: boolean) { this.#ctx.drafts.hold(id, speaks); }
  cancelQueuedDraft(id: string) { return this.#ctx.drafts.unqueue(id); }
  get draftsReadable() { return this.#ctx.drafts.readable; }
  /** All its drafts and conversations are here: one that is missing is gone. */
  get whole() { return this.connection === 'ready' && this.#ctx.drafts.hydrated && this.#ctx.connection.listed === this.client; }
  flushDrafts() { return this.#ctx.drafts.flush(); }
  set composerStates(value) { this.#ctx.composer.composerStates = value; }

  registerComposerInsertion(...args: Parameters<Composer['registerComposerInsertion']>) { return this.#ctx.composer.registerComposerInsertion(...args); }
  editComposerText(...args: Parameters<Composer['editComposerText']>) { return this.#ctx.composer.editComposerText(...args); }
  startEdit(...args: Parameters<Composer['startEdit']>) { return this.#ctx.composer.startEdit(...args); }
  restoreDraft(...args: Parameters<Composer['restoreDraft']>) { return this.#ctx.composer.restoreDraft(...args); }
  addPreviewReference(...args: Parameters<Composer['addPreviewReference']>) { return this.#ctx.composer.addPreviewReference(...args); }
  attachDesignPins(...args: Parameters<Composer['attachDesignPins']>) { return this.#ctx.composer.attachDesignPins(...args); }
  removePreviewReference(...args: Parameters<Composer['removePreviewReference']>) { return this.#ctx.composer.removePreviewReference(...args); }
  revealPreviewReference(...args: Parameters<Composer['revealPreviewReference']>) { return this.#ctx.composer.revealPreviewReference(...args); }
  appendComposerText(...args: Parameters<Composer['appendComposerText']>) { return this.#ctx.composer.appendComposerText(...args); }
  insertComposerMention(...args: Parameters<Composer['insertComposerMention']>) { return this.#ctx.composer.insertComposerMention(...args); }
  submit(...args: Parameters<Composer['submit']>) { return this.#ctx.composer.submit(...args); }
  submitAndDraft(...args: Parameters<Composer['submitAndDraft']>) { return this.#ctx.composer.submitAndDraft(...args); }
  send(...args: Parameters<Composer['send']>) { return this.#ctx.composer.send(...args); }
  queuePrompt(...args: Parameters<Composer['queuePrompt']>) { return this.#ctx.composer.queuePrompt(...args); }
  retryQueued(...args: Parameters<Composer['retryQueued']>) { return this.#ctx.composer.retryQueued(...args); }
  restoreQueued(...args: Parameters<Composer['restoreQueued']>) { return this.#ctx.composer.restoreQueued(...args); }
  returnQueued(...args: Parameters<Composer['returnQueued']>) { return this.#ctx.composer.returnQueued(...args); }
  removeQueued(...args: Parameters<Composer['removeQueued']>) { return this.#ctx.composer.removeQueued(...args); }
  get inputBoundaries() { return this.#ctx.composer.inputBoundaries; }
  get promptFocus() { return this.#ctx.composer.promptFocus; }
  get staged() { return this.#ctx.composer.staged; }
  stageSend(...args: Parameters<Composer['stage']>) { return this.#ctx.composer.stage(...args); }
  unstageSend(...args: Parameters<Composer['unstage']>) { return this.#ctx.composer.unstage(...args); }
  /** The local row the message `id` replaced in the timeline, if it was sent from here. */
  landedFrom(id: string): string | undefined { return this.#ctx.composer.landings.get(id); }
  steer(...args: Parameters<Composer['steer']>) { return this.#ctx.composer.steer(...args); }
  sendQueuedNow(...args: Parameters<Composer['sendQueuedNow']>) { return this.#ctx.composer.sendQueuedNow(...args); }
  get stopping() { return this.#ctx.composer.stopping; }
  stop(...args: Parameters<Composer['stop']>) { return this.#ctx.composer.stop(...args); }

  // -------------------------------------------------------------------------
  // Permission and question cards: store/requests.svelte.ts
  // -------------------------------------------------------------------------

  get pendingPermissions() { return this.#ctx.requests.pendingPermissions; }
  set pendingPermissions(value) { this.#ctx.requests.pendingPermissions = value; }
  get permissionRequests() { return this.#ctx.requests.permissionRequests; }
  set permissionRequests(value) { this.#ctx.requests.permissionRequests = value; }
  get pendingQuestions() { return this.#ctx.requests.pendingQuestions; }
  hasRequest(...args: Parameters<Requests['hasRequest']>) { return this.#ctx.requests.hasRequest(...args); }
  get pendingSecrets() { return this.#ctx.requests.pendingSecrets; }
  get secrets(): HeldSecrets { return this.#ctx.requests; }
  set pendingQuestions(value) { this.#ctx.requests.pendingQuestions = value; }
  get questionRequests() { return this.#ctx.requests.questionRequests; }
  set questionRequests(value) { this.#ctx.requests.questionRequests = value; }

  get answersLeaving(): boolean { return this.#ctx.requests.leaving.size > 0; }
  get stopLeaving(): boolean { return this.#ctx.composer.stopsLeaving > 0; }
  /** Whether something given here still waits to reach this machine: words its core does not have, a prompt, a Stop, an answer. */
  get unsent(): boolean {
    const { settled } = this.#ctx.sync;
    return this.stopLeaving || this.answersLeaving
      || Object.values(this.composerStates).some((state) => state.sending || (!settled && (hasUnsentDraft(state) || state.queued.length > 0)));
  }
  answerQuestion(...args: Parameters<Requests['answerQuestion']>) { return this.#ctx.requests.answerQuestion(...args); }
  skipQuestion(...args: Parameters<Requests['skipQuestion']>) { return this.#ctx.requests.skipQuestion(...args); }
  answer(...args: Parameters<Requests['answer']>) { return this.#ctx.requests.answer(...args); }

  // -------------------------------------------------------------------------
  // Coordination and delegation: store/delegation.svelte.ts
  // -------------------------------------------------------------------------

  get coordination() { return this.#ctx.delegation.coordination; }
  set coordination(value) { this.#ctx.delegation.coordination = value; }
  get coordinationDirectory() { return this.#ctx.delegation.coordinationDirectory; }
  set coordinationDirectory(value) { this.#ctx.delegation.coordinationDirectory = value; }
  get coordinationLoading() { return this.#ctx.delegation.coordinationLoading; }
  set coordinationLoading(value) { this.#ctx.delegation.coordinationLoading = value; }
  get coordinationError() { return this.#ctx.delegation.coordinationError; }
  set coordinationError(value) { this.#ctx.delegation.coordinationError = value; }
  get delegation() { return this.#ctx.delegation.delegation; }
  set delegation(value) { this.#ctx.delegation.delegation = value; }
  get delegationThread() { return this.#ctx.delegation.delegationThread; }
  set delegationThread(value) { this.#ctx.delegation.delegationThread = value; }
  get delegationSelectedAgentId() { return this.#ctx.delegation.delegationSelectedAgentId; }
  set delegationSelectedAgentId(value) { this.#ctx.delegation.delegationSelectedAgentId = value; }
  get delegationLoading() { return this.#ctx.delegation.delegationLoading; }
  set delegationLoading(value) { this.#ctx.delegation.delegationLoading = value; }
  get delegationError() { return this.#ctx.delegation.delegationError; }
  set delegationError(value) { this.#ctx.delegation.delegationError = value; }

  loadCoordination(...args: Parameters<Delegation['loadCoordination']>) { return this.#ctx.delegation.loadCoordination(...args); }
  configureCoordination(...args: Parameters<Delegation['configureCoordination']>) { return this.#ctx.delegation.configureCoordination(...args); }
  loadDelegation(...args: Parameters<Delegation['loadDelegation']>) { return this.#ctx.delegation.loadDelegation(...args); }
  configureDelegation(...args: Parameters<Delegation['configureDelegation']>) { return this.#ctx.delegation.configureDelegation(...args); }
  selectDelegatedAgent(...args: Parameters<Delegation['selectDelegatedAgent']>) { return this.#ctx.delegation.selectDelegatedAgent(...args); }
  /** The agents tab on the whole team: no agent picked, and no workflow graph left open over it. */
  showTeam(): void {
    const surface = this.panel.open('agents');
    this.panel.update(surface.id, { runId: undefined });
    void this.selectDelegatedAgent(null);
  }
  spawnDelegatedAgent(...args: Parameters<Delegation['spawnDelegatedAgent']>) { return this.#ctx.delegation.spawnDelegatedAgent(...args); }
  messageDelegatedAgent(...args: Parameters<Delegation['messageDelegatedAgent']>) { return this.#ctx.delegation.messageDelegatedAgent(...args); }
  stopDelegatedAgent(...args: Parameters<Delegation['stopDelegatedAgent']>) { return this.#ctx.delegation.stopDelegatedAgent(...args); }
  resumeDelegation(...args: Parameters<Delegation['resumeDelegation']>) { return this.#ctx.delegation.resumeDelegation(...args); }
  coordinationIdentity(...args: Parameters<Delegation['coordinationIdentity']>) { return this.#ctx.delegation.coordinationIdentity(...args); }
  coordinationPeers(...args: Parameters<Delegation['coordinationPeers']>) { return this.#ctx.delegation.coordinationPeers(...args); }
  checkCoordinationPeer(...args: Parameters<Delegation['checkCoordinationPeer']>) { return this.#ctx.delegation.checkCoordinationPeer(...args); }
  trustCoordinationPeer(...args: Parameters<Delegation['trustCoordinationPeer']>) { return this.#ctx.delegation.trustCoordinationPeer(...args); }
  untrustCoordinationPeer(...args: Parameters<Delegation['untrustCoordinationPeer']>) { return this.#ctx.delegation.untrustCoordinationPeer(...args); }

  // -------------------------------------------------------------------------
  // Workflows: store/workflows.svelte.ts
  // -------------------------------------------------------------------------

  get workflows() { return this.#ctx.workflows.workflows; }
  set workflows(value) { this.#ctx.workflows.workflows = value; }
  get workflowsThreadId() { return this.#ctx.workflows.workflowsThreadId; }
  set workflowsThreadId(value) { this.#ctx.workflows.workflowsThreadId = value; }
  get workflowTemplates() { return this.#ctx.workflows.workflowTemplates; }
  set workflowTemplates(value) { this.#ctx.workflows.workflowTemplates = value; }
  get workflowsError() { return this.#ctx.workflows.workflowsError; }
  set workflowsError(value) { this.#ctx.workflows.workflowsError = value; }

  loadWorkflows(...args: Parameters<Workflows['loadWorkflows']>) { return this.#ctx.workflows.loadWorkflows(...args); }
  workflowsOf(...args: Parameters<Workflows['workflowsOf']>) { return this.#ctx.workflows.workflowsOf(...args); }
  isWorkflowStep(...args: Parameters<Workflows['isWorkflowStep']>) { return this.#ctx.workflows.isWorkflowStep(...args); }
  controlWorkflow(...args: Parameters<Workflows['controlWorkflow']>) { return this.#ctx.workflows.controlWorkflow(...args); }
  startWorkflowTemplate(...args: Parameters<Workflows['startWorkflowTemplate']>) { return this.#ctx.workflows.startWorkflowTemplate(...args); }
  saveWorkflowTemplate(...args: Parameters<Workflows['saveWorkflowTemplate']>) { return this.#ctx.workflows.saveWorkflowTemplate(...args); }
  removeWorkflowTemplate(...args: Parameters<Workflows['removeWorkflowTemplate']>) { return this.#ctx.workflows.removeWorkflowTemplate(...args); }

  // -------------------------------------------------------------------------
  // The workbench: store/workbench.svelte.ts
  // -------------------------------------------------------------------------

  get resources() { return this.#ctx.workbench.resources; }
  get memory() { return this.#ctx.workbench.memory; }
  get memoryState() { return this.#ctx.workbench.memoryState; }
  get memoryStop() { return this.#ctx.workbench.memoryStop; }
  dismissMemoryStop() { this.#ctx.workbench.dismissMemoryStop(); }
  get keepAwake() { return this.#ctx.workbench.keepAwake; }
  refreshKeepAwake() { return this.#ctx.workbench.refreshKeepAwake(); }
  refreshMemory() { return this.#ctx.workbench.refreshMemory(); }
  set resources(value) { this.#ctx.workbench.resources = value; }
  get builds() { return this.#ctx.workbench.builds; }
  set builds(value) { this.#ctx.workbench.builds = value; }
  get trace() { return this.#ctx.workbench.trace; }
  set trace(value) { this.#ctx.workbench.trace = value; }
  get todos() { return this.#ctx.workbench.todos; }
  set todos(value) { this.#ctx.workbench.todos = value; }
  get traceWatched() { return this.#ctx.workbench.traceWatched; }
  watchTrace() { return this.#ctx.workbench.watchTrace(); }
  refreshTrace(...args: Parameters<Workbench['refreshTrace']>) { return this.#ctx.workbench.refreshTrace(...args); }
  gitStatus(...args: Parameters<Workbench['gitStatus']>) { return this.#ctx.workbench.gitStatus(...args); }
  gitDiff(...args: Parameters<Workbench['gitDiff']>) { return this.#ctx.workbench.gitDiff(...args); }
  listFiles(...args: Parameters<Workbench['listFiles']>) { return this.#ctx.workbench.listFiles(...args); }
  readFile(...args: Parameters<Workbench['readFile']>) { return this.#ctx.workbench.readFile(...args); }
  locateFile(...args: Parameters<Workbench['locateFile']>) { return this.#ctx.workbench.locateFile(...args); }
  readArtifact(...args: Parameters<Workbench['readArtifact']>) { return this.#ctx.workbench.readArtifact(...args); }
  viewBlock(...args: Parameters<Workbench['viewBlock']>) { return this.#ctx.workbench.viewBlock(...args); }
  writeFile(...args: Parameters<Workbench['writeFile']>) { return this.#ctx.workbench.writeFile(...args); }
  setTasks(...args: Parameters<Workbench['setTasks']>) { return this.#ctx.workbench.setTasks(...args); }
  loadTodos(...args: Parameters<Workbench['loadTodos']>) { return this.#ctx.workbench.loadTodos(...args); }
  addTodo(...args: Parameters<Workbench['addTodo']>) { return this.#ctx.workbench.addTodo(...args); }
  unwatchPullRequest(...args: Parameters<Workbench['unwatchPullRequest']>) { return this.#ctx.workbench.unwatchPullRequest(...args); }
  updateTodo(...args: Parameters<Workbench['updateTodo']>) { return this.#ctx.workbench.updateTodo(...args); }
  removeTodo(...args: Parameters<Workbench['removeTodo']>) { return this.#ctx.workbench.removeTodo(...args); }
  refreshResources(...args: Parameters<Workbench['refreshResources']>) { return this.#ctx.workbench.refreshResources(...args); }
  killTree(...args: Parameters<Workbench['killTree']>) { return this.#ctx.workbench.killTree(...args); }
}
export const store = new Store();
// The primary machine's desktop app is the one this device's experiments follow.
followDesktopOf(store);
