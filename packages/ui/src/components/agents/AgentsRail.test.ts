import { expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../../test/fake-client';
import { phoneWidth } from '../../test/phone-width';
import { AgentsView, agentRows, previewOf } from '../../lib/agents.svelte';
import { workspace } from '../../lib/workspace.svelte';
import { minuteClock } from '../../lib/clock.svelte';
import { nextWakeLine } from '../../lib/schedule';
import { strings } from '../../lib/strings';
import AgentsRail from './AgentsRail.svelte';

test("a mochi row's picture is grey at rest and lit while the mochi needs the owner", async ({ ready }) => {
  const restore = phoneWidth();
  let rail: ReturnType<typeof mount> | null = null;
  try {
    const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const machine = workspace.machinesOr(store).find(m => m.store === store)!;
    const noop = () => {};
    rail = mount(AgentsRail, { target: document.body, props: { view, lists: [{ machine, view }], active: null, onopen: noop, onteam: noop, oncreate: noop, onengine: noop, onpane: noop } });
    flushSync();
    const idOf = (name: string) => agentRows(view.snapshot).find(row => row.profile.name === name)!.profile.id;
    const picture = (name: string) => document.querySelector(`[data-testid="agent-entry-${idOf(name)}"]`)?.closest('.agent-row')?.querySelector('.agent-avatar');
    // Pixel rests and Nova works: no notification, grey. Iris waits on a sign-in, Bolt failed, Mira has an answer not read.
    await vi.waitFor(() => expect(picture('Iris')).toBeTruthy());
    expect(picture('Pixel')!.hasAttribute('data-lit')).toBe(false);
    expect(picture('Nova')!.hasAttribute('data-lit')).toBe(false);
    expect(picture('Iris')!.hasAttribute('data-lit')).toBe(true);
    expect(picture('Bolt')!.hasAttribute('data-lit')).toBe(true);
    expect(picture('Mira')!.hasAttribute('data-lit')).toBe(true);
    // A resting row reads as the desktop card: its next wake or what it last said, never its description.
    const detail = (name: string) => {
      const line = document.querySelector(`[data-testid="agent-entry-${idOf(name)}"]`)?.closest('.agent-row')?.querySelector('[data-testid=agent-row-detail]');
      return line?.getAttribute('aria-label') ?? line?.textContent;
    };
    const mira = () => agentRows(view.snapshot).find(row => row.profile.name === 'Mira')!;
    expect(detail('Mira')).toBe(previewOf(mira().status!.last!.text));
    await client.call('threads.markRead', { threadId: mira().status!.threadId! });
    await view.refresh();
    flushSync();
    await vi.waitFor(() => expect(detail('Mira')).toBe(nextWakeLine(mira().status!.nextWake!, minuteClock.now)));
    expect(detail('Mira')).not.toBe(mira().profile.domain);
  } finally {
    if (rail) unmount(rail);
    restore();
  }
});

test("an offline machine's mochi keeps its missed answers count beside the machine's place", async ({ ready }) => {
  const restore = phoneWidth();
  let rail: ReturnType<typeof mount> | null = null;
  try {
    const here = await ready({ delayMs: 0 });
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    workspace.machines = [{ id: 'here', label: 'Here', store: here.store }, { id: 'builder', label: 'Builder', store }];
    const view = AgentsView.of(store);
    await view.refresh();
    const machine = workspace.machines[1]!;
    const noop = () => {};
    rail = mount(AgentsRail, { target: document.body, props: { view, lists: [{ machine, view }], active: null, onopen: noop, onteam: noop, oncreate: noop, onengine: noop, onpane: noop } });
    flushSync();
    const mira = agentRows(view.snapshot).find(row => row.profile.name === 'Mira')!;
    const row = () => document.querySelector(`[data-testid="agent-entry-${mira.profile.id}"]`)?.closest('.agent-row');
    await vi.waitFor(() => expect(row()?.querySelector('[data-testid="agent-unread-count"]')).toBeTruthy());
    // Its machine drops: the row names the machine as offline and still counts the answers Mira gave that nobody read.
    store.connection = 'closed';
    flushSync();
    expect(row()!.querySelector('[data-testid="agent-row-away"]')).toBeTruthy();
    expect(row()!.querySelector('[data-testid="agent-unread-count"]')?.textContent).toBe(String(mira.status!.unread));
  } finally {
    if (rail) unmount(rail);
    workspace.machines = [];
    restore();
  }
});

test('a machine with no mochi says so on the phone list, with the way to make one', async ({ ready }) => {
  const restore = phoneWidth();
  let rail: ReturnType<typeof mount> | null = null;
  try {
    const { store } = await ready({ delayMs: 0 });
    const view = AgentsView.of(store);
    await view.refresh();
    expect(agentRows(view.snapshot)).toEqual([]);
    const machine = workspace.machinesOr(store).find(m => m.store === store)!;
    const noop = () => {};
    const oncreate = vi.fn();
    rail = mount(AgentsRail, { target: document.body, props: { view, lists: [{ machine, view }], active: null, onopen: noop, onteam: noop, oncreate, onengine: noop, onpane: noop } });
    flushSync();
    const empty = document.querySelector('[data-testid="agents-rail-empty"]');
    expect(empty?.textContent).toContain('No mochis yet');
    document.querySelector<HTMLButtonElement>('[data-testid="agents-rail-first"]')!.click();
    expect(oncreate).toHaveBeenCalledOnce();
  } finally {
    if (rail) unmount(rail);
    restore();
  }
});

test('a paired phone reads its mochis and is told new ones are created on the computer and changed by asking them', async ({ ready }) => {
  const restore = phoneWidth();
  let rail: ReturnType<typeof mount> | null = null;
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true, principal: 'session' });
    const view = AgentsView.of(store);
    await view.refresh();
    const machine = workspace.machinesOr(store).find(m => m.store === store)!;
    const noop = () => {};
    rail = mount(AgentsRail, { target: document.body, props: { view, lists: [{ machine, view }], active: null, onopen: noop, onteam: noop, oncreate: noop, onengine: noop, onpane: noop } });
    flushSync();
    await vi.waitFor(() => expect(document.querySelectorAll('[data-testid^="agent-entry-"]').length).toBeGreaterThan(0));
    expect(document.querySelector('[data-testid="agents-guest"]')!.textContent).toBe(strings.agents.onComputer);
  } finally {
    if (rail) unmount(rail);
    restore();
  }
});
