import { afterEach, expect } from 'vitest';
import { test } from '../test/fake-client';
import { handleAppKey } from './app-keys';
import { rightPanel } from './right-panel.svelte';
import { inbox } from './inbox.svelte';

afterEach(() => {
  rightPanel.over = false;
  inbox.open = false;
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

/** A key pressed on whatever has the focus, run through the window's key handler. */
function press(store: Parameters<typeof handleAppKey>[1]['store'], init: KeyboardEventInit): boolean {
  const listener = (event: KeyboardEvent) => handleAppKey(event, { store, inShell: false, modal: false, quitHold: null });
  window.addEventListener('keydown', listener);
  const taken = !(document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));
  window.removeEventListener('keydown', listener);
  return taken;
}

test('F6 and Shift+F6 walk the regions on screen, each on its open row, last message, box or active tab', async ({ ready }) => {
  const { store } = await ready();
  document.body.innerHTML = `
    <aside data-region="sidebar"><button data-testid="thread-row" data-thread-id="a"></button><button data-testid="thread-row" data-thread-id="b" aria-current="page"></button></aside>
    <div data-region="conversation"><article data-testid="message">one</article><article data-testid="message">two</article></div>
    <div data-region="composer" data-testid="composer"><textarea data-testid="composer-input"></textarea></div>
    <aside data-region="panel"><button role="tab" aria-selected="false">x</button><button role="tab" aria-selected="true">y</button></aside>
    <section data-region="tour" hidden><button data-testid="onboarding-next"></button></section>`;
  const at = () => document.activeElement as HTMLElement;
  press(store, { key: 'F6' });
  expect(at().dataset.threadId).toBe('b');
  press(store, { key: 'F6' });
  expect(at().textContent).toBe('two');
  press(store, { key: 'F6' });
  expect(at().dataset.testid).toBe('composer-input');
  // The field wears no ring, so the box does until the keys move on.
  const box = document.querySelector<HTMLElement>('[data-region=composer]')!;
  expect(box.hasAttribute('data-landed')).toBe(true);
  press(store, { key: 'F6' });
  expect(box.hasAttribute('data-landed')).toBe(false);
  expect(at().textContent).toBe('y');
  // The tour is hidden: round to the sidebar.
  press(store, { key: 'F6' });
  expect(at().dataset.threadId).toBe('b');
  press(store, { key: 'F6', shiftKey: true });
  expect(at().textContent).toBe('y');
});

test('Ctrl+L takes the keyboard back to the message box from anywhere outside a terminal', async ({ ready }) => {
  const { store } = await ready();
  document.body.innerHTML = `<button id="elsewhere"></button><div data-testid="composer"><textarea data-testid="composer-input"></textarea></div>`;
  document.getElementById('elsewhere')!.focus();
  press(store, { key: 'l', ctrlKey: true });
  await new Promise(resolve => setTimeout(resolve, 0));
  expect((document.activeElement as HTMLElement).dataset.testid).toBe('composer-input');
});

test('Alt with an arrow leaves an open menu, listbox, the palette and the slash list their own arrows', async ({ ready }) => {
  const { store } = await ready();
  const started = store.openThread?.id ?? null;
  document.body.innerHTML = `
    <aside data-region="sidebar"><button data-testid="thread-row" data-machine-id="nowhere" data-thread-id="a"></button></aside>
    <div role="menu"><button id="item" role="menuitem"></button></div>
    <div data-region="composer"><textarea id="box"></textarea><div role="listbox"></div></div>`;
  document.getElementById('item')!.focus();
  expect(press(store, { key: 'ArrowDown', altKey: true })).toBe(false);
  document.getElementById('box')!.focus();
  expect(press(store, { key: 'ArrowDown', altKey: true })).toBe(false);
  store.paletteOpen = true;
  document.body.querySelector<HTMLElement>('[data-testid=thread-row]')!.focus();
  expect(press(store, { key: 'ArrowDown', altKey: true })).toBe(false);
  store.paletteOpen = false;
  // With nothing of the kind open, the key is the move's.
  expect(press(store, { key: 'ArrowDown', altKey: true })).toBe(true);
  expect(store.openThread?.id ?? null).toBe(started);
});

test('Ctrl+Alt+PageDown over folded projects goes on from the project whose row has the keyboard', async ({ ready }) => {
  const { store } = await ready();
  document.body.innerHTML = `<aside data-region="sidebar">${['a', 'b', 'c'].map(id =>
    `<section data-testid="project" data-machine-id="nowhere" data-project-id="${id}"><button data-testid="project-row" id="${id}"></button></section>`).join('')}</aside>`;
  press(store, { key: 'PageDown', ctrlKey: true, altKey: true });
  expect(document.activeElement?.id).toBe('a');
  press(store, { key: 'PageDown', ctrlKey: true, altKey: true });
  expect(document.activeElement?.id).toBe('b');
  press(store, { key: 'PageUp', ctrlKey: true, altKey: true });
  expect(document.activeElement?.id).toBe('a');
});

test('an open modal dialog keeps the keyboard: F6, Ctrl+L and the moves leave it alone', async ({ ready }) => {
  const { store } = await ready();
  document.body.innerHTML = `
    <aside data-region="sidebar"><button data-testid="thread-row" data-thread-id="a"></button>
      <section data-testid="project" data-machine-id="nowhere" data-project-id="p"><button data-testid="project-row"></button></section></aside>
    <div data-region="composer"><textarea data-testid="composer-input"></textarea></div>
    <div role="dialog" aria-modal="true"><button id="inside"></button></div>`;
  const inside = document.getElementById('inside')!;
  for (const init of [{ key: 'F6' }, { key: 'F6', shiftKey: true }, { key: 'l', ctrlKey: true }, { key: 'ArrowDown', altKey: true }, { key: 'PageDown', ctrlKey: true, altKey: true }]) {
    inside.focus();
    expect(press(store, init), init.key).toBe(false);
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(document.activeElement, init.key).toBe(inside);
  }
});

test('F6 never lands on a row a folded section keeps mounted inert', async ({ ready }) => {
  const { store } = await ready();
  document.body.innerHTML = `
    <aside data-region="sidebar"><div inert><button data-testid="thread-row" data-thread-id="a" aria-current="page"></button></div>
      <button data-testid="project-row" id="live"></button></aside>`;
  press(store, { key: 'F6' });
  expect(document.activeElement?.id).toBe('live');
});

test('Alt with an arrow stays a text field\'s own, the message box apart', async ({ ready }) => {
  const { store } = await ready();
  document.body.innerHTML = `
    <aside data-region="sidebar"><button data-testid="thread-row" data-machine-id="nowhere" data-thread-id="a"></button></aside>
    <textarea id="editor"></textarea><div id="code" contenteditable="true"></div><input id="field">
    <div data-region="composer"><textarea id="box"></textarea></div>`;
  for (const id of ['editor', 'code', 'field']) {
    document.getElementById(id)!.focus();
    expect(press(store, { key: 'ArrowDown', altKey: true, shiftKey: true }), id).toBe(false);
    expect(press(store, { key: 'ArrowUp', altKey: true }), id).toBe(false);
    expect(press(store, { key: 'PageDown', altKey: true, ctrlKey: true }), id).toBe(false);
  }
  document.getElementById('box')!.focus();
  expect(press(store, { key: 'ArrowDown', altKey: true })).toBe(true);
});

test('Ctrl+L from Activity closes it, so a message box is there to take the keyboard', async ({ ready }) => {
  const { store } = await ready();
  inbox.open = true;
  press(store, { key: 'l', ctrlKey: true });
  expect(inbox.open).toBe(false);
  expect(store.page).toBe('chat');
});
