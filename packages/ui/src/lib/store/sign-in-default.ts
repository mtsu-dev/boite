/** The composer after a sign-in: once the new login's list is read, it opens on the provider's default model. */
import type { ProviderId } from '@boite/contracts';
import { writePrefs, type ComposerPrefs } from '../prefs';
import type { StoreContext } from './context';
import { probeKey } from './models.svelte';
import type { Choice } from './types';

/**
 * How long after a sign-in its list may come. The core reads it at once; a
 * new login it found by itself, or a provider Douane serves, reads none, and
 * a list read later for another reason must not move the composer.
 */
export const SIGN_IN_READ_MS = 120_000;

export class SignInDefaults {
  /** When each account was signed in to since its list was last read, by `probeKey`. */
  #pending = new Map<string, number>();

  constructor(private readonly ctx: StoreContext) {}

  /** A new login on this account (`Account.loginRevision` changed): its list follows as `providers.probed`. */
  note(providerId: ProviderId, accountId: string): void {
    this.#pending.set(probeKey(providerId, accountId), Date.now());
  }

  /** Another connection: the sign-ins this one saw are no longer its to answer. */
  clear(): void {
    this.#pending.clear();
  }

  /**
   * The list read after a sign-in came: a composer on that account opens on
   * the provider's default model, chosen against what the new login offers,
   * instead of keeping a model the previous login listed. A list that comes
   * without a sign-in shortly before it moves nothing.
   */
  read(providerId: ProviderId, accountId: string): void {
    const key = probeKey(providerId, accountId);
    const at = this.#pending.get(key);
    this.#pending.delete(key);
    if (at === undefined || Date.now() - at > SIGN_IN_READ_MS) return;
    const s = this.ctx.store;
    const models = this.ctx.models;
    const provider = s.providerOf(providerId);
    if (!provider) return;
    const model = s.defaultModelOf(provider, accountId);
    const moved = <T extends Choice | ComposerPrefs>(choice: T): T =>
      ({ ...choice, model, effort: s.defaultEffortOf(providerId, accountId, model), speed: null });
    const on = (choice: Choice | ComposerPrefs | null) => choice?.providerId === providerId && choice.accountId === accountId;
    if (models.draftChoice && on(models.draftChoice)) models.draftChoice = moved(models.draftChoice);
    if (on(models.prefs)) {
      models.prefs = moved(models.prefs);
      writePrefs(models.prefs);
    }
  }
}
