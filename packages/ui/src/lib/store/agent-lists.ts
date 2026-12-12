import type { ModelInfo } from '@boite/contracts';
import type { Client } from '../client';
import type { StoreContext } from './context';
import { proxyRevision } from './proxy-revision';

/** Each row's JSON by id, frozen: a reload writes the new rows into the same objects (`retainRows`). */
type Rows = Map<string, string>;
type List = 'providers' | 'accounts';

/** A provider's rows as its lists depend on them, like the core's own drop (`sameSetupAs`): its descriptor, switch and
 * policy, not whether it is found, where, or how its install goes. A core without `descriptorRevision` shows the
 * descriptor only through the rest of the row. */
const rowsOf = (rows: readonly { id: string }[], provider: boolean): Rows => new Map(rows.map(row => {
  if (!provider) return [row.id, JSON.stringify(row)];
  const { available: _available, executable: _executable, install: _install, ...setup } = row as Record<string, unknown>;
  return [row.id, JSON.stringify(setup.descriptorRevision === undefined ? setup : [setup.descriptorRevision, setup.enabled, setup.policy ?? null])];
}));

/**
 * Where the providers and accounts in the store come from. The plain models cache and the startup copy hold lists
 * under both: the cache is read back once the machine sent both on a load, and neither keeps lists another client,
 * core or principal sent (the last machine at this address, paired again or reached again by the same client).
 */
export class AgentLists {
  /** The machine's own lists of this load that are in: its providers (answer or `providers.updated` event) and accounts. */
  #in = new Set<List | 'settings'>();
  /** The client that sent both lists; kept over a reload on the same client. */
  #by: Client | null = null;
  /** Who the last hello named; anything the machine sent before (lists, catalogs) is that core's and principal's. */
  #heard: string | null = null;
  /** The rows each list last came with, or that a live drop of their lists (`droppedLive`) met: a load that brings a
   * row otherwise drops the model lists probed under it. A row a live event changed, its drop lost with the link,
   * still counts as changed; a load cut off before a list came leaves that list's rows as they were. */
  #rows: Partial<Record<List, Rows>> = {};
  /** The model lists on screen when this load began: the ones answered since were answered under its rows. */
  #probedAtLoad: Record<string, ModelInfo[]> = {};
  /** The subscription proxy (`proxyRevision`) the lists in memory were answered under, once this core's settings came. */
  #proxy: string | null | undefined;

  constructor(private readonly ctx: StoreContext) {}

  /** A new load of the machine's lists: the read-back and the cache's writes wait for both again. A write the last
   * load armed goes now, under its lists, before a list of this load lands in it. */
  loading(): void {
    const { models, store } = this.ctx;
    models.flushModels();
    // Before any list of this core, the copy's rows stand for its last ones: its model list of an agent changed while
    // the app was closed goes as a reload's would.
    const startup = this.ctx.connection.startup;
    if (!this.#rows.providers && startup.holdsCopyProviders()) this.#rows.providers = rowsOf(store.providers, true);
    const copied = store.accounts.filter(account => startup.isCopyAccount(account.id));
    if (!this.#rows.accounts && copied.length > 0) this.#rows.accounts = rowsOf(copied, false);
    this.#probedAtLoad = models.probedModels;
    this.#in = new Set();
  }

  /**
   * The client dropped the model lists of these rows as a live event of the machine said (`accounts.updated`,
   * `accounts.removed`, `providers.updated`): the lists answered next are held under the rows now on screen.
   * A row a live event brought before its list ever came is held too, so a change while the link is down still shows.
   */
  droppedLive(list: List, ids: readonly string[]): void {
    const now = rowsOf(this.ctx.store[list], list === 'providers');
    for (const id of ids) {
      const row = now.get(id);
      if (row !== undefined) (this.#rows[list] ??= new Map()).set(id, row);
      else this.#rows[list]?.delete(id);
    }
  }

  /** The providers these rows showed whose setup the store's now changed or no longer has, as the core compares them
   * before it drops their lists (`providers.catalogsDropped`). A provider these rows did not show has no list they
   * were answered under: a first list over a store the copy has not filled yet changes nothing. */
  changedProviders(before: readonly { id: string }[]): string[] {
    const now = rowsOf(this.ctx.store.providers, true);
    return [...rowsOf(before, true)].filter(([id, row]) => now.get(id) !== row).map(([id]) => id);
  }

  /** `providers.updated` came before this load's providers: a list that came since the load began came under the setup
   * the core had then, which this event may have replaced. An agent whose setup the event shows as the rows held say
   * (a version read after a restart finds the agent again) keeps it; the others' go, every agent's when no row is held
   * (a first launch without a copy). One that came before a `providers.list` answer stays, since a change in between
   * comes as this event first. */
  updatedFirst(loaded: readonly { id: string }[]): void {
    if (this.#in.has('providers')) return;
    const held = this.#rows.providers, now = rowsOf(loaded, true);
    this.ctx.models.dropAnsweredSince(this.#probedAtLoad, id => held === undefined || held.get(id) !== now.get(id));
  }

  /** The settings of this load are in (`settings.get`, or `settings.updated` before it). The core drops every list when
   * the subscription proxy changes, and no provider or account row shows it: one held from before, its change missed
   * with the link, goes as the event would have dropped it; one answered on this load stays. */
  settingsIn(): void {
    const now = proxyRevision(this.ctx.store.settings), { models } = this.ctx;
    const first = !this.#in.has('settings'), moved = this.#proxy !== undefined && this.#proxy !== now;
    if (moved) models.dropMissed([...new Set(Object.keys(models.probedModels).map(key => `p:${key.split('::')[0]}`))], this.#probedAtLoad);
    this.#proxy = now;
    this.#in.add('settings');
    // The copy's list of the open conversation names the proxy it was answered under, and a list answered before these
    // settings waits for them to be written into the copy (`proxyOfLoad`).
    if (first || moved) this.ctx.connection.startup.proxyIn(now);
    // Later settings change nothing the read-back compares but the proxy, which the event handles itself.
    if (first) this.#readBack();
  }

  /** Settings came by an event before this client ever read any: a list answered since the load began came under a
   * proxy it cannot know, and goes from memory; the disk cache keeps its own, read back against the proxy it names. */
  settingsUnread(): void {
    this.ctx.models.dropAnsweredSince(this.#probedAtLoad, () => true);
  }

  /** The subscription proxy (`proxyRevision`) this load's settings name; undefined until they came, as after a reconnect
   * whose settings still lag the lists. */
  proxyOfLoad(): string | null | undefined {
    return this.#in.has('settings') ? this.#proxy : undefined;
  }

  /** Once the machine sent both lists and its settings on this load, the plain models cache, held under them, is read back. */
  listIn(list: List): void {
    if (this.#in.has(list)) return;
    this.#in.add(list);
    this.#dropChanged(list);
    this.#readBack();
  }

  #readBack(): void {
    if (this.#in.size !== 3) return;
    // Its lists are compared: the old ones need not stay in memory.
    this.#probedAtLoad = {};
    this.#by = this.ctx.client;
    this.ctx.models.restoreModels();
  }

  /** The lists of a provider or account that changed while the link was down go, as the events the client missed
   * (`providers.updated`, `accounts.updated`) would have dropped them; a list answered on this load stays. */
  #dropChanged(list: List): void {
    const old = this.#rows[list], now = rowsOf(this.ctx.store[list], list === 'providers');
    this.#rows[list] = now;
    if (!old) return;
    const scope = list === 'providers' ? 'p:' : 'a:';
    this.ctx.models.dropMissed([...old].filter(([id, row]) => now.get(id) !== row).map(([id]) => scope + id), this.#probedAtLoad);
  }

  /** Whether the providers and accounts in the store are the ones the attached client sent: a hello that named another
   * core or principal since dropped them (`heard`). */
  listed(): boolean { return this.#by !== null && this.#by === this.ctx.client; }

  /** Whether this load brought both lists in: the plain cache writes under nothing older, an account renamed meanwhile. */
  loaded(): boolean { return this.listed() && this.#in.size === 3; }

  /**
   * At each hello, once the store took its core and principal (asked twice for one, the second does nothing): what
   * another core or principal sent, its lists and its catalogs, goes before it is drawn or written. The copy's own
   * agents stay: the copy is checked against the hello on its own (`StartupListState.verify`).
   */
  heard(): void {
    const { core, principal } = this.ctx.store;
    const now = JSON.stringify([core?.coreId ?? core?.dataDir ?? null, principal]);
    const before = this.#heard;
    this.#heard = now;
    if (before === null || before === now) return;
    // Each list goes unless it is still the copy's: one the last core sent while the other was the copy's goes too.
    const startup = this.ctx.connection.startup, s = this.ctx.store;
    this.#by = null;
    this.#rows = {};
    this.#proxy = undefined;
    this.#probedAtLoad = {};
    if (!startup.holdsCopyProviders()) { s.providers = []; s.installStates = {}; }
    s.accounts = s.accounts.filter(account => startup.isCopyAccount(account.id));
    this.ctx.accounts.rejectedProviders = [];
    this.ctx.models.resetProbed(startup.holdsCopyAgents());
  }

  /** Another machine's agents, kept until it lists its own, would be drawn and written into its startup copy. */
  forget(): void {
    this.#by = null;
    this.#rows = {};
    this.#proxy = undefined;
    this.#probedAtLoad = {};
    const s = this.ctx.store;
    s.providers = []; s.accounts = []; s.installStates = {}; this.ctx.accounts.rejectedProviders = [];
  }
}
