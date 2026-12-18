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

const contactHold = () => document.querySelector('[data-testid=contact-hold]');

test('a thread held by contact mail names the contact and runs again once the owner trusts its history', async ({ ready }) => {
  const { store, client } = await ready();
  const account = (await client.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: account.id, title: 'Mochi rounds' });
  const other = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: account.id, title: 'Elsewhere' });
  // A bot works with every tool; only echo in default mode keeps a tool-free route.
  await client.call('threads.update', { threadId: thread.id, permissionMode: 'bypassPermissions' });
  await store.open(thread.id);
  view = mount(ChatView, { target: document.body, props: { store } });
  flushSync();

  // The hold reaches a thread already open.
  client.holdForContactMail(thread.id, ['Chris']);
  await vi.waitFor(() => expect(contactHold()).not.toBeNull());
  // One line and its one button; who wrote and why sit behind the notice's "i".
  expect(contactHold()!.textContent).toContain('Contact mail holds this conversation');
  expect(contactHold()!.textContent).not.toContain('Chris');
  contactHold()!.querySelector<HTMLButtonElement>('[data-testid=contact-hold-info]')!.click();
  flushSync();
  expect(document.querySelector('[data-testid=contact-hold-info-text]')?.textContent).toContain('messages from Chris');
  await expect(client.call('turns.start', { threadId: thread.id, prompt: 'next round' })).rejects.toThrow('shared file policy');

  document.querySelector<HTMLButtonElement>('[data-testid=contact-hold-trust]')!.click();
  await vi.waitFor(() => expect(contactHold()).toBeNull());
  await client.call('turns.start', { threadId: thread.id, prompt: 'next round' });

  // Opened again from its row, the trusted thread stays free.
  await store.open(other.id);
  await store.open(thread.id);
  flushSync();
  expect(store.openThread?.id).toBe(thread.id);
  expect(contactHold()).toBeNull();
});

const doneNotice = () => document.querySelector('[data-testid=done-thread-notice]');

test.for(['Reopen', 'another device'])('restoring an archived thread via %s removes its notice', async (source, { ready }) => {
  const { store, client } = await ready();
  const account = (await client.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: account.id, title: 'Set aside' });
  await client.call('threads.archive', { threadId: thread.id });
  await store.open(thread.id);
  view = mount(ChatView, { target: document.body, props: { store } });
  flushSync();
  await vi.waitFor(() => expect(doneNotice()?.textContent).toContain('This conversation is archived'));
  if (source === 'Reopen') document.querySelector<HTMLButtonElement>('[data-testid=done-thread-reopen]')!.click();
  else await client.call('threads.archive', { threadId: thread.id, archived: false });
  await vi.waitFor(() => expect(doneNotice()).toBeNull());
  expect(store.openThread?.archived).toBe(false);
  expect(store.threads.find(row => row.id === thread.id)?.archived).toBe(false);
});

const folderNotice = () => document.querySelector('[data-testid=folder-recovery]');
/** Why, and what became of the branch, sit behind the notice's "i". */
function tipText(testid = 'folder-recovery'): string {
  document.querySelector<HTMLButtonElement>(`[data-testid=${testid}-info]`)!.click();
  flushSync();
  const text = document.querySelector(`[data-testid=${testid}-info-text]`)?.textContent ?? '';
  document.querySelector<HTMLButtonElement>(`[data-testid=${testid}-info]`)!.click();
  flushSync();
  return text;
}

test('a done thread whose worktree was removed says both in one notice, and the box\'s slot holds the recovery card once moved back to Recent', async ({ ready }) => {
  const { store, client } = await ready();
  const account = (await client.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: account.id, title: 'Merged work', worktree: { branch: 'boite/merged-work' } });
  await client.call('threads.archive', { threadId: thread.id, onlyIfIdle: true });
  client.removeWorktree(thread.id, { branch: 'boite/merged-work', branchDeleted: true, reason: 'pr-merged', pullRequest: { number: 12, url: 'https://github.com/example/repo/pull/12' }, removedAt: Date.now() - 2 * 3_600_000 });
  await store.open(thread.id);
  view = mount(ChatView, { target: document.body, props: { store } });
  flushSync();

  // One notice while done: one sentence, the why behind its "i", Reopen its one action.
  await vi.waitFor(() => expect(doneNotice()).not.toBeNull());
  expect(folderNotice()).toBeNull();
  expect(doneNotice()!.textContent).toContain('This conversation is done and its folder was cleaned up.');
  expect(tipText('done-thread-notice')).toContain('after #12 was merged. Branch boite/merged-work was deleted.');

  document.querySelector<HTMLButtonElement>('[data-testid=done-thread-reopen]')!.click();
  await vi.waitFor(() => expect(doneNotice()).toBeNull());
  flushSync();
  await vi.waitFor(() => expect(folderNotice()).not.toBeNull());
  expect(tipText()).toContain('after #12 was merged. Branch boite/merged-work was deleted.');
  expect(folderNotice()!.classList.contains('replaces')).toBe(true);
  expect(document.querySelector<HTMLElement>('[data-testid=composer]')?.hidden).toBe(true);
  // In the box's slot: inside the composer's block, after the hidden box.
  expect(folderNotice()!.parentElement?.classList.contains('composer-wrap')).toBe(true);
  // The ways out of the folder recovery card, a fresh worktree leading.
  expect(folderNotice()!.textContent).toContain('This conversation\'s folder was cleaned up');
  const fresh = document.querySelector<HTMLButtonElement>('[data-testid=folder-recovery-worktree]')!;
  expect(fresh.classList.contains('primary')).toBe(true);
  expect(fresh.textContent).toContain('Continue in a fresh worktree');
  await expect(client.call('turns.start', { threadId: thread.id, prompt: 'still there?' })).rejects.toThrow();
});

test('a clean removal names no pull request and says when the branch stayed', async ({ ready }) => {
  const { store, client } = await ready();
  const account = (await client.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: account.id, title: 'Clean work', worktree: { branch: 'boite/clean-work' } });
  client.removeWorktree(thread.id, { branch: 'boite/clean-work', branchDeleted: false, reason: 'clean', removedAt: Date.now() });
  await store.open(thread.id);
  view = mount(ChatView, { target: document.body, props: { store } });
  flushSync();

  await vi.waitFor(() => expect(folderNotice()).not.toBeNull());
  expect(tipText()).toContain('every commit in it was already on another branch. Branch boite/clean-work is still there.');
  expect(tipText()).not.toContain('#');
});
