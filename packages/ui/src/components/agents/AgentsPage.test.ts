import { expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../../test/fake-client';
import { AgentsView, agentOfThread, agentRows, openAgent } from '../../lib/agents.svelte';
import { rightPanel } from '../../lib/right-panel.svelte';
import { strings } from '../../lib/strings';
import { newBot, newTeam } from '../../lib/agents-view.svelte';
import { setExperiment } from '../../lib/experiments';
import AgentsPage from './AgentsPage.svelte';
import AgentDesk from './AgentDesk.svelte';
import SidebarMochis from '../SidebarMochis.svelte';
import { mochiPanel } from '../../lib/mochi-panel.svelte';
import TitleBar from '../TitleBar.svelte';
import { agentsChat } from '../../lib/keep-screen-on.svelte';
import { closeCoordination, openCoordination } from '../../lib/coordination-request.svelte';

test('an agent named on the way in opens alone: the default agent of the visit gives way to it', async ({ ready }) => {
  let page: ReturnType<typeof mount> | null = null;
  try {
    const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const rows = agentRows(view.snapshot);
    const named = rows.at(-1)!.profile;
    expect(named.id).not.toBe(rows[0]!.profile.id);
    // An ordinary thread is open when a link names the agent.
    expect(store.openThread?.agentSessionId).toBeFalsy();
    const call = vi.spyOn(client, 'call');
    store.showAgents(named.id);
    page = mount(AgentsPage, { target: document.body, props: { store } });
    flushSync();
    await vi.waitFor(() => expect(store.openThread?.agentSessionId).toBeTruthy());
    await new Promise(resolve => setTimeout(resolve, 50));
    const opened = call.mock.calls.filter(([method]) => method === 'agents.open').map(([, params]) => (params as { agentId: string }).agentId);
    expect(opened).toEqual([named.id]);
    expect(agentOfThread(view.snapshot, store.openThread!.id)?.id).toBe(named.id);
  } finally {
    if (page) unmount(page);
  }
});

for (const previousBot of [false, true]) test(`a background reload preserves a pending mochi selection (previous mochi: ${previousBot})`, async ({ ready }) => {
  let page: ReturnType<typeof mount> | null = null;
  let bar: ReturnType<typeof mount> | null = null;
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  try {
    const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const rows = agentRows(view.snapshot);
    if (previousBot) await openAgent(store, rows[0]!.profile.id);
    else await store.open('t-trace');
    const named = rows.at(-1)!.profile;
    const call = client.call.bind(client);
    let opening = false;
    vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
      if (method === 'agents.open') { opening = true; await gate; }
      return call(method, params);
    });
    store.showAgents(named.id);
    page = mount(AgentsPage, { target: document.body, props: { store } });
    // On a desktop the bot's name and buttons stand in the window's top bar.
    bar = mount(TitleBar, { target: document.body, props: { store } });
    flushSync();
    await vi.waitFor(() => expect(opening).toBe(true));
    await store.reload();
    release();
    await vi.waitFor(() => expect(agentOfThread(view.snapshot, store.openThread?.id)?.id).toBe(named.id));
    flushSync();
    expect(document.querySelector('[data-testid="agent-header"]')?.textContent).toContain(named.name);
    expect(document.querySelector('.agents-main [data-testid="composer-input"]')).not.toBeNull();
    expect(document.querySelector('.agents-main .agent-empty')).toBeNull();
  } finally {
    release();
    if (bar) await unmount(bar);
    if (page) await unmount(page);
  }
});

test('an open settings sheet stays open while the snapshot and the thread row change under it', async ({ ready }) => {
  let page: ReturnType<typeof mount> | null = null;
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const agent = agentRows(view.snapshot)[0]!.profile;
    store.showAgents(agent.id, 'settings');
    page = mount(AgentsPage, { target: document.body, props: { store } });
    flushSync();
    const sheet = () => document.querySelector('[data-testid="agent-sheet"]');
    await vi.waitFor(() => expect(sheet()).not.toBeNull());
    // The sheet covers the conversation: the screen's hold does not count it as on screen.
    expect(agentsChat.shown).toBe(false);
    // A status tick: the same agent, a new snapshot object.
    const before = view.snapshot;
    await view.refresh();
    expect(view.snapshot).not.toBe(before);
    flushSync();
    expect(sheet()?.classList.contains('closing')).toBe(false);
    // The open thread read again: the same thread, a new object.
    store.openThread = { ...store.openThread! };
    flushSync();
    expect(sheet()?.classList.contains('closing')).toBe(false);
  } finally {
    if (page) unmount(page);
  }
});

test('a desk kept shut by an open panel opens on the next visit: the first visit is not spent', async ({ ready }) => {
  // No desk seen and no panel left by an earlier test.
  localStorage.clear();
  rightPanel.load();
  let page: ReturnType<typeof mount> | null = null;
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const agent = agentRows(view.snapshot)[0]!.profile;
    await openAgent(store, agent.id);
    // The thread's panel already holds a surface: the desk does not push it aside.
    store.panel.open('files');
    page = mount(AgentsPage, { target: document.body, props: { store } });
    flushSync();
    await new Promise(resolve => setTimeout(resolve, 20));
    expect(store.panel.surfaces.map(s => s.kind)).toEqual(['files']);
    unmount(page); page = null;
    store.panel.closeAll();
    page = mount(AgentsPage, { target: document.body, props: { store } });
    flushSync();
    await vi.waitFor(() => expect(store.panel.surfaces.map(s => s.kind)).toEqual(['desk']));
  } finally {
    if (page) unmount(page);
  }
});

test('a phone held sideways opens the conversation with the desk shut, the visit left for a taller window', async ({ ready }) => {
  localStorage.clear();
  rightPanel.load();
  let page: ReturnType<typeof mount> | null = null;
  const origMatchMedia = window.matchMedia;
  window.matchMedia = vi.fn((query: string) => ({
    matches: query.includes('max-height: 500px'), media: query, onchange: null,
    addEventListener: () => {}, removeEventListener: () => {}, addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
  })) as typeof window.matchMedia;
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    await openAgent(store, agentRows(view.snapshot)[0]!.profile.id);
    page = mount(AgentsPage, { target: document.body, props: { store } });
    flushSync();
    await new Promise(resolve => setTimeout(resolve, 20));
    expect(store.openThread?.agentSessionId).toBeTruthy();
    expect(store.panel.surfaces).toEqual([]);
  } finally {
    if (page) unmount(page);
    window.matchMedia = origMatchMedia;
  }
});

test('a default mochi that cannot be opened offers a retry instead of loading forever', async ({ ready }) => {
  let page: ReturnType<typeof mount> | null = null;
  try {
    const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
    await AgentsView.of(store).refresh();
    const call = client.call.bind(client);
    let refuse = true;
    vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => method === 'agents.open' && refuse
      ? Promise.reject(new Error('agents.open: the core is busy')) : call(method as never, params as never)) as typeof client.call);
    page = mount(AgentsPage, { target: document.body, props: { store } });
    flushSync();
    const retry = () => document.querySelector<HTMLButtonElement>('[data-testid="agents-open-retry"]');
    await vi.waitFor(() => expect(retry()).not.toBeNull());
    expect(document.querySelector('[data-testid="agents-page"]')?.textContent).not.toContain(strings.app.loading);
    refuse = false;
    retry()!.click();
    await vi.waitFor(() => expect(store.openThread?.agentSessionId).toBeTruthy());
  } finally {
    if (page) unmount(page);
  }
});

test("a desktop's Mochis page is the open mochi's conversation, the list left to the sidebar; New mochi opens the form here", async ({ ready }) => {
  let page: ReturnType<typeof mount> | null = null;
  let bar: ReturnType<typeof mount> | null = null;
  let desk: ReturnType<typeof mount> | null = null;
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const nova = view.snapshot!.profiles.find(p => p.name === 'Nova')!;
    store.showAgents(nova.id);
    page = mount(AgentsPage, { target: document.body, props: { store } });
    bar = mount(TitleBar, { target: document.body, props: { store } });
    // The fake core seeds Nova's desk as its thread opens, without the change event the real core sends.
    await vi.waitFor(() => expect(store.openThread?.agentSessionId).toBeTruthy());
    await view.refresh();
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid=titlebar] [data-testid=agent-header]')).not.toBeNull(); });
    expect(agentsChat.shown).toBe(true);
    // The New team form over the conversation: not on screen for the screen's hold until it closes.
    setExperiment('teams', true);
    newTeam(store);
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid=team-dialog]')).not.toBeNull(); });
    expect(agentsChat.shown).toBe(false);
    document.querySelector<HTMLButtonElement>('[data-testid=team-dialog-close]')!.click();
    await vi.waitFor(() => { flushSync(); expect(agentsChat.shown).toBe(true); });
    setExperiment('teams', false);

    // No list of its own: the mochis sit at the sidebar's head, which stays.
    expect(document.querySelector('.agents-rail')).toBeNull();
    expect(document.querySelector('[data-testid^="agent-entry-"]')).toBeNull();
    expect(document.querySelector('[data-testid=agents-search-toggle]')).toBeNull();
    // The window's top bar carries the mochi's header: its robot, its name, its view menu, its live line and three panel buttons.
    const botHead = document.querySelector('[data-testid=agent-header]')!;
    expect(botHead.querySelector('.agent-avatar')).not.toBeNull();
    expect(botHead.querySelector('.agent-head-name')?.textContent).toBe(nova.name);
    expect(botHead.querySelector('[data-testid=agent-menu]')).not.toBeNull();
    expect(botHead.querySelector('[data-testid=agent-live]')?.textContent).toContain('Run the UI tests');
    expect([...botHead.querySelectorAll<HTMLElement>('[data-testid^=mochi-tab-]')].map(button => button.title))
      .toEqual([strings.agents.deskPanel.tabs.activity, strings.agents.deskPanel.tabs.screen, strings.agents.deskPanel.tabs.card]);
    expect(botHead.querySelector('[data-testid=agent-desk-toggle]')).toBeNull();

    // A row of its panel's Activity opens its thread.
    mochiPanel.tab = 'activity';
    desk = mount(AgentDesk, { target: document.body, props: { store } });
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid=bot-handling]')).not.toBeNull(); });
    const row = [...document.querySelectorAll<HTMLElement>('[data-testid=desk-card]')].find(node => node.querySelector('.desk-card-title')?.textContent === 'Fix login redirect loop')!;
    const id = row.dataset.thread!;
    row.querySelector<HTMLButtonElement>('.desk-card-open')!.click();
    await vi.waitFor(() => expect(store.openThread?.id).toBe(id));

    // The sidebar's "+" asks for a new mochi: the form opens on this page.
    newBot(store);
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid=agent-editor]')).not.toBeNull(); });
    expect(store.page).toBe('agents');
    // The form stands in the conversation's place, whatever thread the Store keeps open.
    expect(agentsChat.shown).toBe(false);
    // An error the form raised leaves with it: Cancel takes its bar away too.
    view.error = 'alone: refused';
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('.agent-error')).not.toBeNull(); });
    [...document.querySelectorAll<HTMLButtonElement>('[data-testid=agent-editor] button')].find(button => button.textContent === strings.common.cancel)!.click();
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid=agent-editor]')).toBeNull(); });
    expect(view.error).toBe('');
    expect(document.querySelector('.agent-error')).toBeNull();
  } finally {
    if (desk) unmount(desk);
    if (bar) unmount(bar);
    if (page) unmount(page);
    document.body.innerHTML = '';
    localStorage.clear();
  }
});
test('on a phone, Back during a pending mochi open cancels it so the late response does not reopen detail', async ({ ready }) => {
  let page: ReturnType<typeof mount> | null = null;
  const origMatchMedia = window.matchMedia;
  window.matchMedia = vi.fn((query: string) => ({
    matches: query.includes('max-width: 720px'),
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => false,
  })) as typeof window.matchMedia;
  try {
    const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const mira = view.snapshot!.profiles.find(p => p.name === 'Mira')!;
    const rawCall = client.call.bind(client);
    const openResolvers: (() => void)[] = [];
    vi.spyOn(client, 'call').mockImplementation(async (method: string, params?: unknown) => {
      if (method === 'agents.open') {
        await new Promise<void>(resolve => { openResolvers.push(resolve); });
      }
      return rawCall(method as never, params as never);
    });

    store.showAgents();
    page = mount(AgentsPage, { target: document.body, props: { store } });
    flushSync();

    const row = document.querySelector<HTMLButtonElement>(`[data-testid="agent-entry-${mira.id}"]`)!;
    expect(row).not.toBeNull();
    row.click();
    flushSync();
    expect(document.documentElement.classList.contains('agents-detail-open')).toBe(true);

    // Go back while agents.open is still in flight.
    const backBtn = document.querySelector<HTMLButtonElement>('.agent-mobile-back')!;
    expect(backBtn).not.toBeNull();
    backBtn.click();
    flushSync();
    expect(document.documentElement.classList.contains('agents-detail-open')).toBe(false);

    // Resolving the stale agents.open must not reopen detail or land the bot thread.
    openResolvers.shift()!();
    await new Promise(resolve => setTimeout(resolve, 40));
    flushSync();
    expect(document.documentElement.classList.contains('agents-detail-open')).toBe(false);
    expect(store.openThread?.agentSessionId).toBeFalsy();

    // Tap, Back, then immediately retap the same mochi: the cancelled first open settling must not drop the second open's detail/skeleton.
    row.click();
    flushSync();
    document.querySelector<HTMLButtonElement>('.agent-mobile-back')!.click();
    flushSync();
    row.click();
    flushSync();
    expect(document.documentElement.classList.contains('agents-detail-open')).toBe(true);
    openResolvers.shift()!();
    await new Promise(resolve => setTimeout(resolve, 40));
    flushSync();
    expect(document.documentElement.classList.contains('agents-detail-open')).toBe(true);
    openResolvers.shift()!();
    await vi.waitFor(() => expect(store.openThread?.agentSessionId).toBeTruthy());
  } finally {
    if (page) unmount(page);
    window.matchMedia = origMatchMedia;
    document.body.innerHTML = '';
  }
});

test('re-selecting the already open mochi in the sidebar cancels an in-flight open for a different mochi', async ({ ready }) => {
  let page: ReturnType<typeof mount> | null = null;
  let list: ReturnType<typeof mount> | null = null;
  try {
    const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const rows = agentRows(view.snapshot);
    const first = rows[0]!.profile;
    const second = rows[1]!.profile;
    const rawCall = client.call.bind(client);
    let releaseSecond!: () => void;
    vi.spyOn(client, 'call').mockImplementation(async (method: string, params?: unknown) => {
      if (method === 'agents.open' && (params as { agentId?: string })?.agentId === second.id) {
        await new Promise<void>(resolve => { releaseSecond = resolve; });
      }
      return rawCall(method as never, params as never);
    });

    store.showAgents(first.id);
    page = mount(AgentsPage, { target: document.body, props: { store } });
    list = mount(SidebarMochis, { target: document.body, props: { store } });
    await vi.waitFor(() => expect(agentOfThread(view.snapshot, store.openThread?.id)?.id).toBe(first.id));
    flushSync();

    // Start opening a different mochi, then re-select the already open one before the second responds.
    const entry = (id: string) => document.querySelector<HTMLButtonElement>(`[data-testid=sidebar-mochi][data-agent-id="${id}"]`)!;
    entry(second.id).click();
    flushSync();
    entry(first.id).click();
    flushSync();

    releaseSecond();
    await new Promise(resolve => setTimeout(resolve, 40));
    flushSync();
    expect(agentOfThread(view.snapshot, store.openThread?.id)?.id).toBe(first.id);
  } finally {
    if (list) unmount(list);
    if (page) unmount(page);
    document.body.innerHTML = '';
    localStorage.clear();
  }
});
test.for([
  { how: 'retapping its row', settings: false },
  { how: 'following a link to its settings', settings: true },
])('on a phone, $how after the mochi\'s reread failed on a reconnect reads its conversation again', async ({ settings }, { ready }) => {
  let page: ReturnType<typeof mount> | null = null;
  const origMatchMedia = window.matchMedia;
  window.matchMedia = vi.fn((query: string) => ({
    matches: query.includes('max-width: 720px'), media: query, onchange: null,
    addEventListener: () => {}, removeEventListener: () => {}, addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
  })) as typeof window.matchMedia;
  try {
    const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const mira = view.snapshot!.profiles.find(p => p.name === 'Mira')!;
    store.showAgents();
    page = mount(AgentsPage, { target: document.body, props: { store } });
    flushSync();
    const row = () => document.querySelector<HTMLButtonElement>(`[data-testid="agent-entry-${mira.id}"]`)!;
    row().click();
    flushSync();
    await vi.waitFor(() => expect(store.openThread?.agentSessionId).toBeTruthy());
    await vi.waitFor(() => expect(store.caughtUp).toBe(true));
    const threadId = store.openThread!.id;
    document.querySelector<HTMLButtonElement>('.agent-mobile-back')!.click();
    flushSync();
    // The link drops and its reread of the mochi's conversation fails: what it shows may predate the gap.
    const rawCall = client.call.bind(client);
    let failing = true;
    const reads: string[] = [];
    vi.spyOn(client, 'call').mockImplementation(((method: string, params: { threadId?: string }) => {
      if (method === 'threads.get' && params?.threadId === threadId) {
        reads.push(threadId);
        if (failing) { failing = false; return Promise.reject(new Error('threads.get: the core is busy')); }
      }
      return rawCall(method as never, params as never);
    }) as typeof client.call);
    client.drop();
    await client.restore();
    await vi.waitFor(() => expect(failing).toBe(false));
    await new Promise(resolve => setTimeout(resolve, 40));
    expect(store.connection).toBe('ready');
    expect(store.caughtUp).toBe(false);
    if (settings) store.showAgents(mira.id, 'settings');
    else row().click();
    flushSync();
    await vi.waitFor(() => expect(store.caughtUp).toBe(true));
    expect(reads.length).toBe(2);
    if (settings) await vi.waitFor(() => expect(document.querySelector('[data-testid="agent-sheet"]')).not.toBeNull());
  } finally {
    if (page) unmount(page);
    window.matchMedia = origMatchMedia;
    document.body.innerHTML = '';
  }
});

test('on a phone, back from Settings opened during a reconnect, the mochi shown again is read again', async ({ ready }) => {
  let page: ReturnType<typeof mount> | null = null;
  const origMatchMedia = window.matchMedia;
  window.matchMedia = vi.fn((query: string) => ({
    matches: query.includes('max-width: 720px'), media: query, onchange: null,
    addEventListener: () => {}, removeEventListener: () => {}, addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
  })) as typeof window.matchMedia;
  try {
    const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const mira = view.snapshot!.profiles.find(p => p.name === 'Mira')!;
    store.showAgents();
    page = mount(AgentsPage, { target: document.body, props: { store } });
    flushSync();
    document.querySelector<HTMLButtonElement>(`[data-testid="agent-entry-${mira.id}"]`)!.click();
    flushSync();
    await vi.waitFor(() => expect(store.openThread?.agentSessionId).toBeTruthy());
    await vi.waitFor(() => expect(store.caughtUp).toBe(true));
    const threadId = store.openThread!.id;
    document.querySelector<HTMLButtonElement>('.agent-mobile-back')!.click();
    flushSync();
    const rawCall = client.call.bind(client);
    let answerReread: (() => void) | null = null;
    let reads = 0;
    vi.spyOn(client, 'call').mockImplementation(((method: string, params: { threadId?: string }) => {
      if (method === 'threads.get' && params?.threadId === threadId && reads++ === 0) {
        return rawCall(method as never, params as never).then(answer => new Promise(resolve => { answerReread = () => resolve(answer); }));
      }
      return rawCall(method as never, params as never);
    }) as typeof client.call);
    client.drop();
    await client.restore();
    await vi.waitFor(() => expect(answerReread).not.toBeNull());
    // Settings open while the mochi's conversation is read again: that read no longer counts.
    unmount(page); page = null;
    store.showSettings();
    answerReread!();
    await new Promise(resolve => setTimeout(resolve, 20));
    expect(store.caughtUp).toBe(false);
    store.showAgents();
    page = mount(AgentsPage, { target: document.body, props: { store } });
    flushSync();
    await vi.waitFor(() => expect(store.caughtUp).toBe(true));
    expect(reads).toBe(2);
    expect(store.openThread?.id).toBe(threadId);
  } finally {
    if (page) unmount(page);
    window.matchMedia = origMatchMedia;
    document.body.innerHTML = '';
  }
});

test('Linked threads asked for from the panel opens in a mochi thread', async ({ ready }) => {
  let page: ReturnType<typeof mount> | null = null;
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    await openAgent(store, agentRows(view.snapshot)[0]!.profile.id);
    store.showAgents();
    page = mount(AgentsPage, { target: document.body, props: { store } });
    flushSync();
    await vi.waitFor(() => expect(store.openThread?.agentSessionId).toBeTruthy());
    Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value: function(this: HTMLDialogElement) { this.open = true; } });
    Object.defineProperty(HTMLDialogElement.prototype, 'close', { configurable: true, value: function(this: HTMLDialogElement) { this.open = false; } });
    openCoordination(store, store.openThread!.id);
    flushSync();
    await vi.waitFor(() => expect(document.querySelector('[data-testid="coordination-dialog"]')).not.toBeNull());
    closeCoordination();
  } finally {
    if (page) unmount(page);
  }
});
