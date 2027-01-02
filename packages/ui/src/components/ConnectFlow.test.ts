import { afterEach, expect, vi } from 'vitest';
import { test } from '../test/fake-client';
import { flushSync, mount, unmount } from 'svelte';
import ConnectFlow from './ConnectFlow.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; });

test('a gateway waiting for its account offers a refresh, never a local login or reinstall', async ({ ready }) => {
  const { store, client } = await ready();
  store.settings = await client.call('subscriptionProxy.configure', { subscriptionProxy: {
    enabled: true, kind: 'douane', baseUrl: 'https://gateway.test/v1', dashboardUrl: 'https://gateway.test/admin/'
  } });
  store.accounts = store.accounts.filter(a => a.providerId !== 'claude');
  mounted = mount(ConnectFlow, { target: document.body, props: { store } });
  store.openConnect('claude');
  flushSync();
  expect(document.querySelector('[data-testid=connect-step]')?.textContent).toContain('Douane');
  expect(document.querySelector('[data-testid=provider-methods]')).toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=connect-check]')!.click();
  await expect.poll(() => document.querySelector('[data-testid=connect-use]')).not.toBeNull();
  expect(store.logins).toEqual({});
});

test('installing a free agent offers its models without a sign-in prompt', async ({ ready }) => {
  const { store } = await ready();
  store.providers = store.providers.map(p => p.id === 'opencode' ? { ...p, available: false } : p);
  store.installStates.opencode = { state: 'absent', version: '1', archiveBytes: 1000 };
  mounted = mount(ConnectFlow, { target: document.body, props: { store } });
  store.openConnect('opencode');
  flushSync();
  const card = document.querySelector('[data-testid=provider-methods]');
  expect(card?.querySelector('h3')?.textContent).toBe('Install OpenCode');
  expect(card?.textContent).toContain('free models');
  expect(card?.querySelector('[data-testid=connect-install]')?.textContent?.trim()).toBe('Install');
  store.installStates.opencode = { state: 'installed', version: '1', available: '1', installedAt: 0 };
  flushSync();
  expect(card?.querySelector('h3')?.textContent).toBe('Repair OpenCode');
  expect(card?.querySelector('[data-testid=install-repair]')?.textContent?.trim()).toBe('Reinstall');
  expect(card?.textContent).toContain('Installed files are missing');
  expect(card?.textContent).not.toContain('free models');
});

test('reconnecting a personal Google account needs the managed server even when agy is linked', async ({ ready }) => {
  const { store } = await ready();
  const personal = await store.addAccount({ providerId: 'antigravity', label: 'Personal' });
  await store.addAccount({ providerId: 'antigravity', label: 'Work', antigravityCli: 'agy' });
  expect(store.providerOf('antigravity')).toMatchObject({ available: true, login: false });
  mounted = mount(ConnectFlow, { target: document.body, props: { store } });
  store.openConnect('antigravity', personal!.id);
  flushSync();
  expect(document.querySelector('[data-testid=connect-install]')?.textContent).toContain('Sign in with Google');
  expect(document.querySelector('[data-testid=antigravity-cli]')).toBeNull();
});

test('an agent that needs no account is ready to use at once, its sign-in only an extra', async ({ createStore }) => {
  localStorage.clear();
  const { store, client } = createStore({ delayMs: 0, uninstalled: true, freeAgent: true });
  store.attach(client);
  await store.connect();
  mounted = mount(ConnectFlow, { target: document.body, props: { store } });
  store.openConnect('opencode-v2');
  flushSync();
  const step = document.querySelector('[data-testid=connect-step]');
  expect(step?.getAttribute('data-step')).toBe('ready');
  expect(step?.textContent).toContain('OpenCode 2 is ready on its free models. No account needed.');
  // Use comes first; the sign-in waits behind it and starts nothing by itself.
  const buttons = [...step!.querySelectorAll('button')].map((button) => button.getAttribute('data-testid'));
  expect(buttons).toEqual(['connect-use', 'connect-sign-in-more']);
  expect(store.loginTerminals).toEqual([]);
  (step!.querySelector('[data-testid=connect-use]') as HTMLButtonElement).click();
  flushSync();
  expect(store.connectDialog).toBeNull();
  expect(store.defaultChoice()).toMatchObject({ providerId: 'opencode-v2', accountId: 'a-opencode-v2' });
});

test('the code of a sign-in stays in its field until the core took it, and leaves once', async ({ ready }) => {
  const { store } = await ready();
  mounted = mount(ConnectFlow, { target: document.body, props: { store } });
  store.openConnect('claude', 'a-claude-side');
  await store.loginAccount('a-claude-side');
  const field = () => document.querySelector<HTMLInputElement>('[data-testid=connect-login-input]');
  await expect.poll(field).not.toBeNull();
  const call = store.client!.call.bind(store.client);
  const answers: { take: () => void; refuse: (reason: Error) => void }[] = [];
  vi.spyOn(store.client!, 'call').mockImplementation(((method: string, params: never) => method === 'accounts.loginInput'
    ? new Promise<unknown>((resolve, reject) => { answers.push({ take: () => resolve({ ok: true }), refuse: reject }); })
    : call(method as never, params)) as never);
  const send = () => field()!.closest('form')!.requestSubmit();
  field()!.value = 'pasted-code';
  field()!.dispatchEvent(new Event('input', { bubbles: true }));
  send();
  send();
  flushSync();
  expect(answers).toHaveLength(1);
  expect(field()!.value).toBe('pasted-code');
  answers[0]!.refuse(new Error('connection lost'));
  await expect.poll(() => store.error).not.toBeNull();
  expect(field()!.value).toBe('pasted-code');
  await expect.poll(() => { if (answers.length < 2) send(); return answers.length; }).toBe(2);
  answers[1]!.take();
  await expect.poll(() => field()!.value).toBe('');
});

test('the sign-in for more models opens the agent\'s own sign-in on its account', async ({ createStore }) => {
  localStorage.clear();
  const { store, client } = createStore({ delayMs: 0, uninstalled: true, freeAgent: true });
  store.attach(client);
  await store.connect();
  mounted = mount(ConnectFlow, { target: document.body, props: { store } });
  store.openConnect('opencode-v2');
  flushSync();
  (document.querySelector('[data-testid=connect-sign-in-more]') as HTMLButtonElement).click();
  await expect.poll(() => store.loginTerminals).toEqual(['a-opencode-v2']);
});

test('the first-run dialog can link an existing Gemini Enterprise session without a download or a second login', async ({ createStore }) => {
  localStorage.clear();
  const { store, client } = createStore({ delayMs: 0, uninstalled: true });
  store.attach(client);
  await store.connect();
  mounted = mount(ConnectFlow, { target: document.body, props: { store } });
  store.openConnect('antigravity');
  flushSync();
  expect(document.querySelector('[data-testid=connect-install]')?.textContent).toContain('Sign in with Google');
  document.querySelector<HTMLButtonElement>('[data-testid=antigravity-reuse]')!.click();
  await expect.poll(() => document.querySelector('[data-testid=connect-use]')).not.toBeNull();
  expect(store.loginTerminals).toEqual([]);
  expect(store.installOf('antigravity')?.state).toBe('absent');
  const [linked] = store.accountsOf('antigravity');
  expect(linked?.isolationDir).toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=connect-use]')!.click();
  expect(store.defaultChoice()).toMatchObject({ providerId: 'antigravity', accountId: linked!.id });
});

test('an agent that runs only through Douane sends you to Douane, then closes', async ({ createStore }) => {
  localStorage.clear();
  const { store, client } = createStore({ delayMs: 0 });
  store.attach(client);
  await store.connect();
  const shown = vi.spyOn(store, 'showSettings');
  mounted = mount(ConnectFlow, { target: document.body, props: { store } });
  store.openConnect('dsh');
  flushSync();
  const step = document.querySelector('[data-testid=connect-step]');
  expect(step?.getAttribute('data-step')).toBe('gateway');
  expect(step?.textContent).toContain('DeepSeek Harness runs only through Douane.');
  // Nothing of its own to sign in to or check again: the one way on is the gateway.
  expect([...step!.querySelectorAll('button')].map((button) => button.getAttribute('data-testid'))).toEqual(['connect-gateway']);
  (step!.querySelector('[data-testid=connect-gateway]') as HTMLButtonElement).click();
  flushSync();
  expect(store.connectDialog).toBeNull();
  expect(shown).toHaveBeenCalledWith('accounts', 'subscription-proxy', { flash: true });
});

test('Check again says what it found when nothing changed, and says it again at each press', async ({ ready }) => {
  const { store } = await ready();
  store.providers = store.providers.map(p => p.id === 'claude' ? { ...p, available: false } : p);
  store.installStates.claude = undefined as never;
  store.reloadProviders = vi.fn(async () => true);
  mounted = mount(ConnectFlow, { target: document.body, props: { store } });
  store.openConnect('claude');
  flushSync();
  expect(document.querySelector('[data-testid=connect-step]')?.getAttribute('data-step')).toBe('manual');
  const said = () => document.querySelector('[data-testid=connect-checked]');
  expect(said()?.getAttribute('role')).toBe('status');
  expect(said()?.textContent?.trim()).toBe('');
  const check = () => document.querySelector<HTMLButtonElement>('[data-testid=connect-check]')!;
  check().click();
  await expect.poll(() => said()?.textContent?.trim()).toBe('Boite still does not find Claude on this machine.');
  const before = said()!.firstElementChild;
  check().click();
  await expect.poll(() => said()?.firstElementChild !== before && said()?.textContent?.trim()).toBe('Boite still does not find Claude on this machine.');
  // A check that failed says so elsewhere: it found nothing either way.
  store.reloadProviders = vi.fn(async () => false);
  check().click();
  await expect.poll(() => said()?.textContent?.trim()).toBe('');
});
