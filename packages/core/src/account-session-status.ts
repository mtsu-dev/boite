import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { subscriptionProxyOnly, type Account, type ProviderDescriptor } from '@boite/contracts';
import type { Core } from './core.ts';
import { activeSubscriptionProxy } from './subscription-proxy.ts';
import { sqliteHasRows } from './providers/sqlite-login.ts';
import { providerSessionFiles } from './providers/session-paths.ts';

/**
 * What an account's login files say about it. `defaultLocation` is the
 * provider's own login directory, read for an account with no isolation.
 */
export function accountSessionStatus(core: Core, account: Pick<Account, 'isolationDir'>, provider: ProviderDescriptor, defaultLocation: (provider: ProviderDescriptor) => string | null): Account['status'] {
  const status = loginStatus(core, account, provider, defaultLocation);
  // An agent that runs free models with no login is usable without one: a missing login proves nothing is out of reach.
  return status === 'unauthenticated' && provider.auth.optional === true ? 'unknown' : status;
}

function loginStatus(core: Core, account: Pick<Account, 'isolationDir'>, provider: ProviderDescriptor, defaultLocation: (provider: ProviderDescriptor) => string | null): Account['status'] {
  if (activeSubscriptionProxy(core, provider)) return 'ok';
  // No sign-in of its own: without the gateway it has nothing to run on, whatever files it keeps.
  if (subscriptionProxyOnly(provider)) return 'unauthenticated';
  if (provider.auth.kind === 'none') return 'ok';
  const { session, sqlite, mayBeExternal } = providerSessionFiles(provider);
  if (session.length === 0 && sqlite === undefined) return 'unknown';
  const base = account.isolationDir ?? defaultLocation(provider);
  if (base === null) return 'unknown';
  if (sqlite !== undefined) {
    // A database the agent keeps its sign-ins in: one row is a login, a file that will not open says nothing.
    const rows = sqliteHasRows(join(base, sqlite.file), sqlite.tables);
    if (rows !== false || session.length === 0) return rows === null ? 'unknown' : rows ? 'ok' : 'unauthenticated';
  }
  if (session.every((file) => existsSync(join(base, file)))) return 'ok';
  return mayBeExternal ? 'unknown' : 'unauthenticated';
}
