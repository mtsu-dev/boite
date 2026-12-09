import { Store, store } from './store.svelte';
import { inbox } from './inbox.svelte';
import { handOver, type Box } from './store/drafts.svelte';
import { showDeviceNotices, type AgentPane } from './store/layout.svelte';
import { threadActive, type AgentAddress, type GroupCore } from '@boite/contracts';
import { WsClient } from './client';
import {
  forgetGroupOf,
  removeBrought,
  opensFromLink,
  parsePairingLink,
  readEnvironments,
  removeEnvironment,
  servesThisPage,
  storeEndpoint,
  upsertEnvironment,
  readStoredEndpoint,
  readMainMachine,
  storeMainMachine,
  type Endpoint,
  type MainMachine,
  type StoredEnvironment,
  opens
} from './endpoint';
import { fill, strings } from './strings';
import { onLocaleSwitch } from './i18n.svelte';
import { threadAddress } from './chat-links';
import { openThreadLink } from './workspace-thread-links';
import { onReveal, reveal } from './reveal';
import { AutoSettingsSync } from './auto-settings-sync.svelte';
import { GroupLinks } from './group-links.svelte';
import { limitsMachine, setNotificationCore, setPushHomeClient } from './notify';
import { pictureSources } from './agent-pictures.svelte';
import { bootWorkspace, byHand, endpointIdentity, hostOf, primaryMachine, takePreview, visibleMachines } from './workspace-boot';
import { distinctLabel, localDefault, machineIcons, namedByUser, PROFILE_KEY, profileKey, profileName, profiles, typedName, type MachineIconName } from './machine-names';
import { desktopShell, mobileApp } from './shell-platform';

export { machineIcons, type MachineIconName } from './machine-names';

export interface Machine {
  id: string;
  label: string;
  store: Store;
  icon?: MachineIconName;
  /** Set when the group brought this machine here: its id in the roster. Such a machine goes when the group drops it. */
  coreId?: string;
  /** The group that brought it. */
  groupId?: string;
  /** Which admission of that machine the group listed when it brought it. */
  epoch?: number;
}

export function isThisPC(machine: Machine): boolean {
  if (machine.store.localCore) return true;
  try { return ['localhost', '127.0.0.1', '[::1]'].includes(new URL(machine.store.endpointUrl ?? machine.id).hostname); }
  catch { return false; }
}

/**
 * A machine's name on screen. One under the default name goes by its own: in a group every PC is "this PC" to itself,
 * which tells nobody apart, and a phone or a browser that reaches a computer is not that computer.
 */
export function machineName(machine: Machine): string {
  const own = machine.store.core?.hostname;
  // A machine listed under the address it was reached at, as a paired phone lists it, is shown by the name it says.
  if (own && (localDefault(machine.label) || machine.label === hostOf(machine.store.endpointUrl))) return own;
  // A default saved in another language speaks the app's language now.
  return localDefault(machine.label) ? strings.machines.local : machine.label;
}

/** A machine in a list of machines: this computer by its name and "(you)", once it has a name of its own. */
export function listedName(machine: Machine): string {
  const name = machineName(machine);
  return isThisPC(machine) && !localDefault(name) ? fill(strings.machines.you, { machine: isolated(name) }) : name;
}

/** Right-to-left letters, which would otherwise pull the tag beside a name into their run. */
const RTL = /[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufeff]/;

/** A name with right-to-left letters isolated from the words around it, so "(you)" stays after it in the sentence's own direction. */
export function isolated(name: string): string {
  return RTL.test(name) ? `\u2068${name}\u2069` : name;
}

/**
 * What a machine's connection means to the user. A remote machine that is
 * simply switched off, a laptop opened now and then, is `offline` and stays
 * quiet: nothing was lost. It is `lost`, the state worth a warning, when the
 * user must act or depends on it: a machine that refused this device's key, the
 * machine this window runs on, this PC's own core, or a machine whose last
 * known threads still had a turn queued, running or waiting when it went away.
 */
export type MachineHealth = 'ready' | 'connecting' | 'offline' | 'lost';

export function machineHealth(machine: Machine, primary: Store): MachineHealth {
  const s = machine.store;
  if (s.connection === 'ready') return 'ready';
  if (s.connection !== 'closed' && !s.booted) return 'connecting';
  const needed = s.pairingRequired || s === primary || isThisPC(machine) || s.threads.some(t => threadActive(t.status));
  return needed ? 'lost' : 'offline';
}

/**
 * How long the machine the window opens on is given to say hello before the
 * other remembered machines are connected without it. The service worker
 * gives the page itself about as long (`SHELL_PATIENCE_MS` in `public/sw.js`).
 */
export const PRIMARY_PATIENCE_MS = 2000;
/** How long the window keeps its loading screen while another machine may still answer in place of the one it opened on. */
const STAND_IN_WAIT_MS = 6000;
/** How long the group links wait for the remembered machines to be in: a connection that never ends must not hide the group's other machines for good. */
export const SETTLE_WAIT_MS = 30_000;

/** Each host keeps its own ids, credentials and pending requests. */
export class Workspace {
  machines = $state<Machine[]>([]);
  /** Remembered machines drawn from this device's copies, no client yet, until `add` takes each (`workspace-boot.ts`). */
  previews = $state<Machine[]>([]);
  active = $state(store);
  view = $state<'projects' | 'recent'>('projects');
  error = $state<string | null>(null);
  /** Selections still landing: until they have, the screen is on its way somewhere (`view-history.svelte.ts`). */
  selecting = $state(0);
  readonly settingsSync = new AutoSettingsSync(() => this.machines, machineName);
  /** Connects the other machines of a group and drops the ones that left it. */
  readonly groups = new GroupLinks(this);
  /** The store of the core this page booted on: never removed, whatever a group says. */
  readonly primary: Store = store;
  /**
   * Every machine this device remembers is in the list, connected or not. Until
   * then a member of the group may only look missing, and asking for a ticket
   * to it would make a second key for a machine this device already holds one for.
   */
  settled = $state(false);
  /**
   * The machine the window opened on has not answered and another one may
   * still be shown in its place: the window keeps its loading screen instead
   * of drawing a dead machine and its error for the moment that takes.
   */
  waiting = $state(false);
  /**
   * The machine the owner chose to open on at every start; null while a start
   * opens on the machine shown last. Kept on this device: a phone and a
   * computer each have their own.
   */
  main = $state<MainMachine | null>(readMainMachine());
  #generation = 0;
  /** The latest notification tap waiting for the machine its thread is on. */
  #memberTap = 0;
  #lifecycle = 0;
  /** Who named a listed machine this session, for when the browser keeps no storage: the owner, or the app with its default. Kept per entry: a machine added again at the same address starts afresh. */
  #origin = new WeakMap<Machine, 'typed' | 'default'>();

  machinesOr(store: Store): Machine[] {
    return visibleMachines(this, store);
  }

  #current(lifecycle: number): boolean {
    return lifecycle === this.#lifecycle;
  }

  /**
   * `thread` comes from a notification's `?thread=` link. The page's own core
   * opens it as it boots, before any other machine is waited on; a thread of
   * another remembered machine that served the page opens once that one is in.
   */
  async boot(thread: string | null = null): Promise<void> {
    this.settled = false;
    const lifecycle = this.#lifecycle + 1;
    // A link in the address bar is the owner asking for that machine: its answer is waited for, whatever it is.
    this.waiting = !opensFromLink();
    const hold = setTimeout(() => { if (this.#current(lifecycle)) this.waiting = false; }, STAND_IN_WAIT_MS);
    const settling = setTimeout(() => { if (this.#current(lifecycle)) this.settled = true; }, SETTLE_WAIT_MS);
    try {
      await this.#boot(thread);
    } finally {
      clearTimeout(hold);
      clearTimeout(settling);
      this.settled = true;
      this.waiting = false;
    }
  }

  /**
   * Another machine may be shown in place of the one the window opened on, which has not answered.
   * Never in place of the shell's own core, which the shell brings back itself, and not before an
   * address is known: the shell is still starting its core, or the owner is being asked about a link.
   */
  #mayStandIn(): boolean {
    return store.endpointUrl !== null && !store.localCore && store.connection !== 'ready'
      && (desktopShell() || readEnvironments().some((e) => opens(e) && e.url !== store.endpointUrl));
  }

  /** Whether the machine the window opens on has still not said hello after `PRIMARY_PATIENCE_MS`, with another machine to show instead. */
  async #silent(booting: Promise<void>): Promise<boolean> {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = await Promise.race([
      booting.then(() => false),
      new Promise<boolean>((resolve) => { timer = setTimeout(() => resolve(true), PRIMARY_PATIENCE_MS); })
    ]);
    clearTimeout(timer);
    return late && this.#mayStandIn();
  }

  /**
   * The machine the window opened on does not answer and another one does: the
   * window opens on that one, on the draft a start lands on, and starts there
   * next time unless the owner chose the machine a start opens on. A phone
   * paired with a laptop keeps working on the rest of the group while the
   * laptop is off. Nothing moves once the user went somewhere.
   */
  #standIn(lifecycle: number, generation: number): void {
    if (!this.#current(lifecycle)) return;
    const live = generation === this.#generation && this.active === store && store.page === 'chat' && this.#mayStandIn()
      ? this.machines.find((m) => m.store !== store && m.store.connection === 'ready')
      : undefined;
    if (live) {
      this.#moveTo(live.store);
      live.store.showChat();
      live.store.visible = true;
      void live.store.openLanding();
    }
    if (this.active !== store || !this.#mayStandIn()) this.waiting = false;
  }

  /** The machine the window opened on has ended its first attempt, after the others were connected without it. */
  #primaryAnswered(lifecycle: number, generation: number): void {
    if (!this.#current(lifecycle)) return;
    const machine = this.machines.find((m) => m.store === store);
    if (machine && store.connection === 'ready') {
      // It was listed under its address, or under the name it had last time, until it said who it is now.
      const own = this.ownName(machine, readEnvironments().find((e) => e.url === machine.id))
        ?? (machine.label === hostOf(store.endpointUrl) ? store.core?.hostname : undefined);
      if (own && own !== machine.label) {
        machine.label = own;
        this.restoreProfile(machine);
        this.#distinct(machine);
        this.machines = [...this.machines];
      }
      // Another remembered address of this same core connected first: it goes, as it would have had it come second.
      for (const other of this.machines.filter((m) => m.store !== store && m.store !== this.active)) this.#discardAlias(other);
    }
    this.#standIn(lifecycle, generation);
  }

  async #addFakeMachine(lifecycle: number): Promise<void> {
    const store = this.primary;
    const { FakeClient, spareBots } = await import('./fake-client');
    if (!this.#current(lifecycle)) return;
    const remote = new Store();
    remote.machineId = 'http://builder.test';
    remote.visible = false;
    // `?desktopUpdate=<phase>` makes it a Windows PC whose desktop app reports an update.
    const params = new URLSearchParams(window.location.search);
    const desktopApp = params.get('desktopUpdate') !== null;
    // `&load=<n>` streams on this machine too: a second machine at work feeds its own store.
    const load = params.get('load') ? { load: Number(params.get('load')), ...(params.get('loadtick') ? { loadTickMs: Number(params.get('loadtick')) } : {}) } : {};
    remote.attach(new FakeClient({ coreId: 'fake-builder', coreName: 'Builder', publicUrl: 'https://builder.test', desktopApp, ...load }));
    await remote.connect();
    if (!this.#current(lifecycle)) {
      remote.client?.close();
      remote.detach();
      return;
    }
    remote.booted = true;
    if (remote.core) remote.core.os = desktopApp ? 'windows' : 'linux';
    const machine = { id: remote.machineId, label: 'Builder', store: remote };
    this.restoreProfile(machine);
    this.machines = [...this.machines, machine];
    // The two fake machines are one group, so the group card has members to show.
    if (store.client && remote.client && (await store.client.call('group.get', {})) === null) {
      await store.client.call('group.create', { name: 'Home' });
      const { invite } = await store.client.call('group.invite', {});
      await remote.client.call('group.join', { invite });
      await Promise.all([store.loadGroup(), remote.loadGroup()]);
    }
    if (params.get('spare') === '1') await spareBots(store, remote);
    // `&remote=1` gives the open conversation a subagent on this machine; `&remote=away` then closes this machine's connection.
    const subagent = params.get('remote');
    if ((subagent === '1' || subagent === 'away') && store.client && remote.client) {
      await remote.client.call('settings.set', { groupThreads: true });
      await store.client.call('delegation.spawn', { threadId: 't-trace', machine: 'Builder', task: 'Build the release on this machine and report the artifact sizes.', title: 'Build the release on Builder', requestId: 'demo-remote-subagent' });
      if (subagent === 'away') remote.client.close();
    }
  }

  async #boot(thread: string | null): Promise<void> {
    const lifecycle = ++this.#lifecycle;
    const generation = this.#generation;
    return bootWorkspace(this, thread, {
      current: () => this.#current(lifecycle),
      navigationCurrent: () => generation === this.#generation,
      silent: (booting) => this.#silent(booting),
      standIn: () => this.#standIn(lifecycle, generation),
      primaryAnswered: () => this.#primaryAnswered(lifecycle, generation),
      // Behind DEV here too, so a release build drops the method and its fake client.
      addFakeMachine: () => (import.meta.env.DEV ? this.#addFakeMachine(lifecycle) : Promise.resolve())
    });
  }

  /**
   * What a machine of another computer is listed under: the name the owner
   * typed for it, else the name it reports now. Undefined for this PC, whose
   * saved name stays (`machineName` shows its own), and for a machine that has
   * not said who it is.
   */
  ownName(machine: Machine, saved: StoredEnvironment | undefined): string | undefined {
    if (isThisPC(machine)) return undefined;
    return namedByUser(saved) ? saved!.label.trim() : machine.store.core?.hostname || undefined;
  }

  restoreProfile(machine: Machine): void {
    const saved = profiles()[profileKey(machine)];
    const name = profileName(saved, !isThisPC(machine) && namedByUser(readEnvironments().find((e) => e.url === machine.id)));
    if (name) machine.label = name;
    if (saved?.icon && machineIcons.includes(saved.icon)) machine.icon = saved.icon;
    if (isThisPC(machine) && localDefault(machine.label)) machine.label = strings.machines.local; // A default saved in another language, or an older one, speaks the app's now.
  }

  /** As `restoreProfile` at start, once a language is picked while the app runs. A name the owner typed stays; one another machine holds gets this one's address beside it. */
  relabelDefaults(): void {
    const saved = readEnvironments();
    for (const m of this.machines) if (isThisPC(m) && (localDefault(m.label) || this.#origin.get(m) === 'default') && this.#origin.get(m) !== 'typed' && !typedName(m, saved.find(e => e.url === m.id))) {
      m.label = strings.machines.local;
      this.#distinct(m);
      this.#origin.set(m, 'default');
    }
  }

  #distinct(machine: Machine): void { machine.label = distinctLabel(machine, this.machines, hostOf(machine.store.endpointUrl ?? machine.id) ?? machine.id); }

  /** The machine a pairing link reaches, and the listed machine at that address if there is one. */
  linkTarget(link: string): { host: string; machine: Machine | null } | null {
    const parsed = parsePairingLink(link);
    const identity = parsed && endpointIdentity({ url: parsed.url, token: '' });
    if (!identity) return null;
    return { host: identity.host, machine: this.machines.find(m => m.id === identity.id) ?? null };
  }

  customize(id: string, label: string, icon?: MachineIconName): void {
    const machine = this.machines.find(m => m.id === id);
    if (!machine || !label.trim() || (icon && !machineIcons.includes(icon))) return;
    const saved = readEnvironments().find(e => e.url === machine.id);
    // Picking an icon sends the name back unchanged: only a new name, or one typed before, is the owner's.
    const named = label.trim() !== machine.label || typedName(machine, saved);
    machine.label = label.trim();
    this.#distinct(machine);
    if (named) this.#origin.set(machine, 'typed');
    machine.icon = icon;
    try { localStorage.setItem(PROFILE_KEY, JSON.stringify({ ...profiles(), [profileKey(machine)]: { label: machine.label, icon, named } })); } catch { /* session only */ }
    if (saved) upsertEnvironment({ ...saved, label: machine.label, ...(named ? { named: true } : {}) });
    this.machines = [...this.machines];
  }

  /** A migrated connection follows group membership while retaining its existing address and display profile. */
  markGrouped(machine: Machine, groupId: string, core: GroupCore): void {
    machine.coreId = core.coreId;
    machine.groupId = groupId;
    machine.epoch = core.epoch;
    const saved = readEnvironments().find(entry => entry.url === machine.id);
    if (saved) upsertEnvironment({ ...saved, coreId: core.coreId, groupId, epoch: core.epoch });
    if (machine.store === this.primary && saved) storeEndpoint({ ...saved, coreId: core.coreId, groupId, epoch: core.epoch });
    this.machines = [...this.machines];
  }

  /**
   * What choosing this machine to open on is saved as. The app's own core, the
   * one the shell starts or in a browser the one that serves the page, is
   * named as such: the shell's takes another port at every start. The fake
   * core has no address and stands for the page's own.
   */
  #mainOf(machine: Machine): MainMachine {
    const s = machine.store;
    if (s.localCore || servesThisPage(machine.id) || (s === store && s.endpointUrl === null)) return { local: true };
    return { url: machine.id, ...(machine.coreId === undefined || machine.groupId === undefined ? {} : { coreId: machine.coreId, groupId: machine.groupId }) };
  }

  /** Whether this is the machine the owner chose to open on. One the group brought is the same machine at whatever address it gives now. */
  isMain(machine: Machine): boolean {
    const main = this.main;
    if (main === null) return false;
    const mine = this.#mainOf(machine);
    if ('local' in main || 'local' in mine) return 'local' in main && 'local' in mine;
    return main.url === mine.url || (main.coreId !== undefined && main.coreId === mine.coreId && main.groupId === mine.groupId);
  }

  /**
   * The owner chooses the machine every start opens on, or with null goes back
   * to the machine shown last. Nothing moves now: the window stays where it is,
   * and a start on a machine that does not answer still opens on another.
   */
  setMain(machine: Machine | null): void {
    this.main = machine === null ? null : this.#mainOf(machine);
    storeMainMachine(this.main);
  }

  setView(view: 'projects' | 'recent'): void {
    this.view = view;
    try {
      localStorage.setItem('boite.thread-view', view);
    } catch {
      /* session only */
    }
  }

  /** Two URLs can reach the same core; keep the already connected machine. */
  #discardAlias(machine: Machine): boolean {
    const target = machine.store;
    // The name, folder and channel a core reports are its own word. A machine the group brought may
    // report anyone's, so it never makes another machine pass for its duplicate.
    const alias = target.core?.hostname && this.machines.find(m => m.store !== target && m.coreId === undefined && m.store.core?.hostname && profileKey(m) === profileKey(machine));
    if (!alias) return false;
    target.client?.close();
    target.detach();
    this.machines = this.machines.filter(m => m.store !== target);
    removeEnvironment(machine.id);
    this.error = null;
    return true;
  }

  /** Keep a connected machine's display name and resumable session credentials. */
  #rememberConnected(machine: Machine, endpoint: Endpoint, label: string | undefined, host: string): void {
    // A name saved without the owner typing it is only what the machine was called before: the one it reports now wins, a new one handed in wins over that.
    const before = readEnvironments().find((e) => e.url === machine.id);
    const named = !isThisPC(machine) && typedName(machine, before), given = label?.trim() !== before?.label.trim() ? label?.trim() : undefined;
    machine.label = (namedByUser(before) ? this.ownName(machine, before) : undefined) || given || this.ownName(machine, before) || label?.trim() || machine.store.core?.hostname || host;
    this.restoreProfile(machine);
    this.#distinct(machine);
    // Grant and ticket credentials are persisted by WsClient's onSession, never the grant itself.
    // A machine the group brought is written back as one: another window may have dropped its entry meanwhile.
    if (!endpoint.grant && !endpoint.ticket && !endpoint.local)
      upsertEnvironment({
        url: machine.id, token: endpoint.token, paired: endpoint.paired ?? endpoint.signs !== undefined, label: machine.label,
        ...(named ? { named: true as const } : {}),
        ...(endpoint.signs === undefined ? {} : { signs: endpoint.signs }),
        ...(machine.coreId === undefined ? {} : { coreId: machine.coreId }),
        ...(machine.groupId === undefined ? {} : { groupId: machine.groupId }),
        ...(machine.epoch === undefined ? {} : { epoch: machine.epoch })
      });
    else {
      const saved = readEnvironments().find((e) => e.url === machine.id);
      if (saved) upsertEnvironment({ ...saved, label: machine.label, ...(named ? { named: true as const } : {}) });
    }
    this.machines = [...this.machines];
    if (machine.store === store) {
      const saved = readEnvironments().find((e) => e.url === machine.id);
      if (saved) storeEndpoint(saved);
    }
  }

  /**
   * `quiet` is a connection nobody asked for by hand, a machine the group
   * names: a failure writes no error under the add form, and a machine that
   * was only tried is not left in the list.
   */
  /** `acceptTicketSession`: for a ticket, asked before its hello and as the hello hands the key (`spent`), whether what it was issued for still stands (`Connection.attachEndpoint`). */
  async add(endpoint: Endpoint, label?: string, quiet = false, acceptTicketSession?: (spent: boolean) => boolean): Promise<boolean> {
    const lifecycle = this.#lifecycle;
    const identity = endpointIdentity(endpoint);
    const fail = (message: string): false => {
      if (!quiet) this.error = message;
      return false;
    };
    if (!identity) return fail(strings.machines.invalidUrl);
    const { id, host } = identity;
    const existing = this.machines.find((m) => m.id === id);
    // Only a machine that answered is a duplicate. One still retrying holds a
    // key its core refuses, and on a phone that machine is the page's own,
    // which cannot be removed: the new link has to be able to replace the key.
    if (existing && existing.store.connection === 'ready') return fail(strings.machines.duplicate);
    // A machine paired by hand at this address stays what it is: the group neither replaces its key nor claims it.
    if (existing && endpoint.ticket !== undefined && existing.coreId !== endpoint.coreId) return false;
    // The Android app's window opened on no machine: the first one added becomes the one it shows.
    // A first add that failed left it detached and out of the list: the next one takes it again.
    const adopt = !existing && mobileApp() && !store.localCore && (store.endpointUrl === null || !this.machines.some((m) => m.store === store));
    const drawn = existing || adopt ? undefined : takePreview(this, id);
    const target = existing?.store ?? drawn?.store ?? (adopt ? store : new Store());
    if (!drawn) { target.client?.close(); target.detach(); }
    target.machineId = id;
    target.visible = this.active === target;
    if (!existing) {
      const fresh: Machine = {
        id, label: label?.trim() || host, store: target,
        ...(endpoint.coreId === undefined ? {} : { coreId: endpoint.coreId }),
        ...(endpoint.groupId === undefined ? {} : { groupId: endpoint.groupId }),
        ...(endpoint.coreId === undefined || endpoint.epoch === undefined ? {} : { epoch: endpoint.epoch })
      };
      this.#distinct(fresh);
      this.machines = adopt ? [fresh, ...this.machines.filter((m) => m.store !== store)] : [...this.machines, fresh];
    }
    // Read back from the list: the name the core reports is written through the
    // reactive entry, or a card already drawn under the address keeps showing it.
    const machine = existing ?? this.machines.find((m) => m.store === target)!;
    // The primary pairing must survive reload before draft hydration finishes.
    // A ticket's key taken over an entry, by this socket or a retry after add answered: the entry says the admission it is of, as the group reads it.
    let keyTaken = false;
    const accept = endpoint.ticket === undefined ? acceptTicketSession : (spent: boolean): boolean => {
      const taken = acceptTicketSession?.(spent) ?? true;
      if (taken && spent) keyTaken = true;
      if (taken && spent && existing && endpoint.epoch !== undefined) Object.assign(existing, { coreId: endpoint.coreId, groupId: endpoint.groupId, epoch: endpoint.epoch });
      return taken;
    };
    // Taken over by a ticket of the group, its old key's client closed above: held under the admission the ticket is for while it
    // connects, or a mark of the one it replaces would let the new socket go. Put back if its hello took no key: the key saved is the old one.
    const was = existing && endpoint.ticket !== undefined && endpoint.coreId !== undefined ? { groupId: existing.groupId, epoch: existing.epoch } : undefined;
    if (existing && was) {
      if (endpoint.groupId !== undefined) existing.groupId = endpoint.groupId;
      if (endpoint.epoch !== undefined) existing.epoch = endpoint.epoch;
    }
    const connecting = target.connectEndpoint({ ...endpoint, url: id }, target === store, ...(accept === undefined ? [] : [accept]));
    const client = target.client;
    await connecting;
    // A later add replaced this attempt's client: the outcome is that one's to report.
    if (target.client !== client) return false;
    if (!this.#current(lifecycle) || !this.machines.some((m) => m.store === target)) {
      if (!this.machines.some((m) => m.store === target)) {
        target.client?.close();
        target.detach();
      }
      return false;
    }
    if (target.connection !== 'ready') {
      if (existing && was && !keyTaken && existing.epoch === endpoint.epoch) {
        if (was.groupId === undefined) delete existing.groupId; else existing.groupId = was.groupId;
        if (was.epoch === undefined) delete existing.epoch; else existing.epoch = was.epoch;
      }
      // A machine only tried leaves nothing to retry with, a spent ticket or a device key it refused: the group links try again.
      // Kept, it would sit in the list as Offline with its client retrying that address for good.
      if (quiet && !existing) {
        target.client?.close();
        target.detach();
        this.machines = this.machines.filter((m) => m.store !== target);
      }
      return fail(`${machine.label}: ${target.error ?? strings.connection.closed}`);
    }
    if (this.#discardAlias(machine)) return true;
    // Paired again by hand: from now on it is the owner's machine, not one the group may drop.
    // The marks go before the key is written back, so neither place it is saved in keeps them.
    if (existing && endpoint.ticket === undefined && endpoint.coreId === undefined && existing.coreId !== undefined) {
      delete existing.coreId;
      delete existing.groupId;
      delete existing.epoch;
      forgetGroupOf(existing.id);
    }
    this.#rememberConnected(machine, endpoint, label, host);
    if (!quiet) this.error = null;
    return true;
  }

  async pair(link: string, label: string): Promise<boolean> {
    const parsed = parsePairingLink(link);
    if (!parsed) {
      this.error = strings.errors.pairingLink;
      return false;
    }
    return this.add({ ...parsed, token: '' }, label);
  }

  /**
   * The window moves to `target`, which takes over the sidebar and the search
   * as they were; the notifications are the device's already (`Layout`). It is where the next start opens, unless
   * the owner chose a machine for that (`main`).
   */
  #moveTo(target: Store): void {
    if (target.connection !== 'ready') {
      const machine = this.machines.find((entry) => entry.store === target);
      const coreId = machine === undefined ? undefined : GroupLinks.coreOf(machine);
      if (coreId !== undefined) this.groups.retry(coreId);
    }
    const previous = this.active;
    if (previous === target) return;
    void previous.suspend();
    target.sidebarWidth = previous.sidebarWidth; target.agentsSidebarWidth = previous.agentsSidebarWidth;
    target.sidebarCollapsed = previous.sidebarCollapsed;
    target.search = previous.search;
    this.active = target;
    const saved = readEnvironments().find(e => e.url === target.endpointUrl);
    if (saved) storeEndpoint(saved);
  }

  /**
   * The window moves to `target`'s Agents page, `agentId` opening there. Not
   * through `select`: its chat opens the machine's last thread first, and the
   * conversations stay on screen until that page comes, seconds on a busy core.
   */
  showAgents(target: Store, agentId: string | null = null, pane?: AgentPane): void {
    ++this.#generation;
    const away = this.active !== target;
    this.#moveTo(target);
    target.visible = true;
    target.showAgents(agentId, pane);
    // The bot or team chat left open there let its thread go when the window
    // moved away: it stays on screen, so it reads what it missed and listens
    // again. Opening another bot instead supersedes this open.
    const open = target.openThread;
    if (away && (open?.agentSessionId || open?.teamId)) void target.open(open.id);
  }

  /** The open draft moves to a project of another machine with its words and files (`handOver`); on one machine, `setDraftProject`. */
  async moveDraft(source: Store, target: Store, projectId: string | null): Promise<void> {
    const box = handOver(source);
    await this.select(target, undefined, projectId, box ? { box } : {});
  }

  /** A named draft, a project's fresh draft, or the machine's last visit when no destination is given. A destination leaves Activity, even for the thread already open behind it, whose id ActivityList.svelte sees unchanged. */
  async select(target: Store, threadId?: string, projectId?: string | null, options: { fresh?: boolean; draftId?: string; box?: Box; match?: { messageId: string; query: string } } = {}): Promise<void> {
    this.selecting += 1;
    try {
      await this.#select(target, threadId, projectId, options);
    } finally {
      this.selecting -= 1;
    }
  }

  async #select(target: Store, threadId: string | undefined, projectId: string | null | undefined, options: { fresh?: boolean; draftId?: string; box?: Box; match?: { messageId: string; query: string } }): Promise<void> {
    ++this.#generation;
    this.#moveTo(target);
    target.visible = true;
    if (threadId || projectId !== undefined || options.draftId !== undefined) inbox.open = false;
    if (threadId) await (options.match ? target.open(threadId, true, options) : target.open(threadId));
    else if (projectId !== undefined || options.draftId !== undefined) target.startDraft(projectId, options);
    else {
      target.showChat();
      if (target.openThread) await target.open(target.openThread.id);
      else await target.openWhereLeft();
    }
  }

  async addLocalProjects(paths: string[]): Promise<void> {
    const local = this.machines.find(m => m.store.localCore)?.store;
    if (!local) { this.active.error = strings.connection.unavailable; return; }
    await local.addProjects(paths);
    await this.select(local, undefined, local.draft?.projectId ?? undefined);
  }

  /**
   * Wake saved connections with keys their group still allows. A handshake in flight keeps its socket. On a
   * page return, check each live socket as after `away` ms gone (`WsClient.resume`). With `remoteOnly`, skip
   * the shell's own core and a page on its machine.
   */
  resumeMachines(back?: { away: number; remoteOnly: boolean }): void {
    for (const machine of this.machines) {
      const client = machine.store.client;
      if (!(client instanceof WsClient) || back?.remoteOnly === true && !client.remote || !this.groups.mayWake(machine)) continue;
      // Asked again before the hello, should the socket open late: the rosters may have moved meanwhile.
      const admit = (): boolean => this.groups.mayWake(machine);
      void (back === undefined ? client.wake(admit) : client.resume(back.away, admit)).catch(() => undefined);
    }
  }

  /** `dropped`: the group dropped this machine, as opposed to it having moved or the owner taking it off the list. */
  async remove(id: string, dropped = false): Promise<void> {
    const machine = this.machines.find((m) => m.id === id);
    if (!machine || machine.store === store) return;
    ++this.#generation;
    this.settingsSync.forget(machine);
    void machine.store.purgeLocalSnapshots(new Set(this.machines.flatMap(m => m !== machine && m.store.core?.coreId ? [m.store.core.coreId] : [])));
    machine.store.client?.close();
    machine.store.detach();
    this.machines = this.machines.filter((m) => m !== machine);
    if (machine.store.localCore || machine.coreId === undefined) removeEnvironment(id, undefined, { purgeSnapshots: !machine.store.localCore });
    else removeBrought(id, { coreId: machine.coreId, groupId: machine.groupId, epoch: machine.epoch }, dropped ? machine.epoch ?? Number.MAX_SAFE_INTEGER : undefined);
    if (this.active === machine.store) await this.select(store);
  }

  /**
   * The machine this window opened on is no longer one to send a key to: the
   * key is forgotten and the window goes back to its own core. The entry
   * follows the store, and a machine already listed at that address gives way.
   */
  async dropPrimary(id: string, dropped = false): Promise<void> {
    ++this.#generation;
    // A machine paired by hand first, never the address being dropped: a page that address
    // served would otherwise reach it again, with no key, and take it for the window's own.
    const next = byHand();
    if (next && next.url !== id) await store.switchEnvironment(next.url);
    const was = this.machines.find((m) => m.store === store);
    const brought = was?.coreId === undefined ? undefined : { coreId: was.coreId, groupId: was.groupId, epoch: was.epoch };
    await store.forgetEnvironment(id, brought, dropped ? was?.epoch ?? Number.MAX_SAFE_INTEGER : undefined);
    // Nothing to fall back on: the window shows a machine paired by hand that is still connected, if there is one.
    const other = store.connection === 'ready' ? undefined : this.machines.find((m) => m.store !== store && m.coreId === undefined && m.store.connection === 'ready');
    if (other && this.active === store) await this.select(other.store);
    const entry = primaryMachine(this, readStoredEndpoint(), readEnvironments());
    const twin = this.machines.find((m) => m.store !== store && m.id === entry.id);
    if (twin) {
      this.settingsSync.forget(twin);
      twin.store.client?.close();
      twin.store.detach();
    }
    this.machines = [entry, ...this.machines.filter((m) => m.store !== store && m !== twin)];
  }

  /**
   * A notification another machine of the group sent through the core of this
   * page: the thread is on that machine, which the group may still be
   * connecting. False when it is not connected within `patience`.
   */
  async openMemberThread(coreId: string, threadId: string, patience = 90_000): Promise<boolean> {
    const target = await this.#memberStore(coreId, patience);
    if (typeof target === 'string') return false;
    await this.select(target, threadId);
    return true;
  }

  /**
   * The store of a machine of the group once it is connected. `superseded`
   * when a newer tap, a closed workspace or the user opening something else
   * took over meanwhile; `timeout` when it did not connect in time.
   */
  async #memberStore(coreId: string, patience: number): Promise<Store | 'superseded' | 'timeout'> {
    const lifecycle = this.#lifecycle;
    const tap = ++this.#memberTap;
    const active = this.active;
    const navigation = active.navigationGeneration;
    const deadline = Date.now() + patience;
    if (this.machineOf(coreId)?.store.connection !== 'ready') this.groups.retry(coreId);
    for (;;) {
      if (tap !== this.#memberTap || !this.#current(lifecycle) || this.active !== active || active.navigationGeneration !== navigation) return 'superseded';
      const machine = this.machines.find((entry) => GroupLinks.coreOf(entry) === coreId && entry.store.connection === 'ready');
      if (machine !== undefined) return machine.store;
      if (Date.now() >= deadline) return 'timeout';
      await new Promise((resolve) => setTimeout(resolve, 250));
    }
  }

  /**
   * What the worker posts when a notification is tapped with a window open:
   * Limits, or a thread. True when a thread opens, so the phone shows the chat.
   */
  workerMessage(data: unknown): boolean {
    const message = (data ?? {}) as { type?: unknown; threadId?: unknown; key?: unknown; core?: unknown };
    if (message.type === 'boite.member-seen' && typeof message.core === 'string' && /^[0-9a-f]{64}$/.test(message.core)) {
      this.groups.memberSeen(message.core);
      return false;
    }
    if (message.type === 'boite.open-limits') { void this.openLimits(message.core); return false; }
    if (message.type !== 'boite.open-thread' || typeof message.threadId !== 'string') return false;
    if (typeof message.key === 'string' && message.core === undefined) void this.openNotification(message.key);
    else void this.openFromWorker(message.threadId, message.core);
    return true;
  }

  /** A notification the worker reports tapped: its thread on the machine it names, else on the core that served the page. */
  async openFromWorker(threadId: string, member?: unknown): Promise<void> {
    if (typeof member === 'string' && /^[0-9a-f]{64}$/.test(member)) {
      await this.openMemberThread(member, threadId);
      return;
    }
    const machine = this.machines.find((entry) => entry.store.endpointUrl !== null && servesThisPage(entry.store.endpointUrl));
    if (machine) await this.select(machine.store, threadId);
  }

  /** The boot, on the thread a notification tapped with no window open named, on whichever machine it is. */
  async bootAt(tapped: { thread: string | null; member: string | null; key?: string | null; limits?: boolean }): Promise<void> {
    // The user going anywhere meanwhile, through the workspace or on the window's machine (Settings, a thread), wins over the tap.
    const navigation = this.#generation, here = this.active, moves = here.userNavigation;
    const untouched = () => navigation === this.#generation && here.userNavigation === moves;
    // A tapped limit alert: Limits, on the machine it names once the group has connected it.
    if (tapped.limits) {
      await this.boot(null);
      if (untouched()) await this.openLimits(tapped.member);
      return;
    }
    // A page notice about a machine with no group id: this window's own key names the machine.
    if (tapped.key) {
      await this.boot(null);
      if (untouched()) await this.openNotification(tapped.key);
      return;
    }
    await this.boot(tapped.member === null ? tapped.thread : null);
    if (untouched() && tapped.member !== null && tapped.thread !== null) await this.openMemberThread(tapped.member, tapped.thread);
  }

  /**
   * A tapped limit alert the worker reports: Limits on the machine of the group
   * it names, else on the core that served the page. A machine of the group
   * still connecting gets the same few seconds a thread does.
   */
  async openLimits(member?: unknown): Promise<void> {
    let target: Store | undefined;
    if (typeof member === 'string' && /^[0-9a-f]{64}$/.test(member)) {
      // The same guards as a thread's tap: a newer tap or the user's own navigation wins.
      const found = await this.#memberStore(member, 10_000);
      if (found === 'superseded') return;
      if (found !== 'timeout') target = found;
    }
    target ??= this.machines.find((entry) => entry.store.endpointUrl !== null && servesThisPage(entry.store.endpointUrl))?.store ?? store;
    await this.select(target);
    target.showSettings('limits', null, { here: true });
  }

  async openNotification(key: string): Promise<void> {
    // A limit alert names a machine and no thread: its Limits page opens.
    const limits = limitsMachine(key);
    if (limits !== null) {
      const target = limits ? this.machines.find((m) => m.store.machineId === limits || m.id === limits)?.store : store;
      if (!target) return;
      await this.select(target);
      target.showSettings('limits', null, { here: true });
      return;
    }
    let machineId: string | null = null,
      threadId = key;
    try {
      const pair: unknown = JSON.parse(key);
      if (Array.isArray(pair) && pair.length === 2 && pair.every((v) => typeof v === 'string'))
        [machineId, threadId] = pair as [string, string];
    } catch {
      /* legacy local id */
    }
    const target = machineId ? this.machines.find((m) => m.store.machineId === machineId || m.id === machineId)?.store : store;
    if (target) await this.select(target, threadId);
  }

  /**
   * The machine whose core has this id: by the id its hello gave, else by the
   * one the group knows it by before it answered. A connected one wins over a
   * twin still connecting under another address.
   */
  machineOf(coreId: string): Machine | null {
    const matches = this.machines.filter((machine) => machine.store.core?.coreId === coreId || GroupLinks.coreOf(machine) === coreId);
    return matches.find((machine) => machine.store.connection === 'ready') ?? matches[0] ?? null;
  }

  /** Resolve an answer's thread address on its owning machine, including an unlisted archive. */
  async openThreadLink(owner: Store, from: string | undefined, where: string | null, threadId: string): Promise<void> {
    const generation = ++this.#generation, lifecycle = this.#lifecycle;
    const active = this.active, navigation = active.navigationGeneration;
    const client = owner.client, ownerNavigation = owner.navigationGeneration;
    const current = () => generation === this.#generation && lifecycle === this.#lifecycle && this.active === active
      && active.navigationGeneration === navigation && owner.client === client
      && owner.navigationGeneration === ownerNavigation;
    await openThreadLink(this, owner, from, where, threadId, current);
  }

  /** A click on a thread link `renderMarkdown` drew opens that thread; true when it was one. */
  followThreadLink(event: MouseEvent, owner: Store | undefined, from: string | undefined): boolean {
    const anchor = event.target instanceof Element ? event.target.closest<HTMLAnchorElement>('a[data-thread-address]') : null;
    if (!anchor) return false;
    event.preventDefault();
    const address = threadAddress(anchor.dataset.threadAddress!);
    if (address && owner) void this.openThreadLink(owner, from, address.where, address.threadId);
    return true;
  }

  /** Resolve the authenticated core identity before using a machine-scoped thread id. `woken`: a member the same click already woke. */
  async openAgentThread(owner: Store, self: AgentAddress, address: AgentAddress, woken?: string): Promise<void> {
    const generation = ++this.#generation;
    const lifecycle = this.#lifecycle;
    const active = this.active;
    const navigation = active.navigationGeneration;
    let target: Store | undefined;
    if (address.coreId === self.coreId) target = owner;
    else {
      const candidates = this.machines.filter(machine => machine.store !== owner && machine.store.connection === 'ready' && machine.store.client !== null);
      const identities = await Promise.all(candidates.map(async machine => {
        const client = machine.store.client!, returns = machine.store.returns;
        try {
          const view = await client.call('collaboration.get', { threadId: address.threadId });
          return { machine, client, returns, coreId: view.self.coreId };
        }
        catch { return null; }
      }));
      if (generation !== this.#generation || lifecycle !== this.#lifecycle || navigation !== active.navigationGeneration) return;
      // Another lookup may have kept this one waiting: the answer counts only for the connection that gave it, still listed
      // and ready, its client neither replaced nor back from a lost socket (`returns`), behind which another core may answer.
      target = identities.find(identity => identity?.coreId === address.coreId && this.machines.includes(identity.machine)
        && identity.machine.store.client === identity.client && identity.machine.store.returns === identity.returns
        && identity.machine.store.connection === 'ready')?.machine.store;
    }
    if (!target) {
      if (address.coreId !== woken) this.groups.retry(address.coreId);
      owner.error = strings.coordination.machineNotConnected;
      return;
    }
    await this.select(target, address.threadId);
  }

  close(): void {
    ++this.#lifecycle;
    ++this.#generation;
    for (const machine of [...this.machines, ...this.previews]) {
      machine.store.client?.close();
      machine.store.detach();
    }
    this.machines = [];
    this.previews = [];
    this.active = store;
  }
}

export const workspace = new Workspace();
onLocaleSwitch(() => workspace.relabelDefaults());
// A bot's imported picture comes from the machine on screen first, then the others of the group.
pictureSources(() => [workspace.active, ...workspace.machines.map(machine => machine.store)]);
showDeviceNotices(() => workspace.active); // The device's notifications switch speaks on the machine on screen.
// A toast about a machine this page does not serve names that machine as its pushes do.
setNotificationCore((store) => {
  const machine = workspace.machines.find((entry) => entry.store === store);
  return machine === undefined ? undefined : GroupLinks.coreOf(machine);
});
// Kinds changed while another machine is shown still reach the one holding the subscription.
setPushHomeClient((home) => workspace.machines.find((machine) => (machine.store.endpointUrl ?? '') === home)?.store.client ?? null);

// A desktop app's `ui.reveal`, answered by whichever machine's Store received it.
onReveal((from, target) => reveal(workspace, from, target));
