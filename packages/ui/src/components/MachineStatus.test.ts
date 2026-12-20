import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import MachineStatus from './MachineStatus.svelte';

let mounted: ReturnType<typeof mount> | undefined;
let client: FakeClient;
let store: Store;
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  store?.detach(); client?.close();
  document.body.innerHTML = '';
});

test('one connected machine says nothing; a filter brings back the button, its name and Manage', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  mounted = mount(MachineStatus, { target: document.body, props: { store } });
  await settle();
  expect(document.querySelector('[data-testid=status-connection]')?.getAttribute('data-state')).toBe('ready');
  expect(document.querySelector('[data-testid=machine-status]')).toBeNull();
  // The limits left this menu for the sidebar gauge (LimitsButton.test.ts).
  expect(document.querySelector('[data-testid=nav-limits]')).toBeNull();
  await unmount(mounted);

  mounted = mount(MachineStatus, { target: document.body, props: { store, filter: 'local' } });
  await settle();
  expect(document.querySelector('[data-testid=machine-status] .name')?.textContent).toBeTruthy();
  const trigger = document.querySelector<HTMLButtonElement>('[data-testid=machine-status]')!;
  trigger.click();
  await settle();
  const menu = document.querySelector('[data-testid=machine-status-menu]');
  expect(menu?.querySelectorAll('[role=menuitemradio]')).toHaveLength(0);
  const manage = menu?.querySelector<HTMLButtonElement>('footer button');
  expect(manage?.textContent).toBe('Manage machines');
  menu?.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true, cancelable: true }));
  expect(document.activeElement).toBe(manage);
  const enter = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
  manage?.dispatchEvent(enter);
  expect(enter.defaultPrevented).toBe(false);
  manage!.click(); await settle();
  expect(store.page).toBe('settings');
  expect(store.settingsTab).toBe('machines');
});

test('an offline ring covers both states, words distinguish loss, and no connections crosses the monitor', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  // A Store is a class instance, which `$state` keeps as it is rather than proxying.
  const asleep = Object.assign(Object.create({}), { connection: 'closed', booted: true, threads: [], pairingRequired: false }) as Store;
  const before = workspace.machines;
  workspace.machines = [{ id: 'local', label: 'Desktop', store }, { id: 'http://laptop', label: 'Laptop', store: asleep }];
  try {
    mounted = mount(MachineStatus, { target: document.body, props: { store } });
    await settle();
    const button = document.querySelector<HTMLButtonElement>('[data-testid=machine-status]')!;
    expect(button.querySelector('[data-testid=machine-offline]')).not.toBeNull();
    // The glyph says which machines and how, in words: each name and its state.
    expect(button.getAttribute('aria-label')).toBe('Machines · Desktop: Connected, Laptop: Offline');
    expect(document.querySelector('.machines')?.classList.contains('problem')).toBe(false);

    // The same machine lost with a turn still running there wears the same ring, never a warning sign, but its own words.
    await unmount(mounted);
    const lost = Object.assign(Object.create({}), { connection: 'closed', booted: true, threads: [{ id: 't', status: 'running' }], pairingRequired: false }) as Store;
    workspace.machines = [{ id: 'local', label: 'Desktop', store }, { id: 'http://laptop', label: 'Laptop', store: lost }];
    mounted = mount(MachineStatus, { target: document.body, props: { store } });
    await settle();
    const again = document.querySelector<HTMLButtonElement>('[data-testid=machine-status]')!;
    expect(again.querySelector('[data-testid=machine-offline]')).not.toBeNull();
    expect(again.getAttribute('aria-label')).toContain('Laptop: Connection lost');

    // None answers: the crossed monitor, no dot.
    await unmount(mounted);
    workspace.machines = [{ id: 'http://studio', label: 'Studio', store: lost }, { id: 'http://laptop', label: 'Laptop', store: asleep }];
    mounted = mount(MachineStatus, { target: document.body, props: { store } });
    await settle();
    const none = document.querySelector<HTMLButtonElement>('[data-testid=machine-status]')!;
    expect(none.querySelector('[data-testid=machine-all-offline]')).not.toBeNull();
    expect(none.querySelector('[data-testid=machine-offline], [data-testid=machine-online]')).toBeNull();
  } finally {
    workspace.machines = before;
  }
});

test('two machines under one name: the menu says which one lost its link and gives it Reconnect, the one switched off stays quiet', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  const asleep = Object.assign(Object.create({}), { connection: 'closed', booted: true, threads: [], pairingRequired: false }) as Store;
  const connect = vi.fn(async () => {});
  const lost = Object.assign(Object.create({}), { connection: 'closed', booted: true, threads: [{ id: 't', status: 'running' }], pairingRequired: false, connect }) as Store;
  const before = workspace.machines;
  workspace.machines = [{ id: 'local', label: 'Desktop', store }, { id: 'http://a', label: 'Laptop', store: asleep }, { id: 'http://b', label: 'Laptop', store: lost }];
  try {
    mounted = mount(MachineStatus, { target: document.body, props: { store } });
    await settle();
    const button = document.querySelector<HTMLButtonElement>('[data-testid=machine-status]')!;
    // The button's words count the one to look after and name each machine with its own state.
    expect(button.getAttribute('aria-label')).toBe('Machines · 1 needs attention. Desktop: Connected, Laptop: Offline, Laptop: Connection lost');
    button.click();
    await settle();
    const sheet = document.querySelector<HTMLElement>('[data-testid=machine-status-sheet]')!;
    // Opened on its button, from its left edge, rather than beside the rail.
    expect(sheet.closest('.popover')?.classList.contains('anchored')).toBe(true);
    const lines = [...sheet.querySelectorAll<HTMLElement>('[data-testid=machine-line]')];
    const read = (line: HTMLElement) => [line.querySelector('[data-machine-id]')?.getAttribute('data-machine-id'), line.dataset.health,
      line.querySelector('[data-testid=machine-line-state]')?.textContent, line.querySelector('[data-testid=machine-line-reconnect]') !== null];
    expect(lines.map(read)).toEqual([
      ['local', 'ready', 'Connected', false],
      ['http://a', 'offline', 'Offline', false],
      ['http://b', 'lost', 'Connection lost', true]
    ]);
    // The keyboard walks every row, Reconnect included, and Reconnect reaches the lost machine alone.
    const menu = document.querySelector<HTMLElement>('[data-testid=machine-status-menu]')!;
    const walk = () => { menu.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true })); return document.activeElement?.getAttribute('data-testid') ?? document.activeElement?.getAttribute('data-machine-id'); };
    menu.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true, cancelable: true }));
    expect(document.activeElement?.getAttribute('data-testid')).toBe('machine-filter-all');
    expect([walk(), walk(), walk(), walk(), walk()]).toEqual(['local', 'http://a', 'http://b', 'machine-line-reconnect', 'machine-status-manage']);
    document.querySelector<HTMLButtonElement>('[data-testid=machine-line-reconnect]')!.click();
    await settle();
    expect(connect).toHaveBeenCalledTimes(1);
    await unmount(mounted);
    mounted = mount(MachineStatus, { target: document.body, props: { store, filter: 'local' } });
    await settle();
    expect(document.querySelector('[data-testid=machine-status]')?.getAttribute('aria-label')).toContain('Laptop: Connection lost');
  } finally {
    workspace.machines = before;
  }
});
