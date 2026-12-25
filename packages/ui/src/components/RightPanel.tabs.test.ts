/*
 * The strip names the showing panel and carries its close; the other tabs stay
 * glyphs. The control at the end hides the whole panel, and the left handle's
 * double click swaps the default width and the stored one. A wider window
 * gives the chat the room, not the panel.
 */
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { PANEL_DEFAULT, PANEL_WIDTH_KEY, rightPanel } from '../lib/right-panel.svelte';
import { Store } from '../lib/store.svelte';
import { work } from '../lib/work-prefs.svelte';
import RightPanel from './RightPanel.svelte';

let app: ReturnType<typeof mount> | undefined, store: Store, client: FakeClient;
const settle = async () => { for (let i = 0; i < 30; i++) { await Promise.resolve(); flushSync(); } };
const query = <T extends Element = HTMLElement>(selector: string) => document.querySelector<T>(selector);
const tabs = () => Array.from(document.querySelectorAll<HTMLElement>('[data-testid=panel-tab]'));
const width = () => query('[data-testid=right-panel]')!.style.getPropertyValue('--panel-width');
const viewport = (value: number) => {
  window.innerWidth = value;
  window.dispatchEvent(new Event('resize'));
  flushSync();
};

async function open(): Promise<void> {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  store.panel.closeAll();
}

const mountPanel = () => {
  app = mount(RightPanel, { target: document.body, props: { store, panel: store.panel, attach: () => ({ destroy() {} }), onexit() {} } });
};

beforeEach(() => { localStorage.clear(); rightPanel.load(); work.load(); viewport(1360); });
afterEach(async () => {
  if (app) await unmount(app); app = undefined;
  store?.detach(); client?.close(); document.body.innerHTML = '';
  localStorage.clear(); rightPanel.load(); viewport(1024);
});

test('a panel opened from the empty panel takes the keyboard, which its card had', async () => {
  await open();
  mountPanel();
  await settle();
  const card = query<HTMLButtonElement>('[data-testid=launch-files]')!;
  card.focus(); card.click(); await settle();
  expect(document.activeElement).toBe(tabs()[0]);
});

test('a file opened from the tree takes the keyboard, which its row had', async () => {
  await open();
  store.panel.openFiles();
  mountPanel();
  await vi.waitFor(() => { flushSync(); expect(query('[data-testid=files-row][data-kind=file]')).not.toBeNull(); });
  const row = query('[data-testid=files-row][data-kind=file]')!;
  row.focus(); row.click(); await settle();
  expect(row.isConnected).toBe(false);
  expect(document.activeElement).toBe(tabs().find(tab => tab.getAttribute('aria-selected') === 'true'));
});

test('the showing tab reads its name and carries the only tab close; the others are glyphs a middle click still closes', async () => {
  await open();
  store.panel.openChanges();
  store.panel.openFiles();
  store.panel.openTasks();
  mountPanel();
  await settle();
  const [changes, files, tasks] = tabs();
  expect(tasks!.classList.contains('active')).toBe(true);
  // The name shows on the active tab, not only to a screen reader.
  const name = tasks!.querySelector<HTMLElement>('.name')!;
  expect(name.textContent).toBe('Goal and todos');
  expect(name.classList.contains('sr-only')).toBe(false);
  expect(changes!.querySelector('.name')!.classList.contains('sr-only')).toBe(true);
  expect(changes!.title).toBe('Changes');
  // One tab close, on the active tab.
  expect(document.querySelectorAll('[data-testid=panel-tab-close]')).toHaveLength(1);
  expect(tasks!.querySelector('[data-testid=panel-tab-close]')?.getAttribute('aria-label')).toBe('Close Goal and todos');
  // Picking another tab moves the name and the close with it.
  files!.click(); await settle();
  expect(files!.querySelector('.name')!.classList.contains('sr-only')).toBe(false);
  expect(files!.querySelector('[data-testid=panel-tab-close]')).not.toBeNull();
  expect(tasks!.querySelector('[data-testid=panel-tab-close]')).toBeNull();
  // The keyboard reaches the close from the active tab.
  files!.querySelector<HTMLButtonElement>('[data-testid=panel-tab-close]')!.click(); await settle();
  expect(store.panel.surfaces.map((surface) => surface.kind)).toEqual(['changes', 'tasks']);
  // A middle click on a glyph tab closes it.
  tabs().find((tab) => tab.dataset.kind === 'tasks')!.click(); await settle();
  const glyph = tabs().find((tab) => tab.dataset.kind === 'changes')!;
  expect(glyph.classList.contains('active')).toBe(false);
  glyph.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 1 })); await settle();
  expect(store.panel.surfaces.map((surface) => surface.kind)).toEqual(['tasks']);
});

test('the last control hides the panel and says so with a panel glyph, not a cross', async () => {
  await open();
  store.panel.openChanges();
  store.panel.openFiles();
  mountPanel();
  await settle();
  const hide = query<HTMLButtonElement>('[data-testid=panel-close]')!;
  expect(hide.getAttribute('aria-label')).toBe('Hide the panel');
  expect(hide.title).toBe('Hide the panel');
  expect(hide.querySelector('svg')?.getAttribute('class')).toContain('panel-right-close');
  hide.click(); await settle();
  // Hidden, not closed: the tabs wait for the next open.
  expect(store.panelOpen).toBe(false);
  expect(store.panel.surfaces).toHaveLength(2);
});

test('a wider window widens the chat; the handle\'s double click gives the default width, then the stored one back', async () => {
  rightPanel.width = 740; rightPanel.saveWidth();
  await open();
  store.panel.openFiles();
  viewport(1160);
  mountPanel();
  await settle();
  const at1160 = Number.parseInt(width(), 10);
  expect(at1160).toBeLessThan(740);
  viewport(1360);
  await settle();
  // The panel keeps the width it showed; the 740 asked for stays stored.
  expect(width()).toBe(`${at1160}px`);
  expect(localStorage.getItem(PANEL_WIDTH_KEY)).toBe('740');
  const handle = query('[data-testid=panel-resize]')!;
  expect(handle.getAttribute('aria-valuenow')).toBe(String(at1160));
  // No popup: the double click itself switches, the default first, then the stored width.
  handle.dispatchEvent(new MouseEvent('dblclick', { bubbles: true })); await settle();
  expect(width()).toBe(`${PANEL_DEFAULT}px`);
  expect(document.querySelector('[role=menu], [role=dialog]')).toBeNull();
  handle.dispatchEvent(new MouseEvent('dblclick', { bubbles: true })); await settle();
  expect(Number.parseInt(width(), 10)).toBeGreaterThan(PANEL_DEFAULT);
  expect(rightPanel.width).toBe(740);
  // A narrower window still narrows the panel.
  viewport(1160); await settle();
  expect(width()).toBe(`${at1160}px`);
  // The arrow keys step from the width shown, not from the stored one.
  viewport(1360); await settle();
  handle.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true })); await settle();
  expect(width()).toBe(`${at1160 + 16}px`);
});
