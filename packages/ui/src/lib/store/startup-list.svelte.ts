import { withoutTrailingSlashes, type Thread, type ThreadSummary } from '@boite/contracts';
import type { Client } from '../client';
import { heldDeviceId } from '../device-key';
import type { Endpoint } from '../endpoint-storage';
import { idleWork } from '../idle';
import { projectThreadView, type ProjectGroupLayout } from '../project-thread-view.svelte';
import { projectKey } from '../project-view.svelte';
import { deviceScope, SNAPSHOT_READ_WAIT_MS, threadSnapshots, tokenScope, type KeptAgents, type KeptSince, type StartupList } from '../thread-snapshots';
import { summaryOf } from '../thread-rows';
import { installStatesOf } from './accounts.svelte';
import type { StoreContext } from './context';
import { listPayload } from './list-payload';
import { probeKey } from './models.svelte';

/**
 * The copy's agents as the Store holds them: a list the machine replaced is no longer the same object. The providers and
 * accounts (null once both are live) and the open conversation's models (`Models.keeps`) are each the copy's until their
 * own answer: a machine lists its agents at hello but probes an account's models only when asked.
 */
/**
 * What the copy put in the Store of the agents. The providers as the list it set, which only a whole list of the
 * machine's replaces; the accounts row by row, since the machine also sends one alone (`accounts.updated`) and the
 * others stay the copy's until its account list; the probe key of the models it kept.
 */
interface ShownAgents { providers: unknown; accounts: Set<unknown> | null; models: string | null; proxy: string | null }

/** How long a copy shows with no hello before its notice says so: a machine that answers says hello well within it. */
const COPY_NOTICE_MS = 3000;
/** The copy is written this long after what it opens on changed. */
const SAVE_AFTER_MS = 350;
/** And this seldom while only rows change, which agents at work do several times a second: every row read and packed again, for changes the next launch asks its machine for. */
const SAVE_ROWS_EVERY_MS = 60_000;

const scopeUrl = (endpoint: Endpoint) => endpoint.local ? 'local' : withoutTrailingSlashes(endpoint.url);

/** Match only the credential already held by this installation. Pairing grants and tickets are not identities. */
async function endpointScope(endpoint: Endpoint): Promise<string | undefined> {
  if (endpoint.grant || endpoint.ticket) return undefined;
  const url = scopeUrl(endpoint);
  if (endpoint.signs) {
    const id = await heldDeviceId();
    return id === null ? undefined : deviceScope(url, endpoint.signs, id);
  }
  return endpoint.token ? tokenScope(url, endpoint.token) : undefined;
}

type LayoutState = { groups: string[][]; folds: string };
const layoutNow = (): LayoutState => {
  const view = projectThreadView;
  return { groups: [view.working, view.done, view.archived, view.quiet].map(group => [...group]), folds: JSON.stringify([view.folds, view.recent]) };
};
/** Whether the folds, or the groups of `keys`, changed between two states. */
const moved = (was: LayoutState, now: LayoutState, keys: ReadonlySet<string>): boolean => was.folds !== now.folds ||
  now.groups.some((group, i) => JSON.stringify(group.filter(key => keys.has(key))) !== JSON.stringify(was.groups[i]!.filter(key => keys.has(key))));

/** Set each time a startup list is kept: `bench/startup-restore.ts` waits on it. */
const LIST_MARK = 'boite:startup-list';

/** The write of the copy that waits, for `rows` alone or not, or that is `reading` them: what changes then is `missed`. */
interface Kept { since: KeptSince; rows: ThreadSummary[] | null }
interface Save { rows: boolean; reading: boolean; missed: 'rows' | 'all' | null; current(): boolean; stop(): void }

/** A Store's provisional startup rows and the live revision that can replace them on disk. */
export class StartupListState {
  painted = $state(false);
  projectIdentity = $state.raw<StartupList['projectIdentity']>();
  history = $state.raw<ThreadSummary[]>([]);
  /**
   * Which machine the copy painted before any hello was written by, and as whom: its core id and principal, read from the
   * encrypted list this credential (`scope`) wrote. Held until a hello replaces it (`verify`) or a purge takes the copy, so a
   * machine off at launch still opens its conversations from this device, read-only (`offlineCopy`).
   */
  identity = $state.raw<{ machine: string; principal: StartupList['principal']; at?: number } | null>(null);
  /**
   * The conversations this Store showed from the copy: each stays read-only, after the hello too, until the machine's own
   * page replaces it (`fromCopy`). With the time of its page when the list knows of a later change.
   */
  copied = $state.raw<ReadonlyMap<string, number | undefined>>(new Map());
  /** Notes a page read from the copy, or, with `copied` false, the machine's page that replaced it. */
  note(threadId: string, copied: boolean, behind?: number): void {
    if (this.copied.has(threadId) === copied) return;
    const next = new Map(this.copied);
    if (copied) next.set(threadId, behind); else next.delete(threadId);
    this.copied = next;
  }
  /** Until when what shows of a conversation is what its machine had; undefined when an older build kept it. */
  asOf(threadId: string | undefined): number | undefined { return (threadId && this.copied.get(threadId)) || this.identity?.at; }
  /** The identity has stood `COPY_NOTICE_MS` with no hello (`offlineCopyNotice`). */
  overdue = $state(false);
  #overdue: ReturnType<typeof setTimeout> | undefined;
  /** Reads of the copy still running: a machine that refused its socket meanwhile may yet show from it (`errorOffline`). */
  reading = $state(0);
  scope: string | undefined;
  #endpoint: Endpoint | null = null;
  /**
   * What the current client's hello presents (ws-client `#helloParams`), for a refusal to purge that credential and no other:
   * a grant or a ticket until traded, then its device key for the machine it signs for, or its token.
   */
  #hello: { client: Client; trading: boolean; signs: string | null; token: string } | null = null;
  #credentialRevision = 0;
  /**
   * The current client said hello and the Store took its identity: from then on, a copy read late, even across a
   * dropped socket, never paints as provisional rows again. Its folds and open land only while that socket is live,
   * in the initial window: until the boot stops waiting for it (`finishRestore`), or else until the first live lists
   * plus `SNAPSHOT_READ_WAIT_MS`.
   */
  #verified = false;
  #deadline = Infinity;
  /** The live archived history arrived: a late copy does not replace it. */
  #liveHistory = false;
  /** The thread the copy showed before hello, at the open generation it did. */
  #shownOpen: { id: string; generation: number } | null = null;
  /** Disk pages remain provisional through navigation and credential handover until the core confirms them. */
  readonly #pages = new Map<string, { scope: string; revoked: boolean }>();
  /**
   * What the copy put on screen and no live answer has replaced yet: a purge takes off these parts and no others. The
   * projects (with their groups and folds) until `projects.list`, the rows until the thread list, and the archived rows it added.
   */
  #preview: {
    scope: string; machine: string; principal: StartupList['principal']; keys: Map<string, string>; folds: boolean; projects: boolean; threads: boolean;
    history: Set<string>;
    /** The rows still the copy's: one the machine sent whole since (`heard`) is live, and a purge keeps it. */
    rows: { projects: Set<string>; threads: Set<string> };
    /** The agents the copy put in the Store, as it holds them, until the machine lists its own (`agentsLoaded`). */
    agents: ShownAgents | null;
    /** The project categories the copy put in the Store, until the machine's own replace that list (`#showsCategories`). */
    categories: StartupList['categories'];
  } | null = null;
  /** The copy held the machine's whole list: its rows, or null when they are the ones on screen, until the live list or a purge. */
  #kept: Kept | null = null;
  #projectsLoaded = false;
  #threadsLoaded = false;
  #listed: (() => void)[] = [];
  #restoring: Promise<void> | null = null;
  #save: Save | undefined;
  #savedAt = -Infinity;
  /** The last change the machine told: the copy is right as of then, however later it is written. */
  #heardAt = 0;
  #unlisten: (() => void) | undefined;
  #blocked = false;

  constructor(private readonly ctx: StoreContext) {}

  get authenticatedEndpoint(): boolean { return this.#endpoint !== null; }

  provisionalPage(id: string, scope: string): void {
    if (this.#pages.get(id)?.scope !== scope) this.#pages.set(id, { scope, revoked: false });
  }
  provisionalSummary(id: string): void {
    const scope = this.#summaryScope(id);
    if (scope !== undefined && !this.#pages.has(id)) this.provisionalPage(id, scope);
  }
  confirmedPage(id: string): void { this.#pages.delete(id); }
  hasProvisionalPage(id: string): boolean { return this.#pages.has(id); }
  canOverlaySummary(id: string): boolean {
    const scope = this.#summaryScope(id);
    return scope === undefined || scope === this.#pages.get(id)?.scope;
  }

  #summaryScope(id: string): string | undefined {
    const preview = this.#preview;
    if (preview && (preview.rows.threads.has(id) || preview.history.has(id))) return preview.scope;
  }

  /** A failed navigation can go back to a page it left, as long as that page was not revoked meanwhile. */
  pageStillAllowed(id?: string): () => boolean {
    const page = id === undefined ? undefined : this.#pages.get(id);
    return () => !page?.revoked;
  }

  #watch(endpoint: Endpoint): void {
    const snapshots = threadSnapshots();
    if (!snapshots) return;
    this.#endpoint = endpoint;
    this.#unlisten?.();
    this.#unlisten = snapshots.onPurge(({ machines, urls, all, scope }) => {
      const { store } = this.ctx;
      if (all || machines.includes(store.core?.coreId ?? this.#preview?.machine ?? '') || urls.includes(withoutTrailingSlashes(endpoint.url))) this.discard(true);
      else if (scope !== undefined) {
        const own = scope === this.scope;
        if (own) this.#block();
        const handled = this.#handles(scope), marks = this.#marksUnder(scope, own);
        this.#forget(true, scope);
        this.#dropCopied(handled, marks);
      }
    });
  }

  /** Settles once the copy painted, or found nothing to paint. */
  previewLocal(endpoint: Endpoint, requested: string | null): Promise<void> {
    this.#watch(endpoint);
    const current = () => !this.#blocked && !this.#verified && this.ctx.client?.state !== 'ready' &&
      (this.#endpoint === endpoint || (this.painted && this.#endpoint?.local === true && this.#endpoint.token === endpoint.token));
    const navigation = this.ctx.threads.openGeneration;
    return this.#counted(endpointScope(endpoint).then(scope => {
      if (scope && current()) return this.#paintFrom(endpoint, scope, requested, navigation, current);
    })).catch(() => undefined);
  }

  #hold(identity: StartupListState['identity']): void {
    clearTimeout(this.#overdue);
    this.identity = identity;
    this.overdue = false;
    if (identity) this.#overdue = setTimeout(() => { this.overdue = true; }, COPY_NOTICE_MS);
  }

  #counted<T>(read: Promise<T>): Promise<T> {
    this.reading++;
    return read.finally(() => { this.reading--; });
  }

  /** Held before the read, so a revocation purging that credential meanwhile takes the rows off (`#watch`). */
  #paintFrom(endpoint: Endpoint, scope: string, requested: string | null, navigation: number, current: () => boolean): Promise<void> {
    this.scope = scope;
    return this.#restore(endpoint, scope, requested, navigation, current);
  }

  /** Another remembered machine, not connected yet: its copy paints with no client. Whether it painted. */
  async preview(endpoint: Endpoint): Promise<boolean> {
    this.#watch(endpoint);
    const current = () => !this.#blocked && !this.#verified && !this.ctx.client && this.#endpoint === endpoint;
    const navigation = this.ctx.threads.openGeneration;
    try {
      await this.#counted(endpointScope(endpoint).then(scope => scope && current() ? this.#paintFrom(endpoint, scope, null, navigation, current) : undefined));
    } catch { /* drawn when it connects */ }
    return this.painted && current();
  }

  /** The rows painted before any client stay when the client comes with the credential they were read under. */
  keepsPreview(endpoint: Endpoint): boolean {
    const shown = this.#endpoint;
    if (this.#blocked || this.ctx.client || !this.painted || !shown) return false;
    if (shown.local === true) return endpoint.local === true && endpoint.token === shown.token;
    return endpoint.local !== true && endpoint.grant === undefined && endpoint.ticket === undefined &&
      endpoint.url === shown.url && endpoint.token === shown.token && endpoint.signs === shown.signs;
  }

  /** `signs`: the machine a grant's device key already signs for, remembered from an earlier pairing. */
  attach(endpoint: Endpoint, client: Client, restore: boolean, requested: string | null, signs: string | null = null): void {
    this.#watch(endpoint);
    if (!this.#endpoint) return;
    this.#hello = { client, trading: endpoint.grant !== undefined || endpoint.ticket !== undefined, signs: endpoint.signs ?? signs, token: endpoint.token };
    this.#verified = false;
    this.#deadline = Infinity;
    this.#liveHistory = false;
    // Rows painted before the client (`previewLocal`) stay with it, and so does the thread they showed.
    if (!this.painted) this.#shownOpen = null;
    const generation = this.ctx.clientGeneration;
    const navigation = this.ctx.threads.openGeneration;
    const revision = ++this.#credentialRevision;
    const current = () => this.ctx.currentClient(client, generation) && this.#credentialRevision === revision && !this.#blocked;
    const restoring = endpointScope(endpoint).then(async scope => {
      if (!current() || scope === undefined) return;
      // Rows drawn before the client under another credential (a device key replaced meanwhile) are not this one's.
      if (this.painted && this.scope !== undefined && this.scope !== scope) this.#clearPreview();
      this.scope = scope;
      this.changed();
      if (restore && !this.painted) await this.#restore(endpoint, scope, requested, navigation, current);
    }).catch(() => undefined);
    this.#restoring = restore ? this.#counted(restoring) : null;
  }

  /** Give a fast hello's local read a chance to settle before opening the default draft. */
  async finishRestore(): Promise<void> {
    if (!this.#restoring || this.ctx.client?.state !== 'ready') return;
    this.#deadline = Infinity;
    await this.#restored(this.#restoring);
    // The boot lands now: a read later than that is too late for it.
    this.#deadline = Date.now();
  }

  /** Waits `SNAPSHOT_READ_WAIT_MS` of a free page: the work that builds the first picture holds the read back too, and each stretch of it counts for one step. */
  async #restored(restoring: Promise<void>): Promise<void> {
    let steps: ReturnType<typeof setInterval> | undefined, left = 5;
    const late = new Promise<void>(resolve => { steps = setInterval(() => { if (--left === 0) resolve(); }, SNAPSHOT_READ_WAIT_MS / left); });
    await Promise.race([restoring, late]).finally(() => clearInterval(steps));
  }

  /**
   * The list the copy kept whole, for a launch to ask its machine only for what changed since. Not once the machine runs
   * another version, whose rows may say more.
   */
  async keptList(): Promise<Kept | null> {
    if (!this.#kept && !this.#threadsLoaded && this.#restoring) await this.#restored(this.#restoring);
    return this.#kept?.since.version === this.ctx.store.core?.version ? this.#kept : null;
  }
  /** Whether those rows are still there to change: a purge may have taken them while the machine answered. */
  stillKept(kept: Kept): boolean { return this.#kept === kept; }

  async #restore(endpoint: Endpoint, scope: string, requested: string | null, navigation: number, current: () => boolean): Promise<void> {
    const snapshots = threadSnapshots();
    const live = () => this.#verified || this.ctx.client?.state === 'ready';
    const layout = layoutNow();
    // The Store holds the identity hello validated; before it, the endpoint's word for its machine.
    const answered = live() ? this.ctx.store.core?.coreId : undefined;
    const cached = await snapshots?.readList(scope, answered ?? endpoint.signs ?? endpoint.coreId);
    if (!snapshots || !cached || !current()) return;
    const { store, threads } = this.ctx;
    const { machine, list } = cached;
    const ready = live();
    // After hello, what the copy adds (folds, the open thread) lands only in the window the boot waits for it.
    if (ready && (this.ctx.client?.state !== 'ready' || Date.now() >= this.#deadline || store.core?.coreId !== machine || store.principal !== list.principal)) return;
    if (list.since && !this.painted && !this.#threadsLoaded) this.#kept = { since: list.since, rows: ready ? list.threads : null };
    if (!this.painted) {
      if (!ready) this.projectIdentity = list.projectIdentity;
      const keys = this.#projectKeys(endpoint, list.projects);
      if (!ready) projectThreadView.restore(new Set(keys.values()), list.layout, store.visible);
      else this.#lateLayout(endpoint, new Set(keys.values()), list.layout, layout);
      // After hello the machine's archived rows come with its lists: a copy read then adds none it could not take back.
      if (!ready && !this.#liveHistory) this.history = list.history ?? [];
      if (!ready) {
        this.#preview = {
          scope, machine, principal: list.principal, keys, folds: store.visible && list.layout?.folds !== undefined,
          projects: true, threads: true, history: new Set(this.history.map(row => row.id)),
          rows: { projects: new Set(list.projects.map(project => project.id)), threads: new Set(list.threads.map(row => row.id)) },
          agents: this.#showAgents(list.agents), categories: list.categories
        };
        this.#hold({ machine, principal: list.principal, at: list.at });
        store.projects = list.projects;
        store.collapsedProjects = list.collapsed;
        if (list.categories) store.projectCategories = list.categories;
        store.threads = list.threads;
        this.painted = true;
      }
    }
    const id = requested ?? list.open;
    if (id === null || threads.openGeneration !== navigation || !store.visible || store.page !== 'chat') return;
    if (ready) {
      // A link's thread is the boot's to open, with its page and errors (`Connection.boot`): it waits for this read.
      if (requested !== null || store.openThread?.id === id) return;
      await this.#landGone(store.open(id, false, { restored: true }), current);
      return;
    }
    if (store.openThread?.id !== id && !threads.restoreStartup(id)) return;
    if (requested === null) this.#shownOpen = { id, generation: threads.openGeneration };
    await this.#restorePage(id, machine, scope, current);
  }

  async #restorePage(id: string, machine: string, scope: string, current: () => boolean): Promise<void> {
    const { store, threads } = this.ctx, generation = threads.openGeneration;
    const page = await threadSnapshots()?.read(machine, id, scope);
    if (page && current() && this.scope === scope && !this.#verified && this.ctx.client?.state !== 'ready' && store.visible && store.page === 'chat' &&
      threads.openGeneration === generation && store.openThread?.id === id && threads.restoreStartup(id, page.thread)) this.provisionalPage(id, scope);
  }

  /**
   * After hello, the copy's groups only for projects the machine still lists, and nothing at all if the user, or anything,
   * moved the layout of those projects or the folds since the read began.
   */
  #lateLayout(endpoint: Endpoint, keys: Set<string>, layout: ProjectGroupLayout | undefined, was: LayoutState): void {
    if (moved(was, layoutNow(), keys)) return;
    if (this.#projectsLoaded) {
      const listed = new Set(this.#projectKeys(endpoint, this.ctx.store.projects).values());
      for (const key of keys) if (!listed.has(key)) keys.delete(key);
    }
    const groups = layout && Object.fromEntries(Object.entries(layout.groups).map(([kind, group]) => [kind, group.filter(key => keys.has(key))]));
    projectThreadView.restore(keys, layout && { ...layout, groups: groups as ProjectGroupLayout['groups'] }, this.ctx.store.visible);
  }

  /**
   * This open moves the boot's own guard: a cached thread deleted since lands as the boot would, unless a click came first.
   * Only once the live lists are in: the copy's rows could still pick the deleted project.
   */
  async #landGone(opening: Promise<void>, current: () => boolean): Promise<void> {
    const { store, threads } = this.ctx, own = threads.openGeneration;
    const gone = () => threads.openGeneration === own && !store.openThread && !store.draft && current();
    await opening;
    if (!gone()) return;
    if (!this.#projectsLoaded || !this.#threadsLoaded) await new Promise<void>(resolve => this.#listed.push(resolve));
    if (gone()) await store.automatic(() => store.openLanding());
  }

  #flushListed(): void {
    if (!this.#projectsLoaded || !this.#threadsLoaded) return;
    if (this.#verified && this.#deadline === Infinity) this.#deadline = Date.now() + SNAPSHOT_READ_WAIT_MS;
    for (const resolve of this.#listed.splice(0)) resolve();
  }

  /** The hello's reopen of the open thread. The one the copy showed, no open since, leaves quietly if the machine no longer has it. */
  reopen(threadId: string): Promise<void> {
    const { threads } = this.ctx;
    const shown = this.#shownOpen?.id === threadId && this.#shownOpen.generation === threads.openGeneration;
    this.#shownOpen = null;
    const opening = this.ctx.store.open(threadId, false, { requests: false, listed: true, restored: shown });
    const client = this.ctx.client, generation = this.ctx.clientGeneration;
    // The landing waits for the lists; the reopen, which the hello's other reads wait for, does not.
    if (shown && client) void this.#landGone(opening, () => this.ctx.currentClient(client, generation) && !this.#blocked).catch(() => undefined);
    return opening;
  }

  /**
   * A grant or ticket was traded for a stable credential (`traded`, what the socket presents from now on), or a key enrolled
   * for the next connection. Keep the current Store, with its new scope.
   */
  credential(endpoint: Endpoint, client: Client, traded = false): void {
    if (!this.#endpoint) return;
    const hello = this.#hello;
    if (traded && hello?.client === client) Object.assign(hello, { trading: false }, endpoint.signs === undefined ? { token: endpoint.token } : { signs: endpoint.signs });
    const generation = this.ctx.clientGeneration;
    const revision = ++this.#credentialRevision;
    void endpointScope(endpoint).then(scope => {
      if (!this.ctx.currentClient(client, generation) || this.#credentialRevision !== revision || this.#blocked) return;
      if (this.scope !== scope) {
        this.#stopSave();
      }
      this.scope = scope;
      this.changed();
      if (this.ctx.store.openThread) this.ctx.threads.snapshots.schedule(this.ctx.store.openThread.id);
    }).catch(() => undefined);
  }

  verify(client: Client): void {
    this.#verified = true;
    this.#hold(null);
    if (!this.#preview) return;
    if (this.ctx.store.core?.coreId !== this.#preview.machine || client.principal !== this.#preview.principal) {
      const marks = this.#marksUnder(this.#preview.scope, true);
      this.#clearPreview();
      this.history = [];
      this.#unmark(marks);
      return;
    }
    this.#settlePreview();
  }

  /** Every part the copy showed was answered live: a purge has nothing of it left to take off. */
  #settlePreview(): void {
    const preview = this.#preview;
    if (preview && this.#verified && !preview.projects && !preview.threads && !preview.history.size && !this.#showsAgents(preview.agents) && !this.#showsCategories()) this.#preview = null;
  }

  /** The categories on screen are still the copy's: the machine answers them after its projects. */
  #showsCategories(): boolean {
    const kept = this.#preview?.categories;
    return !!kept?.length && this.ctx.store.projectCategories === kept;
  }

  #showsAgents(agents: ShownAgents | null): boolean {
    return !!agents && (agents.providers !== null || this.#copyAccounts(agents) || (agents.models !== null && (this.ctx.models.keeps(agents.models) || this.ctx.models.lends(agents.models))));
  }

  /** Some account on screen is still a row the copy put there. */
  #copyAccounts(agents: ShownAgents): boolean {
    const rows = agents.accounts;
    return !!rows && this.ctx.store.accounts.some(account => rows.has(account));
  }

  /** The Store's providers or some of its accounts are still the copy's: nothing drawn from them is written outside the copy. */
  holdsCopyAgents(): boolean {
    const agents = this.#preview?.agents;
    return !!agents && (this.ctx.store.providers === agents.providers || this.#copyAccounts(agents));
  }

  /** The Store's providers are still the copy's. */
  holdsCopyProviders(): boolean { return !!this.#preview?.agents && this.ctx.store.providers === this.#preview.agents.providers; }

  /** The account on screen under `accountId` is still a row the copy put there. */
  isCopyAccount(accountId: string): boolean {
    const rows = this.#preview?.agents?.accounts, account = this.ctx.store.accountOf(accountId);
    return !!rows && !!account && rows.has(account);
  }

  /** Some account on screen is still the copy's: its label is not yet the machine's to share (old favorites). */
  holdsCopyAccounts(): boolean {
    const agents = this.#preview?.agents;
    return !!agents && this.#copyAccounts(agents);
  }

  /**
   * The copy's agents, while the machine has listed none of its own: the composer's chips (the model, its effort,
   * the permission) read them, so the row under the field is drawn whole before hello and stays as it is after.
   */
  #showAgents(agents: KeptAgents | undefined): ShownAgents | null {
    const { store } = this.ctx;
    if (!agents || store.providers.length > 0 || store.accounts.length > 0) return null;
    store.providers = agents.providers;
    store.installStates = installStatesOf(agents.providers);
    store.accounts = agents.accounts;
    const kept = agents.models && !store.probedModels[agents.models.key] ? agents.models : null;
    if (kept) this.ctx.models.showKept(kept.key, kept.list);
    // Read back through the Store: the rows as it holds them, which every partial update of the list keeps.
    return { providers: store.providers, accounts: new Set(store.accounts), models: kept?.key ?? null, proxy: agents.proxy ?? null };
  }

  /** What the copy showed of the agents and the machine did not replace goes with the rest of the copy. */
  #dropAgents(agents: ShownAgents | null): void {
    if (!agents) return;
    const { store } = this.ctx;
    if (store.providers === agents.providers) { store.providers = []; store.installStates = {}; }
    const rows = agents.accounts;
    if (rows && this.#copyAccounts(agents)) store.accounts = store.accounts.filter(account => !rows.has(account));
    if (agents.models !== null) this.ctx.models.dropKept(agents.models);
  }

  /**
   * The machine listed its providers or its accounts: each list that is its own, a purge leaves alone. The copy's model
   * list stays the copy's until the machine answers that account's own (`Models.keeps`), and goes as soon as the
   * machine's account list no longer names that account, which no answer of its own will replace. An account that only
   * fails to list keeps it on screen as a failed probe keeps a cached list, until a purge or the next list.
   * Its account list keeps the rows the copy put (`retainRows`), now the machine's own.
   */
  agentsLoaded(list: 'providers' | 'accounts'): void {
    const agents = this.#preview?.agents, { store, models } = this.ctx;
    if (agents) {
      if (store.providers !== agents.providers) agents.providers = null;
      if (list === 'accounts' || !this.#copyAccounts(agents)) agents.accounts = null;
      const kept = agents.models;
      if (agents.accounts === null && kept !== null && !store.accounts.some(account => probeKey(account.providerId, account.id) === kept)) models.dropKept(kept);
    }
    // Lists answered while the agents were the copy's go to the models cache with the machine's own, and old favorites
    // take their labels from the machine's accounts.
    if (!this.holdsCopyAgents()) models.releaseSave();
    if (list === 'accounts') models.syncFavorites();
    this.changed();
  }

  /** The machine's settings name the subscription proxy it answers lists under: the copy's model list, answered under
   * another (changed while the app was closed), goes with the scales it lent, as a changed agent's would. */
  proxyIn(now: string | null): void {
    const agents = this.#preview?.agents;
    if (agents && agents.models !== null && agents.proxy !== now) {
      this.ctx.models.dropKept(agents.models);
      agents.models = null;
    }
    // A list held back for want of these settings is written now (`#keptAgents`).
    this.changed();
  }

  /**
   * The agents a copy keeps: the composer of the conversation it opens on reads them before hello. A list still the
   * shown copy's is written back only into that copy's own scope.
   */
  #keptAgents(open: Thread | null, scope: string): KeptAgents | undefined {
    const { store, models } = this.ctx;
    if (store.providers.length === 0) return undefined;
    const key = open ? probeKey(open.providerId, open.accountId) : null;
    const preview = this.#preview;
    // Providers or accounts still the copy's are written back only into the copy's own scope.
    if (preview?.agents && preview.scope !== scope && this.holdsCopyAgents()) return undefined;
    // Lists neither the copy's nor sent by this client may be another machine's.
    if (!this.holdsCopyAgents() && !this.ctx.connection.agents.listed()) return undefined;
    const ours = key !== null && (!models.keeps(key) || (preview?.scope === scope && preview.agents?.models === key));
    const answered = ours ? models.answeredOf(key) : undefined;
    // A scale the machine or the plain cache named and the last answer did not stays with the list (`Models.answeredOf`);
    // one the copy lent it (`Models.lends`) is written back only into the copy's own scope, so the next launch draws it
    // again even when the model's own read never answers.
    const copied = preview?.scope === scope && preview.agents?.models === key;
    const list = answered && copied ? models.modelsOf(open!.providerId, open!.accountId) : answered;
    // The proxy that list was answered under: the copy's own while it is still the copy's, else the one this load's
    // settings name; before those come (a reconnect's may lag its lists) there is none, and the list waits for them.
    const proxy = key !== null && copied && models.keeps(key) ? preview!.agents!.proxy : this.ctx.connection.agents.proxyOfLoad();
    return {
      providers: $state.snapshot(store.providers), accounts: $state.snapshot(store.accounts),
      models: key !== null && list && proxy !== undefined ? { key, list: $state.snapshot(list) } : null,
      ...(proxy ? { proxy } : {})
    };
  }

  #projectKeys(endpoint: Endpoint, projects: StartupList['projects']): Map<string, string> {
    const machine = { id: endpoint.url, label: '', store: this.ctx.store };
    return new Map(projects.map(project => [project.id, projectKey({ machine, project })]));
  }

  projectsLoaded(): void {
    this.#projectsLoaded = true;
    if (this.#preview) { this.#preview.projects = false; this.#preview.rows.projects.clear(); }
    this.#settlePreview();
    this.#flushListed();
    this.changed();
  }

  /** Rows left to a newer read are the only ones that can still come from the copy. */
  keepProvisionalThreads(held: ReadonlyMap<string, unknown>): void {
    const cached = this.#preview?.rows.threads;
    if (!cached || held.has('all')) return;
    for (const id of cached) if (!held.has(id)) cached.delete(id);
  }

  threadsLoaded(): void {
    this.#threadsLoaded = true;
    this.#kept = null;
    if (this.#preview) { this.#preview.threads = false; this.#preview.rows.threads.clear(); }
    this.#settlePreview();
    this.#flushListed();
    this.changed();
  }

  rememberHistory(projects: readonly string[], rows: ThreadSummary[]): void {
    if (!this.#endpoint || this.#blocked) return;
    const ids = new Set(projects);
    this.#liveHistory = true;
    this.history = this.history.filter(row => row.projectId !== null && !ids.has(row.projectId)).concat(rows);
    const cached = this.#preview?.history;
    if (cached) {
      for (const row of rows) cached.delete(row.id);
      const kept = new Set(this.history.map(row => row.id));
      for (const id of cached) if (!kept.has(id)) cached.delete(id);
      this.#settlePreview();
    }
    this.changed();
  }

  /** A whole row from the machine (an event, an answer): the copy's row of that id is now the machine's. Offline edits do not count. */
  heard(kind: 'projects' | 'threads', id: string): void {
    if (this.ctx.store.connection === 'ready') this.#preview?.rows[kind].delete(id);
    this.changed(true);
  }

  /** Something the copy keeps changed: only `rows` of the list, or what it opens on. */
  changed(rows = false): void {
    // A model list the machine answered may have replaced the last of what the copy showed.
    this.#settlePreview();
    const { store } = this.ctx, held = this.#save;
    if (store.connection === 'ready') this.#heardAt = Date.now();
    if (held?.reading) { if (held.missed !== 'all') held.missed = rows ? 'rows' : 'all'; return; }
    const machine = store.core?.coreId, principal = store.principal, scope = this.scope;
    const endpoint = this.#endpoint, snapshots = threadSnapshots();
    if (held?.current() && (rows || !held.rows) || !snapshots || !machine || !scope || !endpoint || this.#blocked ||
      !this.#projectsLoaded || !this.#threadsLoaded || store.connection !== 'ready' ||
      (principal !== 'owner' && principal !== 'session')) return;
    held?.stop();
    const mark = snapshots.markList(machine, scope, withoutTrailingSlashes(endpoint.url));
    const current = () => this.#endpoint === endpoint && this.scope === scope && !this.#blocked && store.core?.coreId === machine;
    const wait = Math.max(SAVE_AFTER_MS, rows ? this.#savedAt + SAVE_ROWS_EVERY_MS - performance.now() : 0);
    const save: Save = this.#save = { rows, reading: false, missed: null, current, stop() {} };
    save.stop = idleWork(this.#write(save, endpoint, scope, principal, current, plain => snapshots.writeList(machine, scope, mark, plain, current)), wait);
  }

  #stopSave(): void {
    this.#save?.stop();
    this.#save = undefined;
  }

  *#write(save: Save, endpoint: Endpoint, scope: string, principal: StartupList['principal'], current: () => boolean, keep: (plain: Uint8Array<ArrayBuffer>) => Promise<boolean>): Generator<void, void> {
    save.reading = true;
    this.#savedAt = performance.now();
    try {
      // A link lost since does not matter: what the machine said until then is what the next launch shows.
      if (current() && this.#projectsLoaded && this.#threadsLoaded) yield* this.#copy(endpoint, scope, principal, current, keep);
    } finally {
      this.#save = undefined;
      if (save.missed) this.changed(save.missed === 'rows');
    }
  }

  *#copy(endpoint: Endpoint, scope: string, principal: StartupList['principal'], current: () => boolean, keep: (plain: Uint8Array<ArrayBuffer>) => Promise<boolean>): Generator<void, void> {
    const { store } = this.ctx, shown = store.openThread;
    const id = shown && !shown.incognito && !shown.incognitoParent && store.page === 'chat' ? shown.id : null;
    const projects = $state.snapshot(store.projects) as StartupList['projects'];
    const { hostname, dataDir, channel } = store.core!;
    const layout = projectThreadView.snapshot(new Set(this.#projectKeys(endpoint, projects).values()), store.visible);
    const since = this.ctx.connection.listSince;
    const live = new Map(store.threads.map(row => [row.id, row]));
    if (shown && id && !live.has(id) && !this.#pages.has(id) && !this.#preview?.history.has(id)) live.set(id, summaryOf(shown));
    const projectIds = new Set(projects.map(project => project.id));
    const history = this.history.filter(({ id }) => !(this.#preview && this.#preview.scope !== scope && this.#preview.history.has(id)))
      .map(saved => live.get(saved.id) ?? saved)
      .filter(row => row.archived && !row.incognito && !row.incognitoParent && row.projectId && projectIds.has(row.projectId));
    // Categories still the copy's are written back only into the copy's own scope.
    const categories = this.#showsCategories() && this.#preview?.scope !== scope ? undefined : store.projectCategories;
    const { plain, open, agents } = yield* listPayload({ principal, at: this.#heardAt, projectIdentity: { hostname, dataDir, channel }, layout, projects, collapsed: [...store.collapsedProjects], categories },
      [...live.values()], id, history, openKept => this.#keptAgents(openKept ? shown : null, scope), since);
    if (!current()) return;
    void keep(plain).then(kept => {
      // The startup bench starts its launch once a kept copy names the conversation it opened; one mark, the last.
      if (!kept || typeof performance === 'undefined') return;
      performance.clearMarks?.(LIST_MARK);
      // The models of the open conversation that came with an effort scale: the composer draws its chip from it.
      const scaled = agents?.models?.list.filter(model => (model.effort?.levels.length ?? 0) > 0).map(model => model.id) ?? [];
      performance.mark?.(LIST_MARK, { detail: { open, scaled } });
    });
  }

  /** Everything the copy showed goes, as before hello: the machine or the account it answered with is another. */
  #clearPreview(): void {
    const preview = this.#preview;
    if (!preview) return;
    const { store, threads } = this.ctx;
    this.#kept = null;
    this.#forgetPages(preview.scope);
    this.history = this.history.filter(row => !preview.history.has(row.id));
    projectThreadView.restore(new Set(preview.keys.values()));
    if (preview.folds && store.visible) projectThreadView.resetFolds();
    store.projects = [];
    store.collapsedProjects = [];
    store.projectCategories = [];
    store.threads = [];
    this.#dropAgents(preview.agents);
    threads.clearStartup();
    this.projectIdentity = undefined;
    this.#hold(null);
    this.painted = false;
    this.#shownOpen = null;
    this.#preview = null;
  }

  #forgetPages(scope?: string): void {
    for (const [id, page] of this.#pages) {
      if (scope !== undefined && scope !== page.scope) continue;
      page.revoked = true;
      this.#pages.delete(id);
      this.ctx.threads.readingThreads.delete(id);
    }
  }

  #forget(reopen: boolean, scope?: string): void {
    const preview = scope === undefined || scope === this.#preview?.scope ? this.#preview : null;
    const { store, threads } = this.ctx;
    const open = store.openThread?.id;
    const page = open === undefined ? undefined : this.#pages.get(open);
    const shown = open !== undefined && page && (scope === undefined || scope === page.scope);
    this.#forgetPages(scope);
    if (preview) {
      this.#kept = null;
      if (!this.#verified) { this.#clearPreview(); return; }
      this.history = this.history.filter(row => !preview.history.has(row.id));
      if (preview.projects) {
        const keys = new Set([...preview.rows.projects].map(id => preview.keys.get(id)!));
        projectThreadView.restore(keys);
        store.projects = store.projects.filter(project => !preview.rows.projects.has(project.id));
      }
      if (preview.threads) store.threads = store.threads.filter(row => !preview.rows.threads.has(row.id));
      this.#dropAgents(preview.agents);
      if (this.#showsCategories()) store.projectCategories = [];
      this.#preview = null;
      this.#shownOpen = null;
    }
    if (!shown) return;
    // A newer open of another thread is under way (one with no row to paint): the revoked page goes, that open lands,
    // and its failure cannot fall back on this page (`pageStillAllowed`).
    if (threads.openTarget !== null && threads.openTarget !== open) {
      threads.openThread = null;
      return;
    }
    // Retire the read whose request used the revoked page's cursor before asking for a fresh one.
    threads.invalidateNavigation(false);
    threads.openThread = null;
    const client = this.ctx.client, generation = this.ctx.clientGeneration;
    if (reopen && client?.state === 'ready') {
      const current = () => this.ctx.currentClient(client, generation);
      void this.#landGone(store.automatic(() => store.open(open, false, { restored: true })), current).catch(() => undefined);
    }
  }

  #block(): void {
    this.#blocked = true;
    this.#kept = null;
    this.scope = undefined;
    this.#stopSave();
  }

  /** `reopen`: a purge while the machine is still here asks it again for the copy's thread on screen. */
  discard(reopen = false): void {
    this.#block();
    const handled = this.#handles(), marks = this.#marksUnder();
    this.#forget(reopen);
    this.#dropCopied(handled, marks);
  }

  /**
   * The read-only marks a purge of `scope` takes: those of pages read under it, and with `own` (the credential in use) those
   * of no known credential; without `scope`, every one. A page still provisional under another credential stays read-only.
   */
  #marksUnder(scope?: string, own = true): string[] {
    return [...this.copied.keys()].filter(id => { const page = this.#pages.get(id); return scope === undefined || (page ? page.scope === scope : own); });
  }

  #unmark(ids: readonly string[]): void {
    if (!ids.length) return;
    const next = new Map(this.copied);
    for (const id of ids) next.delete(id);
    this.copied = next;
  }

  /** A page read from the copy goes with it, even after the hello, while the machine's own is on its way: on screen and kept. */
  #dropCopied(handled: boolean, ids: readonly string[]): void {
    // Off this screen's memory only: what the purge spared on disk (another credential's page of it) stays.
    for (const id of ids) this.ctx.threads.readingThreads.delete(id);
    const open = this.ctx.store.openThread?.id;
    if (!handled && open !== undefined && ids.includes(open)) this.ctx.threads.clearStartup();
    this.#unmark(ids);
  }

  /** The page on screen is one `#forget` takes off (and may ask the machine for again) under `scope`. */
  #handles(scope?: string): boolean {
    const open = this.ctx.store.openThread?.id, page = open === undefined ? undefined : this.#pages.get(open);
    return !!page && (scope === undefined || scope === page.scope);
  }

  /**
   * The shell machine is forgotten: its core goes with every credential's copy and its key, whatever port wrote them.
   * The core is the one that said hello, else the one this credential cached; `keep`, cores another
   * machine of the window still opens, keep their other copies.
   */
  async purgeLocal(keep: ReadonlySet<string> = new Set()): Promise<void> {
    const endpoint = this.#endpoint, known = this.ctx.store.core?.coreId, snapshots = threadSnapshots();
    if (!endpoint?.local || !snapshots) return;
    const scope = await endpointScope(endpoint).catch(() => undefined);
    const machine = known ?? (scope === undefined ? undefined : await snapshots.machineForScope(scope));
    if (scope !== undefined) await snapshots.purgeScope(scope);
    if (machine !== undefined && !keep.has(machine)) await snapshots.purgeMachine(machine);
  }

  /**
   * The machine refused the socket's credential: its copies go, and only those. That is what the socket presented
   * (`#hello`), not the scope this Store writes under, which a handover or another window's new key may have moved on.
   * A grant or a ticket still being traded presented no stable credential, so nothing is purged for it.
   */
  rejectCredential(): void {
    const endpoint = this.#endpoint, hello = this.#hello, device = hello && 'deviceId' in hello.client ? hello.client.deviceId as string | null : null;
    if (this.#blocked || !endpoint) return;
    this.discard();
    if (!hello || hello.trading || (device === null || hello.signs === null) && !hello.token) return;
    const url = scopeUrl(endpoint);
    void (device !== null && hello.signs !== null ? Promise.resolve(deviceScope(url, hello.signs, device)) : tokenScope(url, hello.token))
      .then(refused => threadSnapshots()?.purgeScope(refused)).catch(() => undefined);
  }

  stop(): void {
    this.discard();
    this.#endpoint = null;
    this.#hello = null;
    this.#verified = false;
    this.#deadline = Infinity;
    this.#liveHistory = false;
    this.history = [];
    this.#shownOpen = null;
    this.#restoring = null;
    this.#unlisten?.();
    this.#unlisten = undefined;
    this.#projectsLoaded = false;
    this.#threadsLoaded = false;
    // Whatever waited for the lists learns it is no longer current.
    for (const resolve of this.#listed.splice(0)) resolve();
    this.projectIdentity = undefined;
    this.#hold(null);
    this.painted = false;
    this.#blocked = false;
  }
}
