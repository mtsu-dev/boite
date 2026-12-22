import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { MODEL_CACHE_WRITE_MS, Models } from './models.svelte';
import { AgentLists } from './agent-lists';
import type { StoreContext } from './context';
import { retainRows } from './snapshot-reads';
import { listen } from './events';
import type { Client } from '../client';

const providers = [{ id: 'claude', name: 'Claude', protocol: 'acp', models: [] as unknown[], available: true, install: null as null | { latest: string }, descriptorRevision: 'r1' }];
const accounts = [{ id: 'acc-1', providerId: 'claude', label: 'Main', status: 'ok' }, { id: 'acc-2', providerId: 'claude', label: 'Other', status: 'ok' }];
const first = [{ id: 'first', name: 'First' }];
const later = [{ id: 'later', name: 'Later' }];

/** A store on one core whose lists the machine sends on each load, with the real cache and its provenance. */
function machine() {
  const store = { endpointUrl: 'ws://127.0.0.1:1', core: { dataDir: 'D:/data', coreId: 'core-a', features: { catalogDrops: true } }, principal: 'owner', providers: providers.map(row => ({ ...row })), accounts: accounts.map(row => ({ ...row })), installStates: {}, logins: {}, settings: { subscriptionProxy: null as unknown }, refreshMemory: async () => undefined,
    accountOf: (id: string) => store.accounts.find(account => account.id === id) };
  const startup = { changed: () => undefined, proxyIn: () => undefined, holdsCopyAgents: () => false, holdsCopyProviders: () => false, holdsCopyAccounts: () => false, isCopyAccount: () => false };
  const accountsState = { rejectedProviders: [] as unknown[], loginChanges: new Map(), loginRevision: 0, takeProviders: (loaded: typeof providers) => { store.providers = loaded; }, proxyQuotas: null, readProxyQuotas: async () => undefined };
  const ctx = { client: {}, store, accounts: accountsState, accountReads: { change: () => undefined }, connection: { startup }, metadataRevision: { providers: 0, settings: 0 }, off: [], clientGeneration: 0, currentClient: () => true } as unknown as StoreContext & { connection: { agents: AgentLists } };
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
    lists.settingsIn();
  };
  /** The machine's live events, through the client's own handlers. */
  const handlers: Record<string, (payload: unknown) => void> = {};
  listen(ctx, { on: (name: string, handler: (payload: unknown) => void) => { handlers[name] = handler; return () => undefined; } } as unknown as Client);
  const event = (name: string, payload: unknown) => handlers[name]!(payload);
  const cached = () => JSON.parse(localStorage.getItem('boite.models.v1:' + JSON.stringify([store.endpointUrl, store.core.dataDir])) ?? 'null') as { accounts: unknown; models: Record<string, unknown> } | null;
  return { store, models, lists, load, cached, event, ctx };
}

beforeEach(() => {
  localStorage.clear();
  vi.useFakeTimers();
});

afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); });

test('a write the last load armed goes under its lists, and a catalog of the next load never joins it', () => {
  const { store, models, lists, cached } = machine();
  lists.loading();
  lists.listIn('providers');
  lists.listIn('accounts');
  lists.settingsIn();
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

test.each([['a first look', false], ['a manual refresh that joins it', true]])('the cache read back during %s never stands in for the answer of the core', async (_case, refresh) => {
  const earlier = machine();
  earlier.load();
  earlier.models.takeProbed('claude::acc-1', first);
  earlier.models.saveModels();
  earlier.models.flushModels();

  const { models, lists, ctx } = machine();
  const answers: ((value: { models: typeof first }) => void)[] = [];
  const call = vi.fn((_method: string, _input: unknown) => new Promise(resolve => { answers.push(resolve); }));
  Object.assign(ctx.client!, { state: 'ready', call });
  lists.loading();
  lists.listIn('providers');
  lists.listIn('accounts');
  const asked = [models.probeModels('claude', 'acc-1')];
  if (refresh) asked.push(models.probeModels('claude', 'acc-1', true));
  // The settings come last, and with them the list this device kept.
  lists.settingsIn();
  expect(models.probedModels['claude::acc-1']).toEqual(first);
  answers[0]!({ models: refresh ? first : later });
  if (refresh) {
    await vi.waitFor(() => expect(call).toHaveBeenCalledTimes(2));
    expect(call).toHaveBeenLastCalledWith('providers.probe', { providerId: 'claude', accountId: 'acc-1', refresh: true });
    answers[1]!({ models: later });
  }
  await Promise.all(asked);
  expect(models.probedModels['claude::acc-1']).toEqual(later);
  expect(models.catalogHas('claude', 'acc-1', 'later')).toBe(true);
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
  const { models, load, event } = machine();
  load();
  models.takeProbed('claude::acc-1', first);
  // `providers.updated` lands with the new descriptor; the link drops before `providers.catalogsDropped`.
  const changed = providers.map(provider => ({ ...provider, descriptorRevision: 'r2' }));
  event('providers.updated', { loaded: changed, rejected: [] });
  load({ providers: changed });
  expect(models.probedModels['claude::acc-1']).toBeUndefined();
});

test('a list answered under an account a live event changed stays over two reloads, the first cut off before the accounts came', () => {
  const { models, load, event } = machine();
  load();
  models.takeProbed('claude::acc-1', first);
  const renamed = accounts.map(account => account.id === 'acc-1' ? { ...account, label: 'Renamed' } : { ...account });
  // The link comes back; while its accounts.list waits, `accounts.updated` renames acc-1 and its new list answers.
  load({ accounts: 'cut' }, () => {
    event('accounts.updated', renamed[0]);
    models.takeProbed('claude::acc-1', later);
  });
  load({ accounts: renamed });
  expect(models.probedModels['claude::acc-1']).toEqual(later);
});

test('a catalog answered during a reload under a descriptor a live event then replaced goes at once, its drop lost with the link', () => {
  const { store, models, lists, load, cached, event } = machine();
  load();
  // The link comes back: the accounts are in, a catalog answers under the descriptor the core has, then
  // `providers.updated` replaces it before providers.list answers, and the link drops before `providers.catalogsDropped`.
  lists.loading();
  lists.listIn('accounts');
  models.takeProbed('claude::acc-1', first);
  models.saveModels();
  const changed = providers.map(provider => ({ ...provider, descriptorRevision: 'r2' }));
  event('providers.updated', { loaded: changed, rejected: [] });
  expect(models.probedModels['claude::acc-1']).toBeUndefined();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(cached()?.models['claude::acc-1']).toBeUndefined();
  load({ providers: changed });
  expect(models.probedModels['claude::acc-1']).toBeUndefined();
  expect(store.providers[0]!.descriptorRevision).toBe('r2');
});

test('a catalog answered under an account a live event brought before the first accounts list goes once that account changed while the link was down', () => {
  const { store, models, lists, load, event } = machine();
  // A first start without a copy: nothing listed yet. `accounts.updated` brings acc-1 before accounts.list answers,
  // its catalog answers, and the link drops.
  store.accounts = [];
  lists.loading();
  lists.listIn('providers');
  event('accounts.updated', { ...accounts[0] });
  models.takeProbed('claude::acc-1', first);
  // Meanwhile the account changes: the first whole list names it anew.
  load({ accounts: [{ ...accounts[0]!, label: 'Signed in again' }] });
  expect(models.probedModels['claude::acc-1']).toBeUndefined();
});

test('a cache that matches the core is read back when `providers.updated` is the first list, over a store the copy has not filled', () => {
  const last = machine();
  last.load();
  last.models.takeProbed('claude::acc-1', first);
  last.models.saveModels();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  // The next launch: nothing on screen yet, the providers come as an event before providers.list answers.
  const { store, models, lists, event } = machine();
  store.providers = [];
  store.accounts = [];
  lists.loading();
  event('providers.updated', { loaded: providers.map(provider => ({ ...provider })), rejected: [] });
  store.accounts = accounts.map(account => ({ ...account }));
  lists.listIn('accounts');
  lists.settingsIn();
  expect(models.probedModels['claude::acc-1']).toEqual(first);
});

const proxy = { enabled: true, kind: 'douane', baseUrl: 'http://127.0.0.1:9', dashboardUrl: 'http://127.0.0.1:9' };

test('a cache written under another subscription proxy is not read back, though every row is the same', () => {
  const last = machine();
  last.load();
  last.models.takeProbed('claude::acc-1', first);
  last.models.saveModels();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  // While the app was closed the proxy changed: the core dropped every list, no provider or account row shows it.
  const { store, models, load, cached } = machine();
  store.settings = { subscriptionProxy: proxy };
  load();
  expect(models.probedModels['claude::acc-1']).toBeUndefined();
  models.takeProbed('claude::acc-2', later);
  models.saveModels();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(cached()?.models).toEqual({ 'claude::acc-2': later });
  // The launch after reads that write back under the proxy it was answered under.
  const next = machine();
  next.store.settings = { subscriptionProxy: proxy };
  next.load();
  expect(next.models.probedModels).toEqual({ 'claude::acc-2': later });
});

test('a settings event before the first load\'s settings answer is no proxy change: the cache written under that proxy is read back', () => {
  const last = machine();
  last.store.settings = { subscriptionProxy: proxy };
  last.load();
  last.models.takeProbed('claude::acc-1', first);
  last.models.takeProbed('claude::acc-2', later);
  last.models.saveModels();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  // The first load of the next launch, the startup copy's list on screen: no settings yet when another client's change
  // (a theme) comes first.
  const { store, models, lists, event } = machine();
  store.settings = null as never;
  models.showKept('claude::acc-1', first);
  lists.loading();
  event('settings.updated', { subscriptionProxy: proxy, theme: 'dark' });
  lists.listIn('providers');
  lists.listIn('accounts');
  lists.settingsIn();
  expect(models.probedModels['claude::acc-2']).toEqual(later);
});

test('a first settings event naming another proxy before the client ever read settings takes off the lists this load answered, on screen and on disk', () => {
  const { store, models, lists, event, cached } = machine();
  store.settings = null as never;
  lists.loading();
  // A list answered under the gateway the core used when the load began; then the first settings the client sees name another.
  event('providers.probed', { providerId: 'claude', accountId: 'acc-1', models: first });
  event('settings.updated', { subscriptionProxy: proxy });
  lists.listIn('providers');
  lists.listIn('accounts');
  lists.settingsIn();
  expect(models.probedModels['claude::acc-1']).toBeUndefined();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(cached()?.models['claude::acc-1']).toBeUndefined();
});

test('a first model read in flight when the subscription proxy changes is asked again at the next look, once the core refused it', async () => {
  const { models, load, event, ctx } = machine();
  load();
  vi.spyOn(console, 'warn').mockImplementation(() => undefined);
  let refuse!: (error: Error) => void;
  const asked: string[] = [];
  Object.assign(ctx, { client: { state: 'ready', call: (method: string) => {
    asked.push(method);
    return asked.length === 1 ? new Promise((_, reject) => { refuse = reject; }) : Promise.resolve({ models: later });
  } } });
  // The account has no list yet: its first read is still running when the gateway changes.
  const read = models.probeModels('claude', 'acc-1');
  event('settings.updated', { subscriptionProxy: proxy });
  refuse(new Error('the subscription proxy changed during discovery'));
  await read;
  await models.probeModels('claude', 'acc-1');
  expect(asked).toEqual(['providers.probe', 'providers.probe']);
  expect(models.probedModels['claude::acc-1']).toEqual(later);
});

test('a catalog held over a link that dropped while the subscription proxy changed goes, and one answered on the new load stays', () => {
  const { store, models, lists, load } = machine();
  load();
  models.takeProbed('claude::acc-1', first);
  // The proxy changes while the link is down; on the new load a catalog answers before the settings do.
  lists.loading();
  lists.listIn('providers');
  lists.listIn('accounts');
  models.takeProbed('claude::acc-2', later);
  store.settings = { subscriptionProxy: proxy };
  lists.settingsIn();
  expect(models.probedModels).toEqual({ 'claude::acc-2': later });
});

test('a live subscription proxy change before the accounts list takes off a catalog of an account not listed yet, on screen and on disk', () => {
  const { store, models, lists, cached, event } = machine();
  store.accounts = [];
  lists.loading();
  lists.listIn('providers');
  lists.settingsIn();
  // Another client's read answers under the old gateway for an account this load has not listed, then the gateway changes.
  event('providers.probed', { providerId: 'claude', accountId: 'acc-1', models: first });
  event('settings.updated', { subscriptionProxy: proxy });
  store.accounts = accounts.map(account => ({ ...account }));
  lists.listIn('accounts');
  expect(models.probedModels['claude::acc-1']).toBeUndefined();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(cached()).not.toBeNull();
  expect(cached()?.models['claude::acc-1']).toBeUndefined();
});

test('a settings change after the load does not read the models cache back again', () => {
  const { models, load, event } = machine();
  load();
  const restore = vi.spyOn(models, 'restoreModels');
  event('settings.updated', { subscriptionProxy: null, theme: 'dark' });
  expect(restore).not.toHaveBeenCalled();
});

test('a catalog answered after a live subscription proxy change is not dropped by the next load', () => {
  const { store, models, load, event } = machine();
  load();
  event('settings.updated', { subscriptionProxy: proxy });
  models.takeProbed('claude::acc-1', first);
  expect(store.settings).toEqual({ subscriptionProxy: proxy });
  load();
  expect(models.probedModels['claude::acc-1']).toEqual(first);
});

for (const [name, change] of [
  ['a live setup change of another agent', (event: (name: string, payload: unknown) => void, two: typeof providers) =>
    event('providers.updated', { loaded: two.map(provider => provider.id === 'codex' ? { ...provider, descriptorRevision: 'r2' } : { ...provider }), rejected: [] })],
  ['a live change of the account', (event: (name: string, payload: unknown) => void) => event('accounts.updated', { ...accounts[1]!, label: 'Signed in again' })],
  ['the removal of another account', (event: (name: string, payload: unknown) => void) => event('accounts.removed', { accountId: 'acc-2' })],
  ['a live subscription proxy change', (event: (name: string, payload: unknown) => void) =>
    event('settings.updated', { subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: 'http://127.0.0.1:9', dashboardUrl: 'http://127.0.0.1:9' } })]
] as const) {
  test(`a write armed before ${name} goes under the old lists without the list answered after it`, () => {
    const two = [...providers, { ...providers[0]!, id: 'codex', name: 'Codex' }];
    const { store, models, load, event } = machine();
    load({ providers: two });
    const rowsBefore = JSON.stringify([store.providers, store.accounts, store.settings.subscriptionProxy]);
    const writes: string[] = [];
    const setItem = Storage.prototype.setItem;
    // A storage item, not a method, would take a spy set on the store itself.
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(function (this: Storage, key: string, value: string) { writes.push(value); setItem.call(this, key, value); });
    models.takeProbed('claude::acc-1', first);
    models.saveModels();
    change(event, two);
    event('providers.probed', { providerId: 'codex', accountId: 'acc-1', models: later });
    vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
    const disk = writes.map(write => JSON.parse(write) as { providers: unknown; accounts: unknown; proxy: unknown; models: Record<string, unknown> });
    const old = disk.filter(write => JSON.stringify([write.providers, write.accounts, write.proxy]) === rowsBefore);
    expect(old.length).toBeGreaterThan(0);
    for (const write of old) expect(write.models['codex::acc-1']).toBeUndefined();
  });
}

test('a catalog that came before the first providers list, which then came as `providers.updated`, is never written under that list', () => {
  const { store, models, lists, cached, event } = machine();
  // A first start without a copy: another client's read answers under the setup the core had, then the core updates.
  store.providers = [];
  store.accounts = [];
  lists.loading();
  event('providers.probed', { providerId: 'claude', accountId: 'acc-1', models: first });
  event('providers.updated', { loaded: providers.map(provider => ({ ...provider, descriptorRevision: 'r2' })), rejected: [] });
  store.accounts = accounts.map(account => ({ ...account }));
  lists.listIn('accounts');
  lists.settingsIn();
  expect(models.probedModels['claude::acc-1']).toBeUndefined();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(cached()).not.toBeNull();
  expect(cached()?.models['claude::acc-1']).toBeUndefined();
});

test('a catalog answered on a load whose first providers list is a version read\'s `providers.updated`, the setup unchanged, stays', () => {
  const { models, lists, load, event } = machine();
  load();
  models.takeProbed('claude::acc-1', first);
  // The core restarted: the open conversation's list answers, then a version read finds the agent again before
  // providers.list answers. Where the agent sits is no part of its setup.
  lists.loading();
  models.takeProbed('claude::acc-1', later);
  event('providers.updated', { loaded: providers.map(provider => ({ ...provider, available: false, executable: '/usr/bin/claude' })), rejected: [] });
  expect(models.probedModels['claude::acc-1']).toEqual(later);
});

test('a catalog that came before the first providers list, which then came as its answer, stays', () => {
  const { store, models, lists, event } = machine();
  store.providers = [];
  store.accounts = [];
  lists.loading();
  event('providers.probed', { providerId: 'claude', accountId: 'acc-1', models: first });
  store.providers = providers.map(provider => ({ ...provider }));
  lists.listIn('providers');
  store.accounts = accounts.map(account => ({ ...account }));
  lists.listIn('accounts');
  expect(models.probedModels['claude::acc-1']).toEqual(first);
});
