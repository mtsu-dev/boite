import { afterEach, beforeAll, expect, test, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { mount, unmount } from 'svelte';
import App from '../App.svelte';
import { store } from '../lib/store.svelte';
import { closeTour } from '../lib/onboarding.svelte';
import { archiveThread } from '../lib/archive';
import type { FakeClient } from '../lib/fake-client';
import { workspace } from '../lib/workspace.svelte';
import { strings } from '../lib/strings';
import { voice as voicePrefs } from '../lib/voice-prefs.svelte';

/** The phone has no General page: the archive it can fill must be reachable from its own settings list. */

const { openUrl } = vi.hoisted(() => ({ openUrl: vi.fn(async (_url: string) => {}) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl }));

// The app fetches Settings at idle: a cold worker compiles them for longer than a scenario waits.
beforeAll(async () => { await import('./SettingsShell.svelte'); }, 120_000);

let running: Record<string, unknown> | null = null;
// jsdom has no scrolling: a page opened on a card scrolls to it.
Element.prototype.scrollIntoView ??= vi.fn();

afterEach(() => {
  vi.unstubAllGlobals();
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  window.localStorage.clear();
});

async function waitFor(check: () => boolean, attempts = 2000): Promise<void> {
  for (let attempt = 0; attempt < attempts; attempt++) {
    if (check()) return;
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  throw new Error(`gave up waiting, body was:\n${document.body.textContent ?? ''}`);
}

function query<T extends Element = HTMLElement>(selector: string): T {
  const found = document.querySelector<T>(selector);
  if (!found) throw new Error(`nothing matches ${selector}`);
  return found;
}

/** A phone-width window: only the layout query answers yes. */
function phoneWidth() {
  vi.stubGlobal('matchMedia', (media: string) => Object.assign(new EventTarget(), {
    media, matches: media.includes('max-width: 720px'), onchange: null, addListener() {}, removeListener() {}
  }));
}

test('a thread archived on the phone comes back from its own settings list', async () => {
  phoneWidth();
  window.history.replaceState(null, '', '/?fake=1&open=recent');
  const target = document.createElement('div');
  document.body.appendChild(target);
  store.booted = false;
  store.openThread = null;
  store.draft = null;
  store.page = 'chat';
  store.composerStates = {};
  store.projectPickerOpen = false;
  closeTour();
  running = mount(App, { target });
  await waitFor(() => store.booted && (store.openThread !== null || store.draft !== null));

  const client = store.client as FakeClient;
  expect(await archiveThread(store, 't-trace')).toBe(true);
  await waitFor(() => !store.threads.some((t) => t.id === 't-trace' && !t.archived));
  const account = (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
  const merged = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: account.id, title: 'Merged phone conversation', worktree: { branch: 'merged-phone-fixture' } });
  client.setMergedPrFixture(merged.id, { repository: 'github.com/example/repo', branch: merged.branch!, tip: 'a'.repeat(40), clean: true, candidates: [{ repository: 'github.com/example/repo', branch: merged.branch!, sha: 'a'.repeat(40), number: 7, url: 'https://github.com/example/repo/pull/7', mergedAt: '2026-10-01T12:00:00Z' }] });
  // This version asks the agent after a merge; a `pr-merged` archive is one an older core made.
  const turn = await client.call('turns.start', { threadId: merged.id, prompt: 'Finish the change.' });
  await waitFor(() => store.threads.find(thread => thread.id === merged.id)?.status === 'idle');
  expect((await client.call('threads.get', { threadId: merged.id })).turns.find(row => row.id === turn.id)?.status).toBe('done');
  await client.call('threads.markRead', { threadId: merged.id });
  client.setMergedPrArchive(merged.id, { number: 7, url: 'https://github.com/example/repo/pull/7' });
  store.showSettings('general');
  await waitFor(() => document.querySelector('[data-testid=mobile-settings-general]') !== null);
  query<HTMLButtonElement>('[data-testid=mobile-settings-archived]').click();
  // The page of its own reads the list at once: no second tap on Show.
  await waitFor(() => document.querySelector('[data-testid=archived-restore]') !== null);
  expect(query('[data-testid=archived-list]').textContent).toContain('Finish the trace tab');
  const mergedReason = query(`[data-thread-id="${merged.id}"] [data-testid=archive-merged-reason]`);
  expect(mergedReason.textContent).toContain('Archived after PR #7 merged');
  expect(mergedReason.querySelector('a')?.getAttribute('href')).toBe('https://github.com/example/repo/pull/7');
  expect(mergedReason.closest('li')?.querySelector('time')?.getAttribute('datetime')).not.toBeNull();
  query<HTMLButtonElement>('[data-thread-id=t-trace] [data-testid=archived-restore]').click();
  await waitFor(() => store.threads.find((t) => t.id === 't-trace')?.archived === false);

  // Back climbs to the archive's group, General, then Home.
  query<HTMLButtonElement>('[data-testid=mobile-settings-back]').click();
  await waitFor(() => document.querySelector('[data-testid=mobile-settings-general]') !== null);
  query<HTMLButtonElement>('[data-testid=mobile-settings-back]').click();
  await waitFor(() => document.querySelector('[data-testid=mobile-settings-home]') !== null);

  // The desktop's jump to the card (palette, project menu) lands on the same page here.
  // The jump scrolls the card into view, which jsdom does not draw.
  Element.prototype.scrollIntoView ??= vi.fn();
  store.showSettings('general', 'archived');
  await waitFor(() => document.querySelector('[data-testid=archived-list], [data-testid=archived-empty]') !== null);
  expect(document.querySelector('[data-testid=archived-show]')).toBeNull();
  expect(query('[data-testid=mobile-settings-detail]')).toBeTruthy();
  expect(query(`[data-thread-id="${merged.id}"] [data-testid=archive-merged-reason]`).textContent).toContain('PR #7');
  query<HTMLButtonElement>(`[data-thread-id="${merged.id}"] [data-testid=archived-restore]`).click();
  await waitFor(() => store.threads.find(thread => thread.id === merged.id)?.archived === false);
  // A restored checkout is never asked about.
  expect(await client.sweepMergedPrArchives()).toBe(0);
});

test('the phone replays the tour from General, as the desktop does', async () => {
  phoneWidth();
  // The composer behind the tour measures itself; jsdom has no observer.
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
  window.history.replaceState(null, '', '/?fake=1&open=recent');
  const target = document.createElement('div');
  document.body.appendChild(target);
  store.booted = false;
  store.page = 'chat';
  closeTour();
  running = mount(App, { target });
  await waitFor(() => store.booted);
  store.showSettings('general');
  await waitFor(() => document.querySelector('[data-testid=mobile-settings-general] [data-testid=settings-tour]') !== null);
  query<HTMLButtonElement>('[data-testid=settings-tour]').click();
  await waitFor(() => document.querySelector('[data-testid=onboarding]') !== null);
  expect(store.page).toBe('chat');
  expect([...document.querySelectorAll('[data-testid=onboarding] .dot')].map(dot => dot.getAttribute('data-testid'))).toEqual(['onboarding-dot-welcome', 'onboarding-dot-reach']);
  closeTour();
});

test('the phone settings list the desktop\'s families, each page a peer row, General holding the phone\'s pages, Usage and Limits on one screen', async () => {
  phoneWidth();
  // The usage chart and the composer measure themselves; jsdom has no observer.
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
  window.history.replaceState(null, '', '/?fake=1');
  const target = document.createElement('div');
  document.body.appendChild(target);
  store.booted = false;
  store.openThread = null;
  store.draft = null;
  store.page = 'chat';
  store.composerStates = {};
  store.projectPickerOpen = false;
  closeTour();
  running = mount(App, { target });
  await waitFor(() => store.booted && (store.openThread !== null || store.draft !== null));

  const shown = (id: string) => () => document.querySelector(`[data-testid=${id}]`) !== null;
  const home = shown('mobile-settings-home');
  const back = async (to = home) => { query<HTMLButtonElement>('[data-testid=mobile-settings-back]').click(); await waitFor(to); };
  const rows = (screen: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid=${screen}] .row`)].map(row => row.dataset.testid);
  const general = shown('mobile-settings-general');
  const advanced = shown('mobile-settings-advanced');
  const open = async (id: string, screen: () => boolean) => { query<HTMLButtonElement>(`[data-testid=${id}]`).click(); await waitFor(screen); };
  store.showSettings();
  await waitFor(home);
  expect(rows('mobile-settings-home')).toEqual([
    'settings-tab-general', 'settings-tab-voice', 'settings-tab-appearance', 'settings-tab-accounts', 'settings-tab-plugins', 'settings-tab-mcp', 'settings-tab-brain', 'settings-tab-limits', 'settings-tab-usage',
    'settings-tab-browser', 'mobile-settings-connection', 'settings-tab-advanced', 'settings-tab-resources', 'settings-tab-task-manager', 'settings-tab-experiments', 'settings-tab-diagnostics'
  ]);
  // A row holding one value shows it before its chevron: the theme and language, the machine reached, dictation on or off once read.
  expect(query('[data-testid=settings-tab-appearance-value]').textContent).toBe(`${strings.settings.themeSystem} · ${strings.settings.languageNames.en}`);
  expect(query('[data-testid=mobile-settings-connection-value]').textContent?.trim()).not.toBe('');
  await waitFor(shown('settings-tab-voice-value'));
  // Dictation switched on reads On with an engine ready and Not set up without one; Off only follows the switch.
  expect([strings.settings.homeOn, strings.settings.homeNotSetUp]).toContain(query('[data-testid=settings-tab-voice-value]').textContent);
  voicePrefs.setEnabled(false);
  await waitFor(() => query('[data-testid=settings-tab-voice-value]').textContent === strings.settings.homeOff);
  voicePrefs.setEnabled(true);
  // The rows stand under the desktop's four family heads, Advanced named like the others.
  expect([...document.querySelectorAll<HTMLElement>('[data-testid=mobile-settings-home] [data-testid=settings-family]')].map(family => [family.dataset.family, family.querySelector('h2')?.textContent ?? null])).toEqual([
    ['app', 'App'], ['agents', 'Agents'], ['connections', 'Connections'], ['advanced', 'Advanced']
  ]);
  // The header already says Settings, and the list's display options group the threads.
  expect(document.querySelector('[data-testid=mobile-settings-home] h1')).toBeNull();
  // The desktop's search is the home's first row: its results take the families' place, a pick opens the page.
  expect(query('[data-testid=mobile-settings-home]').firstElementChild?.getAttribute('data-testid')).toBe('settings-home');
  const search = query<HTMLInputElement>('[data-testid=mobile-settings-home] [data-testid=settings-search]');
  // The buttons' card is a desktop's: the phone's search leads nowhere it lacks.
  search.value = strings.controls.heading;
  search.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => document.querySelector('[data-testid=settings-search-results], [data-testid=settings-search-empty]') !== null);
  expect([...document.querySelectorAll('[data-testid=settings-search-result]')].some((result) => result.textContent?.includes(strings.controls.heading))).toBe(false);
  // The Display card's own rows are found by name, not only its accent and language.
  for (const row of [strings.settings.theme, strings.settings.chatWidth, strings.settings.colors.title]) {
    search.value = row;
    search.dispatchEvent(new Event('input', { bubbles: true }));
    await waitFor(() => [...document.querySelectorAll('[data-testid=settings-search-result]')].some((result) => result.textContent?.includes(row)));
  }
  search.value = strings.settings.tabs.appearance;
  search.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(shown('settings-search-results'));
  expect(document.querySelector('[data-testid=mobile-settings-home] [data-testid=settings-family]')).toBeNull();
  query<HTMLButtonElement>('[data-testid=settings-search-result]').click();
  await waitFor(() => store.settingsTab === 'appearance' && document.querySelector('[data-testid=mobile-settings-header]') !== null);
  await back();
  expect(query<HTMLInputElement>('[data-testid=settings-search]').value).toBe('');
  expect(document.querySelectorAll('[data-testid=mobile-settings-home] [data-testid=settings-family]')).toHaveLength(4);
  // A setting found deep in a page opens that page at its card, lit up, not at the page's top.
  const again = query<HTMLInputElement>('[data-testid=mobile-settings-home] [data-testid=settings-search]');
  again.value = strings.presence.show;
  again.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(shown('settings-search-results'));
  query<HTMLButtonElement>('[data-testid=settings-search-result]').click();
  await waitFor(() => document.querySelector('[data-testid=mobile-settings-general] #settings-discord-presence')?.classList.contains('settings-flash') === true);
  await back();
  expect(document.documentElement.classList.contains('settings-detail-open')).toBe(false);
  await open('settings-tab-general', general);
  expect(rows('mobile-settings-general')).toEqual([
    'mobile-settings-conversations', 'mobile-settings-phone', 'mobile-settings-archived', 'mobile-settings-worktrees'
  ]);
  // Privacy is two switches: a card at the index's foot, out of the notifications.
  await waitFor(() => document.querySelector('[data-testid=mobile-settings-general] [data-testid=telemetry-settings]') !== null);
  // A page carries its own header, so the app drops its own over it: one header a screen.
  expect(document.documentElement.classList.contains('settings-detail-open')).toBe(true);
  await back();
  // Diagnostics, Memory and processes and the task manager are rows of Home, so System's index holds its compaction card alone.
  await open('settings-tab-advanced', advanced);
  expect(rows('mobile-settings-advanced')).toEqual([]);
  expect(document.querySelector('[data-testid=setting-group-working-threads]')).toBeNull();
  await back();

  // The one experiment has its switch on the Experiments page; the Whip, finished, keeps its own in Appearance.
  expect(document.querySelector('[data-testid=settings-tab-experiments]')).not.toBeNull();
  await open('settings-tab-advanced', advanced);

  Element.prototype.scrollIntoView ??= vi.fn();
  // Compaction is one card, at the index's foot.
  await waitFor(() => document.querySelector('[data-testid=mobile-settings-advanced] [data-testid=compaction-settings]') !== null);
  for (const type of ['common', 'agent', 'subagent', 'bot']) {
    expect(document.querySelector(`[data-testid=compaction-target-${type}]`)).not.toBeNull();
  }
  query<HTMLButtonElement>('[data-testid=compaction-target-subagent]').click();
  await waitFor(() => document.querySelector('[data-testid=compaction-inherited]') !== null);
  expect(query<HTMLInputElement>('[data-testid=compaction-customize]').checked).toBe(false);
  await back();

  // The keys sit at the foot of Providers; the browser profiles have their own page under Connections.
  await open('settings-tab-accounts', () => document.querySelector('[data-testid=secrets-card]') !== null);
  expect(document.querySelector('[data-testid=browser-profiles-card]')).toBeNull();
  await back();
  await open('settings-tab-browser', () => document.querySelector('[data-testid=browser-page] [data-testid=browser-profiles-card]') !== null);
  // A page of this device's settings alone says so once under its title; its card carries no tag.
  expect(query('[data-testid=mobile-settings-page-scope]').textContent?.trim()).toBe(strings.settings.scopeDevice);
  expect(document.querySelector('[data-testid=browser-profiles-card] [data-testid=card-scope]')).toBeNull();
  await back();

  await open('settings-tab-general', general);
  query<HTMLButtonElement>('[data-testid=mobile-settings-phone]').click();
  await waitFor(() => document.querySelector('[data-testid=phone-settings]') !== null);
  expect(document.querySelector('[data-testid=telemetry-settings]')).toBeNull();
  await back(general);
  await back();

  // Usage is a page of Limits: the entry opens on the limits, its tab on the usage.
  query<HTMLButtonElement>('[data-testid=settings-tab-limits]').click();
  await waitFor(() => store.settingsTab === 'limits' && document.querySelector('[data-testid=mobile-usage-tab-limits][aria-selected=true]') !== null);
  query<HTMLButtonElement>('[data-testid=mobile-usage-tab-usage]').click();
  await waitFor(() => store.settingsTab === 'usage' && document.querySelector('[data-testid=mobile-usage-tab-usage][aria-selected=true]') !== null);
  await back();

  // Appearance holds visual choices only, and leaves the desktop's rows behind.
  query<HTMLButtonElement>('[data-testid=settings-tab-appearance]').click();
  await waitFor(() => document.querySelector('[data-testid=appearance-page]') !== null);
  for (const id of ['chat-width-comfortable', 'terminal-gpu', 'settings-buttons', 'start-in-drafts', 'setting-edge-scrollbars', 'setting-chat-artifacts', 'chat-group-changes']) expect(document.querySelector(`[data-testid=${id}]`)).toBeNull();
  expect(query<HTMLInputElement>('[data-testid=setting-whip]').checked).toBe(false);
  await back();

  // The conversation switches sit under General, as on the desktop.
  await open('settings-tab-general', general);
  query<HTMLButtonElement>('[data-testid=mobile-settings-conversations]').click();
  await waitFor(() => document.querySelector('[data-testid=setting-chat-artifacts]') !== null);
  for (const id of ['setting-preview-comments', 'chat-group-changes', 'chat-expand-diffs']) expect(document.querySelector(`[data-testid=${id}]`), id).not.toBeNull();
  // How agents answer is the machine's, a phone reaches it here too, under the machine's name.
  for (const id of ['setting-async-questions', 'setting-short-answers', 'setting-tool-summaries']) expect(document.querySelector(`[data-testid=agent-replies] [data-testid=${id}]`), id).not.toBeNull();
  // Two of the page's three cards are the machine's: the page says the machine once, and this phone's switches say their own.
  expect(query('#settings-conversations [data-testid=card-scope]').dataset.kind).toBe('device');
  expect(document.querySelector('[data-testid=agent-replies] [data-testid=card-scope]')).toBeNull();
  expect(document.querySelector('[data-testid=mobile-settings-page-scope]')?.textContent?.trim()).not.toBe(strings.settings.scopeDevice);
  expect(document.querySelector('[data-testid=setting-group-working-threads]')).toBeNull();
  await back(general);
  await back();

  // Providers, the desktop's third group, has its page here too.
  query<HTMLButtonElement>('[data-testid=settings-tab-accounts]').click();
  await waitFor(() => document.querySelector('[data-testid=accounts-page]') !== null);
});

test('on a phone too, a page of one machine is picked above it without moving the window', async () => {
  phoneWidth();
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
  window.history.replaceState(null, '', '/?fake=1&machines=1');
  const target = document.createElement('div');
  document.body.appendChild(target);
  store.booted = false;
  store.page = 'chat';
  closeTour();
  running = mount(App, { target });
  await waitFor(() => store.booted && workspace.machines.length === 2 && workspace.machines.every((machine) => machine.store.connection === 'ready'));
  const remote = workspace.machines.find((machine) => machine.store !== store)!;
  // The fake's second machine is a Linux builder, where Mute agents is greyed out: make it a Windows one.
  remote.store.core!.os = 'windows';
  await remote.store.client!.call('settings.set', { muteAgents: true });
  await store.client!.call('settings.set', { muteAgents: true });
  store.showSettings('general', 'quiet');
  await waitFor(() => document.querySelector('[data-testid=settings-machine]') !== null && document.querySelector('[data-testid=setting-mute-agents]') !== null);
  query<HTMLButtonElement>('[data-testid=settings-machine]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-machine-menu]') !== null);
  query<HTMLElement>(`[data-testid=settings-machine-menu] [data-value="${remote.id}"]`).click();
  await waitFor(() => query('[data-testid=settings-machine]').textContent?.includes(remote.label) === true);
  query<HTMLInputElement>('[data-testid=setting-mute-agents]').click();
  await waitFor(() => remote.store.settings?.muteAgents === false);
  expect(store.settings?.muteAgents).toBe(true);
  expect(workspace.active).toBe(store);
  // On a page that changes one machine whole, the header's scope word is the picker, and there is one.
  store.showSettings('voice');
  await waitFor(() => document.querySelector('[data-testid=mobile-settings-page-scope] [data-testid=settings-machine]') !== null);
  expect(document.querySelectorAll('[data-testid=settings-machine]')).toHaveLength(1);

  store.showSettings('general', 'archived');
  await waitFor(() => document.querySelector('[data-testid=archived-list]') !== null);
  expect(query('[data-testid=mobile-settings-page-scope] [data-testid=settings-machine]').textContent).toContain(remote.label);
  const retention = query<HTMLInputElement>('[data-testid=done-retention-days]');
  retention.value = '5';
  retention.dispatchEvent(new Event('input', { bubbles: true }));
  retention.dispatchEvent(new Event('change', { bubbles: true }));
  await waitFor(() => remote.store.settings?.threadDoneRetentionDays === 5);
  expect(store.settings?.threadDoneRetentionDays).not.toBe(5);
  store.showSettings('general');
  await waitFor(() => document.querySelector('[data-testid=mobile-settings-general]') !== null);
  expect(document.querySelector('[data-testid=done-retention-days]')).toBeNull();
  store.showSettings('general', 'thread-retention');
  await waitFor(() => document.querySelector('[data-testid=done-retention-days]') !== null);
  expect(query('[data-testid=mobile-settings-page-scope] [data-testid=settings-machine]').textContent).toContain(remote.label);
});

test('on a phone, Usage under its tabs scrolls in one place: the page leaves the scrolling to the screen', async () => {
  phoneWidth();
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
  // The rules as they ship: every page scrolls on its own, and the phone's detail scrolls too.
  const page = readFileSync(resolve('src/styles/settings.css'), 'utf8').match(/^\.page \{[^}]*\}/m)![0];
  const phone = readFileSync(resolve('src/components/MobileSettings.svelte'), 'utf8').match(/<style>([\s\S]*)<\/style>/)![1]!
    .split('\n').filter(line => line.includes('.detail')).join('\n').replace(/:global\(([^()]*(?:\([^()]*\))?[^()]*)\)/g, '$1');
  const style = document.createElement('style');
  style.textContent = `${page}\n${phone}`;
  document.head.append(style);
  try {
    window.history.replaceState(null, '', '/?fake=1');
    const target = document.createElement('div');
    document.body.appendChild(target);
    store.booted = false;
    store.page = 'chat';
    closeTour();
    running = mount(App, { target });
    await waitFor(() => store.booted);
    store.showSettings('usage');
    await waitFor(() => document.querySelector('[data-testid=mobile-settings-detail] > [data-testid=usage-page]') !== null);
    const detail = getComputedStyle(query('[data-testid=mobile-settings-detail]'));
    const usage = getComputedStyle(query('[data-testid=usage-page]'));
    expect(detail.overflowY).toBe('auto');
    expect(usage.overflow).toBe('visible');
    expect(usage.height).not.toBe('100%');
  } finally {
    style.remove();
  }
});

test('a page slides back over a home that has its head already, and keeps its own scope line until it is gone', async () => {
  phoneWidth();
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
  window.history.replaceState(null, '', '/?fake=1&open=recent');
  const target = document.createElement('div');
  document.body.appendChild(target);
  store.booted = false;
  store.page = 'chat';
  closeTour();
  running = mount(App, { target });
  await waitFor(() => store.booted);
  store.showSettings('appearance');
  await waitFor(() => document.querySelector('[data-testid=mobile-settings-page-scope]') !== null);
  // jsdom animates nothing: each screen says its keyframes play until their end is sent.
  const animated = Element.prototype.getAnimations;
  Element.prototype.getAnimations = () => [{ animationName: 'screen-out' } as CSSAnimation];
  try {
    const settings = query('[data-testid=settings]');
    query<HTMLButtonElement>('[data-testid=mobile-settings-back]').click();
    await waitFor(() => document.querySelector('[data-testid=mobile-settings-home]') !== null);
    const ownHeader = () => document.documentElement.classList.contains('settings-detail-open');
    // The app's arrow, unseen under the likeness, takes a tap that does not wait for the slide.
    const arrowThere = () => document.documentElement.classList.contains('settings-home-coming');
    expect([ownHeader(), arrowThere()]).toEqual([true, true]);
    expect(query('[data-testid=mobile-settings-home-head]').textContent).toBe(strings.settings.heading);
    expect(query('[data-testid=mobile-settings-page-scope]').textContent?.trim()).toBe(strings.settings.scopeDevice);
    settings.firstElementChild!.dispatchEvent(Object.assign(new Event('animationend', { bubbles: true }), { animationName: 'screen-under-in' }));
    await waitFor(() => document.querySelector('[data-testid=mobile-settings-home-head]') === null);
    expect([ownHeader(), arrowThere()]).toEqual([false, false]);
  } finally {
    if (animated) Element.prototype.getAnimations = animated;
    else delete (Element.prototype as { getAnimations?: unknown }).getAnimations;
  }
});
