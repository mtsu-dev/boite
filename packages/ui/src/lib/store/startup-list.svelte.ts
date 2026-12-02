import { withoutTrailingSlashes, type ThreadSummary } from '@boite/contracts';
import type { Client } from '../client';
import { heldDeviceKey, loadSigner } from '../device-key';
import type { Endpoint } from '../endpoint-storage';
import { whenIdle } from '../idle';
import { projectThreadView, type ProjectGroupLayout } from '../project-thread-view.svelte';
import { projectKey } from '../project-view.svelte';
import { deviceScope, SNAPSHOT_READ_WAIT_MS, STARTUP_LIST_BYTES, threadSnapshots, type StartupList } from '../thread-snapshots';
import { summaryOf } from '../thread-rows';
import type { StoreContext } from './context';

const encoder = new TextEncoder();
/** How long a copy shows with no hello before its notice says so: a machine that answers says hello well within it. */
const COPY_NOTICE_MS = 3000;

const scopeUrl = (endpoint: Endpoint) => endpoint.local ? 'local' : withoutTrailingSlashes(endpoint.url);

async function tokenScope(url: string, token: string): Promise<string> {
  const hash = await crypto.subtle.digest('SHA-256', encoder.encode(JSON.stringify([url, token])));
  return 'token:' + Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
}

/** Match only the credential already held by this installation. Pairing grants and tickets are not identities. */
async function endpointScope(endpoint: Endpoint): Promise<string | undefined> {
  if (endpoint.grant || endpoint.ticket) return undefined;
  const url = scopeUrl(endpoint);
  if (endpoint.signs) {
    await loadSigner();
    const key = heldDeviceKey();
    return key ? deviceScope(url, endpoint.signs, key.id) : undefined;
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

function visibleRows(rows: readonly ThreadSummary[], open: string | null, budget: number): ThreadSummary[] {
  const byId = new Map(rows.filter(row => !row.incognito && !row.incognitoParent).map(row => [row.id, row]));
  const kept = new Map<string, ThreadSummary>();
  const add = (row: ThreadSummary): void => {
    if (kept.has(row.id)) return;
    const summary = { ...row, load: null };
    const bytes = encoder.encode(JSON.stringify(summary)).byteLength + 1;
    if (bytes > budget) return;
    budget -= bytes;
    kept.set(row.id, summary);
  };
  const withParents = (start: ThreadSummary | undefined): void => {
    const seen = new Set<string>();
    for (let row = start; row && !seen.has(row.id); row = byId.get(row.parentThreadId ?? '')) {
      seen.add(row.id);
      add(row);
    }
  };
  if (open !== null) withParents(byId.get(open));
  for (const row of byId.values()) if (row.pinned) withParents(row);
  // Keep the newest visible groups first when a very large journal exceeds the device budget.
  const recent = [...byId.values()].filter(row => !row.archived).sort((a, b) => b.updatedAt - a.updatedAt);
  for (const row of recent) {
    if (budget <= 0) break;
    withParents(row);
  }
  return rows.flatMap(row => {
    const summary = kept.get(row.id);
    return summary ? [summary] : [];
  });
}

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
  identity = $state.raw<{ machine: string; principal: StartupList['principal'] } | null>(null);
  /** The conversations this Store showed from the copy: each stays read-only, after the hello too, until the machine's own page replaces it (`fromCopy`). */
  copied = $state.raw<ReadonlySet<string>>(new Set());
  /** Notes a page read from the copy, or, with `copied` false, the machine's page that replaced it. */
  note(threadId: string, copied: boolean): void {
    if (this.copied.has(threadId) === copied) return;
    const next = new Set(this.copied);
    if (copied) next.add(threadId); else next.delete(threadId);
    this.copied = next;
  }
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
  #preview: { machine: string; principal: StartupList['principal']; keys: Set<string>; folds: boolean } | null = null;
  #projectsLoaded = false;
  #threadsLoaded = false;
  #listed: (() => void)[] = [];
  #restoring: Promise<void> | null = null;
  #cancel: (() => void) | undefined;
  #unlisten: (() => void) | undefined;
  #blocked = false;

  constructor(private readonly ctx: StoreContext) {}

  get authenticatedEndpoint(): boolean { return this.#endpoint !== null; }

  #watch(endpoint: Endpoint): void {
    const snapshots = threadSnapshots();
    if (!snapshots) return;
    this.#endpoint = endpoint;
    this.#unlisten?.();
    this.#unlisten = snapshots.onPurge(({ machines, urls, all, scope }) => {
      const { store } = this.ctx;
      if (all || machines.includes(store.core?.coreId ?? this.#preview?.machine ?? '') ||
        urls.includes(withoutTrailingSlashes(endpoint.url)) || (scope !== undefined && scope === this.scope)) this.discard();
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
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<void>(resolve => { timer = setTimeout(resolve, SNAPSHOT_READ_WAIT_MS); });
    await Promise.race([this.#restoring, late]).finally(() => clearTimeout(timer));
    // The boot lands now: a read later than that is too late for it.
    this.#deadline = Date.now();
  }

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
    if (!this.painted) {
      if (!ready) this.projectIdentity = list.projectIdentity;
      const keys = this.#projectKeys(endpoint, list.projects);
      if (!ready) projectThreadView.restore(keys, list.layout, store.visible);
      else this.#lateLayout(endpoint, keys, list.layout, layout);
      if (!this.#liveHistory) this.history = list.history ?? [];
      if (!ready) {
        this.#preview = { machine, principal: list.principal, keys, folds: store.visible && list.layout?.folds !== undefined };
        this.#hold({ machine, principal: list.principal });
        store.projects = list.projects;
        store.collapsedProjects = list.collapsed;
        store.threads = list.threads;
        this.painted = true;
      }
    }
    const id = requested ?? list.open;
    if (id === null || threads.openGeneration !== navigation || !store.visible || store.page !== 'chat') return;
    if (ready) {
      if (store.openThread?.id === id) return;
      // Only the copy's own open goes quietly: a thread a link names that is gone says so.
      await this.#landGone(store.open(id, false, { restored: requested === null }), current);
      return;
    }
    if (store.openThread?.id !== id && !threads.restoreStartup(id)) return;
    if (requested === null) this.#shownOpen = { id, generation: threads.openGeneration };
    const page = await snapshots.read(machine, id, scope);
    if (page && current() && !live() && store.visible && store.page === 'chat' &&
      store.openThread?.id === id) threads.restoreStartup(id, page.thread);
  }

  /**
   * After hello, the copy's groups only for projects the machine still lists, and nothing at all if the user, or anything,
   * moved the layout of those projects or the folds since the read began.
   */
  #lateLayout(endpoint: Endpoint, keys: Set<string>, layout: ProjectGroupLayout | undefined, was: LayoutState): void {
    if (moved(was, layoutNow(), keys)) return;
    if (this.#projectsLoaded) {
      const listed = this.#projectKeys(endpoint, this.ctx.store.projects);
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
    const shown = this.#shownOpen?.id === threadId && this.#shownOpen.generation === this.ctx.threads.openGeneration;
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
        this.#cancel?.();
        this.#cancel = undefined;
      }
      this.scope = scope;
      this.changed();
      if (this.ctx.store.openThread) this.ctx.threads.snapshots.schedule(this.ctx.store.openThread.id);
    }).catch(() => undefined);
  }

  verify(client: Client): void {
    this.#verified = true;
    this.#hold(null);
    if (this.#preview && (this.ctx.store.core?.coreId !== this.#preview.machine || client.principal !== this.#preview.principal)) {
      this.#clearPreview();
      this.history = [];
      this.copied = new Set();
    }
    this.#preview = null;
  }

  #projectKeys(endpoint: Endpoint, projects: StartupList['projects']): Set<string> {
    const machine = { id: endpoint.url, label: '', store: this.ctx.store };
    return new Set(projects.map(project => projectKey({ machine, project })));
  }

  projectsLoaded(): void { this.#projectsLoaded = true; this.#flushListed(); this.changed(); }
  threadsLoaded(): void { this.#threadsLoaded = true; this.#flushListed(); this.changed(); }

  rememberHistory(projects: readonly string[], rows: ThreadSummary[]): void {
    if (!this.#endpoint || this.#blocked) return;
    const ids = new Set(projects);
    this.#liveHistory = true;
    this.history = this.history.filter(row => row.projectId !== null && !ids.has(row.projectId)).concat(rows);
    this.changed();
  }

  changed(): void {
    const { store } = this.ctx;
    const machine = store.core?.coreId, principal = store.principal, scope = this.scope;
    const endpoint = this.#endpoint, snapshots = threadSnapshots();
    if (this.#cancel || !snapshots || !machine || !scope || !endpoint || this.#blocked ||
      !this.#projectsLoaded || !this.#threadsLoaded || store.connection !== 'ready' ||
      (principal !== 'owner' && principal !== 'session')) return;
    const url = withoutTrailingSlashes(endpoint.url);
    const mark = snapshots.markList(machine, scope, url);
    const current = () => this.#endpoint === endpoint && this.scope === scope && !this.#blocked && store.core?.coreId === machine;
    const timer = setTimeout(() => {
      this.#cancel = whenIdle(() => {
        this.#cancel = undefined;
        if (!current() || store.connection !== 'ready') return;
        const shown = store.openThread;
        const id = shown && !shown.incognito && !shown.incognitoParent && store.page === 'chat' ? shown.id : null;
        const projects = $state.snapshot(store.projects) as StartupList['projects'];
        const collapsed = [...store.collapsedProjects];
        const { hostname, dataDir, channel } = store.core!;
        const layout = projectThreadView.snapshot(this.#projectKeys(endpoint, projects), store.visible);
        const history: ThreadSummary[] = [];
        const held: StartupList = { principal, projectIdentity: { hostname, dataDir, channel }, layout, projects, collapsed, open: id, threads: [], history };
        const budget = STARTUP_LIST_BYTES - encoder.encode(JSON.stringify(held)).byteLength;
        const live = new Map(store.threads.map(row => [row.id, row]));
        if (shown && id && !live.has(id)) live.set(id, summaryOf(shown));
        held.threads = visibleRows([...live.values()], id, budget);
        if (!held.threads.some(row => row.id === id)) held.open = null;
        const threadBytes = encoder.encode(JSON.stringify(held.threads)).byteLength;
        let historyBudget = budget - threadBytes;
        const projectIds = new Set(projects.map(project => project.id));
        for (const saved of this.history) {
          const row = live.get(saved.id) ?? saved;
          if (!row.archived || row.incognito || row.incognitoParent || !row.projectId || !projectIds.has(row.projectId)) continue;
          const summary = { ...row, load: null };
          const bytes = encoder.encode(JSON.stringify(summary)).byteLength + 1;
          if (bytes > historyBudget) continue;
          historyBudget -= bytes;
          history.push(summary);
        }
        void snapshots.writeList(machine, scope, mark, held, current);
      }, { timeout: 1000, fallback: 20 });
    }, 350);
    this.#cancel = () => clearTimeout(timer);
  }

  #clearPreview(): void {
    if (!this.#preview) return;
    const { store, threads } = this.ctx;
    projectThreadView.restore(this.#preview.keys);
    if (this.#preview.folds && store.visible) projectThreadView.resetFolds();
    store.projects = [];
    store.collapsedProjects = [];
    store.threads = [];
    threads.clearStartup();
    this.projectIdentity = undefined;
    this.#hold(null);
    this.painted = false;
    this.#shownOpen = null;
  }

  discard(): void {
    // A page read from the copy goes with it, even after the hello, while the machine's own is on its way: on screen and kept.
    for (const id of this.copied) this.ctx.threads.readingThreads.forget(id);
    if (this.ctx.store.openThread && this.copied.has(this.ctx.store.openThread.id)) this.ctx.threads.clearStartup();
    this.copied = new Set();
    this.#blocked = true;
    this.scope = undefined;
    this.history = [];
    this.#cancel?.();
    this.#cancel = undefined;
    this.#clearPreview();
    this.#preview = null;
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
