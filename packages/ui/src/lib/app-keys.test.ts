import { afterEach, expect } from 'vitest';
import { test } from '../test/fake-client';
import { handleAppKey } from './app-keys';
import { rightPanel } from './right-panel.svelte';

afterEach(() => {
  rightPanel.over = false;
  document.body.replaceChildren();
});

/** Escape pressed on `target`, run through the window's key handler. */
function escape(target: HTMLElement, store: Parameters<typeof handleAppKey>[1]['store']): void {
  const listener = (event: KeyboardEvent) => handleAppKey(event, { store, inShell: false, modal: false, quitHold: null });
  window.addEventListener('keydown', listener);
  target.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  window.removeEventListener('keydown', listener);
}

test('Escape shuts a panel lying over the chat, and leaves a docked one and a field alone', async ({ ready }) => {
  const { store } = await ready();
  store.panel.open('changes');
  expect(store.panelOpen).toBe(true);

  // Docked beside the chat, the panel is no overlay.
  escape(document.body, store);
  expect(store.panelOpen).toBe(true);

  // A phone's sheet or a narrow window's card.
  rightPanel.over = true;
  const field = document.body.appendChild(document.createElement('input'));
  escape(field, store);
  expect(store.panelOpen).toBe(true);
  escape(document.body, store);
  expect(store.panelOpen).toBe(false);
});

test('Escape leaves Settings as its back chevron does, but not from a field or a key another control took', async ({ ready }) => {
  const { store } = await ready();
  store.showSettings('appearance');
  store.sidebarCollapsed = true;

  // A field keeps its Escape: an edit is never lost with the page.
  const field = document.body.appendChild(document.createElement('input'));
  escape(field, store);
  expect(store.page).toBe('settings');

  // A menu, a recorder or a dialog that answered the key first.
  const menu = document.body.appendChild(document.createElement('div'));
  menu.addEventListener('keydown', (event) => event.preventDefault());
  escape(menu, store);
  expect(store.page).toBe('settings');

  escape(document.body, store);
  expect(store.page).toBe('chat');
  expect(store.sidebarCollapsed).toBe(false);
});

test('Ctrl+W closes the surface Ctrl+Shift+F just opened, from the message box where the keyboard stays', async ({ ready }) => {
  const { store } = await ready();
  await store.open(store.threads.find(thread => !thread.archived)!.id);
  const box = document.body.appendChild(document.createElement('textarea'));
  const press = (key: string, init: KeyboardEventInit = {}) => {
    const listener = (event: KeyboardEvent) => handleAppKey(event, { store, inShell: false, modal: false, quitHold: null });
    window.addEventListener('keydown', listener);
    const event = new KeyboardEvent('keydown', { key, ctrlKey: true, bubbles: true, cancelable: true, ...init });
    box.dispatchEvent(event);
    window.removeEventListener('keydown', listener);
    return event;
  };
  for (let round = 0; round < 3; round++) {
    press('F', { shiftKey: true });
    expect(store.panel.active?.kind).toBe('files');
    expect(press('w').defaultPrevented).toBe(true);
    expect(store.panel.surfaces.some(surface => surface.kind === 'files')).toBe(false);
  }
  // A field that answers Ctrl+W itself keeps it.
  press('F', { shiftKey: true });
  box.addEventListener('keydown', event => event.preventDefault(), { once: true });
  press('w');
  expect(store.panel.active?.kind).toBe('files');
});
