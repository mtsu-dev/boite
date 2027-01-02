import { afterEach, beforeAll, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../test/fake-client';
import ContextControl from './ContextControl.svelte';
import { contextPopup } from '../lib/idle-parts';
import { strings } from '../lib/strings';

let view: ReturnType<typeof mount> | undefined;
// The details are their own chunk: here before the first click, as the idle prefetch has it in the app.
beforeAll(async () => { await contextPopup.load(); });
afterEach(() => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  document.body.replaceChildren();
});
const control = () => document.querySelector<HTMLButtonElement>('[data-testid="context-compact"]')!;
function open() {
  document.querySelector<HTMLButtonElement>('[data-testid="context-trigger"]')!.click();
  flushSync();
}

test('the meter follows the automatic compaction threshold and keeps a smaller model window', async ({ ready }) => {
  const { store } = await ready();
  await store.open('t-trace');
  store.openThread!.context = { tokens: 212_569, window: 1_000_000, at: 0,
    breakdown: { input: 150_000, cache: 50_000, output: 12_569 } };
  store.settings = { ...store.settings!, autoCompact: { tokens: 250_000, moments: ['turn-end'] } };
  view = mount(ContextControl, { target: document.body, props: { store } });
  flushSync(); open();
  const meter = () => document.querySelector<HTMLElement>('[data-testid="context-meter"]')!;
  const popup = () => document.querySelector<HTMLElement>('[data-testid="context-popup"]')!;
  const exact = (n: number) => n.toLocaleString();
  expect(meter().dataset.percent).toBe('85');
  expect(meter().dataset.level).toBe('high');
  // What is left, in words beside the ring: the one form on every width.
  expect(meter().querySelector('.percent')!.textContent).toBe('15% context left');
  // The hover title names the cache chip beside the percentage too, as the label read to screen readers does.
  const trigger = meter().querySelector('[data-testid=context-trigger]')!;
  expect(trigger.getAttribute('title')).toMatch(/^Context: 15% left, Prompt cache warm/);
  expect(trigger.getAttribute('title')).toBe(trigger.getAttribute('aria-label'));
  expect(popup().querySelector('.total .num')!.textContent).toBe(`${exact(212_569)} / ${exact(250_000)}`);
  // The heading names its share: used, where the chip beside the ring says what is left.
  expect(popup().querySelector('[data-testid="context-percent"]')!.textContent).toBe('85% used');
  expect(popup().querySelector('[data-testid="context-remaining"]')!.textContent).toBe(`${exact(37_431)} tokens before auto-compaction`);
  expect(popup().querySelector<HTMLElement>('.bar .input')!.style.width).toBe('60%');
  const info = popup().querySelector<HTMLButtonElement>('[data-testid="context-info"]')!;
  const detail = document.getElementById(info.getAttribute('aria-controls')!)!;
  expect(info.getAttribute('aria-expanded')).toBe('false');
  expect(detail.hidden).toBe(true);
  info.click(); flushSync();
  expect(info.getAttribute('aria-expanded')).toBe('true');
  expect(detail.hidden).toBe(false);
  expect(detail.querySelector('dl')!.textContent).toContain(exact(150_000));
  expect(popup().querySelector('[data-testid="context-auto-compact"]')!.textContent).toBe('Auto-compaction threshold. The model supports ' + exact(1_000_000) + ' tokens.');
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); flushSync();
  expect(detail.hidden).toBe(true);
  expect(info.getAttribute('aria-expanded')).toBe('false');
  expect(popup()).not.toBeNull();

  for (const [window, threshold, percent, limit, notice] of [
    [128_000, 250_000, '100', 128_000, false],
    [250_000, 250_000, '85', 250_000, false],
    [1_000_000, null, '21', 1_000_000, false],
    [null, 250_000, '85', 250_000, true],
    [0, 250_000, '85', 250_000, true],
    [-1, 250_000, '85', 250_000, true],
  ] as const) {
    store.openThread!.context = { ...store.openThread!.context!, window };
    store.settings = { ...store.settings!, autoCompact: { tokens: threshold, moments: ['turn-end'] } };
    flushSync();
    expect(meter().dataset.percent).toBe(percent);
    expect(popup().querySelector('.total .num')!.textContent).toBe(`${exact(212_569)} / ${exact(limit)}`);
    // Past a 128K window the line says by how much, not "0 tokens available".
    expect(popup().querySelector('[data-testid="context-remaining"]')!.textContent).toBe(limit < 212_569
      ? strings.thread.contextOver(exact(212_569 - limit))
      : notice ? strings.thread.contextRemainingCompact(exact(limit - 212_569)) : strings.thread.contextRemaining(exact(limit - 212_569)));
    expect(!!popup().querySelector('[data-testid="context-auto-compact"]')).toBe(notice);
    if (notice) expect(popup().querySelector('[data-testid="context-auto-compact"]')!.textContent).toBe('Auto-compaction threshold.');
  }
  store.settings = { ...store.settings!, autoCompact: null };
  flushSync();
  expect(meter().dataset.percent).toBe('');
  expect(popup().querySelector('.total .num')!.textContent).toBe(exact(212_569));
  expect(popup().querySelector('[data-testid="context-remaining"]')).toBeNull();
  expect(popup().querySelector('[data-testid="context-auto-compact"]')).toBeNull();
});

test('the core can disable a locally supported control and no action escapes a pending capability read', async ({ ready }) => {
  const { store, client } = await ready();
  await store.open('t-trace');
  store.openThread!.sessionId = 'session';
  const capabilities = await client.call('threads.capabilities', { threadId: 't-trace' });
  let release!: (value: typeof capabilities) => void;
  vi.spyOn(store, 'threadCapabilities').mockImplementation(() => new Promise(resolve => { release = resolve; }));
  const compact = vi.spyOn(store, 'compact').mockResolvedValue('turn-compact');
  view = mount(ContextControl, { target: document.body, props: { store } });
  flushSync(); open();
  expect(control().disabled).toBe(true);
  control().click();
  expect(compact).not.toHaveBeenCalled();
  release({ ...capabilities, compaction: { supported: true, available: false, reason: 'provider-unavailable' } });
  await vi.waitFor(() => expect(control().title).toBe(strings.composer.compactUnavailable));
  expect(control().disabled).toBe(true);
  expect(compact).not.toHaveBeenCalled();
});

test('capability errors fail closed, while an older core keeps the existing local fallback', async ({ ready }) => {
  const { store } = await ready();
  await store.open('t-trace');
  store.openThread!.sessionId = 'session';
  const read = vi.spyOn(store, 'threadCapabilities').mockRejectedValue(new Error('lost connection'));
  view = mount(ContextControl, { target: document.body, props: { store } });
  flushSync(); open();
  await vi.waitFor(() => expect(control().title).toBe(strings.composer.compactUnavailable));
  expect(control().disabled).toBe(true);
  read.mockResolvedValue(null);
  store.openThread!.selectionVersion = (store.openThread!.selectionVersion ?? 0) + 1;
  flushSync();
  await vi.waitFor(() => expect(control().disabled).toBe(false));
  store.connection = 'closed'; flushSync();
  expect(control().disabled).toBe(true);
});

test('a late capability reply cannot enable the next thread control', async ({ ready }) => {
  const { store, client } = await ready();
  await store.open('t-trace');
  store.openThread!.sessionId = 'first';
  const available = await client.call('threads.capabilities', { threadId: 't-trace' });
  let release!: (value: typeof available) => void;
  vi.spyOn(store, 'threadCapabilities').mockImplementation(id => id === 't-trace'
    ? new Promise(resolve => { release = resolve; })
    : Promise.resolve({ ...available, threadId: id, compaction: { supported: false, available: false, reason: 'unsupported' } }));
  view = mount(ContextControl, { target: document.body, props: { store } });
  flushSync(); open();
  await store.open('t-descriptors');
  store.openThread!.sessionId = 'second'; flushSync();
  await vi.waitFor(() => expect(control().title).toBe(strings.composer.compactUnavailable));
  release({ ...available, compaction: { supported: true, available: true, reason: null } });
  await Promise.resolve(); flushSync();
  expect(control().disabled).toBe(true);
});

test('the popup counts every compaction and prompt of the thread, the mid-turn ones included', async ({ ready }) => {
  const { store } = await ready({ readability: true });
  await store.open('t-readable');
  view = mount(ContextControl, { target: document.body, props: { store } });
  flushSync(); open();
  const row = (id: string) => document.querySelector<HTMLElement>(`[data-testid="${id}"]`);
  await vi.waitFor(() => expect(row('context-stats')).not.toBeNull());
  expect(row('context-compactions')!.querySelector('dt')!.textContent).toBe('Compactions');
  // One inside the first request's work, one automatic between turns.
  expect(row('context-compactions')!.querySelector('dd')!.textContent).toBe('2');
  expect(row('context-prompts')!.textContent).toBe('Messages sent2');
});

test('Tab passes the ring by; Enter opens the details, one Escape shuts them and says what Compact does', async ({ ready }) => {
  const { store } = await ready();
  await store.open('t-trace');
  view = mount(ContextControl, { target: document.body, props: { store } });
  flushSync();
  const trigger = document.querySelector<HTMLButtonElement>('[data-testid="context-trigger"]')!;
  const popup = () => document.querySelector('[data-testid="context-popup"]');
  trigger.focus(); flushSync();
  expect(popup()).toBeNull();
  trigger.click(); flushSync();
  expect(popup()).not.toBeNull();
  // The line under Compact says what it does, or why it is off.
  const hint = document.querySelector('[data-testid="context-compact-hint"]')!.textContent;
  if (!document.querySelector<HTMLButtonElement>('[data-testid="context-compact"]')!.disabled) expect(hint).toBe(strings.composer.compactHint);
  else expect(hint).not.toBe('');
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); flushSync();
  expect(trigger.getAttribute('aria-expanded')).toBe('false');
});

test('an empty meter, unmeasured or compacted, keeps a plain outline and no fill', async ({ ready }) => {
  const { store } = await ready();
  await store.open('t-trace');
  store.openThread!.context = null as never;
  view = mount(ContextControl, { target: document.body, props: { store } });
  flushSync();
  const meter = () => document.querySelector<HTMLElement>('[data-testid="context-meter"]')!;
  expect(meter().dataset.empty).toBe('true');
  store.openThread!.context = { tokens: 120_000, window: 200_000, at: 0 };
  flushSync();
  expect(meter().dataset.empty).toBeUndefined();
  store.openThread!.context = { tokens: 120_000, window: 200_000, at: 0, pending: true };
  flushSync();
  expect(meter().dataset.empty).toBe('true');
});

test('a tap opens the details with its click, not with the pointer that comes before it', async ({ ready }) => {
  const { store } = await ready();
  await store.open('t-trace');
  store.openThread!.context = { tokens: 850, window: 1_000, at: 0 };
  view = mount(ContextControl, { target: document.body, props: { store } });
  flushSync();
  const root = document.querySelector<HTMLElement>('[data-testid="context-meter"]')!;
  const shown = () => document.querySelector('[data-testid="context-popup"]') !== null;
  root.dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'touch' }));
  // The mouse a phone plays for pages that know no touch.
  root.dispatchEvent(new MouseEvent('mouseenter'));
  flushSync();
  expect(shown()).toBe(false);
  open();
  expect(shown()).toBe(true);
});

test('a mouse that rests on the meter opens the details', async ({ ready }) => {
  const { store } = await ready();
  await store.open('t-trace');
  store.openThread!.context = { tokens: 850, window: 1_000, at: 0 };
  view = mount(ContextControl, { target: document.body, props: { store } });
  flushSync();
  document.querySelector<HTMLElement>('[data-testid="context-meter"]')!.dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
  flushSync();
  expect(document.querySelector('[data-testid="context-popup"]')).not.toBeNull();
});

test('a warm clock says so when the last turn read nothing from the cache', async ({ ready }) => {
  const { store } = await ready();
  await store.open('t-trace');
  const stats = vi.spyOn(store, 'threadStats');
  const missed = () => document.querySelector('[data-testid="prompt-cache-missed"]')?.textContent ?? null;
  for (const [readTokens, prompts, note] of [
    [0, 2, strings.thread.cacheMissed],
    // The first turn of a conversation has nothing to read.
    [0, 1, null],
    [12_400, 2, null],
  ] as const) {
    stats.mockResolvedValue({ threadId: 't-trace', compactions: 0, prompts });
    const thread = store.openThread!;
    thread.promptCache = { at: Date.now(), ttlSeconds: 3600, source: 'reported', readTokens, model: thread.model, accountId: thread.accountId };
    view = mount(ContextControl, { target: document.body, props: { store } });
    flushSync(); open();
    await vi.waitFor(() => expect(document.querySelector('[data-testid="context-stats"]')).not.toBeNull());
    expect(document.querySelector('[data-testid="prompt-cache-read"]')!.textContent).toBe(strings.thread.cacheReadLast + readTokens.toLocaleString());
    expect(missed()).toBe(note);
    unmount(view, { outro: false });
    view = undefined;
  }
  stats.mockRestore();
});
