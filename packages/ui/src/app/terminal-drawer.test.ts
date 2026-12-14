import { expect, vi } from 'vitest';
import { store } from '../lib/store.svelte';
import { query, test, waitFor } from '../test/app';

vi.mock('@tauri-apps/plugin-opener', () => import('../test/opener'));

async function openDrawer(): Promise<string> {
  await waitFor(() => store.openThread !== null);
  const threadId = store.openThread!.id;
  document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'j', ctrlKey: true, bubbles: true, cancelable: true }));
  await waitFor(() => store.terminalLayout(threadId) !== null && document.querySelector('[data-testid=terminal-pane]') !== null);
  return threadId;
}

const click = (node: Element, detail: number) => node.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail }));

test('a double-click on a cross ends one shell, not the next one under it too', async ({ app: _app }) => {
  const threadId = await openDrawer();
  store.newTerminal(threadId);
  store.newTerminal(threadId);
  await waitFor(() => document.querySelectorAll('[data-testid=terminal-tab]').length === 3);
  const closing = vi.spyOn(store, 'closeTerminal');
  const cross = query('[data-testid=terminal-close]');
  click(cross, 1);
  click(cross, 2);
  await waitFor(() => document.querySelectorAll('[data-testid=terminal-tab]').length === 2);
  expect(closing).toHaveBeenCalledTimes(1);
  const tabCross = query('[data-testid=terminal-tab-close]');
  click(tabCross, 1);
  click(tabCross, 2);
  await waitFor(() => store.terminalLayout(threadId)?.tabs.length === 1);
  expect(closing).toHaveBeenCalledTimes(2);
  closing.mockRestore();
});

test('a tab split down keeps each shell a few rows: the drawer grows past its least height while it shows', async ({ app: _app }) => {
  localStorage.setItem('boite:terminal-height', '120');
  const threadId = await openDrawer();
  const height = () => query('[data-testid=terminal-drawer]').style.getPropertyValue('--terminal-height');
  expect(height()).toBe('120px');
  store.splitTerminal(threadId, 'column');
  await waitFor(() => document.querySelectorAll('[data-testid=terminal-pane]').length === 2);
  expect(height()).toBe('168px');
  store.splitTerminal(threadId, 'column');
  await waitFor(() => document.querySelectorAll('[data-testid=terminal-pane]').length === 3);
  expect(height()).toBe('232px');
  // Another tab, alone in it, takes back the height set.
  store.newTerminal(threadId);
  await waitFor(() => document.querySelectorAll('[data-testid=terminal-pane]').length === 1);
  expect(height()).toBe('120px');
  localStorage.removeItem('boite:terminal-height');
});
