/** Which login of an account slot a native turn spends, as an opaque name (`LimitResumes.routeOf`). */
import { randomUUID } from 'node:crypto';
import type { Account } from '@boite/contracts';
import type { Core } from './core.ts';

const PREFIX = 'account-login-revision:';

/**
 * The revision of the login signed in to `accountId`: a new random name each
 * time another login may have signed in to it, durable across restarts, null
 * while none did. It tells nothing of the login: no identity, credential or
 * hash.
 */
export function accountLoginRevision(core: Core, accountId: string): string | null {
  const revision = core.journal.getSetting(`${PREFIX}${accountId}`);
  return typeof revision === 'string' && revision ? revision : null;
}

/** The row as clients read it (`Account.loginRevision`): the journal keeps the account without it. */
export function shownAccount(core: Core, account: Account): Account {
  const revision = accountLoginRevision(core, account.id);
  return revision === null ? account : { ...account, loginRevision: revision };
}

/** Tells every client the account changed, in the row they read, and answers that row. */
export function announceAccount(core: Core, next: Account): Account {
  const shown = shownAccount(core, next);
  core.bus.emit('accounts.updated', shown);
  return shown;
}

/**
 * In the write that saves the account's new check: a login the agent names
 * that is not the one the account had. An unchanged login, a lost session, a
 * rename or a quota read is none.
 */
export function noteLogin(core: Core, before: Pick<Account, 'identity'>, after: Pick<Account, 'id' | 'identity'>): void {
  if (after.identity !== null && after.identity !== before.identity) noteSignIn(core, after.id);
}

/** In the write that saves the check after a sign-in that left the account usable: its login or credentials may be new. */
export function noteSignIn(core: Core, accountId: string): void {
  core.journal.setSetting(`${PREFIX}${accountId}`, randomUUID());
}

/** With the account's removal. */
export function dropLoginRevision(core: Core, accountId: string): void {
  core.journal.deleteSetting(`${PREFIX}${accountId}`);
}
