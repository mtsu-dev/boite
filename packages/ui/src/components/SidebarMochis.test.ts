import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store, store as primaryStore } from '../lib/store.svelte';
import { followDesktopOf, setExperiment, writeExperiments } from '../lib/experiments';
import { workspace } from '../lib/workspace.svelte';
import { agentDirectory } from '../lib/agent-directory.svelte';
import { openAgent } from '../lib/agents.svelte';
import { projectThreadView } from '../lib/project-threads.svelte';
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
  // No mochi yet: the category says so, as the phone's list does, and what a mochi is.
  expect(document.querySelector('[data-testid=sidebar-mochis-none]')?.textContent).toBe('No mochis yet. A mochi keeps its name, memory and routines, and works on its own.');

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
  expect(document.querySelector('[data-testid=sidebar-mochis-none]')).toBeNull();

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

test("a mochi of the group's other machine keeps its threads folded until the window opens it there, and folds them again once the window leaves it", async () => {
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
  await vi.waitFor(() => expect(head()?.closest('[data-testid=sidebar-mochi-card]')?.querySelector('[data-testid=sidebar-mochi-desk]')).toBeTruthy());
  expect(head()!.getAttribute('aria-expanded')).toBe('false');
  expect(document.getElementById(head()!.getAttribute('aria-controls')!)!.inert).toBe(true);

  // A click on the card shows the Mochis page there, which opens the conversation.
  const novaId = head()!.dataset['agentId']!;
  workspace.showAgents(away.store, novaId);
  await openAgent(away.store, novaId);
  await vi.waitFor(() => expect(head()!.getAttribute('aria-expanded')).toBe('true'));
  expect(document.getElementById(head()!.getAttribute('aria-controls')!)!.inert).toBe(false);

  workspace.showAgents(home.store);
  await vi.waitFor(() => expect(head()!.getAttribute('aria-expanded')).toBe('false'));
});
