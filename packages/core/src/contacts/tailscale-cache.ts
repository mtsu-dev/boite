import type { ContactTailscale } from '@boite/contracts';
import { tailnetAddress } from '../group/addresses.ts';
import type { TailscaleClient } from './tailscale.ts';

export const TAILSCALE_CACHE_MS = 60_000;

export interface TailscaleCacheHooks {
  port: () => number;
  closed: () => boolean;
  warn: (message: string) => void;
  changed: () => void;
  onFqdnChanged: () => void;
}

/** One lookup per tailnet address. A key change invalidates pending reads too. */
export class TailscaleStateCache {
  #entry: { ip: string | null; at: number; value: ContactTailscale } | null = null;
  #inFlight: { ip: string | null; gen: number; promise: Promise<ContactTailscale> } | null = null;
  #gen = 0;

  constructor(
    private readonly client: TailscaleClient,
    private readonly hooks: TailscaleCacheHooks,
    private readonly now: () => number = () => Date.now(),
  ) {}

  invalidate(): void {
    this.#gen += 1;
    this.#entry = null;
    this.#inFlight = null;
  }

  #fresh(ip: string | null): ContactTailscale | null {
    if (this.#entry === null || this.#entry.ip !== ip) return null;
    if (this.#entry.value.apiKey !== this.client.hasKey()) return null;
    return this.now() - this.#entry.at < TAILSCALE_CACHE_MS ? this.#entry.value : null;
  }

  get(fresh = false): Promise<ContactTailscale> {
    const ip = tailnetAddress();
    if (!fresh) {
      const cached = this.#fresh(ip);
      if (cached !== null) return Promise.resolve(cached);
    }
    return this.#refresh(ip);
  }

  /** Only invitations wait for a cold lookup. A sync can send the name later. */
  async name(inviting: boolean): Promise<string | null> {
    const ip = tailnetAddress();
    const cached = this.#fresh(ip);
    if (cached && (cached.fqdn || !inviting)) return cached.fqdn;
    if (inviting) return (await this.#refresh(ip)).fqdn;
    if (ip !== null) void this.#refresh(ip).catch(error => this.hooks.warn(String(error)));
    return null;
  }

  hasFreshFqdn(): boolean {
    return Boolean(this.#fresh(tailnetAddress())?.fqdn);
  }

  #refresh(ip: string | null): Promise<ContactTailscale> {
    const gen = this.#gen;
    if (this.#inFlight !== null && this.#inFlight.ip === ip && this.#inFlight.gen === gen) {
      return this.#inFlight.promise;
    }
    const previous = this.#entry !== null && this.#entry.ip === ip ? this.#entry.value : null;
    const promise = this.client
      .state(ip, this.hooks.port(), message => { if (!this.hooks.closed()) this.hooks.warn(message); })
      .then(value => {
        if (this.hooks.closed() || this.#gen !== gen || tailnetAddress() !== ip) {
          return { fqdn: null, apiKey: this.client.hasKey(), policy: 'unknown' } satisfies ContactTailscale;
        }
        const changed = previous !== null && JSON.stringify(previous) !== JSON.stringify(value);
        const fqdnChanged = previous === null ? value.fqdn !== null : previous.fqdn !== value.fqdn;
        this.#entry = { ip, at: this.now(), value };
        if (changed) this.hooks.changed();
        if (fqdnChanged) this.hooks.onFqdnChanged();
        return value;
      })
      .finally(() => {
        if (this.#inFlight?.promise === promise) this.#inFlight = null;
      });
    this.#inFlight = { ip, gen, promise };
    return promise;
  }
}
