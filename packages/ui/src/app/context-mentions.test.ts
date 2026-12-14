import { afterEach, beforeEach, expect, vi } from 'vitest';
import { flushSync } from 'svelte';
import { store } from '../lib/store.svelte';
import { strings } from '../lib/strings';
import { workspace } from '../lib/workspace.svelte';
import { rightPanel } from '../lib/right-panel.svelte';
import type { FakeClient } from '../lib/fake-client';
import { mountOnFake, openWorkbench, query, showMobileThreads, test, waitFor } from '../test/app';

vi.mock('@tauri-apps/plugin-opener', () => import('../test/opener'));

/*
 * A file or a conversation given to the box as context: dragged onto it, or
 * picked as "Add to message" from the menu a right click, a long press or the
 * menu key opens. The box gets the same plain mention its own `@` menu writes,
 * never the content.
 */

const input = () => query<HTMLTextAreaElement>('[data-testid=composer-input]');
const ADD = '[data-testid=context-menu] [data-value=add-to-message]';
/** A conversation as the box writes it: its address, then its title so the message reads. */
const named = (id: string, title = store.threads.find(thread => thread.id === id)!.title) => `@${id} (${title})`;

/** What the browser fires for a right click, a phone's long press (`long-press.ts`) or the menu key (at 0, 0). */
function openMenuOn(element: Element, x = 0, y = 0): void {
  element.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: x, clientY: y }));
}

/** `row` is where the row's menu lists it: the shared context menu, or a phone row's own sheet. */
async function pickAdd(element: Element, row = ADD): Promise<void> {
  openMenuOn(element);
  await waitFor(() => document.querySelector(row) !== null);
  query<HTMLButtonElement>(row).click();
}

/** The window's width, the way a resize sets it: jsdom's 1024 puts the panel over the chat beside the thread list. */
function windowWidth(width: number): void {
  Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: width });
  window.dispatchEvent(new Event('resize'));
}
// A desktop wide enough for the panel to sit beside the chat, unless a test narrows it.
beforeEach(() => windowWidth(1600));
afterEach(() => windowWidth(1024));

async function write(text: string): Promise<void> {
  const field = input();
  field.focus();
  field.value = text;
  field.setSelectionRange(text.length, text.length);
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await new Promise((resolve) => setTimeout(resolve, 0));
}

/** A mouse pointer event at a point: jsdom has no PointerEvent. */
function pointer(type: string, x: number, y: number): MouseEvent {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y });
  Object.defineProperties(event, { pointerType: { value: 'mouse' }, pointerId: { value: 1 }, isPrimary: { value: true } });
  return event;
}

/** jsdom lays nothing out: the element "under" the pointer is whatever the test says. */
function under(element: () => Element | null): void {
  Object.defineProperty(document, 'elementFromPoint', { configurable: true, value: () => element() });
}

/** Presses on `from`, travels and lets go over the box. */
function dragOntoComposer(from: Element): void {
  under(() => input());
  from.dispatchEvent(pointer('pointerdown', 10, 10));
  window.dispatchEvent(pointer('pointermove', 60, 60));
  window.dispatchEvent(pointer('pointermove', 400, 500));
  window.dispatchEvent(pointer('pointerup', 400, 500));
}

test('a file of the tree joins the message from its menu, from the keyboard and by a drag, as an @ mention', async () => {
  await openWorkbench();
  store.panel.openFiles();
  await waitFor(() => document.querySelector('[data-testid=files-row][data-path="README.md"]') !== null);
  await write('look at');
  // A right click on the row.
  await pickAdd(query('[data-testid=files-row][data-path="README.md"]'));
  await waitFor(() => input().value === 'look at @README.md ');
  expect(store.composerStates['t-trace']!.text).toBe('look at @README.md ');
  // The menu key on the focused row: the browser's contextmenu at 0, 0, same menu.
  const docs = query<HTMLButtonElement>('[data-testid=files-row][data-path="docs"]');
  docs.focus();
  await pickAdd(docs);
  await waitFor(() => input().value === 'look at @README.md @docs ');
  // A drag from the tree onto the box: no menu, the same mention, and the row does not open.
  docs.click();
  await waitFor(() => document.querySelector('[data-testid=files-row][data-path="docs/panel.md"]') !== null);
  const panelFile = query('[data-testid=files-row][data-path="docs/panel.md"]');
  dragOntoComposer(panelFile);
  await waitFor(() => input().value === 'look at @README.md @docs @docs/panel.md ');
  expect(store.panel.active?.kind).toBe('files');
  // A desktop drop hands the keyboard to the box, to type on from there.
  expect(document.activeElement).toBe(input());
});

/** Puts the box's caret, or a selection, where the user would have left it before turning to the panel. */
async function caretAt(text: string, start: number, end = start): Promise<void> {
  await write(text);
  input().setSelectionRange(start, end);
  store.composerStates['t-trace']!.selection = { start, end };
  input().blur();
}

test('a mention given mid-sentence leaves the caret past its space, so typing goes on as a new word', async () => {
  await openWorkbench();
  store.panel.openFiles();
  await waitFor(() => document.querySelector('[data-testid=files-row][data-path="README.md"]') !== null);
  const readme = () => query('[data-testid=files-row][data-path="README.md"]');
  const docs = () => query('[data-testid=files-row][data-path="docs"]');
  await caretAt('read next', 4);
  await pickAdd(readme());
  await waitFor(() => input().value === 'read @README.md next');
  const after = 'read @README.md '.length;
  await waitFor(() => input().selectionStart === after);
  expect(store.composerStates['t-trace']!.selection).toEqual({ start: after, end: after });
  // A second one at once, the box focused by the first: it follows the first, not the end.
  await pickAdd(docs());
  await waitFor(() => input().value === 'read @README.md @docs next');
  // Before a line break the mention takes its own space on its line, the caret stays there.
  await caretAt('check\nnext', 5);
  await pickAdd(readme());
  await waitFor(() => input().value === 'check @README.md \nnext');
  await waitFor(() => input().selectionStart === 'check @README.md '.length);
  // A selection left in the box is kept: the mention goes after it.
  await caretAt('read this next', 5, 9);
  await pickAdd(readme());
  await waitFor(() => input().value === 'read this @README.md next');
});

test('a panel maximized over the chat steps back when it gives a mention, so the box with it shows', async () => {
  await openWorkbench();
  store.panel.openFiles();
  await waitFor(() => document.querySelector('[data-testid=files-row][data-path="README.md"]') !== null);
  rightPanel.maximized = true;
  try {
    await pickAdd(query('[data-testid=files-row][data-path="README.md"]'));
    await waitFor(() => input().value === '@README.md ');
    expect(rightPanel.maximized).toBe(false);
    // The same from the thread list's menu, which the maximized panel leaves on screen.
    rightPanel.maximized = true;
    const other = [...document.querySelectorAll<HTMLElement>('[data-testid=thread-row]')].find(row => row.dataset.threadId !== 't-trace')!;
    await pickAdd(other.closest('.thread')!);
    await waitFor(() => input().value === `@README.md ${named(other.dataset.threadId!)} `);
    expect(rightPanel.maximized).toBe(false);
  } finally { rightPanel.maximized = false; }
});

test('a panel lying over a narrow window\'s chat steps aside when it gives a mention, so the box with it shows', async () => {
  windowWidth(900);
  await openWorkbench();
  store.panel.openFiles();
  await waitFor(() => rightPanel.over && document.querySelector('[data-testid=files-row][data-path="README.md"]') !== null);
  await pickAdd(query('[data-testid=files-row][data-path="README.md"]'));
  await waitFor(() => input().value === '@README.md ');
  await waitFor(() => !store.panel.state.isOpen);
  // Reopened at a width with room beside the chat, it stays where it is.
  windowWidth(1600);
  store.panel.openFiles();
  await waitFor(() => !rightPanel.over && document.querySelector('[data-testid=files-row][data-path="docs"]') !== null);
  await pickAdd(query('[data-testid=files-row][data-path="docs"]'));
  await waitFor(() => input().value === '@README.md @docs ');
  expect(store.panel.state.isOpen).toBe(true);
});

test('a conversation with no message box, a finished one, offers no Add to message', async () => {
  await openWorkbench();
  await store.archive('t-trace');
  await store.open('t-trace');
  await waitFor(() => document.querySelector('[data-testid=done-thread-notice]') !== null);
  expect(document.querySelector('[data-testid=composer-input]')).toBeNull();
  store.panel.openFiles();
  await waitFor(() => document.querySelector('[data-testid=files-row][data-path="README.md"]') !== null);
  openMenuOn(query('[data-testid=files-row][data-path="README.md"]'));
  await waitFor(() => document.querySelector('[data-testid=context-menu]') !== null);
  expect(document.querySelector(ADD)).toBeNull();
  expect(store.composerStates['t-trace']?.text ?? '').toBe('');
});

test('a box the core stopped, its worktree removed, takes no mention while it stays hidden', async () => {
  await openWorkbench();
  await waitFor(() => !store.busy);
  (store.client as unknown as FakeClient).removeWorktree('t-trace', { branch: 'trace', branchDeleted: false, reason: 'clean', removedAt: Date.now() });
  await waitFor(() => query<HTMLElement>('[data-testid=composer]').hidden === true);
  const other = [...document.querySelectorAll<HTMLElement>('[data-testid=thread-row]')].find(row => row.dataset.threadId !== 't-trace')!;
  openMenuOn(other.closest('.thread')!);
  await waitFor(() => document.querySelector('[data-testid=context-menu]') !== null);
  expect(document.querySelector(ADD)).toBeNull();
  expect(store.composerStates['t-trace']?.text ?? '').toBe('');
});

test('a drag that ends off the box leaves the message as it was', async () => {
  await openWorkbench();
  store.panel.openFiles();
  await waitFor(() => document.querySelector('[data-testid=files-row][data-path="README.md"]') !== null);
  await write('keep');
  const row = query('[data-testid=files-row][data-path="README.md"]');
  under(() => row);
  const box = query('[data-testid=composer]');
  row.dispatchEvent(pointer('pointerdown', 10, 10));
  window.dispatchEvent(pointer('pointermove', 60, 60));
  // On its way, the box says it takes it; over the box, that it would now.
  await waitFor(() => box.dataset.mention === 'awaited');
  under(() => input());
  window.dispatchEvent(pointer('pointermove', 400, 500));
  await waitFor(() => box.dataset.mention === 'armed');
  under(() => row);
  window.dispatchEvent(pointer('pointermove', 60, 60));
  window.dispatchEvent(pointer('pointerup', 60, 60));
  await waitFor(() => box.dataset.mention === undefined);
  expect(input().value).toBe('keep');
  // Escape over the box cancels: the release that follows writes nothing.
  under(() => row);
  row.dispatchEvent(pointer('pointerdown', 10, 10));
  window.dispatchEvent(pointer('pointermove', 60, 60));
  under(() => input());
  window.dispatchEvent(pointer('pointermove', 400, 500));
  await waitFor(() => box.dataset.mention === 'armed');
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await waitFor(() => box.dataset.mention === undefined);
  window.dispatchEvent(pointer('pointerup', 400, 500));
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(input().value).toBe('keep');
});

test('a maximized panel steps back while a drag is on its way to the box, and comes back unless the box took it', async () => {
  await openWorkbench();
  store.panel.openFiles();
  await waitFor(() => document.querySelector('[data-testid=files-row][data-path="README.md"]') !== null);
  const row = () => query('[data-testid=files-row][data-path="README.md"]');
  const drag = () => {
    under(() => row());
    row().dispatchEvent(pointer('pointerdown', 10, 10));
    window.dispatchEvent(pointer('pointermove', 60, 60));
  };
  rightPanel.maximized = true;
  try {
    // Let go off the box: the panel is maximized again, the message untouched.
    drag();
    expect(rightPanel.maximized).toBe(false);
    window.dispatchEvent(pointer('pointerup', 60, 60));
    expect(rightPanel.maximized).toBe(true);
    // Escape: the same.
    drag();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    expect(rightPanel.maximized).toBe(true);
    window.dispatchEvent(pointer('pointerup', 60, 60));
    // Onto the box: the mention, and the chat keeps its column.
    drag();
    under(() => input());
    window.dispatchEvent(pointer('pointermove', 400, 500));
    window.dispatchEvent(pointer('pointerup', 400, 500));
    await waitFor(() => input().value === '@README.md ');
    expect(rightPanel.maximized).toBe(false);
  } finally { rightPanel.maximized = false; }
});

test('a drag whose conversation changes on the way gives the new one nothing: its file names a path of the old one', async () => {
  await openWorkbench();
  store.panel.openFiles();
  await waitFor(() => document.querySelector('[data-testid=files-row][data-path="README.md"]') !== null);
  const row = query('[data-testid=files-row][data-path="README.md"]');
  under(() => row);
  row.dispatchEvent(pointer('pointerdown', 10, 10));
  window.dispatchEvent(pointer('pointermove', 60, 60));
  const other = [...document.querySelectorAll<HTMLElement>('[data-testid=thread-row]')].find(r => r.dataset.threadId !== 't-trace')!.dataset.threadId!;
  await store.open(other);
  await waitFor(() => store.openThread?.id === other && document.querySelector('[data-testid=composer-input]') !== null);
  under(() => input());
  window.dispatchEvent(pointer('pointermove', 400, 500));
  window.dispatchEvent(pointer('pointerup', 400, 500));
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(input().value).toBe('');
  expect(store.composerStates[other]?.text ?? '').toBe('');
});

test('a file drag whose conversation moves to another folder on the way gives nothing: its path named the old folder', async () => {
  await openWorkbench();
  store.panel.openFiles();
  await waitFor(() => document.querySelector('[data-testid=files-row][data-path="README.md"]') !== null);
  const row = query('[data-testid=files-row][data-path="README.md"]');
  under(() => row);
  row.dispatchEvent(pointer('pointerdown', 10, 10));
  window.dispatchEvent(pointer('pointermove', 60, 60));
  store.openThread = { ...store.openThread!, cwd: '/elsewhere' };
  under(() => input());
  window.dispatchEvent(pointer('pointermove', 400, 500));
  window.dispatchEvent(pointer('pointerup', 400, 500));
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(input().value).toBe('');
});

test('a conversation of the list dragged past a maximized panel: the panel steps back on the way, and comes back unless the box took it', async () => {
  await openWorkbench();
  store.panel.openFiles();
  const row = () => [...document.querySelectorAll<HTMLElement>('[data-testid=thread-row]')].find(r => r.dataset.threadId !== 't-trace')!.closest('.thread')!;
  await waitFor(() => document.querySelectorAll('[data-testid=thread-row]').length > 1);
  const otherId = row().querySelector<HTMLElement>('[data-testid=thread-row]')!.dataset.threadId!;
  const drag = () => {
    under(() => row());
    row().dispatchEvent(pointer('pointerdown', 10, 10));
    window.dispatchEvent(pointer('pointermove', 60, 60));
  };
  rightPanel.maximized = true;
  try {
    drag();
    expect(rightPanel.maximized).toBe(false);
    window.dispatchEvent(pointer('pointerup', 60, 60));
    expect(rightPanel.maximized).toBe(true);
    drag();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    expect(rightPanel.maximized).toBe(true);
    window.dispatchEvent(pointer('pointerup', 60, 60));
    drag();
    under(() => input());
    window.dispatchEvent(pointer('pointermove', 400, 500));
    window.dispatchEvent(pointer('pointerup', 400, 500));
    await waitFor(() => input().value === `${named(otherId)} `);
    expect(rightPanel.maximized).toBe(false);
  } finally { rightPanel.maximized = false; }
});

test('a conversation of the list dragged while another opens on the way gives the new one nothing', async () => {
  await openWorkbench();
  await waitFor(() => document.querySelectorAll('[data-testid=thread-row]').length > 2);
  const rows = [...document.querySelectorAll<HTMLElement>('[data-testid=thread-row]')].filter(r => r.dataset.threadId !== 't-trace');
  const dragged = rows[0]!, next = rows[1]!.dataset.threadId!;
  under(() => dragged.closest('.thread'));
  dragged.closest('.thread')!.dispatchEvent(pointer('pointerdown', 10, 10));
  window.dispatchEvent(pointer('pointermove', 60, 60));
  await store.open(next);
  await waitFor(() => store.openThread?.id === next && document.querySelector('[data-testid=composer-input]') !== null);
  under(() => input());
  window.dispatchEvent(pointer('pointermove', 400, 500));
  window.dispatchEvent(pointer('pointerup', 400, 500));
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(input().value).toBe('');
});

test('an open file joins the message from its tab, its tab menu and its own button', async () => {
  await openWorkbench();
  store.panel.openFile('docs/panel.md');
  await waitFor(() => document.querySelector('[data-testid=panel-tab][data-kind=file]') !== null);
  const tab = query('[data-testid=panel-tab][data-kind=file]');
  await pickAdd(tab);
  await waitFor(() => input().value === '@docs/panel.md ');
  await waitFor(() => document.querySelector('[data-testid=file-add-to-message]') !== null);
  query<HTMLButtonElement>('[data-testid=file-add-to-message]').click();
  await waitFor(() => input().value === '@docs/panel.md @docs/panel.md ');
  dragOntoComposer(query('[data-testid=panel-tab][data-kind=file]'));
  await waitFor(() => input().value === '@docs/panel.md @docs/panel.md @docs/panel.md ');
  // A press on its close corner never becomes a drag.
  dragOntoComposer(query('[data-testid=panel-tab][data-kind=file] [data-testid=panel-tab-close]'));
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(input().value).toBe('@docs/panel.md @docs/panel.md @docs/panel.md ');
  // Only a file's tab offers it: the tree's own tab names no file.
  store.panel.openFiles();
  await waitFor(() => document.querySelector('[data-testid=panel-tab][data-kind=files]') !== null);
  openMenuOn(query('[data-testid=panel-tab][data-kind=files]'));
  await waitFor(() => document.querySelector('[data-testid=context-menu]') !== null);
  expect(document.querySelector(ADD)).toBeNull();
});

test('a file tab of a floating panel drags its file, not the panel', async () => {
  await openWorkbench();
  rightPanel.floating = true;
  // Who holds the pointer: the drag once (`pointer-drag.ts`); the floating bar takes it too when it starts a move.
  let held = 0;
  Object.defineProperty(Element.prototype, 'setPointerCapture', { configurable: true, value() { held++; } });
  try {
    store.panel.openFile('docs/panel.md');
    await waitFor(() => document.querySelector('[data-testid=panel-tab][data-kind=file]') !== null);
    dragOntoComposer(query('[data-testid=panel-tab][data-kind=file]'));
    await waitFor(() => input().value === '@docs/panel.md ');
    expect(held).toBe(1);
  } finally {
    rightPanel.floating = false;
    delete (Element.prototype as { setPointerCapture?: unknown }).setPointerCapture;
  }
});

test('another conversation of the list joins the message as its thread address; the open one offers nothing', async () => {
  await mountOnFake();
  await waitFor(() => document.querySelectorAll('[data-testid=thread-row]').length > 1);
  const open = store.openThread!.id;
  const other = [...document.querySelectorAll<HTMLElement>('[data-testid=thread-row]')].find(row => row.dataset.threadId !== open)!;
  const otherId = other.dataset.threadId!;
  await write('see');
  await pickAdd(other.closest('.thread')!);
  await waitFor(() => input().value === `see ${named(otherId)} `);
  // The open conversation is what the box writes to: its menu has no such row.
  openMenuOn(query(`[data-testid=thread-row][data-thread-id="${open}"]`).closest('.thread')!);
  await waitFor(() => document.querySelector('[data-testid=context-menu]') !== null);
  expect(document.querySelector(ADD)).toBeNull();
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  // A drag of the row onto the box writes the same, and moves nothing.
  const project = store.threads.find(thread => thread.id === otherId)!.projectId;
  dragOntoComposer(other.closest('.thread')!);
  await waitFor(() => input().value === `see ${named(otherId)} ${named(otherId)} `);
  expect(store.threads.find(thread => thread.id === otherId)!.projectId).toBe(project);
  expect(workspace.active.openThread?.id).toBe(open);
  // A press on the row's menu button that drifts stays the button's: no mention.
  dragOntoComposer(other.closest('.thread')!.querySelector('[data-testid=thread-menu]')!);
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(input().value).toBe(`see ${named(otherId)} ${named(otherId)} `);
});

test('a finished conversation of the list joins the message from its menu and by a drag, and stays put away', async () => {
  await mountOnFake();
  await waitFor(() => document.querySelectorAll('[data-testid=thread-row]').length > 1);
  const open = store.openThread!.id;
  // An idle conversation of the seed, marked done.
  const done = store.threads.find(thread => thread.id === 't-trace')!;
  expect(done.id).not.toBe(open);
  await store.archive(done.id, true);
  // Its project's Done counter unfolds the finished rows.
  const toggle = `[data-testid=project][data-project-id="${done.projectId}"] [data-testid=project-done-toggle]`;
  await waitFor(() => document.querySelector(`[data-testid=done-thread][data-thread-id="${done.id}"]`) !== null || document.querySelector(toggle) !== null);
  if (!document.querySelector(`[data-testid=done-thread][data-thread-id="${done.id}"]`)) query<HTMLButtonElement>(toggle).click();
  const row = () => query(`[data-testid=done-thread][data-thread-id="${done.id}"]`);
  await waitFor(() => document.querySelector(`[data-testid=done-thread][data-thread-id="${done.id}"]`) !== null);
  await pickAdd(row());
  await waitFor(() => input().value === `${named(done.id, done.title)} `);
  // A drag of the row onto the box: the same, nothing opens and nothing is restored.
  dragOntoComposer(row());
  await waitFor(() => input().value === `${named(done.id, done.title)} ${named(done.id, done.title)} `);
  expect(workspace.active.openThread?.id).toBe(open);
  expect(store.threads.find(thread => thread.id === done.id)?.archived ?? true).toBe(true);
});

test('a subagent of the panel joins the message as its thread address', async () => {
  await mountOnFake('/?fake=1&team=1');
  await waitFor(() => document.querySelector('[data-thread-id="t-trace"]') !== null);
  query<HTMLButtonElement>('[data-thread-id="t-trace"]').click();
  await waitFor(() => store.openThread?.id === 't-trace');
  store.panel.open('agents');
  await waitFor(() => document.querySelector('[data-testid=delegation-member]') !== null);
  const member = query('[data-testid=delegation-member]');
  const child = member.dataset.agentId!;
  const title = store.delegation!.agents.find(agent => agent.thread.id === child)!.thread.title;
  await pickAdd(member);
  await waitFor(() => input().value === `${named(child, title)} `);
  // Its click still opens it, and a drag does not.
  dragOntoComposer(query(`[data-testid=delegation-member][data-agent-id="${child}"]`));
  await waitFor(() => input().value === `${named(child, title)} ${named(child, title)} `);
  expect(store.openThread?.id).toBe('t-trace');
});

test('on a phone, a long press on a conversation adds it and brings the box back', async ({ viewport }) => {
  viewport.resize(true);
  await mountOnFake();
  const open = store.openThread!.id;
  await showMobileThreads();
  await waitFor(() => document.querySelectorAll('[data-testid=mobile-row]').length > 1);
  const other = [...document.querySelectorAll<HTMLElement>('[data-testid=mobile-row]')].find(row => row.dataset.threadId !== open)!;
  const otherId = other.dataset.threadId!;
  await pickAdd(other.querySelector('.body')!, `[data-testid=mobile-thread-menu-${otherId}-menu] [data-value=add-to-message]`);
  await waitFor(() => store.composerStates[open]?.text === `${named(otherId)} `);
  flushSync();
  await waitFor(() => document.querySelector('[data-testid=mobile-list]') === null);
  expect(store.openThread?.id).toBe(open);
});

test('on a phone, a long press on a file of the panel adds it and the panel steps aside for the box', async ({ viewport }) => {
  viewport.resize(true);
  await mountOnFake();
  const open = store.openThread!.id;
  store.panel.openFiles();
  await waitFor(() => document.querySelector('[data-testid=files-row][data-path="README.md"]') !== null);
  await pickAdd(query('[data-testid=files-row][data-path="README.md"]'));
  await waitFor(() => store.composerStates[open]?.text === '@README.md ');
  await waitFor(() => !store.panel.state.isOpen);
});

test('Review in the Changes panel writes the review request in the box after what it holds', async () => {
  await openWorkbench();
  store.editComposerText('t-trace', 'Also check the docs');
  const submit = vi.spyOn(store, 'submit'), send = vi.spyOn(store, 'send');
  store.panel.openChanges();
  await waitFor(() => document.querySelector('[data-testid=changes-review]') !== null);
  query<HTMLButtonElement>('[data-testid=changes-review]').click();
  await waitFor(() => input().value === `Also check the docs\n\n${strings.changes.reviewPrompt}`);
  // Nothing leaves before the user sends it.
  expect(submit).not.toHaveBeenCalled();
  expect(send).not.toHaveBeenCalled();
  submit.mockRestore();
  send.mockRestore();
});

test('on a phone, Review in the Changes panel fills the box and the panel steps aside for it', async ({ viewport }) => {
  viewport.resize(true);
  await mountOnFake();
  const open = store.openThread!.id;
  store.panel.openChanges();
  await waitFor(() => document.querySelector('[data-testid=changes-review]') !== null);
  query<HTMLButtonElement>('[data-testid=changes-review]').click();
  await waitFor(() => store.composerStates[open]?.text === strings.changes.reviewPrompt);
  await waitFor(() => !store.panel.state.isOpen);
});
