import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { MESSAGE_SEARCH_QUERY_LIMIT, RpcErrorCode } from '@boite/contracts';
import CommandPalette from './CommandPalette.svelte';
import { RpcFailure } from '../lib/client';
import { FakeClient } from '../lib/fake-client';
import { Store, store as primaryStore } from '../lib/store.svelte';
import * as palette from '../lib/palette';
import * as themePresets from '../lib/theme-presets';
import { followDesktopOf, setExperiment } from '../lib/experiments';
import { holdPaletteKeys } from '../lib/palette-typeahead';
import { strings } from '../lib/strings';
import { workspace } from '../lib/workspace.svelte';

let running: Record<string, unknown> | null = null;
let store: Store;
let client: FakeClient;

beforeEach(async () => {
  window.localStorage.clear();
  store = new Store();
  followDesktopOf(store);
  client = new FakeClient({ delayMs: 0 });
  store.attach(client);
  await store.connect();
  await store.open('t-descriptors');
  running = mount(CommandPalette, { target: document.body, props: { store } });
  flushSync();
});

afterEach(async () => {
  if (running) await unmount(running, { outro: false });
  running = null;
  store.detach();
  client.close();
  followDesktopOf(primaryStore);
  vi.useRealTimers();
  vi.restoreAllMocks();
  document.body.innerHTML = '';
  window.localStorage.clear();
});

function rows(): string[] {
  return Array.from(document.querySelectorAll('[data-testid=palette-row]')).map(
    (row) => row.getAttribute('data-palette-id') ?? ''
  );
}

function selectedId(): string | null {
  return document.querySelector('[data-testid=palette-row][aria-selected=true]')?.getAttribute('data-palette-id') ?? null;
}

async function type(text: string): Promise<void> {
  const input = document.querySelector<HTMLInputElement>('[data-testid=palette-input]');
  if (!input) throw new Error('no palette input');
  input.value = text;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  await tick();
}

function key(name: string): void {
  const input = document.querySelector<HTMLInputElement>('[data-testid=palette-input]');
  if (!input) throw new Error('no palette input');
  input.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true }));
  flushSync();
}

test('the Incidents command opens all projects only when enabled', async () => {
  store.paletteOpen = true;
  flushSync();
  await type('Incidents');
  expect(rows()).not.toContain('incidents');
  await client.call('settings.set', { incidents: true });
  await vi.waitFor(() => expect(rows()).toContain('incidents'));
  key('Enter');
  expect(store.page).toBe('incidents');
  expect(store.incidentPage?.projectId).toBeNull();
});

test.each([['2.0.0', false], ['2.0.0-test.0', true]])('session import in the palette on %s', async (version, visible) => {
  store.detach();
  client.close();
  client = new FakeClient({ delayMs: 0, version });
  store.attach(client);
  await store.connect();
  setExperiment('session-import', true);
  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('transcript history resume');
  expect(rows().includes('import-session')).toBe(visible);
  setExperiment('session-import', false);
});

test('closed until asked, then the recents come first and the commands after them', async () => {
  expect(document.querySelector('[data-testid=palette]')).toBeNull();

  store.paletteOpen = true;
  flushSync();
  await tick();

  expect(document.querySelector('[data-testid=palette]')).not.toBeNull();
  expect(document.activeElement?.getAttribute('data-testid')).toBe('palette-input');
  const ids = rows();
  // Every seeded thread first, then the commands; nothing typed, no project rows.
  expect(ids.slice(0, 4).sort()).toEqual(['thread:t-bench', 'thread:t-descriptors', 'thread:t-scheduler', 'thread:t-trace']);
  expect(ids).toContain('new-thread');
  expect(ids).toContain('settings');
  expect(ids.some((id) => id.startsWith('project:'))).toBe(false);
  expect(ids.at(-1)).toBe('archive');
  expect(selectedId()).toBe(ids[0]);
  // Threads stand under their state, the ones waiting for the user first, apart from the work agents do alone, the commands last.
  const sections = Array.from(document.querySelectorAll<HTMLElement>('[data-testid=palette-section]'));
  const of = (section: HTMLElement) => Array.from(section.querySelectorAll('[data-testid=palette-row]')).map((row) => row.getAttribute('data-palette-id'));
  expect(sections.map((section) => section.querySelector('[data-testid=palette-heading]')?.textContent)).toEqual(['Needs you', 'Recent', 'Commands']);
  expect(of(sections[0]!).sort()).toEqual(['thread:t-bench', 'thread:t-scheduler']);
  expect(of(sections[1]!).sort()).toEqual(['thread:t-descriptors', 'thread:t-trace']);
  // A row names its project at its end, since the heading no longer does.
  expect(document.querySelector('[data-palette-id="thread:t-descriptors"] [data-testid=palette-where]')?.textContent).toBe('notes');
  // A row says what its thread is doing, the way the sidebar does: the amber dot in the one slot, its word in its name.
  const asks = document.querySelector('[data-palette-id="thread:t-bench"] [data-testid=thread-state]');
  expect([asks?.getAttribute('data-state'), asks?.getAttribute('aria-label'), asks?.textContent?.trim()]).toEqual(['waiting', 'Needs you', '']);
  expect(document.body.textContent).toContain('Commands');
});

test('a project opens its conversations without replacing the open chat or starting a draft', async () => {
  const draft = vi.spyOn(store, 'startDraft');
  store.paletteOpen = true;
  flushSync();
  await tick();

  // "boite src" lands one word on the name, the other on the folder.
  await type('boite src');
  const project = rows().find((id) => id.startsWith('project:'));
  expect(project).toBe('project:["local","p-boite"]');
  expect(rows()).not.toContain('project:["local","p-notes"]');
  while (selectedId() !== project) key('ArrowDown');
  // WebKit sends the Enter that confirms an IME candidate with keyCode 229, after the composition ended.
  const input = document.querySelector<HTMLInputElement>('[data-testid=palette-input]')!;
  input.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
  input.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true }));
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', keyCode: 229, bubbles: true, cancelable: true }));
  flushSync();
  expect(store.paletteOpen).toBe(true);
  key('Enter');
  await new Promise((resolve) => setTimeout(resolve, 5));
  await tick();
  expect(draft).not.toHaveBeenCalled();
  expect(store.paletteOpen).toBe(true);
  expect(store.openThread?.id).toBe('t-descriptors');
  expect(document.activeElement).toBe(input);
  expect(rows()).toContain('thread:t-trace');
  expect(rows().every(id => id.startsWith('thread:'))).toBe(true);
  expect(rows()).not.toContain('thread:t-descriptors');
  key('Escape');
  await tick();
  expect(input.value).toBe('boite src');
  expect(selectedId()).toBe(project);
});

test('an Enter WebKitGTK reports with keyCode 229 after fast typing, with no composition, runs the row', async () => {
  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('toggle the sidebar');
  expect(rows()[0]).toBe('sidebar');
  const folded = store.sidebarCollapsed;
  const input = document.querySelector<HTMLInputElement>('[data-testid=palette-input]')!;
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', keyCode: 229, bubbles: true, cancelable: true }));
  flushSync();
  expect(store.paletteOpen).toBe(false);
  expect(store.sidebarCollapsed).toBe(!folded);
});

test('message results arrive under the rows already drawn, so a click or Enter aimed at one still reaches it', async () => {
  await client.call('turns.start', { threadId: 't-trace', prompt: 'Pick the theme of the dashboard.' });
  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('theme');
  const before = rows();
  expect(before[0]).toBe('theme-dark');
  await vi.waitFor(() => {
    flushSync();
    expect(document.querySelector('[data-section=mentions] [data-testid=palette-row]')).not.toBeNull();
  });
  expect(rows().slice(0, before.length)).toEqual(before);
  document.querySelector<HTMLElement>('[data-palette-id="theme-dark"]')!.click();
  expect(window.localStorage.getItem('boite.theme')).toBe('dark');
});

test('typing filters across threads and commands, the arrows move, Enter opens the thread', async () => {
  store.paletteOpen = true;
  flushSync();
  await tick();

  await type('sched');
  expect(rows()).toEqual(['thread:t-scheduler']);

  // A word the thread and a command share: both rows, and a query keeps the
  // list's order, the thread before the command however well each matches.
  await type('trace');
  expect(rows()).toEqual(['thread:t-trace', 'trace']);
  expect(selectedId()).toBe('thread:t-trace');
  key('ArrowDown');
  expect(selectedId()).toBe('trace');
  key('ArrowDown');
  expect(selectedId()).toBe('thread:t-trace');
  key('End');
  expect(selectedId()).toBe('trace');
  key('Home');
  key('Enter');

  await tick();
  expect(store.paletteOpen).toBe(false);
  await new Promise((resolve) => setTimeout(resolve, 5));
  expect(store.openThread?.id).toBe('t-trace');
});

test('metadata and message results coexist and Enter requests a page around the mention', async () => {
  const call = vi.spyOn(client, 'call');
  const turn = await client.call('turns.start', { threadId: 't-trace', prompt: 'Check the Echo trace collector.' });
  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('echo trace');
  expect(rows()).toContain('thread:t-trace');
  expect(document.querySelector('[data-palette-id="thread:t-trace"] [data-testid=palette-match-hint]')?.textContent).toContain('Echo');
  await vi.waitFor(() => {
    flushSync();
    expect(document.querySelector('[data-section=mentions] mark')?.textContent).toBe('Echo');
  });
  expect(document.querySelector('[data-section=mentions] .destination')?.textContent).toContain('Open passage');
  const id = rows().find(row => row.startsWith('mention:'))!;
  expect(rows().indexOf(id)).toBeGreaterThan(rows().indexOf('thread:t-trace'));
  while (selectedId() !== id) key('ArrowDown');
  key('Enter');
  await vi.waitFor(() => expect(store.messageSearchJump).toMatchObject({ threadId: 't-trace', query: 'echo trace' }));
  const target = store.messageSearchJump!.messageId;
  expect(call.mock.calls).toContainEqual(['threads.get', expect.objectContaining({ threadId: 't-trace', around: target }), expect.any(Object)]);
  expect(store.openThread?.messages.find(message => message.id === target)?.turnId).toBe(turn.id);
});

test('picking a mention calls onopen so phone navigation leaves the thread list', async () => {
  unmount(running!);
  const onopen = vi.fn();
  running = mount(CommandPalette, { target: document.body, props: { store, onopen } });
  await client.call('turns.start', { threadId: 't-trace', prompt: 'Inspect the cedar antenna.' });
  store.paletteOpen = true;
  flushSync();
  await type('cedar');
  const mention = await vi.waitFor(() => {
    flushSync();
    const row = document.querySelector<HTMLButtonElement>('[data-section=mentions] [data-testid=palette-row]');
    expect(row).not.toBeNull();
    return row!;
  });
  mention.click();
  expect(onopen).toHaveBeenCalledTimes(1);
});

test('a mention uses the same bounded query when searching and jumping', async () => {
  const call = vi.spyOn(client, 'call');
  await client.call('turns.start', { threadId: 't-trace', prompt: 'The cedar marker is here.' });
  store.paletteOpen = true;
  flushSync();
  const query = 'cedar'.padEnd(MESSAGE_SEARCH_QUERY_LIMIT);
  await type(query + 'absent');
  const mention = await vi.waitFor(() => {
    flushSync();
    const row = document.querySelector<HTMLButtonElement>('[data-section=mentions] [data-testid=palette-row]');
    expect(row?.querySelector('mark')?.textContent).toBe('cedar');
    return row!;
  });
  expect(call.mock.calls).toContainEqual(['threads.search', { query, replacePending: true }]);
  mention.click();
  await vi.waitFor(() => expect(store.messageSearchJump).toMatchObject({ threadId: 't-trace', query }));
});

test('a PDF without text opens at the received file, with no path or contents in search', async () => {
  const path = 'assets/handbook.pdf';
  vi.spyOn(globalThis, 'fetch').mockResolvedValue(new Response('privatebytes'));
  const message = await client.call('artifacts.publish', { threadId: 't-trace', path });
  const query = 'handbook.pdf';
  expect((await client.call('threads.search', { query })).matches).toMatchObject([{ messageId: message.id, snippet: query }]);
  store.paletteOpen = true;
  flushSync();
  await type(query);
  await vi.waitFor(() => {
    flushSync();
    expect(document.querySelector('[data-section=mentions] mark')?.textContent).toBe('handbook');
  });
  document.querySelector<HTMLButtonElement>('[data-section=mentions] button')!.click();
  await vi.waitFor(() => expect(store.messageSearchJump).toMatchObject({ threadId: 't-trace', messageId: message.id, query }));
  await client.call('threads.remove', { threadId: 't-trace' });
  expect((await client.call('threads.search', { query })).matches).toEqual([]);
});

test('the palette names unavailable machines and searches them on recovery without losing the query', async () => {
  const other = new Store();
  other.machineId = 'two';
  const remote = new FakeClient({ delayMs: 0 });
  other.attach(remote);
  await other.connect();
  try {
    other.connection = 'closed';
    const calls = vi.spyOn(remote, 'call');
    vi.spyOn(workspace, 'machinesOr').mockReturnValue([{ id: 'one', label: 'Desk', store }, { id: 'two', label: 'Laptop', store: other }]);
    store.paletteOpen = true;
    flushSync();
    await type('trace');
    const hint = () => document.querySelector('[data-testid=palette-search-hint]');
    expect(hint()?.textContent).toContain('Laptop');
    expect(rows()).toContain('thread:t-trace');
    other.core!.features!.messageSearch = false;
    other.connection = 'ready';
    flushSync();
    expect(hint()?.textContent).toContain('Laptop');
    other.core!.features!.messageSearch = true;
    await vi.waitFor(() => {
      flushSync();
      expect(calls.mock.calls).toContainEqual(['threads.search', { query: 'trace', replacePending: true }]);
      expect(hint()).toBeNull();
    });
    expect(document.querySelector<HTMLInputElement>('[data-testid=palette-input]')?.value).toBe('trace');
  } finally {
    other.detach();
    remote.close();
  }
});

test('retry keeps matches from healthy machines and only calls the failed machine', async () => {
  const other = new Store();
  other.machineId = 'two';
  const remote = new FakeClient({ delayMs: 0 });
  other.attach(remote);
  await other.connect();
  try {
    await client.call('turns.start', { threadId: 't-trace', prompt: 'Check the Echo trace collector.' });
    const healthy = vi.spyOn(client, 'call');
    const call = remote.call.bind(remote);
    let attempts = 0;
    vi.spyOn(remote, 'call').mockImplementation(async (method, params) => {
      if (method === 'threads.search' && ++attempts === 1) throw new Error('Try again');
      return call(method, params);
    });
    vi.spyOn(workspace, 'machinesOr').mockReturnValue([{ id: 'one', label: 'Desk', store }, { id: 'two', label: 'Laptop', store: other }]);
    store.paletteOpen = true;
    flushSync();
    await type('echo trace');
    const button = () => document.querySelector<HTMLButtonElement>('[data-testid=palette-search-hint] button');
    const match = () => rows().find(row => row.startsWith('mention:'));
    await vi.waitFor(() => { expect(button()).not.toBeNull(); expect(match()).toBeDefined(); });
    const before = match();
    button()!.click();
    flushSync();
    expect(match()).toBe(before);
    await vi.waitFor(() => expect(attempts).toBe(2));
    expect(healthy.mock.calls.filter(([method]) => method === 'threads.search')).toHaveLength(1);
  } finally { other.detach(); remote.close(); }
});

test('message search debounces typing, sends a newer query while an older one waits, and reports only current failures', async () => {
  vi.useFakeTimers();
  let rejectFirst!: (error: Error) => void;
  const first = new Promise<never>((_, reject) => { rejectFirst = reject; });
  const queries: string[] = [];
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method !== 'threads.search') return call(method, params);
    const { query } = params as { query: string };
    queries.push(query);
    if (query === 'first search') return first;
    if (query === 'older core') throw new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'missing' });
    throw new Error('Search failed');
  });
  const hint = () => document.querySelector('[data-testid=palette-search-hint]');
  store.paletteOpen = true;
  flushSync();
  await type('first search');
  await vi.advanceTimersByTimeAsync(119);
  expect(queries).toEqual([]);
  await vi.advanceTimersByTimeAsync(1);
  expect(queries).toEqual(['first search']);
  await type('superseded search');
  await vi.advanceTimersByTimeAsync(119);
  await type('older core');
  await vi.advanceTimersByTimeAsync(120);
  expect(queries).toEqual(['first search', 'older core']);
  rejectFirst(new Error('Superseded failure'));
  await vi.advanceTimersByTimeAsync(0);
  flushSync();
  expect(queries).toEqual(['first search', 'older core']);
  expect(hint()?.textContent).toContain('not searched');
  await type('trace');
  await vi.advanceTimersByTimeAsync(120);
  flushSync();
  expect(hint()?.getAttribute('role')).toBe('status');
  expect(rows()).toContain('thread:t-trace');
});

test('a command runs: settings opens on the tab asked, and Escape closes without picking', async () => {
  store.paletteOpen = true;
  flushSync();
  await tick();

  await type('providers');
  expect(rows()).toEqual(['providers']);
  key('Enter');
  expect(store.page).toBe('settings');
  expect(store.settingsTab).toBe('accounts');
  expect(store.paletteOpen).toBe(false);

  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('task manager');
  expect(rows()).toEqual(['task-manager']);
  key('Enter');
  expect(store.page).toBe('settings');
  expect(store.settingsTab).toBe('task-manager');
  expect(store.paletteOpen).toBe(false);

  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('zzzz');
  expect(rows()).toEqual([]);
  await vi.waitFor(() => expect(document.body.textContent).toContain('Nothing matches.'));
  key('Escape');
  expect(store.paletteOpen).toBe(false);
});

test('pin and unpin follow the open thread', async () => {
  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('pin this');
  expect(rows()).toEqual(['pin']);
  expect(document.body.textContent).toContain('Pin this conversation');
  key('Enter');
  await new Promise((resolve) => setTimeout(resolve, 5));
  expect(store.openThread?.pinned).toBe(true);

  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('pin this');
  expect(document.body.textContent).toContain('Unpin this conversation');
});

test('a load tick leaves the row the keyboard is on where it is', async () => {
  store.paletteOpen = true;
  flushSync();
  await tick();

  key('ArrowDown');
  key('ArrowDown');
  const picked = selectedId();
  expect(picked).toBe(rows()[2]);

  // The core pushes one of these a second for every thread with a live agent.
  client.sampleLoad('t-trace');
  client.sampleLoad('t-bench');
  flushSync();

  expect(rows()[2]).toBe(picked);
  expect(selectedId()).toBe(picked);

  // Typing still starts the walk over: that reset belongs to the query.
  await type('thread');
  expect(selectedId()).toBe(rows()[0]);
});

test('a closed search stops ranking live updates and reopening reads the latest titles', async () => {
  const ranking = vi.spyOn(palette, 'paletteSections');
  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('sched');
  expect(rows()).toEqual(['thread:t-scheduler']);
  key('Escape');
  // Keep the result during the exit animation, then leave no live search work.
  expect(rows()).toEqual(['thread:t-scheduler']);
  for (let i = 0; i < 3; i++) { await tick(); flushSync(); }
  expect(document.querySelector('[data-testid=palette]')).toBeNull();
  ranking.mockClear();
  for (let i = 0; i < 20; i++) {
    client.sampleLoad('t-scheduler');
    store.threads.find(thread => thread.id === 't-scheduler')!.status = i % 2 === 0 ? 'running' : 'idle';
    flushSync();
  }
  store.threads = store.threads.map(thread => thread.id === 't-scheduler' ? { ...thread, title: 'Latest scheduler title' } : thread);
  flushSync();
  expect(ranking).not.toHaveBeenCalled();
  store.paletteOpen = true;
  flushSync();
  await tick();
  expect(document.querySelector<HTMLInputElement>('[data-testid=palette-input]')?.value).toBe('');
  expect(document.body.textContent).toContain('Latest scheduler title');
  expect(ranking).toHaveBeenCalled();
});

test('Escape on a row closes, Tab stays in the search field, and closing gives the focus back', async () => {
  const before = document.createElement('button');
  document.body.append(before);
  before.focus();
  store.paletteOpen = true;
  flushSync();
  await tick();

  const input = document.querySelector<HTMLInputElement>('[data-testid=palette-input]')!;
  const tab = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
  input.dispatchEvent(tab);
  flushSync();
  expect(tab.defaultPrevented).toBe(true);
  expect(document.activeElement).toBe(input);

  // A row the pointer focused still answers Escape.
  const row = document.querySelector<HTMLElement>('[data-testid=palette-row]')!;
  row.focus();
  row.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  flushSync();
  await tick();
  expect(store.paletteOpen).toBe(false);
  expect(document.activeElement).toBe(before);
});

test('a subagent row names the thread that started it, and the parent title finds it', async () => {
  const parent = store.threads.find((thread) => !thread.parentThreadId && thread.projectId && !thread.archived)!;
  store.threads.push({ ...parent, id: 't-sub-explore', title: 'Explore the parser', parentThreadId: parent.id, lastUserMessageAt: Date.now() });
  store.paletteOpen = true;
  flushSync(); await tick();
  await type('Explore the parser');
  const row = document.querySelector<HTMLElement>('[data-testid=palette-row][data-palette-id$="t-sub-explore"]')!;
  expect(row.querySelector('[data-testid=palette-parent]')?.textContent).toBe(`in ${parent.title}`);
  // A thread of its own carries no such line.
  await type(parent.title);
  const own = document.querySelector<HTMLElement>(`[data-testid=palette-row][data-palette-id$="${parent.id}"]`)!;
  expect(own.querySelector('[data-testid=palette-parent]')).toBeNull();
  // The parent's name finds its helpers too.
  expect(rows().some((id) => id.endsWith('t-sub-explore'))).toBe(true);
});

test('done threads follow the finished ones, archived ones answer only to a query, and a subagent stands under its own state', async () => {
  const base = store.threads.find((thread) => thread.id === 't-descriptors')!;
  store.threads.push({ ...base, id: 't-helper', title: 'Loader helper', parentThreadId: base.id, status: 'running', lastUserMessageAt: Date.now() });
  const shelvedParent = store.threads.find((thread) => thread.id === 't-trace')!.title;
  store.threads.push({ ...base, id: 't-orphan', title: 'Trace helper', parentThreadId: 't-trace', status: 'running', lastUserMessageAt: Date.now() });
  // Marked done and archived through the client, as the app does: neither stays in the Store's list, the palette reads them.
  await store.archive('t-trace', true);
  await store.archive('t-bench');
  expect(store.threads.some((thread) => thread.id === 't-trace' || thread.id === 't-bench')).toBe(false);
  store.paletteOpen = true;
  flushSync(); await tick();
  const shape = () => Array.from(document.querySelectorAll<HTMLElement>('[data-testid=palette-section]'))
    .filter((section) => section.dataset['section'] !== 'command')
    .map((section) => [section.dataset['section'], Array.from(section.querySelectorAll('[data-testid=palette-row]')).map((row) => row.getAttribute('data-palette-id')!.slice('thread:'.length))]);
  await vi.waitFor(() => { flushSync(); expect(shape().map(([id]) => id)).toContain('done'); });
  expect(shape().map(([id]) => id)).not.toContain('archived');
  const order = shape().map(([id]) => id);
  // Done closes the list: after what waits for the user, what runs and what finished.
  expect(order.at(-1)).toBe('done');
  expect(order.slice(0, 2)).toEqual(['needs', 'running']);
  expect(shape().find(([id]) => id === 'done')![1]).toEqual(['t-trace']);
  expect(shape().find(([id]) => id === 'running')![1]).toContain('t-helper');
  expect(document.querySelector('[data-palette-id="thread:t-helper"]')?.classList.contains('sub')).toBe(true);
  // A helper names its parent though the parent left the Store's list.
  expect(document.querySelector('[data-palette-id="thread:t-orphan"] [data-testid=palette-parent]')?.textContent).toBe(`in ${shelvedParent}`);
  await type('bench');
  expect(shape().find(([id]) => id === 'archived')![1]).toEqual(['t-bench']);
  // An archived row opens its thread, though the Store never listed it.
  document.querySelector<HTMLElement>('[data-palette-id="thread:t-bench"]')!.click();
  await vi.waitFor(() => expect(store.openThread?.id).toBe('t-bench'));
});

// The keyboard's ring marked the first row after a new query or a reopen, though no key had moved there.
test('the keyboard ring leaves with a new query and with a reopen', async () => {
  const ringed = () => document.querySelectorAll('[data-testid=palette-row].keyed').length;
  store.paletteOpen = true;
  flushSync();
  await tick();
  key('ArrowDown');
  expect(ringed()).toBe(1);
  await type('trace');
  expect(ringed()).toBe(0);

  key('ArrowDown');
  expect(ringed()).toBe(1);
  store.paletteOpen = false;
  flushSync();
  await tick();
  store.paletteOpen = true;
  flushSync();
  await tick();
  expect(ringed()).toBe(0);
});

test('a failed follow-up message search clears stale mentions above the error hint', async () => {
  const originalCall = client.call.bind(client);
  let fail = false;
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method !== 'threads.search') return originalCall(method as never, params as never);
    if (fail) throw new Error('search timeout');
    const { query } = params as { query: string };
    return {
      query,
      matches: [{ threadId: 't-trace', messageId: 'm-stale', role: 'assistant', snippet: `${query} found`, messageCreatedAt: 1, score: 3 }],
    };
  });
  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('alpha');
  await vi.waitFor(() => {
    flushSync();
    expect(document.querySelectorAll('[data-section=mentions] [data-testid=palette-row]').length).toBe(1);
  });
  fail = true;
  await type('beta');
  await vi.waitFor(() => {
    flushSync();
    expect(document.querySelector('[data-testid=palette-search-hint]')).not.toBeNull();
    expect(document.querySelectorAll('[data-section=mentions] [data-testid=palette-row]').length).toBe(0);
  });
  fail = false;
  document.querySelector<HTMLButtonElement>('[data-testid=palette-search-hint] button')!.click();
  await vi.waitFor(() => {
    flushSync();
    expect(document.querySelector('[data-section=mentions] mark')?.textContent).toBe('beta');
    expect(document.querySelector('[data-testid=palette-search-hint]')).toBeNull();
  });
});

test('what waits for the user stands apart from the work agents do alone, each request saying the action it expects', async () => {
  store.threads = store.threads.map((thread) => thread.id === 't-trace' ? { ...thread, status: 'running', lastUserMessageAt: Date.now() } : thread);
  store.paletteOpen = true;
  flushSync(); await tick();
  const section = (id: string) => document.querySelector<HTMLElement>(`[data-testid=palette-section][data-section="${id}"]`);
  const of = (element: HTMLElement | null) => Array.from(element?.querySelectorAll('[data-testid=palette-row]') ?? []).map((row) => row.getAttribute('data-palette-id'));
  // The list's words: "Needs you" first, then "Running".
  expect(Array.from(document.querySelectorAll('[data-testid=palette-heading]')).map((heading) => heading.textContent).slice(0, 2)).toEqual(['Needs you', 'Running']);
  expect(of(section('needs')).sort()).toEqual(['thread:t-bench', 'thread:t-scheduler']);
  expect(of(section('running'))).toEqual(['thread:t-trace']);
  const ask = (id: string) => document.querySelector(`[data-palette-id="thread:${id}"] [data-testid=palette-ask]`)?.textContent ?? null;
  expect(ask('t-scheduler')).toMatch(/^Answer/);
  expect(ask('t-bench')).toMatch(/^Allow or deny/);
  // Work under way asks nothing.
  expect(ask('t-trace')).toBeNull();
});

test('a query finds the only machine by its name, and picking it opens Machines and updates', async () => {
  store.paletteOpen = true;
  flushSync();
  await tick();
  // Nothing typed lists no machine: like projects, machines wait for a query.
  expect(rows().some((id) => id.startsWith('machine:'))).toBe(false);
  const name = store.core?.hostname ?? 'local';
  await type(name.slice(0, 5));
  const machine = rows().find((id) => id.startsWith('machine:'));
  expect(machine).toBeDefined();
  document.querySelector<HTMLElement>(`[data-palette-id="${machine}"]`)!.click();
  await vi.waitFor(() => expect(store.paletteOpen).toBe(false));
  expect(store.page).toBe('settings');
  expect(store.settingsTab).toBe('machines');
});

test('a query that is a command\'s whole name puts the command first, above the mentions, so Enter runs it', async () => {
  await client.call('turns.start', { threadId: 't-trace', prompt: 'Show the subagents of this thread.' });
  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('Show the subagents');
  await vi.waitFor(() => {
    flushSync();
    expect(document.querySelector('[data-section=mentions] [data-testid=palette-row]')).not.toBeNull();
  });
  expect(rows()[0]).toBe('subagents');
  expect(selectedId()).toBe('subagents');
  expect(document.querySelector('[data-testid=palette-legend]')?.textContent).toContain('Run command');
  expect(document.querySelector('[aria-selected=true] mark')?.textContent).toBe('Show');
});

test('the foot names the keys: the arrows move, Enter opens, Esc closes', async () => {
  store.paletteOpen = true;
  flushSync();
  await tick();
  const legend = document.querySelector('[data-testid=palette-legend]');
  expect(legend?.textContent).toContain('Move');
  expect(legend?.textContent).toContain('Enter');
  expect(legend?.textContent).toContain('Open');
  expect(legend?.textContent).toContain('Esc');
  expect(legend?.textContent).toContain('Close');
});

test('a file of the open thread\'s project answers a query and opens in the side panel', async () => {
  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('READ');
  await vi.waitFor(() => {
    flushSync();
    expect(rows()).toContain('file:README.md');
  });
  expect(document.querySelector('[data-section=file] [data-testid=palette-heading]')?.textContent).toBe('Files');
  // Files wait for a query: the list opens without them.
  await type('');
  await new Promise((resolve) => setTimeout(resolve, 150));
  flushSync();
  expect(rows().some((id) => id.startsWith('file:'))).toBe(false);
  await type('store.svelte');
  await vi.waitFor(() => {
    flushSync();
    expect(rows()).toContain('file:src/lib/store.svelte.ts');
  });
  document.querySelector<HTMLElement>('[data-palette-id="file:src/lib/store.svelte.ts"]')!.click();
  flushSync();
  expect(store.paletteOpen).toBe(false);
  expect(store.panel.state.activeSurfaceId).toBe('file:src/lib/store.svelte.ts');
});

test('files come under the rows on screen, which stay where they are', async () => {
  store.paletteOpen = true;
  flushSync();
  await tick();
  // The conversations done and archived are read as the palette opens.
  await type('parser');
  await vi.waitFor(() => { flushSync(); expect(rows()).toContain('thread:t-parser'); });
  await type('re');
  const drawn = rows();
  expect(drawn.some((id) => !id.startsWith('thread:') && !id.startsWith('project:'))).toBe(true);
  await vi.waitFor(() => {
    flushSync();
    expect(rows()).toContain('file:README.md');
  });
  expect(rows().slice(0, drawn.length)).toEqual(drawn);
});

test('each colour theme is a row under its own heading, the one in use checked, and picking one puts it in place', async () => {
  const used = vi.spyOn(themePresets, 'usePreset').mockImplementation(() => {});
  store.paletteOpen = true;
  flushSync();
  await tick();
  // The resting list stays short: the themes wait for a query.
  expect(rows().some((id) => id.startsWith('color-theme:'))).toBe(false);
  await type('theme');
  const themes = rows().filter((id) => id.startsWith('color-theme:'));
  expect(themes).toEqual(['default', 'oled', 'catppuccin', 'tokyo-night', 'nord', 'gruvbox', 'amethyst'].map((id) => `color-theme:${id}`));
  expect(document.querySelector('[data-section=theme] [data-testid=palette-heading]')?.textContent).toBe('Color themes');
  expect(document.querySelectorAll('[data-section=theme] .swatch')).toHaveLength(7);
  // Nothing edited: the original colours are in use.
  expect(document.querySelector('[data-palette-id="color-theme:default"] [data-testid=palette-current]')).not.toBeNull();
  expect(document.querySelectorAll('[data-section=theme] [data-testid=palette-current]')).toHaveLength(1);
  await type('nord');
  expect(rows()[0]).toBe('color-theme:nord');
  key('Enter');
  expect(used).toHaveBeenCalledWith('nord');
  expect(store.paletteOpen).toBe(false);
});

test('a long query is held to the words the search reads, typed, pasted or held on its way', async () => {
  const long = 'zebra '.repeat(500);
  holdPaletteKeys(() => true, () => {});
  for (const letter of long) window.dispatchEvent(new KeyboardEvent('keydown', { key: letter }));
  store.paletteOpen = true;
  flushSync();
  await tick(); await tick();
  const input = document.querySelector<HTMLInputElement>('[data-testid=palette-input]')!;
  expect(input.maxLength).toBe(MESSAGE_SEARCH_QUERY_LIMIT);
  expect(input.value).toBe(long.slice(0, MESSAGE_SEARCH_QUERY_LIMIT));
});

test('a phone lists the commands without their chords, under a placeholder its field holds whole', async () => {
  const wide = window.matchMedia;
  const phone = (query: string) => ({ matches: query.includes('max-width: 720px'), media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false });
  if (running) await unmount(running, { outro: false });
  vi.stubGlobal('matchMedia', phone);
  try {
    running = mount(CommandPalette, { target: document.body, props: { store } });
    store.paletteOpen = true;
    flushSync();
    await tick();
    expect(rows()).toContain('settings');
    expect(rows()).not.toContain('sidebar');
    expect(document.querySelector('[data-testid=palette-row] .kbd')).toBeNull();
    expect(document.querySelector('[data-testid=palette-legend]')).toBeNull();
    // A focused field drops its ellipsis: the long sentence would stop mid-word beside the close button.
    const input = document.querySelector<HTMLInputElement>('[data-testid=palette-input]')!;
    expect(input.placeholder).toBe(strings.palette.searchAll);
    expect(input.getAttribute('aria-label')).toBe(strings.palette.placeholder);
  } finally {
    vi.unstubAllGlobals();
    window.matchMedia = wide;
  }
});

test('searching an internal status shows its display name', async () => {
  store.paletteOpen = true;
  flushSync();
  await tick();
  await type('idle');
  expect(document.querySelector('[data-testid=palette-match-hint]')?.textContent).toBe('Status: Idle');
});

test('the field is a combobox that names the selected row, its list and their headings', async () => {
  store.paletteOpen = true;
  flushSync(); await tick();
  const input = document.querySelector<HTMLInputElement>('[data-testid=palette-input]')!;
  const list = document.querySelector<HTMLElement>('[data-testid=palette-list]')!;
  expect(input.getAttribute('role')).toBe('combobox');
  expect(input.getAttribute('aria-expanded')).toBe('true');
  expect(input.getAttribute('aria-controls')).toBe(list.id);
  expect(list.getAttribute('aria-label')).toBeTruthy();
  const active = () => document.getElementById(input.getAttribute('aria-activedescendant')!);
  const first = active();
  expect(first?.getAttribute('aria-selected')).toBe('true');
  key('ArrowDown');
  expect(active()).not.toBe(first);
  expect(active()?.getAttribute('aria-selected')).toBe('true');
  await type('zzzqqqxxx');
  expect(input.getAttribute('aria-expanded')).toBe('false');
  expect(input.hasAttribute('aria-activedescendant')).toBe(false);
});

test('archived work of a bot without a project is found by its title, before a near miss', async () => {
  const base = store.threads.find((thread) => thread.id === 't-descriptors')!;
  store.threads.push({ ...base, id: 't-near', title: 'somaloga tido lise' });
  const held = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: never) => method === 'threads.archived'
    ? Promise.resolve([{ ...base, id: 't-tidy', title: 'Tidy the notes', projectId: null, parentThreadId: 'bot-thread', parentIsBot: true, archived: true, archivedAt: 1 },
      { ...base, id: 't-helper', title: 'Tidy helper', projectId: null, parentThreadId: 't-descriptors', archived: true, archivedAt: 1 }])
    : held(method as never, params)) as never);
  store.paletteOpen = true;
  flushSync(); await tick();
  await type('Tidy');
  await vi.waitFor(() => { flushSync(); expect(rows()).toContain('thread:t-tidy'); });
  expect(rows().slice(0, 2)).toEqual(['thread:t-tidy', 'thread:t-near']);
  expect(rows()).not.toContain('thread:t-helper');
});
