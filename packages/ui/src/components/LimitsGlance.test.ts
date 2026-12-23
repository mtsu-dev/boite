import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { SvelteMap } from 'svelte/reactivity';
import type { AccountQuota } from '@boite/contracts';
import type { Store } from '../lib/store.svelte';
import { RpcFailure } from '../lib/client';
import LimitsButton from './LimitsButton.svelte';
import { phoneWidth } from '../test/phone-width';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; });

/** The rail menu's Limits row stands in for the anchor: pressing it opens the glance beside it. */
function glance(store: Store): HTMLButtonElement {
  mounted = mount(LimitsButton, { target: document.body, props: { store } });
  flushSync();
  return document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!;
}
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
const quota: AccountQuota = {
  accountId: 'claude-account', providerId: 'claude', providerName: 'Claude', label: 'Default', enabled: true,
  status: 'ready', windows: [{ id: 'week', label: 'Weekly', usedPercent: 20, resetsAt: null }], checkedAt: null, error: null,
};

test('on a phone, which leaves Providers to the desktop, an empty glance offers no way to Providers', async () => {
  const restore = phoneWidth();
  try {
    const call = vi.fn(async () => []);
    const store = { client: { call, on: () => () => {} }, owner: true, endpointUrl: 'glance-phone-core', accounts: [] } as unknown as Store;
    glance(store);
    document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!.click();
    await settle();
    expect(document.querySelector('[data-testid="quota-empty"]')).not.toBeNull();
    expect(document.querySelector('[data-testid="quota-empty"] button')).toBeNull();
  } finally {
    restore();
  }
});

test('an empty glance offers no pin, and its title names the machine by its own name', async () => {
  const call = vi.fn(async () => []);
  const store = { client: { call, on: () => () => {} }, owner: true, endpointUrl: 'glance-empty-core', accounts: [], core: { hostname: 'bsw-03' }, localCore: true } as unknown as Store;
  const { workspace } = await import('../lib/workspace.svelte');
  workspace.machines = [{ id: 'local', label: 'This computer', store }];
  try {
    glance(store);
    document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!.click();
    await settle();
    expect(document.querySelector('[data-testid="quota-empty"]')).not.toBeNull();
    expect(document.querySelector('[data-testid="quota-pin"]')).toBeNull();
    expect(document.querySelector('[data-testid="quota-machine-scope"]')?.textContent).toContain('bsw-03');
    expect(document.querySelector('[data-testid="quota-machine-scope"]')?.textContent).not.toContain('This computer');
  } finally {
    workspace.machines = [];
  }
});

test('a failed first read says so and offers a retry instead of asking to connect a provider', async () => {
  let fail = true;
  const call = vi.fn(async () => { if (fail) throw new Error('core unreachable'); return [quota]; });
  const store = { client: { call, on: () => () => {} }, owner: true, endpointUrl: 'glance-failing-core', accounts: [{ id: 'claude-account', status: 'ok' }] } as unknown as Store;
  glance(store);
  document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!.click();
  await settle();

  expect(document.querySelector('[data-testid="limits-glance-error"]')!.textContent).toContain('core unreachable');
  expect(document.querySelector('[data-testid="quota-empty"]')).toBeNull();

  fail = false;
  document.querySelector<HTMLButtonElement>('[data-testid="limits-glance-retry"]')!.click();
  await settle();
  expect(call).toHaveBeenLastCalledWith('quotas.list', { refresh: true, requestId: expect.any(String) });
  expect(document.querySelector('[data-testid="limits-glance-error"]')).toBeNull();
  expect(document.querySelectorAll('[data-testid="quota-provider"]')).toHaveLength(1);
});

test('Escape closes the glance and gives the focus back to the button it opened beside', async () => {
  const store = { client: { call: async () => [quota], on: () => () => {} }, owner: true, endpointUrl: 'glance-escape-core', accounts: [] } as unknown as Store;
  glance(store);
  const trigger = document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!;
  trigger.focus();
  trigger.click();
  await settle();
  expect(document.querySelector('[data-testid="limits-glance"]')).not.toBeNull();

  const escape = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
  document.activeElement!.dispatchEvent(escape);
  await settle();
  expect(escape.defaultPrevented).toBe(true);
  expect(document.querySelector('[data-testid="limits-glance"]')).toBeNull();
  expect(document.activeElement).toBe(trigger);
});

test('a second press on the button closes the glance, and a press elsewhere still puts it away', async () => {
  const store = { client: { call: async () => [quota], on: () => () => {} }, owner: true, endpointUrl: 'glance-toggle-core', accounts: [] } as unknown as Store;
  const trigger = glance(store);
  const press = (target: Element) => {
    target.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true }));
    if (target instanceof HTMLElement) target.click();
  };
  press(trigger);
  await settle();
  expect(document.querySelector('[data-testid="limits-glance"]')).not.toBeNull();
  press(trigger);
  await settle();
  expect(document.querySelector('[data-testid="limits-glance"]')).toBeNull();

  press(trigger);
  await settle();
  expect(document.querySelector('[data-testid="limits-glance"]')).not.toBeNull();
  document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true }));
  await settle();
  expect(document.querySelector('[data-testid="limits-glance"]')).toBeNull();
});

test('a move to another page with no press outside, Settings from the keyboard, puts the glance away', async () => {
  const view = new SvelteMap([['page', 'chat']]);
  const store = { client: { call: async () => [quota], on: () => () => {} }, owner: true, endpointUrl: 'glance-page-core', accounts: [], get page() { return view.get('page'); } } as unknown as Store;
  const trigger = glance(store);
  trigger.click();
  await settle();
  expect(document.querySelector('[data-testid="limits-glance"]')).not.toBeNull();
  view.set('page', 'settings');
  await settle();
  expect(document.querySelector('[data-testid="limits-glance"]')).toBeNull();
  trigger.click();
  await settle();
  expect(document.querySelector('[data-testid="limits-glance"]')).not.toBeNull();
});

test('an Escape in a dialog opened over the glance is that dialog\'s, and the glance stays', async () => {
  const store = { client: { call: async () => [quota], on: () => () => {} }, owner: true, endpointUrl: 'glance-palette-core', accounts: [] } as unknown as Store;
  glance(store);
  const trigger = document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!;
  trigger.focus();
  trigger.click();
  await settle();
  // The command palette, opened with Ctrl+K while the glance is up, holds the focus in its field.
  const palette = document.body.appendChild(Object.assign(document.createElement('div'), { role: 'dialog' }));
  palette.setAttribute('aria-modal', 'true');
  const field = palette.appendChild(document.createElement('input'));
  field.focus();
  const escape = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
  field.dispatchEvent(escape);
  await settle();
  expect(escape.defaultPrevented).toBe(false);
  expect(document.querySelector('[data-testid="limits-glance"]')).not.toBeNull();
  palette.remove();
});

test('a failed refresh keeps the rows already read on screen under the error', async () => {
  let fail = false;
  const call = vi.fn(async () => { if (fail) throw new Error('timed out'); return [quota]; });
  const store = { client: { call, on: () => () => {} }, owner: true, endpointUrl: 'glance-refresh-core', accounts: [{ id: 'claude-account', status: 'ok' }] } as unknown as Store;
  glance(store);
  document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!.click();
  await settle();
  expect(document.querySelectorAll('[data-testid="quota-provider"]')).toHaveLength(1);

  fail = true;
  document.querySelector<HTMLButtonElement>('[data-testid="limits-glance-refresh"]')!.click();
  await settle();
  expect(document.querySelector('[data-testid="limits-glance-error"]')!.textContent).toContain('timed out');
  expect(document.querySelectorAll('[data-testid="quota-provider"]')).toHaveLength(1);
});

test('an individual quota failure shows its reason beside the provider', async () => {
  const row = { ...quota, providerId: 'grok', providerName: 'Grok', windows: [], status: 'unavailable', error: 'Grok login is missing or expired. Run grok login, then refresh.' };
  const store = { client: { call: async () => [row], on: () => () => {} }, owner: true, endpointUrl: 'glance-grok-error', accounts: [] } as unknown as Store;
  glance(store);
  document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!.click();
  await settle();
  const provider = document.querySelector('[data-testid="quota-provider"][data-provider="grok"]')!;
  expect(provider.querySelector('[role="status"]')?.textContent).toContain(row.error);
});

test('the glance shows fallback allowances without expanding and dates cached Muse observations', async () => {
  const row: AccountQuota = { ...quota,
    windows: [{ ...quota.windows[0]!, usedPercent: 100 }], resetCredits: { availableCount: 1, nextExpiresAt: null },
    credits: { kind: 'balance', enabled: true, remaining: 0.04, limit: null, unlimited: false } };
  const observed: AccountQuota = { ...quota, accountId: 'muse-account', providerId: 'muse', providerName: 'Muse Code', source: 'observation', checkedAt: Date.now() - 600_000 };
  const store = { client: { call: async () => [row, observed], on: () => () => {} }, owner: true, endpointUrl: 'glance-observed-core', accounts: [] } as unknown as Store;
  glance(store);
  document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!.click();
  await settle();
  expect(document.body.textContent).toContain('Observed');
  expect(document.querySelector('[data-testid=quota-banked-resets]')).toBeNull();
  expect(document.body.textContent).toContain('0.04 credits');
  expect(document.querySelector('[aria-expanded="false"][aria-controls="usage-claude-account"]')).not.toBeNull();
});

const douane = { enabled: true, kind: 'douane', baseUrl: 'http://gateway.test/v1', dashboardUrl: 'http://gateway.test/admin/#quotas' };
function proxied(owner: boolean, status: 'ready' | 'unsupported' | (() => Promise<unknown>), key: string) {
  const call = vi.fn(async (method: string) => method === 'subscriptionProxy.quotas'
    ? typeof status === 'function' ? status() : { status, providers: [], updatedAt: null, checkedAt: null, error: null }
    : [quota]);
  const showSettings = vi.fn();
  const store = { client: { call, on: () => () => {} }, owner, endpointUrl: key, accounts: [], settings: { subscriptionProxy: douane }, showSettings } as unknown as Store;
  glance(store);
  return { call, showSettings };
}


test('gateway bars stay fresh on cooldown and dim after a read error, even when expanded', async () => {
  const fresh: AccountQuota = { ...quota, accountId: 'proxy:claude:one',
    gateway: { kind: 'douane', entryId: 'one', display: 'accounts', plan: null, accounts: 1, status: 'cooldown', statusReason: 'upstream quota exceeded', credits: [] } };
  let row = fresh;
  const call = vi.fn(async (method: string) => method === 'subscriptionProxy.quotas'
    ? { status: 'ready', providers: [], updatedAt: null, checkedAt: null, error: null } : [row]);
  const store = { client: { call, on: () => () => {} }, owner: true, endpointUrl: 'glance-proxy-cooldown',
    accounts: [], settings: { subscriptionProxy: douane } } as unknown as Store;
  glance(store).click();
  await settle();
  const provider = document.querySelector('[data-testid="quota-provider"]')!;
  expect(provider.querySelector('.meters .stale')).toBeNull();
  expect(provider.querySelector('[role="meter"]')?.getAttribute('aria-valuenow')).toBe('80');
  expect(provider.querySelector('[role="status"]')).toBeNull();

  row = { ...fresh, status: 'unavailable', error: 'Quota read timed out' };
  document.querySelector<HTMLButtonElement>('[data-testid="limits-glance-refresh"]')!.click();
  await settle();
  expect(provider.querySelector('.meters [role="meter"].stale')).not.toBeNull();
  expect(provider.querySelector('[role="status"]')!.textContent).toBe(row.error);
  provider.querySelector<HTMLButtonElement>('.summary')!.click();
  await settle();
  expect(provider.querySelector('[role="meter"].stale')).not.toBeNull();
});

test('a paired device opens the glance on the gateway bars, without forcing a refresh', async () => {
  const { call, showSettings } = proxied(false, 'ready', 'glance-proxy-phone');
  document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!.click();
  await settle();
  expect(showSettings).not.toHaveBeenCalled();
  expect(document.querySelector('[data-testid="limits-glance"]')).not.toBeNull();
  expect(document.querySelector('[data-testid="limits-glance-refresh"]')).toBeNull();
  expect(call).toHaveBeenCalledWith('quotas.list', expect.objectContaining({ refresh: false }));
  expect(call).not.toHaveBeenCalledWith(expect.anything(), expect.objectContaining({ refresh: true }));
});

test('the first press already knows whether Douane serves its quotas: the dashboard without the route, the bars with it', async () => {
  const missing = proxied(true, 'unsupported', 'glance-proxy-missing');
  document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!.click();
  await settle();
  expect(missing.showSettings).toHaveBeenCalledWith('limits');
  expect(document.querySelector('[data-testid="limits-glance"]')).toBeNull();
  await unmount(mounted!);
  document.body.innerHTML = '';

  const ready = proxied(true, 'ready', 'glance-proxy-ready');
  document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!.click();
  await settle();
  expect(ready.showSettings).not.toHaveBeenCalled();
  expect(document.querySelector('[data-testid="limits-glance"]')).not.toBeNull();
});

const press = () => document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!.click();
const gatewayCalls = (call: ReturnType<typeof vi.fn>) => call.mock.calls.filter(([method]) => method === 'subscriptionProxy.quotas').length;

test('only an older core that does not know the method sends the press to the dashboard', async () => {
  const older = proxied(true, () => Promise.reject(new RpcFailure({ code: -32601, message: 'unknown method subscriptionProxy.quotas' })), 'glance-proxy-older');
  press();
  await settle();
  expect(older.showSettings).toHaveBeenCalledWith('limits');
});

test('a transport failure leaves the gateway unknown: the glance opens and the next press asks again', async () => {
  const dropped = proxied(true, () => Promise.reject(new Error('socket closed')), 'glance-proxy-dropped');
  press();
  await settle();
  expect(dropped.showSettings).not.toHaveBeenCalled();
  expect(document.querySelector('[data-testid="limits-glance"]')).not.toBeNull();
  const before = gatewayCalls(dropped.call);
  press();
  await settle();
  press();
  await settle();
  expect(gatewayCalls(dropped.call)).toBeGreaterThan(before);
  expect(dropped.showSettings).not.toHaveBeenCalled();
});

test('a gateway that hangs does not hold the press: the glance opens within a few hundred ms', async () => {
  const hanging = proxied(true, () => new Promise(() => {}), 'glance-proxy-hanging');
  press();
  await settle();
  await new Promise((resolve) => setTimeout(resolve, 400));
  await settle();
  expect(hanging.showSettings).not.toHaveBeenCalled();
  expect(document.querySelector('[data-testid="limits-glance"]')).not.toBeNull();
});

test.each(['pending', 'closing'] as const)('Escape cancels a late dashboard redirect while %s', async (phase) => {
  vi.useFakeTimers();
  try {
    let resolveReply!: (value: unknown) => void;
    const reply = new Promise<unknown>(resolve => { resolveReply = resolve; });
    const { showSettings } = proxied(true, () => reply, `glance-proxy-escape-${phase}`);
    const trigger = document.querySelector<HTMLButtonElement>('[data-testid="nav-limits"]')!;
    trigger.focus();
    press();
    if (phase === 'closing') {
      await vi.advanceTimersByTimeAsync(300);
      await settle();
      const surface = document.querySelector<HTMLElement>('[data-testid="limits-glance"]')!;
      surface.getAnimations = () => [{} as Animation];
    }
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await settle();
    expect(trigger.getAttribute('aria-expanded')).toBe('false');
    expect(document.activeElement).toBe(trigger);
    resolveReply({ status: 'unsupported', providers: [], updatedAt: null, checkedAt: null, error: null });
    await settle();
    expect(showSettings).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

test('a replacement core at the same URL never shows the previous core quotas after a failed read', async () => {
  const endpointUrl = 'glance-reused-address';
  const first = { client: { call: async () => [quota], on: () => () => {} }, owner: true, endpointUrl, core: { dataDir: '/first' }, accounts: [] } as unknown as Store;
  glance(first);
  press(); await settle();
  expect(document.querySelectorAll('[data-testid="quota-provider"]')).toHaveLength(1);
  await unmount(mounted!); mounted = undefined; document.body.innerHTML = '';
  const second = { ...first, core: { dataDir: '/second' }, client: { call: async () => { throw new Error('offline'); }, on: () => () => {} } } as unknown as Store;
  glance(second);
  press(); await settle();
  expect(document.querySelectorAll('[data-testid="quota-provider"]')).toHaveLength(0);
  expect(document.querySelector('[data-testid="limits-glance-error"]')!.textContent).toContain('offline');
});

test('the glance card grows from its content, never from a 0% basis, which the AppImage WebKit sized to nothing', async () => {
  // jsdom lays nothing out, so the rules stand in: the Linux AppImage's WebKitGTK gave a `flex: 1` card under the
  // panel's max-height a zero height, and the opened glance showed as one line.
  const { readFileSync } = await import('node:fs');
  const flex = (file: string, selector: string) => readFileSync(`${import.meta.dirname}/${file}`, 'utf8')
    .match(/<style>([\s\S]*)<\/style>/)![1]!.split('\n').map(line => line.trim())
    .find(line => line.startsWith(`${selector} {`))?.match(/(?:^|[{;]) ?flex: ([^;]+);/)?.[1];
  expect(flex('PopoverFrame.svelte', '.popover-frame')).toBe('1 1 auto');
  expect(flex('PopoverFrame.svelte', '.body')).toBe('1 1 auto');
  expect(flex('Menu.svelte', '.popover.panel > :global(.popover-frame)')).toBe('1 1 auto');
});
