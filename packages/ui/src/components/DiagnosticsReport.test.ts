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

test('a title too short says what it needs under the field, and the cap is said once reached', async () => {
  await dialog();
  type('diagnostics-issue-description', 'It froze after a turn.');
  type('diagnostics-issue-title', 'Bug');
  expect(one<HTMLButtonElement>('diagnostics-issue-preview-button')!.disabled).toBe(true);
  expect(one('diagnostics-issue-title-note')!.textContent).toBe(fill(strings.diagnostics.titleShort, { min: '4' }));
  expect(one('diagnostics-issue-title')!.getAttribute('aria-describedby')).toBe(one('diagnostics-issue-title-note')!.id);
  type('diagnostics-issue-title', 'Bugs');
  expect(one('diagnostics-issue-title-note')).toBeNull();
  expect(one<HTMLButtonElement>('diagnostics-issue-preview-button')!.disabled).toBe(false);
  type('diagnostics-issue-title', 'x'.repeat(200));
  expect(one('diagnostics-issue-title-note')!.textContent).toBe(fill(strings.diagnostics.titleLong, { max: '200' }));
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
