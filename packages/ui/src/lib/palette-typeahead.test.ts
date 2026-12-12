import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../test/fake-client';
import CommandPalette from '../components/CommandPalette.svelte';
import { handleAppKey } from './app-keys';
import { isMac } from './keybindings';
import { holdingPaletteKeys, seedPaletteQuery, takePaletteKeys } from './palette-typeahead';

let view: ReturnType<typeof mount> | undefined;
afterEach(() => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  takePaletteKeys();
  document.body.replaceChildren();
});

const chord = () => new KeyboardEvent('keydown', { key: 'k', code: 'KeyK', ctrlKey: !isMac(), metaKey: isMac(), bubbles: true, cancelable: true });
/** One key as the window sees it first; whether the field under it may still take it. */
function press(target: HTMLElement, key: string): boolean {
  return target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
}

test('the keys typed after Ctrl+K, while the palette is still loading, go to its search field and not into the message box', async ({ ready }) => {
  const { store } = await ready();
  const box = document.body.appendChild(document.createElement('textarea'));
  box.focus();
  handleAppKey(chord(), { store, inShell: false, modal: false, quitHold: null });
  expect(store.paletteOpen).toBe(true);
  // The palette's code has not landed yet: the box lets go and the keys are held.
  expect(document.activeElement).not.toBe(box);
  expect(press(document.body, 'k')).toBe(false);
  expect(press(document.body, 'u')).toBe(false);
  expect(press(document.body, 'm')).toBe(false);
  expect(press(document.body, 'Backspace')).toBe(false);
  expect(press(document.body, 'q')).toBe(false);
  view = mount(CommandPalette, { target: document.body, props: { store } });
  flushSync();
  const field = () => document.querySelector<HTMLInputElement>('[data-testid=palette-input]');
  await vi.waitFor(() => expect(field()?.value).toBe('kuq'));
  await vi.waitFor(() => expect(document.activeElement).toBe(field()));
  expect(holdingPaletteKeys()).toBe(false);
  // Closed, it hands the keyboard back to the box it came from.
  store.paletteOpen = false;
  flushSync();
  await vi.waitFor(() => expect(document.activeElement).toBe(box));
});

test('Escape before the palette drew closes it and gives the message box its keyboard back', async ({ ready }) => {
  const { store } = await ready();
  const box = document.body.appendChild(document.createElement('textarea'));
  box.focus();
  handleAppKey(chord(), { store, inShell: false, modal: false, quitHold: null });
  expect(press(document.body, 'a')).toBe(false);
  expect(press(document.body, 'Escape')).toBe(false);
  expect(store.paletteOpen).toBe(false);
  expect(document.activeElement).toBe(box);
  expect(holdingPaletteKeys()).toBe(false);
  // Nothing held any more: the next key is the box's again.
  expect(press(box, 'b')).toBe(true);
});

test('with the palette already loaded, keys and an Escape pressed before its field takes the keyboard are not lost', async ({ ready }) => {
  const { store } = await ready();
  view = mount(CommandPalette, { target: document.body, props: { store } });
  flushSync();
  const box = document.body.appendChild(document.createElement('textarea'));
  box.focus();
  const field = () => document.querySelector<HTMLInputElement>('[data-testid=palette-input]');
  handleAppKey(chord(), { store, inShell: false, modal: false, quitHold: null });
  // The palette drew its frame; its field takes the keyboard a tick later.
  flushSync();
  expect(press(document.body, 'h')).toBe(false);
  expect(press(document.body, 'i')).toBe(false);
  await vi.waitFor(() => expect(field()?.value).toBe('hi'));
  await vi.waitFor(() => expect(document.activeElement).toBe(field()));
  field()!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  flushSync();
  expect(store.paletteOpen).toBe(false);
  // Open and shut again at once: the Escape lands before the field does.
  handleAppKey(chord(), { store, inShell: false, modal: false, quitHold: null });
  flushSync();
  expect(press(document.body, 'Escape')).toBe(false);
  expect(store.paletteOpen).toBe(false);
  await vi.waitFor(() => expect(document.activeElement).toBe(box));
});

test('a palette shut from elsewhere before it drew gives the box its keyboard back and keeps no query for the next one', async ({ ready }) => {
  const { store } = await ready();
  const box = document.body.appendChild(document.createElement('textarea'));
  box.focus();
  seedPaletteQuery('old');
  handleAppKey(chord(), { store, inShell: false, modal: false, quitHold: null });
  expect(press(document.body, 'a')).toBe(false);
  view = mount(CommandPalette, { target: document.body, props: { store } });
  // Shut before the field could take the keys, by something other than Escape or the chord.
  store.paletteOpen = false;
  flushSync();
  expect(holdingPaletteKeys()).toBe(false);
  expect(document.activeElement).toBe(box);
  store.paletteOpen = true;
  flushSync();
  const field = () => document.querySelector<HTMLInputElement>('[data-testid=palette-input]');
  await vi.waitFor(() => expect(document.activeElement).toBe(field()));
  expect(field()?.value).toBe('');
});
