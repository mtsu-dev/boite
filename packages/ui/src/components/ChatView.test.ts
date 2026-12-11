import { afterEach, expect } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../test/fake-client';
import ChatView from './ChatView.svelte';

let view: ReturnType<typeof mount> | undefined;
afterEach(() => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  document.body.replaceChildren();
});

test('until the projects are read, the empty pane waits with the list instead of asking to pick a thread', async ({ createStore }) => {
  const { store } = createStore();
  store.openThread = null;
  store.draft = null;
  view = mount(ChatView, { target: document.body, props: { store } });
  flushSync();
  expect(store.connection).not.toBe('ready');
  expect(document.querySelector('[data-testid=no-thread]')).toBeNull();
  expect(document.querySelector('[data-testid=no-thread-loading]')?.textContent).toContain('Loading projects');
});
