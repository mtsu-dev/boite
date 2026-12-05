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
  /** The client, and the core and principal its hello named, that sent both lists; kept over a reload on the same ones. */
  #by: { client: Client | null; as: string } | null = null;

  constructor(private readonly ctx: StoreContext) {}

  /** A new load of the machine's lists: the read-back waits for both again. */
  loading(): void { this.#in = new Set(); }

  /** Once the machine sent both lists on this load, the plain models cache, held under both, is read back. */
  listIn(list: 'providers' | 'accounts'): void {
    if (this.#in.has(list)) return;
    this.#in.add(list);
    if (this.#in.size !== 2) return;
    this.#by = { client: this.ctx.client, as: this.#answeredAs() };
    this.ctx.models.restoreModels();
  }

  /** Whether the providers and accounts in the store are the ones the attached client sent, as the core it reaches now. */
  listed(): boolean { return this.#by?.client === this.ctx.client && this.#by.as === this.#answeredAs(); }

  /** At each hello, once the store took its core and principal: agents another core or principal listed go, from the
   * store and the models, before they are drawn. */
  heard(): void {
    if (this.#by === null || this.#by.as === this.#answeredAs()) return;
    this.forget();
    this.ctx.models.resetProbed(false);
  }

  /** Who the last hello said answers: the core and the principal the lists belong to. */
  #answeredAs(): string {
    const { core, principal } = this.ctx.store;
    return JSON.stringify([core?.coreId ?? core?.dataDir ?? null, principal]);
  }

  /** Another machine's agents, kept until it lists its own, would be drawn and written into its startup copy. */
  forget(): void {
    this.#by = null;
    const s = this.ctx.store;
    s.providers = []; s.accounts = []; s.installStates = {}; this.ctx.accounts.rejectedProviders = [];
  }
}
