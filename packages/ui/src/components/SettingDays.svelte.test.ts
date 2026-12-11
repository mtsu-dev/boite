import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import SettingDays from './SettingDays.svelte';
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

test('a retention row saves on Enter or when left, with no Save button, and refuses a value out of range', async () => {
  const store = new Store(), client = new FakeClient({ delayMs: 0 });
  store.attach(client); await store.connect();
  cleanups.push(() => { store.detach(); client.close(); });
  running = mount(SettingDays, { target: document.body, props: { store, key: 'threadDoneRetentionDays', label: 'Delete done threads after', hint: 'Counted from Mark done.', fallback: 3, testid: 'done-retention-days' } });
  await settle();
  const field = document.querySelector<HTMLInputElement>('[data-testid=done-retention-days]')!;
  expect(field.value).toBe('3');
  expect(document.querySelector('button[type=submit]')).toBeNull();

  field.value = '5000';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  // Left on a refused value, the field goes back to the saved number and says what it refused.
  expect(field.value).toBe('3');
  expect(field.getAttribute('aria-invalid')).toBe('true');
  expect(document.querySelector('[role=alert]')?.textContent).toContain('5000 was refused: the field is back on 3.');
  expect(store.settings?.threadDoneRetentionDays ?? 3).toBe(3);

  field.value = '7';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  await settle();
  expect(store.settings?.threadDoneRetentionDays).toBe(7);
  expect(document.querySelector('[data-testid=save-status]')?.getAttribute('data-state')).toBe('saved');

  field.value = '12';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(store.settings?.threadDoneRetentionDays).toBe(12);

  // A negative number after a save: the old Saved mark goes as soon as it is typed, and nothing is saved.
  field.value = '-5';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  expect(document.querySelector('[data-testid=save-status]')).toBeNull();
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(field.value).toBe('12');
  expect(store.settings?.threadDoneRetentionDays).toBe(12);
  expect(document.querySelector('[data-testid=save-status]')).toBeNull();
  expect(document.querySelector('[role=alert]')?.textContent).toContain('-5 was refused');
});

test('letters left in a day field are refused as not a number, even with no input event for them', async () => {
  const store = new Store(), client = new FakeClient({ delayMs: 0 });
  store.attach(client); await store.connect();
  cleanups.push(() => { store.detach(); client.close(); });
  running = mount(SettingDays, { target: document.body, props: { store, key: 'threadDoneRetentionDays', label: 'Delete done threads after', hint: 'Counted from Mark done.', fallback: 3, testid: 'done-retention-days' } });
  await settle();
  const field = document.querySelector<HTMLInputElement>('[data-testid=done-retention-days]')!;
  // A number field holding letters reads as empty, with its validity saying why.
  Object.defineProperty(field, 'validity', { value: { badInput: true }, configurable: true });
  field.value = '';
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(document.querySelector('[role=alert]')?.textContent).toContain('That is not a whole number: the field is back on 3.');
  expect(document.querySelector('[role=alert]')?.textContent).not.toContain('?');
  expect(field.value).toBe('3');
});

test('a save still landing says no Saved beside the error of what was typed since', async () => {
  const store = new Store(), client = new FakeClient({ delayMs: 0 });
  store.attach(client); await store.connect();
  cleanups.push(() => { store.detach(); client.close(); });
  let land!: () => void;
  const original = store.saveSettings.bind(store);
  vi.spyOn(store, 'saveSettings').mockImplementation(async (patch) => { await new Promise<void>((resolve) => { land = resolve; }); return original(patch); });
  running = mount(SettingDays, { target: document.body, props: { store, key: 'threadDoneRetentionDays', label: 'Delete done threads after', hint: 'Counted from Mark done.', fallback: 3, testid: 'done-retention-days' } });
  await settle();
  const field = document.querySelector<HTMLInputElement>('[data-testid=done-retention-days]')!;
  field.value = '0';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  field.value = '-7';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  land();
  await settle();
  expect(document.querySelector('[data-testid=save-status]')).toBeNull();
});
