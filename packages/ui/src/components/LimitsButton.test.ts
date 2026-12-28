import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { AccountQuota } from '@boite/contracts';
import type { Store } from '../lib/store.svelte';
import LimitsButton from './LimitsButton.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { vi.useRealTimers(); if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; });
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
const quota: AccountQuota = {
  accountId: 'claude-account', providerId: 'claude', providerName: 'Claude', label: 'Home', enabled: true,
  status: 'ready', windows: [{ id: 'week', label: 'Weekly', usedPercent: 88, resetsAt: null }], checkedAt: null, error: null,
};
type Listener = (rows: AccountQuota[]) => void;
function storeOf(rows: () => AccountQuota[], endpointUrl: string, ids: string[]) {
  let update: Listener = () => {};
  const store = { client: { call: vi.fn(async () => rows()), on: (event: string, listener: Listener) => { if (event === 'quotas.updated') update = listener; return () => {}; } },
    providerOf: () => ({ id: 'claude', protocol: 'claude-sdk' }), composerChoice: (choice: typeof thread) => choice, modelOf: () => null,
    connection: 'ready', owner: true, endpointUrl, accounts: ids.map(id => ({ id, status: 'ok' })) } as unknown as Store;
  return { store, update: (next: AccountQuota[]) => update(next) };
}

const button = () => document.querySelector<HTMLButtonElement>('[data-testid=nav-limits]')!;
const thread = { providerId: 'claude', accountId: 'claude-account', model: 'opus' };

test('the gauge follows the primary window of this account even when a different provider is out', async () => {
  const other = { ...quota, providerId: 'mistral', accountId: 'studio', providerName: 'Mistral',
    windows: [{ id: 'budget', label: 'API monthly budget', usedPercent: 100, resetsAt: Date.now() + 11 * 86400_000 }] };
  const home = { ...quota, windows: [{ id: '5h', label: '5 hours', usedPercent: 99, resetsAt: null }, ...quota.windows] };
  const rows = [other, { ...quota, accountId: 'work', windows: [] }, home];
  const { store, update } = storeOf(() => rows, 'limits-button-current', ['claude-account', 'work']);
  Object.assign(store, { openThread: thread });
  mounted = mount(LimitsButton, { target: document.body, props: { store } });
  await settle();
  expect(button().textContent?.trim()).toBe('12%');
  expect(button().querySelector('svg.lucide-gauge')).not.toBeNull();
  expect(button().getAttribute('aria-label')).toContain("12% of Claude's weekly limit left on Home");

  update([{ ...quota, windows: [{ ...quota.windows[0]!, usedPercent: 32.5 }] }]);
  await settle();
  expect(button().textContent?.trim()).toBe('67.5%');
  update([{ ...quota, credits: { kind: 'balance', enabled: true, remaining: 42, limit: null, unlimited: false } }]);
  await settle();
  expect(button().textContent?.trim()).toBe('12%');
  button().click();
  await settle();
  expect(document.querySelector('[data-testid=limits-glance]')).not.toBeNull();
});

test('zero stays a percentage until reset, then the gauge stands alone', async () => {
  vi.useFakeTimers();
  const spent = { ...quota, windows: [{ ...quota.windows[0]!, usedPercent: 100, resetsAt: Date.now() + 60_000 }] };
  const { store } = storeOf(() => [spent], 'limits-button-out', ['claude-account']);
  Object.assign(store, { openThread: thread });
  mounted = mount(LimitsButton, { target: document.body, props: { store } });
  await settle();
  expect(button().textContent?.trim()).toBe('0%');
  expect(button().querySelector('svg.lucide-gauge')).not.toBeNull();
  vi.advanceTimersByTime(62_000);
  await settle();
  expect(button().textContent?.trim()).toBe('');
  expect(button().getAttribute('aria-label')).toBe('Account limits');
});

test('only a single identifiable subscription on the model route has a percentage', async () => {
  const gateway: NonNullable<AccountQuota['gateway']> = {
    kind: 'douane', entryId: 'a', display: 'accounts', accounts: 1, plan: null, status: 'ready', credits: [],
  };
  const codex = { ...quota, accountId: 'proxy:codex:a', providerId: 'codex', providerName: 'Codex', gateway };
  const { store, update } = storeOf(() => [quota, codex], 'limits-button-proxy', ['claude-account']);
  Object.assign(store, { openThread: { ...thread, model: 'codex/gpt-6.1' },
    settings: { subscriptionProxy: { enabled: true, kind: 'douane' } } });
  mounted = mount(LimitsButton, { target: document.body, props: { store } });
  await settle();
  expect(button().getAttribute('aria-label')).toContain("12% of Codex's weekly limit left");
  update([codex, { ...codex, accountId: 'proxy:codex:b', gateway: { ...gateway, entryId: 'b' } }]);
  await settle();
  expect(button().textContent?.trim()).toBe('');
  update([{ ...codex, accountId: 'proxy:codex:b', gateway: { ...gateway, entryId: 'b', status: 'disabled' } }, codex]);
  await settle();
  expect(button().textContent?.trim()).toBe('12%');
  update([{ ...codex, gateway: { ...gateway, display: 'average', accounts: 2 } }]);
  await settle();
  expect(button().textContent?.trim()).toBe('');
  update([{ ...codex, status: 'unavailable' }]);
  await settle();
  expect(button().textContent?.trim()).toBe('');
});

test('the default model uses the same gateway subscription as the composer', async () => {
  const account: AccountQuota = { ...quota, providerId: 'antigravity', accountId: 'proxy:antigravity:a',
    gateway: { kind: 'douane', entryId: 'a', display: 'accounts', accounts: 1, plan: null, status: 'ready', credits: [] } };
  const { store } = storeOf(() => [account], 'limits-button-default', []);
  Object.assign(store, { openThread: { ...thread, model: 'default' },
    composerChoice: () => ({ ...thread, model: 'antigravity/gemini-3-pro' }),
    settings: { subscriptionProxy: { enabled: true, kind: 'douane' } } });
  mounted = mount(LimitsButton, { target: document.body, props: { store } });
  await settle();
  expect(button().textContent?.trim()).toBe('12%');
});

test('an Auto kept to one version reads the only subscription that serves it', async () => {
  const row = (providerId: string, usedPercent: number): AccountQuota => ({ ...quota, providerId, accountId: `proxy:${providerId}:a`,
    windows: [{ id: 'week', label: 'Weekly', usedPercent, resetsAt: null }],
    gateway: { kind: 'douane', entryId: 'a', display: 'accounts', accounts: 1, plan: null, status: 'ready', credits: [] } });
  const { store } = storeOf(() => [row('opencode_go', 5), row('mistral', 88)], 'limits-button-dated-auto', []);
  Object.assign(store, { openThread: { ...thread, providerId: 'dsh', model: 'auto/deepseek-v4.1-flash-1017' },
    providerOf: () => ({ id: 'dsh', protocol: 'acp' }), modelOf: () => ({ sources: ['mistral'] }),
    settings: { subscriptionProxy: { enabled: true, kind: 'douane' } } });
  mounted = mount(LimitsButton, { target: document.body, props: { store } });
  await settle();
  expect(button().textContent?.trim()).toBe('12%');
});

test('an account used outside Douane lights a dot on the quiet gauge and names the account', async () => {
  const rows = [{ ...quota, label: 'nefreex2', windows: [{ id: 'month', label: 'Monthly', usedPercent: 84, resetsAt: null, outsidePercent: 40 }] },
    { ...quota, accountId: 'claude-work', label: 'Work', windows: [{ id: 'week', label: 'Weekly', usedPercent: 20, resetsAt: null }] }];
  const { store } = storeOf(() => rows, 'limits-button-leak', ['claude-account', 'claude-work']);
  mounted = mount(LimitsButton, { target: document.body, props: { store } });
  await settle();

  expect(button().textContent?.trim()).toBe('');
  expect(document.querySelector('[data-testid=limits-leak]')).not.toBeNull();
  expect(document.querySelector('[data-testid=nav-limits]')!.getAttribute('aria-label')).toBe('Account limits · 40% of nefreex2 (Claude) used outside Douane');
});

test('the dot follows each leaky window to its reset, one wake after another', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'setInterval', 'Date'] });
  const start = new Date('2026-11-17T10:00:00Z').getTime();
  vi.setSystemTime(start);
  const rows = [{ ...quota, windows: [
    { id: '5h', label: '5 hours', usedPercent: 30, resetsAt: start + 60 * 60_000, outsidePercent: 50 },
    { id: 'week', label: 'Weekly', usedPercent: 30, resetsAt: start + 120 * 60_000, outsidePercent: 20 },
  ] }];
  const { store } = storeOf(() => rows, 'limits-button-leak-chain', ['claude-account']);
  mounted = mount(LimitsButton, { target: document.body, props: { store } });
  await settle();
  const label = () => document.querySelector('[data-testid=nav-limits]')!.getAttribute('aria-label');
  expect(label()).toBe('Account limits · 50% of Home (Claude) used outside Douane');

  vi.advanceTimersByTime(61 * 60_000);
  await settle();
  expect(label()).toBe('Account limits · 20% of Home (Claude) used outside Douane');

  vi.advanceTimersByTime(60 * 60_000);
  await settle();
  expect(document.querySelector('[data-testid=limits-leak]')).toBeNull();
});
