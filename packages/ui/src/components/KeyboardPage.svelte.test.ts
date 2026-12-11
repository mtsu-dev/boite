import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Keybindings } from '@boite/contracts';
import { resolveBindings } from '../lib/keybindings';
import type { Store } from '../lib/store.svelte';
import KeyboardPage from './KeyboardPage.svelte';
import { setLocaleSetting } from '../lib/i18n.svelte';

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

const pick = async (scope: HTMLElement, index: number, where: string) => {
  scope.querySelectorAll<HTMLButtonElement>('[data-testid=keybinding-when]')[index]!.click();
  await settle();
  document.querySelector<HTMLButtonElement>(`[data-testid=keybinding-when-${where}]`)!.click();
  await settle();
};

test('a command takes another key beside its first, and gives one up without the other', async () => {
  const store = page({});
  await settle();
  row('palette').querySelector<HTMLButtonElement>('[data-testid=keybinding-add]')!.click();
  await settle();
  expect(row('palette').querySelectorAll('[data-testid=keybinding-key]')).toHaveLength(1);
  expect(row('palette').querySelector('[data-testid=keybinding-capture]')).not.toBeNull();
  press({ key: 'p', ctrlKey: true, altKey: true });
  await settle();
  expect(store.setKeybinding).toHaveBeenLastCalledWith('palette', ['mod+k', 'mod+alt+p']);

  store.keybindings = { ...store.keybindings, bindings: { palette: ['mod+k', 'mod+alt+p'] } };
  await settle();
  const caps = [...row('palette').querySelectorAll('[data-testid=keybinding-key]')].map(key => key.textContent?.replace(/\s+/g, ''));
  expect(caps).toEqual(['Ctrl+K', 'Ctrl+Alt+P']);
  row('palette').querySelectorAll<HTMLButtonElement>('[data-testid=keybinding-clear]')[0]!.click();
  await settle();
  expect(store.setKeybinding).toHaveBeenLastCalledWith('palette', 'mod+alt+p');
});

test('a key is limited to a terminal or to outside one, and a terminal command offers no such choice', async () => {
  const store = page({ palette: ['mod+k', 'mod+alt+p'], 'zoom-wheel': 'mod+wheel' });
  await settle();
  expect(row('terminal-new').querySelector('[data-testid=keybinding-when]')).toBeNull();
  expect(row('zoom-wheel').querySelector('[data-testid=keybinding-add]')).toBeNull();
  expect(row('palette').querySelectorAll('[data-testid=keybinding-when]')[1]?.textContent).toContain('Everywhere');
  await pick(row('palette'), 1, 'terminal');
  expect(store.setKeybinding).toHaveBeenLastCalledWith('palette', ['mod+k', { key: 'mod+alt+p', when: 'terminal' }]);
  store.keybindings = { ...store.keybindings, bindings: { palette: ['mod+k', { key: 'mod+alt+p', when: 'terminal' }] } };
  await settle();
  expect(row('palette').querySelectorAll('[data-testid=keybinding-when]')[1]?.textContent).toContain('In a terminal');
  await pick(row('palette'), 0, 'outside-terminal');
  expect(store.setKeybinding).toHaveBeenLastCalledWith('palette', [{ key: 'mod+k', when: 'outside-terminal' }, { key: 'mod+alt+p', when: 'terminal' }]);
});

test('a key moved into a terminal that meets a terminal key there asks first, and the other gives up only that key', async () => {
  const store = page({ pin: [{ key: 'mod+d', when: 'outside-terminal' }] });
  await settle();
  // Outside a terminal Ctrl+D is free: the terminal's split holds it only there.
  expect(store.bindings.pin.refused).toBeUndefined();
  await pick(row('pin'), 0, 'terminal');
  expect(store.setKeybinding).not.toHaveBeenCalled();
  expect(row('pin').querySelector('[data-testid=keybinding-conflict]')?.textContent).toContain('Ctrl+D already runs "Split the terminal right"');
  row('pin').querySelector<HTMLButtonElement>('[data-testid=keybinding-replace]')!.click();
  await settle();
  expect(store.setKeybinding.mock.calls).toEqual([['terminal-split', null], ['pin', [{ key: 'mod+d', when: 'terminal' }]]]);
});

test('Escape cancels a waiting Move it here question and the Reset all confirmation', async () => {
  const store = page({ pin: 'mod+shift+p' });
  await settle();
  row('rename').querySelector<HTMLButtonElement>('[data-testid=keybinding-edit]')!.click();
  await settle();
  press({ key: 'k', ctrlKey: true });
  await settle();
  expect(row('rename').querySelector('[data-testid=keybinding-conflict]')).not.toBeNull();
  press({ key: 'Escape' });
  await settle();
  expect(row('rename').querySelector('[data-testid=keybinding-conflict]')).toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=keybindings-reset-all]')!.click();
  await settle();
  expect(document.querySelector('[data-testid=keybindings-reset-confirm]')).not.toBeNull();
  press({ key: 'Escape' });
  await settle();
  expect(document.querySelector('[data-testid=keybindings-reset-confirm]')).toBeNull();
  expect(store.setKeybinding).not.toHaveBeenCalled();
  expect(store.resetKeybindings).not.toHaveBeenCalled();
});

test('a key the command already has is said in the app\'s words and never sent', async () => {
  const store = page({ palette: ['mod+k', 'mod+alt+p'] });
  await settle();
  row('palette').querySelector<HTMLButtonElement>('[data-testid=keybinding-add]')!.click();
  await settle();
  press({ key: 'k', ctrlKey: true });
  await settle();
  expect(row('palette').textContent).toContain('This command already has Ctrl+K.');
  expect(store.setKeybinding).not.toHaveBeenCalled();
});

test('the command filter ignores accents, as the Settings search does', async () => {
  await setLocaleSetting('fr');
  try {
    page({});
    await settle();
    const filter = document.querySelector<HTMLInputElement>('[data-testid=keybindings-filter]')!;
    filter.value = 'reglages'; filter.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
    expect(document.body.textContent).toContain('Ouvrir les réglages');
  } finally { await setLocaleSetting('system'); }
});
