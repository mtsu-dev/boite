import { expect, onTestFinished } from 'vitest';
import { store } from '../lib/store.svelte';
import { query, test, waitFor } from '../test/app';

const dialog = '[data-testid=snooze-dialog]';
const trigger = '[data-testid=thread-menu-trigger]';
const row = (value: string) => `[data-testid=thread-menu-trigger-menu] [data-value="${value}"]`;

function mockDialogMethods(): () => void {
  const prototype = HTMLDialogElement.prototype;
  const original = Object.getOwnPropertyDescriptors(prototype);
  Object.defineProperties(prototype, {
    showModal: { configurable: true, value: function (this: HTMLDialogElement) { this.open = true; } },
    close: { configurable: true, value: function (this: HTMLDialogElement) { this.open = false; } },
  });
  return () => {
    for (const method of ['showModal', 'close'] as const) {
      const descriptor = original[method];
      if (descriptor) Object.defineProperty(prototype, method, descriptor);
      else Reflect.deleteProperty(prototype, method);
    }
  };
}

/** A `datetime-local` value, in this device's time. */
function local(at: Date): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}T${pad(at.getHours())}:${pad(at.getMinutes())}`;
}

function type(value: string): void {
  const input = query<HTMLInputElement>(`${dialog} [data-testid=snooze-at]`);
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
}

test('Pick a date and time hides the open thread until the time typed, and refuses a time gone', async ({ app: _app }) => {
  onTestFinished(mockDialogMethods());
  await store.open('t-trace');
  const menu = query<HTMLButtonElement>(trigger);
  menu.focus();
  menu.click();
  await waitFor(() => !!document.querySelector(row('snooze')));
  query<HTMLButtonElement>(row('snooze')).click();
  // On a desktop the choices open beside the row.
  const custom = '[data-testid=menu-cascade] [data-value="snooze:custom"]';
  await waitFor(() => !!document.querySelector(custom));
  query<HTMLButtonElement>(custom).click();
  await waitFor(() => document.querySelector<HTMLDialogElement>(dialog)?.open === true);
  const hide = query<HTMLButtonElement>(`${dialog} [data-testid=snooze-hide]`);
  // It starts on tomorrow morning, said in words under the field.
  expect(hide.disabled).toBe(false);
  expect(query(`${dialog} [data-testid=snooze-when]`).textContent).toMatch(/^Back tomorrow at /);

  type(local(new Date(Date.now() - 3_600_000)));
  await waitFor(() => hide.disabled);
  expect(query(`${dialog} [data-testid=snooze-when]`).textContent).toBe('Pick a time in the future, within a year.');

  const at = new Date(Date.now() + 2 * 86_400_000);
  at.setHours(14, 30, 0, 0);
  type(local(at));
  await waitFor(() => !hide.disabled);
  hide.click();
  await waitFor(() => !document.querySelector(dialog) && store.openThread?.snoozedUntil === at.getTime());
  expect(store.threads.find(thread => thread.id === 't-trace')?.snoozedUntil).toBe(at.getTime());
  expect(document.activeElement).toBe(menu);
  // Show now, on the same menu, lists it again.
  menu.click();
  await waitFor(() => !!document.querySelector(row('unsnooze')));
  query<HTMLButtonElement>(row('unsnooze')).click();
  await waitFor(() => store.openThread?.snoozedUntil === null);
});
