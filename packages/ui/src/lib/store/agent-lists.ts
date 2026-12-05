import type { Client } from '../client';
import type { StoreContext } from './context';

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

  constructor(private readonly ctx: StoreContext) {}

  /** A new load of the machine's lists: the read-back and the cache's writes wait for both again. */
  loading(): void { this.#in = new Set(); }

  /** Once the machine sent both lists on this load, the plain models cache, held under both, is read back. */
  listIn(list: 'providers' | 'accounts'): void {
    if (this.#in.has(list)) return;
    this.#in.add(list);
    if (this.#in.size !== 2) return;
    this.#by = this.ctx.client;
    this.ctx.models.restoreModels();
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
    const copy = this.ctx.connection.startup.holdsCopyAgents();
    if (!copy) this.forget();
    this.ctx.models.resetProbed(copy);
  }

  /** Another machine's agents, kept until it lists its own, would be drawn and written into its startup copy. */
  forget(): void {
    this.#by = null;
    const s = this.ctx.store;
    s.providers = []; s.accounts = []; s.installStates = {}; this.ctx.accounts.rejectedProviders = [];
  }
}
