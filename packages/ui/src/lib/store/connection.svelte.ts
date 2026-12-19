import { RELEASE_VERSION } from '../release';
import { parseGroupRelayUrl, RpcErrorCode, type CoreInfo, type ListCursor, type Principal, type ThreadId, type ThreadSummary } from '@boite/contracts';
import { RpcFailure, WsClient, type Client, type ClientState, type ObservableClient } from '../client';
import { confirm } from '../confirm.svelte';
import { deviceLabel, deviceName, noteThisComputer } from '../device';
import { deviceKey } from '../device-key';
import { clearStoredEndpoint, droppedSince, relayKeyFor, rememberDevice, revokeDeviceKey, forgetGroupOf, rememberSession, refreshLocalEnvironment, removeBrought, fromTauri, shellEndpointError, takeShellRestartGeneration, restartTauriCore, parsePairingLink, readEnvironments, removeEnvironment, revokeEnvironment, resolveEndpoint, servesThisPage, storeEndpoint, upsertEnvironment, type Endpoint, type StoredEnvironment } from '../endpoint';
import { onboardingSeen } from '../onboarding';
import { rightPanel } from '../right-panel.svelte';
import { fill, strings } from '../strings';
import { reconcileRows, unlistedPanels } from '../thread-rows';
import { work } from '../work-prefs.svelte';
import { installStatesOf } from './accounts.svelte';
import type { StoreContext } from './context';
import { heardBuild, isExperimentEnabled } from '../experiments';
import { SETTINGS_TABS, type SettingsTab } from '../settings-tabs';
import { retainRows, type SnapshotRead } from './snapshot-reads';
import { applyThreadChanges, readThreadList } from './thread-list';
import { CaughtUp } from './caught-up.svelte';
import { desktopShell } from '../shell-platform';
import { AgentLists } from './agent-lists';
import { StartupListState } from './startup-list.svelte';
import { drawShellCopy, resolveStartupEndpoint } from './shell-copy';

/** Use the build version for the device's `hello`, including on nightlies. */
export const UI_VERSION: string = RELEASE_VERSION;

/** Give a shell core time to restart on its own port before asking the shell for it again. */
export const LOCAL_RECOVERY_MS = 4_000;
/** The longest wait between two asks while the shell's core keeps failing to start. */
const LOCAL_RECOVERY_MAX_MS = 60_000;
const FORCE_RESTART_SILENCE_MS = 30_000;

export function observable(client: Client): client is ObservableClient {
  return 'onState' in client;
}

/** Core selection, boot, recovery and the reload that fills the Store. */
export class Connection {
  connection = $state<ClientState>('idle');
  /** Times this client was ready again after it had been ready: the link came back. */
  returns = $state(0);
  readonly #caughtUp = new CaughtUp();
  /** The lists and the open thread were read again since the link last came up (`store/caught-up.svelte.ts`). */
  get caughtUp(): boolean { return this.#caughtUp.current; }
  core = $state<CoreInfo | null>(null);
  /** How far the core's clock runs ahead of this device's (`Client.clockOffset`). */
  clockOffset = $state(0);
  /** Owner on the core token, session on a paired one; what decides who may pair a phone. */
  principal = $state<Principal | null>(null);
  /** The address of the core this UI talks to; null on the fake client. */
  endpointUrl = $state<string | null>(null);
  /** The endpoint last attached, with the key and the group's marks it was opened with: what a window counts itself under, whatever another window stores meanwhile. */
  attached: Endpoint | null = null;
  /** This UI holds the key a pairing link became, not a token read off the machine. */
  paired = $state(false);
  /** This app needs its own pairing, distinct from a temporary network outage. */
  pairingRequired = $state(false);
  /** The core is the one the shell started on this computer. */
  localCore = $state(false);
  localEndpointUrl = $state<string | null>(null);
  /** The cores this device remembers: pairing or connecting adds one, forgetting removes one. */
  environments = $state<StoredEnvironment[]>([]);
  machineStates = $state<Record<string, { state: ClientState; error?: string }>>({});
  booted = $state(false);
  threadListIssue = $state<'failed' | 'retrying' | null>(null);
  /** The load in flight and the client it speaks to, so the two callers of `reload()` share one. */
  reloading: { client: Client; generation: number; epoch: number; promise: Promise<void>; essential: Promise<void>; release: () => void } | null = null;
  #composerSync: { client: Client; generation: number; promise: Promise<void> } | null = null;
  #readEpoch = 0;
  /** Reuse the cursor on reconnect. A different client or a deferred list needs a full read. */
  #threadList: { client: Client; generation: number; cursor: ListCursor } | null = null;
  /** Moves each time a list keeps no cursor, so a list asked before then keeps none either. */
  #listDrops = 0;
  #threadRead: { epoch: number; promise: Promise<void> } | null = null;
  #localRecovery: ReturnType<typeof setTimeout> | null = null;
  #restartOfferTimer: ReturnType<typeof setTimeout> | null = null;
  #restartOffer = $state<number | null>(null);
  #restarting = $state(false);
  /** Moves on every stop, so an ask still out from an earlier loss never reschedules. */
  #recoveryGeneration = 0;
  /** The endpoint came with neither a token nor a grant: the page's own origin, asked with nothing. */
  #keyless = false;
  /** Its hellos carry this device's key: one that opens says a group of that machine knows the device. */
  #signed = false;

  readonly startup: StartupListState;
  readonly agents: AgentLists;

  constructor(private readonly ctx: StoreContext) { this.startup = new StartupListState(ctx); this.agents = new AgentLists(ctx); }

  /**
   * What this client may ask of the core. A paired device reaches the list in `packages/core/src/access.ts` and nothing
   * else, so everything outside it comes off its screen rather than throwing under a finger. The `null` of a `hello`
   * still in flight counts as the owner: the desktop must not blink its own controls away, and a phone showing one for a
   * frame is the cheaper miss; before it, the saved copy's word.
   */
  get owner(): boolean {
    return (this.principal ?? this.startup.identity?.principal) !== 'session';
  }

  /**
   * The Add a project form works here: always for the owner, and for a paired device once its core lets one browse and
   * add (`deviceProjects`). An older core refuses a device, so the form stays off its screen there.
   */
  get addsProjects(): boolean {
    return this.owner || this.core?.features?.deviceProjects === true;
  }

  /**
   * The native folder dialog names a path on this computer, which is only a path the core can open when the core runs
   * here too. A shell paired with a core on a server types the server's path instead.
   */
  get pickerAvailable(): boolean {
    return desktopShell() && this.localCore;
  }

  /** Stop streaming the hidden conversation while keeping machine summaries live. */
  async suspend(): Promise<void> {
    this.ctx.store.visible = false;
    await this.ctx.store.automatic(() => this.ctx.threads.unsubscribe());
  }

  async connectEndpoint(endpoint: Endpoint, rememberActive = false, acceptTicketSession?: (spent: boolean) => boolean): Promise<void> {
    const s = this.ctx.store;
    s.closeDeviceInvite();
    const restoreList = readEnvironments().some(entry => entry.url === endpoint.url && entry.token === endpoint.token && entry.signs === endpoint.signs);
    this.attachEndpoint(endpoint, rememberActive, restoreList ? null : undefined, acceptTicketSession);
    const client = this.ctx.client;
    const generation = this.ctx.clientGeneration;
    // Only a handshake that never finished stops holding the caller: after hello, a slow link loading the lists is waited for.
    // The client is never closed here: it keeps trying, and its first ready clears the message.
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<'late'>((resolve) => {
      timer = setTimeout(() => { if (client !== null && client.state !== 'ready') resolve('late'); }, 12_000);
    });
    const connecting = s.connect();
    try {
      if (await Promise.race([connecting, late]) !== 'late') return;
      s.reportError(strings.machines.timeout, 'major', 'connection');
      // A handshake that fails after the wait says why in its own words; the screen keeps saying it did not answer.
      void connecting.then(() => {
        if (client !== null && this.ctx.currentClient(client, generation) && client.state !== 'ready' && s.error !== null) s.reportError(strings.machines.timeout, 'major', 'connection');
      }, () => undefined);
    } finally {
      clearTimeout(timer);
      this.booted = true;
    }
  }

  /** `requested` is a thread a notification link asked for, opened in place of the landing draft. */
  async boot(preferLocal = false, requested: ThreadId | null = null): Promise<void> {
    const s = this.ctx.store;
    const threads = this.ctx.threads;
    try {
      this.environments = readEnvironments();
      const params = new URLSearchParams(window.location.search);
      // `import.meta.env.DEV` is a constant the bundler folds, so a production
      // build drops this branch whole and never carries the fake core, which
      // is a seeded copy of the app's data. It is true under vite's dev server
      // and under vitest, the two places `?fake=1` is used.
      if (import.meta.env.DEV && params.get('fake') === '1') {
        s.machineId = '';
        this.endpointUrl = null;
        this.localCore = false;
        this.paired = false;
        const { FakeClient } = await import('../fake-client');
        // `&long=1` adds the four-hundred-message thread the windowed list is
        // looked at on (`&copies=<n>` n more for the reading cache), `&heavy=1` the forty messages and 11.5 MiB of tool calls
        // a long agent session leaves, `&run=<n>` one turn of n calls in a single run, `&diagrams=1` an answer with diagrams and formulas, `&readability=1` a few days of narration, compactions and wakes, `&markdown=1` twenty long Markdown answers, `&reasoning=1` a long finished reasoning step,
        // `&working=<n>` n more threads at work, `&principal=session` answers as a paired
        // phone, so the screens a device is refused can be walked without pairing one,
        // `&missing=<method>,...` answers those methods like an older machine,
        // `&version=2.0.0` answers as a Release core, where no experiment runs,
        // `&load=<n>` adds n threads that stream without end (`&loadtick=<ms>`),
        // and `&coreid=<id>` keeps the core's id across reloads, as a real machine does.
        s.attach(
          new FakeClient({
            long: params.get('long') === '1',
            ...(params.get('copies') ? { longCopies: Number(params.get('copies')) } : {}),
            heavy: params.get('heavy') === '1',
            ...(params.get('run') ? { longRun: Number(params.get('run')) } : {}),
            diagrams: params.get('diagrams') === '1',
            readability: params.get('readability') === '1',
            markdown: params.get('markdown') === '1',
            reasoning: params.get('reasoning') === '1',
            ...(params.get('working') ? { working: Number(params.get('working')) } : {}),
            ...(params.get('load') ? { load: Number(params.get('load')) } : {}),
            ...(params.get('loadtick') ? { loadTickMs: Number(params.get('loadtick')) } : {}),
            delegationDemo: params.get('team') === '1',
            loopDemo: params.get('loop') === '1',
            checkpointDemo: params.get('checkpoint') === '1',
            agentsDemo: params.get('agents') === '1',
            subagentsDemo: params.get('subagents') === '1',
            boardDemo: params.get('board') === '1',
            watchDemo: params.get('watch') === '1',
            secretDemo: params.get('secret') === '1',
            hostDemo: params.get('host') === '1',
            suggestDemo: params.get('suggest') === '1',
            windowsDemo: params.get('windows') === '1',
            councilDemo: params.get('council') === '1',
            pluginArchiveDemo: params.get('pluginArchive') === '1',
            activityDemo: params.get('activity') === '1',
            folderGoneDemo: params.get('folderGone') === '1',
            uninstalled: params.get('uninstalled') === '1',
            freeAgent: params.get('free') === '1',
            foundAgents: params.get('found') === '1',
            ...(params.get('version') ? { version: params.get('version')! } : {}),
            ...(params.get('coreid') ? { coreId: params.get('coreid')! } : {}),
            ...(params.get('principal') === 'session' ? { principal: 'session' as const } : {}),
            ...(params.get('missing') ? { missing: params.get('missing')!.split(',') } : {})
          })
        );
      } else {
        const generation = this.ctx.clientGeneration;
        const endpoint = await resolveStartupEndpoint(this, this.ctx, preferLocal, requested);
        if (!endpoint || generation !== this.ctx.clientGeneration) return;
        if (endpoint.local) this.rememberShellLocal(endpoint);
        this.attachEndpoint(endpoint, true, endpoint.local || servesThisPage(endpoint.url) ? requested : null);
        // `onSession` stores grant links. Other links are stored after hello.
        if (endpoint.fromLink && endpoint.grant === undefined) this.#rememberOnceReady(endpoint);
      }
      // The fake core has no address and stands for the page's own.
      const linked = requested !== null && (this.localCore || this.endpointUrl === null || servesThisPage(this.endpointUrl)) ? requested : null;
      const opens = threads.openGeneration;
      await s.connect();
      await this.startup.finishRestore();
      // The fake-only recent view and other boot landings leave notifications in control.
      if (import.meta.env.DEV && params.get('fake') === '1' && params.get('open') === 'recent') await s.automatic(() => s.openWhereLeft());
      // A thread clicked while the lists arrived is still opening: it wins.
      else if (threads.openGeneration === opens) {
        const opening = linked !== null && s.openThread?.id !== linked && !(this.startup.painted && s.openThread);
        if (opening) await s.automatic(() => s.open(linked));
        // A thread the link names that is gone lands as usual, unless a click came first.
        if (threads.openGeneration === opens + (opening ? 1 : 0)) await s.automatic(() => s.openLanding());
      }
      // `&panel=<kind>` opens that surface on the thread the page lands on, so
      // a capture of it needs no clicks. Fake core only, like `&long=1`.
      if (import.meta.env.DEV && params.get('fake') === '1') this.#openQueryPanel(params.get('panel'));
      // `&settings=<tab>` opens that Settings page the same way, for a capture of it.
      const tab = import.meta.env.DEV && params.get('fake') === '1' ? params.get('settings') : null;
      if (tab !== null && (SETTINGS_TABS as readonly string[]).includes(tab)) s.showSettings(tab as SettingsTab);
    } finally {
      this.booted = true;
    }
  }

  #openQueryPanel(kind: string | null): void {
    const s = this.ctx.store;
    if (kind === null || !s.openThread) return;
    const panel = s.panel;
    // `file:<path>` and `files:<path>` carry what the surface opens on: how a capture reaches one file with no click.
    const cut = kind.indexOf(':');
    const name = cut < 0 ? kind : kind.slice(0, cut);
    const path = cut < 0 ? '' : kind.slice(cut + 1);
    if (name === 'changes') panel.openChanges(path === '' ? undefined : path);
    else if (name === 'design' && isExperimentEnabled('design')) panel.openDesign(path === '' ? undefined : path);
    else if (name === 'files') panel.openFiles(path === '' ? undefined : path);
    else if (name === 'file' && path !== '') panel.openFile(path);
    else if (name === 'tasks') panel.openTasks();
    else if (name === 'agents') panel.open('agents');
    else if (name === 'trace') panel.open('trace');
    else if (name === 'messages') panel.open('messages');
  }

  #rememberOnceReady(endpoint: Endpoint): void {
    const client = this.ctx.client;
    if (client === null || !observable(client)) return;
    const off = client.onState((state) => {
      if (state !== 'ready') return;
      off();
      storeEndpoint(endpoint);
    });
    this.ctx.off.push(off);
  }

  attachEndpoint(endpoint: Endpoint, rememberActive = true, startupThread?: ThreadId | null, acceptTicketSession?: (spent: boolean) => boolean): void {
    const url = endpoint.url;
    this.attached = endpoint;
    const repairing = this.pairingRequired && this.endpointUrl === url;
    this.ctx.store.machineId = endpoint.local ? 'local' : url;
    const paired = endpoint.paired === true || endpoint.grant !== undefined || endpoint.ticket !== undefined;
    this.endpointUrl = url;
    this.paired = paired;
    // Keep the recovery form mounted during a new handshake with this machine.
    this.pairingRequired = repairing;
    this.localCore = endpoint.local === true;
    this.#keyless = endpoint.token === '' && endpoint.grant === undefined && endpoint.ticket === undefined && endpoint.signs === undefined;
    let key = endpoint.token;
    const began = Date.now();
    // A phone or a browser is a device of its group: one key, signed for each machine. The desktop app is its machine's own.
    const admitting = !desktopShell() && endpoint.grant !== undefined;
    const knownCore = admitting ? readEnvironments().find(env => env.url === url)?.signs : undefined;
    this.#signed = endpoint.signs !== undefined || admitting;
    const client = new WsClient({
      url,
      token: endpoint.token,
      monitorLocal: this.localCore && desktopShell(),
      ...(endpoint.signs !== undefined || admitting ? { signer: {
        key: deviceKey,
        coreId: endpoint.signs ?? knownCore ?? null,
        replaceRevokedKey: async (id) => {
          revokeDeviceKey(id);
          const replacement = await deviceKey();
          if (replacement.id === id) throw new Error(strings.errors.revoked);
          return replacement;
        },
      } } : {}),
      onDevice: (_device, coreId) => {
        if (this.ctx.client !== client) return;
        this.startup.credential({ url, token: '', paired: true, signs: coreId }, client, true);
        this.environments = rememberDevice(url, coreId);
        if (rememberActive) storeEndpoint({ url, token: '', paired: true, signs: coreId });
        return true;
      },
      ...(endpoint.grant === undefined ? {} : { grant: endpoint.grant }),
      ...(endpoint.ticket === undefined ? {} : { ticket: endpoint.ticket, ...(acceptTicketSession === undefined ? {} : { acceptTicket: () => acceptTicketSession(false) }) }),
      // Reached through another member: the key for that member, as it stands at each connection.
      ...(parseGroupRelayUrl(url) === null ? {} : { relay: () => relayKeyFor(url) }),
      paired,
      // The session a grant became is this device's own credential: kept
      // where the next load reads it, so the link is opened once, ever.
      // The core joins the remembered environments with it, so switching
      // back later needs no new link.
      onSession: (session) => {
        key = session.token;
        if (this.ctx.client !== client) return;
        // Check the route and admission before recording the new credential or its startup scope.
        if (endpoint.grant === undefined && (droppedSince(url, began, endpoint) || (endpoint.ticket !== undefined && acceptTicketSession?.(true) === false))) return false;
        this.startup.credential({ url, token: session.token, paired: true }, client, true);
        // A ticket leaves the machine the group's; a grant makes it the owner's.
        if (rememberActive) storeEndpoint({ url, token: session.token, paired: true, ...(endpoint.grant === undefined ? { coreId: endpoint.coreId, groupId: endpoint.groupId, epoch: endpoint.epoch } : {}) });
        this.environments = rememberSession(endpoint, session.token);
        return true;
      },
      onUnauthorized: (error) => {
        if (this.ctx.client !== client) return;
        this.startup.rejectCredential();
        if (!this.localCore) this.#authenticationFailed(error);
      },
      // Removed or gone from its group, the machine tells this device's hello so before any `group.get` can: the same word.
      onUngrouped: () => {
        if (this.ctx.client === client) this.ctx.store.ungrouped = true;
      },
      // Revoked from the desktop: the dead key goes here and in the remembered cores,
      // and the page says what to do rather than retrying every ten seconds.
      onRevoked: () => {
        if (this.ctx.client !== client) return;
        this.startup.discard();
        // Only the key this connection presented is dead: another window may have paired this machine anew meanwhile.
        // A device key a machine of its group refuses was removed from that group: the app makes a new one when it is added again.
        const deviceId = client.deviceId;
        if (deviceId !== null) {
          const held = revokeDeviceKey(deviceId);
          if (held !== null && held.id !== deviceId) {
            this.environments = readEnvironments();
            const coreId = endpoint.signs ?? client.core?.coreId;
            const saved = coreId === undefined ? undefined : this.environments.find(env => env.url === url && env.signs === coreId);
            if (saved !== undefined) {
              this.attachEndpoint(saved, rememberActive);
              void this.ctx.store.connect();
              return;
            }
          }
        }
        this.environments = revokeEnvironment(url, key);
        this.connection = 'closed';
        this.pairingRequired = true;
        this.ctx.store.reportError(strings.errors.revoked, 'major', 'connection');
      },
      clientName: desktopShell() ? 'shell' : 'pwa',
      version: UI_VERSION,
      device: deviceLabel,
      deviceName
    });
    this.ctx.store.attach(client, this.startup.keepsPreview(endpoint));
    this.startup.attach(endpoint, client, startupThread !== undefined && !repairing, startupThread ?? null, knownCore);
  }

  /** The shell's own core that did not start, beside the machine this window opened on (`shell-copy.ts`). */
  keepShellCopy(recorded: Endpoint): Promise<boolean> { return drawShellCopy(this, this.ctx, recorded); }

  /** Drops the last client's data, then connects to the next core. */
  async #switchTo(endpoint: Endpoint, reconnectingLocal = false): Promise<void> {
    const s = this.ctx.store;
    // A private draft lives only here in memory. Keep it while reconnecting to this machine.
    const privateDraft = reconnectingLocal && s.draft?.incognito ? s.draft : null;
    const draftInput = privateDraft ? s.composerStates.draft : undefined;
    // The conversation read here, from the copy or archived, opens again once the same machine answers at the new port, unless the user moved since.
    const reading = reconnectingLocal ? s.openThread?.id : undefined, machine = this.core?.coreId ?? this.startup.identity?.machine;
    this.ctx.client?.close();
    s.detach();
    s.composerStates = draftInput ? { draft: draftInput } : {};
    this.ctx.composer.previewUndo.clear();
    this.ctx.composer.composerInsertions.clear();
    s.openThread = null;
    s.draft = privateDraft;
    s.closeDeviceInvite();
    s.sessions = [];
    s.group = null;
    s.groupKnown = false;
    s.ungrouped = false;
    s.projects = [];
    // The next core's folds come from storage; unreadable storage must not carry these over to its ids.
    s.collapsedProjects = [];
    s.threads = [];
    // What the next core answers replaces these; one that cannot answer must not show the last one's.
    s.harnessUpdates = [];
    if (!reconnectingLocal) this.agents.forget();
    s.todos = {};
    s.resources = [];
    s.trace = [];
    this.ctx.accounts.proxyQuotas = null;
    this.ctx.workbench.tracedThreadId = null;
    this.principal = null;
    this.core = null; this.clockOffset = 0;
    this.attachEndpoint(endpoint);
    const navigation = s.userNavigation;
    await s.connect();
    if (reading && s.core?.coreId === machine && s.userNavigation === navigation && s.page === 'chat') await s.automatic(() => s.open(reading, true, { restored: true }));
    await s.automatic(() => s.openWhereLeft());
  }

  /**
   * The core this shell started, lost for `LOCAL_RECOVERY_MS`: the shell is asked for it again, which starts a new core
   * when the old one exited (a crash, a kill), and the store follows it if it moved. A start that fails (a full disk,
   * #596) is asked again, twice as late each time up to `LOCAL_RECOVERY_MAX_MS`, until a core answers. A client closed
   * on purpose ("Stop this core") is not watched: that stop is meant to hold.
   */
  watchLocalCore(client: Client, state: ClientState): void {
    if (state !== 'connecting' || !this.localCore) {
      this.#clearRestartOffer();
      if (this.#localRecovery !== null) clearTimeout(this.#localRecovery);
      this.#localRecovery = null;
      this.#recoveryGeneration += 1;
      return;
    }
    if (this.#localRecovery !== null) return;
    this.#recoverLocalCore(client, LOCAL_RECOVERY_MS);
  }

  #clearRestartOffer(): void {
    if (this.#restartOfferTimer !== null) clearTimeout(this.#restartOfferTimer);
    this.#restartOfferTimer = null;
    this.#restartOffer = null;
  }

  #offerRestart(client: Client, generation: number): void {
    if (!(client instanceof WsClient) || this.#restartOffer === generation) return;
    this.#clearRestartOffer();
    const offer = () => {
      this.#restartOfferTimer = null;
      if (this.localCore && this.ctx.client === client && client.state === 'connecting') this.#restartOffer = generation;
    };
    const remaining = FORCE_RESTART_SILENCE_MS - (Date.now() - client.lastFrameAt);
    if (remaining > 0) this.#restartOfferTimer = setTimeout(offer, remaining);
    else offer();
  }

  get canForceCoreRestart(): boolean {
    return this.localCore && this.#restartOffer !== null && !this.#restarting;
  }

  async forceCoreRestart(): Promise<void> {
    const client = this.ctx.client;
    const offer = this.#restartOffer;
    const outage = this.#recoveryGeneration;
    if (!client || offer === null || !this.canForceCoreRestart) return;
    const accepted = await confirm.ask({
      title: strings.errors.forceCoreRestart,
      body: strings.errors.forceCoreRestartBody,
      confirmLabel: strings.errors.forceCoreRestart,
      cancelLabel: strings.common.cancel,
      danger: true
    });
    if (!accepted || !this.canForceCoreRestart || this.#restartOffer !== offer
      || this.ctx.client !== client || this.#recoveryGeneration !== outage) return;
    this.#restarting = true;
    try {
      const local = await restartTauriCore(offer);
      if (this.ctx.client === client && this.localCore) await this.#moveLocalCore(local);
    } catch (error) {
      if (this.ctx.client === client) this.ctx.fail(error);
    } finally {
      this.#restarting = false;
    }
  }

  #recoverLocalCore(client: Client, delay: number): void {
    const generation = this.#recoveryGeneration;
    const lost = () => this.ctx.client === client && client.state === 'connecting';
    this.#localRecovery = setTimeout(() => {
      if (!lost()) { this.#localRecovery = null; return; }
      void this.#followLocalCore(client, true).then((outcome) => {
        if (generation !== this.#recoveryGeneration) return;
        this.#localRecovery = null;
        if (outcome === 'moved' || !lost() || !this.localCore) return;
        if (outcome === 'refused' && this.ctx.store.error !== null) this.ctx.store.error = `${this.ctx.store.error} ${strings.errors.coreRetrying}`;
        this.#recoverLocalCore(client, Math.min(delay * 2, LOCAL_RECOVERY_MAX_MS));
      });
    }, delay);
  }

  /**
   * Asks the shell where its core is now and moves this store there when the
   * address changed: `moved`. `same` when there is nothing to follow (not the
   * shell's core, or the same address), `refused` when the shell has no core
   * to give, its reason then being the store's error.
   */
  async #followLocalCore(client: Client, reconnecting = false): Promise<'moved' | 'same' | 'refused'> {
    if (!this.localCore || !desktopShell()) return 'same';
    const local = await fromTauri(reconnecting);
    if (this.ctx.client !== client || client.state === 'ready') return 'same';
    if (!local) {
      const restart = takeShellRestartGeneration();
      if (restart !== null) {
        this.#offerRestart(client, restart);
        return 'same';
      }
      this.#clearRestartOffer();
      const refusal = shellEndpointError();
      this.ctx.store.error = refusal ? fill(strings.errors.coreStart, { reason: refusal }) : strings.errors.noEndpoint;
      return 'refused';
    }
    this.#clearRestartOffer();
    if (local.url === this.endpointUrl) return 'same';
    await this.#moveLocalCore(local);
    return 'moved';
  }

  async #moveLocalCore(local: Endpoint): Promise<void> {
    this.rememberShellLocal(local);
    await this.#switchTo(local, true);
  }

  rememberShellLocal(endpoint: Endpoint): void {
    this.localEndpointUrl = endpoint.url;
    this.environments = refreshLocalEnvironment(endpoint);
  }

  async connect(admit?: () => boolean): Promise<void> {
    const s = this.ctx.store;
    const client = this.ctx.client;
    if (!client) return;
    const generation = this.ctx.clientGeneration;
    // A closed client of the shell's own core, or the unopened one a saved copy kept when it did not start (`boot`):
    // its core may be gone, and the shell starts another on this ask, maybe on a new port.
    const lost = client.state === 'closed' || client.state === 'idle' && this.connection === 'closed';
    if (lost && await this.#followLocalCore(client) !== 'same') return;
    try {
      const core = await client.connect(admit);
      if (!this.ctx.currentClient(client, generation)) return;
      s.recovered('connection');
      this.core = core;
      // The primary machine's build decides which experiments exist; a client that reports no state says it here.
      heardBuild(s, core.version);
      this.clockOffset = client.clockOffset ?? 0;
      // A client that reports its state had its folds read by the ready handler (events.ts).
      // Before the landing: a draft it opens unfolds its project over the restored folds.
      if (!observable(client)) this.ctx.projects.restoreFolds();
      if (this.localCore) noteThisComputer(core.hostname);
      this.connection = client.state;
      this.principal = client.principal;
      this.agents.heard();
      this.startup.verify(client);
      this.pairingRequired = false;
      void this.#handOverKey(client, core);
      void s.reload();
      await Promise.all([this.syncComposer(client, generation), this.reloading?.essential]);
    } catch (error) {
      if (!this.ctx.currentClient(client, generation)) return;
      this.connection = client.state;
      if (error instanceof RpcFailure && error.code === RpcErrorCode.Unauthorized && !this.localCore) {
        this.#authenticationFailed(error);
      }
      else this.ctx.fail(error, 'connection');
    }
  }

  /** A first hello can fail before hydration: an automatic reconnect must start the journal too. */
  syncComposer(client: Client, generation: number): Promise<void> {
    if (this.#composerSync?.client === client && this.#composerSync.generation === generation) return this.#composerSync.promise;
    const promise = this.ctx.drafts.start().then(() => this.ctx.currentClient(client, generation) ? this.ctx.sync.resync() : undefined).finally(() => {
      if (this.#composerSync?.promise === promise) this.#composerSync = null;
    });
    this.#composerSync = { client, generation, promise };
    return promise;
  }

  /**
   * A phone paired the older way, with a key for this machine alone, hands
   * over its device key: from the next connection on it signs, here and on
   * every machine of the group. Its old key keeps working until then.
   */
  async #handOverKey(client: Client, core: CoreInfo): Promise<void> {
    const url = this.endpointUrl;
    if (desktopShell() || this.localCore || url === null || !core.features?.deviceKeys || !core.coreId) return;
    if (this.principal === 'owner' || this.principal === 'agent') return;
    const saved = readEnvironments().find((env) => env.url === url);
    if (saved === undefined || saved.token === '' || saved.signs !== undefined) return;
    try {
      const key = await deviceKey();
      if (this.ctx.client !== client) return;
      await client.call('group.enrollDevice', { ...key.enroll(core.coreId), name: deviceName() ?? 'browser' });
      if (this.ctx.client !== client) return;
      this.environments = rememberDevice(url, core.coreId);
      this.startup.credential({ url, token: '', paired: true, signs: core.coreId }, client);
    } catch {
      // Refused or cut: the old key still works, and the next connection asks again.
    }
  }

  #authenticationFailed(error: RpcFailure): void {
    this.startup.rejectCredential();
    this.pairingRequired = true;
    const s = this.ctx.store;
    // A first connection catches the rejection after onRevoked has explained it.
    // A refused grant keeps its own error; attachEndpoint cleared the old notice.
    if (this.#keyless) s.reportError(strings.errors.unpaired, 'major', 'connection');
    else if (s.error !== strings.errors.revoked && s.error !== error.message) this.ctx.fail(error, 'connection');
  }

  /** Point the UI at another core, from the Settings page. It stays remembered. */
  async connectTo(url: string, token: string): Promise<void> {
    storeEndpoint({ url, token });
    forgetGroupOf(url);
    this.environments = upsertEnvironment({ url, token, paired: false });
    await this.#switchTo({ url, token });
  }

  /** Drive a remembered core with the key the pairing left here. No new link needed. */
  async switchEnvironment(url: string): Promise<void> {
    if (url === this.localEndpointUrl) return this.ctx.store.useLocalCore();
    const env = readEnvironments().find((entry) => entry.url === url);
    if (!env) {
      this.ctx.store.error = strings.errors.noEndpoint;
      return;
    }
    storeEndpoint(env);
    // What opens it travels with it: the device key's machine, and the group's marks of a machine it brought.
    await this.#switchTo({
      url: env.url, token: env.token, ...(env.paired ? { paired: true } : {}),
      ...(env.signs === undefined ? {} : { signs: env.signs }),
      ...(env.coreId === undefined ? {} : { coreId: env.coreId }),
      ...(env.groupId === undefined ? {} : { groupId: env.groupId }),
      ...(env.epoch === undefined ? {} : { epoch: env.epoch })
    });
  }

  /**
   * Drop a remembered core from this device. Its key stays valid there until
   * revoked; forgetting the core under the UI falls back to the local one.
   * `brought` is the machine of a group it was: its entry goes only while it
   * is still that one, not once it was paired by hand.
   */
  async forgetEnvironment(url: string, brought?: { coreId: string; groupId?: string | undefined; epoch?: number | undefined }, dropped?: number): Promise<void> {
    this.environments = brought === undefined ? removeEnvironment(url) : removeBrought(url, brought, dropped);
    if (this.endpointUrl === url) await this.ctx.store.useLocalCore(url);
  }

  /**
   * Pair this app with a core that runs elsewhere, from a link that core
   * minted. The grant is spent on the first hello and the key it becomes is
   * stored in its place; in the shell that key wins over the core the shell
   * started, on every launch, until `useLocalCore`.
   */
  async pairWith(link: string): Promise<boolean> {
    const parsed = parsePairingLink(link);
    if (!parsed) {
      this.ctx.store.error = strings.errors.pairingLink;
      return false;
    }
    await this.#switchTo({ url: parsed.url, token: '', grant: parsed.grant });
    return this.connection === 'ready';
  }

  /**
   * Back to the core this shell started. Remembered cores stay remembered.
   * `not` is a core that was just forgotten: a page it served would resolve
   * back to it, with no key, so the window stays closed instead.
   */
  async useLocalCore(not?: string): Promise<void> {
    const s = this.ctx.store;
    clearStoredEndpoint();
    const endpoint = await resolveEndpoint();
    if (!endpoint || endpoint.url === not) {
      this.ctx.client?.close();
      s.detach();
      this.connection = 'closed';
      s.error = strings.errors.noEndpoint;
      return;
    }
    await this.#switchTo(endpoint);
  }

  /** Names this connection's reads: a read begun under another one does not speak for it (`opened`). */
  get readEpoch(): number { return this.#readEpoch; }

  /** A conversation read under `epoch` landed: on this connection, once its reload landed, what is in sight is current again. */
  opened(epoch: number): void {
    if (epoch === this.#readEpoch) this.#caughtUp.opened();
  }

  /** Retire leases when a connection ends, including a reconnect on the same client. */
  invalidateReads(): void {
    this.#readEpoch++;
    this.#caughtUp.reset();
    this.ctx.threads.preloads.disconnected();
    this.ctx.shared?.disconnected();
    this.reloading?.release();
    this.ctx.requests.cancelReads();
    this.ctx.threadReads.clear();
    this.ctx.projectReads.clear();
    this.ctx.accountReads.clear();
  }

  /** The ready handler and explicit callers share a refresh of this connection. */
  reload(): Promise<void> {
    const client = this.ctx.client;
    if (!client) return Promise.resolve();
    const generation = this.ctx.clientGeneration, epoch = this.#readEpoch;
    if (this.reloading?.client === client && this.reloading.generation === generation && this.reloading.epoch === epoch) return this.reloading.promise;
    let release!: () => void;
    const essential = new Promise<void>(resolve => { release = resolve; });
    const promise = this.#load(client, generation, epoch, release).finally(() => {
      release();
      if (this.reloading?.promise === promise) this.reloading = null;
    });
    this.reloading = { client, generation, epoch, promise, essential, release };
    return promise;
  }

  retryThreadList(): Promise<void> {
    const client = this.ctx.client;
    if (!client || client.state !== 'ready' || this.threadListIssue !== 'failed') return Promise.resolve();
    return this.#loadThreads(client, this.ctx.clientGeneration, this.#readEpoch, null);
  }

  #loadThreads(client: Client, generation: number, epoch: number, reopening: string | null, lease?: SnapshotRead<ThreadSummary>): Promise<void> {
    if (this.#threadRead?.epoch === epoch) return this.#threadRead.promise;
    const s = this.ctx.store;
    const current = () => this.ctx.currentClient(client, generation) && this.#readEpoch === epoch;
    const threadRead = lease ?? this.ctx.threadReads.begin();
    const lastList = this.#threadList;
    const listDrops = this.#listDrops;
    const since = lastList?.client === client && lastList.generation === generation ? lastList.cursor : null;
    const previewList = since === null && s.threads.length === 0 && this.threadListIssue === null;
    if (this.threadListIssue !== null) this.threadListIssue = 'retrying';
    const promise = readThreadList(client, this.core, since, rows => {
      if (current() && previewList) s.threads = reconcileRows(s.threads, threadRead.preview(rows, s.threads));
    }, current).then(answer => {
      if (!current()) return;
      const fresh = answer.kind === 'full' ? answer.threads : applyThreadChanges(s.threads, answer.threads, answer.removed);
      const applied = threadRead.active;
      s.threads = reconcileRows(s.threads, threadRead.apply(fresh, s.threads));
      const kept = applied && answer.cursor && !threadRead.deferred && listDrops === this.#listDrops;
      this.#threadList = kept ? { client, generation, cursor: answer.cursor! } : null;
      if (!kept) this.#listDrops += 1;
      this.threadListIssue = null;
      const listedLive = () => {
        this.startup.threadsLoaded(); this.#caughtUp.listed();
        // Only a whole list says which layouts lost their thread. One that left rows to a newer read, a thread
        // opening as the page loads, lacks those rows until that read lands them, and would drop that thread's panel.
        const listed = new Set(s.threads.map(t => s.threadKey(t.id)));
        const stale = unlistedPanels(s.machineId, listed, s.openThread ? s.threadKey(s.openThread.id) : null);
        rightPanel.prune(key => stale(key) && !rightPanel.documents.drafted(key));
      };
      if (threadRead.leftRows) this.startup.keepProvisionalThreads(threadRead.protected);
      // A newer read still owns some held rows. If it gives them up, read the list again.
      if (!threadRead.leftRows) listedLive();
      else void threadRead.leftRows.then(complete => {
        if (!current()) return;
        if (complete) listedLive();
        // After this read ends, or the retry would join it.
        else void promise.finally(() => { if (current()) void this.#loadThreads(client, generation, epoch, null); });
      });
      const read = reopening && s.openThread?.id === reopening && !s.openThread.unread
        ? s.threads.find(t => t.id === reopening) : undefined;
      if (read) read.unread = false;
      work.settle(s.threads.length > 0 || onboardingSeen());
    }).catch(error => {
      if (!current()) return;
      this.#threadList = null;
      this.#listDrops += 1;
      this.threadListIssue = 'failed';
      console.error('Could not load the thread list', error);
    }).finally(() => {
      threadRead.cancel();
      if (this.#threadRead?.promise === promise) this.#threadRead = null;
    });
    this.#threadRead = { epoch, promise };
    return promise;
  }

  async #load(client: Client, generation: number, epoch: number, ready: () => void): Promise<void> {
    const s = this.ctx.store;
    const { accounts, requests } = this.ctx;
    const current = () => this.ctx.currentClient(client, generation) && this.#readEpoch === epoch;
    const loginRevision = accounts.loginRevision;
    // What this connection said of its group before does not speak for what it is now.
    s.groupKnown = false;
    // Opened by this device's key, the machine is in a group again, before its `group.get` says which.
    if (this.#signed) s.ungrouped = false;
    const revisions = { ...this.ctx.metadataRevision };
    const projectRead = this.ctx.projectReads.begin();
    const accountRead = this.ctx.accountReads.begin();
    // The global reads also serve the reopen, avoiding duplicate per-thread reads.
    const permissionRead = requests.permissionRead(client, 'all');
    const questionRead = requests.questionRead(client, 'all');
    const open = s.openThread;
    const reopening = s.visible ? open?.id ?? null : null;
    // Take the list lease first so it cannot make the page republish provisional
    // metadata. Send the open first so catch-up gets the first network slot.
    const listLease = this.#threadRead?.epoch === epoch ? undefined : this.ctx.threadReads.begin();
    const reopened = reopening ? this.startup.reopen(reopening).catch((error: unknown) => { if (current()) this.ctx.fail(error); }) : null;
    const secretRead = requests.secretRead(client, 'all', async () => {
      await reopened;
      const visible = requests.secretParts(s.openThread);
      const seen = new Set(s.openThread?.messages.flatMap(message => message.parts.flatMap(part => part.type === 'secret_request' ? [part.requestId] : [])));
      return [...requests.pendingSecrets.filter(row => !seen.has(row.id)), ...visible];
    });
    const threadList = this.#loadThreads(client, generation, epoch, reopening, listLease);
    // A secondary login snapshot must not hold up the essential reads.
    const slice = <T>(asked: Promise<T>, apply: (value: T) => void, cancel?: () => void): Promise<void> => asked.then(value => {
      if (current()) apply(value); else cancel?.();
    }).catch(error => { cancel?.(); if (current()) this.ctx.fail(error); });
    this.agents.loading();
    const primary = [
      slice(client.call('projects.list', {}), rows => {
        s.projects = retainRows(s.projects, this.ctx.projects.withPendingArchives(projectRead.apply(rows, s.projects)));
        this.ctx.projects.pruneFolds();
        this.ctx.projects.bootListAt = Date.now();
        this.startup.projectsLoaded();
        void this.ctx.projects.sendPendingArchives(rows);
      }, () => projectRead.cancel()),
      threadList,
      slice(client.call('providers.list', {}), value => {
        // An answer outdated by `providers.updated` is dropped: that event already brought the providers in.
        if (revisions.providers !== this.ctx.metadataRevision.providers) return;
        s.installStates = installStatesOf(value.loaded);
        this.ctx.accounts.takeProviders(value.loaded, value.rejected);
        this.agents.listIn('providers');
      }),
      slice(client.call('accounts.list', {}), rows => {
        s.accounts = retainRows(s.accounts, accountRead.apply(rows, s.accounts));
        this.agents.listIn('accounts');
        this.startup.agentsLoaded('accounts');
      }, () => accountRead.cancel()),
      slice(client.call('settings.get', {}), value => {
        if (revisions.settings === this.ctx.metadataRevision.settings) { s.settings = value; void accounts.readProxyQuotas(client); }
        // An answer outdated by `settings.updated` still ends the wait: that event brought the settings in.
        this.agents.settingsIn();
      }),
      slice(permissionRead.promise, rows => permissionRead.apply(rows), permissionRead.cancel),
      slice(questionRead.promise, rows => questionRead.apply(rows), questionRead.cancel),
      slice(secretRead.promise, rows => secretRead.apply(rows), secretRead.cancel),
      ...(reopened ? [reopened] : [])
    ];
    void Promise.all([permissionRead.promise, questionRead.promise, secretRead.promise]).then(() => {
      if (current()) this.ctx.layout.reconcile(current);
    }, () => { /* An incomplete list cannot retire notifications. */ });
    const secondary = [
      slice(this.ctx.projects.readProjectCategories(client), () => {}),
      slice(client.call('scheduler.get', {}), value => { if (revisions.scheduler === this.ctx.metadataRevision.scheduler) s.scheduler = value; }),
      slice(s.owner ? client.call('accounts.logins', {}) : Promise.resolve([]), rows => accounts.restoreLogins(rows, loginRevision)),
      slice(client.call('keybindings.get', {}), value => { if (revisions.keybindings === this.ctx.metadataRevision.keybindings) s.keybindings = value; }),
      slice(requests.readHeldSecrets(client), rows => { requests.heldSecrets = rows ?? []; requests.secretLifetimes = rows !== null; }),
      slice(requests.readHostCards(client), rows => requests.setHostCards(rows)),
      // A core older than the admin policy has none to tell: nothing is locked.
      slice(client.call('policy.get', {}).catch((error: unknown) => {
        if (error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound) return null;
        throw error;
      }), value => { if (revisions.policy === this.ctx.metadataRevision.policy) s.policy = value; })
    ];
    const essential = Promise.all(primary).then(() => {
      ready();
      if (!current()) return;
      // `open` reports its own failures: a reopen that read nothing leaves the conversation as it was before the gap.
      this.#caughtUp.landed(open !== null);
      try {
        if (typeof performance !== 'undefined' && performance.getEntriesByName?.('boite:ready')?.length === 0) performance.mark?.('boite:ready');
      } catch { /* Diagnostic timing cannot hold a working connection in its loading state. */ }
    });
    try {
      await Promise.all([essential, ...secondary]);
      if (!current()) return;
      void s.loadHarnessUpdates().then(() => { if (current()) return s.freshenHarnessUpdates(); });
      void s.loadGroup();
      void s.refreshMemory();
      if (open && reopened && s.openThread?.id === open.id) {
        await this.ctx.delegation.refreshDelegated(client);
        if (!current() || s.openThread?.id !== open.id) return;
        void s.loadDelegation(open.id);
        const held = s.coordination?.self.threadId === open.id;
        if (held || !s.openThread.agentSessionId) void s.loadCoordination(open.id, held && s.coordinationDirectory !== null);
      }
    } finally {
      projectRead.cancel(); accountRead.cancel(); permissionRead.cancel(); questionRead.cancel(); secretRead.cancel();
    }
  }
}
