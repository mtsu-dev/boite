import type { Account, ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { refused } from '../errors.ts';

// A conversation stays on the account it was given. Two logins of one agent,
// a work one and a personal one, look alike, so when that account signs out or
// is removed nothing moves the conversation to another by itself: its next
// turn is refused until the account is back or the user chooses another in
// it (`threads.update` with an `accountId`, the model picker's switch). A
// route the caller named (`TurnExecutionChoice`) and a quota switch the owner
// turned on keep their own checks.

/** The refusal of a conversation whose account `accounts.remove` deleted, until another account is chosen in it. */
export function accountRemoved(thread: Pick<ThreadSummary, 'id' | 'accountId'>): Error {
  return refused('accountId: the account of this conversation was removed; choose another account in it first', {
    threadId: thread.id, accountId: thread.accountId, field: 'accountId', expected: 'an existing account',
  });
}

/** Why a resume that relies on the quota of the thread's own account does not go once that account is gone or signed out. */
export const ACCOUNT_UNAVAILABLE = 'the selected account is no longer available';

/** The thread's own account while it can still run it: it exists, for the thread's provider, and is not signed out. */
export function ownAccount(core: Core, thread: Pick<ThreadSummary, 'accountId' | 'providerId'>): Account | null {
  const own = core.journal.getAccount(thread.accountId);
  return own !== null && own.providerId === thread.providerId && own.status !== 'unauthenticated' ? own : null;
}

/** Whether `ownAccount` finds one. */
export function ownAccountUsable(core: Core, thread: Pick<ThreadSummary, 'accountId' | 'providerId'>): boolean {
  return ownAccount(core, thread) !== null;
}

/**
 * The thread as its next turn finds it: on its own account, whatever other
 * account of its agent is signed in, a persistent agent's granted ones too.
 * A removed account refuses here; a signed-out one at the turn's runnable
 * check, naming it, so the sign-in brings the thread back.
 */
export function stayOnAccount(core: Core, thread: ThreadSummary): ThreadSummary {
  if (core.journal.getAccount(thread.accountId) === null) throw accountRemoved(thread);
  return thread;
}
