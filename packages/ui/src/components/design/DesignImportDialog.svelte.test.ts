import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import DesignImportDialog from './DesignImportDialog.svelte';

afterEach(() => { document.body.replaceChildren(); });

test('the import dialog takes the keyboard, keeps Tab inside, and hands it back to its opener', () => {
  const opener = document.body.appendChild(document.createElement('button'));
  opener.focus();
  const onclose = vi.fn();
  const dialog = mount(DesignImportDialog, { target: document.body, props: { onclose, onimport: () => {} } });
  flushSync();
  const root = document.querySelector<HTMLElement>('[data-testid=design-import-dialog]')!;
  expect(document.activeElement).toBe(root);
  const stops = [...root.querySelectorAll<HTMLElement>('button, input, textarea')].filter(element => element.tabIndex >= 0 && !element.matches(':disabled'));
  stops.at(-1)!.focus();
  stops.at(-1)!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }));
  expect(document.activeElement).toBe(stops[0]);
  stops[0]!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true }));
  expect(document.activeElement).toBe(stops.at(-1));
  // Escape closes here and reaches no one else, the window's stop of the turn included.
  const escape = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
  stops[0]!.dispatchEvent(escape);
  expect(onclose).toHaveBeenCalledTimes(1);
  expect(escape.defaultPrevented).toBe(true);
  void unmount(dialog);
  flushSync();
  expect(document.activeElement).toBe(opener);
});
