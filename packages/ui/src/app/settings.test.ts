import { beforeAll, expect, vi } from 'vitest';
import { store } from '../lib/store.svelte';
import { query, test, waitFor } from '../test/app';

vi.mock('@tauri-apps/plugin-opener', () => import('../test/opener'));
vi.mock('@tauri-apps/api/webview', () => ({ getCurrentWebview: () => ({ setZoom: () => Promise.resolve() }) }));

// Settings is compiled when it is first shown: on a cold runner that takes longer than a scenario waits.
beforeAll(async () => { await import('../components/SettingsShell.svelte'); }, 120_000);

test('the theme setting stamps the light palette and remembers the choice', async ({ app: _app }) => {
  query<HTMLButtonElement>('[data-testid=nav-settings]').click();
  // The theme lives on its own tab now, not on General.
  await waitFor(() => document.querySelector('[data-testid=settings-tab-appearance]') !== null);
  query<HTMLButtonElement>('[data-testid=settings-tab-appearance]').click();
  await waitFor(() => document.querySelector('[data-testid=theme-light]') !== null);
  expect(query('[data-testid=theme-system]').getAttribute('aria-checked')).toBe('true');

  query<HTMLButtonElement>('[data-testid=theme-light]').click();
  await waitFor(() => document.documentElement.dataset.theme === 'light');
  expect(window.localStorage.getItem('boite.theme')).toBe('light');
  expect(query('[data-testid=theme-light]').getAttribute('aria-checked')).toBe('true');

  query<HTMLButtonElement>('[data-testid=theme-dark]').click();
  await waitFor(() => document.documentElement.dataset.theme === undefined);
  expect(window.localStorage.getItem('boite.theme')).toBe('dark');
  expect(query('[data-testid=theme-dark]').getAttribute('aria-checked')).toBe('true');

  // The store is one module-level singleton: leave the next test on the chat,
  // through the settings column's title, which leads back to the threads as the bots column's does.
  expect(query('[data-testid=settings-back]').textContent?.trim()).toBe('Settings');
  query<HTMLButtonElement>('[data-testid=settings-back]').click();
  await waitFor(() => document.querySelector('[data-testid=settings]') === null);
  expect(store.page).toBe('chat');
});

test('the keybindings file moves a chord, takes one away, and the Keyboard page says so', async ({ app: _app }) => {
  await waitFor(() => store.keybindings !== null);

  // The fake's file binds the light theme to Ctrl+Shift+L and unbinds the panel.
  const light = new KeyboardEvent('keydown', { key: 'L', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true });
  expect(document.body.dispatchEvent(light)).toBe(false);
  await waitFor(() => document.documentElement.dataset.theme === 'light');

  await waitFor(() => store.openThread !== null);
  const panel = new KeyboardEvent('keydown', { key: 'b', ctrlKey: true, altKey: true, bubbles: true, cancelable: true });
  expect(document.body.dispatchEvent(panel)).toBe(true);
  expect(store.panelOpen).toBe(false);

  // A default still stands, and the rail's name card, the button's description and the palette hint read the table too.
  const gear = query<HTMLButtonElement>('[data-testid=nav-settings]');
  expect(gear.getAttribute('aria-label')).toBe('Settings');
  expect(gear.title).toBe('');
  const card = gear.parentElement!.querySelector('.rail-name')!;
  expect(card.textContent).toBe('SettingsCtrl+,');
  expect(document.getElementById(gear.getAttribute('aria-describedby')!)?.textContent).toBe('Ctrl+,');
  const settings = new KeyboardEvent('keydown', { key: ',', ctrlKey: true, bubbles: true, cancelable: true });
  expect(document.body.dispatchEvent(settings)).toBe(false);
  await waitFor(() => document.querySelector('[data-testid=settings-tab-general]') !== null);

  // Keyboard is a page of General: the nav names the group, the card's tabs its pages.
  query<HTMLButtonElement>('[data-testid=settings-tab-general]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-tab-keyboard]') !== null);
  query<HTMLButtonElement>('[data-testid=settings-tab-keyboard]').click();
  // Its rows are built one group behind the other, the file last.
  await waitFor(() => document.querySelector('[data-testid=keybindings-path]') !== null);
  // The shortcuts are the machine's file, read by the app, never an agent's setting.
  expect(query('[data-testid=settings-scope]').textContent?.trim()).toMatch(/^Shortcuts saved on /);
  const keyOf = (id: string) =>
    query(`[data-testid=keybinding-row][data-command=${id}] [data-testid=keybinding-key]`).textContent?.trim();
  expect(keyOf('theme-light')).toBe('Ctrl+Shift+L');
  expect(keyOf('panel')).toBe('Not set');
  expect(keyOf('new-thread')).toBe('Ctrl+N');
  expect(query('[data-testid=keybinding-row][data-command=theme-light]').classList.contains('custom')).toBe(true);
  expect(query('[data-testid=keybinding-row][data-command=new-thread]').classList.contains('custom')).toBe(false);
  expect(query('[data-testid=keybindings-path]').textContent).toBe('C:\\Users\\you\\AppData\\Local\\boite2\\keybindings.json');
  // The refused line reads as the command, the key the file asked for and why, never as the core's English line.
  const refused = query('[data-testid=keybinding-error]');
  expect(refused.dataset.command).toBe('trace');
  expect(query('[data-testid=keybinding-error-command]').textContent).toBe('Not applied to "Show the trace"');
  expect(query('[data-testid=keybinding-error-keys]').textContent?.trim()).toBe('T');
  expect(query('[data-testid=keybinding-error-reason]').textContent).toBe('Hold Ctrl, Alt or Win with the key. A key alone, or with Shift only, is typing.');
  expect(refused.textContent).not.toContain('keybindings.json');

  query<HTMLButtonElement>('[data-testid=settings-back]').click();
  await waitFor(() => document.querySelector('[data-testid=settings]') === null);
});

test('a shortcut is recorded from the keys pressed, a taken one asks first, and reset puts the defaults back', async ({ app: _app }) => {
  store.showSettings('keyboard');
  await waitFor(() => document.querySelector('[data-testid=keybindings-path]') !== null);
  const row = (id: string) => `[data-testid=keybinding-row][data-command=${id}]`;
  const keyOf = (id: string) => query(`${row(id)} [data-testid=keybinding-key]`).textContent?.replace(/\s+/g, '');
  const press = (init: KeyboardEventInit) =>
    window.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));

  query<HTMLButtonElement>(`${row('pin')} [data-testid=keybinding-edit]`).click();
  await waitFor(() => document.querySelector(`${row('pin')} [data-testid=keybinding-capture]`) !== null);
  // Modifiers alone wait; a bare letter is typing and is refused on the row.
  press({ key: 'Control', ctrlKey: true });
  await waitFor(() => document.querySelector(`${row('pin')} [data-testid=keybinding-capture]`)?.textContent?.includes('Ctrl') === true);
  press({ key: 'p' });
  await waitFor(() => document.querySelector(`${row('pin')} [role=alert]`) !== null);
  press({ key: 'p', ctrlKey: true, altKey: true });
  await waitFor(() => store.bindings.pin.text === 'mod+alt+p');
  await waitFor(() => keyOf('pin') === 'Ctrl+Alt+P');
  expect(query(row('pin')).classList.contains('custom')).toBe(true);
  // The recorded chord ran nothing on its way in.
  expect(store.page).toBe('settings');

  query<HTMLButtonElement>(`${row('pin')} [data-testid=keybinding-edit]`).click();
  await waitFor(() => document.querySelector(`${row('pin')} [data-testid=keybinding-capture]`) !== null);
  press({ key: 'k', ctrlKey: true });
  await waitFor(() => document.querySelector(`${row('pin')} [data-testid=keybinding-conflict]`) !== null);
  expect(store.bindings.palette.text).toBe('mod+k');
  query<HTMLButtonElement>('[data-testid=keybinding-replace]').click();
  await waitFor(() => store.bindings.pin.text === 'mod+k' && store.bindings.palette.text === null);

  query<HTMLButtonElement>(`${row('pin')} [data-testid=keybinding-reset]`).click();
  await waitFor(() => store.bindings.pin.text === null && !store.bindings.pin.custom);
  query<HTMLButtonElement>('[data-testid=keybindings-reset-all]').click();
  // Reset all asks first.
  await waitFor(() => document.querySelector('[data-testid=keybindings-reset-all-confirm]') !== null);
  query<HTMLButtonElement>('[data-testid=keybindings-reset-all-confirm]').click();
  await waitFor(() => store.bindings.palette.text === 'mod+k' && store.bindings['theme-light'].text === null);
  expect(document.querySelector('[data-testid=keybindings-reset-all]')).toBeNull();

  // Moving to the filter ends the recording, so its keys type instead of binding.
  query<HTMLButtonElement>(`${row('pin')} [data-testid=keybinding-edit]`).click();
  await waitFor(() => document.querySelector(`${row('pin')} [data-testid=keybinding-capture]`) !== null);
  query('[data-testid=keybindings-filter]').dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
  await waitFor(() => document.querySelector(`${row('pin')} [data-testid=keybinding-capture]`) === null);
  expect(press({ key: 'p', ctrlKey: true, altKey: true })).toBe(true);
  expect(store.bindings.pin.text).toBe(null);
});

test('a refused line records another shortcut for its command: a taken chord asks first, and the file is only written once one is chosen', async ({ app: _app }) => {
  store.showSettings('keyboard');
  await waitFor(() => document.querySelector('[data-testid=keybinding-error-record]') !== null);
  const row = '[data-testid=keybinding-row][data-command=trace]';
  const press = (init: KeyboardEventInit) => window.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));
  // The filter hid the row; the button brings it back, listening.
  const filter = query<HTMLInputElement>('[data-testid=keybindings-filter]');
  filter.value = 'palette';
  filter.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => document.querySelector(row) === null);
  const before = JSON.parse(JSON.stringify(store.keybindings)) as unknown;
  const button = query<HTMLButtonElement>('[data-testid=keybinding-error-record]');
  button.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
  button.click();
  await waitFor(() => document.querySelector(`${row} [data-testid=keybinding-capture]`) !== null);
  expect(filter.value).toBe('');
  // The focus went into the row, so the recording outlives the move; nothing was written yet.
  expect(document.activeElement?.closest(row)).not.toBeNull();
  expect(store.keybindings).toEqual(before);

  // Ctrl+K is the palette's: the page asks before moving it, and Cancel leaves both as they were.
  press({ key: 'k', ctrlKey: true });
  await waitFor(() => document.querySelector(`${row} [data-testid=keybinding-conflict]`) !== null);
  expect(store.keybindings).toEqual(before);

  query<HTMLButtonElement>(`${row} [data-testid=keybinding-edit]`).click();
  await waitFor(() => document.querySelector(`${row} [data-testid=keybinding-capture]`) !== null);
  press({ key: 't', ctrlKey: true, altKey: true, shiftKey: true });
  await waitFor(() => store.bindings.trace.text === 'mod+alt+shift+t');
  // The core read the new line back: the refusal is gone with it.
  await waitFor(() => document.querySelector('[data-testid=keybinding-problems]') === null);
  expect(store.bindings.palette.text).toBe('mod+k');
});

test('the wheel zoom has no chord, records one from a turn of the wheel, and the interface follows it at once', async ({ app: _app }) => {
  store.showSettings('keyboard');
  await waitFor(() => document.querySelector('[data-testid=keyboard-page]') !== null);
  const row = '[data-testid=keybinding-row][data-command=zoom-wheel]';
  const keyOf = () => query(`${row} [data-testid=keybinding-key]`).textContent?.replace(/\s+/g, ' ').trim();
  const capture = () => document.querySelector(`${row} [data-testid=keybinding-capture]`);
  const press = (init: KeyboardEventInit) => window.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));
  const turn = (init: WheelEventInit) => {
    const event = new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: -100, ...init });
    document.body.dispatchEvent(event);
    return event;
  };
  // In the shell, where the zoom listens; the page mounted outside it.
  (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
  try {
    expect(keyOf()).toBe('Not set');
    expect(query(row).textContent).toContain('In the desktop app. Wheel up enlarges, wheel down shrinks.');
    press({ key: 'Control', ctrlKey: true });
    expect(turn({ ctrlKey: true }).defaultPrevented).toBe(false);
    expect(localStorage.getItem('boite.zoom')).toBeNull();

    query<HTMLButtonElement>(`${row} [data-testid=keybinding-edit]`).click();
    await waitFor(() => capture()?.textContent?.includes('Hold the keys and turn the wheel') === true);
    // A key is refused on the wheel's row, and so is a wheel turned with no modifier: the page does not scroll under it.
    expect(press({ key: 'k', ctrlKey: true })).toBe(false);
    await waitFor(() => document.querySelector(`${row} [role=alert]`)?.textContent?.includes('runs on the wheel') === true);
    expect(turn({}).defaultPrevented).toBe(true);
    await waitFor(() => document.querySelector(`${row} [role=alert]`)?.textContent?.includes('The wheel alone') === true);
    expect(store.bindings['zoom-wheel'].text).toBeNull();
    // Escape cancels.
    press({ key: 'Escape' });
    await waitFor(() => capture() === null);
    expect(turn({}).defaultPrevented).toBe(false);
    expect(store.bindings['zoom-wheel'].text).toBeNull();

    query<HTMLButtonElement>(`${row} [data-testid=keybinding-edit]`).click();
    await waitFor(() => capture() !== null);
    press({ key: 'Control', ctrlKey: true });
    await waitFor(() => capture()?.textContent?.replace(/\s+/g, '') === 'Ctrl+Wheel');
    expect(turn({ ctrlKey: true }).defaultPrevented).toBe(true);
    await waitFor(() => store.bindings['zoom-wheel'].text === 'mod+wheel');
    await waitFor(() => keyOf() === 'Ctrl+Wheel');
    expect(document.querySelector(`${row} [data-testid=keybinding-conflict]`)).toBeNull();
    // The turn that recorded it zoomed nothing; the next one does.
    expect(localStorage.getItem('boite.zoom')).toBeNull();
    press({ key: 'Control', ctrlKey: true });
    expect(turn({ ctrlKey: true }).defaultPrevented).toBe(true);
    await waitFor(() => localStorage.getItem('boite.zoom') === '1.1');

    // Cleared, the wheel is the page's again: no chord is its default, so it is no longer a change to reset.
    query<HTMLButtonElement>(`${row} [data-testid=keybinding-clear]`).click();
    await waitFor(() => !store.bindings['zoom-wheel'].custom && store.bindings['zoom-wheel'].text === null);
    expect(keyOf()).toBe('Not set');
    expect(document.querySelector(`${row} [data-testid=keybinding-reset]`)).toBeNull();
    press({ key: 'Control', ctrlKey: true });
    expect(turn({ ctrlKey: true }).defaultPrevented).toBe(false);
    expect(localStorage.getItem('boite.zoom')).toBe('1.1');
  } finally {
    const { setZoom } = await import('../lib/zoom');
    await setZoom(1);
    delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    localStorage.removeItem('boite.zoom');
  }
});

test('how agents answer sits on General with the title model, with no experiment on', async ({ app: _app }) => {
  expect(window.localStorage.getItem('boite.experiments')).toBeNull();
  query<HTMLButtonElement>('[data-testid=nav-settings]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-tab-general]') !== null);
  query<HTMLButtonElement>('[data-testid=settings-tab-general]').click();
  await waitFor(() => document.querySelector('#settings-agent-replies [data-testid=setting-title-model]') !== null);
  // This device's switches are said once under the title; the machine's card says its own at its head.
  expect(query('[data-testid=settings-scope]').dataset.scope).toBe('device');
  expect(document.querySelector('#settings-conversations > h2 [data-testid=card-scope]')).toBeNull();
  expect(query('#settings-agent-replies > h2 [data-testid=card-scope]').dataset.kind).toBe('machine');
  expect(document.querySelector('#settings-conversations [data-testid=setting-async-questions]')).toBeNull();
  // One card per topic: how the list groups, what a conversation shows, what reaches you, in that order.
  const topics = [...document.querySelectorAll<HTMLElement>('[data-testid^=settings-card-]')];
  expect(topics.map((card) => [card.id, card.querySelector('h2 .ui-label')?.textContent])).toEqual([
    ['settings-thread-list', 'Conversation list'], ['settings-conversations', 'In the conversation'], ['settings-notifications', 'Notifications']
  ]);
  expect(query('#settings-thread-list [data-testid=setting-group-working-threads]')).toBeTruthy();
  expect(query('#settings-conversations [data-testid=chat-expand-diffs]')).toBeTruthy();
  expect(document.querySelector('#settings-conversations [data-testid=setting-group-working-threads]')).toBeNull();
  expect(query('#settings-notifications [data-testid=setting-notifications]')).toBeTruthy();
  expect(document.querySelector('#settings-conversations [data-testid=setting-notifications]')).toBeNull();
  for (const id of ['setting-group-working-threads', 'setting-async-questions']) {
    const control = query<HTMLInputElement>(`[data-testid=${id}]`);
    const checked = control.checked;
    document.getElementById(control.getAttribute('aria-describedby')!)!.click();
    expect(control.checked).toBe(!checked);
  }
  query<HTMLButtonElement>('[data-testid=settings-back]').click();
  await waitFor(() => document.querySelector('[data-testid=settings]') === null);
});

test('the gear opens Settings on its home: a tile per page under its family, the search in the nav, a typed word lists its results in the page and Enter opens one', async ({ app: _app }) => {
  query<HTMLButtonElement>('[data-testid=nav-settings]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-search]') !== null);
  // Home is the page Settings opens on: the nav's first entry lights, no page's does, and the search heads the nav.
  expect(query('[data-testid=settings-home]').closest('nav')).not.toBeNull();
  await waitFor(() => document.querySelector('[data-testid=settings-tab-home]')?.getAttribute('aria-current') === 'page');
  expect(query('[data-testid=settings-crumb] h1').textContent?.trim()).toBe('Home');
  expect(document.querySelector('[data-testid=settings-tab-general]')?.getAttribute('aria-current')).toBeNull();
  // One tile per page under the nav's four families, in the nav's order.
  const tiles = (family: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid=settings-home-family][data-family=${family}] .tile`)].map((tile) => tile.dataset.testid?.replace('settings-home-', ''));
  expect(tiles('app')).toEqual(['general', 'keyboard', 'voice', 'appearance']);
  expect(tiles('agents')).toEqual(['accounts', 'plugins', 'mcp', 'brain', 'limits', 'usage']);
  expect(tiles('connections')).toEqual(['browser', 'machines']);
  expect(tiles('advanced')).toEqual(['advanced', 'resources', 'task-manager', 'experiments', 'diagnostics']);
  // A tile says its page's state where there is one to read.
  expect(query('[data-testid=settings-home-appearance-status]').textContent).toBe('System · English');
  expect(query('[data-testid=settings-home-accounts-status]').textContent).toMatch(/connected|Connect a provider/);
  // Memory and processes is a page of its own again: its tile lights its own nav entry, and the nav's Home entry leads back.
  query<HTMLButtonElement>('[data-testid=settings-home-resources]').click();
  await waitFor(() => document.querySelector('[data-testid=resources-page]') !== null);
  expect(query('[data-testid=settings-tab-resources]').getAttribute('aria-current')).toBe('page');
  expect(document.querySelector('[data-testid=diagnostics-page]')).toBeNull();
  query<HTMLButtonElement>('[data-testid=settings-tab-home]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-home-page]') !== null);
  // A tile opens its page.
  query<HTMLButtonElement>('[data-testid=settings-home-general]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-tab-general]')?.getAttribute('aria-current') === 'page');
  expect(query('[data-testid=settings-crumb] h1').textContent?.trim()).toBe('General');
  expect(document.querySelector('[data-testid=settings-home-page]')).toBeNull();
  // The entries stand under four family heads, Advanced named like the others.
  expect([...document.querySelectorAll<HTMLElement>('nav [data-testid=settings-family]')].map((family) => [family.dataset.family, family.querySelector('.family-head')?.textContent ?? null])).toEqual([
    ['app', 'App'], ['agents', 'Agents'], ['connections', 'Connections'], ['advanced', 'Advanced']
  ]);
  expect(query('[data-family=connections] [data-testid=settings-tab-browser]')).toBeTruthy();
  // Every page is a peer in its family, none indented under another: Keyboard is one click from anywhere.
  expect(query('[data-family=app] [data-testid=settings-tab-keyboard]')).toBeTruthy();
  expect(document.querySelector('nav [data-testid^=settings-tab-].sub')).toBeNull();
  expect(document.querySelector('[data-testid=settings-pages]')).toBeNull();

  const field = query<HTMLInputElement>('[data-testid=settings-search]');
  // A word that is also its section's name lists once: "updates" broke the list with two results of one key.
  field.value = 'updates';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => document.querySelector('[data-testid=settings-search-results]') !== null);
  const updates = [...document.querySelectorAll('[data-testid=settings-search-result] .label')].map((label) => label.textContent).filter((label) => label === 'Updates');
  expect(updates).toHaveLength(1);
  // A family's name finds its entries: "connections" lists the browser's page.
  field.value = 'connections';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => [...document.querySelectorAll('[data-testid=settings-search-result]')].some((result) => result.textContent?.includes('Browser profiles')));
  // A setting inside a card is found by its own label: how long conversations stay is on the page of the archived ones.
  field.value = 'keep conversations';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => [...document.querySelectorAll('[data-testid=settings-search-result]')].some((result) => result.textContent?.includes('Keep conversations')));
  // The Discord rich presence is found in General by its switch's words, no longer under Experiments.
  field.value = 'show in discord';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => [...document.querySelectorAll('[data-testid=settings-search-result]')].some((result) => result.textContent?.includes('Show in Discord') && result.textContent.includes('General')));
  expect([...document.querySelectorAll('[data-testid=settings-search-result]')].some((result) => result.textContent?.includes('Experiments'))).toBe(false);
  // A machine experiment is found by its title on the Experiments page, like an app one.
  field.value = 'background compaction';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => [...document.querySelectorAll('[data-testid=settings-search-result]')].some((result) => result.textContent?.includes('Background compaction')));
  // A broad word lists every match, past the first dozen, from more than one page.
  field.value = 'e';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => document.querySelectorAll('[data-testid=settings-search-result]').length > 12);
  expect(new Set([...document.querySelectorAll('[data-testid=settings-search-result] .trail')].map((trail) => trail.textContent?.split(' ')[0])).size).toBeGreaterThan(1);
  field.value = 'font';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => document.querySelector('[data-testid=settings-search-results]') !== null);
  expect(document.querySelector('[data-testid=settings-crumb]')).toBeNull();
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
  await waitFor(() => store.settingsTab === 'appearance');
  // The page opens at the card that holds the setting and lights it, as a link from a conversation does.
  await waitFor(() => document.getElementById(`settings-${store.settingsSection?.id}`)?.classList.contains('settings-flash') === true);
  await waitFor(() => document.querySelector('[data-testid=settings-search-results]') === null);
  // Found from the keyboard, the setting takes it: its card's first control, past the info tip.
  const card = document.getElementById(`settings-${store.settingsSection?.id}`)!;
  await waitFor(() => card.contains(document.activeElement));
  expect((document.activeElement as HTMLElement).classList.contains('info-tip')).toBe(false);
  expect(field.value).toBe('');
  expect(query('[data-testid=settings-tab-appearance]').getAttribute('aria-current')).toBe('page');

  query<HTMLButtonElement>('[data-testid=settings-back]').click();
  await waitFor(() => document.querySelector('[data-testid=settings]') === null);
});

test('the search finds a setting by the everyday word for it, in the words of its choices too', async ({ app: _app }) => {
  query<HTMLButtonElement>('[data-testid=nav-settings]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-search]') !== null);
  const field = query<HTMLInputElement>('[data-testid=settings-search]');
  const found = async (words: string) => {
    field.value = words;
    field.dispatchEvent(new Event('input', { bubbles: true }));
    await waitFor(() => document.querySelector('[data-testid=settings-search-results], [data-testid=settings-search-empty]') !== null);
    return [...document.querySelectorAll('[data-testid=settings-search-result] .label')].map((label) => label.textContent);
  };
  for (const [words, setting] of [
    ['dark', 'Theme'], ['night', 'Theme'], ['microphone', 'Microphone'], ['dictation', 'Voice notes and dictation'],
    ['proxy', 'Subscription proxy'], ['telemetry', 'Privacy and analytics']
  ] as const) expect(await found(words), words).toContain(setting);
});

test('the search lists the window material only where the Appearance page shows its row', async ({ app: _app }) => {
  query<HTMLButtonElement>('[data-testid=nav-settings]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-search]') !== null);
  const field = query<HTMLInputElement>('[data-testid=settings-search]');
  // Off Windows the shell offers no material, so the page has no row and the search no result leading to it.
  field.value = 'window material';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => document.querySelector('[data-testid=settings-search-results], [data-testid=settings-search-empty]') !== null);
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect([...document.querySelectorAll('[data-testid=settings-search-result]')].some((result) => result.textContent?.includes('Window material'))).toBe(false);
  // The word that opens the page itself still finds Appearance.
  field.value = 'accent';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => [...document.querySelectorAll('[data-testid=settings-search-result]')].some((result) => result.textContent?.includes('Accent')));
  query<HTMLButtonElement>('[data-testid=settings-back]').click();
  await waitFor(() => document.querySelector('[data-testid=settings]') === null);
});

test('the search lists Main machine only where the Machines page draws it: in a browser with more than one machine', async ({ app: _app }) => {
  query<HTMLButtonElement>('[data-testid=nav-settings]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-search]') !== null);
  const field = query<HTMLInputElement>('[data-testid=settings-search]');
  const found = (label: string) => [...document.querySelectorAll('[data-testid=settings-search-result] .label')].some((result) => result.textContent === label);
  // One machine: the page has no main machine to pick, and the search no result leading to nothing.
  field.value = 'machine';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => found('Add a device'));
  expect(found('Main machine')).toBe(false);
  query<HTMLButtonElement>('[data-testid=settings-back]').click();
  await waitFor(() => document.querySelector('[data-testid=settings]') === null);
});

test('Voice is a peer of General in the App family on a desktop: its nav entry opens its own page and lights', async ({ app: _app }) => {
  query<HTMLButtonElement>('[data-testid=nav-settings]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-tab-voice]') !== null);
  expect(query('[data-family=app] [data-testid=settings-tab-voice]')).toBeTruthy();
  query<HTMLButtonElement>('[data-testid=settings-tab-voice]').click();
  await waitFor(() => document.querySelector('[data-testid=voice-settings]') !== null);
  // Its own page: the crumb names it, General's cards stay on General.
  expect(query('[data-testid=settings-crumb] h1').textContent?.trim()).toBe('Voice');
  expect(document.querySelector('#settings-conversations')).toBeNull();
  expect(query('[data-testid=settings-tab-voice]').getAttribute('aria-current')).toBe('page');
  expect(query('[data-testid=settings-tab-general]').getAttribute('aria-current')).toBeNull();
  query<HTMLButtonElement>('[data-testid=settings-back]').click();
  await waitFor(() => document.querySelector('[data-testid=settings]') === null);
});

test('Escape in the search empties it first, then leaves Settings for the threads', async ({ app: _app }) => {
  query<HTMLButtonElement>('[data-testid=nav-settings]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-search]') !== null);
  const field = query<HTMLInputElement>('[data-testid=settings-search]');
  field.value = 'font';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => document.querySelector('[data-testid=settings-search-results]') !== null);
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await waitFor(() => field.value === '');
  expect(store.page).toBe('settings');

  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await waitFor(() => document.querySelector('[data-testid=settings]') === null);
  expect(store.page).toBe('chat');
});
