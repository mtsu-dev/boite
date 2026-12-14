import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../test/fake-client';
import SubscriptionProxySettings from './SubscriptionProxySettings.svelte';
import { phoneWidth } from '../test/phone-width';
import { strings } from '../lib/strings';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; });

const q = <T extends Element = HTMLElement>(id: string) => document.querySelector<T>(`[data-testid="${id}"]`);

test('the plugin choice saves local mode at the Douane plugin\'s port and says it runs', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const call = vi.spyOn(client, 'call');
  mounted = mount(SubscriptionProxySettings, { target: document.body, props: { store } });
  flushSync();
  // Off, the card is its switch and one line of what it does: the form waits for the switch.
  expect(q('subscription-proxy-off')?.textContent).toContain('Douane');
  expect(q('subscription-proxy-remote')).toBeNull();
  expect(q('subscription-proxy-save')).toBeNull();
  q('subscription-proxy-enabled')!.click();
  flushSync();
  expect(q('subscription-proxy-off')).toBeNull();
  expect(q('subscription-proxy-remote')?.getAttribute('aria-pressed')).toBe('true');
  expect(q('subscription-proxy-url')).not.toBeNull();

  q('subscription-proxy-local')!.click();
  flushSync();
  // The plugin's URLs come from the core, but its client key can be supplied.
  expect(q('subscription-proxy-url')).toBeNull();
  const input = q<HTMLInputElement>('subscription-proxy-key')!;
  expect(input).not.toBeNull();
  input.value = 'dk_manual-fixture';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await vi.waitFor(() => expect(q('subscription-proxy-plugin')?.dataset.state).toBe('running'));
  expect(q('subscription-proxy-plugin')?.textContent).toContain('Douane 0.3.0 answers on 127.0.0.1:8787.');
  expect(q('subscription-proxy-open-plugins')).toBeNull();

  q('subscription-proxy-save')!.click();
  await vi.waitFor(() => expect(store.settings?.subscriptionProxy?.mode).toBe('local'));
  expect(store.settings?.subscriptionProxy).toMatchObject({ enabled: true, kind: 'douane', baseUrl: 'http://127.0.0.1:8787/v1', dashboardUrl: 'http://127.0.0.1:8787/admin/' });
  expect(call).toHaveBeenCalledWith('subscriptionProxy.configure', expect.objectContaining({ key: 'dk_manual-fixture' }));

  // Back to a remote gateway: the address typed before is there again.
  q('subscription-proxy-remote')!.click();
  flushSync();
  expect(q<HTMLInputElement>('subscription-proxy-url')?.value).toBe('http://127.0.0.1:8787');
});

test('on a phone, which leaves Plugins to the desktop, the card says the plugin is missing and leads nowhere', async ({ ready }) => {
  const restore = phoneWidth();
  try {
    const { store, client } = await ready({ delayMs: 0 });
    await client.call('plugins.uninstall', { id: 'douane' });
    mounted = mount(SubscriptionProxySettings, { target: document.body, props: { store } });
    flushSync();
    q('subscription-proxy-enabled')!.click();
    flushSync();
    q('subscription-proxy-local')!.click();
    await vi.waitFor(() => expect(q('subscription-proxy-plugin')?.dataset.state).toBe('missing'));
    expect(q('subscription-proxy-open-plugins')).toBeNull();
  } finally {
    restore();
  }
});

test('without the plugin installed the card says so and leads to Plugins', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  await client.call('plugins.uninstall', { id: 'douane' });
  const show = vi.spyOn(store, 'showSettings');
  mounted = mount(SubscriptionProxySettings, { target: document.body, props: { store } });
  flushSync();
  q('subscription-proxy-enabled')!.click();
  flushSync();
  q('subscription-proxy-local')!.click();
  await vi.waitFor(() => expect(q('subscription-proxy-plugin')?.dataset.state).toBe('missing'));
  expect(q('subscription-proxy-plugin')?.textContent).toContain('The Douane plugin is not installed on this machine.');
  q('subscription-proxy-open-plugins')!.click();
  expect(show).toHaveBeenCalledWith('plugins');
});

test('switching the gateway keeps a dashboard address typed by hand, and follows only the one it derived', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  mounted = mount(SubscriptionProxySettings, { target: document.body, props: { store } });
  flushSync();
  q('subscription-proxy-enabled')!.click();
  flushSync();
  const dashboard = () => q<HTMLInputElement>('subscription-proxy-dashboard')!;
  q('subscription-proxy-cliproxyapi')!.click();
  flushSync();
  expect(dashboard().value).toBe('http://127.0.0.1:8317/management.html#/quota');
  dashboard().value = 'https://quotas.example.test/board';
  dashboard().dispatchEvent(new Event('input', { bubbles: true }));
  q('subscription-proxy-douane')!.click();
  flushSync();
  expect(dashboard().value).toBe('https://quotas.example.test/board');
});

test('an address that is not one is refused under its own field, in the app\'s words, and nothing is saved', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const call = vi.spyOn(client, 'call');
  mounted = mount(SubscriptionProxySettings, { target: document.body, props: { store } });
  flushSync();
  q('subscription-proxy-enabled')!.click();
  flushSync();
  const url = q<HTMLInputElement>('subscription-proxy-url')!;
  url.value = 'not a link';
  url.dispatchEvent(new Event('input', { bubbles: true }));
  q('subscription-proxy-save')!.click();
  flushSync();
  expect(q('subscription-proxy-url-error')?.textContent).toBe(strings.subscriptionProxy.badUrl);
  expect(url.getAttribute('aria-invalid')).toBe('true');
  expect(url.getAttribute('aria-describedby')).toBe('subscription-proxy-url-error');
  expect(document.activeElement).toBe(url);
  expect(q<HTMLInputElement>('subscription-proxy-dashboard')!.getAttribute('aria-invalid')).toBe('false');
  expect(call).not.toHaveBeenCalledWith('subscriptionProxy.configure', expect.anything());
  // Typing again takes the refusal away.
  url.value = 'http://127.0.0.1:8787';
  url.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  expect(q('subscription-proxy-url-error')).toBeNull();
});
