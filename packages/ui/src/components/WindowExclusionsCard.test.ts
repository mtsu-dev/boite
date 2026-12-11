import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { fill, strings } from '../lib/strings';
import WindowExclusionsCard from './WindowExclusionsCard.svelte';

let component: ReturnType<typeof mount> | undefined;
const opened: Store[] = [];
afterEach(async () => {
  if (component) await unmount(component);
  component = undefined;
  for (const store of opened.splice(0)) { store.client?.close(); store.detach(); }
  document.body.innerHTML = '';
});

const one = <T extends HTMLElement>(testid: string) => document.querySelector<T>(`[data-testid="${testid}"]`);
const rows = () => [...document.querySelectorAll('[data-testid="window-exclusion"] .name')].map((row) => row.textContent);

async function add(value: string) {
  const input = one<HTMLInputElement>('window-exclusion-input')!;
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  one<HTMLButtonElement>('window-exclusion-add')!.click();
  for (let index = 0; index < 20; index += 1) { await Promise.resolve(); flushSync(); }
}

test('an entry it cannot add says why under the field and keeps it: already listed, or too long', async () => {
  const store = new Store();
  store.attach(new FakeClient({ delayMs: 0, principal: 'owner' }));
  await store.connect();
  opened.push(store);
  component = mount(WindowExclusionsCard, { target: document.body, props: { store } });
  await vi.waitFor(() => { flushSync(); expect(one<HTMLInputElement>('window-exclusion-input')!.disabled).toBe(false); });

  await add('C:\\Games\\test.exe');
  await add('Test setup.ps1');
  await vi.waitFor(() => { flushSync(); expect(rows()).toEqual(['C:\\Games\\test.exe', 'Test setup.ps1']); });
  expect(one('window-exclusion-refusal')).toBeNull();
  // The remove button's hover tip stays one word: a long path in it ran across the window. Its full name is the row's and the label's.
  const remove = one<HTMLButtonElement>('window-exclusion-remove')!;
  expect([remove.title, remove.getAttribute('aria-label')]).toEqual([strings.windows.settings.remove, fill(strings.windows.settings.removeExclusion, { name: 'C:\\Games\\test.exe' })]);

  await add('c:\\games\\TEST.exe');
  expect(one('window-exclusion-refusal')!.textContent).toBe(fill(strings.windows.settings.exclusionListed, { name: 'C:\\Games\\test.exe' }));
  expect(one<HTMLInputElement>('window-exclusion-input')!.value).toBe('c:\\games\\TEST.exe');
  expect(one('window-exclusion-input')!.getAttribute('aria-invalid')).toBe('true');

  await add(`C:\\${'a'.repeat(390)}.exe`);
  expect(one('window-exclusion-refusal')!.textContent).toBe(fill(strings.windows.settings.exclusionLong, { count: '300' }));
  expect(rows()).toHaveLength(2);

  one<HTMLInputElement>('window-exclusion-input')!.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  expect(one('window-exclusion-refusal')).toBeNull();
});

test('the field\'s example is a program of the machine\'s own system', async () => {
  const store = new Store();
  store.attach(new FakeClient({ delayMs: 0, principal: 'owner' }));
  await store.connect();
  opened.push(store);
  component = mount(WindowExclusionsCard, { target: document.body, props: { store } });
  flushSync();
  const placeholder = one<HTMLInputElement>('window-exclusion-input')!.placeholder;
  expect(placeholder).toBe(strings.windows.settings.placeholder[store.core?.os ?? 'windows']);
  expect(typeof placeholder).toBe('string');
});
