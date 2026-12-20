/** The composer after a sign-in: once the new login's list is read, it opens on the provider's default model. */
import type { ProviderId } from '@boite/contracts';
import { writePrefs, type ComposerPrefs } from '../prefs';
import type { StoreContext } from './context';
import { probeKey } from './models.svelte';
import type { Choice } from './types';

export class SignInDefaults {
  /** Accounts signed in to since their list was last read, by `probeKey`. */
  #pending = new Set<string>();

  constructor(private readonly ctx: StoreContext) {}

  /** A new login on this account (`Account.loginRevision` changed): its list follows as `providers.probed`. */
  note(providerId: ProviderId, accountId: string): void {
    this.#pending.add(probeKey(providerId, accountId));
  }

  /**
   * The list read after a sign-in came: a composer on that account opens on
   * the provider's default model, chosen against what the new login offers,
   * instead of keeping a model the previous login listed. A list that comes
   * without a sign-in before it moves nothing.
   */
  read(providerId: ProviderId, accountId: string): void {
    if (!this.#pending.delete(probeKey(providerId, accountId))) return;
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
