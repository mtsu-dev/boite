/** The composer after a sign-in: once the new login's list is read, it opens on the provider's default model. */
import type { ProviderId } from '@boite/contracts';
import { writePrefs, type ComposerPrefs } from '../prefs';
import type { StoreContext } from './context';
import type { Choice } from './types';

/**
 * The list a sign-in asked for came (`providers.probed` with `signIn`): a
 * composer on that account opens on the provider's default model, chosen
 * against what the new login offers, instead of keeping a model the previous
 * login listed. Any other list moves nothing.
 */
export function openOnDefaultModel(ctx: StoreContext, providerId: ProviderId, accountId: string): void {
  const s = ctx.store;
  const models = ctx.models;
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
