import { basename, isAbsolute, join } from 'node:path';
import type { Account, OsProfile, ProviderDescriptor } from '@boite/contracts';
import type { Core } from '../core.ts';
import { invalidParams, refused } from '../errors.ts';
import { currentOs, homePath } from '../paths.ts';
import { activeSubscriptionProxy } from '../subscription-proxy/config.ts';
import { resolveLaunch } from './resolve.ts';

// Only the owner can explicitly attach a CLI. Persist the resolved program,
// never a login, the current Google environment or a second descriptor.
export const AGY_CLI = 'account:antigravity-cli';

export function isAgyCli(account: Pick<Account, 'providerId' | 'isolationDir'>): boolean {
  return account.providerId === 'antigravity' && account.isolationDir === null;
}

function profile(path: string): OsProfile {
  return {
    detect: {}, executable: [{ kind: 'file', value: path }], launch: { args: ['acp'] },
    isolation: {}, env: { AGY_CLI_DISABLE_AUTO_UPDATE: 'true' },
  };
}

export function resolveAgy(core: Core, provider: ProviderDescriptor, command: string): string {
  const expected = 'agy or the full path to the Antigravity CLI';
  if (provider.id !== 'antigravity' || typeof command !== 'string' ||
      (command !== 'agy' && (!isAbsolute(command) || !/^agy(?:\.exe)?$/i.test(basename(command)) || /[\0\r\n]/.test(command)))) {
    throw invalidParams('antigravityCli expects ' + expected + ' for Antigravity', { field: 'antigravityCli', expected });
  }
  if (!core.providers.enabled(provider.id) || activeSubscriptionProxy(core, provider)) throw refused('Enable Antigravity without a gateway before adding its CLI account.');
  if (core.accounts.list().some(isAgyCli)) throw refused('The Antigravity CLI account is already connected.');
  const installed = currentOs() === 'windows'
    ? join(process.env.LOCALAPPDATA || join(homePath(), 'AppData', 'Local'), 'agy', 'bin', 'agy.exe')
    : join(homePath(), '.local', 'bin', 'agy');
  const candidates = profile(command === 'agy' ? installed : command);
  if (command === 'agy') candidates.executable.unshift({ kind: 'path', value: 'agy' });
  const launch = resolveLaunch(candidates);
  if (!launch) throw invalidParams('Boite cannot find ' + command + ' on this machine', { field: 'antigravityCli', expected });
  return launch.executable;
}

export function attachedAgy(core: Core): string | null {
  // Provider discovery can finish after a crashed core has closed its journal.
  if (core.journal.isClosed()) return null;
  const path = core.journal.getSetting(AGY_CLI);
  return typeof path === 'string' ? resolveLaunch(profile(path))?.executable ?? null : null;
}

/** Recheck at launch too, since the gateway or the installation can change while a turn waits. */
export function requireAgy(core: Core, provider: ProviderDescriptor): string {
  if (activeSubscriptionProxy(core, provider)) throw refused('Turn off the Antigravity gateway before using its CLI account.');
  const path = attachedAgy(core);
  if (path === null) throw refused('Reconnect the Antigravity CLI account in Providers.');
  return path;
}

/** The account owns its launch. A missing CLI must never start the personal server. */
export function accountProvider(core: Core, provider: ProviderDescriptor, account: Account): ProviderDescriptor {
  if (!isAgyCli(account)) return provider;
  const path = requireAgy(core, provider);
  return { ...provider, profiles: { [currentOs()]: profile(path) }, auth: { kind: 'none' } };
}
