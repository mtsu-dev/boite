import { afterEach, beforeEach, expect, vi } from 'vitest';
import type { ThreadId } from '@boite/contracts';
import { test } from '../test/fake-client';
import { appCommands, isAgentCommand, runCommand, slashName } from './commands.svelte';
import { followDesktopOf, heardBuild, setExperiment, writeExperiments } from './experiments';
import type { Store } from './store.svelte';
import { THEME_STORAGE_KEY } from './theme';
import { work } from './work-prefs.svelte';
import { setLocaleSetting, strings } from './i18n.svelte';
import { confirm } from './confirm.svelte';
import { paletteSections } from './palette';
import { workspace } from './workspace.svelte';

/**
 * The one list and the one dispatcher the palette and the composer's slash menu
 * both run on. Same fake as the palette's own test, same shape of check.
 */

beforeEach(() => window.localStorage.clear());

afterEach(() => {
  followDesktopOf(null);
  writeExperiments([]);
  workspace.machines = [];
  window.localStorage.clear();
  delete document.documentElement.dataset['theme'];
});

test('a phone, which leaves Providers to the desktop, is offered no command to open it', ({ store }) => {
  expect(store.owner).toBe(true);
  expect(appCommands(store, false).map((item) => item.id)).toContain('providers');
  expect(appCommands(store, true).map((item) => item.id)).not.toContain('providers');
});

function ids(store: Store): string[] {
  return appCommands(store, false).map((item) => item.id);
}

test('the list carries every app command, the thread ones only while one is open', async ({ store }) => {
  followDesktopOf(store);
  heardBuild(store, '2.0.0-test.0');
  setExperiment('session-import', true);
  expect(ids(store)).not.toContain('agents');
  expect(ids(store)).toEqual([
    'new-thread',
    'add-project',
    'import-session',
    'region-next',
    'region-previous',
    'thread-next',
    'thread-previous',
    'waiting-next',
    'waiting-previous',
    'project-next',
    'project-previous',
    'sidebar',
    'settings',
    'appearance',
    'keyboard',
    'task-manager',
    'stop-agents',
    'archived',
    'reopen-thread',
    'providers',
    'pair',
    'tour',
    'theme-dark',
    'theme-light',
    'theme-system'
  ]);

  await store.open('t-descriptors');
  expect(ids(store)).toEqual([
    'new-thread',
    'add-project',
    'import-session',
    'pin',
    'rename',
    'retitle',
    'find',
    'copy-answer',
    'export-thread',
    'panel',
    'subagents',
    'changes',
    'files',
    'tasks',
    'trace',
    'terminal',
    'send-and-draft',
    'stash',
    'composer-model',
    'composer-effort',
    'composer-mode',
    'composer-attach',
    'focus-composer',
    'region-next',
    'region-previous',
    'thread-next',
    'thread-previous',
    'waiting-next',
    'waiting-previous',
    'project-next',
    'project-previous',
    'sidebar',
    'settings',
    'appearance',
    'keyboard',
    'task-manager',
    'stop-agents',
    'archived',
    'reopen-thread',
    'providers',
    'pair',
    'tour',
    'theme-dark',
    'theme-light',
    'theme-system',
    'archive'
  ]);
  // Every one is a command, and none of them is an agent's.
  expect(appCommands(store, false).every((item) => item.kind === 'command')).toBe(true);
  expect(appCommands(store, false).some(isAgentCommand)).toBe(false);
});

test('a phone showing its list is offered no command for the thread it left open behind it, nor a sidebar to fold', async ({ store }) => {
  await store.open('t-descriptors');
  const phone = appCommands(store, true).map(item => item.id);
  expect(phone).toContain('rename');
  expect(phone).not.toContain('sidebar');
  expect(phone).not.toContain('keyboard');
  // The moves round the window and the list are the desktop's, beside its sidebar.
  for (const id of ['focus-composer', 'region-next', 'thread-next', 'waiting-next', 'project-next']) expect(phone).not.toContain(id);
  const list = appCommands(store, true, true).map(item => item.id);
  for (const id of ['pin', 'rename', 'find', 'copy-answer', 'stash', 'send-and-draft', 'composer-model', 'archive']) expect(list).not.toContain(id);
  expect(list).toContain('new-thread');
  expect(list).toContain('settings');
});

test('the palette opens the Keyboard page, and lists the message box chips while the chat draws it', async ({ store }) => {
  await store.open('t-descriptors');
  runCommand(store, 'keyboard', false);
  expect(store.page).toBe('settings');
  expect(ids(store)).not.toContain('composer-model');
  expect(ids(store)).toContain('stash');
  store.showChat();
  expect(appCommands(store, false).find(row => row.id === 'composer-attach')?.keywords).toBe(strings.palette.keywords.composerAttach);
});

test('the composer chords are palette rows that ask the open composer, once per pick', async ({ store }) => {
  await store.open('t-descriptors');
  const rows = appCommands(store, false);
  expect(rows.find(row => row.id === 'stash')).toMatchObject({ label: 'Stash the composer text, or take it back', hint: 'Ctrl+Shift+S' });
  expect(rows.find(row => row.id === 'send-and-draft')).toMatchObject({ label: 'Send the message', hint: 'Ctrl+Enter' });
  runCommand(store, 'stash', false);
  expect(store.composerRequest).toEqual({ command: 'stash', pending: true });
  runCommand(store, 'send-and-draft', false);
  expect(store.composerRequest).toEqual({ command: 'send-and-draft', pending: true });
});

test('a French query finds commands by their French words, accents or not', async ({ store }) => {
  await setLocaleSetting('fr');
  try {
    await store.open('t-descriptors');
    const found = (query: string) => paletteSections(query, appCommands(store, false)).flatMap(section => section.items.map(item => item.id));
    expect(found('parametres')).toContain('settings');
    expect(found('paramètres')).toContain('settings');
    expect(found('epingler')).toContain('pin');
    expect(found('presse-papiers')).toContain('copy-answer');
    // The tour has one French name, the one its panel and Settings show.
    expect(found('prise en main')).toContain('tour');
    expect(appCommands(store, false).find(item => item.id === 'tour')?.label).toBe(strings.settings.tourReplay);
    expect(strings.settings.tourReplay.toLowerCase()).toContain(strings.onboarding.label.toLowerCase());
  } finally {
    await setLocaleSetting('en');
  }
});

test('Ctrl+J with no conversation open says one is needed', async ({ store }) => {
  expect(store.openThread).toBeNull();
  runCommand(store, 'terminal', false);
  expect(store.error).toBe(strings.terminal.needsThread);
  store.error = null;
  await store.open('t-descriptors');
  runCommand(store, 'terminal', false);
  expect(store.error).toBeNull();
});

test('runCommand dispatches: the theme is stored and stamped, settings opens on its tab', ({ store }) => {
  runCommand(store, 'theme-dark', false);
  expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('dark');
  // Dark is the palette on `:root`, so it removes the attribute rather than setting one.
  expect(document.documentElement.dataset['theme']).toBeUndefined();

  runCommand(store, 'theme-light', false);
  expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe('light');
  expect(document.documentElement.dataset['theme']).toBe('light');

  runCommand(store, 'providers', false);
  expect(store.page).toBe('settings');
  expect(store.settingsTab).toBe('accounts');
  // The Settings shortcut pressed on an open page keeps that page.
  runCommand(store, 'settings', false);
  expect(store.settingsTab).toBe('accounts');

  // Every entry opens the same machine and folder picker.
  store.showChat();
  runCommand(store, 'add-project', false);
  expect(store.page).toBe('chat');
  expect(store.projectPickerOpen).toBe(true);
  store.projectPickerOpen = false;

  // An id nothing answers does nothing at all.
  store.showChat();
  runCommand(store, 'no-such-command', false);
  expect(store.page).toBe('chat');
});

test('a hidden trace card stays in the palette, while persistent agents only open from their launcher', async ({ store }) => {
  await store.open('t-descriptors');
  // The palette is the way back to a button put away in Appearance.
  work.show('panel.trace', false);
  expect(ids(store)).toContain('trace');
  runCommand(store, 'trace', false);
  expect(store.panel.surfaces.some((surface) => surface.kind === 'trace')).toBe(true);
  work.show('panel.trace', true);

  runCommand(store, 'agents', false);
  expect(store.page).toBe('chat');
  expect(ids(store)).not.toContain('agents');
  runCommand(store, 'agents', false);
  expect(store.page).toBe('chat');
  store.showAgents();
  expect(store.page).toBe('agents');
});

test('slashName reads the word a row completes to', () => {
  expect(slashName({ id: 'agent:shout', kind: 'command', label: '/shout' })).toBe('shout');
  expect(slashName({ id: 'theme-dark', kind: 'command', label: '/theme-dark' })).toBe('theme-dark');
  expect(isAgentCommand({ id: 'agent:shout', kind: 'command', label: '/shout' })).toBe(true);
});

test('council threads omit conversation export from both the palette and thread menu', async ({ store }) => {
  const { threadMenuItems, pickThreadAction } = await import('./thread-menu');
  const { threadExport } = await import('./thread-export-request.svelte');
  await store.open('t-descriptors');
  const open = store.openThread!;
  open.councilId = 'cnl_test';
  expect(ids(store)).not.toContain('export-thread');
  expect(threadMenuItems(store, open, { exportConversation: true }).map(item => item.id)).not.toContain('export-thread');
  runCommand(store, 'export-thread', false);
  pickThreadAction(store, open, 'export-thread', { rename: () => {} });
  expect(threadExport.request).toBeNull();
});

test('one command stops every agent of every connected machine, parents first, once the user saw how many', async ({ ready }) => {
  const [here, there, away] = [await ready(), await ready(), await ready()];
  workspace.machines = [here, there, away].map(({ store }, at) => ({ id: `m${at}`, label: `m${at}`, store }));
  away.store.detach();
  // At rest, it waits for its subagent, and would go on by itself on hearing that the subagent was stopped.
  const parent = here.store.threads.find(thread => thread.status === 'idle' && !thread.parentThreadId)!;
  const child = here.store.rowOf('t-scheduler' as ThreadId)!;
  child.parentThreadId = parent.id;
  const calls = [here, there].map(({ client }) => vi.spyOn(client, 'call'));
  const stopped = () => calls.map(call => call.mock.calls.filter(([method]) => method === 'turns.stop').map(([, params]) => (params as { threadId: string }).threadId));
  const under = async ({ client, store }: typeof here) => {
    const { running, queued } = await client.call('scheduler.get', {});
    const later = store.threads.filter(thread => thread.retry || thread.wake || thread.backgroundWork);
    return [...new Set([...[...running, ...queued].map(turn => turn.threadId), ...later.map(thread => thread.id)])];
  };
  const [mine, theirs] = [[parent.id, ...await under(here)], await under(there)];
  expect(mine).toContain(child.id);

  runCommand(here.store, 'stop-agents', false);
  // The parent at rest is stopped and not counted.
  await vi.waitFor(() => expect(confirm.current?.body).toContain(`${mine.length + theirs.length - 1} conversations`));
  confirm.answer(false);
  await Promise.resolve();
  expect(stopped()).toEqual([[], []]);

  runCommand(here.store, 'stop-agents', false);
  await vi.waitFor(() => expect(confirm.current).not.toBeNull());
  confirm.answer(true);
  await vi.waitFor(() => expect(stopped().map(ids => ids.length)).toEqual([mine.length, theirs.length]));
  const [first, second] = stopped();
  expect(new Set(first)).toEqual(new Set(mine));
  expect(first!.indexOf(parent.id)).toBeLessThan(first!.indexOf(child.id));
  expect(new Set(second)).toEqual(new Set(theirs));

  // With nothing left to stop, it says so and asks nothing.
  for (const call of calls) call.mockResolvedValue({ running: [], queued: [] });
  for (const { store } of [here, there]) for (const thread of store.threads) Object.assign(thread, { retry: null, wake: null, backgroundWork: null });
  runCommand(here.store, 'stop-agents', false);
  await vi.waitFor(() => expect(here.store.error).toBe(strings.palette.stopEvery.none));
  expect(confirm.current).toBeNull();
});
