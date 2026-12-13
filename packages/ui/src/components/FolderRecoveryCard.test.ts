import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../test/fake-client';
import ChatView from './ChatView.svelte';
import MoveProjectPicker from './MoveProjectPicker.svelte';
import type { FakeClient, FakeClientOptions } from '../lib/fake-client';
import type { Store } from '../lib/store.svelte';

/*
 * A live thread whose folder is gone: one card in the composer's place, its
 * three ways out, each on the thread's own store, and sending paused.
 */

const views: ReturnType<typeof mount>[] = [];
afterEach(() => {
  for (const view of views.splice(0)) unmount(view, { outro: false });
  document.body.replaceChildren();
});

const GONE = 't-folder-gone';
const card = () => document.querySelector<HTMLElement>('[data-testid=folder-recovery]');
const button = (name: 'check' | 'choose' | 'worktree') => document.querySelector<HTMLButtonElement>(`[data-testid=folder-recovery-${name}]`)!;
const pickerRow = (name: string) => Array.from(document.querySelectorAll<HTMLButtonElement>('[data-testid=folder-recovery-project-menu] [data-row]'))
  .find((row) => row.querySelector('.name')?.textContent === name);

type Ready = (options?: FakeClientOptions) => Promise<{ store: Store; client: FakeClient }>;

async function opened(options: { delayMs?: number }, ready: Ready) {
  const owned = await ready({ delayMs: options.delayMs ?? 0, folderGoneDemo: true });
  await owned.store.open(GONE);
  views.push(mount(ChatView, { target: document.body, props: { store: owned.store } }));
  views.push(mount(MoveProjectPicker, { target: document.body }));
  flushSync();
  await vi.waitFor(() => expect(card()).not.toBeNull());
  return owned;
}

function tipText(): string {
  document.querySelector<HTMLButtonElement>('[data-testid=folder-recovery-info]')!.click();
  flushSync();
  const text = document.querySelector('[data-testid=folder-recovery-info-text]')?.textContent ?? '';
  document.querySelector<HTMLButtonElement>('[data-testid=folder-recovery-info]')!.click();
  flushSync();
  return text;
}

test('the card stands in the composer\'s place with three choices, the path behind its "i", and no interrupted card', async ({ ready }) => {
  const { store } = await opened({}, ready);
  const path = store.openThread!.folderGone!.path;
  expect(card()!.classList.contains('replaces')).toBe(true);
  expect(card()!.parentElement?.classList.contains('composer-wrap')).toBe(true);
  // Sending is paused: the box is hidden, what was written stays for later.
  expect(document.querySelector<HTMLElement>('[data-testid=composer]')?.hidden).toBe(true);
  // One card only: the generic "interrupted" card of the failed turn steps aside.
  expect(store.openThread!.recovery).not.toBeNull();
  expect(document.querySelector('[data-testid=thread-interrupted]')).toBeNull();
  expect(card()!.textContent).toContain('This conversation\'s folder is gone');
  expect(tipText()).toContain(path);
  expect([button('check'), button('choose'), button('worktree')].map((b) => b.textContent?.trim()))
    .toEqual(['Check again', 'Choose another folder', 'Continue in a fresh worktree']);
  expect([button('check'), button('choose'), button('worktree')].every((b) => !b.disabled)).toBe(true);
});

test('Check again asks the core; still missing, the card says so; back, the composer returns', async ({ ready }) => {
  const { store, client } = await opened({}, ready);
  const calls = vi.spyOn(client, 'call');
  button('check').click();
  await vi.waitFor(() => expect(card()!.textContent).toContain('Still not found.'));
  expect(calls.mock.calls.filter(([method]) => method === 'threads.recoverFolder').map(([, params]) => params)).toEqual([{ threadId: GONE, action: 'check' }]);
  expect(store.error).toBeFalsy();

  client.restoreFolder(store.openThread!.cwd);
  button('check').click();
  await vi.waitFor(() => expect(card()).toBeNull());
  expect(document.querySelector<HTMLElement>('[data-testid=composer]')?.hidden).toBe(false);
});

test('Choose another folder lists the machine\'s projects, its own checked, and recovers into the pick', async ({ ready }) => {
  const { store, client } = await opened({}, ready);
  const calls = vi.spyOn(client, 'call');
  button('choose').click();
  await vi.waitFor(() => expect(pickerRow('boite')).toBeDefined());
  expect(pickerRow('boite')!.getAttribute('aria-selected')).toBe('true');
  expect(pickerRow('notes')).toBeDefined();
  // Its own project: back to the project's folder.
  pickerRow('boite')!.click();
  await vi.waitFor(() => expect(card()).toBeNull());
  expect(calls.mock.calls.filter(([method]) => method === 'threads.recoverFolder').map(([, params]) => params)).toEqual([{ threadId: GONE, action: 'folder', projectId: 'p-boite' }]);
  expect(store.openThread).toMatchObject({ cwd: 'C:\\src\\boite', branch: null });
});

test('another project from the picker moves the thread there', async ({ ready }) => {
  const { store, client } = await opened({}, ready);
  const calls = vi.spyOn(client, 'call');
  button('choose').click();
  await vi.waitFor(() => expect(pickerRow('notes')).toBeDefined());
  pickerRow('notes')!.click();
  await vi.waitFor(() => expect(store.openThread?.projectId).toBe('p-notes'));
  expect(calls.mock.calls.filter(([method]) => method === 'threads.recoverFolder').map(([, params]) => params)).toEqual([{ threadId: GONE, action: 'folder', projectId: 'p-notes' }]);
  expect(card()).toBeNull();
});

test('Continue in a fresh worktree recovers there; every button waits while one runs', async ({ ready }) => {
  const { store, client } = await opened({ delayMs: 40 }, ready);
  const calls = vi.spyOn(client, 'call');
  const before = store.openThread!.cwd;
  button('worktree').click();
  flushSync();
  expect([button('check'), button('choose'), button('worktree')].every((b) => b.disabled)).toBe(true);
  await vi.waitFor(() => expect(card()).toBeNull());
  expect(calls.mock.calls.filter(([method]) => method === 'threads.recoverFolder').map(([, params]) => params)).toEqual([{ threadId: GONE, action: 'worktree' }]);
  expect(store.openThread!.cwd).not.toBe(before);
});

test('no fresh worktree when the project folder is gone too; the card stays for its project', async ({ ready }) => {
  const { store, client } = await opened({}, ready);
  client.loseFolder('C:\\src\\boite');
  await store.refreshProjects();
  flushSync();
  await vi.waitFor(() => expect(button('worktree').disabled).toBe(true));
  expect(button('check').disabled).toBe(false);
  expect(button('choose').disabled).toBe(false);
});

test('a thread whose project folder is missing gets the card too, and Check again looks at the project', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  await store.open('t-descriptors');
  views.push(mount(ChatView, { target: document.body, props: { store } }));
  flushSync();
  client.loseFolder('C:\\src\\notes');
  await store.refreshProjects();
  flushSync();
  await vi.waitFor(() => expect(card()).not.toBeNull());
  expect(document.querySelector('[data-testid=folder-gone]')).toBeNull();
  expect(button('worktree').disabled).toBe(true);
  const refresh = vi.spyOn(store, 'refreshProjects');
  button('check').click();
  await vi.waitFor(() => expect(card()!.textContent).toContain('Still not found.'));
  expect(refresh).toHaveBeenCalled();
});

test('the buttons wait for the connection', async ({ ready }) => {
  const { store } = await opened({}, ready);
  store.connection = 'connecting';
  flushSync();
  expect([button('check'), button('choose'), button('worktree')].every((b) => b.disabled)).toBe(true);
});

test('the card shows the last location and what each way out gives, and says files of the missing folder do not come back by themselves', async ({ ready }) => {
  const { store } = await opened({}, ready);
  const thread = store.openThread!;
  const path = thread.folderGone!.path;
  // In sight, not only behind the "i": a phone has no hover.
  const where = document.querySelector<HTMLElement>('[data-testid=folder-recovery-path]')!;
  expect(where.textContent).toBe(`Last location: ${path}`);
  expect(where.querySelector('code')?.getAttribute('title')).toBe(path);
  const means = (name: string) => document.querySelector(`[data-testid=folder-recovery-means-${name}]`)?.textContent;
  expect(means('choose')).toBe('Choose another folder: works in a project folder that exists, with the files already there.');
  expect(means('worktree')).toBe(thread.branch
    ? `Continue in a fresh worktree: a new copy of ${thread.branch} from git; only committed work comes back.`
    : 'Continue in a fresh worktree: a new copy of the project\'s default branch from git; only committed work comes back.');
  expect(document.querySelector('[data-testid=folder-recovery-not-back]')?.textContent)
    .toBe('Files that only lived in the missing folder do not come back by themselves: put the folder back, then Check again.');
  // The same words on each button's tooltip, for a mouse.
  expect(button('choose').title).toBe('works in a project folder that exists, with the files already there.');
  expect(button('worktree').title).toContain('only committed work comes back');
});
