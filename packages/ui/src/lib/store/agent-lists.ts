import type { Client } from '../client';
import type { StoreContext } from './context';

import type { ModelInfo } from '@boite/contracts';

/** Each row's JSON by id, frozen: a reload writes the new rows into the same objects (`retainRows`). */
type Rows = Map<string, string>;
/** What the last load left before a reload: its rows, and the model lists then on screen. */
type Before = { providers: Rows; accounts: Rows; probed: Record<string, ModelInfo[]> };

/** A provider's rows as its lists depend on them, like the core's own drop (`sameSetupAs`): its descriptor, switch and
 * policy, not whether it is found, where, or how its install goes. */
const rowsOf = (rows: readonly { id: string }[], provider: boolean): Rows => new Map(rows.map(row => {
  if (!provider) return [row.id, JSON.stringify(row)];
  const { available: _available, executable: _executable, install: _install, ...setup } = row as Record<string, unknown>;
  return [row.id, JSON.stringify(setup)];
}));

/**
 * Where the providers and accounts in the store come from. The plain models cache and the startup copy hold lists
 * under both: the cache is read back once the machine sent both on a load, and neither keeps lists another client,
 * core or principal sent (the last machine at this address, paired again or reached again by the same client).
 */
export class AgentLists {
  /** The machine's own lists of this load that are in: its providers (answer or `providers.updated` event) and accounts. */
  #in = new Set<'providers' | 'accounts'>();
  /** The client that sent both lists; kept over a reload on the same client. */
  #by: Client | null = null;
  /** Who the last hello named; anything the machine sent before (lists, catalogs) is that core's and principal's. */
  #heard: string | null = null;
  /** Set when a reload starts over the last load's lists: the model lists probed under them hold for the rows it
   * brings unchanged. */
  #before: Before | null = null;

  constructor(private readonly ctx: StoreContext) {}

  /** A new load of the machine's lists: the read-back and the cache's writes wait for both again. A write the last
   * load armed goes now, under its lists, before a list of this load lands in it. */
  loading(): void {
    const { models, store } = this.ctx;
    models.flushModels();
    if (this.loaded()) this.#before = { providers: rowsOf(store.providers, true), accounts: rowsOf(store.accounts, false), probed: models.probedModels };
    this.#in = new Set();
  }

  /** Once the machine sent both lists on this load, the plain models cache, held under both, is read back. */
  listIn(list: 'providers' | 'accounts'): void {
    if (this.#in.has(list)) return;
    this.#in.add(list);
    if (this.#in.size !== 2) return;
    this.#by = this.ctx.client;
    const before = this.#before;
    this.#before = null;
    if (before) this.#dropChanged(before);
    this.ctx.models.restoreModels();
  }

  /** The lists of a provider or account that changed while the link was down go, as the events the client missed
   * (`providers.catalogsDropped`, `accounts.updated`) would have dropped them; a list answered since stays. */
  #dropChanged(before: Before): void {
    const { models, store } = this.ctx;
    const changed = (old: Rows, now: Rows, scope: string) => [...old].filter(([id, row]) => now.get(id) !== row).map(([id]) => scope + id);
    models.dropMissed([...changed(before.providers, rowsOf(store.providers, true), 'p:'), ...changed(before.accounts, rowsOf(store.accounts, false), 'a:')], before.probed);
  }

  /** Whether the providers and accounts in the store are the ones the attached client sent: a hello that named another
   * core or principal since dropped them (`heard`). */
  listed(): boolean { return this.#by !== null && this.#by === this.ctx.client; }

  /** Whether this load brought both lists in: the plain cache writes under nothing older, an account renamed meanwhile. */
  loaded(): boolean { return this.listed() && this.#in.size === 2; }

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
    this.#by = this.#before = null;
    if (!startup.holdsCopyProviders()) { s.providers = []; s.installStates = {}; }
    s.accounts = s.accounts.filter(account => startup.isCopyAccount(account.id));
    this.ctx.accounts.rejectedProviders = [];
    this.ctx.models.resetProbed(startup.holdsCopyAgents());
  }

  /** Another machine's agents, kept until it lists its own, would be drawn and written into its startup copy. */
  forget(): void {
    this.#by = this.#before = null;
    const s = this.ctx.store;
    s.providers = []; s.accounts = []; s.installStates = {}; this.ctx.accounts.rejectedProviders = [];
  }
}
