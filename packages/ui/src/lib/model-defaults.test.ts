import { beforeEach, expect, vi } from 'vitest';
import { test } from '../test/fake-client';
import type { ModelInfo } from '@boite/contracts';
import { BUILT_IN_MODELS, INITIAL_MODEL_DEFAULTS, MODEL_DEFAULTS_KEY, readModelDefaults, resolveModelDefault, fallbackModelDefault, writeModelDefaults } from './model-defaults';

beforeEach(() => localStorage.clear());
const levels = ['low', 'medium', 'high'].map((id) => ({ id, label: id }));

test('a paired device discovers every available provider and the selected ACP model effort', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, principal: 'session' });
  try {
    expect(store.owner).toBe(false);
    for (const providerId of ['claude', 'codex', 'opencode', 'pi', 'grok', 'muse']) {
      const account = store.accountsOf(providerId)[0]!;
      await store.probeModels(providerId, account.id);
      expect(store.probedModels[`${providerId}::${account.id}`]?.length).toBeGreaterThan(0);
    }
    const models = [{ id: 'vendor/native-model', name: 'Native model' }];
    store.probedModels = { ...store.probedModels, 'opencode::a-opencode': models };
    const original = client.call.bind(client);
    const calls = vi.spyOn(client, 'call').mockImplementation((method, params) => {
      if (method === 'providers.probe') return Promise.resolve({ models: [{ ...models[0], effort: { levels, default: 'high' } }], probedAt: Date.now() }) as never;
      return original(method, params);
    });
    await store.probeModelEffort('opencode', 'a-opencode', models[0]!.id);
    expect(calls).toHaveBeenCalledWith('providers.probe', { providerId: 'opencode', accountId: 'a-opencode', model: models[0]!.id });
    expect(store.modelsOf('opencode', 'a-opencode')[0]?.effort?.default).toBe('high');
  } finally { vi.restoreAllMocks(); }
});

test("an agent's new list that drops a model's effort scale asks for that scale again", async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  try {
    const model: ModelInfo = { id: 'vendor/native-model', name: 'Native model' };
    const original = client.call.bind(client);
    const asked: unknown[] = [];
    vi.spyOn(client, 'call').mockImplementation((method, params) => {
      if (method !== 'providers.probe') return original(method, params);
      // OpenCode lists no scale until a session is on the model.
      if ((params as { model?: string }).model === undefined) return Promise.resolve({ models: [model], probedAt: Date.now() }) as never;
      asked.push(params);
      return Promise.resolve({ models: [{ ...model, effort: { levels, default: 'high' } }], probedAt: Date.now() }) as never;
    });
    const scale = () => store.modelsOf('opencode', 'a-opencode').find(row => row.id === model.id)?.effort?.default;
    await store.probeModels('opencode', 'a-opencode', true);
    await store.probeModelEffort('opencode', 'a-opencode', model.id);
    expect(scale()).toBe('high');
    // Asked once per model while the list keeps its scale.
    await store.probeModelEffort('opencode', 'a-opencode', model.id);
    expect(asked).toHaveLength(1);
    // The agent was updated outside Boite: its new list names no scale for that model yet.
    await store.probeModels('opencode', 'a-opencode', true);
    // The chip keeps the scale it showed until the model's own read answers; the machine's list holds none.
    expect(scale()).toBe('high');
    expect(store.probedModels['opencode::a-opencode']?.find(row => row.id === model.id)?.effort).toBeUndefined();
    await store.probeModelEffort('opencode', 'a-opencode', model.id);
    expect(asked).toHaveLength(2);
    expect(scale()).toBe('high');
  } finally { vi.restoreAllMocks(); }
});

test('Claude never offers descriptor placeholders before discovery or after a failed read', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const provider = store.providerOf('claude')!;
  const account = store.accountsOf('claude')[0]!;
  provider.models = [{ id: 'placeholder', name: 'Placeholder model' }];
  const calls = vi.spyOn(client, 'call').mockRejectedValue(new Error('agent offline'));
  const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
  try {
    expect(store.modelsOf('claude', account.id)).toEqual([]);
    await store.probeModels('claude', account.id);
    expect(store.modelsOf('claude', account.id)).toEqual([]);
    expect(store.isProbing('claude', account.id)).toBe(false);
  } finally { calls.mockRestore(); warn.mockRestore(); }
});

test('an old default alias uses the configured target without changing an explicit model', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  const account = store.accountsOf('codex')[0]!;
  const alias = { providerId: 'codex', accountId: account.id, model: 'default', effort: null, permissionMode: 'default' as const };
  expect(store.composerChoice(alias)).toMatchObject({ model: 'gpt-6.3-astra', effort: 'medium' });
  const explicit = { ...alias, model: 'codex-demo', effort: 'low' };
  expect(store.composerChoice(explicit)).toEqual(explicit);
  store.setModelDefault('codex', account.id, 'default', null);
  expect(store.modelDefaults.codex).toBeUndefined();
});

test('sending on an old alias saves the named preset before starting the turn', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const account = store.accountsOf('codex')[0]!;
  await store.probeModels('codex', account.id);
  store.setModelDefault('codex', account.id, 'codex-demo', 'high');
  const thread = await store.createThread({ projectId: store.projects[0]!.id, providerId: 'codex', accountId: account.id,
    model: 'default', permissionMode: 'default' });
  expect(thread).toBeTruthy();
  const call = vi.spyOn(client, 'call');
  expect(await store.send('Use the named model', thread!.id)).toBe(true);
  const names = call.mock.calls.map(([name]) => name);
  expect(names.indexOf('threads.update')).toBeLessThan(names.indexOf('turns.start'));
  expect(store.openThread).toMatchObject({ model: 'codex-demo', effort: 'high' });
  expect(store.openThread!.turns.at(-1)?.execution).toMatchObject({ model: 'codex-demo', effort: 'high' });
});

test("sending to a mochi on the alias keeps its settings' route, and the core refuses a pick outside them", async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const account = store.accountsOf('codex')[0]!;
  await store.probeModels('codex', account.id);
  store.setModelDefault('codex', account.id, 'codex-demo', 'high');
  const agent = await client.call('agents.profile.save', { value: { name: 'Standardiste', domain: '', instructions: '', avatar: '', status: 'active', projectIds: [],
    selection: { providerId: 'codex', accountId: account.id, model: 'default', effort: null, permissionMode: 'default' } } });
  const { threadId } = await client.call('agents.open', { agentId: agent.id });
  await store.open(threadId);
  const call = vi.spyOn(client, 'call');
  expect(await store.send('j\'autorise', threadId)).toBe(true);
  // Before: the send moved the thread to the user's named default, which the mochi does not allow, and every turn failed.
  expect(call.mock.calls.map(([name]) => name)).not.toContain('threads.update');
  await vi.waitFor(() => expect(store.openThread!.turns.at(-1)?.execution).toMatchObject({ model: 'default' }));
  await expect(client.call('threads.update', { threadId, model: 'codex-demo' }))
    .rejects.toMatchObject({ message: expect.stringContaining('Standardiste runs only on the models its settings allow') });
});

test.each(Object.entries(INITIAL_MODEL_DEFAULTS))('resolves the requested %s default after the account offers it', (provider, choice) => {
  // The account's own scale: DeepSeek Harness defaults to Max, which the shared fixture does not list.
  const offered = BUILT_IN_MODELS[provider]?.effort?.levels ?? levels;
  const models: ModelInfo[] = [{ id: 'default', name: 'Default', default: true },
    { id: choice.model, name: choice.model, effort: { levels: offered, default: 'low' } }];
  expect(resolveModelDefault(provider, models, {})).toEqual(choice);
  expect(resolveModelDefault(provider, models.slice(0, 1), {})).toEqual({ model: 'default', effort: null });
});

test('persists an override and drops an effort the account no longer offers', () => {
  writeModelDefaults({ codex: { model: 'custom', effort: 'high' } });
  const models: ModelInfo[] = [{ id: 'custom', name: 'Custom', effort: { levels: levels.slice(0, 2), default: 'medium' } }];
  expect(resolveModelDefault('codex', models, readModelDefaults())).toEqual({ model: 'custom', effort: 'medium' });
  localStorage.setItem(MODEL_DEFAULTS_KEY, '{');
  expect(readModelDefaults()).toEqual({});
  localStorage.setItem(MODEL_DEFAULTS_KEY, JSON.stringify({ codex: { model: 'default', effort: null } }));
  expect(readModelDefaults()).toEqual({});
});

test('an old leveled default keeps its alias effort until the user overrides it', () => {
  const models: ModelInfo[] = [{ id: 'gemini-4-neon', name: 'Gemini 4 Neon',
    aliases: [{ id: 'gemini-4-neon-low', effort: 'low' }], effort: { levels, default: 'medium' } }];
  const preferred = { model: 'gemini-4-neon-low', effort: null };
  expect(resolveModelDefault('antigravity', models, { antigravity: preferred })).toEqual({ model: 'gemini-4-neon', effort: 'low' });
  expect(resolveModelDefault('antigravity', models, { antigravity: { ...preferred, effort: 'high' } })).toEqual({ model: 'gemini-4-neon', effort: 'high' });
  expect(resolveModelDefault('antigravity', models, { antigravity: { ...preferred, effort: 'removed' } })).toEqual({ model: 'gemini-4-neon', effort: 'low' });
});

test('a configured default survives reconnect and wins over the previous thread model', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  const provider = store.providerOf('claude')!;
  const account = store.accountsOf('claude')[0]!;
  await store.probeModels('claude', account.id);
  const models = store.modelsOf('claude', account.id);
  const preferred = models.find((model) => model.id === 'claude-opus-5-5')!;
  expect(preferred).toBeTruthy();
  store.remember({ providerId: provider.id, accountId: account.id, model: models[0]!.id, effort: null, permissionMode: 'plan' });
  store.setModelDefault(provider.id, account.id, preferred.id, 'medium');
  store.startDraft(store.projects[0]!.id);
  expect(store.defaultChoice()).toMatchObject({ model: preferred.id, effort: 'medium', permissionMode: 'plan' });
  store.detach();
  const { store: next } = await ready({ delayMs: 0 });
  expect(next.defaultChoice()).toMatchObject({ model: preferred.id, effort: 'medium' });
});

test('the first ACP draft probes its default model scale and preserves a later explicit selection', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const provider = store.providerOf('claude')!;
  provider.protocol = 'acp';
  provider.models = [{ id: 'default', name: 'Default', default: true }];
  const account = store.accountsOf(provider.id)[0]!;
  store.prefs.providerId = provider.id;
  store.prefs.accountId = account.id;
  store.startDraft();
  expect(store.defaultChoice()).toMatchObject({ model: 'claude-opus-5-5', effort: 'high' });
  // Before the catalog is read, the built-in default already offers its reasoning levels.
  expect(store.modelOf(store.defaultChoice())).toMatchObject({ name: 'Opus 5.5', effort: { default: 'high' } });
  expect(store.modelOf(store.defaultChoice())?.effort?.levels.map((level) => level.id)).toContain('max');
  expect(store.modelsOf(provider.id, account.id).map((model) => model.id)).toEqual(['default']);
  const call = vi.spyOn(client, 'call').mockResolvedValue({ models: [
    { id: 'claude-opus-5-5', name: 'Opus 5.5', effort: { levels, default: 'low' } }
  ] } as never);
  // Changing permissions must not skip the first model probe.
  store.remember({ ...store.defaultChoice()!, permissionMode: 'bypassPermissions' });
  const prepared = await store.prepareDraftChoice(store.defaultChoice()!);
  expect(call).toHaveBeenCalledWith('providers.probe', { providerId: provider.id, accountId: account.id, model: 'claude-opus-5-5' });
  expect(prepared).toMatchObject({ model: 'claude-opus-5-5', effort: 'high' });
  const explicit = { ...prepared!, effort: 'low' };
  store.remember(explicit);
  expect(await store.prepareDraftChoice(explicit)).toEqual(explicit);
  expect(store.defaultChoice()).toEqual(explicit);
  store.startDraft();
  store.modelDefaults = { claude: { model: 'unavailable-model', effort: 'high' } };
  expect(await store.prepareDraftChoice(store.defaultChoice()!)).toBeNull();
  expect(store.error).toContain('unavailable-model');
  call.mockRestore();
});

test('a cached remote model waits for the restarted core catalog before creating its thread', async ({ ready }) => {
  // A restart keeps the core's identity: another core behind the address would not read this catalog.
  const { store: first } = await ready({ delayMs: 0, coreId: 'core-restarted' });
  const accountId = first.accountsOf('codex')[0]!.id;
  await first.probeModels('codex', accountId);
  const choice = { providerId: 'codex', accountId, model: 'codex-demo', effort: 'high', speed: 'fast', permissionMode: 'plan' as const };
  first.remember(choice);
  first.detach();

  // The browser retains its catalog while a restarted remote core has none.
  const { store, client } = await ready({ delayMs: 0, coreId: 'core-restarted' });
  expect(store.modelsOf('codex', accountId).some(model => model.id === choice.model)).toBe(true);
  store.startDraft(store.projects[0]!.id);
  store.remember(choice);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  const original = client.call.bind(client);
  const calls = vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'providers.probe') await gate;
    return original(method, params);
  });
  try {
    const submitted = store.submit('Create without opening the picker', choice);
    expect(calls).toHaveBeenCalledWith('providers.probe', { providerId: 'codex', accountId });
    expect(calls.mock.calls.some(([method]) => method === 'threads.create')).toBe(false);
    release();
    expect(await submitted).toBe(true);
    expect(store.error).toBeNull();
    expect(store.openThread).toMatchObject(choice);
    expect(store.openThread!.turns.at(-1)?.execution).toMatchObject(choice);
  } finally {
    release();
  }
});

test('a failed catalog read preserves the draft and its cached selection', async ({ ready }) => {
  // The catalog comes from browser storage, so the core is asked before the thread is made.
  const { store: first } = await ready({ delayMs: 0, coreId: 'core-restarted' });
  const accountId = first.accountsOf('codex')[0]!.id;
  await first.probeModels('codex', accountId);
  first.detach();
  const { store, client } = await ready({ delayMs: 0, coreId: 'core-restarted' });
  const choice = { providerId: 'codex', accountId, model: 'codex-demo', effort: 'high', permissionMode: 'default' as const };
  store.startDraft(store.projects[0]!.id);
  store.remember(choice);
  const draft = store.draft;
  const original = client.call.bind(client);
  const calls = vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'providers.probe') throw new Error('remote catalog unavailable');
    return original(method, params);
  });
  expect(await store.submit('Keep this draft', choice)).toBe(false);
  expect(store.error).toBe('remote catalog unavailable');
  expect(store.draft).toBe(draft);
  expect(store.draftChoice).toEqual(choice);
  expect(calls.mock.calls.some(([method]) => method === 'threads.create' || method === 'turns.start')).toBe(false);
  expect(store.modelsOf('codex', accountId).some(model => model.id === choice.model)).toBe(true);
});

test('an ACP effort probe that fails still keeps a model the catalog already lists', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const provider = store.providerOf('claude')!;
  provider.protocol = 'acp';
  provider.models = [{ id: 'claude-opus-5', name: 'Opus 5' }];
  const account = store.accountsOf(provider.id)[0]!;
  const choice = { providerId: provider.id, accountId: account.id, model: 'claude-opus-5', effort: 'high' as const, permissionMode: 'default' as const };
  vi.spyOn(client, 'call').mockRejectedValue(new Error('effort scale unavailable'));
  expect(await store.prepareDraftChoice(choice)).toEqual(choice);
  expect(store.error).toBeNull();
});

test('a built-in default the account no longer lists moves to its later revision instead of refusing the send', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const provider = store.providerOf('claude')!;
  const account = store.accountsOf('claude')[0]!;
  const catalog: ModelInfo[] = [
    { id: 'claude-fable-5-1', name: 'Fable 5.1', effort: { levels, default: 'low' } },
    { id: 'claude-opus-5-5-20261101', name: 'Opus 5.5', effort: { levels, default: 'low' } }
  ];
  const stale = { providerId: provider.id, accountId: account.id, model: 'claude-opus-5-5', effort: 'high', speed: 'fast', permissionMode: 'default' as const };
  const call = vi.spyOn(client, 'call').mockResolvedValue({ models: catalog } as never);
  expect(await store.prepareDraftChoice(stale)).toEqual({ ...stale, model: 'claude-opus-5-5-20261101', speed: null });
  expect(store.error).toBeNull();
  // The catalog is read: the composer and Settings open on the same model.
  expect(store.defaultModelOf(provider, account.id)).toBe('claude-opus-5-5-20261101');
  expect(store.defaultEffortOf(provider.id, account.id, 'claude-opus-5-5-20261101')).toBe('high');
  // A draft that remembered the built-in before discovery shows what the send uses.
  store.startDraft();
  store.remember(stale);
  expect(store.draftChoice?.model).toBe('claude-opus-5-5');
  expect(store.defaultChoice()).toMatchObject({ model: 'claude-opus-5-5-20261101', effort: 'high', speed: null });
  expect(fallbackModelDefault('claude', catalog.slice(0, 1))).toEqual({ model: 'claude-fable-5-1', effort: 'high' });
  expect(fallbackModelDefault('claude', [{ id: 'default', name: 'Default', default: true }])).toBeNull();
  // A default the user configured is still refused, never replaced.
  store.modelDefaults = { claude: { model: 'claude-opus-5-5', effort: 'high' } };
  expect(await store.prepareDraftChoice(stale)).toBeNull();
  expect(store.error).toContain('claude-opus-5-5');
  call.mockRestore();
});

test('a default saved under a vendor route opens on the model the catalog lists in its place, with its effort', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const provider = store.providerOf('claude')!;
  const account = store.accountsOf('claude')[0]!;
  const catalog: ModelInfo[] = [
    { id: 'claude-opus-5-5', name: 'Opus 5.5', effort: { levels: [...levels, { id: 'xhigh', label: 'xhigh' }], default: 'high' } },
    { id: 'antigravity/claude-opus-5-5', name: 'Opus 5.5 (Antigravity)' }
  ];
  const call = vi.spyOn(client, 'call').mockResolvedValue({ models: catalog } as never);
  await store.probeModels('claude', account.id);
  // Saved while the core still listed the gateway's route beside the native model.
  store.modelDefaults = { claude: { model: 'claude/claude-opus-5-5', effort: 'xhigh' } };
  expect(store.defaultModelOf(provider, account.id)).toBe('claude-opus-5-5');
  expect(store.defaultEffortOf(provider.id, account.id, 'claude-opus-5-5')).toBe('xhigh');
  store.startDraft(store.projects[0]!.id);
  expect(store.defaultChoice()).toMatchObject({ model: 'claude-opus-5-5', effort: 'xhigh' });
  // A draft that kept the route id shows the model with its efforts and sends on the listed id.
  const saved = { providerId: provider.id, accountId: account.id, model: 'claude/claude-opus-5-5', effort: 'xhigh', speed: null, permissionMode: 'default' as const };
  expect(store.modelOf(saved)?.effort?.levels.map(level => level.id)).toContain('xhigh');
  expect(await store.prepareDraftChoice(saved)).toEqual({ ...saved, model: 'claude-opus-5-5' });
  expect(store.error).toBeNull();
  call.mockRestore();
});

test('a draft on a model the core already listed is created without reading the catalog again', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const accountId = store.accountsOf('codex')[0]!.id;
  await store.probeModels('codex', accountId);
  const choice = { providerId: 'codex', accountId, model: 'codex-demo', effort: 'high', speed: null, permissionMode: 'default' as const };
  const calls = vi.spyOn(client, 'call');
  // A refresh still reading behind the send must not hold it.
  expect(await store.prepareDraftChoice(choice)).toEqual(choice);
  expect(calls.mock.calls.some(([method]) => method === 'providers.probe')).toBe(false);
});

test('a new prompt never opens on an obsolete provider while its replacement can run', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  // The core lists OpenCode before OpenCode 2; both are signed in and nothing is remembered.
  store.providers = ['opencode', 'opencode-v2'].map((id) => store.providerOf(id)!);
  store.prefs.providerId = null;
  expect(store.accountsOf('opencode-v2').length).toBeGreaterThan(0);
  expect(store.defaultChoice()?.providerId).toBe('opencode-v2');
});

test("another agent's lists dropped while a draft's first send checks its model leave that check standing", async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const provider = store.providerOf('opencode')!;
  const account = store.accountsOf(provider.id)[0]!;
  store.prefs.providerId = provider.id;
  store.prefs.accountId = account.id;
  store.startDraft();
  const choice = { ...store.defaultChoice()!, effort: null };
  expect(choice.model).toBeTruthy();
  let answer!: () => void;
  const answered = { promise: new Promise<void>((resolve) => { answer = resolve; }), resolve: () => answer() };
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'providers.probe' && (params as { providerId: string }).providerId === provider.id) {
      await answered.promise;
      return { models: [{ id: choice.model!, name: 'Listed', default: true }], probedAt: Date.now() } as never;
    }
    return original(method, params as never) as never;
  });
  const prepared = store.prepareDraftChoice(choice);
  // Claude switched off meanwhile: the core drops Claude's lists only.
  await client.call('providers.setEnabled', { providerId: 'claude', enabled: false });
  answered.resolve();
  expect(await prepared).toMatchObject({ providerId: provider.id, model: choice.model });
  expect(store.error).toBeNull();
});

test('a picker opened after the core dropped its lists asks again instead of joining the read the drop outdated', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const provider = store.providerOf('opencode')!;
  const account = store.accountsOf(provider.id)[0]!;
  const listed: ModelInfo[] = [{ id: 'vendor/new-release', name: 'New release', default: true }];
  let refuse!: () => void;
  const outdated = new Promise<void>((resolve) => { refuse = resolve; });
  const original = client.call.bind(client);
  let reads = 0;
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method !== 'providers.probe' || (params as { providerId: string }).providerId !== provider.id) return original(method, params as never) as never;
    // The first read began under the old release: the core refuses it once the update dropped its lists.
    if (++reads === 1) {
      await outdated;
      throw new Error('the provider or account changed during discovery; refresh models');
    }
    return { models: listed, probedAt: Date.now() } as never;
  });
  const first = store.probeModels(provider.id, account.id, true);
  await vi.waitFor(() => expect(reads).toBe(1));
  // Switched off and on again: the core drops OpenCode's lists, as an update from Boite does.
  let drops = 0;
  client.on('providers.catalogsDropped', ({ providerIds }) => { if (providerIds.includes(provider.id)) drops++; });
  await client.call('providers.setEnabled', { providerId: provider.id, enabled: false });
  await client.call('providers.setEnabled', { providerId: provider.id, enabled: true });
  await vi.waitFor(() => expect(drops).toBe(2));
  const reopened = store.probeModels(provider.id, account.id, false, { look: true });
  refuse();
  await Promise.all([first, reopened]);
  expect(reads).toBe(2);
  expect(store.modelsOf(provider.id, account.id).map((model) => model.id)).toEqual([listed[0]!.id]);
  expect(store.error).toBeNull();
});

test('a core that drops no lists by name has every list dropped when its providers change', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const provider = store.providerOf('opencode')!;
  const account = store.accountsOf(provider.id)[0]!;
  await store.probeModels(provider.id, account.id, true);
  expect(store.probedModels[`${provider.id}::${account.id}`]).toBeDefined();
  // A newer core names the lists it drops: the list stands across an announcement that drops none.
  client.announceProvidersOnly();
  await vi.waitFor(() => expect(store.providers.length).toBeGreaterThan(0));
  expect(store.probedModels[`${provider.id}::${account.id}`]).toBeDefined();
  // An older core announces no drop: the client drops every list, as it did with that core.
  store.core = { ...store.core!, features: { ...store.core!.features, catalogDrops: undefined } };
  client.announceProvidersOnly();
  await vi.waitFor(() => expect(store.probedModels[`${provider.id}::${account.id}`]).toBeUndefined());
});

test('a look takes the list the core answers, even when no event follows it', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const provider = store.providerOf('opencode')!;
  const account = store.accountsOf(provider.id)[0]!;
  await store.probeModels(provider.id, account.id, true);
  const listed: ModelInfo[] = [{ id: 'vendor/answered', name: 'Answered', default: true }];
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => method === 'providers.probe'
    ? { models: listed, probedAt: Date.now() } as never
    : original(method, params as never) as never);
  store.lookModels(provider.id, account.id);
  await vi.waitFor(() => expect(store.modelsOf(provider.id, account.id).map((model) => model.id)).toEqual(['vendor/answered']));
});

test('with the only ready agent turned off, a new prompt opens on nothing rather than on an account never signed in', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  // Echo was the agent in use; the one left is installed with an account nobody signed in to.
  store.providers = ['echo', 'claude'].map((id) => ({ ...store.providerOf(id)!, enabled: id !== 'echo' }));
  store.prefs.providerId = 'echo';
  store.accounts = store.accounts.map((account) => account.providerId === 'claude' ? { ...account, status: 'unauthenticated' } : account);
  expect(store.providerOn('echo')).toBe(false);
  expect(store.defaultChoice()).toBeNull();
  // Signed in, it is the one a new prompt opens on.
  store.accounts = store.accounts.map((account) => account.providerId === 'claude' ? { ...account, status: 'ok' } : account);
  expect(store.defaultChoice()?.providerId).toBe('claude');
});
