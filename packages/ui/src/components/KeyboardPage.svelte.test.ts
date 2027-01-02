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
  Reflect.deleteProperty(window, 'requestIdleCallback');
});

const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };

function page(bindings: Keybindings['bindings'], settingsSection: Store['settingsSection'] = { id: 'keys-general', request: 1 }) {
  const store = $state({
    settingsSection,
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

test('the page opens with the groups its window shows and builds the others behind that picture, one by one', async () => {
  const idle: (() => void)[] = [];
  window.requestIdleCallback = run => idle.push(() => run({ timeRemaining: () => 50, didTimeout: false }));
  window.innerHeight = 900;
  const groups = () => document.querySelectorAll('[id^=settings-keys-]').length;
  const store = page({}, null);
  flushSync();
  expect(groups()).toBe(2);
  await vi.waitFor(() => expect(idle).toHaveLength(1));
  idle.shift()!();
  flushSync();
  expect(groups()).toBe(3);
  // A link to a card finds it, however far down it stands.
  store.settingsSection = { id: 'keybinding-file', request: 1 };
  flushSync();
  expect(groups()).toBe(6);
  expect(document.getElementById('settings-keybinding-file')).not.toBeNull();
});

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

test('the keyboard follows Reset all to its question and back, and stays on the page once all is reset', async () => {
  const store = page({ pin: 'mod+shift+p' });
  await settle();
  const button = (testid: string) => document.querySelector<HTMLButtonElement>(`[data-testid=${testid}]`)!;
  const ask = async () => {
    button('keybindings-reset-all').focus();
    button('keybindings-reset-all').click();
    await settle();
    expect(document.activeElement).toBe(button('keybindings-reset-cancel'));
  };
  await ask();
  button('keybindings-reset-cancel').click();
  await settle();
  expect(document.activeElement).toBe(button('keybindings-reset-all'));
  await ask();
  press({ key: 'Escape' });
  await settle();
  expect(document.activeElement).toBe(button('keybindings-reset-all'));
  await ask();
  store.resetKeybindings.mockImplementationOnce(async () => { store.keybindings = { ...store.keybindings, bindings: {} }; return null; });
  button('keybindings-reset-all-confirm').focus();
  button('keybindings-reset-all-confirm').click();
  await settle();
  expect(button('keybindings-reset-all')).toBeNull();
  expect(document.activeElement).toBe(button('keyboard-page'));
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

test('Enter or Space on a focused chord starts the recorder with no error, the held key never its first press', async () => {
  const store = page({});
  await settle();
  for (const key of ['Enter', ' ']) {
    const chord = row('new-thread').querySelector<HTMLButtonElement>('[data-testid=keybinding-edit]')!;
    chord.focus();
    const down = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
    chord.dispatchEvent(down);
    await settle();
    expect(down.defaultPrevented).toBe(true);
    expect(row('new-thread').querySelector('[data-testid=keybinding-capture]')).not.toBeNull();
    press({ key, repeat: true });
    await settle();
    expect(row('new-thread').textContent).not.toContain('is typing');
    expect(row('new-thread').querySelector('[data-testid=keybinding-capture]')).not.toBeNull();
    press({ key: 'Escape' });
    await settle();
  }
  expect(store.setKeybinding).not.toHaveBeenCalled();
});

test('keys set back to the defaults take the command out of the file, so it no longer reads changed', async () => {
  const store = page({ 'new-thread': 'mod+shift+n', palette: ['mod+k', 'mod+alt+p'] });
  await settle();
  row('new-thread').querySelector<HTMLButtonElement>('[data-testid=keybinding-edit]')!.click();
  await settle();
  press({ key: 'n', ctrlKey: true });
  await settle();
  expect(store.setKeybinding).toHaveBeenLastCalledWith('new-thread', 'default');
  row('palette').querySelectorAll<HTMLButtonElement>('[data-testid=keybinding-clear]')[1]!.click();
  await settle();
  expect(store.setKeybinding).toHaveBeenLastCalledWith('palette', 'default');
});

test('a row message lasts until the next action: Escape drops a refusal, a reset drops the cancelled note', async () => {
  page({ 'new-thread': 'mod+shift+n' });
  await settle();
  row('new-thread').querySelector<HTMLButtonElement>('[data-testid=keybinding-edit]')!.click();
  await settle();
  press({ key: 'q', ctrlKey: true });
  await settle();
  expect(row('new-thread').textContent).toContain('quits the desktop app');
  press({ key: 'Escape' });
  await settle();
  expect(row('new-thread').textContent).not.toContain('quits the desktop app');
  expect(row('new-thread').textContent).toContain('Recording cancelled.');
  row('new-thread').querySelector<HTMLButtonElement>('[data-testid=keybinding-reset]')!.click();
  await settle();
  expect(row('new-thread').textContent).not.toContain('Recording cancelled.');
});

test('every line of a command keeps one column for its buttons, the add and reset on the first', async () => {
  page({ 'new-thread': ['mod+n', 'mod+alt+1', 'mod+alt+2'] });
  await settle();
  const lines = [...row('new-thread').querySelectorAll('[data-testid=keybinding-slot]')];
  expect(lines).toHaveLength(3);
  expect(lines.map(line => line.lastElementChild?.className.includes('tools'))).toEqual([true, true, true]);
  expect(lines[0]!.querySelector('[data-testid=keybinding-add]')).not.toBeNull();
  expect(lines[0]!.querySelector('[data-testid=keybinding-reset]')).not.toBeNull();
  expect(row('new-thread').querySelectorAll('[data-testid=keybinding-add]')).toHaveLength(1);
});

test('Reset all comes and goes on the filter\'s line, so the rows never move under the pointer', async () => {
  const store = page({});
  await settle();
  const top = () => document.querySelector('[data-testid=keyboard-page]')!.firstElementChild;
  const bar = top();
  expect(bar?.contains(document.querySelector('[data-testid=keybindings-filter]'))).toBe(true);
  store.keybindings = { ...store.keybindings, bindings: { pin: 'mod+shift+p' } };
  await settle();
  expect(top()).toBe(bar);
  expect(bar?.contains(document.querySelector('[data-testid=keybindings-reset-all]'))).toBe(true);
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

test('the keyboard stays on the row: in the recorder while it listens, back on the shortcut once it is cancelled or saved', async () => {
  const store = page({});
  await settle();
  const chord = () => row('new-thread').querySelector<HTMLButtonElement>('[data-testid=keybinding-edit]')!;
  const record = async () => {
    chord().focus();
    chord().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    await settle();
    expect(document.activeElement).toBe(row('new-thread').querySelector('[data-testid=keybinding-capture]'));
  };
  await record();
  press({ key: 'Escape' });
  await settle();
  expect(document.activeElement).toBe(chord());
  // The save holds every button for a moment: the keyboard comes back once it is over.
  let saved = (_: null) => {};
  store.setKeybinding.mockImplementationOnce(() => new Promise(resolve => { saved = resolve; }));
  await record();
  press({ key: 'r', ctrlKey: true, altKey: true });
  await settle();
  expect(chord().disabled).toBe(true);
  saved(null);
  await settle();
  expect(document.activeElement).toBe(chord());
  // A press on the row's own words focuses the page around them: it still listens, and Escape gives the row its keyboard back.
  await record();
  document.querySelector<HTMLElement>('[data-testid=keyboard-page]')!.focus();
  await settle();
  expect(row('new-thread').querySelector('[data-testid=keybinding-capture]')).not.toBeNull();
  press({ key: 'Escape' });
  await settle();
  expect(document.activeElement).toBe(chord());
  // A press elsewhere ends the recording and takes the keyboard there.
  await record();
  document.querySelector<HTMLInputElement>('[data-testid=keybindings-filter]')!.focus();
  await settle();
  expect(document.activeElement).toBe(document.querySelector('[data-testid=keybindings-filter]'));
});

test('a cancelled recording is announced by a status that was already on the page', async () => {
  page({});
  await settle();
  const status = document.querySelector('[data-testid=keybinding-said]');
  expect(status?.getAttribute('role')).toBe('status');
  expect(status?.textContent).toBe('');
  row('pin').querySelector<HTMLButtonElement>('[data-testid=keybinding-edit]')!.click();
  await settle();
  press({ key: 'Escape' });
  await settle();
  expect(document.querySelector('[data-testid=keybinding-said]')).toBe(status);
  expect(status?.textContent).toBe('Recording cancelled. The shortcut did not change.');
  // Its Cancel button and another window say the same, and give the keyboard back.
  for (const leave of [
    () => document.querySelector<HTMLButtonElement>('[data-recording] button.quiet')!.click(),
    () => window.dispatchEvent(new Event('blur'))
  ]) {
    row('rename').querySelector<HTMLButtonElement>('[data-testid=keybinding-edit]')!.click();
    await settle();
    expect(status?.textContent).toBe('');
    leave();
    await settle();
    expect(row('rename').textContent).toContain('Recording cancelled.');
    expect(status?.textContent).toBe('Recording cancelled. The shortcut did not change.');
    expect(document.activeElement).toBe(row('rename').querySelector('[data-testid=keybinding-edit]'));
  }
});
