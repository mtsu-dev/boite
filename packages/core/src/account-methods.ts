import type { Core } from './core.ts';
import { invalidParams, refused } from './errors.ts';
import { shownAccount } from './account-login-revision.ts';

export function registerAccountMethods(core: Core): void {
  core.router.register('accounts.list', () => {
    const accounts = core.accounts.list().map(account => shownAccount(core, account));
    // A client is up and asking: the background identity read waits for that rather than slowing startup.
    core.accounts.identities.start();
    return accounts;
  });
  core.router.register('accounts.threads', (params) => ({ count: core.accounts.threadCount(params.accountId) }));
  core.router.register('accounts.add', (params) => {
    if (typeof params.label !== 'string') throw refused('an account needs a label', { field: 'label' });
    // Between reloads: a provider a running reload read may leave again if it fails, and its account would stay.
    return core.providers.betweenReloads(() => core.accounts.add(params));
  });
  core.router.register('accounts.remove', async (params) => {
    await core.accounts.remove(params.accountId);
    return { ok: true } as const;
  });
  core.router.register('accounts.rename', params => core.accounts.rename(params.accountId, params.label));
  // Between reloads: a removal still running may yet put the provider back, and its answer would not be the account's.
  core.router.register('accounts.check', (params) => core.providers.betweenReloads(() => params.refresh === true ? core.accounts.verify(params.accountId) : core.accounts.check(params.accountId)));
  core.router.register('accounts.login', (params) => core.accounts.login(params.accountId));
  core.router.register('accounts.logins', () => core.accounts.loginStates());
  core.router.register('accounts.loginTerminal', (params, ctx) => {
    const state = core.accounts.loginTerminal(params.accountId, params.cols, params.rows);
    core.terminals.watch(state.id, ctx.connection.id);
    return state;
  });
  core.router.register('accounts.loginCancel', (params) => core.accounts.loginCancel(params.accountId));
  core.router.register('accounts.loginInput', (params) => {
    if (typeof params.text !== 'string') throw invalidParams('a login input needs text', { field: 'text' });
    return core.accounts.loginInput(params.accountId, params.text);
  });
}
