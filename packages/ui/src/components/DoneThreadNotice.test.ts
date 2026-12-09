import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../test/fake-client';
import ChatView from './ChatView.svelte';

let view: ReturnType<typeof mount> | undefined;
afterEach(() => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  document.body.replaceChildren();
});

const notice = () => document.querySelector('[data-testid=done-thread-notice]');

test('Move to Recent in the set-aside notice brings the open thread back and its box with it', async ({ ready }) => {
  const { store, client } = await ready();
  const account = (await client.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: account.id, title: 'Set aside' });
  await client.call('threads.archive', { threadId: thread.id });
  await store.open(thread.id);
  view = mount(ChatView, { target: document.body, props: { store } });
  flushSync();
  await vi.waitFor(() => expect(notice()?.textContent).toContain('This thread was set aside'));
  document.querySelector<HTMLButtonElement>('[data-testid=done-thread-reopen]')!.click();
  await vi.waitFor(() => expect(notice()).toBeNull());
  expect(store.openThread?.archived).toBe(false);
  expect(store.threads.find(row => row.id === thread.id)?.archived).toBe(false);
});

test('the set-aside notice leaves once the open thread is restored from elsewhere', async ({ ready }) => {
  const { store, client } = await ready();
  const account = (await client.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: account.id, title: 'Set aside' });
  await client.call('threads.archive', { threadId: thread.id });
  await store.open(thread.id);
  view = mount(ChatView, { target: document.body, props: { store } });
  flushSync();
  await vi.waitFor(() => expect(notice()).not.toBeNull());
  await client.call('threads.archive', { threadId: thread.id, archived: false });
  await vi.waitFor(() => expect(notice()).toBeNull());
});
