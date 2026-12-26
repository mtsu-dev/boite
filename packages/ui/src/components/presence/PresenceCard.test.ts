import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { REQUESTABLE_SETTINGS, type Settings } from '@boite/contracts';
import GeneralSettings from '../GeneralSettings.svelte';
import { EXPERIMENTS_STORAGE_KEY } from '../../lib/experiments';
import { setLocaleSetting } from '../../lib/i18n.svelte';
import { FakeClient } from '../../lib/fake-client';
import { presenceWanted } from '../../lib/presence-switch';
import { movedTo, phonePage, settingsDestination } from '../../lib/settings-tabs';
import { Store, store as primary } from '../../lib/store.svelte';
import { fill, strings } from '../../lib/strings';
import { workspace } from '../../lib/workspace.svelte';

let view: ReturnType<typeof mount> | undefined;
const stores: Store[] = [];

beforeEach(() => {
  window.localStorage.clear();
});

afterEach(() => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  for (const store of stores.splice(0)) { store.client?.close(); store.detach(); }
  workspace.machines = [];
  workspace.active = primary;
  Reflect.deleteProperty(window, '__TAURI_INTERNALS__');
  window.localStorage.clear();
  document.body.innerHTML = '';
});

/** The core this desktop app started, with `settings` saved on it before the app connects. */
async function localCore(settings: Partial<Settings> = {}): Promise<{ client: FakeClient; store: Store }> {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  store.localCore = true;
  await store.connect();
  await vi.waitFor(() => expect(store.settings).not.toBeNull());
  if (Object.keys(settings).length > 0) {
    await client.call('settings.set', settings);
    await vi.waitFor(() => expect(store.settings).toMatchObject(settings));
  }
  stores.push(store);
  workspace.machines = [{ id: 'local', label: 'local', store }];
  workspace.active = store;
  return { client, store };
}

/** This page runs in the desktop app. */
function inDesktopApp(): void {
  Object.assign(window, { __TAURI_INTERNALS__: {} });
}

test('a desktop app that had the experiment on finds the presence switched on after the update', async () => {
  inDesktopApp();
  window.localStorage.setItem(EXPERIMENTS_STORAGE_KEY, JSON.stringify(['draft-backdrop', 'discord-presence']));
  const { client, store } = await localCore();
  expect(store.settings?.discordPresence).toBeUndefined();
  // The app's effect asks: the choice moves to the setting of its own core, which then says on.
  presenceWanted();
  await vi.waitFor(() => expect(store.settings?.discordPresence).toBe(true));
  expect((await client.call('settings.get', {})).discordPresence).toBe(true);
  expect(presenceWanted()).toBe(true);
});

test('a saved choice, a device without the experiment and a window outside the desktop app carry nothing', async () => {
  // Turned off since: the owner's choice stays.
  inDesktopApp();
  window.localStorage.setItem(EXPERIMENTS_STORAGE_KEY, JSON.stringify(['discord-presence']));
  const off = await localCore({ discordPresence: false });
  expect(presenceWanted()).toBe(false);
  await tick();
  expect((await off.client.call('settings.get', {})).discordPresence).toBe(false);

  // Never turned on: the setting stays unsaved, off by default.
  window.localStorage.setItem(EXPERIMENTS_STORAGE_KEY, JSON.stringify(['draft-backdrop']));
  const never = await localCore();
  expect(presenceWanted()).toBe(false);
  await tick();
  expect((await never.client.call('settings.get', {})).discordPresence).toBeUndefined();

  // A browser or a phone never ran the presence: its list moves nothing.
  Reflect.deleteProperty(window, '__TAURI_INTERNALS__');
  window.localStorage.setItem(EXPERIMENTS_STORAGE_KEY, JSON.stringify(['discord-presence']));
  const browser = await localCore();
  expect(presenceWanted()).toBe(false);
  await tick();
  expect((await browser.client.call('settings.get', {})).discordPresence).toBeUndefined();
});

test('General has the presence card, off by default, with its preview once it is on', async () => {
  const { client, store } = await localCore();
  view = mount(GeneralSettings, { target: document.body, props: { store } });
  // The page's last cards are built behind its picture.
  await vi.waitFor(() => expect(document.querySelector('#settings-discord-presence')).not.toBeNull());
  const card = document.querySelector<HTMLElement>('#settings-discord-presence');
  expect(card?.querySelector('h2')?.textContent).toContain(strings.presence.title);
  // A setting the desktop app reads on its computer, not one its agents follow.
  const scope = card?.querySelector('[data-testid=card-scope]');
  if (scope) expect(scope.textContent).toBe(fill(strings.settings.cardDesktop, { machine: 'local' }));
  expect(card?.textContent).not.toContain(fill(strings.settings.cardMachine, { machine: 'local' }));
  const toggle = () => document.querySelector<HTMLInputElement>('[data-testid=setting-discord-presence]')!;
  expect(toggle().checked).toBe(false);
  expect(document.querySelector('[data-testid=presence-settings]')).toBeNull();
  toggle().click();
  await vi.waitFor(() => expect(store.settings?.discordPresence).toBe(true));
  expect((await client.call('settings.get', {})).discordPresence).toBe(true);
  // The preview loads with the presence's own chunk: idle with no agent at work.
  await vi.waitFor(() => expect(document.querySelector('[data-testid=presence-details]')?.textContent).toBe('Idle'));
  toggle().click();
  await vi.waitFor(() => expect(store.settings?.discordPresence).toBe(false));
  flushSync();
  expect(document.querySelector('[data-testid=presence-settings]')).toBeNull();
});

test('in French the preview says its English lines stay English for your friends', async () => {
  try {
    await setLocaleSetting('fr');
    const { store } = await localCore({ discordPresence: true });
    view = mount(GeneralSettings, { target: document.body, props: { store } });
    await vi.waitFor(() => expect(document.querySelector('[data-testid=presence-details]')?.textContent).toBe('Idle'));
    expect(document.querySelector('[data-testid=presence-settings] figcaption')?.textContent).toBe('Ce que voient vos amis, toujours en anglais');
  } finally {
    await setLocaleSetting('en');
  }
});

test('the card is reached from a card, a search and a phone, and an old route to the experiment lands on it', () => {
  expect(REQUESTABLE_SETTINGS.discordPresence).toEqual({ page: 'general', section: 'discord-presence', sensitive: false });
  expect(movedTo('experiments', 'discord-presence')).toBe('general');
  expect(settingsDestination('general', 'discord-presence', { owner: true, phone: false })).toBe(true);
  expect(settingsDestination('general', 'discord-presence', { owner: true, phone: true })).toBe(true);
  expect(settingsDestination('experiments', 'discord-presence', { owner: true, phone: true })).toBe(true);
  expect(phonePage('experiments', 'discord-presence', true)).toBe('general');
  // It writes the machine's setting: a paired device does not reach it.
  expect(settingsDestination('general', 'discord-presence', { owner: false, phone: true })).toBe(false);
});
