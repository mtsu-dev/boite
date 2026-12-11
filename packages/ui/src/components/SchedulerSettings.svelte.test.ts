import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Store } from '../lib/store.svelte';
import SchedulerSettings from './SchedulerSettings.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.innerHTML = '';
  vi.useRealTimers();
});

const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };

test('a minutes value out of range is refused when left: the field goes back to the saved number and nothing waits unsaved', async () => {
  vi.useFakeTimers();
  const store = $state({
    owner: true,
    connection: 'ready',
    settings: { warmProcessMinutes: 5 },
    saveSettings: vi.fn(async (patch: { warmProcessMinutes?: number }) => {
      store.settings = { ...store.settings, ...patch };
      return true;
    }),
  });
  mounted = mount(SchedulerSettings, { target: document.body, props: { store: store as unknown as Store } });
  await settle();
  const field = document.querySelector<HTMLInputElement>('[data-testid=setting-warmProcessMinutes]')!;
  expect(field.value).toBe('5');

  field.value = '-99';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  vi.advanceTimersByTime(1000);
  await settle();
  expect(document.querySelector('[data-testid=save-status]')?.getAttribute('data-state')).toBe('invalid');

  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(field.value).toBe('5');
  expect(document.querySelector('[data-testid=save-status]')).toBeNull();
  expect(document.querySelector('[data-testid=setting-error-warmProcessMinutes]')?.textContent).toContain('-99 was refused: the field is back on 5.');
  expect(store.saveSettings).not.toHaveBeenCalled();

  // The next valid value saves as before and clears the line.
  field.value = '9';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(store.saveSettings).toHaveBeenCalledWith({ warmProcessMinutes: 9 });
  expect(document.querySelector('[data-testid=setting-error-warmProcessMinutes]')).toBeNull();
});

test('letters left in the minutes field are refused as not a number, never named as a question mark', async () => {
  const store = $state({
    owner: true,
    connection: 'ready',
    settings: { warmProcessMinutes: 5 },
    saveSettings: vi.fn(async () => true),
  });
  mounted = mount(SchedulerSettings, { target: document.body, props: { store: store as unknown as Store } });
  await settle();
  const field = document.querySelector<HTMLInputElement>('[data-testid=setting-warmProcessMinutes]')!;
  Object.defineProperty(field, 'validity', { value: { badInput: true }, configurable: true });
  field.value = '';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(field.value).toBe('5');
  expect(document.querySelector('[data-testid=setting-error-warmProcessMinutes]')?.textContent).toContain('That is not a whole number: the field is back on 5.');
  expect(store.saveSettings).not.toHaveBeenCalled();
});
