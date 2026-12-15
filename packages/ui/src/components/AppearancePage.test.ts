import { afterEach, expect, onTestFinished, test, vi } from 'vitest';

vi.mock('@tauri-apps/api/webview', () => ({ getCurrentWebview: () => ({ setZoom: () => Promise.resolve() }) }));
import { strings } from '../lib/strings';
import { flushSync, mount, unmount } from 'svelte';
import AppearancePage from './AppearancePage.svelte';
import { FONT_KEY, MONO_KEY } from '../lib/fonts';
import type { Store } from '../lib/store.svelte';
import { chatPrefs, readChatPrefs } from '../lib/chat-prefs.svelte';
import { phoneWidth } from '../test/phone-width';
import { activeLocale, CLOCK_STORAGE_KEY, clockSetting, onLocaleSwitch, setClockSetting, setLocaleSetting } from '../lib/i18n.svelte';
import { COLORS_KEY, colorMode, presetPalette, setPalette } from '../lib/theme-colors';
import { appCss } from '../test/app-css';
import { BACKDROP_STORAGE_KEY, backdrop } from '../lib/backdrop/choice.svelte';
import { setExperiment } from '../lib/experiments';
import { MOTION_STORAGE_KEY } from '../lib/motion';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

let running: Record<string, unknown> | null = null;

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  setExperiment('draft-backdrop', false);
  localStorage.clear();
  backdrop.load();
  Object.assign(chatPrefs, readChatPrefs());
});

/** Whether a choice is the one in use: a segment is a radio, a scene tile a pressed button. */
function pressed(testid: string): string | null {
  const choice = document.querySelector(`[data-testid=${testid}]`);
  return choice?.getAttribute('aria-checked') ?? choice?.getAttribute('aria-pressed') ?? null;
}

test('Appearance keeps visual choices only: the behaviour switches live under General', () => {
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  for (const id of ['chat-group-changes', 'chat-expand-diffs', 'terminal-gpu', 'start-in-drafts', 'panel-start-files']) {
    expect(document.querySelector(`[data-testid=${id}]`), id).toBeNull();
  }
  expect(document.querySelector('[data-testid=chat-width-comfortable]')).not.toBeNull();
});

/** Opens a choice's selector and answers which of its options is checked. */
function checked(trigger: string): string | undefined {
  const head = document.querySelector<HTMLButtonElement>(`[data-testid=${trigger}]`)!;
  if (head.getAttribute('aria-expanded') !== 'true') head.click();
  flushSync();
  const on = document.querySelector(`[data-testid=${trigger}-list] [aria-checked=true]`)?.getAttribute('data-testid') ?? undefined;
  head.click();
  flushSync();
  return on;
}

test('faces picked in another window move the selected buttons here', () => {
  // The page reads only `owner` from the store, to list the owner's own buttons.
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as unknown as Store } });
  flushSync();
  expect(checked('font-current')).toBe('font-inter');
  expect(checked('font-mono-current')).toBe('font-mono-geist');

  localStorage.setItem(FONT_KEY, 'plex');
  localStorage.setItem(MONO_KEY, 'jetbrains');
  window.dispatchEvent(new StorageEvent('storage', { key: FONT_KEY }));
  window.dispatchEvent(new StorageEvent('storage', { key: MONO_KEY }));
  flushSync();

  expect(document.querySelector('[data-testid=font-current]')!.textContent).toContain('IBM Plex Sans');
  expect(checked('font-current')).toBe('font-plex');
  expect(checked('font-mono-current')).toBe('font-mono-jetbrains');
});

test('a desktop shows every palette as its picture with its name, the one in use checked', () => {
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  const group = document.querySelector('[data-testid=palette-current]')!;
  expect(group.getAttribute('role')).toBe('group');
  const tiles = () => [...group.querySelectorAll('button[aria-pressed]')];
  expect(tiles().length).toBeGreaterThan(2);
  expect(tiles().every((tile) => tile.getAttribute('data-testid')!.startsWith('palette-') && tile.querySelector('.tile') !== null && tile.textContent!.trim() !== '')).toBe(true);
  expect(tiles().filter((tile) => tile.getAttribute('aria-pressed') === 'true').map((tile) => tile.getAttribute('data-testid'))).toEqual(['palette-default']);
});

for (const phone of [false, true]) {
  test(`a ${phone ? 'phone' : 'desktop'} shows a few palettes in front, the one in use among them, and "All themes" opens the rest`, async () => {
    const restore = phone ? phoneWidth() : () => {};
    try {
      running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store, phone } });
      flushSync();
      // The same pictures on a phone, in sight, no sheet to open first.
      const shown = () => [...document.querySelectorAll('[data-testid=palette-current] [aria-pressed]')].map((tile) => tile.getAttribute('data-testid'));
      const all = () => document.querySelector<HTMLButtonElement>('[data-testid=palette-all]');
      expect(shown()).toEqual(['palette-default', 'palette-oled', 'palette-catppuccin', 'palette-tokyo-night']);
      expect(all()?.textContent?.trim()).toBe('All themes');
      all()!.click();
      flushSync();
      expect(shown()).toHaveLength(7);
      expect(all()).toBeNull();
      // Focus lands on the first palette the button revealed, not on the page.
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(document.activeElement?.getAttribute('data-testid')).toBe('palette-nord');
    } finally { restore(); }
  });
}

test('the second click of a double click on "All themes" lands on the palette revealed under it and picks nothing', () => {
  for (const match of appCss().matchAll(/(--palette-[\w-]+):\s*(#[0-9a-f]{6});/gi)) {
    document.documentElement.style.setProperty(match[1]!, match[2]!.replace(/^#(.)\1(.)\2(.)\3$/i, '#$1$2$3'));
  }
  onTestFinished(() => document.documentElement.removeAttribute('style'));
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  const click = (testid: string, detail: number) => document.querySelector(`[data-testid=${testid}]`)!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail }));
  click('palette-all', 1);
  flushSync();
  click('palette-nord', 2);
  flushSync();
  expect(pressed('palette-default')).toBe('true');
  expect(pressed('palette-nord')).toBe('false');
  // A click of its own still picks it.
  click('palette-nord', 1);
  flushSync();
  expect(pressed('palette-nord')).toBe('true');
});

test('with the palette in use past the first row, "All themes" focuses the first palette it revealed', async () => {
  // The real palette tokens, which jsdom cannot load from app.css, so each preset is its own colors.
  for (const match of appCss().matchAll(/(--palette-[\w-]+):\s*(#[0-9a-f]{6});/gi)) {
    document.documentElement.style.setProperty(match[1]!, match[2]!.replace(/^#(.)\1(.)\2(.)\3$/i, '#$1$2$3'));
  }
  try {
    setPalette('dark', presetPalette('amethyst', 'dark'));
    running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
    flushSync();
    const shown = () => [...document.querySelectorAll('[data-testid=palette-current] [aria-pressed]')].map((tile) => tile.getAttribute('data-testid'));
    expect(shown()).toEqual(['palette-default', 'palette-oled', 'palette-catppuccin', 'palette-amethyst']);
    document.querySelector<HTMLButtonElement>('[data-testid=palette-all]')!.click();
    flushSync();
    await new Promise((resolve) => setTimeout(resolve, 0));
    // Tokyo Night was the first one hidden, though the grid now has Amethyst back in its place at the end.
    expect(document.activeElement?.getAttribute('data-testid')).toBe('palette-tokyo-night');
  } finally { document.documentElement.removeAttribute('style'); }
});

for (const phone of [false, true]) {
  test(`a face reads the same on a ${phone ? 'phone' : 'desktop'}: the one in use as a row, its name drawn in it, the list each by its own face`, () => {
    const restore = phone ? phoneWidth() : () => {};
    try {
      running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store, phone } });
      flushSync();
      for (const [trigger, option] of [['font-current', 'font-'], ['font-mono-current', 'font-mono-']] as const) {
        const head = document.querySelector<HTMLButtonElement>(`[data-testid=${trigger}]`)!;
        // Shut, the row is the whole choice, no tiles beside it: a palette shows its preview, a face only its name,
        // set in that face (no "Il1 O0 rn" specimen).
        const shows = (row: Element) => row.querySelector('.preview') === null && (row.querySelector<HTMLElement>('.name')?.style.fontFamily ?? '').startsWith('var(--face-');
        expect(shows(head)).toBe(true);
        expect(document.querySelector(`[data-testid=${trigger}-list]`)).toBeNull();
        head.click();
        flushSync();
        const rows = [...document.querySelectorAll(`[data-testid=${trigger}-list] [role=menuitemradio]`)];
        expect(rows.length).toBeGreaterThan(2);
        expect(rows.every((row) => row.getAttribute('data-testid')!.startsWith(option) && shows(row))).toBe(true);
        // The one in use, checked once, by the same name the row shows.
        const on = rows.filter((row) => row.getAttribute('aria-checked') === 'true');
        expect(on).toHaveLength(1);
        expect(head.textContent).toContain(on[0]!.textContent!.trim());
        on[0]!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
        flushSync();
        expect(head.getAttribute('aria-expanded')).toBe('false');
      }
    } finally { restore(); }
  });
}

test('picking a face from its list applies it, names it in the row and gives the focus back to the row', () => {
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  const head = document.querySelector<HTMLButtonElement>('[data-testid=font-current]')!;
  head.click();
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid=font-current-list] [data-testid=font-atkinson]')!.click();
  flushSync();
  expect(localStorage.getItem(FONT_KEY)).toBe('atkinson');
  expect(head.textContent).toContain('Atkinson Hyperlegible');
  expect(head.getAttribute('aria-expanded')).toBe('false');
  expect(document.activeElement).toBe(head);
});

test('Tab out of an open face list closes it: the focus moves on, the list does not stay open behind it', async () => {
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  const head = document.querySelector<HTMLButtonElement>('[data-testid=font-current]')!;
  head.click();
  flushSync();
  await new Promise((resolve) => setTimeout(resolve, 0));
  const row = document.activeElement as HTMLElement;
  expect(row.dataset['testid']).toBe('font-inter');
  const tab = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
  row.dispatchEvent(tab);
  flushSync();
  expect(head.getAttribute('aria-expanded')).toBe('false');
  // The browser still moves the focus: Tab is not swallowed.
  expect(tab.defaultPrevented).toBe(false);
  // The list fades with its options still in the page: none of them may catch that Tab.
  const others = [...document.querySelectorAll<HTMLElement>('[data-testid=font-current-list] [role^=menuitem]')].filter((option) => option !== row);
  expect(others.length).toBeGreaterThan(0);
  expect(others.every((option) => option.tabIndex === -1)).toBe(true);
});

test('a phone shows each short choice in place as a desktop does: every option of language and theme in sight, the palettes as pictures, the one in use checked; only a face opens a list', () => {
  const restore = phoneWidth();
  try {
    running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store, phone: true } });
    flushSync();
    // A value row hid three or four options behind a sheet; the segments show them all, the one in use lit.
    for (const [group, options] of [['locale-current', ['locale-system', 'locale-en', 'locale-fr']], ['clock-current', ['clock-system', 'clock-12', 'clock-24']], ['theme-current', ['theme-system', 'theme-light', 'theme-dark']]] as const) {
      const box = document.querySelector(`[data-testid=${group}]`)!;
      expect(box.classList.contains('segmented'), group).toBe(true);
      expect(box.closest('.value'), group).toBeNull();
      for (const option of options) expect(box.querySelector(`[data-testid=${option}]`), option).not.toBeNull();
      expect(box.querySelectorAll('[aria-checked=true]'), group).toHaveLength(1);
    }
    document.querySelector<HTMLButtonElement>('[data-testid=theme-light]')!.click();
    flushSync();
    expect(localStorage.getItem('boite.theme')).toBe('light');
    expect(pressed('theme-light')).toBe('true');
    expect(pressed('theme-system')).toBe('false');
    // The palettes: pictures in their own colours, the one in use ringed and checked.
    const grid = document.querySelector('[data-testid=palette-current]')!;
    expect(grid.getAttribute('role')).toBe('group');
    const on = [...grid.querySelectorAll('[aria-pressed=true]')];
    expect(on.map((tile) => tile.getAttribute('data-testid'))).toEqual(['palette-default']);
    expect(on[0]!.querySelector('.picked')).not.toBeNull();
    expect(grid.querySelectorAll('.picked')).toHaveLength(1);
    // A face, a longer list, stays one row in its own face that opens the others.
    for (const trigger of ['font-current', 'font-mono-current']) {
      const head = document.querySelector<HTMLButtonElement>(`[data-testid=${trigger}]`)!;
      expect(head.closest('.choice-select')!.classList.contains('row'), trigger).toBe(true);
      expect(head.closest('.value'), trigger).not.toBeNull();
    }
  } finally { restore(); }
});

test('the language segment lights the language set elsewhere (another window, a script), not the one it opened on', async () => {
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  expect(pressed('locale-system')).toBe('true');
  try {
    await setLocaleSetting('en');
    flushSync();
    expect(pressed('locale-en')).toBe('true');
    expect(pressed('locale-system')).toBe('false');
  } finally { await setLocaleSetting('system'); }
  flushSync();
  expect(pressed('locale-system')).toBe('true');
});

test('quick presses through the languages light each at once and redraw the screen once, in the last one', async () => {
  await setLocaleSetting('fr');
  await setLocaleSetting('en');
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  let swaps = 0;
  const stop = onLocaleSwitch(() => { swaps += 1; });
  try {
    for (let round = 0; round < 6; round += 1) {
      for (const id of ['locale-en', 'locale-fr'] as const) {
        document.querySelector<HTMLButtonElement>(`[data-testid=${id}]`)!.click();
        flushSync();
        expect(pressed(id)).toBe('true');
      }
    }
    await vi.waitFor(() => expect(activeLocale()).toBe('fr'));
    await new Promise((resolve) => setTimeout(resolve, 50));
    flushSync();
    expect(swaps).toBe(1);
    expect(activeLocale()).toBe('fr');
    expect(pressed('locale-fr')).toBe('true');
  } finally {
    stop();
    await setLocaleSetting('system');
  }
});

test('round 20: each face shows a sample line in itself, and the chat width a paragraph at the width pointed at before it is picked', () => {
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  const sample = () => document.querySelector<HTMLElement>('[data-testid=font-sample]')!;
  expect(sample().style.fontFamily).toBe('var(--face-inter)');
  expect(document.querySelector<HTMLElement>('[data-testid=font-mono-sample]')!.style.fontFamily).toBe('var(--face-mono-geist)');
  document.querySelector<HTMLButtonElement>('[data-testid=font-current]')!.click();
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid=font-current-list] [data-testid=font-atkinson]')!.click();
  flushSync();
  expect(sample().style.fontFamily).toBe('var(--face-atkinson)');

  const width = () => document.querySelector('[data-testid=chat-width-sample]')!.getAttribute('data-width');
  expect(width()).toBe('comfortable');
  // A question and its reply, not an empty box, so the width reads as lines of a conversation.
  expect(document.querySelector('[data-testid=chat-width-sample] .sample-ask')!.textContent).toBe(strings.settings.chatWidthAsk);
  expect(document.querySelector('[data-testid=chat-width-sample] .sample-reply')!.textContent).toBe(strings.settings.chatWidthSample);
  const wide = document.querySelector<HTMLButtonElement>('[data-testid=chat-width-wide]')!;
  wide.dispatchEvent(new PointerEvent('pointerenter'));
  flushSync();
  expect(width(), 'pointed at, not picked').toBe('wide');
  expect(wide.getAttribute('aria-checked')).toBe('false');
  wide.dispatchEvent(new PointerEvent('pointerleave'));
  flushSync();
  expect(width()).toBe('comfortable');
  document.querySelector<HTMLButtonElement>('[data-testid=chat-width-full]')!.click();
  flushSync();
  expect(width()).toBe('full');
});

test('the new thread background is offered while its experiment is on, and the pick is stored', async () => {
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  expect(document.querySelector('[data-testid=backdrop-random]')).toBeNull();

  // The row comes with the feature's own chunk, fetched once the switch is on.
  setExperiment('draft-backdrop', true);
  flushSync();
  await vi.dynamicImportSettled();
  flushSync();
  expect(pressed('backdrop-random')).toBe('true');

  document.querySelector<HTMLButtonElement>('[data-testid=backdrop-crates]')!.click();
  flushSync();
  expect(pressed('backdrop-crates')).toBe('true');
  expect(pressed('backdrop-random')).toBe('false');
  expect(localStorage.getItem(BACKDROP_STORAGE_KEY)).toBe('crates');

  setExperiment('draft-backdrop', false);
  flushSync();
  expect(document.querySelector('[data-testid=backdrop-crates]')).toBeNull();
});

test('the zoom hint names the wheel chord once one is bound, and keeps its own words while none is', () => {
  const shell = window as unknown as Record<string, unknown>;
  shell.__TAURI_INTERNALS__ = {};
  try {
    const hint = (bound: string | null): string | null => {
      running = mount(AppearancePage, { target: document.body, props: { store: { owner: true, keyLabel: (id: string) => id === 'zoom-wheel' ? bound : null } as unknown as Store } });
      flushSync();
      const text = [...document.querySelectorAll('[data-tip-topic]')].find((tip) => tip.getAttribute('data-tip-topic') === strings.settings.zoom)?.getAttribute('data-tip-text') ?? null;
      unmount(running, { outro: false });
      running = null;
      return text;
    };
    expect(hint(null)).toBe(strings.settings.zoomHint);
    const named = hint('Ctrl+Wheel');
    expect(named).toContain('Ctrl+Wheel');
    expect(named).not.toBe(strings.settings.zoomHint);
  } finally {
    delete shell.__TAURI_INTERNALS__;
  }
});

test('the time format picks 12 or 24 hours for every time shown, and System gives the choice back to the machine', () => {
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  const box = document.querySelector('[data-testid=clock-current]')!;
  expect(box.getAttribute('aria-label')).toBe(strings.settings.clock);
  expect([...box.querySelectorAll('button')].map((button) => button.textContent?.trim())).toEqual([
    strings.settings.clockNames.system, strings.settings.clockNames['12'], strings.settings.clockNames['24'],
  ]);
  expect(pressed('clock-system')).toBe('true');
  try {
    document.querySelector<HTMLButtonElement>('[data-testid=clock-24]')!.click();
    flushSync();
    expect(clockSetting()).toBe('24');
    expect(localStorage.getItem(CLOCK_STORAGE_KEY)).toBe('24');
    expect(pressed('clock-24')).toBe('true');
    expect(pressed('clock-system')).toBe('false');
    document.querySelector<HTMLButtonElement>('[data-testid=clock-system]')!.click();
    flushSync();
    expect(clockSetting()).toBe('system');
    expect(localStorage.getItem(CLOCK_STORAGE_KEY)).toBeNull();
  } finally { setClockSetting('system'); }
});

test('a segmented choice is one Tab stop, the arrows pick the next value and keep the focus on it', () => {
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  const box = document.querySelector<HTMLElement>('[data-testid=clock-current]')!;
  expect(box.getAttribute('role')).toBe('radiogroup');
  const radios = [...box.querySelectorAll<HTMLButtonElement>('button')];
  expect(radios.map((radio) => [radio.getAttribute('role'), radio.tabIndex])).toEqual([['radio', 0], ['radio', -1], ['radio', -1]]);
  try {
    radios[0]!.focus();
    radios[0]!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true }));
    flushSync();
    expect(clockSetting()).toBe('12');
    expect(document.activeElement).toBe(radios[1]);
    expect(radios.map((radio) => radio.tabIndex)).toEqual([-1, 0, -1]);
    // From the first one Left goes round to the last.
    radios[1]!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true, cancelable: true }));
    radios[0]!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true, cancelable: true }));
    flushSync();
    expect(clockSetting()).toBe('24');
    expect(document.activeElement).toBe(radios[2]);
  } finally { setClockSetting('system'); }
});

test('each place of the buttons is a target a link can land on', () => {
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  const row = document.getElementById('settings-buttons-panel')!;
  expect(row.dataset['testid']).toBe('control-group-panel');
  expect(row.querySelector('[data-testid="control-panel.trace"]')).not.toBeNull();
});

test('a theme shows on a small thread before it is picked: under the mouse or the focus for a while, held by a first tap, and saved only when chosen', () => {
  for (const match of appCss().matchAll(/(--palette-[\w-]+):\s*(#[0-9a-f]{6});/gi)) {
    document.documentElement.style.setProperty(match[1]!, match[2]!.replace(/^#(.)\1(.)\2(.)\3$/i, '#$1$2$3'));
  }
  try {
    running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
    flushSync();
    const get = <T extends HTMLElement = HTMLElement>(id: string) => document.querySelector<T>(`[data-testid=${id}]`);
    const caption = () => get('theme-preview-caption')?.textContent;
    const ground = () => get('theme-preview-scene')!.style.getPropertyValue('--color-background');
    const pointer = (id: string, type: string, pointerType: string) => get(`palette-${id}`)!.dispatchEvent(new PointerEvent(type, { bubbles: type === 'pointerdown', pointerType }));
    const original = presetPalette('default', colorMode()).background;
    const catppuccin = presetPalette('catppuccin', colorMode()).background;
    const tokyo = presetPalette('tokyo-night', colorMode()).background;
    expect(new Set([original, catppuccin, tokyo]).size).toBe(3);
    // The thread: the open one selected, one that needs the user, a message.
    for (const id of ['theme-preview-selected', 'theme-preview-alert', 'theme-preview-message']) expect(get(id), id).not.toBeNull();
    expect(caption()).toBe('In use: Original');
    expect(ground()).toBe(original);

    // The mouse over a tile shows it, leaving shows the one in use again; nothing is saved.
    pointer('catppuccin', 'pointerenter', 'mouse');
    flushSync();
    expect(caption()).toBe('Preview: Catppuccin, not saved');
    expect(ground()).toBe(catppuccin);
    expect(get('palette-catppuccin')!.dataset.trying).toBe('true');
    expect(get('theme-preview-use')).toBeNull();
    pointer('catppuccin', 'pointerleave', 'mouse');
    flushSync();
    expect(caption()).toBe('In use: Original');
    // The keyboard's focus does the same.
    get('palette-tokyo-night')!.focus();
    flushSync();
    expect(ground()).toBe(tokyo);
    get('palette-tokyo-night')!.blur();
    flushSync();
    expect(ground()).toBe(original);
    expect(localStorage.getItem(COLORS_KEY)).toBeNull();

    // A finger: the first tap holds the preview with its way back, which drops it unsaved.
    pointer('catppuccin', 'pointerdown', 'touch');
    get('palette-catppuccin')!.click();
    flushSync();
    expect(caption()).toBe('Preview: Catppuccin, not saved');
    expect(pressed('palette-catppuccin')).toBe('false');
    get('palette-catppuccin')!.blur();
    flushSync();
    expect(ground()).toBe(catppuccin);
    get<HTMLButtonElement>('theme-preview-cancel')!.click();
    flushSync();
    expect(caption()).toBe('In use: Original');
    expect(localStorage.getItem(COLORS_KEY)).toBeNull();
    // Then a tap and "Use" picks it.
    pointer('tokyo-night', 'pointerdown', 'touch');
    get('palette-tokyo-night')!.click();
    flushSync();
    expect(get('theme-preview-use')!.textContent?.trim()).toBe('Use Tokyo Night');
    get<HTMLButtonElement>('theme-preview-use')!.click();
    flushSync();
    expect(pressed('palette-tokyo-night')).toBe('true');
    expect(caption()).toBe('In use: Tokyo Night');
    expect(localStorage.getItem(COLORS_KEY)).not.toBeNull();
    // A click of the mouse still picks at once, as before.
    get('palette-catppuccin')!.click();
    flushSync();
    expect(pressed('palette-catppuccin')).toBe('true');
  } finally { document.documentElement.removeAttribute('style'); }
});

test('Reduce animations is off by default, stills the page on this device when on, and hands back to the system when off', () => {
  delete document.documentElement.dataset['motion'];
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  const toggle = document.querySelector<HTMLInputElement>('[data-testid=setting-motion]')!;
  expect(toggle.checked).toBe(false);
  expect(document.documentElement.dataset['motion']).toBeUndefined();
  // One line of label; what it stills waits behind the info tip.
  const row = toggle.closest('.setting-field')!;
  expect(row.querySelector('.ui-label')!.textContent).toBe(strings.settings.reduceMotion);
  expect(row.querySelector('.hint')).toBeNull();
  expect(row.querySelector('[data-testid=setting-motion-info]')!.getAttribute('data-tip-text')).toBe(strings.settings.reduceMotionHint);

  toggle.click();
  flushSync();
  expect(document.documentElement.dataset['motion']).toBe('reduced');
  expect(localStorage.getItem(MOTION_STORAGE_KEY)).toBe('reduced');

  // The next visit reads the stored choice.
  unmount(running!, { outro: false });
  running = mount(AppearancePage, { target: document.body, props: { store: { owner: true } as Store } });
  flushSync();
  const again = document.querySelector<HTMLInputElement>('[data-testid=setting-motion]')!;
  expect(again.checked).toBe(true);
  again.click();
  flushSync();
  expect(document.documentElement.dataset['motion']).toBeUndefined();
  expect(localStorage.getItem(MOTION_STORAGE_KEY)).toBeNull();
});

test('index.html stamps a stored Reduce animations before the first paint, as it does the theme', () => {
  const page = readFileSync(resolve('index.html'), 'utf8');
  const boot = page.match(/<script>([\s\S]*?)<\/script>/)![1]!;
  localStorage.setItem(MOTION_STORAGE_KEY, 'reduced');
  delete document.documentElement.dataset['motion'];
  new Function(boot)();
  expect(document.documentElement.dataset['motion']).toBe('reduced');
  localStorage.removeItem(MOTION_STORAGE_KEY);
  delete document.documentElement.dataset['motion'];
  new Function(boot)();
  expect(document.documentElement.dataset['motion']).toBeUndefined();
});
