import type { AccountId, ProviderDescriptor } from '@boite/contracts';
import type { Core } from './core.ts';
import { activeSubscriptionProxy } from './subscription-proxy.ts';

/** Reading an identity starts the agent. Disabled providers and gateways use the file check alone. */
export function readsIdentity(core: Core, provider: ProviderDescriptor, quiet: boolean): boolean {
  return (!quiet || provider.auth.kind !== 'none')
    && (provider.protocol === 'codex-appserver' || provider.protocol === 'claude-sdk')
    && core.providers.enabled(provider.id) && !activeSubscriptionProxy(core, provider);
}

/**
 * Reads, in the background and once per core run, the identity of each account
 * that has none and may be signed in: a default adopted at startup has none
 * until then. Started after a client lists accounts, never at startup.
 */
export class IdentityReads {
  readonly #core: Core;
  readonly #tried = new Set<AccountId>();
  #closed = false;

  constructor(core: Core) { this.#core = core; }

  start(): void {
    if (this.#closed) return;
    const due = this.#core.accounts.list()
      .filter(account => account.identity === null && account.status !== 'unauthenticated' && !this.#tried.has(account.id))
      .map(account => account.id);
    if (due.length === 0) return;
    for (const accountId of due) this.#tried.add(accountId);
    setTimeout(() => void this.#read(due), 0);
  }

  close(): void { this.#closed = true; }

  /** One at a time, each through the explicit check's reader, the only one that knows an address. */
  async #read(accountIds: AccountId[]): Promise<void> {
    for (const accountId of accountIds) {
      if (this.#closed || this.#core.journal.isClosed()) return;
      const account = this.#core.journal.getAccount(accountId);
      if (account === null || account.identity !== null || account.status === 'unauthenticated') continue;
      const provider = this.#core.providers.get(account.providerId);
      if (provider === undefined || !readsIdentity(this.#core, provider, true)) continue;
      // A removal, an install gone or a reload in between: what the user did not ask for fails silently.
      await this.#core.accounts.verify(accountId, false, true).catch(() => {});
    }
  }
}
