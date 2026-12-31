import { beforeAll, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { RpcErrorCode } from '@boite/contracts';
import McpConnect from '../components/McpConnect.svelte';
import { RpcFailure } from '../lib/client';
import { FakeClient } from '../lib/fake-client';
import { Store, store } from '../lib/store.svelte';
import { mountOnFake, test, waitFor } from '../test/app';

vi.mock('@tauri-apps/plugin-opener', () => import('../test/opener'));

// Settings is compiled when it is first shown: on a cold runner that takes longer than a scenario waits.
beforeAll(async () => { await import('../components/SettingsShell.svelte'); }, 120_000);

const installed = '[data-testid=mcp-installed]';
const form = '[data-testid=mcp-form]';
const text = (selector: string): string => document.querySelector(selector)?.textContent ?? '';
const click = (selector: string): void => document.querySelector<HTMLElement>(selector)!.click();

test('MCP settings follow fake-core changes, render test tools and keep saved credentials masked', async ({ app: _app }) => {
  const client = store.client!;
  const savedHeaders: Record<string, string | null | undefined>[] = [];
  let failNextToggle = false;
  const origCall = client.call.bind(client);
  client.call = ((method: string, params: Record<string, unknown>) => {
    if (method === 'mcp.save') savedHeaders.push((params.secretHeaders as Record<string, string | null | undefined>) ?? {});
    if (method === 'mcp.toggle' && failNextToggle) {
      failNextToggle = false;
      return Promise.reject(new Error('transient toggle failure'));
    }
    return origCall(method as never, params as never);
  }) as typeof client.call;
  store.showSettings('mcp');
  flushSync();
  await waitFor(() => !!document.querySelector('[data-testid=mcp-catalog]'));
  expect(document.querySelectorAll('[data-testid=mcp-catalog] .preset')).toHaveLength(12);
  expect(document.querySelector('[aria-label="Add Gmail"]')).not.toBeNull();
  click('[aria-label="Add GitHub"]');
  await waitFor(() => !!document.querySelector(form));
  const secret = document.querySelector<HTMLInputElement>(form + ' input[type=password]')!;
  expect(secret.placeholder).toContain('Bearer');
  secret.value = 'synthetic-ui-credential';
  secret.dispatchEvent(new Event('input', { bubbles: true }));
  click(form + ' button[type=submit]');
  await waitFor(() => text(installed).includes('GitHub'));
  expect(document.querySelector(form)).toBeNull();
  expect(savedHeaders[0]).toEqual({ Authorization: 'Bearer synthetic-ui-credential' });
  const { servers } = await client.call('mcp.list', {});
  expect(servers[0]).toMatchObject({ id: 'github', transport: 'http', secretHeaderKeys: ['Authorization'], headers: {} });
  expect(JSON.stringify(servers)).not.toContain(secret.value);
  // Saved new, it is tested at once.
  await waitFor(() => text('[data-testid=mcp-probe]').includes('example_tool'));
  expect(text('[data-testid=mcp-probe] summary')).toContain('1 tool');
  const actions = [...document.querySelectorAll<HTMLButtonElement>(installed + ' .server-actions button')];
  actions.find(button => button.textContent?.includes('Edit'))!.click();
  await waitFor(() => text(form).includes('Saved'));
  expect(document.querySelector<HTMLInputElement>(form + ' input[type=password]')?.value).toBe('');
  await client.call('mcp.toggle', { id: 'github', enabled: false });
  await waitFor(() => document.querySelector<HTMLInputElement>(installed + ' [role=switch]')?.checked === false);
  click(form + ' button[type=submit]');
  await waitFor(() => !document.querySelector(form));
  expect((await client.call('mcp.list', {})).servers[0]).toMatchObject({ enabled: false, secretHeaderKeys: ['Authorization'] });
  // Pasting an already-prefixed Bearer token does not double-prefix it.
  click('[aria-label="Add GitHub"]');
  await waitFor(() => text(form).includes('GitHub 2'));
  const prefixedSecret = document.querySelector<HTMLInputElement>(form + ' input[type=password]')!;
  prefixedSecret.value = 'Bearer already-prefixed-token';
  prefixedSecret.dispatchEvent(new Event('input', { bubbles: true }));
  click(form + ' button[type=submit]');
  await waitFor(() => text(installed).includes('GitHub 2'));
  expect(savedHeaders.at(-1)).toEqual({ Authorization: 'Bearer already-prefixed-token' });
  // Editing an installed HTTP server still prefixes a bare token with its scheme.
  [...document.querySelectorAll<HTMLButtonElement>(installed + ' .server-actions button')]
    .find(button => button.textContent?.includes('Edit'))!.click();
  await waitFor(() => text(form).includes('Saved'));
  const editedSecret = document.querySelector<HTMLInputElement>(form + ' input[type=password]')!;
  editedSecret.value = 'ghp_rotated_raw_token';
  editedSecret.dispatchEvent(new Event('input', { bubbles: true }));
  click(form + ' button[type=submit]');
  await waitFor(() => !document.querySelector(form));
  expect(savedHeaders.at(-1)).toEqual({ Authorization: 'Bearer ghp_rotated_raw_token' });
  await client.call('mcp.remove', { id: 'github-2' });
  await waitFor(() => !text(installed).includes('GitHub 2'));
  // A transient page-level error clears after the next successful action.
  failNextToggle = true;
  click(installed + ' [role=switch]');
  await waitFor(() => text('[data-testid=mcp-page] [role=alert]').includes('transient toggle failure'));
  click(installed + ' [role=switch]');
  await waitFor(() => !document.querySelector('[data-testid=mcp-page] [role=alert]'));
  [...document.querySelectorAll<HTMLButtonElement>(installed + ' .server-actions button')]
    .find(button => button.textContent?.includes('Remove'))!.click();
  await waitFor(() => !!document.querySelector('[data-testid=confirm-dialog]'));
  click('[data-testid=confirm-ok]');
  await waitFor(() => !text(installed).includes('GitHub'));
  expect((await client.call('mcp.list', {})).servers).toEqual([]);
});

test('MCP settings warn when changing origin and handle a server named constructor', async ({ app: _app }) => {
  store.showSettings('mcp');
  const client = store.client!;
  await client.call('mcp.save', {
    name: 'constructor', enabled: true, scope: 'global', projectIds: [], transport: 'http',
    url: 'https://one.example.test/mcp', secretHeaders: { Authorization: 'fixture-http-credential' },
  });
  await waitFor(() => text(installed).includes('constructor'));
  expect(document.querySelector(installed + ' .server-icon svg')).not.toBeNull();
  const testButton = document.querySelector<HTMLButtonElement>('[aria-label="Test constructor"]')!;
  expect(testButton.disabled).toBe(false);
  testButton.click();
  await waitFor(() => text('[data-testid=mcp-probe]').includes('example_tool'));
  click(installed + ' .server-actions button:nth-child(2)');
  await waitFor(() => text(form).includes('Saved'));
  const url = document.querySelector<HTMLInputElement>(form + ' input[type=url]')!;
  const setUrl = (value: string) => {
    url.value = value;
    url.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
  };
  setUrl('https://one.example.test/other');
  expect(text(form)).not.toContain('Saving clears');
  setUrl('https://one.example.test:8443/other');
  expect(text(form)).toContain('Saving clears');
  expect(document.querySelector(form + ' .saved')).toBeNull();
  click(form + ' button[type=submit]');
  await waitFor(() => !document.querySelector(form));
  expect((await client.call('mcp.list', {})).servers[0]).toMatchObject({ url: 'https://one.example.test:8443/other', secretHeaderKeys: [] });
});

test('MCP edits distinguish environment keys by case on a Linux core', async () => {
  await mountOnFake('/?fake=1&os=linux');
  const client = store.client!;
  const saved = await client.call('mcp.save', {
    name: 'Local fixture', enabled: true, transport: 'stdio', command: 'fixture-mcp', args: [], scope: 'global', projectIds: [],
    env: { token: 'plain-fixture' }, secretEnv: { TOKEN: 'secret-fixture' },
  });
  store.showSettings('mcp');
  await waitFor(() => text(installed).includes(saved.name));
  click(installed + ' .server-actions button:nth-child(2)');
  await waitFor(() => text(form).includes('Saved'));
  click(form + ' button[type=submit]');
  await waitFor(() => !document.querySelector(form));
  expect((await client.call('mcp.list', {})).servers[0]).toMatchObject({ env: { token: 'plain-fixture' }, secretEnvKeys: ['TOKEN'] });
});

test('McpPage refuses to submit secrets over plain HTTP from outside and fake-client enforces the same refusal', async () => {
  await mountOnFake('/?fake=1&plainLink=1');
  const client = store.client!;
  expect((await client.call('mcp.list', {})).encrypted).toBe(false);
  await expect(client.call('mcp.save', {
    name: 'Direct', enabled: true, transport: 'stdio', command: 'npx', args: [], scope: 'global', projectIds: [],
    env: {}, secretEnv: { TOKEN: 'secret-value' }, headers: {}, secretHeaders: {},
  })).rejects.toThrow(/outside a private network/);
  const plainSaved = await client.call('mcp.save', {
    name: 'Plain Delete', enabled: true, transport: 'stdio', command: 'npx', args: [], scope: 'global', projectIds: [],
    env: {}, secretEnv: { TOKEN: null }, headers: {}, secretHeaders: {},
  });
  expect(plainSaved.secretEnvKeys).toEqual([]);
  const saves: unknown[] = [];
  const call = client.call.bind(client);
  client.call = ((method: string, params: unknown) => {
    if (method === 'mcp.save') saves.push(params);
    return call(method as never, params as never);
  }) as typeof client.call;
  store.showSettings('mcp');
  flushSync();
  await waitFor(() => !!document.querySelector('[data-testid=mcp-catalog]'));
  click('[aria-label="Add GitHub"]');
  await waitFor(() => !!document.querySelector(form));
  expect(text(form)).toContain('encrypted connection');
  const token = document.querySelector<HTMLInputElement>(form + ' input[type=password]')!;
  token.value = 'ghp_never_leave_browser';
  token.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  click(form + ' button[type=submit]');
  await waitFor(() => !!document.querySelector(form + ' .error'));
  expect(text(form + ' .error')).toContain('encrypted connection');
  expect(saves).toEqual([]);
});

test('McpPage saves secrets over plain HTTP inside a private network, once the form said who could read them', async () => {
  await mountOnFake('/?fake=1&privateLink=1');
  store.showSettings('mcp');
  flushSync();
  await waitFor(() => !!document.querySelector('[data-testid=mcp-catalog]'));
  click('[aria-label="Add GitHub"]');
  await waitFor(() => text(form).includes('someone on your network'));
  const token = document.querySelector<HTMLInputElement>(form + ' input[type=password]')!;
  token.value = 'ghp_fixture';
  token.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  click(form + ' button[type=submit]');
  await waitFor(() => !document.querySelector(form));
  expect((await store.client!.call('mcp.list', {})).servers).toHaveLength(1);
});

test('adding the same catalog preset a second time chooses a unique default name', async ({ app: _app }) => {
  store.showSettings('mcp');
  flushSync();
  await waitFor(() => !!document.querySelector('[data-testid=mcp-catalog]'));
  click('[aria-label="Add Fetch"]');
  await waitFor(() => !!document.querySelector(form));
  click(form + ' button[type=submit]');
  await waitFor(() => !document.querySelector(form));
  click('[aria-label="Add Fetch"]');
  await waitFor(() => text(form).includes('Fetch 2'));
  click(form + ' button[type=submit]');
  await waitFor(() => !document.querySelector(form));
  expect((await store.client!.call('mcp.list', {})).servers.map(server => server.id)).toEqual(['fetch', 'fetch-2']);
});

test('a server that signs in connects from its row: its page opens, a pasted address finishes, a lost sign-in asks to reconnect, and a custom edit can drop it', async ({ app: _app }) => {
  const client = store.client!;
  const opened = vi.spyOn(window, 'open').mockReturnValue(null);
  const signIn = '[data-testid=mcp-sign-in]';
  const state = () => document.querySelector<HTMLElement>(signIn)?.dataset.state;
  const type = (selector: string, value: string): void => {
    const input = document.querySelector<HTMLInputElement>(selector)!;
    input.value = value;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
  };
  try {
    store.showSettings('mcp');
    flushSync();
    await waitFor(() => !!document.querySelector('[data-testid=mcp-catalog]'));
    click('[aria-label="Add Sentry"]');
    await waitFor(() => !!document.querySelector(form));
    // Nothing to paste: the form says what comes after saving.
    expect(document.querySelector(form + ' input[type=password]')).toBeNull();
    expect(text('[data-testid=mcp-oauth-after-save]')).toContain('select Connect');
    click(form + ' button[type=submit]');
    await waitFor(() => state() === 'disconnected');
    expect((await client.call('mcp.list', {})).servers[0]).toMatchObject({ id: 'sentry', oauth: {}, secretHeaderKeys: [] });
    expect(text(signIn)).toContain('Not connected');
    expect(text(signIn)).toContain('the mochi never sees your password');

    click('[aria-label="Connect Sentry"]');
    await waitFor(() => state() === 'pending');
    const page = document.querySelector<HTMLAnchorElement>('[data-testid=mcp-sign-in-open]')!.href;
    expect(opened).toHaveBeenCalledWith(page, '_blank', 'noopener,noreferrer');
    // Signed in on another device, the browser ends on that device's localhost: its address, pasted, finishes.
    type('[data-testid=mcp-sign-in-paste]', 'http://127.0.0.1:53682/callback?code=fixture&state=another');
    click('[data-testid=mcp-sign-in-finish]');
    await waitFor(() => !!document.querySelector('[data-testid=mcp-sign-in-error]'));
    expect(state()).toBe('pending');
    type('[data-testid=mcp-sign-in-paste]', `http://127.0.0.1:53682/callback?code=fixture&state=${new URL(page).searchParams.get('state')}`);
    click('[data-testid=mcp-sign-in-finish]');
    await waitFor(() => state() === 'connected');
    expect(text(signIn)).toContain('Connected');
    expect(document.querySelector('[data-testid=mcp-sign-in-error]')).toBeNull();

    // Disconnect signs out; Cancel stops a sign-in in progress.
    click('[aria-label="Disconnect Sentry"]');
    await waitFor(() => state() === 'disconnected');
    click('[aria-label="Connect Sentry"]');
    await waitFor(() => state() === 'pending');
    click('[data-testid=mcp-sign-in-cancel]');
    await waitFor(() => state() === 'disconnected');

    // A refresh the server refused: the row asks to reconnect.
    const call = client.call.bind(client);
    let recover = false;
    const lost = vi.spyOn(client, 'call').mockImplementation(((method: string, params: { id: string }) => method === 'mcp.oauth.status'
      ? recover ? Promise.resolve({ id: params.id, state: 'reconnect' }) : Promise.reject(new Error('transient status failure'))
      : call(method as never, params as never)) as typeof client.call);
    await call('mcp.toggle', { id: 'sentry', enabled: false });
    await waitFor(() => text('[data-testid=mcp-sign-in-error]').includes('transient status failure'));
    recover = true;
    await call('mcp.toggle', { id: 'sentry', enabled: true });
    await waitFor(() => state() === 'reconnect');
    expect(document.querySelector('[data-testid=mcp-sign-in-error]')).toBeNull();
    expect(text(signIn)).toContain('Reconnect to use this server again');
    expect(document.querySelector('[aria-label="Reconnect Sentry"]')).not.toBeNull();
    lost.mockRestore();

    // The hand-pasted token stays the way without a sign-in.
    [...document.querySelectorAll<HTMLButtonElement>(installed + ' .server-actions button')].find(button => button.textContent?.includes('Edit'))!.click();
    await waitFor(() => !!document.querySelector('[data-testid=mcp-oauth-switch]'));
    expect(document.querySelector<HTMLInputElement>('[data-testid=mcp-oauth-switch]')!.checked).toBe(true);
    click('[data-testid=mcp-oauth-switch]');
    click('[data-testid=mcp-oauth-switch]');
    click('[data-testid=mcp-oauth-switch]');
    click(form + ' button[type=submit]');
    await waitFor(() => !document.querySelector(form));
    expect((await client.call('mcp.list', {})).servers[0]!.oauth).toBeUndefined();
    await waitFor(() => !document.querySelector(signIn));
  } finally { opened.mockRestore(); }
});

test('OAuth controls return when the owner switches from an older core', async () => {
  const oldClient = new FakeClient({ delayMs: 0 });
  const newClient = new FakeClient({ delayMs: 0 });
  const previous = oldClient.call.bind(oldClient);
  const oldStatus = vi.spyOn(oldClient, 'call').mockImplementation((method, params) => method === 'mcp.oauth.status'
    ? Promise.reject(new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'Unknown OAuth status method' }))
    : previous(method, params));
  const settings = new Store();
  await newClient.connect();
  const server = await newClient.call('mcp.save', { name: 'Notes', transport: 'http', url: 'https://mcp.example.test', enabled: true, scope: 'global', projectIds: [], oauth: {} });
  settings.attach(oldClient);
  await settings.connect();
  const view = mount(McpConnect, { target: document.body, props: { store: settings, server } });
  const selector = '[data-testid=mcp-sign-in-connect]';
  try {
    await waitFor(() => oldStatus.mock.calls.some(([method]) => method === 'mcp.oauth.status'));
    expect(document.querySelector(selector)).toBeNull();
    settings.attach(newClient);
    await settings.connect();
    await waitFor(() => !!document.querySelector(selector));
  } finally {
    await unmount(view);
    settings.detach();
    oldClient.close();
    newClient.close();
  }
});

test('a test leaves the switch and Edit alone, can be cancelled, and says why it failed in the app\'s words', async ({ app: _app }) => {
  const client = store.client!;
  const origCall = client.call.bind(client);
  let answer: ((value: unknown) => void) | null = null;
  client.call = ((method: string, params: Record<string, unknown>) => {
    if (method === 'mcp.test') return new Promise<unknown>(resolve => { answer = resolve; });
    return origCall(method as never, params as never);
  }) as typeof client.call;
  store.showSettings('mcp');
  flushSync();
  await waitFor(() => !!document.querySelector('[data-testid=mcp-catalog]'));
  click('[aria-label="Add Fetch"]');
  await waitFor(() => !!document.querySelector(form));
  click(form + ' button[type=submit]');
  await waitFor(() => !document.querySelector(form) && text(installed).includes('Fetch'));
  const toggle = () => document.querySelector<HTMLInputElement>(installed + ' [role=switch]')!;
  const edit = () => [...document.querySelectorAll<HTMLButtonElement>(installed + ' .server-actions button')].find(button => button.textContent?.includes('Edit'))!;

  // A new server is tested as soon as it is saved, so one that cannot work shows it without a press on Test.
  await waitFor(() => answer !== null && !!document.querySelector('[data-testid=mcp-test-cancel]'));
  expect(toggle().disabled).toBe(false);
  expect(toggle().checked).toBe(true);
  expect(edit().disabled).toBe(false);
  click('[data-testid=mcp-test-cancel]');
  await waitFor(() => !document.querySelector('[data-testid=mcp-test-cancel]'));
  // The answer that comes after a cancel is not shown.
  answer!({ ok: false, latencyMs: 12_000, tools: [], failure: 'timeout', error: 'The MCP server did not answer before the test deadline' });
  await new Promise(resolve => setTimeout(resolve, 0));
  expect(document.querySelector('[data-testid=mcp-probe-failure]')).toBeNull();

  click('[aria-label="Test Fetch"]');
  await waitFor(() => answer !== null && !!document.querySelector('[data-testid=mcp-test-cancel]'));
  answer!({ ok: false, latencyMs: 3, tools: [], failure: 'commandMissing', error: 'Executable not found in $PATH: "uvx"' });
  await waitFor(() => !!document.querySelector('[data-testid=mcp-probe-failure]'));
  expect(text('[data-testid=mcp-probe-failure]')).toBe('Fetch cannot start: uvx is not installed on this machine. Install it, or edit the server to use another command. The server stays saved. uvx comes with uv. Documentation');

  click('[aria-label="Test Fetch"]');
  await waitFor(() => !document.querySelector('[data-testid=mcp-probe-failure]'));
  answer!({ ok: false, latencyMs: 12_000, tools: [], failure: 'timeout', error: 'The MCP server did not answer before the test deadline' });
  await waitFor(() => text('[data-testid=mcp-probe-failure]') === 'Fetch did not answer in time. Check that it is running and that its address is right.');

  click('[aria-label="Test Fetch"]');
  await waitFor(() => !document.querySelector('[data-testid=mcp-probe-failure]'));
  answer!({ ok: false, latencyMs: 1, tools: [], failure: 'signIn', error: 'This MCP server needs its owner to sign in again in Boite (Settings, MCP Servers)' });
  await waitFor(() => text('[data-testid=mcp-probe-failure]') === 'Fetch is not signed in. Select Connect or Reconnect on this server, finish on the sign-in page, then test again.');

  // A refused address and an error status read in the app's words, not the network's.
  click('[aria-label="Test Fetch"]');
  await waitFor(() => !document.querySelector('[data-testid=mcp-probe-failure]'));
  answer!({ ok: false, latencyMs: 2, tools: [], failure: 'unreachable', error: 'ECONNREFUSED: Unable to connect. Is the computer able to access the url?' });
  await waitFor(() => text('[data-testid=mcp-probe-failure]').startsWith('Fetch could not be reached: nothing answers at its address'));
  click('[aria-label="Test Fetch"]');
  await waitFor(() => !document.querySelector('[data-testid=mcp-probe-failure]'));
  answer!({ ok: false, latencyMs: 2, tools: [], failure: 'httpStatus', status: 405, error: 'The MCP server returned HTTP 405' });
  await waitFor(() => text('[data-testid=mcp-probe-failure]').startsWith('Fetch answered with HTTP error 405.'));
});

test('a new server says what it needs, is kept off when its command is missing, and a program that is not an MCP server is named so', async ({ app: _app }) => {
  const client = store.client!;
  const origCall = client.call.bind(client);
  const tested: string[] = [];
  client.call = ((method: string, params: Record<string, unknown>) => {
    if (method === 'mcp.test') {
      tested.push(params.id as string);
      return Promise.resolve({ ok: false, latencyMs: 40, tools: [], failure: 'exited', error: 'The MCP server process exited before answering' });
    }
    return origCall(method as never, params as never);
  }) as typeof client.call;
  store.showSettings('mcp');
  flushSync();
  await waitFor(() => !!document.querySelector('[data-testid=mcp-catalog]'));
  const card = (name: string) => [...document.querySelectorAll('[data-testid=mcp-catalog] .preset')].find(item => item.querySelector('strong')?.textContent === name)!;
  expect(card('Filesystem').querySelector('[data-testid=mcp-preset-needs]')?.textContent).toBe('Needs Node.js (npx) on this machine.');
  expect(card('Fetch').querySelector('[data-testid=mcp-preset-needs]')?.textContent).toBe('Needs uv (uvx) on this machine.');
  expect(card('GitHub').querySelector('[data-testid=mcp-preset-needs]')).toBeNull();

  // A root directory that is not on the machine is refused before saving.
  click('[aria-label="Add Filesystem"]');
  await waitFor(() => !!document.querySelector(form));
  expect(text('[data-testid=mcp-form-needs]')).toBe('Needs Node.js (npx) on this machine.');
  const root = [...document.querySelectorAll<HTMLInputElement>(form + ' input')].find(input => input.closest('label')?.textContent?.includes('Root directory'))!;
  root.value = '/workspace/missing/notes';
  root.dispatchEvent(new Event('input', { bubbles: true }));
  click(form + ' button[type=submit]');
  await waitFor(() => text(form + ' .error') === 'There is no folder at /workspace/missing/notes on this machine. Choose a folder that exists.');
  expect((await origCall('mcp.list', {})).servers).toEqual([]);
  root.value = '/workspace/notes';
  root.dispatchEvent(new Event('input', { bubbles: true }));
  click(form + ' button[type=submit]');
  await waitFor(() => !document.querySelector(form) && !!document.querySelector('[data-testid=mcp-probe-failure]'));
  expect(tested).toEqual(['filesystem']);
  expect(text('[data-testid=mcp-probe-failure]')).toBe('Filesystem stopped before it answered: the command may not be an MCP server, or it needs other arguments. Check its command, then test it again.');

  // A command this machine lacks: saved switched off, with why, and not tested.
  click('.add-custom');
  await waitFor(() => !!document.querySelector(form));
  const name = document.querySelector<HTMLInputElement>(form + ' input[maxlength="80"]')!;
  name.value = 'Agent Test';
  name.dispatchEvent(new Event('input', { bubbles: true }));
  const command = [...document.querySelectorAll<HTMLInputElement>(form + ' input')].find(input => input.closest('label')?.textContent?.includes('Command'))!;
  command.value = 'no-such-mcp';
  command.dispatchEvent(new Event('input', { bubbles: true }));
  click(form + ' button[type=submit]');
  await waitFor(() => !document.querySelector(form) && !!document.querySelector('[data-testid=mcp-saved-off]'));
  expect(text('[data-testid=mcp-saved-off]')).toBe('Agent Test is saved switched off: no-such-mcp is not installed on this machine. Install it, then switch the server on.');
  expect((await origCall('mcp.list', {})).servers.find(server => server.name === 'Agent Test')?.enabled).toBe(false);
  expect(tested).toEqual(['filesystem']);

  // The reason stays with the row: switched on, and after the page is left and opened again.
  const row = () => [...document.querySelectorAll(installed + ' .server')].find(item => item.querySelector('strong')?.textContent === 'Agent Test')!;
  row().querySelector<HTMLElement>('[role=switch]')!.click();
  await waitFor(() => row().querySelector<HTMLInputElement>('[role=switch]')!.checked && row().querySelector('[data-testid=mcp-saved-off]')?.textContent?.startsWith('Agent Test cannot start: no-such-mcp is not installed') === true);
  store.showSettings('plugins');
  flushSync();
  await waitFor(() => !document.querySelector(installed));
  store.showSettings('mcp');
  flushSync();
  await waitFor(() => !!row()?.querySelector('[data-testid=mcp-saved-off]'));
  expect(row().querySelector('[data-testid=mcp-target]')?.textContent).toBe('no-such-mcp');

  // An address typed as the command points to HTTP.
  click('.add-custom');
  await waitFor(() => !!document.querySelector(form));
  const pasted = document.querySelector<HTMLInputElement>(form + ' input[maxlength="80"]')!;
  pasted.value = 'Pasted';
  pasted.dispatchEvent(new Event('input', { bubbles: true }));
  const address = [...document.querySelectorAll<HTMLInputElement>(form + ' input')].find(input => input.closest('label')?.textContent?.includes('Command'))!;
  address.value = 'http://127.0.0.1:9/mcp';
  address.dispatchEvent(new Event('input', { bubbles: true }));
  click(form + ' button[type=submit]');
  const pastedRow = () => [...document.querySelectorAll(installed + ' .server')].find(item => item.querySelector('strong')?.textContent === 'Pasted');
  await waitFor(() => !document.querySelector(form) && !!pastedRow()?.querySelector('[data-testid=mcp-saved-off]'));
  expect(pastedRow()!.querySelector('[data-testid=mcp-saved-off]')!.textContent).toBe('Pasted cannot start: http://127.0.0.1:9/mcp is an address, not a program. Edit the server and choose HTTP as its Transport.');
});

test('Save on a refused field says what it needs and focuses it, rather than doing nothing', async ({ app: _app }) => {
  store.showSettings('mcp');
  flushSync();
  await waitFor(() => !!document.querySelector('[data-testid=mcp-catalog]'));
  click('.add-custom');
  await waitFor(() => !!document.querySelector(form));
  const name = document.querySelector<HTMLInputElement>(form + ' input[maxlength="80"]')!;
  await waitFor(() => document.activeElement === name);
  name.value = 'Broken';
  name.dispatchEvent(new Event('input', { bubbles: true }));
  click(form + ' button[type=submit]');
  await waitFor(() => text(form + ' .error') === 'Fill in Command.');
  expect(document.activeElement?.closest('label')?.textContent).toContain('Command');
  [...document.querySelectorAll<HTMLInputElement>(form + ' input[type=radio]')].find(radio => radio.closest('label')?.textContent?.includes('HTTP'))!.click();
  flushSync();
  const url = document.querySelector<HTMLInputElement>(form + ' input[type=url]')!;
  url.value = 'not a url';
  url.dispatchEvent(new Event('input', { bubbles: true }));
  click(form + ' button[type=submit]');
  await waitFor(() => text(form + ' .error') === 'Server URL must be a full address, such as https://example.com/mcp.');
  expect(document.activeElement).toBe(url);
  expect((await store.client!.call('mcp.list', {})).servers).toEqual([]);
});

test('the custom server form takes the focus, clears a refusal once the field is fixed, links its guide, and Escape cancels it', async ({ app: _app }) => {
  store.showSettings('mcp');
  flushSync();
  await waitFor(() => !!document.querySelector('[data-testid=mcp-catalog]'));
  expect(text('[data-testid=mcp-page] .intro')).toContain('An MCP server gives the agents on this machine new tools');
  click('.add-custom');
  await waitFor(() => !!document.querySelector(form));
  const name = document.querySelector<HTMLInputElement>(form + ' input[maxlength="80"]')!;
  await waitFor(() => document.activeElement === name);
  expect(document.querySelector<HTMLAnchorElement>('[data-testid=mcp-form-docs]')?.href).toContain('docs/mcp.md');
  click(form + ' button[type=submit]');
  await waitFor(() => text(form + ' .error') === 'Fill in Server name.');
  name.value = 'Fixed';
  name.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  expect(document.querySelector(form + ' .error')).toBeNull();
  click(form + ' button[type=submit]');
  await waitFor(() => text(form + ' .error') === 'Fill in Command.');
  [...document.querySelectorAll<HTMLInputElement>(form + ' input[type=radio]')].find(radio => radio.closest('label')?.textContent?.includes('HTTP'))!.click();
  flushSync();
  expect(document.querySelector(form + ' .error')).toBeNull();
  [...document.querySelectorAll<HTMLButtonElement>(form + ' button')].find(button => button.textContent?.includes('Add header'))!.click();
  flushSync();
  expect(document.querySelector(form + ' .entry .icon-button')?.getAttribute('title')).toBe('Remove Key');
  name.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await waitFor(() => !document.querySelector(form));
  expect((await store.client!.call('mcp.list', {})).servers).toEqual([]);
});
