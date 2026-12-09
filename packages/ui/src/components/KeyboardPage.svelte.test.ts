import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Keybindings } from '@boite/contracts';
import { resolveBindings } from '../lib/keybindings';
import type { Store } from '../lib/store.svelte';
import KeyboardPage from './KeyboardPage.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.innerHTML = '';
});

const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };

function page(bindings: Keybindings['bindings']) {
  const store = $state({
    keybindings: { path: '/data/keybindings.json', bindings, errors: [] } as Keybindings,
    get bindings() { return resolveBindings(this.keybindings.bindings, false); },
    pickerAvailable: false,
    setKeybinding: vi.fn(async () => null),
    resetKeybindings: vi.fn(async () => null),
    copy: vi.fn(),
    kept: () => false,
  });
  mounted = mount(KeyboardPage, { target: document.body, props: { store: store as unknown as Store } });
  return store;
}

const row = (id: string) => document.querySelector<HTMLElement>(`[data-testid=keybinding-row][data-command="${id}"]`)!;
const press = (init: KeyboardEventInit) => window.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));

test('the recorder refuses the quit and zoom keys and saves nothing', async () => {
  const store = page({});
  await settle();
  row('new-thread').querySelector<HTMLButtonElement>('[data-testid=keybinding-edit]')!.click();
  await settle();
  press({ key: 'q', ctrlKey: true });
  await settle();
  expect(row('new-thread').textContent).toContain('quits the desktop app');
  row('new-thread').querySelector<HTMLButtonElement>('[data-testid=keybinding-edit]')?.click();
  await settle();
  press({ key: '0', ctrlKey: true });
  await settle();
  expect(row('new-thread').textContent).toContain('sizes the interface');
  expect(store.setKeybinding).not.toHaveBeenCalled();
});

test('Escape while recording says the shortcut did not change', async () => {
  const store = page({});
  await settle();
  row('pin').querySelector<HTMLButtonElement>('[data-testid=keybinding-edit]')!.click();
  await settle();
  press({ key: 'Escape' });
  await settle();
  expect(row('pin').querySelector('[data-testid=keybinding-capture]')).toBeNull();
  expect(row('pin').textContent).toContain('Recording cancelled. The shortcut did not change.');
  expect(store.setKeybinding).not.toHaveBeenCalled();
});

test('Reset all asks first and resets only once confirmed', async () => {
  const store = page({ pin: 'mod+shift+p', rename: 'mod+alt+r' });
  await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=keybindings-reset-all]')!.click();
  await settle();
  expect(store.resetKeybindings).not.toHaveBeenCalled();
  expect(document.querySelector('[data-testid=keybindings-reset-confirm]')?.textContent).toContain('Put all 2 changed shortcuts back on their defaults?');
  document.querySelector<HTMLButtonElement>('[data-testid=keybindings-reset-all-confirm]')!.click();
  await settle();
  expect(store.resetKeybindings).toHaveBeenCalledTimes(1);
});

test('two file entries on the same keys show one of them under Refused', async () => {
  page({ palette: 'mod+p', sidebar: 'mod+p' });
  await settle();
  const refused = [...document.querySelectorAll('[data-testid=keybinding-error]')].map(line => line.textContent);
  expect(refused).toEqual(['Ctrl+P for "Toggle the sidebar": "Open the command palette" already runs on these keys. "Toggle the sidebar" keeps its default.']);
  expect(row('sidebar').querySelector('[data-testid=keybinding-key]')?.textContent?.replace(/\s+/g, '')).toBe('Ctrl+S');
});
