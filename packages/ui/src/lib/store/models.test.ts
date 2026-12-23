import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';
import { MODEL_CACHE_WRITE_MS, Models } from './models.svelte';
import { sameJson } from './same-json';
import type { StoreContext } from './context';
import type { ModelInfo } from '@boite/contracts';
import { retainRows } from './snapshot-reads';
import { speedControl } from '../model-speeds';
import { modelFavorites, resolveFavorites } from '../model-favorites.svelte';

const providers = [{ id: 'claude', name: 'Claude', protocol: 'claude-sdk', models: [], note: undefined }];
const accounts = [{ id: 'acc-1', providerId: 'claude', label: 'Main', status: 'ok' }];

test('legacy catalog aliases share model controls and keep distinct favorite efforts', () => {
  const fable = { id: 'claude-fable-5-2', name: 'Fable 5.2', aliases: [{ id: 'claude/claude-fable-5-2' }],
    speeds: [{ id: 'fast', label: 'Fast' }] };
  const neon = { id: 'gemini-4-neon', name: 'Gemini 4 Neon',
    aliases: [{ id: 'gemini-4-neon-high', effort: 'high' }, { id: 'gemini-4-neon-low', effort: 'low' }],
    effort: { default: 'high', levels: [{ id: 'high', label: 'High' }, { id: 'low', label: 'Low' }] } };
  const cache = models({ modelsOf: () => [fable, neon], owner: true });
  cache.probedModels = { 'claude::acc-1': [fable, neon] };
  const choice = { providerId: 'claude', accountId: 'acc-1', model: 'claude/claude-fable-5-2', effort: null, speed: 'fast', permissionMode: 'default' as const };
  expect(cache.modelOf(choice)).toBe(fable);
  expect(speedControl([fable], choice)).toMatchObject({ speed: 'fast', speeds: fable.speeds });
  expect(cache.resolvedChoice({ ...choice, model: 'gemini-4-neon-low', effort: 'high' })).toMatchObject({ model: neon.id, effort: 'high' });
  const favorites = [neon.id, 'gemini-4-neon-high', 'gemini-4-neon-low'].map(id => ({ providerId: 'claude', model: { id, name: neon.name } }));
  const account = { ...accounts[0]!, identity: null, isolationDir: null, createdAt: 0, status: 'ok' as const };
  const rows = resolveFavorites(favorites, { providerOn: () => true, accountsOf: () => [account], usableAccountOf: () => account, modelsOf: () => [neon] });
  expect(rows.map(row => [row.accountId, row.model.id, row.effort ?? neon.effort.default, row.items.length])).toEqual([
    ['acc-1', neon.id, 'high', 2], ['acc-1', neon.id, 'low', 1],
  ]);
  const earlier = modelFavorites.current;
  try {
    modelFavorites.current = { at: 1, items: favorites };
    cache.removeFavorite(rows[1]!);
    expect(modelFavorites.current.items.map(item => item.model.id)).toEqual([neon.id, 'gemini-4-neon-high']);
  } finally {
    modelFavorites.current = earlier;
  }
});

/** A probe asks the startup copy to be written again: it keeps the open conversation's list. */
// Whether the store's providers and accounts are the ones the client sent (`AgentLists.listed`).
let listed = true;
const connection = { agents: { listed: () => listed, loaded: () => listed }, startup: { changed: () => undefined, holdsCopyAgents: () => false, holdsCopyAccounts: () => false, isCopyAccount: () => false } };

function models(store: Record<string, unknown> = {}): Models {
  return new Models({ connection, store: { providers, accounts, endpointUrl: 'ws://127.0.0.1:1', core: { dataDir: 'D:/data' }, ...store } } as unknown as StoreContext);
}

beforeEach(() => {
  listed = true;
  localStorage.clear();
  vi.useFakeTimers();
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

test('a burst of probes writes the model cache once, and leaving the page writes what waits', () => {
  const setItem = vi.spyOn(Storage.prototype, 'setItem');
  const cache = models();
  // The connection read the cache back (an empty one): writes may go out.
  cache.restoreModels();
  for (let probe = 0; probe < 10; probe++) {
    cache.probedModels = { ...cache.probedModels, [`claude::acc-${probe}`]: [{ id: `m-${probe}`, name: `Model ${probe}` }] };
    cache.saveModels();
  }
  expect(setItem).not.toHaveBeenCalled();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(setItem).toHaveBeenCalledTimes(1);
  expect(Object.keys(JSON.parse(setItem.mock.calls[0]![1]).models)).toHaveLength(10);

  cache.saveModels();
  window.dispatchEvent(new Event('pagehide'));
  expect(setItem).toHaveBeenCalledTimes(2);
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(setItem).toHaveBeenCalledTimes(2);
});

test('a restore compares the lists without serializing them, and keeps a cache of other accounts out', () => {
  const writer = models();
  writer.restoreModels();
  writer.probedModels = { 'claude::acc-1': [{ id: 'opus', name: 'Opus' }] };
  writer.saveModels();
  writer.flushModels();

  const stringify = vi.spyOn(JSON, 'stringify');
  const reader = models();
  reader.restoreModels();
  // The cache key alone is a string; the lists are compared field by field.
  expect(stringify.mock.calls.length).toBeLessThanOrEqual(1);
  expect(reader.probedModels['claude::acc-1']?.[0]?.id).toBe('opus');

  const other = models({ accounts: [{ ...accounts[0], label: 'Renamed' }] });
  other.restoreModels();
  expect(other.probedModels).toEqual({});
  // Another core behind the same address and data folder, listing the same agents, has catalogs of its own.
  const elsewhere = models({ core: { dataDir: 'D:/data', coreId: 'another-core' } });
  elsewhere.restoreModels();
  expect(elsewhere.probedModels).toEqual({});
});

test('a held write keeps the accounts its models were probed under when the list changes', () => {
  const store = { providers, accounts: accounts.map((account) => ({ ...account })), endpointUrl: 'ws://127.0.0.1:1', core: { dataDir: 'D:/data' } };
  const cache = new Models({ connection, store } as unknown as StoreContext);
  cache.probedModels = { 'claude::acc-1': [{ id: 'opus', name: 'Opus' }] };
  cache.saveModels();
  // accounts.list lands with the account renamed and signed out, written into
  // the rows the held write saw, then restores the cache.
  store.accounts = retainRows(store.accounts, [{ ...accounts[0]!, label: 'Renamed', status: 'unauthenticated' }]);
  cache.restoreModels();
  const stored = JSON.parse(localStorage.getItem(localStorage.key(0)!)!);
  expect(stored.accounts[0]).toMatchObject({ label: 'Main', status: 'ok' });
});

test('sameJson reads like JSON: undefined fields are absent, key order is free', () => {
  expect(sameJson({ a: 1, b: undefined, c: [1, undefined] }, { c: [1, null], a: 1 })).toBe(true);
  expect(sameJson({ a: 1 }, { a: 1, b: 2 })).toBe(false);
  expect(sameJson([1, 2], [1, 2, 3])).toBe(false);
  expect(sameJson({ a: { b: 'x' } }, { a: { b: 'y' } })).toBe(false);
});

test('a thread on an account whose models were never read here keeps its model name and effort scale from another machine\'s probe', () => {
  const sonnet = { id: 'claude-sonnet-5-5', name: 'Sonnet 5.5', effort: { levels: [{ id: 'low', label: 'Low' }, { id: 'medium', label: 'Medium' }], default: 'medium' } };
  const choice = { providerId: 'claude', accountId: 'acc-builder', model: 'claude-sonnet-5-5', effort: 'medium', permissionMode: 'default' as const };
  // The machine went out of reach before its own catalog was read: nothing says "Claude" in place of the model.
  const builder: Models = models({ modelsOf: (providerId: string, accountId: string) => builder.modelsOf(providerId, accountId), providerOf: () => providers[0] });
  expect(builder.modelOf(choice)).toBeNull();
  const local = models();
  local.probedModels = { 'claude::acc-1': [sonnet] };
  expect(builder.modelOf(choice)).toEqual(sonnet);
  // Its own catalog, once read, is the word: a model it no longer lists is not shown as offered.
  builder.probedModels = { 'claude::acc-builder': [{ id: 'claude-opus-5-5', name: 'Opus 5.5' }] };
  expect(builder.modelOf(choice)).toBeNull();
});

test('a list that drops a model keeps the effort attempts of the account; one that loses a scale clears them', () => {
  const scale = { levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }], default: 'low' };
  const cache = models();
  const key = 'claude::acc-1';
  cache.takeProbed(key, [{ id: 'kept', name: 'Kept', effort: scale }, { id: 'gone', name: 'Gone', effort: scale }]);
  cache.effortAttempts.add(`${key}::kept`);
  // A model removed or renamed is no lost scale: the scales already asked for stand.
  cache.takeProbed(key, [{ id: 'kept', name: 'Kept', effort: scale }]);
  expect(cache.effortAttempts.has(`${key}::kept`)).toBe(true);
  cache.takeProbed(key, [{ id: 'kept', name: 'Kept' }]);
  expect(cache.effortAttempts.has(`${key}::kept`)).toBe(false);
  // An account that changed loses what the core read for it, a model asked for alone included.
  cache.effortAttempts.add(`${key}::former`).add('claude::acc-2::former');
  cache.dropProbes('acc-1');
  expect([...cache.effortAttempts]).toEqual(['claude::acc-2::former']);
});

test('a look asks nothing for an account that is signed out or failing', () => {
  const account = { ...accounts[0]!, status: 'ok' };
  const call = vi.fn(() => Promise.resolve({ models: [], probedAt: 1 }));
  const client = { call, state: 'connecting' };
  const cache = new Models({ client, store: { providers, accounts: [account], accountOf: () => account } } as unknown as StoreContext);
  cache.confirmed.add('claude::acc-1');
  cache.lookModels('claude', 'acc-1');
  expect(call).not.toHaveBeenCalled();
  client.state = 'ready';
  cache.lookModels('claude', 'acc-1');
  expect(call).toHaveBeenCalledTimes(1);
  for (const status of ['unauthenticated', 'error']) {
    account.status = status;
    cache.lookModels('claude', 'acc-1');
  }
  expect(call).toHaveBeenCalledTimes(1);
});

test.each([
  ['the copy', (cache: Models, key: string, list: ModelInfo[]) => cache.showKept(key, list)],
  // A restart of the machine forgets every scale but the session's own: the plain cache still held them.
  ['the plain cache', (cache: Models, key: string, list: ModelInfo[]) => { cache.probedModels = { [key]: list }; }],
])('the scale %s showed stays on an agent whose general list names none, until that model\'s own read answers', async (_source, show) => {
  const opencode = { id: 'opencode', name: 'OpenCode', protocol: 'acp', models: [] };
  const account = { id: 'acc-o', providerId: 'opencode', label: 'Main', status: 'ok' };
  const key = 'opencode::acc-o';
  const scale = { levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }], default: 'high' };
  let answer: (value: unknown) => void = () => undefined;
  const call = vi.fn((_method: string, params: { model?: string }) => params.model
    ? new Promise(resolve => { answer = resolve; })
    : Promise.resolve({ models: [{ id: 'm', name: 'M' }], probedAt: 1 }));
  const store = { providers: [opencode], accounts: [account], accountOf: () => account,
    modelsOf: (provider: string, id: string) => cache.modelsOf(provider, id), probeModels: (provider: string, id: string) => cache.probeModels(provider, id) };
  const cache: Models = new Models({ client: { state: 'ready', call }, connection, store } as unknown as StoreContext);
  show(cache, key, [{ id: 'm', name: 'M', effort: scale }]);
  const effort = cache.probeModelEffort('opencode', 'acc-o', 'm');
  await vi.waitFor(() => expect(call).toHaveBeenCalledWith('providers.probe', expect.objectContaining({ model: 'm' })));
  // The general list came without it: the chip keeps the copy's scale while the model's own read runs.
  expect(cache.modelsOf('opencode', 'acc-o')[0]?.effort).toEqual(scale);
  answer({ models: [{ id: 'm', name: 'M', effort: { levels: [{ id: 'max', label: 'Max' }] } }], probedAt: 2 });
  await effort;
  expect(cache.modelsOf('opencode', 'acc-o')[0]?.effort?.levels.map(level => level.id)).toEqual(['max']);
});

test('a model named like an object\'s own property is lent no scale it never showed', () => {
  const opencode = { id: 'opencode', name: 'OpenCode', protocol: 'acp', models: [] };
  const scale = { levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }], default: 'high' };
  const key = 'opencode::acc-o';
  const cache = models({ providers: [opencode], modelsOf: (provider: string, id: string) => cache.modelsOf(provider, id) });
  cache.probedModels = { [key]: [{ id: 'm', name: 'M', effort: scale }, { id: 'constructor', name: 'C' }, { id: '__proto__', name: 'P' }] };
  const general = [{ id: 'm', name: 'M' }, { id: 'constructor', name: 'C' }, { id: '__proto__', name: 'P' }];
  cache.takeProbed(key, general);
  cache.takeProbed(key, general);
  expect(cache.modelsOf('opencode', 'acc-o').map(row => [row.id, row.effort])).toEqual([['m', scale], ['constructor', undefined], ['__proto__', undefined]]);
});

test('a purge of the copy takes off the scales the copy lent, not one an answer of the machine named', () => {
  const opencode = { id: 'opencode', name: 'OpenCode', protocol: 'acp', models: [] };
  const scale = { levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }], default: 'high' };
  const key = 'opencode::acc-o';
  const cache = models({ providers: [opencode], modelsOf: (provider: string, id: string) => cache.modelsOf(provider, id) });
  const general = [{ id: 'a', name: 'A' }, { id: 'b', name: 'B' }];
  cache.showKept(key, [{ id: 'a', name: 'A', effort: scale }, { id: 'b', name: 'B' }]);
  cache.takeProbed(key, general);
  // The model's own read of b names its scale; a forced reread of the general list then names none.
  cache.takeProbed(key, [{ id: 'a', name: 'A' }, { id: 'b', name: 'B', effort: scale }], 'b');
  cache.takeProbed(key, general);
  expect(cache.modelsOf('opencode', 'acc-o').map(row => [row.id, row.effort])).toEqual([['a', scale], ['b', scale]]);
  cache.dropKept(key);
  expect(cache.modelsOf('opencode', 'acc-o').map(row => [row.id, row.effort])).toEqual([['a', undefined], ['b', scale]]);
});

test('a write the last machine held for its read-back never lands once the store moved to another', () => {
  const cache = models();
  const live = (cache as unknown as { ctx: { store: { endpointUrl: string } } }).ctx.store;
  cache.takeProbed('claude::acc-1', [{ id: 'opus', name: 'Opus' }]);
  cache.saveModels();
  // The store detaches before that machine's lists came in, and attaches to another, which reads its own cache back.
  cache.flushModels();
  live.endpointUrl = 'ws://127.0.0.1:2';
  cache.resetProbed(false);
  cache.restoreModels();
  vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
  expect(Object.keys(localStorage).filter(name => name.includes('127.0.0.1:1'))).toEqual([]);
});

describe('a restore of the plain models cache', () => {
  const opencode = { id: 'opencode', name: 'OpenCode', protocol: 'acp', models: [] };
  const scale = { levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }], default: 'high' };
  const key = 'opencode::acc-o', other = 'opencode::acc-p';
  const acp = () => {
    const cache: Models = models({ providers: [opencode], modelsOf: (provider: string, id: string) => cache.modelsOf(provider, id) });
    return cache;
  };
  const stored = () => (JSON.parse(localStorage.getItem(Object.keys(localStorage).find(name => name.startsWith('boite.models.v1'))!)!) as { models: Record<string, { id: string; effort?: unknown }[]> }).models;
  const cacheOf = (lists: Record<string, ModelInfo[]>) => {
    const writer = acp();
    writer.restoreModels();
    writer.probedModels = lists;
    writer.saveModels();
    writer.flushModels();
  };

  test('lands on disk with the write held for this session, the lists of accounts not read yet included', () => {
    cacheOf({ [other]: [{ id: 'p', name: 'P' }] });
    const reader = acp();
    reader.probedModels = { [key]: [{ id: 'm', name: 'M' }] };
    reader.saveModels();
    reader.restoreModels();
    // No second write a second later: the disk holds both lists at once.
    expect(Object.keys(stored()).sort()).toEqual([other, key].sort());
  });

  test('is not written over before the connection read it back: an answer, then the page leaving, keeps the other lists', () => {
    cacheOf({ [other]: [{ id: 'p', name: 'P' }] });
    const reader = acp();
    // The copy is purged and the machine's account list still on its way: an answer of the machine comes first.
    reader.takeProbed(key, [{ id: 'm', name: 'M' }]);
    reader.saveModels();
    window.dispatchEvent(new Event('pagehide'));
    vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
    expect(stored()).toEqual({ [other]: [{ id: 'p', name: 'P' }] });
    // Once read back, the write holds both.
    reader.restoreModels();
    expect(Object.keys(stored()).sort()).toEqual([other, key].sort());
  });

  test('a write asked while a reload has not brought both lists goes out under the ones it brings', () => {
    const reader = acp();
    const live = (reader as unknown as { ctx: { store: { accounts: unknown[] } } }).ctx.store;
    reader.restoreModels();
    // The link came back: a catalog answers before accounts.list, which says an account was renamed meanwhile.
    listed = false;
    reader.takeProbed(key, [{ id: 'm', name: 'M' }]);
    reader.saveModels();
    vi.advanceTimersByTime(MODEL_CACHE_WRITE_MS);
    live.accounts = accounts.map(account => ({ ...account, label: 'Renamed' }));
    listed = true;
    reader.restoreModels();
    const next: Models = models({ providers: [opencode], accounts: live.accounts, modelsOf: (provider: string, id: string) => next.modelsOf(provider, id) });
    next.restoreModels();
    expect(next.probedModels[key]).toEqual([{ id: 'm', name: 'M' }]);
  });

  test.each([['the cache holds the other accounts', true], ['no cache yet', false]])('a write asked before the client sent its lists goes out under them: %s', (_case, cached) => {
    if (cached) cacheOf({ [other]: [{ id: 'p', name: 'P' }] });
    const reader: Models = models({ providers: [opencode], accounts: [], modelsOf: (provider: string, id: string) => reader.modelsOf(provider, id) });
    const live = (reader as unknown as { ctx: { store: { accounts: unknown[] } } }).ctx.store;
    // An answer comes while the machine's accounts are not all in yet; then they are, and the cache is read back.
    listed = false;
    reader.takeProbed(key, [{ id: 'm', name: 'M' }]);
    reader.saveModels();
    live.accounts = accounts;
    listed = true;
    reader.restoreModels();
    const next = acp();
    next.restoreModels();
    if (cached) expect(next.probedModels[other]).toEqual([{ id: 'p', name: 'P' }]);
    expect(next.probedModels[key]).toEqual([{ id: 'm', name: 'M' }]);
  });

  test('keeps on disk the list of the account the copy still shows, and shows it once the copy is purged', () => {
    cacheOf({ [key]: [{ id: 'm', name: 'M', effort: scale }], [other]: [{ id: 'p', name: 'P' }] });
    const reader = acp();
    reader.showKept(key, [{ id: 'k', name: 'K' }]);
    reader.probedModels = { ...reader.probedModels, [other]: [{ id: 'p', name: 'P2' }] };
    reader.saveModels();
    reader.restoreModels();
    expect(stored()[key]).toEqual([{ id: 'm', name: 'M', effort: scale }]);
    expect(stored()[other]).toEqual([{ id: 'p', name: 'P2' }]);
    // The machine has not answered that account yet: the purge leaves the cache's list, scale included, on screen.
    reader.dropKept(key);
    expect(reader.modelsOf('opencode', 'acc-o')).toEqual([{ id: 'm', name: 'M', effort: scale }]);
  });

  test('makes a scale the copy lent before it the machine\'s when the cache names it: written, and kept by a purge', () => {
    cacheOf({ [key]: [{ id: 'm', name: 'M', effort: scale }] });
    const reader = acp();
    reader.showKept(key, [{ id: 'm', name: 'M', effort: scale }]);
    // The machine's general list answers before the restore and names no scale.
    reader.takeProbed(key, [{ id: 'm', name: 'M' }]);
    reader.saveModels();
    reader.restoreModels();
    expect(stored()[key]).toEqual([{ id: 'm', name: 'M', effort: scale }]);
    reader.dropKept(key);
    expect(reader.modelsOf('opencode', 'acc-o')[0]?.effort).toEqual(scale);
  });

  test('brings back no catalog the machine dropped before it, on this launch or the next, and keeps the others', () => {
    const codex = 'codex::acc-c';
    cacheOf({ [key]: [{ id: 'm', name: 'M' }], [codex]: [{ id: 'c', name: 'C' }] });
    const reader = acp();
    // The drop finds nothing probed in this session: no write of its own waits.
    reader.dropProviderProbes(['opencode']);
    reader.restoreModels();
    expect(reader.probedModels[key]).toBeUndefined();
    expect(reader.probedModels[codex]).toEqual([{ id: 'c', name: 'C' }]);
    const next = acp();
    next.restoreModels();
    expect(next.probedModels[key]).toBeUndefined();
    expect(next.probedModels[codex]).toEqual([{ id: 'c', name: 'C' }]);
  });
});

test('model discovery waits for the machine to answer: drawn from the saved copy before hello, it asks nothing', async () => {
  const account = { ...accounts[0]!, status: 'ok' };
  const call = vi.fn(() => Promise.resolve({ models: [{ id: 'm', name: 'M' }], probedAt: 1 }));
  const client = { state: 'connecting', call };
  const store = { providers, accounts: [account], accountOf: () => account, modelsOf: () => [], probeModels: (provider: string, id: string) => cache.probeModels(provider, id) };
  const cache: Models = new Models({ client, connection, store } as unknown as StoreContext);
  const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
  await cache.probeModels('claude', 'acc-1');
  await cache.probeModelEffort('claude', 'acc-1', 'm');
  expect(call).not.toHaveBeenCalled();
  expect(warn).not.toHaveBeenCalled();
  // Once it answers, the next look asks.
  client.state = 'ready';
  await cache.probeModels('claude', 'acc-1');
  expect(call).toHaveBeenCalledTimes(1);
});
