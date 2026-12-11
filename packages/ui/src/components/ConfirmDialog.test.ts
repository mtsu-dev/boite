import { expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { confirm } from '../lib/confirm.svelte';
import ConfirmDialog from './ConfirmDialog.svelte';

test("a double click's second click on the scrim leaves the confirmation it opened up, and a click of its own closes it", async () => {
  const component = mount(ConfirmDialog, { target: document.body });
  try {
    const answer = confirm.ask({ title: 'Stop "Review"?', confirmLabel: 'Stop', cancelLabel: 'Cancel', danger: true });
    flushSync();
    const scrim = document.querySelector<HTMLElement>('.scrim')!;
    scrim.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 2 }));
    flushSync();
    expect(confirm.current?.title).toBe('Stop "Review"?');
    scrim.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
    flushSync();
    expect(confirm.current).toBeNull();
    expect(await answer).toBe(false);
  } finally {
    confirm.answer(false);
    await unmount(component);
  }
});
