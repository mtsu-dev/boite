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

test('Ctrl+A with the caret in an answer selects the conversation, not the sidebar or the composer chips', async ({ ready }) => {
  const { store } = await ready();
  await store.open('t-trace');
  const sidebar = document.body.appendChild(document.createElement('nav'));
  sidebar.textContent = 'Mochis 0 No conversations need attention.';
  const target = document.body.appendChild(document.createElement('div'));
  view = mount(ChatView, { target, props: { store } });
  flushSync();
  const discussion = document.querySelector('.discussion')!;
  await expect.poll(() => discussion.querySelector('article')).not.toBeNull();
  const answer = discussion.querySelector('article')!;
  const walker = document.createTreeWalker(answer, NodeFilter.SHOW_TEXT);
  const text = walker.nextNode()!;
  getSelection()!.collapse(text, 0);

  const key = new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true, cancelable: true });
  document.body.dispatchEvent(key);

  expect(key.defaultPrevented).toBe(true);
  const range = getSelection()!.getRangeAt(0);
  expect(range.commonAncestorContainer).toBe(discussion);
  expect(sidebar.contains(range.startContainer) || sidebar.contains(range.endContainer)).toBe(false);
  expect(document.querySelector('[data-testid=composer]')?.contains(range.endContainer)).toBe(false);

  // In the box, Ctrl+A stays the box's own.
  const box = document.querySelector<HTMLTextAreaElement>('[data-testid=composer-input]')!;
  const inBox = new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true, cancelable: true });
  box.dispatchEvent(inBox);
  expect(inBox.defaultPrevented).toBe(false);
});
