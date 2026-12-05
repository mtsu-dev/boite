import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { MODEL_CACHE_WRITE_MS, Models } from './models.svelte';
import { AgentLists } from './agent-lists';
import type { StoreContext } from './context';
import { retainRows } from './snapshot-reads';

const providers = [{ id: 'claude', name: 'Claude', protocol: 'acp', models: [] as unknown[], available: true, install: null as null | { latest: string }, descriptorRevision: 'r1' }];
const accounts = [{ id: 'acc-1', providerId: 'claude', label: 'Main', status: 'ok' }, { id: 'acc-2', providerId: 'claude', label: 'Other', status: 'ok' }];
const first = [{ id: 'first', name: 'First' }];
const later = [{ id: 'later', name: 'Later' }];

/** A store on one core whose lists the machine sends on each load, with the real cache and its provenance. */
function machine() {
  const store = { endpointUrl: 'ws://127.0.0.1:1', core: { dataDir: 'D:/data', coreId: 'core-a' }, principal: 'owner', providers: providers.map(row => ({ ...row })), accounts: accounts.map(row => ({ ...row })), installStates: {} };
  const startup = { changed: () => undefined, holdsCopyAgents: () => false, holdsCopyProviders: () => false, holdsCopyAccounts: () => false, isCopyAccount: () => false };
  const ctx = { client: {}, store, accounts: { rejectedProviders: [] }, connection: { startup } } as unknown as StoreContext & { connection: { agents: AgentLists } };
  const models = new Models(ctx);
  Object.assign(ctx, { models });
  const lists = new AgentLists(ctx);
  ctx.connection.agents = lists;
  /** One load: the providers, then the accounts, as the machine answers them now, written into the rows held. `before`
   * runs before the providers come, and a load cut off there brings no accounts. */
  const load = (now: { providers?: typeof providers; accounts?: typeof accounts | 'cut' } = {}, before = () => {}) => {
    lists.loading();
    before();
    if (now.providers) store.providers = retainRows(store.providers, now.providers);
    lists.listIn('providers');
    if (now.accounts === 'cut') return;
    if (now.accounts) store.accounts = retainRows(store.accounts, now.accounts);
    lists.listIn('accounts');
  };
  const cached = () => JSON.parse(localStorage.getItem('boite.models.v1:' + JSON.stringify([store.endpointUrl, store.core.dataDir])) ?? 'null') as { accounts: unknown; models: Record<string, unknown> } | null;
  return { store, models, lists, load, cached };
}

beforeEach(() => {
  localStorage.clear();
  vi.useFakeTimers();
});

afterEach(() => vi.useRealTimers());

test('a write the last load armed goes under its lists, and a catalog of the next load never joins it', () => {
  const { store, models, lists, cached } = machine();
  lists.loading();
  lists.listIn('providers');
  lists.listIn('accounts');
  models.takeProbed('claude::acc-1', first);
  models.saveModels();
  // The link comes back: the providers are in, the accounts not yet, and a catalog answers meanwhile.
  lists.loading();
  store.providers = providers.map(provider => ({ ...provider }));
  lists.listIn('providers');
  models.takeProbed('claude::acc-2', later);
  models.saveModels();
  expect(cached()?.models).toEqual({ 'claude::acc-1': first });
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(cached()?.models).toEqual({ 'claude::acc-1': first });
});

test('a catalog of an account that changed while the link was down goes, on screen and on disk', () => {
  const { models, load, cached } = machine();
  load();
  models.takeProbed('claude::acc-1', first);
  models.saveModels();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  // Meanwhile the account was signed in again elsewhere: the core dropped its catalog, the client heard nothing. The
  // reload writes the new label into the row the store holds.
  const renamed = accounts.map(account => account.id === 'acc-1' ? { ...account, label: 'Signed in again' } : { ...account });
  load({ accounts: renamed });
  expect(models.probedModels['claude::acc-1']).toBeUndefined();
  models.takeProbed('claude::acc-2', later);
  models.saveModels();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(cached()?.accounts).toEqual(renamed);
  expect(cached()?.models).toEqual({ 'claude::acc-2': later });
});

test('a reload that brings the same rows keeps the catalogs probed under them, whatever the install says', () => {
  const { models, load, cached } = machine();
  load();
  models.takeProbed('claude::acc-1', first);
  models.saveModels();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  // The core read a newer release and found the agent elsewhere: it drops no list for that.
  load({ providers: providers.map(provider => ({ ...provider, available: false, install: { latest: '9.9.9' } })), accounts: accounts.map(account => ({ ...account })) });
  expect(models.probedModels['claude::acc-1']).toEqual(first);
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(cached()?.models).toEqual({ 'claude::acc-1': first });
});

test('a catalog the core answers during a reload whose provider changed stays when the accounts come', () => {
  const { models, load, cached } = machine();
  load();
  models.takeProbed('claude::acc-1', first);
  models.takeProbed('claude::acc-2', first);
  models.saveModels();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  // The descriptor changed while the link was down (its launch: nothing else in the row shows it); the new list for
  // one account answers before the providers list does.
  load({ providers: providers.map(provider => ({ ...provider, descriptorRevision: 'r2' })), accounts: accounts.map(account => ({ ...account })) },
    () => models.takeProbed('claude::acc-1', later));
  expect(models.probedModels).toEqual({ 'claude::acc-1': later });
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(cached()?.models).toEqual({ 'claude::acc-1': later });
});

test('a scale the old list named is not lent to the list answered during a reload whose provider changed', () => {
  const { models, load, cached } = machine();
  const scaled = [{ id: 'm', name: 'M', effort: { default: 'high', levels: [{ id: 'high', label: 'High' }] } }];
  load();
  models.takeProbed('claude::acc-1', scaled);
  models.saveModels();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  // The general list of the new setup names no scale for the model: the old one's would be lent to it.
  load({ providers: providers.map(provider => ({ ...provider, descriptorRevision: 'r2' })) }, () => {
    models.takeProbed('claude::acc-1', [{ id: 'm', name: 'M' }]);
    models.saveModels();
  });
  expect(models.answeredOf('claude::acc-1')).toEqual([{ id: 'm', name: 'M' }]);
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(cached()?.models).toEqual({ 'claude::acc-1': [{ id: 'm', name: 'M' }] });
});

test('a list answered on a reload cut off before the accounts came counts as old on the next one', () => {
  const { models, load } = machine();
  load();
  // The link comes back, the providers list, a catalog answers, and the link drops again before accounts.list.
  load({ accounts: 'cut' }, () => models.takeProbed('claude::acc-1', first));
  // Meanwhile the account changes: the next load names it anew.
  load({ accounts: accounts.map(account => account.id === 'acc-1' ? { ...account, label: 'Signed in again' } : { ...account }) });
  expect(models.probedModels['claude::acc-1']).toBeUndefined();
});

test('a descriptor a live event changed, its catalog drop lost with the link, drops that list at the next load', () => {
  const { store, models, lists, load } = machine();
  load();
  models.takeProbed('claude::acc-1', first);
  // `providers.updated` lands with the new descriptor; the link drops before `providers.catalogsDropped`.
  const changed = providers.map(provider => ({ ...provider, descriptorRevision: 'r2' }));
  store.providers = retainRows(store.providers, changed);
  lists.listIn('providers');
  load({ providers: changed });
  expect(models.probedModels['claude::acc-1']).toBeUndefined();
});

test('a list answered under an account a live event changed stays over two reloads, the first cut off before the accounts came', () => {
  const { store, models, lists, load } = machine();
  load();
  models.takeProbed('claude::acc-1', first);
  const renamed = accounts.map(account => account.id === 'acc-1' ? { ...account, label: 'Renamed' } : { ...account });
  // The link comes back; while its accounts.list waits, `accounts.updated` renames acc-1 and its new list answers.
  load({ accounts: 'cut' }, () => {
    store.accounts = retainRows(store.accounts, renamed);
    models.dropProbes('acc-1');
    lists.droppedLive('accounts', ['acc-1']);
    models.takeProbed('claude::acc-1', later);
  });
  load({ accounts: renamed });
  expect(models.probedModels['claude::acc-1']).toEqual(later);
});
