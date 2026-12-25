import { defaultTitleModel, type Account, type ProviderDescriptor, type ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { probedModelsOf, writesTitles } from '../drivers/index.ts';
import { ownAccount } from './account-fallback.ts';
import { knownModels } from './selection.ts';

interface TitleWriter {
  provider: ProviderDescriptor;
  account: Account;
  model: string | null;
}

/**
 * Prefer the title model from Settings. Automatic follows the thread's account
 * and small model. A thread's own provider writes only on the thread's own
 * account: once it signed out or was removed, no other login of that agent,
 * which may be another person's or another job's, reads the conversation, and
 * the title stays the prompt's. A version note has no thread, so use the first
 * signed-in title provider. Echo is a test driver and cannot translate on its own.
 */
export function titleWriter(core: Core, thread?: ThreadSummary): TitleWriter | null {
  const chosen = core.settings.get().titleModel;
  function writer(providerId: string, model?: string, signedIn?: Account): TitleWriter | null {
    const provider = core.providers.get(providerId);
    if (!provider || !writesTitles(provider.protocol)) return null;
    const summary = core.providers.summary(provider.id);
    if (!summary?.available || summary.enabled === false) return null;
    const account = signedIn ?? (thread?.providerId === provider.id
      ? ownAccount(core, thread) ?? undefined
      : core.accounts.list().find(a => a.providerId === provider.id && a.status === 'ok'));
    if (!account) return null;
    return { provider, account, model: model ?? defaultTitleModel(provider,
      probedModelsOf(provider.protocol, provider.id, account.id) ?? knownModels(core, provider, account.id) ?? provider.models) };
  }

  if (chosen) {
    const selected = writer(chosen.providerId, chosen.model);
    if (selected) return selected;
  }
  if (thread) return writer(thread.providerId);
  for (const account of core.accounts.list()) {
    if (account.status !== 'ok') continue;
    const candidate = writer(account.providerId, undefined, account);
    if (candidate && candidate.provider.protocol !== 'echo') return candidate;
  }
  return null;
}
