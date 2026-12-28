import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { ComponentProps } from 'svelte';
import type { Account, ModelInfo, ProviderSummary } from '@boite/contracts';
import { strings } from '../lib/strings';
import AccountSeats from './AccountSeats.svelte';
import App from '../App.svelte';
import { store } from '../lib/store.svelte';
import { closeTour } from '../lib/onboarding.svelte';
import { FIRST_MODELS } from '../lib/model-list';
import { FakeClient } from '../lib/fake-client';
import { phoneWidth } from '../test/phone-width';

/** jsdom gets no component CSS from Vite: compile a component's own, under the scope class `node` renders with,
 * so its computed sizes and positions are the component's and not jsdom's defaults. */
async function styleOf(node: Element, file: string): Promise<void> {
  const { compile } = await import('svelte/compiler');
  const { readFileSync } = await import('node:fs');
  // svelte.config.js encodes a scope in six characters starting with A to D.
  const scope = [...node.classList].find((name) => /^[A-D][A-Za-z0-9_-]{5}$/.test(name));
  if (!scope) throw new Error(`${file} renders no scope class on ${node.tagName}: ${node.className}`);
  const source = readFileSync(`${import.meta.dirname}/${file}`, 'utf8');
  const style = document.createElement('style');
  style.textContent = compile(source, { filename: file, cssHash: () => scope }).css?.code ?? '';
  document.head.append(style);
}

/** A provider with hundreds of models opens on its first rows; a query or the show-all row reaches the rest. */

let running: Record<string, unknown> | null = null;

afterEach(async () => {
  if (running) await unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  window.localStorage.clear();
  vi.restoreAllMocks();
});

// Stops at the app suite's deadline (src/test/app.ts): a whole app mount on a loaded CI runner can take more than 5 s.
async function waitFor(check: () => boolean): Promise<void> {
  const deadline = Date.now() + 8_000;
  while (Date.now() < deadline) {
    if (check()) return;
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  if (check()) return;
  throw new Error(`gave up waiting, body was:\n${document.body.textContent ?? ''}`);
}

function deferred(): { promise: Promise<void>; resolve: () => void } {
  let resolve!: () => void;
  const promise = new Promise<void>((done) => { resolve = done; });
  return { promise, resolve };
}

async function mountAt(open: 'landing' | 'recent', query = ''): Promise<FakeClient> {
  window.history.replaceState(null, '', `/?fake=1&open=${open}${query}`);
  const target = document.createElement('div');
  document.body.appendChild(target);
  store.booted = false;
  store.openThread = null;
  store.draft = null;
  store.composerStates = {};
  closeTour();
  running = mount(App, { target });
  await waitFor(() => store.booted && (open === 'landing' ? store.draft !== null : store.openThread !== null || store.draft !== null)
    && target.querySelector('[data-testid=composer-picker]') !== null
    && target.querySelector('[data-testid=sidebar], [data-testid=mobile-header]') !== null);
  return store.client as FakeClient;
}

function query<T extends Element = Element>(selector: string): T {
  const found = document.querySelector<T>(selector);
  if (!found) throw new Error(`missing ${selector}`);
  return found;
}

const rows = () => document.querySelectorAll('[data-testid=composer-picker-menu] [data-model]').length;
const showAll = () => document.querySelector<HTMLButtonElement>('[data-testid=picker-show-all]');

const shownClaude = { id: 'claude', name: 'Claude', available: true } as ProviderSummary;
const twoSeats: Account[] = [
  { id: 'work', providerId: 'claude', label: 'Work', identity: 'work@example.com', isolationDir: null, status: 'ok', createdAt: 0 },
  { id: 'personal', providerId: 'claude', label: 'Personal', identity: 'personal@example.com', isolationDir: '/accounts/personal', status: 'ok', createdAt: 0 }
];

function mountSeats(props: Partial<ComponentProps<typeof AccountSeats>>) {
  running = mount(AccountSeats, { target: document.body, props: { name: 'Claude', shown: shownClaude, seats: twoSeats, shownAccountId: 'work', choice: null, locked: false, onpick: () => {}, ...props } });
  flushSync();
}

function key(target: Element, name: string) {
  target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true }));
  flushSync();
}

const accountButton = () => document.querySelector<HTMLButtonElement>('[data-testid=picker-account]');
const accountItems = () => [...document.querySelectorAll<HTMLButtonElement>('[data-seat]')];

test('account rows never reveal the login email in their tooltip', async () => {
  const seats: Account[] = [
    { id: 'work', providerId: 'claude', label: 'Work', identity: 'work@example.com', isolationDir: '/accounts/work', status: 'ok', createdAt: 0 },
    { id: 'personal', providerId: 'claude', label: 'Personal', identity: 'personal@example.com', isolationDir: '/accounts/personal', status: 'unauthenticated', createdAt: 0 }
  ];
  mountSeats({ shown: null, seats });
  accountButton()!.click();
  await waitFor(() => accountItems().length === 2);
  expect(accountItems().map(item => item.title)).toEqual(['Work', 'Personal']);
  expect(accountItems().map(item => item.querySelector('.seat-name')?.textContent?.trim())).toEqual(['Work', 'Personal']);
  // A signed-out login says so in muted words beside its name.
  expect(accountItems().map(item => item.querySelector('.seat-note')?.textContent ?? null)).toEqual([null, strings.providerSettings.step['sign-in']]);
});

test('a signed-out account carries a Sign in button that goes to the sign-in path, and the arrows reach it', async () => {
  const seats: Account[] = [twoSeats[0]!, { ...twoSeats[1]!, status: 'unauthenticated' }];
  const signedIn: string[] = [];
  mountSeats({ seats, onsignin: (seat) => signedIn.push(seat.id) });
  accountButton()!.click();
  await waitFor(() => accountItems().length === 2);
  const signIn = document.querySelector<HTMLButtonElement>('[data-testid=picker-account-sign-in]')!;
  expect(signIn.textContent?.trim()).toBe(strings.accounts.login);
  // The signed-out row itself cannot be picked; its button is the next stop after the current account.
  expect(accountItems()[1]!.disabled).toBe(true);
  key(document.activeElement!, 'ArrowDown');
  expect(document.activeElement).toBe(signIn);
  signIn.click();
  flushSync();
  expect(signedIn).toEqual(['personal']);
  expect(accountItems()).toEqual([]);
});

test('without a sign-in path the signed-out row only says so', async () => {
  mountSeats({ seats: [twoSeats[0]!, { ...twoSeats[1]!, status: 'unauthenticated' }] });
  accountButton()!.click();
  await waitFor(() => accountItems().length === 2);
  expect(document.querySelector('[data-testid=picker-account-sign-in]')).toBeNull();
});

test('one account: the provider name is plain text, no button', () => {
  mountSeats({ seats: twoSeats.slice(0, 1) });
  expect(accountButton()).toBeNull();
  expect(document.querySelector('.provider-name')?.textContent).toBe('Claude');
});

test('two accounts: the dropdown on the name switches the account and walks by keys', async () => {
  const picked: string[] = [];
  mountSeats({ onpick: (seat) => picked.push(seat.id) });
  // The provider's own login goes unnamed; the button reads "Claude" and a chevron.
  expect(accountButton()!.textContent?.trim()).toBe('Claude');
  expect(accountButton()!.getAttribute('aria-expanded')).toBe('false');
  expect(accountItems()).toEqual([]);

  accountButton()!.click();
  await waitFor(() => accountItems().length === 2);
  // The current account carries the check and takes the focus.
  expect(accountItems().map(item => item.getAttribute('aria-checked'))).toEqual(['true', 'false']);
  expect(document.activeElement).toBe(accountItems()[0]);
  accountItems()[1]!.click();
  flushSync();
  expect(picked).toEqual(['personal']);
  expect(accountItems()).toEqual([]);
  expect(document.activeElement).toBe(accountButton());

  // Keys: the arrows walk the list and wrap, Escape closes it and hands the focus back.
  accountButton()!.click();
  await waitFor(() => accountItems().length === 2);
  key(document.activeElement!, 'ArrowDown');
  expect(document.activeElement).toBe(accountItems()[1]);
  key(document.activeElement!, 'ArrowDown');
  expect(document.activeElement).toBe(accountItems()[0]);
  key(document.activeElement!, 'Escape');
  expect(accountItems()).toEqual([]);
  expect(document.activeElement).toBe(accountButton());
});

test('another login than the provider own one is named on the line', () => {
  mountSeats({ shownAccountId: 'personal' });
  expect(document.querySelector('[data-testid=picker-account-name]')?.textContent).toBe('Personal');
  expect(accountButton()!.getAttribute('aria-label')).toBe(`Claude, Personal, ${strings.composer.switchAccount}`);
});

test('Escape from a model row restores focus to the picker trigger', async () => {
  await mountAt('recent');
  const trigger = document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!;
  trigger.click();
  const firstRow = () => document.querySelector<HTMLButtonElement>('[data-testid=composer-picker-menu] [data-row]:not(:disabled)');
  await waitFor(() => firstRow() !== null);
  firstRow()!.focus();
  key(firstRow()!, 'Escape');
  expect(document.activeElement).toBe(trigger);
});

test('reopening the picker within five minutes asks the core without forcing a read', async () => {
  const client = await mountAt('landing');
  const thread = await client.call('threads.create', {
    projectId: 'p-boite', providerId: 'claude', accountId: 'a-claude-main', model: 'claude-sonnet-5-5', title: 'Picker looks',
  });
  await waitFor(() => store.threads.some((entry) => entry.id === thread.id));
  await store.open(thread.id);
  await waitFor(() => store.openThread?.id === thread.id);
  const calls: unknown[] = [];
  const original = FakeClient.prototype.call;
  vi.spyOn(FakeClient.prototype, 'call').mockImplementation(async function (this: FakeClient, method, params) {
    if (method === 'providers.probe') calls.push(params);
    return original.call(this, method, params) as never;
  });
  const trigger = document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!;
  const firstRow = () => document.querySelector<HTMLButtonElement>('[data-testid=composer-picker-menu] [data-row]:not(:disabled)');
  trigger.click();
  await waitFor(() => firstRow() !== null && !store.isProbing('claude', 'a-claude-main'));
  key(firstRow()!, 'Escape');
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') === null);
  calls.length = 0;
  trigger.click();
  await waitFor(() => calls.length > 0);
  // The core answers from its cache and reads behind the answer only when the agent changed outside Boite.
  expect(calls).toEqual([{ providerId: 'claude', accountId: 'a-claude-main' }]);
});

test('the open picker reads an account once it is signed in elsewhere', async () => {
  const calls: { providerId: string; accountId: string }[] = [];
  const original = FakeClient.prototype.call;
  vi.spyOn(FakeClient.prototype, 'call').mockImplementation(async function (this: FakeClient, method, params) {
    if (method === 'providers.probe') calls.push(params as { providerId: string; accountId: string });
    return original.call(this, method, params) as never;
  });
  const client = await mountAt('landing');
  // Not signed in: the picker asks nothing of it.
  const [providerId, accountId] = ['claude', 'a-claude-side'];
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId, accountId, title: 'Picker over a sign-in' });
  await waitFor(() => store.threads.some((entry) => entry.id === thread.id));
  await store.open(thread.id);
  await waitFor(() => store.openThread?.id === thread.id);
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') !== null);
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(calls.filter((call) => call.accountId === accountId)).toEqual([]);
  // Signed in from another window while the picker stays open.
  await client.call('accounts.login', { accountId });
  await client.call('accounts.loginInput', { accountId, text: 'code' } as never);
  await waitFor(() => store.accountOf(accountId)?.status === 'ok');
  await waitFor(() => calls.some((call) => call.accountId === accountId));
});

test("the open picker's column asks again once its signed-out account is signed in, with the same account shown", async () => {
  const client = await mountAt('landing');
  const accountId = 'a-claude-side';
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'claude', accountId, title: 'Column over a sign-in' });
  await waitFor(() => store.threads.some((entry) => entry.id === thread.id));
  await store.open(thread.id);
  await waitFor(() => store.openThread?.id === thread.id);
  // What the column itself asks, apart from the composer's own check of its choice.
  const looks: string[] = [];
  const probe = store.probeModels.bind(store);
  vi.spyOn(store, 'probeModels').mockImplementation((providerId, account, refresh, options) => {
    if (options?.look) looks.push(account);
    return probe(providerId, account, refresh, options);
  });
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') !== null);
  await waitFor(() => looks.length === 1);
  await client.call('accounts.login', { accountId });
  await client.call('accounts.loginInput', { accountId, text: 'code' } as never);
  await waitFor(() => store.accountOf(accountId)?.status === 'ok');
  await waitFor(() => looks.length === 2);
  expect(looks).toEqual([accountId, accountId]);
});

test('opening the picker on the favorites asks the core about each of their agents it already listed', async () => {
  await mountAt('landing');
  await store.probeModels('claude', 'a-claude-main');
  const model = store.modelsOf('claude', 'a-claude-main')[0]!;
  vi.spyOn(store, 'favorites', 'get').mockReturnValue([
    { providerId: 'claude', accountId: 'a-claude-main', model, items: [] },
    { providerId: 'claude', accountId: 'a-claude-main', model, effort: model.effort?.levels[0]?.id, items: [] },
    // Never listed here: the look would start the agent.
    { providerId: 'codex', accountId: 'a-codex', model: { id: 'gpt-demo', name: 'GPT demo' }, items: [] },
  ]);
  const calls: unknown[] = [];
  const original = FakeClient.prototype.call;
  vi.spyOn(FakeClient.prototype, 'call').mockImplementation(async function (this: FakeClient, method, params) {
    if (method === 'providers.probe') calls.push(params);
    return original.call(this, method, params) as never;
  });
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelectorAll('[data-testid=favorite-model]').length >= 2);
  await waitFor(() => calls.length > 0);
  await new Promise((resolve) => setTimeout(resolve, 50));
  // The core answers from its cache and reads behind the answer only when the agent changed outside Boite.
  expect(calls).toEqual([{ providerId: 'claude', accountId: 'a-claude-main' }]);
});

test('switching off one agent leaves the lists the others read, so the favorites still ask the core about them', async () => {
  const client = await mountAt('landing');
  await store.probeModels('claude', 'a-claude-main');
  await store.probeModels('opencode', 'a-opencode');
  const claude = store.modelsOf('claude', 'a-claude-main')[0]!;
  const opencode = store.modelsOf('opencode', 'a-opencode')[0]!;
  vi.spyOn(store, 'favorites', 'get').mockReturnValue([
    { providerId: 'claude', accountId: 'a-claude-main', model: claude, items: [] },
    { providerId: 'opencode', accountId: 'a-opencode', model: opencode, items: [] },
  ]);
  // A third agent switched off: the core keeps the lists of the two others.
  await client.call('providers.setEnabled', { providerId: 'antigravity', enabled: false });
  await waitFor(() => store.providers.some((entry) => entry.id === 'antigravity' && entry.enabled === false));
  const calls: unknown[] = [];
  const original = FakeClient.prototype.call;
  vi.spyOn(FakeClient.prototype, 'call').mockImplementation(async function (this: FakeClient, method, params) {
    if (method === 'providers.probe') calls.push(params);
    return original.call(this, method, params) as never;
  });
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelectorAll('[data-testid=favorite-model]').length >= 2);
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(calls).toEqual(expect.arrayContaining([
    { providerId: 'claude', accountId: 'a-claude-main' },
    { providerId: 'opencode', accountId: 'a-opencode' },
  ]));
});

test('reopening the picker after a read that failed asks the core nothing until five minutes pass', async () => {
  // Every read fails from the start, so no list ever answered here.
  const calls: unknown[] = [];
  const original = FakeClient.prototype.call;
  vi.spyOn(FakeClient.prototype, 'call').mockImplementation(async function (this: FakeClient, method, params) {
    if (method === 'providers.probe') {
      calls.push(params);
      throw new Error('the agent did not start');
    }
    return original.call(this, method, params) as never;
  });
  const client = await mountAt('landing');
  const thread = await client.call('threads.create', {
    projectId: 'p-boite', providerId: 'claude', accountId: 'a-claude-main', title: 'Picker after a failure',
  });
  await waitFor(() => store.threads.some((entry) => entry.id === thread.id));
  await store.open(thread.id);
  await waitFor(() => store.openThread?.id === thread.id);
  const trigger = document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!;
  const menu = () => document.querySelector('[data-testid=composer-picker-menu]');
  trigger.click();
  await waitFor(() => calls.length > 0 && !store.isProbing('claude', 'a-claude-main'));
  key(menu() as HTMLElement, 'Escape');
  await waitFor(() => menu() === null);
  calls.length = 0;
  trigger.click();
  await waitFor(() => menu() !== null);
  await new Promise((resolve) => setTimeout(resolve, 50));
  // No list to answer from: the core would start the agent at every opening.
  expect(calls).toEqual([]);
});

test('a column of hundreds of models draws its first rows until asked for all', async () => {
  await mountAt('recent');

  const many: ModelInfo[] = Array.from({ length: 534 }, (_, index) => ({ id: `vendor${index % 4}/model-${index}`, name: `Model ${index}` }) as ModelInfo);
  const real = store.modelsOf.bind(store);
  vi.spyOn(store, 'modelsOf').mockImplementation((providerId, accountId) => (providerId === 'opencode' ? many : real(providerId, accountId)));

  document.querySelector<HTMLButtonElement>('[data-testid=new-thread]')!.click();
  await waitFor(() => store.draft !== null);
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') !== null);
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker-menu] [data-provider=opencode]')!.click();
  await waitFor(() => document.querySelector('[data-testid=picker-search]') !== null && showAll() !== null && rows() > 0);

  // The pinned default, if any, sits above the first rows.
  expect(rows()).toBeLessThanOrEqual(FIRST_MODELS + 2);
  expect(showAll()!.textContent).toContain('534');

  // A query searches all of them.
  const search = document.querySelector<HTMLInputElement>('[data-testid=picker-search]')!;
  search.value = 'model-5';
  search.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => document.querySelector('[data-model="vendor1/model-533"]') !== null);
  expect(showAll()).toBeNull();

  search.value = '';
  search.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => showAll() !== null);
  showAll()!.click();
  await waitFor(() => rows() >= 534);
  expect(showAll()).toBeNull();
});

test('a short gateway catalog identifies each upstream provider, including after a search', async () => {
  const models: ModelInfo[] = [
    { id: 'douane/opencode/minimax-m3.1-flash-free', name: 'MiniMax (free)' },
    { id: 'douane/openrouter/minimax/minimax-m3.1-flash:free', name: 'MiniMax (free)' },
    { id: 'douane/openrouter/cohere/north-mini:free', name: 'North Mini (free)' },
  ];
  vi.spyOn(store, 'favorites', 'get').mockReturnValue(models.slice(0, 2).map(model => ({
    providerId: 'opencode', accountId: 'a-opencode', model, items: [],
  })));
  await mountAt('landing');
  const real = store.modelsOf.bind(store);
  vi.spyOn(store, 'modelsOf').mockImplementation((providerId, accountId) => providerId === 'opencode' ? models : real(providerId, accountId));
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') !== null);
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker-menu] [data-provider=opencode]')!.click();
  await waitFor(() => rows() === 3);
  const sources = () => [...document.querySelectorAll<HTMLElement>('[data-group]')].map(el => el.dataset.group);
  expect(sources()).toEqual(['douane/opencode', 'douane/openrouter']);
  const search = document.querySelector<HTMLInputElement>('[data-testid=picker-search]')!;
  search.value = 'free minimax';
  search.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => rows() === 2);
  expect(sources()).toEqual(['douane/opencode', 'douane/openrouter']);
  expect(document.querySelector<HTMLButtonElement>(`[data-model="${models[1]!.id}"]`)!.title).toBe(models[1]!.id);
  document.querySelector<HTMLButtonElement>('[data-provider=favorites]')!.click();
  await waitFor(() => document.querySelectorAll('[data-testid=favorite-model]').length >= 2);
  for (const [index, source] of ['douane/opencode', 'douane/openrouter'].entries()) {
    const favorite = document.querySelector<HTMLButtonElement>(`[data-testid=favorite-model][title="${models[index]!.id}"]`)!;
    expect(favorite.querySelector('.account-label')?.textContent).toBe(source);
  }
});

test("DeepSeek's Auto leads its group, beside the versions it can be kept to", async () => {
  await mountAt('landing', '&gateway=douane&gatewayOn=1');
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu] [data-provider]') !== null);
  if (!document.querySelector('[data-provider=dsh]')) document.querySelector<HTMLButtonElement>('[data-provider=more]')!.click();
  await waitFor(() => document.querySelector('[data-provider=dsh]') !== null);
  document.querySelector<HTMLButtonElement>('[data-provider=dsh]')!.click();
  await waitFor(() => document.querySelector('[data-group=auto]') !== null);
  const listed = [...document.querySelectorAll<HTMLElement>('.model-list [data-group], .model-list [data-model]')].map(el => el.dataset.group ?? el.dataset.model);
  expect(listed.slice(0, 4)).toEqual(['auto', 'auto/deepseek-flash', 'auto/deepseek-v4.1-flash-1214', 'auto/deepseek-v4.1-flash-1017']);
});

test('searching an old model ID shows its canonical model once', async () => {
  await mountAt('landing');
  const model: ModelInfo = { id: 'claude-fable-5-2', name: 'Fable 5.2', aliases: [{ id: 'claude/claude-fable-5-2' }] };
  const native = store.modelsOf.bind(store);
  vi.spyOn(store, 'modelsOf').mockImplementation((provider, account) => provider === 'claude' ? [model] : native(provider, account));
  query<HTMLButtonElement>('[data-testid=composer-picker]').click();
  await waitFor(() => document.querySelector('[data-testid=picker-search]') !== null);
  const search = query<HTMLInputElement>('[data-testid=picker-search]');
  search.value = 'claude/claude-fable-5-2';
  search.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => document.querySelector('[data-model="claude-fable-5-2"]') !== null);
  expect(rows()).toBe(1);
  expect(query('[data-model="claude-fable-5-2"]').textContent).toContain('Fable 5.2');
});

test.each(['favorite', 'old model ID'])('the draft applies the model and account when the %s uses the active effort', async way => {
  await mountAt('landing');
  const effort = (store.draftChoice ?? store.defaultChoice())!.effort!;
  expect(effort).toBeTruthy();
  const model: ModelInfo = {
    id: 'gemini-4-neon', name: 'Gemini 4 Neon', aliases: [{ id: `gemini-4-neon-${effort}`, effort }],
    effort: { default: 'low', levels: [{ id: 'low', label: 'Low' }, { id: effort, label: 'Draft effort' }] },
  };
  const native = store.modelsOf.bind(store);
  vi.spyOn(store, 'modelsOf').mockImplementation((provider, account) => provider === 'opencode' ? [model] : native(provider, account));
  vi.spyOn(store, 'catalogHas').mockImplementation(provider => provider === 'opencode');
  if (way === 'favorite') vi.spyOn(store, 'favorites', 'get').mockReturnValue([
    { providerId: 'opencode', accountId: 'a-opencode', model, items: [], effort },
  ]);
  query<HTMLButtonElement>('[data-testid=composer-picker]').click();
  if (way === 'favorite') {
    await waitFor(() => document.querySelector('[data-testid=favorite-model]') !== null);
    query<HTMLButtonElement>('[data-testid=favorite-model]').click();
  } else {
    await waitFor(() => document.querySelector('[data-provider=opencode]') !== null);
    query<HTMLButtonElement>('[data-provider=opencode]').click();
    await waitFor(() => document.querySelector('[data-model="gemini-4-neon"]') !== null);
    const search = query<HTMLInputElement>('[data-testid=picker-search]');
    search.value = model.aliases![0]!.id;
    search.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    query<HTMLButtonElement>('[data-model="gemini-4-neon"]').click();
  }
  await vi.waitFor(() => expect(store.draftChoice).toMatchObject({
    providerId: 'opencode', accountId: 'a-opencode', model: model.id, effort, speed: null,
  }));
});

test('in the favorites, the refresh follows their reads, not the hidden column of the provider shown before', async () => {
  const model: ModelInfo = { id: 'douane/opencode/solo', name: 'Solo' };
  vi.spyOn(store, 'favorites', 'get').mockReturnValue([{ providerId: 'opencode', accountId: 'a-opencode', model, items: [] }]);
  // A provider's probes hold while it is in `held`.
  const held = new Set<string>();
  const original = FakeClient.prototype.call;
  vi.spyOn(FakeClient.prototype, 'call').mockImplementation(async function (this: FakeClient, method, params) {
    if (method === 'providers.probe') await waitFor(() => !held.has((params as { providerId: string }).providerId));
    return original.call(this, method, params) as never;
  });
  await mountAt('landing');
  const refresh = () => query<HTMLButtonElement>('[data-testid=picker-refresh]');
  const spins = () => refresh().querySelector('svg')!.classList.contains('spin');
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') !== null);
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker-menu] [data-provider=claude]')!.click();
  await waitFor(() => rows() > 0 && !refresh().disabled);
  // Claude reads again, then the favorites open: their refresh is free.
  held.add('claude');
  refresh().click();
  await waitFor(() => refresh().disabled);
  document.querySelector<HTMLButtonElement>('[data-provider=favorites]')!.click();
  await waitFor(() => document.querySelector('[data-testid=favorite-model]') !== null);
  expect(refresh().disabled).toBe(false);
  expect(spins()).toBe(false);
  // While the favorites read, it spins and takes no second press.
  held.add('opencode');
  refresh().click();
  await waitFor(() => refresh().disabled);
  expect(spins()).toBe(true);
  held.clear();
  await waitFor(() => !refresh().disabled);
  // Read, the icon ends the turn it is on before it stops.
  expect(spins()).toBe(true);
  refresh().querySelector('svg')!.dispatchEvent(new Event('animationiteration', { bubbles: true }));
  flushSync();
  expect(spins()).toBe(false);
});

test('a provider with one model beside a long rail: the menu keeps one size, the rail scrolls under a fade, the current fill spans its star', async () => {
  const models: ModelInfo[] = [{ id: 'douane/opencode/solo', name: 'Solo' }];
  await mountAt('landing');
  const real = store.modelsOf.bind(store);
  vi.spyOn(store, 'modelsOf').mockImplementation((providerId, accountId) => providerId === 'opencode' ? models : real(providerId, accountId));
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') !== null);
  const menu = document.querySelector<HTMLElement>('[data-testid=composer-picker-menu]')!;
  await styleOf(menu, 'ModelPickerMenu.svelte');
  // The menu opens on the current model's column: its fill is the entry's, so it runs under the star too.
  const current = query<HTMLElement>('[data-testid=composer-picker-menu] [aria-current=true]');
  expect(current.querySelector('.mark svg')).not.toBeNull();
  expect(current.closest('.model-entry')!.classList.contains('current')).toBe(true);
  expect(document.querySelectorAll('[data-testid=composer-picker-menu] .mark svg').length).toBe(1);
  // One size whichever provider is picked: a menu that follows its list jumps under the pointer between two tiles.
  const fixed = getComputedStyle(menu).height;
  expect(fixed).toMatch(/px|vh/);
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker-menu] [data-provider=opencode]')!.click();
  await waitFor(() => rows() === 1);
  expect(getComputedStyle(menu).height).toBe(fixed);
  // The rail sets no height of its own: its tiles scroll, the add tile and refresh stay pinned below them.
  const tiles = query<HTMLElement>('[data-testid=picker-rail-tiles]');
  expect(tiles.querySelectorAll('[data-provider]').length).toBeGreaterThan(5);
  const foot = query('[data-testid=picker-rail] > .foot');
  expect(foot.contains(query('[data-testid=picker-refresh]'))).toBe(true);
  expect(tiles.contains(query('[data-testid=picker-refresh]'))).toBe(false);
  // Tiles past the visible end fade that edge, and the fade follows the scroll.
  Object.defineProperty(tiles, 'scrollHeight', { configurable: true, value: 400 });
  Object.defineProperty(tiles, 'clientHeight', { configurable: true, value: 120 });
  tiles.dispatchEvent(new Event('scroll'));
  await waitFor(() => tiles.classList.contains('hidden-end') && !tiles.classList.contains('hidden-start'));
  tiles.scrollTop = 280;
  tiles.dispatchEvent(new Event('scroll'));
  await waitFor(() => tiles.classList.contains('hidden-start') && !tiles.classList.contains('hidden-end'));
  // The one-model column holds no current model, so no star either.
  expect(document.querySelectorAll('[data-testid=composer-picker-menu] .mark svg').length).toBe(0);
});

test('a first probe shows a reading column, never the descriptor list it is about to replace', async () => {
  // Every Claude probe waits for the test: the first one lands, the second one fails.
  const original = FakeClient.prototype.call;
  let outcome: 'wait' | 'land' | 'fail' = 'wait';
  vi.spyOn(FakeClient.prototype, 'call').mockImplementation(async function (this: FakeClient, method, params) {
    if (method === 'providers.probe' && (params as { providerId: string }).providerId === 'claude') {
      await waitFor(() => outcome !== 'wait');
      if (outcome === 'fail') throw new Error('claude did not answer');
    }
    return original.call(this, method, params) as never;
  });
  vi.spyOn(console, 'warn').mockImplementation(() => {});
  await mountAt('recent');
  document.querySelector<HTMLButtonElement>('[data-testid=new-thread]')!.click();
  await waitFor(() => store.draft !== null);

  const probing = () => document.querySelector('[data-testid=composer-picker-menu] [data-testid=picker-probing]');
  const legacyFold = () => document.querySelector('[data-testid=picker-legacy]');
  const openClaude = async () => {
    document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
    await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') !== null);
    document.querySelector<HTMLButtonElement>('[data-testid=composer-picker-menu] [data-provider=claude]')!.click();
  };

  await openClaude();
  await waitFor(() => probing() !== null);
  expect(rows()).toBe(0);
  expect(legacyFold()).toBeNull();
  expect(document.querySelectorAll('[data-testid=composer-picker-menu] .skeleton').length).toBe(3);

  // The account list can open while the models are still loading.
  accountButton()!.click();
  await waitFor(() => accountItems().some(item => item === document.activeElement));
  const focused = document.activeElement;
  outcome = 'land';
  await waitFor(() => rows() > 0 && probing() === null);
  expect(document.querySelector('[data-model="claude-fable-5-1"]')).not.toBeNull();
  expect(document.activeElement).toBe(focused);
  expect(accountItems()).toContain(focused);
  key(focused!, 'Escape');
  flushSync();
  expect(legacyFold()).not.toBeNull();

  // The account changed, so its answer is gone; this time the agent fails and
  // no descriptor placeholders appear after the reading state ends.
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') === null);
  outcome = 'wait';
  (store.client as FakeClient).announceLogin('a-claude-main');
  await waitFor(() => !store.probedModels['claude::a-claude-main']);
  await openClaude();
  await waitFor(() => probing() !== null);
  expect(rows()).toBe(0);
  // Another login completes while the account list is open. Its focused sign-in button disappears.
  accountButton()!.click();
  await waitFor(() => accountItems().some(item => item === document.activeElement));
  query<HTMLButtonElement>('[data-testid=picker-account-sign-in]').focus();
  store.accounts = store.accounts.map(a => a.id === 'a-claude-side' ? { ...a, status: 'ok' } : a);
  flushSync();
  expect(accountItems()).toHaveLength(2);
  expect(document.activeElement).toBe(document.body);
  outcome = 'fail';
  await waitFor(() => document.querySelector('[data-testid=picker-no-models]') !== null && probing() === null);
  expect(rows()).toBe(0);
  expect(legacyFold()).toBeNull();
  expect(store.probedModels['claude::a-claude-main']).toBeUndefined();
  const search = document.querySelector<HTMLInputElement>('[data-testid=picker-search]')!;
  expect(document.activeElement).toBe(search);
  search.value = 'gpt';
  search.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  expect(document.querySelectorAll('[data-testid=picker-no-models]')).toHaveLength(1);
  outcome = 'land';
  document.querySelector<HTMLButtonElement>('[data-testid=picker-refresh]')!.click();
  await waitFor(() => store.probedModels['claude::a-claude-main'] !== undefined && probing() === null);
  search.value = '';
  search.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => rows() > 0);

});

test.each(['accept', 'reject', 'navigate'])('a second pick shows immediately while Send waits for the first reply (%s)', async (result) => {
  const client = await mountAt('landing');
  await store.probeModels('claude', 'a-claude-main');
  const thread = await client.call('threads.create', {
    projectId: 'p-boite', providerId: 'claude', accountId: 'a-claude-main', model: 'claude-sonnet-5-5', title: 'Two choices'
  });
  await store.open(thread.id);
  const input = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  input.value = 'Use the last choice';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  const trigger = () => query<HTMLButtonElement>('[data-testid=composer-picker]');
  const send = () => query<HTMLButtonElement>('[data-testid=composer-send]');
  await waitFor(() => !send().disabled);
  const gates = [deferred(), deferred()];
  const save = store.update.bind(store);
  const writes: (number | undefined)[] = [];
  vi.spyOn(store, 'update').mockImplementation(async (id, patch) => {
    const gate = gates[writes.length]!;
    writes.push(patch.expectedSelectionVersion);
    await gate.promise;
    return result === 'reject' ? false : save(id, patch);
  });
  const pick = async (id: string) => {
    trigger().click();
    const selector = `[data-testid=composer-picker-menu] [data-model="${id}"]`;
    await waitFor(() => document.querySelector(selector) !== null);
    query<HTMLButtonElement>(selector).click();
    flushSync();
  };
  try {
    await pick('claude-opus-5-5');
    expect(trigger().disabled).toBe(false);
    expect(trigger().textContent).toContain('Opus');
    expect(send().disabled).toBe(true);
    await pick('claude-fable-5-1');
    expect(trigger().textContent).toContain('Fable');
    expect(writes).toEqual([0]);
    if (result === 'navigate') {
      const next = await client.call('threads.create', {
        projectId: 'p-boite', providerId: 'claude', accountId: 'a-claude-main', model: 'claude-sonnet-5-5', title: 'Destination'
      });
      await store.open(next.id);
      const remembered = { ...store.prefs };
      gates[0]!.resolve();
      await waitFor(() => store.threads.some(row => row.id === thread.id && row.model === 'claude-opus-5-5'));
      expect(writes).toEqual([0]);
      expect(trigger().textContent).toContain('Sonnet');
      expect(store.prefs).toEqual(remembered);
      return;
    }
    gates[0]!.resolve();
    if (result === 'reject') {
      await waitFor(() => !send().disabled);
      expect(trigger().textContent).toContain('Sonnet');
      expect(writes).toEqual([0]);
      return;
    }
    await waitFor(() => writes.length === 2);
    expect(writes).toEqual([0, 1]);
    expect(trigger().textContent).toContain('Fable');
    expect(send().disabled).toBe(true);
    gates[1]!.resolve();
    await waitFor(() => !send().disabled);
    expect((await client.call('threads.get', { threadId: thread.id })).model).toBe('claude-fable-5-1');
  } finally { for (const gate of gates) gate.resolve(); }
});

test('a model probe that resolves after navigation cannot update the next thread or its remembered choice', async () => {
  const client = await mountAt('landing');
  await store.probeModels('claude', 'a-claude-main');
  const first = await client.call('threads.create', {
    projectId: 'p-boite', providerId: 'claude', accountId: 'a-claude-main', model: 'claude-sonnet-5-5', title: 'Picker source'
  });
  const next = await client.call('threads.create', {
    projectId: 'p-boite', providerId: 'claude', accountId: 'a-claude-main', model: 'claude-fable-5-1', title: 'Picker destination'
  });
  await waitFor(() => store.threads.some((thread) => thread.id === first.id) && store.threads.some((thread) => thread.id === next.id));
  await store.open(first.id);
  await waitFor(() => store.openThread?.id === first.id);
  // After a reconnect the rows on screen are the browser's: the core has not
  // listed them on this connection, so a pick reads the catalog before it lands.
  client.drop();
  await client.restore();
  await waitFor(() => store.connection === 'ready' && !store.isProbing('claude', 'a-claude-main'));
  expect(store.catalogHas('claude', 'a-claude-main', 'claude-opus-5-5')).toBe(false);

  let now = Date.now();
  vi.spyOn(Date, 'now').mockImplementation(() => now);
  const gate = deferred();
  let heldProbes = 0;
  const original = FakeClient.prototype.call;
  vi.spyOn(FakeClient.prototype, 'call').mockImplementation(async function (this: FakeClient, method, params) {
    if (method === 'providers.probe' && (params as { accountId?: string }).accountId === 'a-claude-main') {
      heldProbes++;
      await gate.promise;
    }
    return original.call(this, method, params) as never;
  });

  try {
    const update = vi.spyOn(store, 'update');
    document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
    await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') !== null && document.querySelector('[data-model="claude-opus-5-5"]') !== null);
    // Opening the picker started the held read; the click waits on it.
    now += 5 * 60_000 + 1;
    document.querySelector<HTMLButtonElement>('[data-model="claude-opus-5-5"]')!.click();
    await waitFor(() => heldProbes === 1);

    await store.open(next.id);
    await waitFor(() => store.openThread?.id === next.id);
    const prefsAtDestination = { ...store.prefs };
    gate.resolve();
    await waitFor(() => !store.isProbing('claude', 'a-claude-main'));
    flushSync();

    expect(update.mock.calls.filter(([threadId]) => threadId === next.id)).toHaveLength(0);
    expect((await client.call('threads.get', { threadId: first.id })).model).toBe('claude-sonnet-5-5');
    expect((await client.call('threads.get', { threadId: next.id })).model).toBe('claude-fable-5-1');
    expect(store.openThread?.model).toBe('claude-fable-5-1');
    expect(store.prefs).toEqual(prefsAtDestination);
  } finally { gate.resolve(); }
});

test('another login of the same agent keeps the level picked when its model has it', async () => {
  const client = await mountAt('landing');
  await client.call('accounts.login', { accountId: 'a-claude-side' });
  await client.call('accounts.loginInput', { accountId: 'a-claude-side', text: 'test-code' });
  await waitFor(() => store.accountOf('a-claude-side')?.status === 'ok');
  await store.probeModels('claude', 'a-claude-main');
  await store.probeModels('claude', 'a-claude-side');
  // The login's own default model, the one a seat pick lands on.
  const target = store.defaultModelOf(store.providerOf('claude')!, 'a-claude-side');
  const model = store.modelsOf('claude', 'a-claude-main').find(entry => entry.id === target)!;
  const level = model.effort!.levels.find(entry => entry.id !== model.effort!.default)!.id;
  const thread = await client.call('threads.create', {
    projectId: 'p-boite', providerId: 'claude', accountId: 'a-claude-main', model: model.id, effort: level, title: 'Seat keeps level'
  });
  await store.open(thread.id);
  await waitFor(() => store.openThread?.id === thread.id && store.openThread.effort === level);
  query<HTMLButtonElement>('[data-testid=composer-picker]').click();
  await waitFor(() => accountButton() !== null);
  accountButton()!.click();
  await waitFor(() => document.querySelector('[data-instance="claude::a-claude-side"]') !== null);
  query<HTMLButtonElement>('[data-instance="claude::a-claude-side"]').click();
  await waitFor(() => store.openThread?.accountId === 'a-claude-side');
  expect(store.openThread?.model).toBe(model.id);
  expect(store.openThread?.effort).toBe(level);
});

test('a signed-in Claude seat is probed before its model and account are applied to a thread', async () => {
  const client = await mountAt('landing');
  await client.call('accounts.login', { accountId: 'a-claude-side' });
  await client.call('accounts.loginInput', { accountId: 'a-claude-side', text: 'test-code' });
  await waitFor(() => store.accountOf('a-claude-side')?.status === 'ok');
  // The sign-in read the seat's list; a change to its row drops it again, so the pick below has to read it.
  await waitFor(() => store.probedModels['claude::a-claude-side'] !== undefined);
  await client.call('accounts.rename', { accountId: 'a-claude-side', label: 'Side' });
  await waitFor(() => store.probedModels['claude::a-claude-side'] === undefined);
  await store.probeModels('claude', 'a-claude-main');
  const thread = await client.call('threads.create', {
    projectId: 'p-boite', providerId: 'claude', accountId: 'a-claude-main', model: 'claude-sonnet-5-5', title: 'Second seat picker'
  });
  await store.open(thread.id);
  await waitFor(() => store.openThread?.id === thread.id);

  const sideKey = 'claude::a-claude-side';
  expect(store.probedModels[sideKey]).toBeUndefined();
  const gate = deferred();
  const calls: { method: string; params: unknown }[] = [];
  const original = FakeClient.prototype.call;
  vi.spyOn(FakeClient.prototype, 'call').mockImplementation(async function (this: FakeClient, method, params) {
    if (method === 'providers.probe' && (params as { accountId?: string }).accountId === 'a-claude-side') {
      calls.push({ method, params });
      await gate.promise;
    }
    if (method === 'threads.update') calls.push({ method, params });
    return original.call(this, method, params) as never;
  });

  try {
    document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
    await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') !== null && accountButton() !== null);
    accountButton()!.click();
    await waitFor(() => document.querySelector('[data-instance="claude::a-claude-side"]') !== null);
    // The accounts unfold inside the column's head, in its flow: the search (on the name's line, under the open list) and the models come after them, not under a layer.
    const list = document.querySelector<HTMLElement>('[data-testid=picker-accounts]')!;
    const head = list.closest('.head')!;
    const search = document.querySelector<HTMLElement>('[data-testid=composer-picker-menu] input')!;
    const firstModel = document.querySelector<HTMLElement>('[data-testid=composer-picker-menu] [data-model]')!;
    expect(head.closest('.main-models')).not.toBeNull();
    expect(head.contains(search)).toBe(true);
    expect(list.compareDocumentPosition(search) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(list.compareDocumentPosition(firstModel) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    await styleOf(list, 'AccountSeats.svelte');
    expect(getComputedStyle(list).position).not.toBe('absolute');
    const seat = document.querySelector<HTMLButtonElement>('[data-instance="claude::a-claude-side"]')!;
    expect(seat.disabled).toBe(false);
    seat.click();
    await waitFor(() => calls.some(({ method, params }) => method === 'providers.probe' && (params as { accountId?: string }).accountId === 'a-claude-side'));
    flushSync();

    expect(calls.some(({ method, params }) => method === 'providers.probe' && (params as { accountId?: string }).accountId === 'a-claude-side')).toBe(true);
    expect(calls.some(({ method, params }) => method === 'threads.update' && (params as { accountId?: string }).accountId === 'a-claude-side')).toBe(false);
    expect(store.openThread?.accountId).toBe('a-claude-main');
    expect(store.probedModels[sideKey]).toBeUndefined();
    // The list closed on the pick; opened again meanwhile, it waits for the probe.
    accountButton()!.click();
    await waitFor(() => document.querySelector('[data-instance="claude::a-claude-side"]') !== null);
    expect(document.querySelector<HTMLButtonElement>('[data-instance="claude::a-claude-side"]')!.disabled).toBe(true);
    // Every model row waits with it, the older models' too: a click there would be dropped.
    query<HTMLButtonElement>('[data-testid=picker-legacy]').click();
    await waitFor(() => document.querySelectorAll('[data-testid=picker-legacy-menu] .row.model.legacy').length > 0);
    expect([...document.querySelectorAll<HTMLButtonElement>('[data-testid=picker-legacy-menu] .row.model.legacy')].every((row) => row.disabled)).toBe(true);
    expect([...document.querySelectorAll<HTMLButtonElement>('.main-models .row.model[data-model]')].every((row) => row.disabled)).toBe(true);

    gate.resolve();
    await waitFor(() => calls.some(({ method, params }) => method === 'threads.update' && (params as { accountId?: string }).accountId === 'a-claude-side') && store.openThread?.accountId === 'a-claude-side');
    expect(store.probedModels[sideKey]?.some((model) => model.id === store.openThread?.model)).toBe(true);
    const probeIndex = calls.findIndex(({ method, params }) => method === 'providers.probe' && (params as { accountId?: string }).accountId === 'a-claude-side');
    const updateIndex = calls.findIndex(({ method, params }) => method === 'threads.update' && (params as { accountId?: string }).accountId === 'a-claude-side');
    expect(probeIndex).toBeGreaterThanOrEqual(0);
    expect(updateIndex).toBeGreaterThan(probeIndex);
  } finally {
    gate.resolve();
  }
});

test('a provider turned off leaves the picker, its favorites and the draft that was on it', async () => {
  await mountAt('landing');
  const tiles = () => [...document.querySelectorAll('[data-testid=composer-picker-menu] .tile[data-provider]')]
    .map((tile) => tile.getAttribute('data-provider'))
    .filter((id) => id !== 'favorites' && id !== 'more');
  const trigger = () => document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!;
  trigger().click();
  await waitFor(() => tiles().length > 1);
  const chosen = store.defaultChoice()!.providerId;
  const other = tiles().find((id) => id !== chosen)!;
  expect(tiles()).toContain(chosen);
  expect(tiles()).toContain('opencode-v2');
  expect(tiles().indexOf('opencode-v2')).toBeLessThan(tiles().indexOf('opencode'));
  const openCode = document.querySelector<HTMLButtonElement>('[data-testid=composer-picker-menu] .tile[data-provider=opencode]')!;
  expect(openCode.getAttribute('aria-label')).toBe('OpenCode · Obsolete');
  openCode.click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu] .provider-name')?.textContent === 'OpenCode · Obsolete');

  expect(await store.setProviderEnabled(other, false)).toBe(true);
  await waitFor(() => !tiles().includes(other));
  expect(tiles()).toContain(chosen);

  // The provider the draft sits on: the composer moves to one that is still on.
  expect(await store.setProviderEnabled(chosen, false)).toBe(true);
  await waitFor(() => !tiles().includes(chosen));
  expect(store.defaultChoice()?.providerId).not.toBe(chosen);
  expect(store.offeredProviders.map((provider) => provider.id)).not.toContain(chosen);

  expect(await store.setProviderEnabled(other, true)).toBe(true);
  await waitFor(() => tiles().includes(other));
});

test('a thread whose provider is turned off says so beside the picker, and the chip turns it back on', async () => {
  await mountAt('recent');
  await waitFor(() => store.openThread !== null);
  const chip = () => document.querySelector<HTMLElement>('[data-testid=composer-provider-off]');
  expect(chip()).toBeNull();
  const provider = store.providerOf(store.openThread!.providerId)!;
  expect(await store.setProviderEnabled(provider.id, false)).toBe(true);
  await waitFor(() => chip() !== null);
  expect(chip()!.textContent).toBe('Turn on');
  expect(chip()!.closest('.line')).toBe(document.querySelector('[data-testid=composer-picker]')!.closest('.line'));
  expect(chip()!.title).toBe(`${provider.name} is turned off. Turn it on, or pick another model, to continue this conversation.`);
  chip()!.click();
  await waitFor(() => chip() === null);
  expect(store.providerOn(provider.id)).toBe(true);
  expect(store.page).toBe('chat');
});

test('a paired device sees a turned-off provider named, with another model as the way on', async () => {
  await mountAt('recent');
  await waitFor(() => store.openThread !== null);
  const provider = store.providerOf(store.openThread!.providerId)!;
  // The chip reads the role as it draws: it shows after the switch, which the core announces to every client.
  vi.spyOn(store, 'owner', 'get').mockReturnValue(false);
  await store.client!.call('providers.setEnabled', { providerId: provider.id, enabled: false });
  const chip = () => document.querySelector<HTMLElement>('[data-testid=composer-provider-off]');
  await waitFor(() => chip() !== null);
  expect(chip()!.tagName).toBe('SPAN');
  expect(chip()!.textContent).toBe('Turned off');
  expect(chip()!.title).toBe(`${provider.name} is turned off on this machine. Pick another model to continue this conversation.`);
  vi.restoreAllMocks();
  expect(await store.setProviderEnabled(provider.id, true)).toBe(true);
});

test('a phone, which leaves provider administration to the desktop, offers no way to a Providers page it lacks', async () => {
  const restore = phoneWidth();
  try {
    await mountAt('landing');
    document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
    await waitFor(() => document.querySelectorAll('[data-testid=composer-picker-menu] .tile[data-provider]').length > 1);
    expect(document.querySelector('[data-testid=picker-more-providers]')).toBeNull();
  } finally {
    restore();
  }
});

test('a model the core already listed is picked at once, even while its list is read again', async () => {
  // Claude probes hold while `hold` is set: the refresh below reads for as long as the test wants.
  const original = FakeClient.prototype.call;
  let hold = false;
  vi.spyOn(FakeClient.prototype, 'call').mockImplementation(async function (this: FakeClient, method, params) {
    if (method === 'providers.probe' && (params as { providerId: string }).providerId === 'claude') await waitFor(() => !hold);
    return original.call(this, method, params) as never;
  });
  await mountAt('recent');
  document.querySelector<HTMLButtonElement>('[data-testid=new-thread]')!.click();
  await waitFor(() => store.draft !== null);

  const probing = () => document.querySelector('[data-testid=composer-picker-menu] [data-testid=picker-probing]');
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') !== null);
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker-menu] [data-provider=claude]')!.click();
  await waitFor(() => rows() > 0 && probing() === null);

  hold = true;
  document.querySelector<HTMLButtonElement>('[data-testid=picker-refresh]')!.click();
  await waitFor(() => probing() !== null);
  const row = document.querySelector<HTMLButtonElement>('[data-testid=composer-picker-menu] [data-model="claude-fable-5-1"]')!;
  row.click();
  flushSync();
  // No wait for the agent: the choice moved and the picker is closing.
  expect(store.draftChoice).toMatchObject({ providerId: 'claude', model: 'claude-fable-5-1' });
  expect(document.querySelector('[data-testid=composer-picker]')!.getAttribute('aria-expanded')).toBe('false');
  hold = false;
  await waitFor(() => !store.isProbing('claude', store.draftChoice!.accountId));
});

test('Tab walks round the open picker and never reaches the chips under it', async () => {
  await mountAt('recent');
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelector('[data-testid=picker-refresh]') !== null);
  const menu = query<HTMLElement>('[data-testid=composer-picker-menu]');
  const stops = [...menu.querySelectorAll<HTMLElement>('button, input, [tabindex]')].filter((element) => element.tabIndex >= 0 && !element.matches(':disabled'));
  expect(stops.length).toBeGreaterThan(0);
  // From the last stop, Tab comes back to the first; from the first, Shift+Tab goes to the last.
  stops.at(-1)!.focus();
  const forward = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
  stops.at(-1)!.dispatchEvent(forward);
  flushSync();
  expect(forward.defaultPrevented).toBe(true);
  expect(document.activeElement).toBe(stops[0]);
  const back = new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true });
  stops[0]!.dispatchEvent(back);
  flushSync();
  expect(back.defaultPrevented).toBe(true);
  expect(document.activeElement).toBe(stops.at(-1));
  // Inside, the picker walks its own stops in order: an engine that ordered the top layer its own way let Tab
  // leave from the rail's refresh button, before the last stop.
  const refresh = query<HTMLElement>('[data-testid=picker-refresh]');
  const after = stops[stops.indexOf(refresh) + 1] ?? stops[0];
  refresh.focus();
  const inside = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
  refresh.dispatchEvent(inside);
  flushSync();
  expect(inside.defaultPrevented).toBe(true);
  expect(document.activeElement).toBe(after);
});

test('the rail offers the favorites only once a model is starred', async () => {
  await mountAt('recent');
  query<HTMLButtonElement>('[data-testid=composer-picker]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu] [data-model]') !== null);
  expect(document.querySelector('[data-provider=favorites]')).toBeNull();
  query<HTMLButtonElement>('[data-testid=composer-picker-menu] [data-testid=model-favorite]').click();
  await waitFor(() => document.querySelector('[data-provider=favorites]') !== null);
  // The star says what it does under the pointer, as the rail's tiles do.
  expect(query<HTMLElement>('[data-testid=model-favorite]').title).toBe(strings.composer.unfavorite);
  query<HTMLButtonElement>('[data-testid=model-favorite]').click();
  await waitFor(() => store.favorites.length === 0);
});

test('opened from the message box on the favorites, which have no search field, the picker takes the keys', async () => {
  await mountAt('recent');
  const model = store.modelsOf(store.openThread!.providerId, store.openThread!.accountId)[0]!;
  vi.spyOn(store, 'favorites', 'get').mockReturnValue([{ providerId: store.openThread!.providerId, accountId: store.openThread!.accountId, model, items: [] }]);
  const box = query<HTMLElement>('[data-testid=composer-input]');
  box.focus();
  query<HTMLButtonElement>('[data-testid=composer-picker]').click();
  await waitFor(() => document.querySelector('[data-testid=favorite-model]') !== null);
  flushSync();
  const menu = query<HTMLElement>('[data-testid=composer-picker-menu]');
  expect(document.querySelector('[data-testid=picker-search]')).toBeNull();
  expect(menu.contains(document.activeElement)).toBe(true);
  key(document.activeElement!, 'Escape');
  expect(query('[data-testid=composer-picker]').getAttribute('aria-expanded')).toBe('false');
});

test('a level picked on a thread keeps the focus in the picker while it applies, so Escape still closes it', async () => {
  await mountAt('recent');
  const thread = store.openThread!;
  let release!: () => void;
  const held = new Promise<void>((resolve) => { release = resolve; });
  const update = store.update.bind(store);
  vi.spyOn(store, 'update').mockImplementation(async (...args) => { await held; return update(...args); });
  query<HTMLButtonElement>('[data-testid=composer-picker]').click();
  await waitFor(() => document.querySelector('[data-testid=model-levels] [data-level]') !== null);
  const levels = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=model-levels] [data-level]')];
  const other = levels.find(button => button.getAttribute('aria-pressed') !== 'true')!;
  other.focus();
  other.click();
  flushSync();
  // The pick shows at once while the thread saves it: the level stays live and keeps the focus, never the page.
  await waitFor(() => other.getAttribute('aria-pressed') === 'true');
  expect([other.disabled, document.activeElement === other]).toEqual([false, true]);
  release();
  await waitFor(() => store.openThread?.effort === other.dataset['level']);
  expect(store.openThread?.id).toBe(thread.id);
  expect(document.activeElement).toBe(other);
  key(other, 'Escape');
  expect(query('[data-testid=composer-picker]').getAttribute('aria-expanded')).toBe('false');
});

test('the current model shows its effort levels under its row: a pick sets the effort and keeps the picker open', async () => {
  await mountAt('recent');
  document.querySelector<HTMLButtonElement>('[data-testid=new-thread]')!.click();
  await waitFor(() => store.draft !== null);
  document.querySelector<HTMLButtonElement>('[data-testid=composer-picker]')!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') !== null);
  const choice = store.draftChoice ?? store.defaultChoice()!;
  document.querySelector<HTMLButtonElement>(`[data-testid=composer-picker-menu] [data-provider=${choice.providerId}]`)?.click();
  await waitFor(() => document.querySelector('[data-testid=model-levels], [data-testid=model-levels-none]') !== null);
  const current = store.modelOf(choice)!;
  expect(current.effort?.levels.length).toBeGreaterThan(1);
  const levels = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=model-levels] [data-level]')];
  expect(levels.map(button => button.dataset['level'])).toEqual(current.effort!.levels.map(level => level.id));
  const other = current.effort!.levels.find(level => level.id !== (choice.effort ?? current.effort!.default))!;
  levels.find(button => button.dataset['level'] === other.id)!.click();
  flushSync();
  await waitFor(() => store.draftChoice?.effort === other.id);
  expect(document.querySelector('[data-testid=composer-picker]')!.getAttribute('aria-expanded')).toBe('true');
  await waitFor(() => document.querySelector(`[data-testid=model-levels] [data-level="${other.id}"]`)?.getAttribute('aria-pressed') === 'true');
  // Another model with levels names them on its row.
  const marked = document.querySelector<HTMLElement>('[data-testid=composer-picker-menu] [data-model] [data-testid=model-levels-mark]');
  if (marked) expect(marked.title).toContain(', ');
});
