import { expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../../test/fake-client';
import { AgentsView, openAgent, statusOf } from '../../lib/agents.svelte';
import { mochiPanel } from '../../lib/mochi-panel.svelte';
import { strings } from '../../lib/strings';
import AgentHeader from './AgentHeader.svelte';

test('a pause from the conversation menu reaches the mochi while its view is busy', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0, agentsDemo: true });
  const view = AgentsView.of(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const head = mount(AgentHeader, {
    target: document.body,
    props: { store, view, agent: nova, status: null, thread: null, onpane: () => {} },
  });
  try {
    view.pending = true;
    flushSync();
    document.querySelector<HTMLButtonElement>('button[data-testid=agent-menu]')!.click();
    flushSync();
    document.querySelector<HTMLButtonElement>('[data-value=pause]')!.click();
    await vi.waitFor(() => {
      expect(view.snapshot?.profiles.find(profile => profile.id === nova.id)?.status).toBe('paused');
    });
  } finally {
    view.pending = false;
    await unmount(head);
  }
});

// A bot whose account was removed read "Its last turn failed" under its name, a cause the banner
// beside it contradicted: the line now says what it needs.
test('a mochi whose account is gone says it needs an account, not that its last turn failed', async ({ ready }) => {
  let head: ReturnType<typeof mount> | null = null;
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const bolt = view.snapshot!.profiles.find(profile => profile.name === 'Bolt')!;
    const status = statusOf(view.snapshot, bolt.id);
    head = mount(AgentHeader, { target: document.body, props: { store, view, agent: bolt, status, thread: null, onpane: () => {}, onback: () => {} } });
    flushSync();
    const line = document.querySelector<HTMLElement>('[data-testid=agent-live-error]');
    expect(line?.textContent).toBe(strings.agents.needsAccount);
    expect(document.querySelector('[data-testid=agent-live]')?.textContent).not.toContain(strings.agents.state.error);
    // The desktop's header says the same, not the core's long sentence the banner already carries.
    unmount(head);
    head = mount(AgentHeader, { target: document.body, props: { store, view, agent: bolt, status, thread: null, onpane: () => {} } });
    flushSync();
    expect(document.querySelector('[data-testid=agent-live-error]')?.textContent).toBe(strings.agents.needsAccount);
  } finally {
    if (head) unmount(head);
  }
});

test('a failed mochi says so even while a shell it left behind still runs', async ({ ready }) => {
  let head: ReturnType<typeof mount> | null = null;
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
    const status = { ...statusOf(view.snapshot, nova.id)!, state: 'error' as const };
    const thread = { ...store.threads[0]!, status: 'idle' as const, backgroundWork: { kinds: ['shell' as const], since: Date.now() - 5000 } };
    head = mount(AgentHeader, { target: document.body, props: { store, view, agent: nova, status, thread, onpane: () => {}, onback: () => {} } });
    flushSync();
    expect(document.querySelector('[data-testid=agent-live]')?.getAttribute('data-state')).toBe('error');
    expect(document.querySelector('[data-testid=agent-live-error]')?.textContent).toBe(strings.agents.state.error);
  } finally {
    if (head) unmount(head);
  }
});

// At rest the head read only the mochi's role: when it would wake next was nowhere on screen.
test('a mochi at rest says its next wake in the header; a paused one keeps its state', async ({ ready }) => {
  let head: ReturnType<typeof mount> | null = null;
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const by = (name: string) => view.snapshot!.profiles.find(profile => profile.name === name)!;
    const line = () => document.querySelector('[data-testid=agent-live]')?.textContent ?? '';
    const mira = by('Mira');
    head = mount(AgentHeader, { target: document.body, props: { store, view, agent: mira, status: statusOf(view.snapshot, mira.id), thread: null, onpane: () => {} } });
    flushSync();
    expect(line()).toContain('Evening review');
    expect(line()).not.toBe(mira.domain);
    // A name cut by a narrow head is read whole on hover.
    expect(document.querySelector('.agent-head-name strong')?.getAttribute('title')).toBe(mira.name);
    unmount(head);
    // A paused mochi has no wake to announce: its state stays the line.
    const pixel = by('Pixel');
    head = mount(AgentHeader, { target: document.body, props: { store, view, agent: pixel, status: statusOf(view.snapshot, pixel.id), thread: null, onpane: () => {} } });
    flushSync();
    expect(line().trim()).toBe(strings.agents.state.paused);
  } finally {
    if (head) unmount(head);
  }
});

test("a desktop header's three buttons open the mochi's panel on their tab, and the lit one closes it", async ({ ready }) => {
  let head: ReturnType<typeof mount> | null = null;
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
    store.showAgents();
    await openAgent(store, nova.id);
    store.panel.hide();
    head = mount(AgentHeader, { target: document.body, props: { store, view, agent: nova, status: statusOf(view.snapshot, nova.id), thread: store.openThread, onpane: () => {} } });
    flushSync();
    const button = (tab: string) => document.querySelector<HTMLButtonElement>(`[data-testid=mochi-tab-${tab}]`)!;
    const pressed = () => ['activity', 'screen', 'card'].map(tab => button(tab).getAttribute('aria-pressed'));
    // The robot in its ring, the name and the live line stand before them, and no panel door.
    expect(document.querySelector('[data-testid=agent-header] .agent-avatar')).not.toBeNull();
    expect(document.querySelector('[data-testid=agent-desk-toggle]')).toBeNull();
    expect(pressed()).toEqual(['false', 'false', 'false']);
    button('screen').click();
    flushSync();
    expect([store.panelOpen, store.panel.active?.kind, mochiPanel.tab]).toEqual([true, 'desk', 'screen']);
    expect(pressed()).toEqual(['false', 'true', 'false']);
    // Another button turns the open panel to its tab; the lit one closes it.
    button('card').click();
    flushSync();
    expect([store.panelOpen, mochiPanel.tab]).toEqual([true, 'card']);
    expect(pressed()).toEqual(['false', 'false', 'true']);
    button('card').click();
    flushSync();
    expect(store.panelOpen).toBe(false);
    expect(pressed()).toEqual(['false', 'false', 'false']);
  } finally {
    mochiPanel.tab = 'activity';
    if (head) unmount(head);
  }
});
// With the list folded on a desktop, the header held only the name: no visible way back to the mochis.
test('a desktop header offers the way back to the mochi list only while the list is folded', async ({ ready }) => {
  let head: ReturnType<typeof mount> | null = null;
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
    store.sidebarCollapsed = false;
    head = mount(AgentHeader, { target: document.body, props: { store, view, agent: nova, status: null, thread: null, onpane: () => {} } });
    flushSync();
    const crumb = () => document.querySelector<HTMLButtonElement>('[data-testid=agent-list-crumb]');
    expect(crumb()).toBeNull();
    store.sidebarCollapsed = true;
    flushSync();
    expect(crumb()?.textContent?.trim()).toBe(strings.agents.heading);
    expect(crumb()?.title).toBe(strings.agents.backToList);
    crumb()!.click();
    await vi.waitFor(() => expect(store.sidebarCollapsed).toBe(false));
    flushSync();
    expect(crumb()).toBeNull();
  } finally {
    if (head) unmount(head);
  }
});
