import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import TranscriptStorage from './TranscriptStorage.svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';

let running: Record<string, unknown> | null = null;
const cleanups: (() => void)[] = [];
afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  for (const cleanup of cleanups.splice(0)) cleanup();
  document.body.innerHTML = '';
});
async function settle() { for (let i = 0; i < 6; i++) { flushSync(); await tick(); await new Promise(done => setTimeout(done, 0)); } }

test('the sessions no conversation uses are compacted by themselves only once their switch is on, whatever the mode', async () => {
  const store = new Store(), client = new FakeClient({ delayMs: 0 });
  store.attach(client); await store.connect();
  cleanups.push(() => { store.detach(); client.close(); });
  running = mount(TranscriptStorage, { target: document.body, props: { store } });
  await settle();
  const automatic = () => document.querySelector<HTMLInputElement>('[data-testid=transcript-unlinked-auto]');
  const apply = async (mode: string) => {
    document.querySelector<HTMLButtonElement>(`[data-testid=transcript-mode-${mode}]`)!.click();
    await settle();
    document.querySelector<HTMLButtonElement>('[data-testid=transcript-apply]')!.click();
    await settle();
  };
  expect(automatic(), 'nothing runs before a mode is applied').toBeNull();
  await apply('classic');
  expect(automatic()!.checked).toBe(false);
  const frees = () => document.querySelector('.always-unlinked')!.textContent!.includes('Today it would free about');
  expect(frees(), 'the size is said before it is on').toBe(true);
  automatic()!.click();
  await settle();
  expect(store.settings?.transcriptStorage).toEqual({ mode: 'classic', unlinked: true });
  expect(frees()).toBe(false);
  await apply('storage');
  expect(store.settings?.transcriptStorage).toEqual({ mode: 'storage', unlinked: true });
  automatic()!.click();
  await settle();
  expect(store.settings?.transcriptStorage).toEqual({ mode: 'storage' });
});

test('a custom delay out of range or in letters is refused with the range, never clamped or read as never', async () => {
  const store = new Store(), client = new FakeClient({ delayMs: 0 });
  store.attach(client); await store.connect();
  cleanups.push(() => { store.detach(); client.close(); });
  running = mount(TranscriptStorage, { target: document.body, props: { store } });
  await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=transcript-mode-custom]')!.click();
  await settle();
  const field = document.querySelector<HTMLInputElement>('[data-testid=transcript-custom-imagesEraseDays]')!;
  const before = field.value;
  field.value = '999999';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  expect(document.querySelector('[data-testid=transcript-days-error]')?.textContent).toBe('Enter a whole number between 0 and 3650 days.');
  expect(document.querySelector<HTMLButtonElement>('[data-testid=transcript-apply]')!.disabled).toBe(true);
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(field.value).toBe(before);
  expect(document.querySelector('[data-testid=transcript-days-error]')?.textContent).toContain('999999 was refused');

  Object.defineProperty(field, 'validity', { value: { badInput: true }, configurable: true });
  field.value = '';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(document.querySelector('[data-testid=transcript-days-error]')?.textContent).toContain('That is not a whole number');
  expect(field.value).toBe(before);
});
