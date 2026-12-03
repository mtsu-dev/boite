import type { AccountId, ModelInfo, ProviderId } from '@boite/contracts';
import { refused } from '../errors.ts';
import type { ProbeContext, ProbeFilter, ProbeResult } from './types.ts';

interface Entry {
  providerId: ProviderId;
  accountId: AccountId;
  running: Promise<ProbeResult> | null;
  result: ProbeResult | null;
  /** What the agent read its list from, as it stood when the read began, and that input as it stands now. */
  input?: { read: string | null; now: () => string | null };
}

/** For an agent whose list depends on a file besides its login: what that file holds now, from the probe's context. */
export type ProbeInput = (context: ProbeContext) => (() => string | null) | null;

/** Coalesces model reads without letting an invalidated read repopulate the cache. */
export class ModelProbes {
  private readonly entries = new Map<string, Entry>();

  constructor(private readonly read: (context: ProbeContext) => Promise<ModelInfo[]>, private readonly inputOf?: ProbeInput) {}

  /** The entry, without a list read from an input that changed since: the next probe reads again. */
  private current(key: string): Entry | undefined {
    const entry = this.entries.get(key);
    if (entry?.result != null && entry.input !== undefined && entry.input.now() !== entry.input.read) entry.result = null;
    return entry;
  }

  async probe(context: ProbeContext): Promise<ProbeResult> {
    context.checkCatalog?.();
    const key = this.key(context.provider.id, context.accountId);
    const entry = this.current(key) ?? {
      providerId: context.provider.id, accountId: context.accountId, running: null, result: null,
    };
    this.entries.set(key, entry);
    if (entry.result !== null) return entry.result;
    if (entry.running !== null) return entry.running;
    const now = this.inputOf?.(context) ?? null;
    if (now === null) delete entry.input;
    else entry.input = { read: now(), now };

    // Start in a microtask so synchronous reader failures follow the same cleanup path.
    const input = entry.input;
    const running = Promise.resolve().then(() => this.read(context)).then(models => {
      if (input !== undefined && input.now() !== input.read) throw refused("pi's models.json changed during discovery; refresh models");
      context.checkCatalog?.();
      return { models, probedAt: Date.now() };
    });
    entry.running = running;
    try {
      const result = await running;
      if (this.entries.get(key) === entry) entry.result = result;
      return result;
    } catch (error) {
      if (this.entries.get(key) === entry) this.entries.delete(key);
      throw error;
    } finally {
      entry.running = null;
    }
  }

  models(providerId: ProviderId, accountId: AccountId): ModelInfo[] | null {
    return this.current(this.key(providerId, accountId))?.result?.models ?? null;
  }

  forget(filter: ProbeFilter = {}): void {
    for (const [key, entry] of this.entries) {
      if (filter.providerId !== undefined && filter.providerId !== entry.providerId) continue;
      if (filter.accountId !== undefined && filter.accountId !== entry.accountId) continue;
      this.entries.delete(key);
    }
  }

  private key(providerId: ProviderId, accountId: AccountId): string {
    return JSON.stringify([providerId, accountId]);
  }
}
