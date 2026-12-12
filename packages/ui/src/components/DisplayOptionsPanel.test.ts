import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { Closing } from '../lib/closing.svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import DisplayOptionsPanel from './DisplayOptionsPanel.svelte';

let mounted: ReturnType<typeof mount> | undefined;
let client: FakeClient;
let store: Store;
const previousActive = workspace.active;
const settle = async () => { for (let i = 0; i < 30; i++) { await Promise.resolve(); flushSync(); } };
const values = () => [...document.querySelectorAll<HTMLElement>('[data-testid=grouping-options-menu] [data-value]')].map(node => node.dataset.value);
const query = <T extends HTMLElement = HTMLElement>(selector: string) => {
  const node = document.querySelector<T>(selector);
  if (!node) throw new Error(`missing ${selector}`);
  return node;
};
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined; store?.detach(); client?.close();
  workspace.machines = []; workspace.active = previousActive;
  document.body.innerHTML = ''; localStorage.clear();
});

async function open(): Promise<{ closed: number }> {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  const project = store.projects.find(row => row.id === 'p-boite')!;
  const popover = new Closing();
  popover.show();
  const seen = { closed: 0 };
  mounted = mount(DisplayOptionsPanel, {
    target: document.body,
    props: { popover, anchor: () => document.body, onclose: () => { seen.closed += 1; }, entries: [], target: project, owner: store },
  });
  await settle();
  return seen;
}

test('the view choices stay in the menu; the end-of-work switches sit on their own page named for the project', async () => {
  const seen = await open();
  // The first page keeps the view's choices and one way to the project's After work, with how many rules are on.
  expect(values()).not.toContain('merged');
  expect(values()).not.toContain('auto-remove-worktrees');
  const entry = query<HTMLButtonElement>('[data-testid=after-work-entry]');
  expect(entry.textContent).toContain('After work');
  expect(entry.textContent).toContain('boite');
  const before = store.projects.find(row => row.id === 'p-boite')!;
  const on = [before.autoArchiveMergedPr, before.autoRemoveWorktrees].filter(Boolean).length;
  expect(query('[data-testid=after-work-count]').textContent).toBe(`${on} on`);
  entry.click();
  await settle();
  const page = query('[data-testid=after-work]');
  expect(page.querySelector('h3')?.textContent).toBe('After work in boite');
  expect(values()).toEqual(['merged', 'auto-remove-worktrees']);
  // The keyboard lands on the page's first switch, and the switch still writes the project's rule.
  expect(document.activeElement).toBe(query('[data-value=merged]'));
  query<HTMLButtonElement>('[data-value=merged]').click();
  await settle();
  expect(store.projects.find(row => row.id === 'p-boite')!.autoArchiveMergedPr).toBe(!before.autoArchiveMergedPr);
  // Escape steps back to the view's choices before it closes the menu, and focus returns to the row that opened the page.
  document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await settle();
  expect(document.querySelector('[data-testid=after-work]')).toBeNull();
  expect(document.activeElement).toBe(query('[data-testid=after-work-entry]'));
  expect(seen.closed).toBe(0);
  document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  expect(seen.closed).toBe(1);
  // Back does the same by pointer or touch.
  query<HTMLButtonElement>('[data-testid=after-work-entry]').click();
  await settle();
  query<HTMLButtonElement>('[data-testid=after-work-back]').click();
  await settle();
  expect(values()).not.toContain('merged');
});
