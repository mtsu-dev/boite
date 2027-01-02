import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { threadsNeedingYou } from '../lib/app-rail';
import { FakeClient } from '../lib/fake-client';
import { runCommand } from '../lib/command-table';
import { Store } from '../lib/store.svelte';
import { snoozeThread } from '../lib/snooze';
import { strings } from '../lib/strings';
import { workspace } from '../lib/workspace.svelte';
import Sidebar from './Sidebar.svelte';

let mounted: ReturnType<typeof mount> | undefined;
let client: FakeClient;
let store: Store;
const previousActive = workspace.active;
const settle = async () => { for (let i = 0; i < 30; i++) { await Promise.resolve(); flushSync(); } };
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined; store?.detach(); client?.close();
  workspace.machines = []; workspace.active = previousActive;
  vi.restoreAllMocks(); document.body.innerHTML = ''; localStorage.clear();
});

test('the chevron after the project name follows its rows through folding and reopening', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.setView('projects');
  mounted = mount(Sidebar, { target: document.body, props: { store } });
  await settle();
  const toggle = document.querySelector<HTMLButtonElement>('[data-testid=project-row][data-project-id=p-boite]')!;
  const body = document.getElementById(toggle.getAttribute('aria-controls')!)!;
  const check = (open: boolean) => {
    expect(toggle.querySelector('[data-testid=project-tile]')).not.toBeNull();
    const caret = toggle.querySelector('.names ~ .fold-caret');
    expect(caret).not.toBeNull();
    expect(caret!.classList.contains('open')).toBe(open);
    expect(toggle.getAttribute('aria-expanded')).toBe(String(open));
    expect(body.inert).toBe(!open);
    expect(!!toggle.querySelector('[data-testid=project-thread-count]')).toBe(!open);
  };
  check(true);
  toggle.click(); await settle();
  check(false);
  toggle.click(); await settle();
  check(true);
});

test('a machine out of reach keeps its project card\'s count of what needs the user, the rail badge\'s count', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  const thread = store.threadsOf('p-boite').find(t => !t.parentThreadId)!;
  store.threads = store.threads.map(t => t.id === thread.id ? { ...t, status: 'error', unread: true } : t);
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.setView('projects');
  mounted = mount(Sidebar, { target: document.body, props: { store } });
  await settle();
  const card = () => Number(document.querySelector<HTMLElement>('[data-testid=project][data-project-id=p-boite] [data-testid=project-waiting-count]')?.dataset.count ?? 0);
  const reached = card();
  expect(reached).toBeGreaterThan(0);
  store.connection = 'closed';
  await settle();
  expect(document.querySelector('[data-testid=project][data-project-id=p-boite]')).not.toBeNull();
  // Activity's badge sums every machine's (SidebarFoot.svelte): the card says the same while its machine is away.
  expect(card()).toBe(reached);
  expect(threadsNeedingYou([store])).toBeGreaterThanOrEqual(card());
});


test('Recent heads its rows by day, Today then Yesterday, under the pins', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  const today = new Date(); today.setHours(0, 0, 0, 0);
  const listed = store.threads.filter(t => !t.parentThreadId && !t.archived && t.projectId !== null);
  // Half spoken in today, the rest yesterday, none pinned: the heads alone order the days.
  store.threads = store.threads.map(t => {
    const index = listed.indexOf(t);
    return index < 0 ? t : { ...t, pinned: false, lastUserMessageAt: today.getTime() + (index % 2 ? -6 : 6) * 3_600_000 - index * 1000 };
  });
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.setView('recent');
  mounted = mount(Sidebar, { target: document.body, props: { store } });
  await settle();
  const heads = [...document.querySelectorAll('[data-testid=list-day]')].map(head => head.textContent?.trim());
  expect(heads).toEqual(['Today', 'Yesterday']);
  const day = document.querySelector('[data-testid=list-day] time');
  expect(day?.getAttribute('datetime')).toMatch(/^\d{4}-\d{2}-\d{2}$/);
});

test('opening outside the Recent window reveals the row and keeps its keyboard neighbours', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  const thread = store.openThread!;
  const now = Date.now();
  store.threads = Array.from({ length: 50 }, (_, i) => ({
    ...thread, id: 'row-' + i, status: 'waiting' as const, pinned: false, lastUserMessageAt: now - i * 1000,
  })).reverse();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.setView('recent');
  mounted = mount(Sidebar, { target: document.body, props: { store } });
  await settle();
  const target = '[data-testid=thread-row][data-thread-id="row-40"]';
  expect(document.querySelector(target)).toBeNull();
  store.openThread = { ...thread, id: 'row-40' };
  await settle();
  expect.soft(document.querySelector(target)).not.toBeNull();
  const select = vi.spyOn(workspace, 'select').mockResolvedValue();
  const opened = async (...commands: string[]) => {
    select.mockClear();
    for (const command of commands) runCommand(store, command, false);
    await new Promise(requestAnimationFrame);
    return select.mock.calls;
  };
  expect(await opened('thread-next')).toEqual([[store, 'row-41']]);
  expect(await opened('thread-previous')).toEqual([[store, 'row-39']]);
  expect(await opened('waiting-next')).toEqual([[store, 'row-41']]);
  // A key held down opens the conversation it stops on, not those it passes.
  expect(await opened('thread-next', 'thread-next', 'thread-next', 'thread-previous')).toEqual([[store, 'row-42']]);
});

test('a thread hidden until later leaves Recent for its fold, says when it comes back, and Show now lists it again', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  const thread = store.threadsOf('p-boite').find(t => !t.parentThreadId)!;
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.setView('recent');
  mounted = mount(Sidebar, { target: document.body, props: { store } });
  await settle();
  const row = () => document.querySelector(`[data-thread-id="${thread.id}"]`);
  expect(row()).not.toBeNull();
  expect(document.querySelector('[data-testid=recent-snoozed]')).toBeNull();
  expect(await snoozeThread(store, thread.id, Date.now() + 3_600_000)).toBe(true);
  // The row follows the core's thread.updated, sent before its answer.
  await vi.waitFor(async () => { await settle(); expect(row()).toBeNull(); });
  expect(store.threadsOf('p-boite').some(t => t.id === thread.id)).toBe(false);
  const toggle = document.querySelector<HTMLButtonElement>('[data-testid=recent-snoozed-toggle]')!;
  expect(toggle.textContent).toContain('Hidden until later');
  toggle.click(); await settle();
  expect(row()?.closest('[data-testid=recent-snoozed]')).not.toBeNull();
  // The line under its title says when it comes back.
  expect(document.querySelector('[data-testid=recent-snoozed] [data-testid=thread-snoozed]')?.textContent).toMatch(/^Back (today|tomorrow) at /);
  expect(await snoozeThread(store, thread.id, null)).toBe(true);
  await vi.waitFor(async () => { await settle(); expect(document.querySelector('[data-testid=recent-snoozed]')).toBeNull(); });
  expect(row()).not.toBeNull();
  workspace.setView('projects');
});

test('a project whose every conversation is hidden until later is no empty project', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  store.openThread = null;
  const kept = store.threadsOf('p-boite')[0]!;
  store.threads = [{ ...kept, status: 'idle', unread: false, pinned: false, snoozedUntil: Date.now() + 3_600_000 }];
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.setView('projects');
  mounted = mount(Sidebar, { target: document.body, props: { store } });
  await settle();
  const card = document.querySelector<HTMLElement>('[data-testid=project][data-project-id=p-boite]');
  expect(card).not.toBeNull();
  expect(card!.textContent).toContain(strings.sidebar.allSnoozed);
  expect(card!.textContent).not.toContain(strings.sidebar.noThreads);
});
