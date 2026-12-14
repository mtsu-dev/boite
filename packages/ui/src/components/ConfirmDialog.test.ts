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

test('a press on the greyed Save of an empty name leaves the focus in the field', async () => {
  const component = mount(ConfirmDialog, { target: document.body });
  try {
    const answer = confirm.prompt({ title: 'Rename project', inputLabel: 'Project name', initialText: '', confirmLabel: 'Save', cancelLabel: 'Cancel' });
    flushSync();
    const save = document.querySelector<HTMLButtonElement>('[data-testid=confirm-ok]')!;
    expect(save.disabled).toBe(true);
    // The greyed button lets the press through to its row (pointer-events), whose default would focus the card.
    const row = save.parentElement!;
    const press = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
    row.dispatchEvent(press);
    expect(press.defaultPrevented).toBe(true);
    // A live button still takes the press and its focus.
    const cancel = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
    document.querySelector('[data-testid=confirm-cancel]')!.dispatchEvent(cancel);
    expect(cancel.defaultPrevented).toBe(false);
    confirm.answer(false);
    expect(await answer).toBeNull();
  } finally {
    confirm.answer(false);
    await unmount(component);
  }
});
