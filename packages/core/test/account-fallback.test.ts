import { expect, test } from 'bun:test';
import type { Account, ThreadSummary } from '@boite/contracts';
import type { Core } from '../src/core.ts';
import { stayOnAccount } from '../src/threads/account-fallback.ts';

const account = (id: string, status: Account['status']) => ({ id, providerId: 'claude', status }) as Account;

function mochiCore(accounts: Account[], updates: unknown[]): Core {
  return {
    journal: { getAccount: (id: string) => accounts.find(a => a.id === id) ?? null },
    accounts: { list: () => accounts },
    workforce: { resident: { ownerOf: () => 'agt_profile_1', accountAllowed: () => true } },
    threads: { update: (params: unknown) => { updates.push(params); }, require: () => { throw new Error('the thread moved'); } },
    logs: { warn: () => {} },
  } as unknown as Core;
}

const mochiThread = { id: 'thr_bot', providerId: 'claude', accountId: 'acc_bot', agentSessionId: 'agt_session_1', model: 'm', effort: null, speed: null } as unknown as ThreadSummary;

test('a mochi whose account signed out stays on it even when the owner granted it another signed-in account', () => {
  const updates: unknown[] = [];
  const core = mochiCore([account('acc_bot', 'unauthenticated'), account('acc_granted', 'ok')], updates);
  expect(stayOnAccount(core, mochiThread)).toEqual(mochiThread);
  expect(updates).toEqual([]);
});

test('a mochi whose account was removed is refused rather than moved to another granted account', () => {
  const updates: unknown[] = [];
  const core = mochiCore([account('acc_granted', 'ok')], updates);
  expect(() => stayOnAccount(core, mochiThread)).toThrow('was removed');
  expect(updates).toEqual([]);
});
