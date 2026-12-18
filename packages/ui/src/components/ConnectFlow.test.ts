import { afterEach, expect, vi } from 'vitest';
import { test } from '../test/fake-client';
import { flushSync, mount, unmount } from 'svelte';
import ConnectFlow from './ConnectFlow.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; });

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
