import type { Account } from '@boite/contracts';
import { strings } from './strings';

/**
 * The core labels the CLI login it adopted "Default" (`packages/core/src/accounts.ts`),
 * an English word stored as data: it reads in the app's language until the
 * account is renamed.
 */
export function accountLabel(account: Pick<Account, 'label'>): string {
  return account.label === 'Default' ? strings.accounts.defaultLabel : account.label;
}

/**
 * The name an account reads under in a menu. "Default" names no one: the
 * address the provider reported for it says whose login runs the turn.
 */
export function accountName(account: Pick<Account, 'label' | 'identity'>): string {
  return account.label === 'Default' && account.identity ? account.identity : accountLabel(account);
}
