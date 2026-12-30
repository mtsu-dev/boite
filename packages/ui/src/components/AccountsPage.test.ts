import { afterEach, expect, vi } from 'vitest';
import { test } from '../test/fake-client';
import { flushSync, mount, unmount } from 'svelte';
import type { Account, ProviderSummary } from '@boite/contracts';
import AccountsPage from './AccountsPage.svelte';
import { confirm } from '../lib/confirm.svelte';
import { nextAccountLabel, setupStep } from '../lib/provider-setup';
import { fakePolicy } from '../lib/fake-client/policy';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { confirm.answer(false); if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; });

const row = (id: string) => document.querySelector(`[data-testid="provider-settings"][data-provider-id="${id}"]`);

function press(parent: Element | null, id: string) {
  parent!.querySelector<HTMLButtonElement>(`[data-testid="${id}"]`)!.click();
  flushSync();
}

test('missing providers offer their managed install or setup guide', async ({ createStore }) => {
  const { store, client } = createStore({});
  await client.connect();
  const { loaded } = await client.call('providers.list', {});
  store.providers = loaded.map(provider => ({ ...provider, available: false, executable: null }));
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  expect(row('antigravity')?.querySelector('[data-testid=install-start]')).toBeNull();
  press(row('antigravity'), 'provider-connect');
  press(row('claude'), 'provider-connect');
  expect(row('antigravity')?.getAttribute('data-step')).toBe('install');
  expect(row('antigravity')?.querySelector('[data-testid="install-start"]')).not.toBeNull();
  expect(row('antigravity')?.querySelector('[data-testid="provider-sign-in"]')).toBeNull();
  // This one has its own installer: the guide, and a way to look again.
  expect(row('claude')?.getAttribute('data-step')).toBe('manual');
  expect(row('claude')?.querySelector('a')?.getAttribute('href')).toContain('code.claude.com');
  expect(row('claude')?.querySelector('[data-testid="providers-refresh"]')).not.toBeNull();
  expect(document.querySelector('[data-testid=provider-settings] button:disabled')).toBeNull();
  expect(row('antigravity')?.querySelector('[data-testid=antigravity-cli]')).not.toBeNull();
  expect(row('claude')?.querySelector('[data-testid=provider-advanced]')).not.toBeNull();
});

const provider = (patch: Partial<ProviderSummary>): ProviderSummary => ({
  id: 'claude', name: 'Claude', shortName: 'Claude', protocol: 'claude-sdk', source: 'shipped', available: true,
  executable: 'claude.exe', models: [], login: { kind: 'command' }, alwaysIsolated: false, install: null,
  capabilities: { approvals: true, hooks: false, checkpoint: false, images: true, planMode: true, resume: true },
  ...patch
});
const account = (patch: Partial<Account>): Account => ({
  id: 'a1', providerId: 'claude', label: 'Default', isolationDir: null, status: 'ok', identity: null, createdAt: 0, ...patch
});
const idle = () => false;

test('a disabled provider without accounts or a sign-in method has no empty account section', async ({ ready }) => {
  const { store } = await ready();
  store.providers = [provider({ enabled: false, login: false })];
  store.accounts = [];
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  press(row('claude'), 'provider-details-toggle');
  expect(row('claude')?.querySelector('[data-testid=provider-advanced]')).not.toBeNull();
  expect(row('claude')?.textContent).not.toContain('My accounts');
});

test('setupStep names one step, install first, then sign-in, then ready', () => {
  const absent = { state: 'absent', version: '1', archiveBytes: 10 } as const;
  const installed = { state: 'installed', version: '1', available: '1', installedAt: 0 } as const;
  expect(setupStep(provider({ available: false, install: absent }), absent, [], idle)).toBe('install');
  expect(setupStep(provider({ available: false }), null, [], idle)).toBe('manual');
  expect(setupStep(provider({ available: false, install: installed }), installed, [], idle)).toBe('repair');
  // An agent the user installed on their own is there whatever Boite's release says.
  expect(setupStep(provider({ install: absent }), absent, [account({})], idle)).toBe('ready');
  expect(setupStep(provider({}), null, [account({ status: 'unauthenticated' })], idle)).toBe('sign-in');
  expect(setupStep(provider({ login: false }), null, [account({ status: 'unauthenticated' })], idle)).toBe('external');
  expect(setupStep(provider({}), null, [account({ status: 'unauthenticated' })], () => true)).toBe('signing-in');
});

test('an added account is named after its provider, numbered from the second', () => {
  expect(nextAccountLabel(provider({}), [account({})])).toBe('Claude');
  expect(nextAccountLabel(provider({}), [account({ label: 'Claude' })])).toBe('Claude 2');
});

test('provider settings leave model selection to the composer', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  const model = {
    id: 'gemini-4-neon', name: 'Gemini 4 Neon', aliases: [{ id: 'gemini-4-neon-xhigh', effort: 'xhigh' }],
    effort: { default: 'low', levels: [{ id: 'low', label: 'Low' }, { id: 'xhigh', label: 'Extra high' }] },
  };
  store.providers = [provider({ id: 'antigravity', protocol: 'acp', models: [model] })];
  store.accounts = [account({ id: 'a-antigravity', providerId: 'antigravity' })];
  vi.spyOn(store, 'probeModels').mockResolvedValue(undefined);
  vi.spyOn(store, 'catalogHas').mockReturnValue(true);
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  row('antigravity')!.querySelector<HTMLButtonElement>('[data-testid=provider-details-toggle]')!.click();
  flushSync();
  row('antigravity')!.querySelector<HTMLButtonElement>('[data-testid=provider-advanced]')!.click();
  flushSync();
  expect(document.querySelector('[data-testid=model-default]')).toBeNull();
});

test('checking a signed-out account reports its connection without probing models', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const signedOut = await store.addAccount({ providerId: 'codex', label: 'Signed out' });
  const calls = vi.spyOn(client, 'call');
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  (row('codex')!.querySelector('[data-testid="provider-details-toggle"]') as HTMLButtonElement).click();
  flushSync();
  const target = document.querySelector(`[data-testid="account-row"][data-account-id="${signedOut!.id}"]`)!;
  press(target, 'account-options');
  (target.querySelector('[data-testid="account-verify"]') as HTMLButtonElement).click();
  await vi.waitFor(() => expect(target.querySelector('[role="status"]')?.textContent).toContain('not signed in'));
  expect(calls.mock.calls.some(([method]) => method === 'providers.probe')).toBe(false);
  expect(calls.mock.calls.some(([method, params]) => method === 'accounts.check' && 'refresh' in params && params.refresh === true)).toBe(true);

});

test('Add another account keeps no account when its sign-in cannot start', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const before = store.accountsOf('claude').map(entry => entry.id);
  const original = client.call.bind(client);
  const calls: string[] = [];
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    calls.push(method);
    if (method === 'accounts.login') throw new Error('the login command did not start');
    return original(method, params as never) as never;
  });
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  (row('claude')!.querySelector('[data-testid="provider-details-toggle"]') as HTMLButtonElement).click();
  flushSync();
  (row('claude')!.querySelector('[data-testid="account-add"]') as HTMLButtonElement).click();
  await vi.waitFor(() => expect(calls).toContain('accounts.login'));
  await vi.waitFor(() => expect(row('claude')!.querySelector('[data-testid="account-add"]')!.hasAttribute('disabled')).toBe(false));
  expect(store.accountsOf('claude').map(entry => entry.id)).toEqual(before);
  expect((await original('accounts.list', {})).filter(entry => entry.providerId === 'claude').map(entry => entry.id)).toEqual(before);
});

test('accounts keep their chosen name and reveal the email on demand', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  store.providers = [provider({})];
  store.accounts = [account({ identity: 'work@example.com' })];
  const rename = vi.spyOn(store, 'renameAccount').mockResolvedValue(true);
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  (row('claude')!.querySelector('[data-testid="provider-details-toggle"]') as HTMLButtonElement).click();
  flushSync();
  expect(document.querySelector('h3')?.textContent).toBe('Default');
  const email = document.querySelector('[data-testid="account-email"]') as HTMLButtonElement;
  expect(email.getAttribute('aria-pressed')).toBe('false');
  email.click(); flushSync();
  expect(email.classList.contains('revealed')).toBe(true);
  press(row('claude'), 'account-options');
  (document.querySelector('[data-testid="account-rename"]') as HTMLButtonElement).click(); flushSync();
  const input = document.querySelector('[data-testid="account-name"]') as HTMLInputElement;
  input.value = 'Work'; input.dispatchEvent(new Event('input', { bubbles: true }));
  input.form!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
  await vi.waitFor(() => expect(rename).toHaveBeenCalledWith('a1', 'Work'));

});

test('a missing agent behind a gateway offers installation without a personal or CLI sign-in', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  store.settings = await client.call('subscriptionProxy.configure', { subscriptionProxy: {
    enabled: true, kind: 'douane', baseUrl: 'https://gateway.test/v1', dashboardUrl: 'https://gateway.test/admin/'
  } });
  const signIn = vi.spyOn(store, 'loginAccount');
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  const agent = () => row('antigravity');
  expect(agent()?.getAttribute('data-step')).toBe('install');
  press(agent(), 'provider-connect');
  expect(agent()?.querySelector('[data-testid=account-gateway]')?.textContent).toContain('Douane');
  expect(agent()?.querySelector('[data-testid=install-start]')?.textContent?.trim()).toBe('Install');
  expect(agent()?.querySelector('[data-testid=antigravity-cli]')).toBeNull();
  expect(agent()?.textContent).not.toContain('Sign in with Google');
  press(agent(), 'install-start');
  await vi.waitFor(() => expect(agent()?.getAttribute('data-step')).toBe('ready'), { timeout: 6000 });
  expect(signIn).not.toHaveBeenCalled();
  expect(agent()?.textContent).toContain('via Douane');
});

test('one press installs an agent and then signs in, though its program answers before the install is over', async ({ ready }) => {
  const { store, client } = await ready();
  const release = { version: '2.0.0', operationId: 'inst_1' };
  const absent = provider({ available: false, executable: null, install: { state: 'absent', version: '2.0.0', archiveBytes: 10 } });
  store.providers = [absent];
  store.installStates = { claude: absent.install! };
  store.accounts = [account({ status: 'unauthenticated' })];
  vi.spyOn(store, 'installProvider').mockResolvedValue(true);
  const signIn = vi.spyOn(store, 'loginAccount').mockResolvedValue(true);
  const heard = vi.spyOn(client, 'on');
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  press(row('claude'), 'provider-connect');
  press(row('claude'), 'install-start');
  const extracting = provider({ install: { state: 'extracting', ...release } });
  store.providers = [extracting];
  store.installStates = { claude: extracting.install! };
  for (const [event, handler] of heard.mock.calls) if (event === 'providers.updated') (handler as (sent: unknown) => void)({ loaded: [extracting], rejected: [] });
  flushSync();
  expect(signIn).not.toHaveBeenCalled();
  store.installStates = { claude: { state: 'installed', version: '2.0.0', installedAt: 1, available: '2.0.0' } };
  flushSync();
  await vi.waitFor(() => expect(signIn).toHaveBeenCalledOnce());
});

test('a proxied provider shows only the gateway account, without actions, and its local accounts come back', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  await store.reload();
  const douane = { enabled: true, kind: 'douane' as const, baseUrl: 'http://gateway.test:8787', dashboardUrl: 'http://gateway.test:8787/admin/#quotas' };
  store.settings = await client.call('subscriptionProxy.configure', { subscriptionProxy: douane });
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  expect(row('claude')?.textContent).toContain('Ready · via Douane');
  // Grok is served by Douane alone: behind CLIProxyAPI it keeps its own accounts.
  expect(row('grok')?.textContent).toContain('Ready · via Douane');
  store.settings = await client.call('subscriptionProxy.configure', { subscriptionProxy: { ...douane, kind: 'cliproxyapi' } });
  flushSync();
  expect(row('claude')?.textContent).toContain('Ready · via CLIProxyAPI');
  expect(row('grok')?.textContent).not.toContain('via CLIProxyAPI');
  store.settings = await client.call('subscriptionProxy.configure', { subscriptionProxy: douane });
  flushSync();
  (row('claude')!.querySelector('[data-testid="provider-details-toggle"]') as HTMLButtonElement).click();
  flushSync();
  const gateway = row('claude')!.querySelector('[data-testid="account-gateway"]')!;
  expect(gateway.querySelector('h3')!.textContent).toBe('Douane');
  expect(gateway.textContent).toContain('http://gateway.test:8787');
  expect(gateway.querySelector('button')).toBeNull();
  for (const testId of ['account-row', 'account-rename', 'account-verify', 'account-remove', 'account-add', 'account-use-cli'])
    expect(row('claude')!.querySelector(`[data-testid="${testId}"]`), testId).toBeNull();

  store.settings = await client.call('subscriptionProxy.configure', { subscriptionProxy: { ...douane, enabled: false } });
  flushSync();
  expect(row('claude')!.querySelector('[data-testid="account-gateway"]')).toBeNull();
  expect([...row('claude')!.querySelectorAll('[data-testid="account-row"]')].map(entry => entry.getAttribute('data-account-id'))).toEqual(['a-claude-main', 'a-claude-side']);
  expect(row('claude')!.querySelector('[data-testid="account-add"]')).not.toBeNull();
});
test('DeepSeek Harness asks for Douane, opens its card, and reads ready once Douane serves it', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  await store.reload();
  const shown = vi.spyOn(store, 'showSettings');
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  // No sign-in of its own and no app to check again: one step, the gateway.
  expect(row('dsh')?.getAttribute('data-step')).toBe('gateway');
  expect(row('dsh')?.querySelector('[data-testid="provider-needs"]')?.textContent).toBe('Needs a subscription with DeepSeek in Douane.');
  press(row('dsh'), 'provider-gateway');
  expect(shown).toHaveBeenCalledWith('accounts', 'subscription-proxy', { flash: true });
  press(row('dsh'), 'provider-details-toggle');
  expect(row('dsh')?.textContent).toContain('Needs Douane');
  expect(row('dsh')?.querySelector('[data-testid="provider-gateway"]')).not.toBeNull();
  for (const testId of ['provider-sign-in', 'providers-refresh', 'provider-connect', 'provider-methods']) expect(row('dsh')?.querySelector(`[data-testid="${testId}"]`), testId).toBeNull();
  // The step lands on the gateway card of this very page.
  expect(document.getElementById('settings-subscription-proxy')?.classList.contains('proxy-settings')).toBe(true);

  const douane = { enabled: true, kind: 'douane' as const, baseUrl: 'https://gateway.test/v1', dashboardUrl: 'https://gateway.test/admin/' };
  store.settings = await client.call('subscriptionProxy.configure', { subscriptionProxy: douane });
  flushSync();
  expect(row('dsh')?.textContent).toContain('Ready · via Douane');
  expect(row('dsh')?.querySelector('[data-testid="provider-gateway"]')).toBeNull();
  // CLIProxyAPI does not serve it: the step comes back.
  store.settings = await client.call('subscriptionProxy.configure', { subscriptionProxy: { ...douane, kind: 'cliproxyapi' } });
  flushSync();
  expect(row('dsh')?.getAttribute('data-step')).toBe('gateway');
});
const toggle = (id: string) => document.querySelector<HTMLInputElement>(`[data-testid="provider-enabled"][data-provider-id="${id}"]`)!;

test('Muse recognizes the native Meta pool and restores Sign in when Douane is disabled', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  await store.reload();
  const muse = store.accounts.find(account => account.providerId === 'muse')!;
  store.accounts = store.accounts.map(account => account.id === muse.id ? { ...account, status: 'unauthenticated' } : account);
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  expect(row('muse')?.querySelector('[data-testid=provider-connect]')?.textContent).toContain('Sign in');
  const douane = { enabled: true, kind: 'douane' as const, baseUrl: 'https://gateway.test/v1', dashboardUrl: 'https://gateway.test/admin/' };
  store.settings = await client.call('subscriptionProxy.configure', { subscriptionProxy: douane });
  flushSync();
  expect(row('muse')?.textContent).toContain('Ready · via Douane');
  expect(store.accountsOf('muse')).toEqual([expect.objectContaining({ id: muse.id, label: 'Douane', status: 'ok' })]);
  expect(store.accounts.find(account => account.id === muse.id)?.status).toBe('unauthenticated');
  store.settings = await client.call('subscriptionProxy.configure', { subscriptionProxy: { ...douane, enabled: false } });
  flushSync();
  expect(row('muse')?.querySelector('[data-testid=provider-connect]')?.textContent).toContain('Sign in');
  store.settings = await client.call('subscriptionProxy.configure', { subscriptionProxy: { ...douane, kind: 'cliproxyapi' } });
  flushSync();
  expect(store.gatewayOf('muse')).toBeNull();
  expect(row('muse')?.querySelector('[data-testid=provider-connect]')?.textContent).toContain('Sign in');
});
test('a provider still to set up says what it needs, and a ready one no longer does', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  await store.reload();
  const codex = store.accounts.filter(account => account.providerId === 'codex').map(account => account.id);
  store.accounts = store.accounts.map(account => codex.includes(account.id) ? { ...account, status: 'unauthenticated' } : account);
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  expect(row('codex')?.querySelector('[data-testid=provider-connect]')?.textContent).toContain('Sign in');
  expect(row('codex')?.querySelector('[data-testid="provider-needs"]')?.textContent).toBe('Needs a ChatGPT plan or an OpenAI API key.');
  expect(row('claude')?.textContent).toContain('Ready');
  expect(row('claude')?.querySelector('[data-testid="provider-needs"]')).toBeNull();
  // Installed, signed in or not, it is offered already.
  expect(row('codex')?.querySelector('[data-testid=provider-offered]')).toBeNull();
  expect(row('claude')?.querySelector('[data-testid=provider-offered]')).toBeNull();
});
const group = (id: string) => row(id)?.parentElement?.getAttribute('data-testid');

test('the switch turns a provider off through providers.setEnabled and its row moves to Turned off', async ({ ready }) => {
  const { store, client } = await ready();
  const call = vi.spyOn(client, 'call');
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  expect(group('claude')).toBe('providers-connected');
  press(row('claude'), 'provider-details-toggle');
  press(row('claude'), 'provider-advanced');
  expect(toggle('claude').checked).toBe(true);
  expect(toggle('claude').getAttribute('role')).toBe('switch');

  toggle('claude').click();
  await vi.waitFor(() => expect(group('claude')).toBe('providers-off'));
  expect(call).toHaveBeenCalledWith('providers.setEnabled', { providerId: 'claude', enabled: false });
  expect(row('claude')?.getAttribute('data-enabled')).toBe('false');
  expect(row('claude')?.querySelector('[data-testid="provider-state"]')?.textContent).toContain('Turned off');
  // Off, the row offers no way in: only the switch that brings it back.
  expect(row('claude')?.querySelector('[data-testid="provider-sign-in"], [data-testid="install-start"], [data-testid="provider-setup"]')).toBeNull();

  toggle('claude').click();
  await vi.waitFor(() => expect(group('claude')).toBe('providers-connected'));
  expect(call).toHaveBeenLastCalledWith('providers.setEnabled', { providerId: 'claude', enabled: true });
});

test('OpenCode shows its replacement and leads with it unless only the obsolete version is signed in', async ({ ready }) => {
  const { store } = await ready();
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  expect(group('opencode')).toBe('providers-connected');
  expect(row('opencode-v2')).toBeNull();
  row('opencode')!.querySelector<HTMLButtonElement>('[data-testid="provider-details-toggle"]')!.click();
  flushSync();
  const members = () => Array.from(row('opencode')!.querySelectorAll<HTMLElement>('[data-testid="provider-member"]'));
  expect(members().map((member) => member.dataset.providerId)).toEqual(['opencode-v2', 'opencode']);
  expect(toggle('opencode-v2').checked).toBe(true);
  expect(members()[0]?.querySelector('[data-testid="provider-experimental"], [data-testid="provider-obsolete"]')).toBeNull();
  expect(members()[1]?.querySelector('[data-testid="provider-obsolete"]')?.textContent).toBe('Obsolete');
  members()[1]?.querySelector<HTMLButtonElement>('[data-testid="provider-replacement"]')!.click();
  await vi.waitFor(() => expect(row('opencode')?.querySelector('[data-testid="provider-replacement-text"]')?.textContent).toContain('Replaced by OpenCode 2'));

  store.accounts = store.accounts.filter((entry) => entry.providerId !== 'opencode-v2');
  flushSync();
  expect(members().map((member) => member.dataset.providerId)).toEqual(['opencode', 'opencode-v2']);

  // Neither signed in: the row offers the current version's sign-in, not the obsolete one's.
  store.accounts = store.accounts.filter((entry) => entry.providerId !== 'opencode');
  flushSync();
  expect(members().map((member) => member.dataset.providerId)).toEqual(['opencode-v2', 'opencode']);
});


test('Gemini Enterprise uses the local CLI before any managed install, with a path retry and no duplicate', async ({ ready }) => {
  const { store, client } = await ready();
  const call = vi.spyOn(client, 'call');
  const add = vi.spyOn(store, 'addAccount').mockImplementationOnce(async (_, failed) => { failed?.('Missing agy'); return null; });
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  const useCli = () => row('antigravity')?.querySelector<HTMLButtonElement>('[data-testid=antigravity-cli]');
  expect(useCli()).toBeNull();
  press(row('antigravity'), 'provider-connect');
  expect(useCli()?.textContent).toContain('Connect my work account');
  useCli()!.click();
  await vi.waitFor(() => expect(row('antigravity')?.textContent).toContain('Missing agy'));
  expect(add).toHaveBeenCalledWith(expect.objectContaining({ providerId: 'antigravity', antigravityCli: 'agy' }), expect.any(Function));
  const path = row('antigravity')!.querySelector<HTMLInputElement>('[data-testid=antigravity-path]')!;
  path.value = 'C:/Work Tools/agy.exe';
  path.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  useCli()!.click();
  await vi.waitFor(() => expect(row('antigravity')?.getAttribute('data-step')).toBe('signing-in'));
  const work = store.accountsOf('antigravity').find(a => a.isolationDir === null)!;
  expect(store.loginTerminals).toContain(work.id);
  expect(row('antigravity')?.textContent).toContain('Choose Gemini Enterprise');
  store.hideLoginTerminal(work.id);
  flushSync();
  expect(call).toHaveBeenCalledWith('accounts.add', expect.objectContaining({ providerId: 'antigravity', antigravityCli: path.value }));
  expect(useCli()).toBeNull();
  expect(row('antigravity-enterprise')).toBeNull();
  const accounts = store.accountsOf('antigravity').filter(a => a.isolationDir === null);
  expect(accounts).toHaveLength(1);
  expect(row('antigravity')?.textContent).toContain('Gemini Enterprise');
  press(row('antigravity'), 'account-add');
  expect(row('antigravity')?.querySelector('[data-testid=install-start]')).toBeTruthy();
  await store.removeAccount(accounts[0]!.id);
  await vi.waitFor(() => expect(useCli()).toBeTruthy());
  expect(row('antigravity')?.getAttribute('data-step')).toBe('install');
});

test('a machine without a managed Antigravity release can still use the CLI', async ({ ready }) => {
  const { store } = await ready();
  store.providers = store.providers.map(p => p.id === 'antigravity' ? { ...p, install: null, available: false } : p);
  delete store.installStates.antigravity;
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  press(row('antigravity'), 'provider-connect');
  expect(row('antigravity')?.getAttribute('data-step')).toBe('manual');
  expect(row('antigravity')?.querySelector('[data-testid=antigravity-cli]')).not.toBeNull();
  expect(row('antigravity')?.querySelector('[data-testid=install-start]')).toBeNull();
});

test('the Antigravity policy also controls the CLI account', async ({ ready }) => {
  const { store } = await ready({ policy: fakePolicy({ providers: { allow: ['codex'] } }) });
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  expect(row('antigravity')?.getAttribute('data-enabled')).toBe('false');
  expect(row('antigravity')?.querySelector('[data-testid=antigravity-cli]')).toBeNull();
});

test('a local ACP command is added from its form, a refused field is marked, and the provider leaves from its details', async ({ ready }) => {
  const { store, client } = await ready();
  const call = vi.spyOn(client, 'call');
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  const field = <T extends HTMLElement>(id: string) => document.querySelector<T>(`[data-testid="${id}"]`)!;
  const type = (input: HTMLInputElement, value: string) => { input.value = value; input.dispatchEvent(new Event('input', { bubbles: true })); flushSync(); };

  field('local-acp-open').click();
  flushSync();
  // Add provider stays pressable on an empty form and says which field to fill, focused.
  expect(field<HTMLButtonElement>('local-acp-save').disabled).toBe(false);
  field('local-acp-save').click();
  flushSync();
  expect(field('local-acp-error').textContent).toBe('Fill in Name.');
  expect(field('local-acp-name').getAttribute('aria-invalid')).toBe('true');
  expect(document.activeElement).toBe(field('local-acp-name'));
  type(field('local-acp-name'), 'Echo');
  // A value the webview holds before its input event reached the form still counts: the save below gets past Command.
  field<HTMLInputElement>('local-acp-command').value = 'my-agent';
  field('local-acp-add-arg').click();
  flushSync();
  type(field('local-acp-arg'), '--profile');
  field('local-acp-add-arg').click();
  flushSync();
  type(document.querySelectorAll<HTMLInputElement>('[data-testid="local-acp-arg"]')[1]!, 'two words');
  field('local-acp-add-env').click();
  flushSync();
  type(field('local-acp-env-key'), 'AGENT_MODE');
  type(field('local-acp-env-value'), 'acp');

  // A name another provider uses: the core names the field and the form keeps what was typed.
  field('local-acp-save').click();
  await vi.waitFor(() => expect(document.querySelector('[data-testid="local-acp-error"]')?.textContent ?? '').not.toMatch(/^(Fill in Name\.)?$/));
  expect(field('local-acp-name').getAttribute('aria-invalid')).toBe('true');
  expect(field('local-acp-command').getAttribute('aria-invalid')).toBe('false');
  expect(field<HTMLInputElement>('local-acp-command').value).toBe('my-agent');

  // A value typed without its name reaches the core, which marks that row, rather than vanishing from the request.
  type(field('local-acp-name'), 'My Agent');
  field('local-acp-add-env').click();
  flushSync();
  const unnamed = () => document.querySelectorAll<HTMLInputElement>('[data-testid="local-acp-env-key"]')[1]!;
  type(document.querySelectorAll<HTMLInputElement>('[data-testid="local-acp-env-value"]')[1]!, 'orphan');
  field('local-acp-save').click();
  await vi.waitFor(() => expect(unnamed().getAttribute('aria-invalid')).toBe('true'));
  // The marked input points at the refusal, so a screen reader reads why when the row is focused again.
  expect(unnamed().getAttribute('aria-describedby')).toBe(field('local-acp-error').id);
  expect(field('local-acp-env-key').getAttribute('aria-invalid')).toBe('false');
  expect(field('local-acp-env-key').hasAttribute('aria-describedby')).toBe(false);
  expect(row('my-agent')).toBeNull();

  type(unnamed(), 'EXTRA');
  field('local-acp-save').click();
  await vi.waitFor(() => expect(row('my-agent')).not.toBeNull());
  expect(call).toHaveBeenCalledWith('providers.addLocal', {
    name: 'My Agent', command: 'my-agent', args: ['--profile', 'two words'], env: { AGENT_MODE: 'acp', EXTRA: 'orphan' }
  });
  await vi.waitFor(() => expect(field('local-acp-added').textContent).toBe('My Agent added'));
  expect(document.querySelector('[data-testid="local-acp-name"]')).toBeNull();

  row('my-agent')!.querySelector<HTMLButtonElement>('[data-testid="provider-details-toggle"]')!.click();
  flushSync();
  row('my-agent')!.querySelector<HTMLButtonElement>('[data-testid="local-acp-remove"]')!.click();
  await vi.waitFor(() => expect(confirm.current?.title).toBe('Remove My Agent?'));
  confirm.answer(true);
  await vi.waitFor(() => expect(row('my-agent')).toBeNull());
  expect(call).toHaveBeenCalledWith('providers.removeLocal', { providerId: 'my-agent' });
  // A provider that ships with Boite has nothing to remove.
  expect(row('claude')?.querySelector('[data-testid="local-acp-remove"]')).toBeNull();
});

test('every account keeps secondary actions in its menu, with sign-in visible for a signed-out account', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  store.providers = [provider({})];
  store.accounts = [account({}), account({ id: 'a2', label: 'Second seat', isolationDir: 'C:/seat', status: 'unauthenticated' })];
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  (row('claude')!.querySelector('[data-testid="provider-details-toggle"]') as HTMLButtonElement).click();
  flushSync();
  const cards = [...row('claude')!.querySelectorAll('[data-testid="account-row"]')];
  expect(cards.length).toBeGreaterThan(1);
  for (const card of cards) {
    expect(card.querySelector('[data-testid=account-options]')).not.toBeNull();
    expect(card.querySelector('[data-testid=account-remove]')).toBeNull();
    expect(card.querySelector('.account-line h3')).not.toBeNull();
    const login = card.querySelector('[data-testid="account-login"]');
    if (login) expect(login.closest('.account-line')).not.toBeNull();
  }
  press(cards[1]!, 'account-options');
  expect([...cards[1]!.querySelectorAll('[role=menuitem]')].map(button => button.getAttribute('data-testid')))
    .toEqual(['account-rename', 'account-verify', 'account-remove']);
  expect(cards[1]!.querySelector('.account-line [data-testid="account-login"]')?.textContent).toContain('Sign in');
});

test('an agent that runs free models with no account reads ready, with its sign-in beside the row', async ({ createStore }) => {
  const { store, client } = createStore({ delayMs: 0, uninstalled: true, freeAgent: true });
  store.attach(client);
  await store.connect();
  mounted = mount(AccountsPage, { target: document.body, props: { store } });
  flushSync();
  // The OpenCode family row speaks for OpenCode 2, the member that runs.
  expect(row('opencode')?.getAttribute('data-step')).toBe('ready');
  expect(row('opencode')?.querySelector('[data-testid=provider-state]')?.textContent?.trim()).toBe('Ready · free models');
  expect(row('opencode')?.querySelector('[data-testid=provider-sign-in-more]')).not.toBeNull();
  expect(row('opencode')?.querySelector('[data-testid=provider-sign-in]')).toBeNull();
  expect(row('opencode')?.querySelector('[data-testid=provider-needs]')).toBeNull();
});
