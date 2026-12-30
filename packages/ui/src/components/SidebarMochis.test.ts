import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store, store as primaryStore } from '../lib/store.svelte';
import { followDesktopOf, setExperiment, writeExperiments } from '../lib/experiments';
import { workspace } from '../lib/workspace.svelte';
import { agentDirectory } from '../lib/agent-directory.svelte';
import { openAgent } from '../lib/agents.svelte';
import { projectThreadView } from '../lib/project-threads.svelte';
import { mochiStacks } from '../lib/mochi-stacks.svelte';
import { contextMenu } from '../lib/context-menu.svelte';
import SidebarMochis from './SidebarMochis.svelte';

const closers: (() => void)[] = [];
const previousActive = workspace.active;

afterEach(() => {
  for (const close of closers.splice(0).reverse()) close();
  workspace.machines = []; workspace.active = previousActive;
  followDesktopOf(primaryStore);
  writeExperiments([]);
  projectThreadView.resetFolds();
  vi.restoreAllMocks(); document.body.innerHTML = ''; localStorage.clear();
});

async function settle(): Promise<void> {
  for (let i = 0; i < 12; i++) { await tick(); await Promise.resolve(); }
  flushSync();
}

/** A connected machine whose agents directory is followed, as App follows every machine's, recording each snapshot it asks for. */
async function machine(id: string, agentsDemo: boolean) {
  const client = new FakeClient({ delayMs: 0, agentsDemo });
  const store = new Store();
  store.attach(client);
  closers.push(() => { store.detach(); client.close(); });
  await store.connect();
  const snapshots: unknown[] = [];
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'agents.snapshot') snapshots.push(params);
    return call(method as never, params as never);
  }) as typeof client.call);
  closers.push(agentDirectory(store).watch());
  return { machine: { id, label: id, store }, store, snapshots };
}

test('a machine that joins the open Mochis category reads its desks without the others reading again, and gives its reader back as it leaves', async () => {
  const home = await machine('home', false);
  const away = await machine('away', true);
  followDesktopOf(home.store);
  setExperiment('resident-agents', true);
  workspace.machines = [home.machine]; workspace.active = home.store;
  const view = mount(SidebarMochis, { target: document.body, props: { store: home.store } });
  closers.push(() => { void unmount(view); });
  await settle();
  expect(agentDirectory(home.store).allDesks).toBe(true);
  expect(agentDirectory(away.store).allDesks).toBe(false);
  const homeReads = home.snapshots.length;
  // No mochi yet: one quiet row, what a mochi is under the pointer.
  expect(document.querySelector('[data-testid=sidebar-mochis-open]')?.getAttribute('title')).toBe('No mochis yet. A mochi keeps its name, memory and routines, and works on its own.');

  // The group's other machine arrives after the category opened: its mochis list the threads they handle.
  workspace.machines = [home.machine, away.machine];
  await settle();
  expect(agentDirectory(away.store).allDesks).toBe(true);
  expect(away.snapshots.at(-1)).toEqual({});
  const desk = () => [...document.querySelectorAll('[data-testid=sidebar-mochi-card]')]
    .find(card => card.querySelector('[data-testid=sidebar-mochi][data-machine-id="away"]')?.textContent?.includes('Nova'))
    ?.querySelectorAll('[data-testid=sidebar-mochi-desk] [data-testid=thread-row]').length ?? 0;
  await vi.waitFor(() => expect(desk()).toBeGreaterThan(0));
  expect(home.snapshots.length).toBe(homeReads);
  expect(document.querySelector('[data-testid=sidebar-mochis-open]')).toBeNull();
  expect(document.querySelector('[data-testid=sidebar-mochis-toggle]')).not.toBeNull();

  // It leaves: its reader goes with it, the other keeps its own.
  workspace.machines = [home.machine];
  await settle();
  expect(agentDirectory(away.store).allDesks).toBe(false);
  expect(agentDirectory(home.store).allDesks).toBe(true);
  expect(home.snapshots.length).toBe(homeReads);

  // Folding the category gives every reader back.
  projectThreadView.toggleFold('mochis');
  await settle();
  expect(agentDirectory(home.store).allDesks).toBe(false);
});

test('with no mochi on any machine the category is one row to the Mochis page and the owner\'s +, no count, fold or paragraph', async () => {
  const home = await machine('home', false);
  followDesktopOf(home.store);
  setExperiment('resident-agents', true);
  workspace.machines = [home.machine]; workspace.active = home.store;
  const view = mount(SidebarMochis, { target: document.body, props: { store: home.store } });
  closers.push(() => { void unmount(view); });
  await settle();

  const row = document.querySelector<HTMLButtonElement>('[data-testid=sidebar-mochis-open]')!;
  expect(row.tagName).toBe('BUTTON');
  expect(row.textContent?.trim()).toBe('Mochis');
  expect(row.hasAttribute('aria-expanded')).toBe(false);
  expect(document.querySelector('[data-testid=sidebar-mochis-toggle]')).toBeNull();
  expect(document.querySelector('[data-testid=sidebar-mochis] .fold-count')).toBeNull();
  expect(document.querySelector('[data-testid=sidebar-mochis] .fold-caret')).toBeNull();
  expect(document.querySelector('[data-testid=sidebar-mochis] p')).toBeNull();
  expect(document.querySelector('[data-testid=sidebar-mochis-add]')).not.toBeNull();

  // A button, so Tab and Return reach the page as a click does.
  row.focus();
  expect(document.activeElement).toBe(row);
  row.click();
  flushSync();
  expect(home.store.page).toBe('agents');
});

test.each([false, true])('a paired device cannot add a mochi (populated: %s)', async (agentsDemo) => {
  const client = new FakeClient({ delayMs: 0, principal: 'session', agentsDemo });
  const store = new Store();
  store.attach(client);
  closers.push(() => { store.detach(); client.close(); });
  await store.connect();
  closers.push(agentDirectory(store).watch());
  followDesktopOf(store);
  setExperiment('resident-agents', true);
  workspace.machines = [{ id: 'device', label: 'device', store }]; workspace.active = store;
  const view = mount(SidebarMochis, { target: document.body, props: { store } });
  closers.push(() => { void unmount(view); });
  await settle();

  expect(document.querySelector(agentsDemo ? '[data-testid=sidebar-mochis-toggle]' : '[data-testid=sidebar-mochis-open]')).not.toBeNull();
  expect(document.querySelector('[data-testid=sidebar-mochis-add]')).toBeNull();
});

test("a mochi of the group's other machine keeps its threads stacked while the window opens it there; only a click on the stack unfolds them, and this device remembers it", async () => {
  const home = await machine('home', false);
  const away = await machine('away', true);
  followDesktopOf(home.store);
  setExperiment('resident-agents', true);
  workspace.machines = [home.machine, away.machine]; workspace.active = home.store;
  // Each directory's first snapshot is in: a reader that came during it would wait for the next one.
  await settle();
  // The sidebar draws the window's machine, as App passes it.
  const view = mount(SidebarMochis, { target: document.body, props: { get store() { return workspace.active; } } });
  closers.push(() => { void unmount(view); });
  const head = () => [...document.querySelectorAll<HTMLElement>('[data-testid=sidebar-mochi][data-machine-id="away"]')].find(item => item.querySelector('.name')?.textContent === 'Nova');
  const stack = () => head()?.closest('[data-testid=sidebar-mochi-card]')?.querySelector<HTMLButtonElement>('[data-testid=sidebar-mochi-stack]');
  const rows = () => document.getElementById(stack()!.getAttribute('aria-controls')!)!;
  await vi.waitFor(() => expect(stack()).toBeTruthy());
  const key = `away:bot:${head()!.dataset['agentId']!}`;
  closers.push(() => { if (mochiStacks.open.includes(key)) mochiStacks.toggle(key); });
  expect(stack()!.getAttribute('aria-expanded')).toBe('false');
  expect(rows().inert).toBe(true);

  // Its conversation on screen leaves the list as it was.
  const novaId = head()!.dataset['agentId']!;
  workspace.showAgents(away.store, novaId);
  await openAgent(away.store, novaId);
  await vi.waitFor(() => expect(head()!.getAttribute('aria-current')).toBe('page'));
  expect(stack()!.getAttribute('aria-expanded')).toBe('false');

  stack()!.click();
  await settle();
  expect(stack()!.getAttribute('aria-expanded')).toBe('true');
  expect(rows().inert).toBe(false);
  expect(JSON.parse(localStorage.getItem('boite.mochis.open')!)).toEqual([key]);

  // Unfolded, it stays so wherever the window goes, until a click folds it.
  workspace.showAgents(home.store);
  await settle();
  expect(stack()!.getAttribute('aria-expanded')).toBe('true');
  stack()!.click();
  await settle();
  expect(stack()!.getAttribute('aria-expanded')).toBe('false');
  expect(JSON.parse(localStorage.getItem('boite.mochis.open')!)).toEqual([]);
});

/** The demo machine drawn alone in the Mochis category, its cards by name. */
async function demo() {
  const home = await machine('home', true);
  followDesktopOf(home.store);
  setExperiment('resident-agents', true);
  workspace.machines = [home.machine]; workspace.active = home.store;
  await settle();
  const view = mount(SidebarMochis, { target: document.body, props: { store: home.store } });
  closers.push(() => { void unmount(view); });
  const cards = () => [...document.querySelectorAll<HTMLElement>('[data-testid=sidebar-mochi-card]')];
  const names = () => cards().map(card => card.querySelector('.name')?.textContent);
  const card = (name: string) => cards().find(item => item.querySelector('.name')?.textContent === name);
  await vi.waitFor(() => expect(card('Iris') && card('Mira') && card('Nova')).toBeTruthy());
  return { ...home, cards, names, card };
}

test('the header keeps To do and To read, folded or open; a mochi can be in both, and listing them reads nothing', async () => {
  const { store, cards, card } = await demo();
  const calls = vi.mocked(store.client!.call);
  const asking = () => cards().filter(item => ['waiting', 'failed'].includes(item.querySelector<HTMLElement>('[data-testid=sidebar-mochi]')!.dataset['state']!));
  const unread = () => cards().filter(item => item.querySelector('[data-testid=sidebar-mochi-unread]'));
  await vi.waitFor(() => expect(unread().length).toBeGreaterThan(0));
  const toDo = () => document.querySelector<HTMLButtonElement>('.category-head [data-testid=sidebar-mochis-asks]');
  const toRead = () => document.querySelector<HTMLButtonElement>('.category-head [data-testid=sidebar-mochis-unread]');
  expect(toDo()!.dataset['count']).toBe(String(asking().length));
  expect(toRead()!.dataset['count']).toBe(String(unread().length));
  expect(toDo()!.textContent).toContain('To do');
  expect(toRead()!.textContent).toContain('To read');
  expect(card('Mira')!.querySelector('[data-testid=sidebar-mochi-unread]')).not.toBeNull();

  const order = cards();
  toRead()!.dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
  const preview = () => document.querySelector('[data-testid=mochi-preview]');
  await vi.waitFor(() => expect(preview()?.textContent).toContain('Mira'));
  expect(preview()?.querySelectorAll('button')).toHaveLength(unread().length);
  expect(contextMenu.current).toBeNull();
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
  await settle();
  expect(preview()).toBeNull();
  expect(cards()).toEqual(order);

  // Folded, both stay: two ways in, outside the fold button.
  document.querySelector<HTMLButtonElement>('[data-testid=sidebar-mochis-toggle]')!.click();
  await settle();
  expect(document.querySelector('[data-testid=sidebar-mochis-toggle]')!.getAttribute('aria-expanded')).toBe('false');
  expect(toDo()?.closest('[data-testid=sidebar-mochis-toggle]')).toBeNull();
  const before = calls.mock.calls.length;
  toRead()!.click();
  await settle();
  const menu = contextMenu.current!;
  expect(menu.items.map(item => item.label)).toContain('Mira');
  expect(menu.items.find(item => item.label === 'Mira')?.hint).toBe('1 new reply');
  toDo()!.click();
  await settle();
  expect(contextMenu.current!.items.map(item => item.label).sort()).toEqual(asking().map(item => item.querySelector('.name')!.textContent).sort());
  // Nothing was marked read by listing: no call went out, the count stands.
  expect(calls.mock.calls.slice(before).map(([method]) => method).filter(method => /read|seen/i.test(method))).toEqual([]);
  expect(toRead()!.dataset['count']).toBe(String(unread().length));
  // A pick opens that conversation.
  const show = vi.spyOn(workspace, 'showAgents').mockImplementation(() => {});
  const mira = card('Mira')!.querySelector<HTMLElement>('[data-testid=sidebar-mochi]')!.dataset['agentId'];
  toRead()!.click();
  await settle();
  contextMenu.current!.onpick(contextMenu.current!.items.find(item => item.label === 'Mira')!.id);
  expect(show).toHaveBeenCalledWith(store, mira);
  contextMenu.close();
});

test('pinned mochis lead in a small zone of their own, each once; what asks something still counts in the header', async () => {
  const { store, names, card, cards } = await demo();
  const profiles = (await store.client!.call('agents.snapshot', {})).profiles;
  const pin = async (name: string) => {
    const profile = profiles.find(row => row.name === name)!;
    await store.client!.call('agents.profile.save', { id: profile.id, expectedRevision: profile.revision, value: { ...profile, pinned: true } });
  };
  const asks = Number(document.querySelector<HTMLElement>('[data-testid=sidebar-mochis-asks]')!.dataset['count']);
  await pin('Mira');
  await pin('Iris');
  agentDirectory(store).reload();
  await vi.waitFor(() => expect(cards().filter(item => item.dataset['pinned'] === 'true').length).toBe(2));
  // The two pinned first, the separator after them, then the rest by what they do; no card twice.
  const order = names();
  expect(order.slice(0, 2).sort()).toEqual(['Iris', 'Mira']);
  expect(new Set(order).size).toBe(order.length);
  const end = document.querySelector('[data-testid=sidebar-mochis-pinned-end]')!;
  expect(card('Mira')!.compareDocumentPosition(end) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(end.compareDocumentPosition(card('Nova')!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  // The header's To do still counts every mochi that asks, pinned or not.
  expect(Number(document.querySelector<HTMLElement>('[data-testid=sidebar-mochis-asks]')!.dataset['count'])).toBe(asks);
});

test('a mochi at rest keeps its line under its name with its wake time at the right end; one that asks shows its request whole, its mark on its picture', async () => {
  const { store, card } = await demo();
  const selection = { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: 'low', permissionMode: 'bypassPermissions' as const };
  const scout = await store.client!.call('agents.profile.save', { value: { name: 'Juniper', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  await store.client!.call('agents.routine.save', { value: { agentId: scout.id, name: 'Night check', prompt: 'Check the builds.', schedule: { kind: 'daily', time: '20:00', timezone: 'UTC' }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null } });
  // Its first answer read: at rest, nothing to read.
  const thread = (await store.client!.call('agents.snapshot', {})).status.find(row => row.agentId === scout.id)!.threadId!;
  await store.client!.call('threads.markRead', { threadId: thread });
  agentDirectory(store).reload();
  await vi.waitFor(() => expect(card('Juniper')?.querySelector('[data-testid=sidebar-mochi-wake]')).toBeTruthy());
  const scoutCard = card('Juniper')!;
  const snapshotWake = (await store.client!.call('agents.snapshot', {})).status.find(row => row.agentId === scout.id)!.nextWake!.label;
  // The routine sits on its own line under the name, the time owns the right end, the whole date is in reach on focus and in the name read out.
  const live = scoutCard.querySelector('[data-testid=sidebar-mochi-live]')!;
  expect(live.classList.contains('live')).toBe(true);
  expect(live.textContent).toBe(snapshotWake);
  expect(scoutCard.querySelector('.name-line')!.contains(live)).toBe(false);
  const wake = scoutCard.querySelector<HTMLTimeElement>('[data-testid=sidebar-mochi-wake]')!;
  const head = scoutCard.querySelector<HTMLElement>('[data-testid=sidebar-mochi]')!;
  expect(head.lastElementChild === wake || wake.nextElementSibling?.matches('[data-testid=sidebar-mochi-unread]')).toBe(true);
  const full = scoutCard.querySelector('[data-testid=sidebar-mochi-wake-full]')!.textContent!;
  expect(wake.title).toBe(full);
  expect(head.getAttribute('aria-label')).toContain(full);
  expect(full.length).toBeGreaterThan(wake.textContent!.length);
  // Iris asks something: the reason whole on its own line, the amber mark on the picture's corner.
  const iris = card('Iris')!;
  expect(iris.querySelector('.face [data-testid=sidebar-mochi-mark]')?.getAttribute('data-state')).toBe('waiting');
  expect(iris.querySelector('[data-testid=sidebar-mochi-live]')?.getAttribute('title')).toBe(iris.querySelector('.live-text')?.textContent);
});
