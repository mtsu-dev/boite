import { tick } from 'svelte';
import { beforeAll, expect, vi } from 'vitest';
import { store } from '../lib/store.svelte';
import { openSnoozePicker, snoozePicker } from '../lib/snooze-request.svelte';
import { openThreadExport, threadExport } from '../lib/thread-export-request.svelte';
import { agentMerge, openAgentMerge } from '../lib/agent-merge.svelte';
import { query, test, waitFor } from '../test/app';
import { settingsShell } from '../lib/navigation-views';

// The code of the two dialogs stays on its way until a test lets it in.
const dialogs = vi.hoisted(() => {
  let arrive: () => void = () => undefined;
  const way = new Promise<void>(resolve => { arrive = resolve; });
  return { way, arrive };
});
vi.mock('../components/ExportThreadDialog.svelte', async (original) => { await dialogs.way; return original(); });
vi.mock('../components/SnoozeDialog.svelte', async (original) => { await dialogs.way; return original(); });

// A loaded CI runner can take most of a wait to transform Settings on its first open: load it before the clocks start.
beforeAll(async () => {
  await settingsShell.load();
  // jsdom has no dialog methods.
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value: function(this: HTMLDialogElement) { this.open = true; } });
  Object.defineProperty(HTMLDialogElement.prototype, 'close', { configurable: true, value: function(this: HTMLDialogElement) { this.open = false; } });
}, 60_000);

test('a Settings page opened again is whole before the core has answered', async ({ app: _app }) => {
  query<HTMLButtonElement>('[data-testid=nav-settings]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-tab-brain]') !== null);
  const pages = ['general', 'voice', 'plugins', 'mcp', 'brain', 'machines', 'resources', 'diagnostics', 'advanced'];
  const drawn = () => query('[data-testid=settings] section.framed').querySelectorAll('*').length;
  const open = async (id: string) => {
    query<HTMLButtonElement>(`[data-testid=settings-tab-${id}]`).click();
    await waitFor(() => query(`[data-testid=settings-tab-${id}]`).getAttribute('aria-current') === 'page');
    await tick();
  };
  const first: Record<string, number> = {}, again: Record<string, number> = {};
  for (const id of pages) {
    await open(id);
    // Filled once nothing more was drawn for a while.
    for (let last = -1; last !== drawn();) {
      last = drawn();
      await new Promise(resolve => setTimeout(resolve, 120));
    }
    first[id] = drawn();
  }
  const client = store.client!, call = client.call;
  client.call = (() => new Promise(() => undefined)) as typeof client.call;
  try {
    for (const id of pages) {
      await open(id);
      // General builds the cards under the window behind its first picture.
      if (id === 'general') await waitFor(() => drawn() === first[id]);
      again[id] = drawn();
    }
  } finally {
    client.call = call;
  }
  expect(again).toEqual(first);
});

test('the composer has the keyboard again once Settings leaves the conversation', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace');
  const box = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  box.focus();
  store.showSettings('limits');
  await waitFor(() => document.querySelector('.settings-layer.over') !== null && document.activeElement !== box);
  store.showChat();
  await waitFor(() => document.querySelector('.settings-layer') === null);
  await tick();
  // The same box: the conversation under Settings was kept, so nothing mounts to take the keyboard.
  expect(document.activeElement).toBe(box);
});

test('a dialog asked for in the conversation does not open over Settings once its code is in', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace');
  openThreadExport(store, store.openThread!);
  openSnoozePicker(store, store.openThread!);
  await waitFor(() => document.querySelectorAll('.cold-overlay').length === 2);
  store.showSettings('limits');
  await waitFor(() => document.querySelector('.settings-layer.over') !== null);
  dialogs.arrive();
  await vi.dynamicImportSettled();
  await tick();
  expect(document.querySelector('dialog')).toBeNull();
  expect([threadExport.request, snoozePicker.request]).toEqual([null, null]);
});

test('Settings opening over the conversation closes the native dialogs left open there', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace');
  openThreadExport(store, store.openThread!);
  openSnoozePicker(store, store.openThread!);
  await waitFor(() => document.querySelectorAll('dialog[open]').length === 2);
  // Opened by a limits notification, which no modal stops: one left open would take every press of Settings.
  store.showSettings('limits');
  await waitFor(() => document.querySelector('.settings-layer.over') !== null && document.querySelector('dialog') === null);
  expect([threadExport.request, snoozePicker.request]).toEqual([null, null]);
});

test('Settings opening over the conversation closes the merge of mochis left open there', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace');
  openAgentMerge(store, 'agent-a');
  await waitFor(() => document.querySelector('[data-testid=merge-dialog]') !== null);
  store.showSettings('limits');
  await waitFor(() => document.querySelector('.settings-layer.over') !== null);
  await tick();
  expect(document.querySelector('[data-testid=merge-dialog]')).toBeNull();
  expect(agentMerge.request).toBeNull();
});
