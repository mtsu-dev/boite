import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import ContextMenu from './ContextMenu.svelte';
import { contextMenu } from '../lib/context-menu.svelte';
import { CASCADE_DELAY } from '../lib/menu-cascade.svelte';

let running: Record<string, unknown> | null = null;

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  contextMenu.close();
  document.body.innerHTML = '';
});

async function settle() {
  for (let i = 0; i < 4; i++) { await tick(); await Promise.resolve(); }
  flushSync();
}

test('context menus mask account labels and announce radio choices', async () => {
  running = mount(ContextMenu, { target: document.body });
  await settle();
  contextMenu.open(new MouseEvent('contextmenu'), [
    { id: 'account', label: 'Work <demo@example.com>', radio: true, checked: true },
    { id: 'unavailable', label: 'Unavailable', disabled: true },
    { id: 'other', label: 'Other' }
  ], () => {});
  await settle();
  const account = document.querySelector<HTMLElement>('[data-value=account]')!;
  expect(account.getAttribute('role')).toBe('menuitemradio');
  expect(account.querySelector('.private-email')?.textContent).toBe('demo@example.com');
  account.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }));
  expect(document.activeElement?.getAttribute('data-value')).toBe('other');
});

test('a scroll beside the row a menu was opened on leaves it open, and one that moves the row closes it', async () => {
  running = mount(ContextMenu, { target: document.body }); await settle();
  const sidebar = document.body.appendChild(document.createElement('nav'));
  const row = sidebar.appendChild(document.createElement('div'));
  const timeline = document.body.appendChild(document.createElement('section'));
  row.addEventListener('contextmenu', event => contextMenu.open(event, [{ id: 'import', label: 'Import', testid: 'project-import' }], () => {}));
  row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 60, clientY: 60 }));
  await settle();
  expect(document.querySelector('[data-value=import]')).not.toBeNull();
  // An item keeps the test id its menu gave it.
  expect(document.querySelector('[data-testid=project-import]')?.getAttribute('data-value')).toBe('import');

  // The timeline settles after a view comes back, or follows a streaming answer.
  timeline.dispatchEvent(new Event('scroll'));
  await settle();
  expect(contextMenu.current).not.toBeNull();

  sidebar.dispatchEvent(new Event('scroll'));
  await settle();
  expect(contextMenu.current).toBeNull();
});

test('ArrowRight opens a submenu from its row and ArrowLeft goes back from any row of it', async () => {
  running = mount(ContextMenu, { target: document.body }); await settle();
  const row = document.body.appendChild(document.createElement('div'));
  const picked: string[] = [];
  const main = [{ id: 'open', label: 'Open' }, { id: 'manage', label: 'Manage project', hint: '›', submenu: true }];
  const sub = [{ id: 'back', label: 'Back', back: true }, { id: 'archive', label: 'Archive' }];
  const pick = (id: string) => { picked.push(id); if (id === 'manage') contextMenu.follow(sub, pick); if (id === 'back') contextMenu.follow(main, pick); };
  row.addEventListener('contextmenu', event => contextMenu.open(event, main, pick));
  row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 60, clientY: 60 }));
  await settle();
  const key = (name: string) => window.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true }));

  // On a row that opens nothing, ArrowRight does nothing.
  document.querySelector<HTMLElement>('[data-value=open]')!.focus();
  key('ArrowRight'); await settle();
  expect(picked).toEqual([]);
  document.querySelector<HTMLElement>('[data-value=manage]')!.focus();
  key('ArrowRight'); await settle();
  expect(picked).toEqual(['manage']);
  expect(document.querySelector('[data-value=archive]')).not.toBeNull();

  document.querySelector<HTMLElement>('[data-value=archive]')!.focus();
  key('ArrowLeft'); await settle();
  expect(picked).toEqual(['manage', 'back']);
  expect(document.querySelector('[data-value=manage]')).not.toBeNull();
});

test('on a desktop a row with its own rows opens them beside it on hover, a click or ArrowRight, and only a leaf picks', async () => {
  running = mount(ContextMenu, { target: document.body }); await settle();
  const row = document.body.appendChild(document.createElement('button'));
  const picked: string[] = [];
  const later = [{ id: 'back', label: 'Hide until later', back: true }, { id: 'snooze:hour', label: 'In an hour' }, { id: 'snooze:week', label: 'Next week' }];
  const main = [
    { id: 'rename', label: 'Rename' },
    { id: 'snooze', label: 'Hide until later', submenu: true, items: later },
    { id: 'archive', label: 'Archive' }
  ];
  row.addEventListener('contextmenu', event => contextMenu.open(event, main, id => picked.push(id)));
  row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 60, clientY: 60 }));
  await settle();
  const hover = (id: string) => document.querySelector(`[data-value="${id}"]`)!.dispatchEvent(new MouseEvent('pointerover', { bubbles: true }));
  const rest = () => new Promise(resolve => setTimeout(resolve, CASCADE_DELAY + 30));
  const panel = () => document.querySelector<HTMLElement>('[data-testid=menu-cascade]');
  const values = (node: ParentNode | null) => [...(node?.querySelectorAll<HTMLElement>('[data-value]') ?? [])].map(item => item.dataset['value']);
  const key = (name: string) => window.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true }));

  // Resting on the row opens its rows in a second panel, without its way back, and the menu stays whole.
  hover('snooze'); await rest(); await settle();
  expect(values(panel())).toEqual(['snooze:hour', 'snooze:week']);
  expect(values(document.querySelector('[data-testid=context-menu]'))).toEqual(['rename', 'snooze', 'archive']);
  expect(document.querySelector('[data-value=snooze]')!.getAttribute('aria-expanded')).toBe('true');
  expect(picked).toEqual([]);
  // Crossing into the submenu keeps it; resting on another row of the menu closes it.
  hover('archive'); hover('snooze:hour'); await rest(); await settle();
  expect(panel()).not.toBeNull();
  hover('archive'); await rest(); await settle();
  expect(panel()).toBeNull();
  expect(document.querySelector('[data-value=snooze]')!.hasAttribute('aria-expanded')).toBe(false);
  // A pointer that only passed over the row on its way out of the menu opens nothing.
  hover('snooze');
  document.querySelector('[data-testid=context-menu]')!.dispatchEvent(new MouseEvent('pointerleave'));
  await rest(); await settle();
  expect(panel()).toBeNull();

  // A click opens it too, the keys on its first row; ArrowLeft goes back to the row that opened it.
  document.querySelector<HTMLButtonElement>('[data-value=snooze]')!.click(); await settle();
  expect(document.activeElement?.getAttribute('data-value')).toBe('snooze:hour');
  key('ArrowDown');
  expect(document.activeElement?.getAttribute('data-value')).toBe('snooze:week');
  key('ArrowLeft'); await settle();
  expect([panel(), document.activeElement?.getAttribute('data-value')]).toEqual([null, 'snooze']);
  // ArrowRight opens it from its row, Escape closes the submenu alone, a second Escape the menu.
  key('ArrowRight'); await settle();
  expect(document.activeElement?.getAttribute('data-value')).toBe('snooze:hour');
  key('Escape'); await settle();
  expect([panel(), contextMenu.current !== null]).toEqual([null, true]);
  key('Escape'); await settle();
  expect(contextMenu.current).toBeNull();
  expect(picked).toEqual([]);

  // A press in the submenu is the menu's own: a leaf there picks and closes everything.
  row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 60, clientY: 60 }));
  await settle();
  document.querySelector<HTMLButtonElement>('[data-value=snooze]')!.click(); await settle();
  document.querySelector('[data-value="snooze:week"]')!.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }));
  await settle();
  expect(contextMenu.current).not.toBeNull();
  document.querySelector<HTMLButtonElement>('[data-value="snooze:week"]')!.click(); await settle();
  expect([picked, contextMenu.current, panel()]).toEqual([['snooze:week'], null, null]);
  // The keys go back to what opened the menu, not to the page the submenu left them on.
  expect(document.activeElement).toBe(row);
});

// The long-press sheet drew its first frame at the finger before docking, its own check and inset: one grammar now.
test('a phone long press is the shared sheet from its first frame: docked, its check at the far edge, Delete last, groups titled', async () => {
  const media = window.matchMedia;
  window.matchMedia = ((query: string) => ({ matches: query.includes('max-width'), media: query, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
  try {
    running = mount(ContextMenu, { target: document.body }); await settle();
    const row = document.body.appendChild(document.createElement('div'));
    const items = [
      { id: 'place', label: 'Project and branch', separator: true },
      { id: 'delete', label: 'Delete', danger: true },
      { id: 'pin', label: 'Pin', checked: true, hint: 'P' }
    ];
    row.addEventListener('contextmenu', event => contextMenu.open(event, items, () => {}));
    row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 200, clientY: 300 }));
    flushSync();
    const sheet = document.querySelector<HTMLElement>('[data-testid=context-menu]')!;
    expect(sheet.dataset['mobileSheet']).toBe('true');
    expect([sheet.style.left, sheet.style.bottom]).toEqual(['0px', '0px']);
    await settle();
    expect(Array.from(sheet.children, (one) => one.getAttribute('data-value') ?? one.getAttribute('role'))).toEqual(['presentation', 'pin', 'separator', 'delete']);
    expect(sheet.querySelector('.section')?.textContent).toBe('Project and branch');
    const pin = sheet.querySelector('[data-value=pin]')!;
    expect(pin.lastElementChild?.classList.contains('check')).toBe(true);
    expect(pin.querySelector('.check svg')?.getAttribute('width')).toBe('14');
  } finally {
    window.matchMedia = media;
  }
});
