import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import WorktreeStorageSetting from './WorktreeStorageSetting.svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { strings } from '../lib/strings';

let running: Record<string, unknown> | null = null;
const cleanups: (() => void)[] = [];
afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  for (const cleanup of cleanups.splice(0)) cleanup();
  document.body.innerHTML = '';
});
async function settle() { for (let i = 0; i < 6; i++) { flushSync(); await tick(); await new Promise(done => setTimeout(done, 0)); } }

test('One shared folder asks for its folder without an error until the field is left, and the error wraps under it', async () => {
  const store = new Store(), client = new FakeClient({ delayMs: 0 });
  store.attach(client); await store.connect();
  cleanups.push(() => { store.detach(); client.close(); });
  running = mount(WorktreeStorageSetting, { target: document.body, props: { store } });
  await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=worktree-storage-mode]')!.click();
  await settle();
  [...document.querySelectorAll<HTMLElement>('[data-testid=worktree-storage-mode-menu] [role^=menuitem]')].find(item => item.textContent?.includes(strings.settings.worktrees.storageShared))!.click();
  await settle();
  const field = document.querySelector<HTMLInputElement>('[data-testid=worktree-storage-directory]')!;
  expect(field).not.toBeNull();
  expect(document.querySelector('[data-testid=worktree-storage-error]')).toBeNull();
  expect(document.querySelector('[data-testid=save-status]')).toBeNull();
  field.value = 'relative';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  expect(document.querySelector('[data-testid=worktree-storage-error]')).toBeNull();
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(document.querySelector('[data-testid=worktree-storage-error]')?.textContent).toBe(strings.settings.worktrees.storageInvalid);
  expect(document.querySelector('[data-testid=save-status]')).toBeNull();
  expect(field.getAttribute('aria-invalid')).toBe('true');
});
