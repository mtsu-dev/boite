import { withoutTrailingSlashes, type ThreadSummary } from '@boite/contracts';
import type { Client } from '../client';
import { heldDeviceKey, loadSigner, type DeviceKey } from '../device-key';
import type { Endpoint } from '../endpoint-storage';
import { whenIdle } from '../idle';
import { projectThreadView } from '../project-thread-view.svelte';
import { projectKey } from '../project-view.svelte';
import { deviceScope, SNAPSHOT_READ_WAIT_MS, STARTUP_LIST_BYTES, threadSnapshots, type StartupList } from '../thread-snapshots';
import { summaryOf } from '../thread-rows';
import type { StoreContext } from './context';

const encoder = new TextEncoder();

/** Match only the credential already held by this installation. Pairing grants and tickets are not identities. */
async function endpointScope(endpoint: Endpoint, held: DeviceKey | null = null): Promise<string | undefined> {
  if (endpoint.grant || endpoint.ticket) return undefined;
  const url = endpoint.local ? 'local' : withoutTrailingSlashes(endpoint.url);
  if (endpoint.signs) {
    if (!held) await loadSigner();
    const key = held ?? heldDeviceKey();
    if (!key) return undefined;
    return deviceScope(url, endpoint.signs, key.id);
  }
  if (!endpoint.token) return undefined;
  const hash = await crypto.subtle.digest('SHA-256', encoder.encode(JSON.stringify([url, endpoint.token])));
  return 'token:' + Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
}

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
  scope: string | undefined;
  #endpoint: Endpoint | null = null;
  #credentialEndpoint: Endpoint | null = null;
  #credentialRevision = 0;
  #preview: { machine: string; principal: StartupList['principal']; keys: Set<string>; folds: boolean } | null = null;
  #projectsLoaded = false;
  #threadsLoaded = false;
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

  previewLocal(endpoint: Endpoint, requested: string | null): void {
    this.#watch(endpoint);
    const current = () => !this.#blocked && this.ctx.client?.state !== 'ready' &&
      (this.#endpoint === endpoint || (this.painted && this.#endpoint?.local === true && this.#endpoint.token === endpoint.token));
    const navigation = this.ctx.threads.openGeneration;
    void endpointScope(endpoint).then(scope => {
      if (scope && current()) return this.#paintFrom(endpoint, scope, requested, navigation, current);
    }).catch(() => undefined);
  }

  /** Held before the read, so a revocation purging that credential meanwhile takes the rows off (`#watch`). */
  #paintFrom(endpoint: Endpoint, scope: string, requested: string | null, navigation: number, current: () => boolean): Promise<void> {
    this.scope = scope;
    return this.#restore(endpoint, scope, requested, navigation, current);
  }

  /** Another remembered machine, not connected yet: its copy paints with no client. Whether it painted. */
  async preview(endpoint: Endpoint): Promise<boolean> {
    this.#watch(endpoint);
    const current = () => !this.#blocked && !this.ctx.client && this.#endpoint === endpoint;
    const navigation = this.ctx.threads.openGeneration;
    try {
      const scope = await endpointScope(endpoint);
      if (scope && current()) await this.#paintFrom(endpoint, scope, null, navigation, current);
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

  attach(endpoint: Endpoint, client: Client, restore: boolean, requested: string | null): void {
    this.#watch(endpoint);
    if (!this.#endpoint) return;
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
    this.#restoring = restore ? restoring : null;
  }

  /** Give a fast hello's local read a chance to settle before opening the default draft. */
  async finishRestore(): Promise<void> {
    if (!this.#restoring || this.ctx.client?.state !== 'ready') return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<void>(resolve => { timer = setTimeout(resolve, SNAPSHOT_READ_WAIT_MS); });
    await Promise.race([this.#restoring, late]).finally(() => clearTimeout(timer));
  }

  async #restore(endpoint: Endpoint, scope: string, requested: string | null, navigation: number, current: () => boolean): Promise<void> {
    const snapshots = threadSnapshots();
    // The Store holds the identity hello validated; before it, the endpoint's word for its machine.
    const answered = this.ctx.client?.state === 'ready' ? this.ctx.store.core?.coreId : undefined;
    const cached = await snapshots?.readList(scope, answered ?? endpoint.signs ?? endpoint.coreId);
    if (!snapshots || !cached || !current()) return;
    const { store, threads } = this.ctx;
    const { machine, list } = cached;
    const ready = this.ctx.client?.state === 'ready';
    if (ready && (store.core?.coreId !== machine || store.principal !== list.principal)) return;
    if (!this.painted) {
      if (!ready) this.projectIdentity = list.projectIdentity;
      const keys = this.#projectKeys(endpoint, list.projects);
      projectThreadView.restore(keys, list.layout, store.visible);
      this.history = list.history ?? [];
      if (!ready) {
        this.#preview = { machine, principal: list.principal, keys, folds: store.visible && list.layout?.folds !== undefined };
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
      const opening = store.open(id, false);
      // This open moves the boot's own guard: a cached thread deleted since lands as the boot would, unless a click came first.
      const own = threads.openGeneration;
      await opening;
      if (threads.openGeneration === own && !store.openThread && !store.draft && current()) await store.automatic(() => store.openLanding());
      return;
    }
    if (store.openThread?.id !== id && !threads.restoreStartup(id)) return;
    const page = await snapshots.read(machine, id, scope);
    if (page && current() && this.ctx.client?.state !== 'ready' && store.visible && store.page === 'chat' &&
      store.openThread?.id === id) threads.restoreStartup(id, page.thread);
  }

  /** A grant or ticket was traded for a stable credential. Keep the current Store, with its new scope. */
  credential(endpoint: Endpoint, client: Client): void {
    if (!this.#endpoint) return;
    this.#credentialEndpoint = endpoint;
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
    if (this.#preview && (this.ctx.store.core?.coreId !== this.#preview.machine || client.principal !== this.#preview.principal)) {
      this.#clearPreview();
      this.history = [];
    }
    this.#preview = null;
  }

  #projectKeys(endpoint: Endpoint, projects: StartupList['projects']): Set<string> {
    const machine = { id: endpoint.url, label: '', store: this.ctx.store };
    return new Set(projects.map(project => projectKey({ machine, project })));
  }

  projectsLoaded(): void { this.#projectsLoaded = true; this.changed(); }
  threadsLoaded(): void { this.#threadsLoaded = true; this.changed(); }

  rememberHistory(projects: readonly string[], rows: ThreadSummary[]): void {
    if (!this.#endpoint || this.#blocked) return;
    const ids = new Set(projects);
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
        void snapshots.writeList(machine, scope, url, mark, held, current);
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
    this.painted = false;
  }

  discard(): void {
    this.#blocked = true;
    this.scope = undefined;
    this.history = [];
    this.#cancel?.();
    this.#cancel = undefined;
    this.#clearPreview();
    this.#preview = null;
  }

  rejectCredential(): void {
    const endpoint = this.#credentialEndpoint ?? this.#endpoint;
    if (this.#blocked || !endpoint) return;
    const scope = this.#credentialEndpoint ? undefined : this.scope;
    // The key that was refused, read now: a revocation drops it next, and the key read after may be another window's new one.
    const held = endpoint.signs ? heldDeviceKey() : null;
    this.discard();
    void (scope === undefined ? endpointScope(endpoint, held) : Promise.resolve(scope)).then(rejected => {
      if (rejected !== undefined) return threadSnapshots()?.purgeScope(rejected);
    }).catch(() => undefined);
  }

  stop(): void {
    this.discard();
    this.#endpoint = null;
    this.#credentialEndpoint = null;
    this.#restoring = null;
    this.#unlisten?.();
    this.#unlisten = undefined;
    this.#projectsLoaded = false;
    this.#threadsLoaded = false;
    this.projectIdentity = undefined;
    this.painted = false;
    this.#blocked = false;
  }
}
