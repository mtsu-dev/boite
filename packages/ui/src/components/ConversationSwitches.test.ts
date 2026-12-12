import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import ConversationSwitches from './ConversationSwitches.svelte';
import { chatPrefs, CHAT_PREFS_STORAGE_KEY, readChatPrefs } from '../lib/chat-prefs.svelte';
import { strings } from '../lib/strings';

let running: Record<string, unknown> | null = null;

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  localStorage.clear();
  Object.assign(chatPrefs, readChatPrefs());
});

test('file grouping and automatic previews default to compact and persist independently', () => {
  running = mount(ConversationSwitches, { target: document.body, props: { part: 'conversation' } });
  flushSync();
  const group = document.querySelector<HTMLInputElement>('[data-testid=chat-group-changes]')!;
  const preview = document.querySelector<HTMLInputElement>('[data-testid=chat-expand-diffs]')!;
  expect(group.checked).toBe(true);
  expect(preview.checked).toBe(false);
  group.click(); preview.click(); flushSync();
  expect(readChatPrefs()).toEqual({ groupChanges: false, expandDiffs: true, typingCorrection: true, coldResume: 'ask' });
  localStorage.setItem(CHAT_PREFS_STORAGE_KEY, JSON.stringify({ groupChanges: true, expandDiffs: false }));
  window.dispatchEvent(new StorageEvent('storage', { key: CHAT_PREFS_STORAGE_KEY })); flushSync();
  expect(group.checked).toBe(true);
  expect(preview.checked).toBe(false);
});

test('typing correction is on until its switch turns it off, and the choice is kept on this device', () => {
  running = mount(ConversationSwitches, { target: document.body, props: { part: 'conversation' } });
  flushSync();
  const correction = document.querySelector<HTMLInputElement>('[data-testid=chat-typing-correction]')!;
  expect(correction.checked).toBe(true);
  correction.click(); flushSync();
  expect(chatPrefs.typingCorrection).toBe(false);
  expect(readChatPrefs().typingCorrection).toBe(false);
  // A preference saved before the switch existed reads as on: nothing changes until it is turned off.
  localStorage.setItem(CHAT_PREFS_STORAGE_KEY, JSON.stringify({ groupChanges: true, expandDiffs: false }));
  expect(readChatPrefs().typingCorrection).toBe(true);
});

test('resuming a long conversation asks by default, and a remembered answer is changed or taken back here, desktop and phone', async () => {
  for (const phone of [false, true]) {
    running = mount(ConversationSwitches, { target: document.body, props: { part: 'conversation', phone } });
    flushSync();
    const current = () => document.querySelector<HTMLButtonElement>('[data-testid=cold-resume-current]')!;
    expect(current().textContent).toContain(strings.settings.coldResumeValues.ask);
    for (const pick of ['compact', 'send', 'ask'] as const) {
      current().click(); flushSync();
      document.querySelector<HTMLButtonElement>(`[data-testid=cold-resume-${pick}]`)!.click(); flushSync();
      expect(chatPrefs.coldResume).toBe(pick);
      expect(readChatPrefs().coldResume).toBe(pick);
      expect(current().textContent).toContain(strings.settings.coldResumeValues[pick]);
    }
    unmount(running, { outro: false });
    running = null;
  }
  // A value this build does not know reads as asking.
  localStorage.setItem(CHAT_PREFS_STORAGE_KEY, JSON.stringify({ coldResume: 'later' }));
  expect(readChatPrefs().coldResume).toBe('ask');
});

test('the list part holds the grouping alone, and a phone, whose list display options hold it, has none', () => {
  running = mount(ConversationSwitches, { target: document.body, props: { part: 'list' } });
  flushSync();
  expect(document.querySelector('[data-testid=setting-group-working-threads]')).not.toBeNull();
  expect(document.querySelector('[data-testid=setting-chat-artifacts]')).toBeNull();
  unmount(running, { outro: false });
  running = mount(ConversationSwitches, { target: document.body, props: { part: 'list', phone: true } });
  flushSync();
  expect(document.querySelector('[data-testid=setting-group-working-threads]')).toBeNull();
  unmount(running, { outro: false });
  running = mount(ConversationSwitches, { target: document.body, props: { part: 'conversation', phone: true } });
  flushSync();
  expect(document.querySelector('[data-testid=setting-chat-artifacts]')).not.toBeNull();
  expect(document.querySelector('[data-testid=chat-group-changes]')).not.toBeNull();
});

test('keep the screen on shows only where this device can hold its screen, starts off, and says when the device refused', async () => {
  // jsdom has no wake lock: the switch is absent, as on a plain http page or in the desktop app.
  running = mount(ConversationSwitches, { target: document.body, props: { part: 'conversation', phone: true } });
  flushSync();
  expect(document.querySelector('[data-testid=setting-keep-screen-on]')).toBeNull();
  unmount(running, { outro: false });
  running = null;

  const request = vi.fn(async () => { throw new DOMException('Battery saver is on', 'NotAllowedError'); });
  vi.stubGlobal('isSecureContext', true);
  Object.defineProperty(navigator, 'wakeLock', { configurable: true, value: { request } });
  vi.resetModules();
  try {
    await (await import('../lib/i18n.svelte')).loadLocale('en');
    const { default: Switches } = await import('./ConversationSwitches.svelte');
    const { keepScreenOn } = await import('../lib/keep-screen-on.svelte');
    const { strings } = await import('../lib/strings');
    // The modules above are fresh copies, Svelte's runtime among them: mount with the same one.
    const { mount, unmount, flushSync } = await import('svelte');
    const view = mount(Switches, { target: document.body, props: { part: 'conversation', phone: true } });
    flushSync();
    const toggle = document.querySelector<HTMLInputElement>('[data-testid=setting-keep-screen-on]')!;
    expect(toggle.checked).toBe(false);
    keepScreenOn.want(true);
    expect(request).not.toHaveBeenCalled();
    toggle.click(); flushSync();
    expect(request).toHaveBeenCalledTimes(1);
    await vi.waitFor(() => expect(keepScreenOn.state).toBe('refused'));
    flushSync();
    expect(document.body.textContent).toContain(strings.settings.keepScreenOnRefused);
    toggle.click(); flushSync();
    expect(document.body.textContent).not.toContain(strings.settings.keepScreenOnRefused);
    keepScreenOn.want(false);
    unmount(view, { outro: false });
  } finally {
    delete (navigator as { wakeLock?: unknown }).wakeLock;
    vi.unstubAllGlobals();
  }
});
