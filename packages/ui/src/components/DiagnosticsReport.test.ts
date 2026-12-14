import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import DiagnosticsReport from './DiagnosticsReport.svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { fill, strings } from '../lib/strings';

let view: ReturnType<typeof mount> | undefined;
let store: Store | undefined;
afterEach(() => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  store?.client?.close(); store?.detach(); store = undefined;
  document.body.innerHTML = '';
});
const one = <T extends HTMLElement>(testid: string) => document.querySelector<T>(`[data-testid="${testid}"]`);
function type(testid: string, value: string) {
  const field = one<HTMLInputElement>(testid)!;
  field.value = value;
  field.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
}

async function dialog() {
  store = new Store();
  store.attach(new FakeClient({ delayMs: 0 })); await store.connect();
  const onclose = vi.fn();
  view = mount(DiagnosticsReport, { target: document.body, props: { store, onclose } });
  flushSync();
  return onclose;
}

test('a title too short says what it needs under the field, and the count shows near the cap', async () => {
  await dialog();
  type('diagnostics-issue-description', 'It froze after a turn.');
  type('diagnostics-issue-title', 'Bug');
  expect(one<HTMLButtonElement>('diagnostics-issue-preview-button')!.disabled).toBe(true);
  expect(one('diagnostics-issue-title-note')!.textContent).toBe(fill(strings.diagnostics.titleShort, { min: '4' }));
  expect(one('diagnostics-issue-title')!.getAttribute('aria-describedby')).toBe(one('diagnostics-issue-title-note')!.id);
  type('diagnostics-issue-title', 'Bugs');
  expect(one('diagnostics-issue-title-note')).toBeNull();
  expect(one<HTMLButtonElement>('diagnostics-issue-preview-button')!.disabled).toBe(false);
  type('diagnostics-issue-title', 'x'.repeat(179));
  expect(one('diagnostics-issue-title-note')).toBeNull();
  type('diagnostics-issue-title', 'x'.repeat(180));
  expect(one('diagnostics-issue-title-note')!.textContent).toBe('180/200');
  type('diagnostics-issue-title', 'x'.repeat(200));
  expect(one('diagnostics-issue-title-note')!.textContent).toBe('200/200');
  expect(one<HTMLButtonElement>('diagnostics-issue-preview-button')!.disabled).toBe(false);
});

test('a good title with nothing in What happened says what Preview waits for', async () => {
  await dialog();
  type('diagnostics-issue-description', '');
  type('diagnostics-issue-title', 'Window froze');
  expect(one<HTMLButtonElement>('diagnostics-issue-preview-button')!.disabled).toBe(true);
  expect(one('diagnostics-issue-description-note')!.textContent).toBe(strings.diagnostics.descriptionNeeded);
  type('diagnostics-issue-description', 'x');
  expect(one('diagnostics-issue-description-note')).toBeNull();
});

test('the keyboard stays in the dialog: Shift+Tab from outside lands inside, and Escape closes it from anywhere', async () => {
  const onclose = await dialog();
  const behind = document.createElement('input');
  behind.type = 'checkbox';
  document.body.prepend(behind);
  behind.focus();
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true }));
  expect(one('diagnostics-report-dialog')!.contains(document.activeElement)).toBe(true);
  behind.focus();
  behind.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  flushSync();
  expect(onclose).toHaveBeenCalled();
});

test('Escape keeps what was typed for the next open; Cancel drops it', async () => {
  await dialog();
  type('diagnostics-issue-title', 'Window froze');
  type('diagnostics-issue-description', 'It stopped answering.');
  one('diagnostics-issue-title')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  unmount(view!, { outro: false });
  view = mount(DiagnosticsReport, { target: document.body, props: { store: store!, onclose: () => undefined } });
  flushSync();
  expect(one<HTMLInputElement>('diagnostics-issue-title')!.value).toBe('Window froze');
  expect(one<HTMLTextAreaElement>('diagnostics-issue-description')!.value).toBe('It stopped answering.');
  one<HTMLButtonElement>('diagnostics-issue-cancel')!.click();
  unmount(view!, { outro: false });
  view = mount(DiagnosticsReport, { target: document.body, props: { store: store!, onclose: () => undefined } });
  flushSync();
  expect(one<HTMLInputElement>('diagnostics-issue-title')!.value).toBe('');
});

test('a click on Preview, which leaves the focus in a field, still hands it to the next step', async () => {
  await dialog();
  type('diagnostics-issue-title', 'Window froze');
  type('diagnostics-issue-description', 'It stopped answering after a turn.');
  await vi.waitFor(() => expect(document.activeElement).toBe(one('diagnostics-issue-title')));
  one<HTMLButtonElement>('diagnostics-issue-preview-button')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('diagnostics-issue-preview')).not.toBeNull(); });
  await vi.waitFor(() => expect(document.activeElement).toBe(one('diagnostics-issue-open') ?? one('diagnostics-issue-submit')));
});

test('after Preview, focus moves to the step that replaced it, so Escape still closes the dialog', async () => {
  await dialog();
  type('diagnostics-issue-title', 'Window froze');
  type('diagnostics-issue-description', 'It stopped answering after a turn.');
  const preview = one<HTMLButtonElement>('diagnostics-issue-preview-button')!;
  // The dialog's first focus has landed: the press moves it to the button, as a click does.
  await vi.waitFor(() => expect(document.activeElement).toBe(one('diagnostics-issue-title')));
  preview.focus();
  expect(document.activeElement).toBe(preview);
  preview.click();
  await vi.waitFor(() => { flushSync(); expect(one('diagnostics-issue-preview')).not.toBeNull(); });
  await vi.waitFor(() => expect(document.activeElement).toBe(one('diagnostics-issue-open') ?? one('diagnostics-issue-submit')));
  document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  flushSync();
  expect(one('diagnostics-report-dialog')!.classList.contains('closing')).toBe(true);
});
