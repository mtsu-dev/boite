import { afterEach, beforeAll, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import App from './App.svelte';
import { store } from './lib/store.svelte';
import { machineName, workspace } from './lib/workspace.svelte';
import { writeExperiments } from './lib/experiments';
import { closeTour } from './lib/onboarding.svelte';
import { work } from './lib/work-prefs.svelte';
import { archiveThread } from './lib/archive';
import { runCommand } from './lib/commands.svelte';
import { undo } from './lib/undo.svelte';
import { confirm } from './lib/confirm.svelte';
import { fill, strings } from './lib/strings';
import { clampPanel, panelSibling, rightPanel } from './lib/right-panel.svelte';
import { contactsRail } from './lib/contacts-rail.svelte';
import { AgentsView, openAgent } from './lib/agents.svelte';
import { saveAgent } from './lib/agent-menu';
import { teamsOf } from './lib/teams.svelte';
import { botEngine } from './lib/agents-view.svelte';
import { inbox } from './lib/inbox.svelte';
import { announcements } from './lib/announcements.svelte';
import { projectThreadView } from './lib/project-threads.svelte';
import { agentDirectory } from './lib/agent-directory.svelte';
import { agentsPage } from './lib/agents-views';

// A loaded CI runner can take most of a wait to transform the mochis page on its first open: load it before the clocks start.
beforeAll(async () => {
  await agentsPage.load();
}, 60_000);

/**
 * The desktop behaviours the UX audit found broken, on the whole app over the
 * in-memory fake: Escape that closed a popover also stopped the turn, machine
 * removal went through at one click, a failed Settings save said
 * "Saved", and the sidebar neither floated live threads nor stopped repeating
 * the project under its own header.
 */

const { openUrl } = vi.hoisted(() => ({ openUrl: vi.fn(async (_url: string) => {}) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl }));

let running: Record<string, unknown> | null = null;

afterEach(() => {
  confirm.answer(false);
  vi.restoreAllMocks();
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  writeExperiments([]);
  window.localStorage.clear();
  // A panel a test opened stays in memory: the next test starts with none, its thread list in place.
  rightPanel.threads = {};
  work.load();
  workspace.view = 'projects';
  undo.dismiss();
});

test('a desktop draws one list: For you and the mochis at its head, the threads under them, a foot with Activity, Limits and Settings; folded, Activity, Mochis and Settings stay in the title bar', async () => {
  writeExperiments(['resident-agents']);
  await mountOnFake('/?fake=1&agents=1');
  try {
    await waitFor(() => document.querySelector('[data-testid=sidebar-foot]') !== null && document.querySelector('[data-testid=sidebar-mochi]') !== null && document.querySelector('[data-testid=thread-row]') !== null);
    expect(document.querySelector('[data-testid=app-rail]')).toBeNull();
    const foot = query('[data-testid=sidebar-foot]');
    expect(foot.querySelector('[data-testid=nav-activity]')).not.toBeNull();
    expect(foot.querySelector('[data-testid=nav-limits]')).not.toBeNull();
    expect(foot.querySelector('[data-testid=nav-settings]')).not.toBeNull();
    expect(document.querySelectorAll('[data-testid=nav-settings]')).toHaveLength(1);
    // The mochis are the list's head, what they ask is in Activity: the foot has no Mochis button, the head no For you.
    expect(document.querySelector('[data-testid=nav-agents]')).toBeNull();
    const head = query('[data-testid=sidebar] [data-testid=sidebar-mochis]');
    expect(head.querySelector('[data-testid=for-you]')).toBeNull();
    expect(head.compareDocumentPosition(query('[data-testid=thread-row]')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    // A mochi opens its conversation in the main column: the list stays, the mochi marked as the open one.
    const entry = query<HTMLButtonElement>('[data-testid=sidebar-mochi][data-kind=bot]');
    const id = entry.dataset['agentId']!;
    entry.click();
    await waitFor(() => store.page === 'agents' && !!store.openThread?.agentSessionId);
    await waitFor(() => query(`[data-testid=sidebar-mochi][data-agent-id="${id}"]`).getAttribute('aria-current') === 'page');
    expect(document.querySelector('.agents-rail')).toBeNull();
    expect(document.querySelector('[data-testid=sidebar] [data-testid=thread-row]')).not.toBeNull();
    store.showChat();
    await waitFor(() => store.page === 'chat');

    // Collapsing the sidebar removes the foot and puts Activity, Mochis and Settings in the title bar; status-connection stays mounted.
    expect(document.querySelectorAll('[data-testid=status-connection]')).toHaveLength(1);
    expect(document.querySelector('[data-testid=titlebar-activity]')).toBeNull();
    store.sidebarCollapsed = true;
    flushSync();
    expect(document.querySelector('[data-testid=sidebar-foot]')).toBeNull();
    expect(document.querySelector('[data-testid=nav-activity]')).toBeNull();
    expect(document.querySelector('[data-testid=titlebar] [data-testid=titlebar-activity]')).not.toBeNull();
    expect(document.querySelector('[data-testid=titlebar] [data-testid=nav-settings]')).not.toBeNull();
    expect(document.querySelector('[data-testid=titlebar] [data-testid=nav-agents]')).not.toBeNull();
    expect(document.querySelectorAll('[data-testid=nav-settings]')).toHaveLength(1);
    expect(document.querySelectorAll('[data-testid=status-connection]')).toHaveLength(1);
    expect(query('[data-testid=status-connection]').getAttribute('data-state')).toBe('ready');
    store.sidebarCollapsed = false;
    flushSync();
    expect(document.querySelector('[data-testid=titlebar] [data-testid=nav-settings]')).toBeNull();
    expect(document.querySelector('[data-testid=titlebar-activity]')).toBeNull();

    // Filter > Display has no layout switch left: one desktop layout.
    query<HTMLButtonElement>('[data-testid=grouping-options]').click();
    await waitFor(() => document.querySelector('[data-value=done]') !== null);
    expect(document.querySelector('[data-value=mochi-layout]')).toBeNull();
  } finally {
    store.sidebarCollapsed = false;
    store.showChat();
  }
});
test('Activity lists what a mochi asks beside the threads, and its Answer opens that mochi', async () => {
  writeExperiments(['resident-agents']);
  await mountOnFake('/?fake=1&agents=1');
  try {
    const iris = () => [...document.querySelectorAll<HTMLElement>('[data-testid=sidebar-mochi]')].find(item => item.getAttribute('aria-label')?.startsWith('Iris'));
    await waitFor(() => iris()?.dataset['state'] === 'waiting');
    const thread = store.threads.find(t => t.agentSessionId && store.pendingQuestions.some(q => q.threadId === t.id) && agentDirectory(store).agentOfThread(t.id)?.name === 'Iris');
    expect(thread).toBeDefined();
    query<HTMLButtonElement>('[data-testid=nav-activity]').click();
    // The verb on the card whose row is the mochi's conversation.
    const answer = () => [...document.querySelectorAll<HTMLButtonElement>('[data-testid=activity-list] [data-testid=thread-verb]')].find(button => {
      let card = button.parentElement;
      while (card && !card.querySelector('[data-testid=thread-row]')) card = card.parentElement;
      return card?.querySelector<HTMLElement>('[data-testid=thread-row]')?.dataset['threadId'] === thread!.id;
    });
    await waitFor(() => answer() !== undefined);
    expect(answer()!.dataset['verb']).toBe('answer');
    answer()!.click();
    await waitFor(() => store.page === 'agents' && iris()?.getAttribute('aria-current') === 'page');
  } finally {
    store.showChat();
  }
});
test('a maximized panel stays with its thread: the Contacts page beside the list is not squeezed to nothing', async () => {
  writeExperiments([]);
  await mountOnFake();
  try {
    if (!store.panelOpen) store.togglePanel();
    rightPanel.maximized = true;
    await waitFor(() => query('.body').classList.contains('panel-maximized'));
    store.showHome();
    await waitFor(() => document.querySelector('[data-testid=home-page]') !== null);
    expect(query('.body').classList.contains('panel-maximized')).toBe(false);
    // Back on the chat, the thread finds its panel as it left it.
    store.showChat();
    await waitFor(() => query('.body').classList.contains('panel-maximized'));
  } finally {
    rightPanel.maximized = false;
  }
});

test('contacts are a place in the list foot, after Activity, never a side of the Mochis page: its head folds the column on the right, a row opens a contact', async () => {
  writeExperiments(['resident-agents']);
  await mountOnFake();
  try {
    // A first start finds the column folded; the list foot keeps Contacts with the places, right after Activity.
    // The Mochis page draws no such column: read it afresh each time.
    const rail = () => query('[data-testid=contacts-rail]');
    // The column is fetched after the shell (`lib/contacts-entry.ts`).
    await waitFor(() => document.querySelector('[data-testid=contacts-rail]') !== null);
    expect(rail().classList.contains('collapsed')).toBe(true);
    expect(query('main').compareDocumentPosition(rail()) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(query('[data-testid=rail-contacts]').getAttribute('aria-current')).toBeNull();
    expect(document.querySelector('[data-testid=contacts-toggle]')).toBeNull();
    const places = [...query('[data-testid=sidebar-foot]').querySelectorAll('[data-testid=nav-activity], [data-testid=rail-contacts]')];
    expect(places.map(button => button.getAttribute('data-testid'))).toEqual(['nav-activity', 'rail-contacts']);

    // The Mochis page has no switch to Contacts: the foot's button opens the Contacts page in the main card.
    workspace.showAgents(store);
    await waitFor(() => store.page === 'agents');
    expect(document.querySelector('[data-testid=side-switch]')).toBeNull();
    query<HTMLButtonElement>('[data-testid=rail-contacts]').click();
    await waitFor(() => document.querySelector('[data-testid=home-add]') !== null);
    expect([store.page, store.contact]).toEqual(['home', null]);
    await waitFor(() => document.querySelector('[data-testid=sidebar] [data-testid=rail-contact]') !== null);
    expect(query('[data-testid=rail-contacts]').getAttribute('aria-current')).toBe('page');
    expect(document.querySelector('[data-testid=side-switch]')).toBeNull();

    // Its head folds the right column, which is not drawn while this side lists the same rows.
    query<HTMLButtonElement>('[data-testid=contacts-toggle]').click();
    flushSync();
    expect(query('[data-testid=contacts-toggle]').getAttribute('aria-expanded')).toBe('true');
    expect(window.localStorage.getItem('boite.contacts-rail-folded')).toBe('0');
    expect(document.querySelector('[data-testid=contacts-rail]')).toBeNull();
    query<HTMLButtonElement>('[data-testid=sidebar] [data-testid=rail-contact]').click();
    await waitFor(() => document.querySelector('[data-testid=contact-remove]') !== null);
    expect([store.page, store.contact]).toEqual(['home', 'core-chris']);
    flushSync();
    expect(query('[data-testid=sidebar] [data-testid=rail-contact]').getAttribute('aria-current')).toBe('page');

    // The title leads back to the threads, the column unfolded beside them; its own title opens the Contacts page.
    query<HTMLButtonElement>('[data-testid=side-back]').click();
    flushSync();
    expect(store.page).toBe('chat');
    expect(rail().classList.contains('collapsed')).toBe(false);
    await waitFor(() => document.querySelector('[data-testid=contacts-rail] [data-testid=rail-contact]') !== null);
    query<HTMLButtonElement>('[data-testid=contacts-rail-home]').click();
    await waitFor(() => store.page === 'home');

    // The owner's switch off takes the button and the column away; on, they come back.
    store.showChat();
    await store.saveSettings({ contacts: false });
    await waitFor(() => document.querySelector('[data-testid=rail-contacts]') === null && document.querySelector('[data-testid=contacts-rail]') === null);
    await store.saveSettings({ contacts: true });
    await waitFor(() => document.querySelector('[data-testid=rail-contacts]') !== null && document.querySelector('[data-testid=contacts-rail]') !== null);
  } finally {
    if (!contactsRail.folded) contactsRail.toggle();
    store.showChat();
  }
});

test('a panel widened while the contacts column was folded gives the chat its room back when the column unfolds', async () => {
  writeExperiments([]);
  expect(contactsRail.folded).toBe(true);
  const stored = rightPanel.width;
  rightPanel.width = 700;
  // Wide enough that list, contacts and a docked panel all fit beside the chat.
  window.innerWidth = 1600;
  await mountOnFake();
  try {
    if (!store.panelOpen) store.togglePanel();
    await waitFor(() => document.querySelector('[data-testid=right-panel]') !== null);
    const width = () => query('[data-testid=right-panel]').style.getPropertyValue('--panel-width');
    const list = store.sidebarCollapsed ? 0 : store.sidebarWidth;
    const folded = clampPanel(700, window.innerWidth, list);
    expect(width()).toBe(`${folded}px`);
    // The Contacts side's head unfolds it (the test above); the room is the same either way.
    contactsRail.toggle();
    flushSync();
    const unfolded = clampPanel(700, window.innerWidth, list + 240);
    expect(unfolded).toBeLessThan(folded);
    expect(width()).toBe(`${unfolded}px`);
    // The width asked for stays, for the day the room comes back.
    expect(rightPanel.width).toBe(700);
  } finally {
    window.innerWidth = 1024;
    if (!contactsRail.folded) contactsRail.toggle();
    rightPanel.width = stored;
  }
});

test("a docked side panel leaves the list column alone: the thread list beside a chat panel and beside a mochi's panel", async () => {
  writeExperiments(['resident-agents']);
  await mountOnFake('/?fake=1&agents=1');
  const folded = () => query('.body').classList.contains('sidebar-folded');
  const stays = async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
    flushSync();
    expect(store.sidebarCollapsed).toBe(false);
    expect(folded()).toBe(false);
  };
  try {
    await waitFor(() => store.openThread !== null);
    expect(store.sidebarCollapsed).toBe(false);
    store.togglePanel();
    await waitFor(() => store.panelOpen);
    await stays();
    store.togglePanel();
    await stays();

    workspace.showAgents(store);
    const view = AgentsView.of(store);
    await view.refresh();
    await openAgent(store, view.snapshot!.profiles[0]!.id);
    await waitFor(() => store.page === 'agents' && !!store.openThread?.agentSessionId);
    store.panel.closeAll();
    flushSync();
    store.panel.open('desk');
    await waitFor(() => store.panelOpen);
    await stays();
    store.panel.closeAll();
  } finally {
    store.showChat();
  }
});

test('the Mochis category lists what needs you first, then what works, then the rest, teams first among equals; its chip stays folded; a card moved with the keyboard keeps its place on this device', async () => {
  writeExperiments(['teams']);
  localStorage.removeItem('boite.rail.order');
  await mountOnFake('/?fake=1&agents=1');
  try {
    const view = AgentsView.of(store);
    await view.refresh();
    const [first] = view.snapshot!.profiles;
    await store.client!.call('teams.create', { name: 'Release crew', members: [first!.id] });
    const keyOf = (entry: HTMLElement) => entry.dataset['railId']!.split(':').slice(1).join(':');
    const cards = () => [...document.querySelectorAll<HTMLElement>('[data-testid=sidebar-mochis-category] [data-testid=sidebar-mochi-card]')];
    const keys = () => cards().map(keyOf);
    const stateOf = (card: HTMLElement) => card.querySelector<HTMLElement>('[data-testid=sidebar-mochi]')!.dataset['state']!;
    await waitFor(() => keys().some(key => key.startsWith('team:')) && cards().some(card => stateOf(card) === 'waiting') && cards().some(card => stateOf(card) === 'working'));
    // The category sits over the project cards, under For you.
    const category = query('[data-testid=sidebar-mochis-category]');
    expect(category.compareDocumentPosition(query('[data-testid=project]')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // Needs you (a question, a failure), then at work, then at rest; the header counts every card.
    const rank = (state: string) => state === 'waiting' || state === 'failed' ? 0 : state === 'working' || state === 'queued' ? 1 : 2;
    const ranks = cards().map(card => rank(stateOf(card)));
    expect(ranks).toEqual([...ranks].sort((a, b) => a - b));
    expect(ranks).toContain(0);
    expect(query('[data-testid=sidebar-mochis-toggle] .fold-count').textContent).toBe(String(cards().length));
    // Untouched, the team leads the cards at rest.
    expect(keys().find((_key, index) => ranks[index] === 2)).toMatch(/^team:/);
    // A busy mochi says what it does under its name: the step of its turn, or that it waits on you, in the waiting colour.
    const card = (name: string) => cards().find(item => item.querySelector('.name')?.textContent === name)!;
    expect(card('Nova').querySelector('[data-testid=sidebar-mochi-live]')?.textContent).toContain('Run the UI tests');
    expect(card('Nova').querySelector('[data-testid=sidebar-mochi-live]')?.getAttribute('data-tone')).toBe('working');
    // The state's mark sits on the picture's corner, so the line keeps the card's width for what it says.
    expect(card('Nova').querySelector('.face [data-testid=sidebar-mochi-mark]')?.getAttribute('data-state')).toBe('working');
    expect(card('Iris').querySelector('[data-testid=sidebar-mochi-live]')?.getAttribute('data-tone')).toBe('waiting');
    expect(card('Iris').querySelector('.face [data-testid=sidebar-mochi-mark]')?.getAttribute('data-state')).toBe('waiting');
    // Folded, the category keeps its count and what needs you; the layout remembers it.
    const asks = cards().filter(item => rank(stateOf(item)) === 0).length;
    const toggle = query<HTMLButtonElement>('[data-testid=sidebar-mochis-toggle]');
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    toggle.click();
    flushSync();
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    expect(document.getElementById(toggle.getAttribute('aria-controls')!)?.inert).toBe(true);
    expect(projectThreadView.foldOpen('mochis')).toBe(false);
    // Its two ways in stay beside the folded header, out of the fold button: To do and To read.
    expect(document.querySelector('[data-testid=sidebar-mochis-toggle] [data-testid=sidebar-mochis-asks]')).toBeNull();
    const chip = query('[data-testid=sidebar-mochis-category] .category-head [data-testid=sidebar-mochis-asks]');
    expect(chip.dataset['count']).toBe(String(asks));
    expect(chip.getAttribute('aria-label')).toBe(fill(strings.sidebar.mochis.yourTurnMany, { count: String(asks) }));
    toggle.click();
    flushSync();
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    // ArrowUp on the second card that needs you moves it above the first; the device keeps the order.
    const needing = () => keys().filter((_key, index) => ranks[index] === 0);
    const [top, next] = needing();
    const second = query<HTMLButtonElement>(`[data-testid=sidebar-mochi][data-agent-id="${next!.slice(4)}"]`);
    second.focus();
    second.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true, cancelable: true }));
    await waitFor(() => keys().indexOf(next!) < keys().indexOf(top!));
    const saved = (JSON.parse(localStorage.getItem('boite.rail.order') ?? '[]') as string[]).map(key => key.split(':').slice(1).join(':'));
    expect(saved.filter(key => key === top || key === next)).toEqual([next, top]);
  } finally {
    localStorage.removeItem('boite.rail.order');
    projectThreadView.resetFolds();
    store.showChat();
  }
});

test("a card folds the threads its mochi still handles until it opens, its line keeping their most urgent state; opened, each lists with its project, one card at a time, and they stay in their project's card", async () => {
  writeExperiments(['resident-agents']);
  await mountOnFake('/?fake=1&agents=1');
  try {
    const head = (name: string) => [...document.querySelectorAll<HTMLElement>('[data-testid=sidebar-mochis-category] [data-testid=sidebar-mochi]')]
      .find(item => item.querySelector('.name')?.textContent === name);
    const card = (name: string) => head(name)!.closest<HTMLElement>('[data-testid=sidebar-mochi-card]')!;
    const desk = (name: string) => [...card(name).querySelectorAll<HTMLElement>('[data-testid=sidebar-mochi-desk] [data-testid=thread-row]')];
    const fold = (name: string) => document.getElementById(head(name)!.getAttribute('aria-controls') ?? '');
    await waitFor(() => !!head('Nova') && !!head('Iris') && desk('Nova').length > 0);
    const snapshot = await store.client!.call('agents.snapshot', {});
    const handled = snapshot.watches.filter(watch => watch.agentId === head('Nova')!.dataset['agentId'] && watch.origin !== 'touched').map(watch => watch.threadId);
    expect(desk('Nova').every(item => handled.includes(item.dataset['threadId']!))).toBe(true);
    // A thread no mochi handles on screen, so none of their cards has a reason to open.
    const elsewhere = store.threads.find(entry => !entry.agentSessionId && !snapshot.watches.some(watch => watch.threadId === entry.id))!;
    await store.open(elsewhere.id);
    await waitFor(() => store.openThread?.id === elsewhere.id);

    // Folded at first: the card is its head, the threads out of reach, and the one that waits on the user shows on the
    // line as on a folded project's (ProjectRollup). A card without threads folds nothing.
    expect(head('Nova')!.getAttribute('aria-expanded')).toBe('false');
    expect(fold('Nova')!.inert).toBe(true);
    expect(card('Nova').querySelector('[data-testid=project-rollup]')?.getAttribute('data-state')).toBe('waiting');
    expect(head('Iris')!.hasAttribute('aria-expanded')).toBe(false);

    // A click opens its conversation and its threads, which stay open while it is on screen.
    head('Nova')!.click();
    await waitFor(() => head('Nova')!.getAttribute('aria-current') === 'page' && head('Nova')!.getAttribute('aria-expanded') === 'true');
    expect(fold('Nova')!.inert).toBe(false);
    expect(card('Nova').querySelector('[data-testid=project-rollup]')).toBeNull();
    const row = desk('Nova')[0]!;
    const thread = store.threads.find(entry => entry.id === row.dataset['threadId'])!;
    const project = store.projects.find(entry => entry.id === thread.projectId)!;
    expect(row.closest('.thread')?.querySelector('[data-testid=thread-project]')?.textContent).toBe(project.name);

    // Another mochi opened folds it again: one card open at a time.
    head('Iris')!.click();
    await waitFor(() => head('Iris')!.getAttribute('aria-current') === 'page' && head('Nova')!.getAttribute('aria-expanded') === 'false');

    // One of its threads opened, from its project's card, unfolds it: the same thread lists there too.
    store.showChat();
    const projectCard = query(`[data-testid=project][data-project-id="${project.id}"]`);
    const more = projectCard.querySelector<HTMLButtonElement>('[data-testid=project-more][aria-expanded=false]');
    if (more) { more.click(); flushSync(); }
    const inProject = document.querySelector<HTMLElement>(`[data-testid=project] [data-testid=thread-row][data-thread-id="${thread.id}"]`);
    expect(inProject).not.toBeNull();
    inProject!.click();
    await waitFor(() => store.openThread?.id === thread.id && head('Nova')!.getAttribute('aria-expanded') === 'true');
  } finally {
    store.showChat();
  }
});

test('past four mochis at rest the others fold under "N more at rest", which shows them in place', async () => {
  writeExperiments(['resident-agents']);
  await mountOnFake('/?fake=1&agents=1');
  try {
    const selection = { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: 'low', permissionMode: 'bypassPermissions' as const };
    for (const name of ['Ash', 'Birch', 'Cedar', 'Elm', 'Fir']) {
      await store.client!.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', selection, status: 'active' } });
    }
    const names = () => [...document.querySelectorAll<HTMLElement>('[data-testid=sidebar-mochis-category] [data-testid=sidebar-mochi-card] .name')].map(name => name.textContent);
    await waitFor(() => document.querySelector('[data-testid=sidebar-mochis-resting]') !== null);
    const more = query<HTMLButtonElement>('[data-testid=sidebar-mochis-resting]');
    const hidden = ['Ash', 'Birch', 'Cedar', 'Elm', 'Fir'].filter(name => !names().includes(name));
    expect(hidden.length).toBeGreaterThan(0);
    expect(more.textContent?.trim()).toBe(fill(strings.sidebar.mochis.moreResting, { count: String(hidden.length) }));
    expect(more.getAttribute('aria-expanded')).toBe('false');
    more.click();
    flushSync();
    expect(more.getAttribute('aria-expanded')).toBe('true');
    expect(hidden.every(name => names().includes(name))).toBe(true);
    expect(more.textContent?.trim()).toBe(strings.sidebar.lessThreads);
  } finally {
    store.showChat();
  }
});

test("a mochi at rest with replies not read carries their count on its card and says so in its name; opened, the count goes", async () => {
  writeExperiments(['resident-agents']);
  await mountOnFake('/?fake=1&agents=1');
  try {
    await waitFor(() => !!document.querySelector('[data-testid=sidebar-mochis] [data-testid=sidebar-mochi] [data-testid=sidebar-mochi-unread]'));
    const head = query('[data-testid=sidebar-mochis] [data-testid=sidebar-mochi] [data-testid=sidebar-mochi-unread]').closest<HTMLButtonElement>('[data-testid=sidebar-mochi]')!;
    expect(head.getAttribute('aria-label')).toContain(strings.app.rail.unreadOne);
    head.click();
    await waitFor(() => head.getAttribute('aria-current') === 'page');
    expect(head.querySelector('[data-testid=sidebar-mochi-unread]')).toBeNull();
    expect(head.getAttribute('aria-label')).not.toContain(strings.app.rail.unreadOne);
  } finally {
    store.showChat();
  }
});

test("a mochi's sidebar menu opens by keyboard and pointer, returns focus and acts on that mochi", async () => {
  writeExperiments(['resident-agents']);
  await mountOnFake('/?fake=1&agents=1');
  try {
    await waitFor(() => document.querySelector('[data-testid=sidebar-mochi][data-kind=bot]') !== null);
    const bot = query<HTMLButtonElement>('[data-testid=sidebar-mochi][data-kind=bot]');
    const id = bot.dataset['agentId']!;
    bot.focus();
    const menuKey = new KeyboardEvent('keydown', { key: 'F10', shiftKey: true, bubbles: true, cancelable: true });
    bot.dispatchEvent(menuKey);
    expect(menuKey.defaultPrevented).toBe(true);
    await waitFor(() => document.activeElement?.closest('[data-testid=context-menu]') !== null);
    press(document.activeElement!, 'Escape');
    await waitFor(() => document.activeElement === bot);
    const event = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 30, clientY: 80 });
    bot.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    await waitFor(() => document.querySelector('[data-testid=context-menu]') !== null);
    const values = [...document.querySelectorAll<HTMLElement>('[data-testid=context-menu] [data-value]')].map(row => row.dataset['value']);
    expect(values).toEqual(expect.arrayContaining(['open', 'rename', 'pin', 'edit', 'copy']));
    expect(values.some(value => value === 'pause' || value === 'resume')).toBe(true);
    // Pinned elsewhere while the menu still says Pin: the pick pins, as its label said, instead of toggling it off.
    const view = AgentsView.of(store);
    await view.refresh();
    await saveAgent(view, id, { pinned: true }, store);
    const revision = () => view.snapshot?.profiles.find(profile => profile.id === id)?.revision ?? 0;
    const before = revision();
    query<HTMLButtonElement>('[data-testid=context-menu] [data-value=pin]').click();
    await waitFor(() => revision() > before);
    expect(view.snapshot?.profiles.find(profile => profile.id === id)?.pinned).toBe(true);
    // Edit opens its settings on the Mochis page.
    bot.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 30, clientY: 80 }));
    await waitFor(() => document.querySelector('[data-testid=context-menu] [data-value=edit]') !== null);
    query<HTMLButtonElement>('[data-testid=context-menu] [data-value=edit]').click();
    await waitFor(() => store.page === 'agents' && bot.getAttribute('aria-current') === 'page');
  } finally {
    store.showChat();
  }
});

test("the Mochis head's + says its menu is open only while the menu is its own", async () => {
  writeExperiments(['resident-agents']);
  await mountOnFake('/?fake=1&agents=1');
  try {
    await waitFor(() => document.querySelector('[data-testid=sidebar-mochi]') !== null);
    const add = query<HTMLButtonElement>('[data-testid=sidebar-mochis-add]');
    // Teams are off: it promises the mochi its menu offers, not a team.
    expect(add.getAttribute('aria-label')).toBe(strings.agents.newAgent);
    expect(add.getAttribute('title')).toBe(strings.agents.newAgent);
    expect(add.getAttribute('aria-expanded')).toBe('false');
    add.click();
    await waitFor(() => document.querySelector('[data-testid=context-menu]') !== null);
    expect(add.getAttribute('aria-expanded')).toBe('true');
    // Its tooltip leaves while the menu is open, never over the first item.
    expect(add.hasAttribute('title')).toBe(false);
    // Engine settings says it reaches every mochi of the machine, not this one alone.
    expect(query('[data-testid=context-menu]').textContent).toContain(strings.agents.engineSettingsHint);
    // Another opener's menu is not Add's.
    const bot = query<HTMLButtonElement>('[data-testid=sidebar-mochi][data-kind=bot]');
    bot.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 30, clientY: 80 }));
    await waitFor(() => add.getAttribute('aria-expanded') === 'false');
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    await waitFor(() => document.querySelector('[data-testid=context-menu]') === null);
    expect(add.getAttribute('aria-expanded')).toBe('false');
  } finally {
    store.showChat();
  }
});

test("with no mochi or team yet, the Mochis head still shows its +: the way to make the first one", async () => {
  writeExperiments(['resident-agents']);
  await mountOnFake('/?fake=1');
  await waitFor(() => document.querySelector('[data-testid=sidebar-mochis-add]') !== null);
  expect(document.querySelector('[data-testid=sidebar-mochi]')).toBeNull();
  expect(document.querySelector('[data-testid=sidebar-mochis-resting]')).toBeNull();
});

test("a right click on a team's sidebar entry opens the team's menu, and its picks reach the team", async () => {
  writeExperiments(['teams']);
  await mountOnFake('/?fake=1&agents=1');
  try {
    const view = AgentsView.of(store);
    await view.refresh();
    const [first] = view.snapshot!.profiles;
    const created = await store.client!.call('teams.create', { name: 'Menu crew', members: [first!.id] });
    const teamId = created.id;
    await waitFor(() => document.querySelector(`[data-testid=sidebar-mochi][data-team-id="${teamId}"]`) !== null);
    const picture = query<HTMLButtonElement>(`[data-testid=sidebar-mochi][data-team-id="${teamId}"]`);
    const menu = () => {
      const event = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 30, clientY: 80 });
      picture.dispatchEvent(event);
      return event;
    };
    expect(menu().defaultPrevented).toBe(true);
    await waitFor(() => document.querySelector('[data-testid=context-menu]') !== null);
    const values = [...document.querySelectorAll<HTMLElement>('[data-testid=context-menu] [data-value]')].map(row => row.dataset['value']);
    expect(values).toEqual(expect.arrayContaining(['open', 'edit', 'pause', 'archive']));
    // Pause reaches the team on its machine.
    query<HTMLButtonElement>('[data-testid=context-menu] [data-value=pause]').click();
    await waitFor(() => teamsOf(store).teams.find(team => team.id === teamId)?.paused === true);
    const pick = async (value: string) => {
      menu();
      await waitFor(() => document.querySelector(`[data-testid=context-menu] [data-value=${value}]`) !== null);
      query<HTMLButtonElement>(`[data-testid=context-menu] [data-value=${value}]`).click();
    };
    // Open, then Edit, each from the engine settings: the team's chat takes their place, Edit with its dialog filled with the team.
    botEngine(store);
    await waitFor(() => document.querySelector('[data-testid=agents-engine-settings]') !== null);
    await pick('open');
    await waitFor(() => document.querySelector(`[data-testid=team-chat][data-team-id="${teamId}"]`) !== null && document.querySelector('[data-testid=agents-engine-settings]') === null);
    botEngine(store);
    await waitFor(() => document.querySelector('[data-testid=agents-engine-settings]') !== null);
    await pick('edit');
    await waitFor(() => document.querySelector<HTMLInputElement>('[data-testid=team-dialog-name]')?.value === 'Menu crew');
    expect(document.querySelector('[data-testid=agents-engine-settings]')).toBeNull();
    expect(store.page).toBe('agents');
    await waitFor(() => picture.getAttribute('aria-current') === 'page');
    query<HTMLButtonElement>('[data-testid=team-dialog-close]').click();
    await waitFor(() => document.querySelector('[data-testid=team-dialog]') === null);
    // A refusal shows in this window.
    const report = vi.spyOn(store, 'reportError');
    const call = store.client!.call.bind(store.client!);
    const refuse = vi.spyOn(store.client!, 'call').mockImplementation(((method: string, params: unknown) => method === 'teams.pause' ? Promise.reject(new Error('refused')) : call(method as never, params as never)) as typeof call);
    try {
      await pick('resume');
      await waitFor(() => report.mock.calls.some(([error]) => (error as Error).message === 'refused'));
    } finally {
      refuse.mockRestore();
      report.mockRestore();
    }
  } finally {
    store.showChat();
  }
});

test('typed confirmation supports Enter and cancellation restores focus', async () => {
  await mountOnFake();
  const request = { title: 'Archive Mira?', confirmLabel: 'Archive', cancelLabel: 'Cancel', danger: true, requiredText: 'Mira', inputLabel: 'Agent name' };
  const previous = query<HTMLButtonElement>('[data-testid=thread-title]');
  previous.focus();
  const cancelled = confirm.ask(request);
  await waitFor(() => document.activeElement?.getAttribute('data-testid') === 'confirm-name');
  expect(query<HTMLButtonElement>('[data-testid=confirm-ok]').disabled).toBe(true);
  press(query('[data-testid=confirm-name]'), 'Escape');
  expect(await cancelled).toBe(false);
  await waitFor(() => document.activeElement === previous);
  const deletion = confirm.ask(request);
  await waitFor(() => document.activeElement?.getAttribute('data-testid') === 'confirm-name');
  const field = query<HTMLInputElement>('[data-testid=confirm-name]');
  expect(field.getAttribute('autocapitalize')).toBe('off');
  expect(field.getAttribute('autocorrect')).toBe('off');
  field.value = 'Mirax';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  press(field, 'Enter');
  expect(confirm.current).not.toBeNull();
  expect(query<HTMLButtonElement>('[data-testid=confirm-ok]').disabled).toBe(true);
  expect(query('[data-testid=confirm-mismatch]').textContent).toBe(strings.common.typedMismatch);
  // A click beside the dialog keeps what was typed.
  query('[data-testid=confirm-dialog]').parentElement!.click();
  flushSync();
  expect(confirm.current).not.toBeNull();
  expect(field.value).toBe('Mirax');
  field.value = 'Mira';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  expect(query<HTMLButtonElement>('[data-testid=confirm-ok]').disabled).toBe(false);
  expect(query('[data-testid=confirm-mismatch]').textContent).toBe('');
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', isComposing: true, bubbles: true, cancelable: true }));
  expect(confirm.current).not.toBeNull();
  press(field, 'Enter');
  expect(await deletion).toBe(true);
});

test('the sidebar folded, the title bar Activity carries the news dot, opens Activity and dismisses one card at a time', async () => {
  await mountOnFake('/?fake=1&announcements=seed&contactNotice=0');
  try {
    store.sidebarCollapsed = true;
    await waitFor(() => document.querySelector('[data-testid=titlebar] [data-testid=titlebar-activity]') !== null);
    const button = query<HTMLButtonElement>('[data-testid=titlebar] [data-testid=titlebar-activity]');
    expect(button.getAttribute('aria-label')).toBe(strings.mobile.activity);
    await waitFor(() => button.querySelector('[data-testid=activity-news-dot]') !== null);
    expect(document.getElementById(button.getAttribute('aria-describedby')!)!.textContent).toBe('News from Boite, 2 unread');
    expect(button.getAttribute('aria-current')).toBeNull();

    button.click();
    flushSync();
    expect(inbox.open).toBe(true);
    expect(button.getAttribute('aria-current')).toBe('page');
    await waitFor(() => document.querySelector('[data-testid=activity-news] [data-testid=announcement]') !== null);
    // Dismissing one card clears that card only.
    query<HTMLButtonElement>('[data-testid=announcement][data-id=seed-release] [data-testid=announcement-dismiss]').click();
    await waitFor(() => announcements.unread === 1);
    await waitFor(() => document.getElementById(button.getAttribute('aria-describedby')!)!.textContent === 'News from Boite, 1 unread');

    button.click();
    flushSync();
    expect(inbox.open).toBe(false);
    expect(button.getAttribute('aria-current')).toBeNull();
  } finally {
    inbox.open = false;
    store.sidebarCollapsed = false;
    announcements.follow(null, false);
  }
});

test('clicking the thread already open behind Activity leaves Activity for it', async () => {
  await mountOnFake();
  try {
    await waitFor(() => document.querySelector('[data-testid=sidebar] [data-testid=thread-row]') !== null);
    const row = query<HTMLButtonElement>('[data-testid=sidebar] [data-testid=thread-row]');
    row.click();
    await waitFor(() => store.openThread?.id === row.dataset['threadId']);
    inbox.open = true;
    await waitFor(() => document.querySelector('[data-testid=activity-list]') !== null);

    query<HTMLButtonElement>(`[data-testid=sidebar] [data-testid=thread-row][data-thread-id="${row.dataset['threadId']}"]`).click();
    await waitFor(() => !inbox.open, 200);
    expect(inbox.open).toBe(false);
    await waitFor(() => document.querySelector('[data-testid=activity-list]') === null);
  } finally {
    inbox.open = false;
  }
});

/** No question or permission open in the project: a row's state is then its status alone. */
function quiet(projectId: string) {
  const ids = new Set(store.threadsOf(projectId).map((thread) => thread.id));
  store.pendingQuestions = store.pendingQuestions.filter((request) => !ids.has(request.threadId));
  store.pendingPermissions = store.pendingPermissions.filter((request) => !ids.has(request.threadId));
}

async function waitFor(check: () => boolean, attempts = 2000): Promise<void> {
  for (let attempt = 0; attempt < attempts; attempt++) {
    if (check()) return;
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  throw new Error(`gave up waiting, body was:\n${document.body.textContent ?? ''}`);
}

function query<T extends Element = HTMLElement>(selector: string): T {
  const found = document.querySelector<T>(selector);
  if (!found) throw new Error(`nothing matches ${selector}`);
  return found;
}

function press(target: EventTarget, key: string): KeyboardEvent {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
  target.dispatchEvent(event);
  return event;
}

async function mountOnFake(search = '/?fake=1'): Promise<void> {
  window.history.replaceState(null, '', search.includes('open=') ? search : `${search}&open=recent`);
  const target = document.createElement('div');
  document.body.appendChild(target);
  store.booted = false;
  store.openThread = null;
  store.draft = null;
  store.page = 'chat';
  store.composerStates = {};
  store.projectPickerOpen = false;
  closeTour();
  running = mount(App, { target });
  await waitFor(() => store.booted && (store.openThread !== null || store.draft !== null));
}

test('Escape on an open context popover closes it and leaves a busy turn running', async () => {
  await mountOnFake();
  // From its threshold the context is an item of the composer's row.
  store.openThread!.context = { tokens: 150_000, window: 200_000, at: Date.now() };
  await waitFor(() => document.querySelector('[data-testid=context-trigger]') !== null);
  query<HTMLButtonElement>('[data-testid=context-trigger]').click();
  await waitFor(() => document.querySelector('[data-testid=context-popup]') !== null);
  vi.spyOn(store, 'busy', 'get').mockReturnValue(true);
  const stop = vi.spyOn(store, 'stop').mockResolvedValue(undefined as never);
  press(document.body, 'Escape');
  flushSync();
  expect(stop).not.toHaveBeenCalled();
  await waitFor(() => document.querySelector('[data-testid=context-popup]') === null);
});

test('leaving a header rename with Escape hands the focus to the message box, not the page', async () => {
  await mountOnFake();
  query<HTMLButtonElement>('[data-testid=thread-title]').click();
  await waitFor(() => document.querySelector('[data-testid=thread-rename-input]') !== null);
  press(query('[data-testid=thread-rename-input]'), 'Escape');
  await waitFor(() => document.activeElement?.getAttribute('data-testid') === 'composer-input');
});

test('archiving a thread that waits on the user goes at once, with no dialog, and Undo brings it back', async () => {
  await mountOnFake();
  await waitFor(() => store.pendingPermissions.some((p) => p.threadId === 't-bench'));
  expect(await archiveThread(store, 't-bench')).toBe(true);
  expect(document.querySelector('[data-testid=confirm-dialog]')).toBeNull();
  expect(store.threads.some((t) => t.id === 't-bench' && !t.archived)).toBe(false);
  await undo.take();
  await waitFor(() => store.threads.find((t) => t.id === 't-bench')?.archived === false);
});

test('a thread row menu closed with Escape hands the keyboard back to its button', async () => {
  await mountOnFake();
  await waitFor(() => store.pendingPermissions.some((p) => p.threadId === 't-bench'));
  await waitFor(() => document.querySelector('[data-testid=thread-row][data-thread-id=t-bench]') !== null);
  const button = query('[data-testid=thread-row][data-thread-id=t-bench]').parentElement!.querySelector<HTMLButtonElement>('[data-testid=thread-menu]')!;
  const firstRow = () => document.querySelector<HTMLElement>('[data-testid=context-menu] [data-row]');
  button.focus();
  button.click();
  await waitFor(() => firstRow() !== null && firstRow() === document.activeElement);
  vi.spyOn(store, 'busy', 'get').mockReturnValue(true);
  const stop = vi.spyOn(store, 'stop').mockResolvedValue(undefined as never);
  press(document.activeElement!, 'Escape');
  await waitFor(() => document.activeElement === button);
  flushSync();
  expect(stop).not.toHaveBeenCalled();
});

test('a visit to Settings keeps the live page of an inline view in the open conversation', async () => {
  await mountOnFake();
  const threadId = store.openThread!.id;
  const path = 'choices.html';
  const client = store.client!;
  await client.call('files.write', { threadId, path, text: '<button>Choose</button>' });
  vi.spyOn(store, 'readArtifact').mockResolvedValue({
    ok: true, value: { url: 'http://core.test/view/choices', name: path, bytes: 23, mimeType: 'text/html' },
  });
  await client.call('artifacts.view', { threadId, path });
  const frame = () => document.querySelector<HTMLIFrameElement>('[data-testid=inline-view-frame]');
  await waitFor(() => frame() !== null);
  const page = frame()!;
  const session = page.contentWindow;
  window.dispatchEvent(new MessageEvent('message', { source: session, data: { boiteView: 1, type: 'ready' } }));
  store.showSettings('general');
  await waitFor(() => document.querySelector('[data-testid=settings-search]') !== null, 10_000);
  expect(page.isConnected).toBe(true);
  store.showChat();
  await waitFor(() => frame() !== null);
  expect(frame()!.contentWindow).toBe(session);
  expect(store.readArtifact).toHaveBeenCalledTimes(1);
}, 20_000);

test('an archived thread comes back from Settings > General', async () => {
  await mountOnFake();
  expect(await archiveThread(store, 't-trace')).toBe(true);
  await waitFor(() => !store.threads.some((t) => t.id === 't-trace' && !t.archived));
  store.showSettings('general');
  // The first Settings of the file loads its lazy chunk, which a loaded runner transforms slowly.
  await waitFor(() => document.querySelector('[data-testid=archived-show]') !== null, 10_000);
  query<HTMLButtonElement>('[data-testid=archived-show]').click();
  await waitFor(() => document.querySelector('[data-testid=archived-restore]') !== null);
  expect(query('[data-testid=archived-list]').textContent).toContain('Finish the trace tab');
  query<HTMLButtonElement>('[data-testid=archived-restore]').click();
  await waitFor(() => store.threads.find((t) => t.id === 't-trace')?.archived === false);
  // The row stays, its button now Open, which lands in the thread.
  await waitFor(() => document.querySelector('[data-testid=archived-open]') !== null);
  query<HTMLButtonElement>('[data-testid=archived-open]').click();
  await waitFor(() => store.page === 'chat' && store.openThread?.id === 't-trace');
});

test('the palette reaches the archive in Settings; the archived count of a card opens its archived threads under it, as Done', async () => {
  // A jump to a card scrolls it into view, which jsdom does not draw.
  Element.prototype.scrollIntoView ??= vi.fn();
  await mountOnFake();
  expect(await archiveThread(store, 't-trace')).toBe(true);
  await waitFor(() => !store.threads.some((t) => t.id === 't-trace' && !t.archived));
  runCommand(store, 'archived', false);
  await waitFor(() => document.querySelector('[data-testid=archived-list]') !== null);
  expect(document.querySelector('[data-testid=archived-show]')).toBeNull();
  expect(query('[data-testid=archived-list]').textContent).toContain('Finish the trace tab');

  // The archive is a card of Settings > General, never the thread list's place: the list stays as it was.
  expect(store.page === 'settings' && store.settingsTab === 'general').toBe(true);
  expect(document.querySelector('[data-testid=sidebar] [data-testid=archived-list]')).toBeNull();

  // On the card, the archived threads are a count in its head, beside Done, and its menu no longer sends them to Settings.
  store.showChat();
  const card = '[data-testid=sidebar] section[data-project-id="p-boite"]';
  const toggle = `${card} .head [data-testid=project-archived-toggle]`;
  await waitFor(() => document.querySelector(toggle) !== null);
  expect(query(toggle).dataset.count).toBe('2');
  query<HTMLButtonElement>(`${card} [data-testid=project-menu]`).click();
  await waitFor(() => document.querySelector('[data-testid=context-menu]') !== null);
  expect(document.querySelector('[data-testid=context-menu] [data-value=archived]')).toBeNull();
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await waitFor(() => document.querySelector('[data-testid=context-menu]') === null);

  // Pressed, it opens the fold under the card, its rows in the list, where a row opens the conversation.
  query<HTMLButtonElement>(toggle).click();
  const row = `${card} [data-testid=project-archived] [data-testid=done-thread][data-thread-id=t-trace]`;
  await waitFor(() => document.querySelector(row) !== null);
  expect([query(toggle).getAttribute('aria-expanded'), query(`${card} [data-testid=group-label-archived]`).textContent]).toEqual(['true', expect.stringContaining('2')]);
  expect(store.page).toBe('chat');
  query<HTMLButtonElement>(`${row} [data-testid=done-thread-open]`).click();
  await waitFor(() => store.page === 'chat' && store.openThread?.id === 't-trace');
  // Pressed again, it folds.
  query<HTMLButtonElement>(toggle).click();
  await waitFor(() => document.querySelector(row) === null && query(toggle).getAttribute('aria-expanded') === 'false');
});

test('Ctrl+Shift+T brings back the thread archived last on the machine, from this window or another, and opens it', async () => {
  await mountOnFake();
  expect(await archiveThread(store, 't-trace')).toBe(true);
  expect(await archiveThread(store, 't-descriptors')).toBe(true);
  await waitFor(() => !store.threads.some((t) => (t.id === 't-trace' || t.id === 't-descriptors') && !t.archived));

  document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'T', code: 'KeyT', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }));
  await waitFor(() => store.openThread?.id === 't-descriptors');
  expect(store.threads.find((t) => t.id === 't-descriptors')?.archived).toBe(false);

  runCommand(store, 'reopen-thread', false);
  await waitFor(() => store.openThread?.id === 't-trace');
  expect(store.threads.find((t) => t.id === 't-trace')?.archived).toBe(false);

  // Archived here, then another computer archives a thread later: that one is the last.
  expect(await archiveThread(store, 't-trace')).toBe(true);
  await new Promise((resolve) => setTimeout(resolve, 5));
  await store.client!.call('threads.archive', { threadId: 't-descriptors', archived: true });
  await waitFor(() => !store.threads.some((t) => t.id === 't-descriptors' && !t.archived));
  runCommand(store, 'reopen-thread', false);
  await waitFor(() => store.openThread?.id === 't-descriptors');
  expect(store.threads.find((t) => t.id === 't-trace')).toBeUndefined();
});

test('the scheduler saves a valid value by itself, never sends an out-of-range one and never says Saved after a refusal', async () => {
  await mountOnFake();
  store.showSettings('advanced');
  await waitFor(() => document.querySelector('[data-testid=setting-warmProcessMinutes]') !== null);
  const status = () => document.querySelector<HTMLElement>('[data-testid=scheduler-settings] [data-testid=save-status]');
  const field = query<HTMLInputElement>('[data-testid=setting-warmProcessMinutes]');
  const call = store.client!.call.bind(store.client!);
  const spy = vi.spyOn(store.client!, 'call');
  field.value = '-1';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new Event('change', { bubbles: true }));
  // Left on a value it refuses, the field goes back to the saved number and says so; nothing waits unsaved.
  await waitFor(() => document.querySelector('[data-testid=setting-error-warmProcessMinutes]')?.textContent?.includes('-1 was refused') === true);
  expect(status()?.dataset.state).not.toBe('saved');
  expect(spy.mock.calls.some(([method]) => method === 'settings.set')).toBe(false);

  field.value = '7';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await waitFor(() => status()?.dataset.state === 'saved');
  expect(store.settings?.warmProcessMinutes).toBe(7);

  spy.mockImplementation((async (method: string, params: never) => {
    if (method === 'settings.set') throw new Error('settings.set refused');
    return call(method as never, params);
  }) as never);
  field.value = '9';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await waitFor(() => status()?.dataset.state === 'error');
  expect(status()!.textContent).not.toContain(strings.settings.autosave.saved);
  expect(store.settings?.warmProcessMinutes).toBe(7);
});

test('the LAN switch saves when it flips, like every other switch in Settings', async () => {
  await mountOnFake();
  store.showSettings('advanced', 'phone');
  await waitFor(() => document.querySelector('[data-testid=setting-listen-on-lan]') !== null);
  const before = store.settings?.listenOnLan ?? false;
  query<HTMLInputElement>('[data-testid=setting-listen-on-lan]').click();
  await waitFor(() => store.settings?.listenOnLan === !before);
});

test('removing a machine asks first, and cancel keeps its card', async () => {
  await mountOnFake('/?fake=1&machines=1');
  await waitFor(() => workspace.machines.length === 2);
  store.showSettings('machines');
  await waitFor(() => document.querySelectorAll('[data-testid=machine-card]').length === 2);
  // The removal sits in the machine's menu: cancelling gives the keyboard back to that menu's button.
  const remote = workspace.machines.find(machine => machine.store !== store)!;
  const menu = query<HTMLButtonElement>(`[data-machine-id="${remote.id}"] [data-testid=machine-menu]`);
  menu.focus();
  menu.click();
  await waitFor(() => document.querySelector('[data-testid=machine-remove]') !== null);
  query<HTMLButtonElement>('[data-testid=machine-remove]').click();
  await waitFor(() => document.activeElement?.getAttribute('data-testid') === 'confirm-cancel');
  query<HTMLButtonElement>('[data-testid=confirm-cancel]').click();
  await waitFor(() => document.activeElement === menu);
  expect(workspace.machines).toHaveLength(2);
  expect(document.querySelectorAll('[data-testid=machine-card]')).toHaveLength(2);
});

test('the project cards float a thread that waits on the user, Recent keeps strict time order with its mark, and each row to one line', async () => {
  await mountOnFake();
  workspace.view = 'projects';
  await waitFor(() => document.querySelectorAll('[data-testid=thread-row]').length >= 2);
  const rows = () => Array.from(document.querySelectorAll('[data-testid=thread-row]')).map((row) => row.getAttribute('data-thread-id'));
  const project = store.projects.find((p) => store.threadsOf(p.id).length >= 2)!;
  const rowsOf = () => rows().filter((id) => store.threads.find((t) => t.id === id)?.projectId === project.id);
  // The fake seeds threads that already wait on a question; start from a quiet project. An open question
  // says Needs you by itself, whatever the status, so the questions go too.
  for (const thread of store.threadsOf(project.id)) thread.status = 'idle';
  quiet(project.id);
  await waitFor(() => rowsOf().length >= 2);
  const last = rowsOf().at(-1)!;
  expect(rowsOf()[0]).not.toBe(last);
  store.threads.find((t) => t.id === last)!.status = 'waiting';
  await waitFor(() => rowsOf()[0] === last);
  expect(document.querySelector('[data-testid=thread-project]')).toBeNull();
  // The card from before the redraw, each title led by its provider's mark: a thread without a pull request
  // keeps one line, its branch in the row's tooltip; a thread with one shows its number and branch on a second
  // line, no hover needed.
  const branched = store.threadsOf(project.id).find((t) => !t.pullRequest)!;
  branched.branch = 'boite/port-the-scheduler';
  const row = () => document.querySelector<HTMLElement>(`[data-testid=thread-row][data-thread-id="${branched.id}"]`)!;
  await waitFor(() => { const lines = row()?.title.split('\n') ?? []; return lines[0] === branched.title && lines.includes('boite/port-the-scheduler'); });
  expect(document.querySelectorAll('[data-testid=thread-provider]')).toHaveLength(document.querySelectorAll('[data-testid=thread-row]').length);
  expect(row().closest('.thread')!.querySelector('[data-testid=thread-branch], [data-testid=thread-pr]')).toBeNull();
  const pulled = store.threads.find((t) => t.pullRequest && t.branch && document.querySelector(`[data-testid=thread-row][data-thread-id="${t.id}"]`))!;
  const card = () => document.querySelector(`[data-testid=thread-row][data-thread-id="${pulled.id}"]`)!.closest('.thread')!;
  await waitFor(() => card().querySelector('[data-testid=thread-where] [data-testid=thread-pr]')?.textContent === `#${pulled.pullRequest!.number}`);
  expect(card().querySelector('[data-testid=thread-where] [data-testid=thread-branch]')?.textContent).toBe(pulled.branch);

  workspace.view = 'recent';
  // Recent is a history: under its pins, strictly newest first; the waiting thread keeps its place by
  // time and says it needs the user by its mark, so no row sits out of time order.
  const time = (id: string | null) => { const t = store.threads.find((thread) => thread.id === id)!; return t.lastUserMessageAt ?? t.createdAt; };
  await waitFor(() => rowsOf().includes(last) && document.querySelector('.thread.classic [data-testid=thread-where]') !== null);
  const unpinned = rowsOf().filter((id) => !store.threads.find((t) => t.id === id)?.pinned);
  expect(unpinned.map(time)).toEqual(unpinned.map(time).sort((a, b) => b - a));
  // Recent keeps its card from before the redraw: no tile, and under the title the project's folder and name,
  // then the branch at the line's end.
  const cards = () => Array.from(document.querySelectorAll('.thread.classic'));
  await waitFor(() => cards().length > 0 && cards().every((card) => card.querySelector('[data-testid=thread-project]') !== null));
  expect(document.querySelector('.thread.classic [data-testid=project-tile]')).toBeNull();
  await waitFor(() => row().closest('.thread')!.querySelector('[data-testid=thread-branch]')?.textContent === 'boite/port-the-scheduler');
  expect(document.querySelectorAll('[data-testid=thread-provider]')).toHaveLength(document.querySelectorAll('[data-testid=thread-row]').length);
  expect(document.querySelector(`[data-thread-id="${last}"] [data-testid=thread-state]`)?.getAttribute('data-state')).toBe('waiting');
});

test('an archive offers its way back for a moment: the toast button, or Ctrl+Z outside a field', async () => {
  await mountOnFake();
  expect(await archiveThread(store, 't-trace')).toBe(true);
  await waitFor(() => document.querySelector('[data-testid=undo-toast]') !== null);
  expect(query('[data-testid=undo-toast]').textContent).toContain('Finish the trace tab');
  query<HTMLButtonElement>('[data-testid=undo-action]').click();
  await waitFor(() => store.threads.find((t) => t.id === 't-trace')?.archived === false);
  await waitFor(() => document.querySelector('[data-testid=undo-toast]') === null);

  expect(await archiveThread(store, 't-trace')).toBe(true);
  await waitFor(() => !store.threads.some((t) => t.id === 't-trace'));
  // In the composer, Ctrl+Z is the text's own undo.
  const box = document.querySelector('textarea');
  if (box) {
    box.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(store.threads.some((t) => t.id === 't-trace')).toBe(false);
  }
  document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }));
  await waitFor(() => store.threads.find((t) => t.id === 't-trace')?.archived === false);
});

test('a thread left with words in its box carries a draft mark on its row, the open one none', async () => {
  await mountOnFake();
  await waitFor(() => document.querySelectorAll('[data-testid=thread-row]').length >= 2);
  const first = store.openThread!.id;
  store.composerStates[first] = { text: 'half a thought', attachments: [], queued: [], sending: false, paused: false };
  flushSync();
  const rowOf = (id: string) => query(`[data-testid=thread-row][data-thread-id="${id}"]`);
  expect(rowOf(first).querySelector('[data-testid=thread-draft]')).toBeNull();
  const other = store.threads.find((t) => t.id !== first && document.querySelector(`[data-testid=thread-row][data-thread-id="${t.id}"]`))!;
  await workspace.select(store, other.id);
  await waitFor(() => rowOf(first).querySelector('[data-testid=thread-draft]') !== null);
  expect(rowOf(first).querySelector('[data-testid=thread-draft]')!.getAttribute('title')).toBe('Unsent draft');
  // Only words count: a box emptied back to spaces is no draft.
  store.composerStates[first]!.text = '   ';
  await waitFor(() => rowOf(first).querySelector('[data-testid=thread-draft]') === null);
});

test('a folded project counts its threads and keeps their state until it unfolds', async () => {
  await mountOnFake();
  workspace.view = 'projects';
  const project = store.projects.find((p) => store.threadsOf(p.id).length >= 2)!;
  for (const thread of store.threadsOf(project.id)) { thread.status = 'idle'; thread.unread = false; }
  quiet(project.id);
  const head = () => query(`[data-testid=project-row][data-project-id="${project.id}"]`);
  const counter = () => head().parentElement!.querySelector('[data-testid=project-thread-count]');
  await waitFor(() => document.querySelector(`[data-testid=project-row][data-project-id="${project.id}"]`) !== null);
  if (store.isCollapsed(project.id)) store.toggleProject(project.id);
  flushSync();
  expect(counter()).toBeNull();
  const total = store.threadsOf(project.id).length;
  if (!store.isCollapsed(project.id)) store.toggleProject(project.id);
  flushSync();
  expect(counter()?.textContent).toBe(String(total));
  expect(counter()?.getAttribute('aria-label')).toBe(`${total} conversations`);
  // The count's words are the one tooltip over it: the folder sits on the name, not on the whole head around the count.
  expect(counter()?.getAttribute('title')).toBe(`${total} conversations`);
  expect(head().hasAttribute('title')).toBe(false);
  expect(head().querySelector('.name')!.getAttribute('title')).toBe(`${head().querySelector('.name')!.textContent}\n${project.path}`);
  expect(counter()?.parentElement).toBe(head());
  expect(head().querySelector('.name')?.textContent).toBe(project.name);
  expect(head().querySelector('.names + .fold-caret + [data-testid=project-thread-count]')).toBe(counter());
  expect(head().querySelector('[data-testid=project-rollup]')).toBeNull();
  const [first, second] = store.threadsOf(project.id);
  first!.status = 'running';
  second!.status = 'waiting';
  // Needs you is the header's own count, folded or not, so the rollup gives way to it; folded, no row says it, so the head says it in words.
  await waitFor(() => head().parentElement!.querySelector('[data-testid=project-waiting-count]')?.getAttribute('data-count') === '1');
  expect(head().querySelector('[data-testid=project-rollup]')).toBeNull();
  expect(head().parentElement!.querySelector('[data-testid=project-waiting-count] .word')!.classList.contains('spare')).toBe(false);
  // One count per header: Needs you stands alone while the working thread waits its turn to be counted.
  expect(head().parentElement!.querySelector('[data-testid=project-working-toggle]')).toBeNull();
  second!.status = 'idle';
  await waitFor(() => head().parentElement!.querySelector('[data-testid=project-working-toggle]')?.getAttribute('data-count') === '1');
  expect(head().parentElement!.querySelector('[data-testid=project-waiting-count]')).toBeNull();
  // The working count already says it: the folded header draws no second mark for the same thread.
  expect(head().querySelector('[data-testid=project-rollup]')).toBeNull();
  store.toggleProject(project.id);
  await waitFor(() => head().querySelector('[data-testid=project-rollup]') === null);
  // Open, the rows show their own work: the header counts only what needs the user, and counts nothing else.
  flushSync();
  expect(head().parentElement!.querySelector('[data-testid=project-working-toggle]')).toBeNull();
  second!.status = 'waiting';
  await waitFor(() => head().parentElement!.querySelector('[data-testid=project-waiting-count]')?.getAttribute('data-count') === '1');
  expect(head().parentElement!.querySelector('[data-testid=project-working-toggle]')).toBeNull();
  // Open, the row that needs the user says it: the head keeps its dot and count, the words only in its name.
  expect(head().parentElement!.querySelector('[data-testid=project-waiting-count] .word')!.classList.contains('spare')).toBe(true);
  expect(counter()).toBeNull();
  // An unsent draft keeps even an empty project open, without adding to its count.
  store.startDraft(project.id);
  store.toggleProject(project.id);
  store.threads = [...store.threads,
    { ...first!, id: 'archived-count-fixture', archived: true },
    { ...first!, id: 'child-count-fixture', parentThreadId: first!.id }
  ];
  flushSync();
  expect(counter()?.textContent).toBe(String(total));
  for (const thread of store.threadsOf(project.id)) thread.archived = true;
  flushSync();
  expect(counter()?.textContent).toBe('0');
  first!.archived = false;
  flushSync();
  expect(counter()?.getAttribute('aria-label')).toBe('1 conversation');
});

async function openIdleThread(): Promise<string> {
  await mountOnFake();
  await workspace.select(store, 't-descriptors');
  await waitFor(() => store.openThread?.id === 't-descriptors' && !store.busy && document.querySelectorAll('[data-testid=message][data-role=user]').length > 0);
  return 't-descriptors';
}

function userTexts(): string[] {
  return (store.openThread?.messages ?? []).filter((m) => m.role === 'user').map((m) => m.parts.map((p) => (p.type === 'text' ? p.text : '')).join(''));
}

test('Edit on a sent prompt fills the box in edit mode; sending replaces it and what followed', async () => {
  await openIdleThread();
  const before = userTexts();
  const first = query('[data-testid=message][data-role=user]');
  query<HTMLButtonElement>('[data-testid=message][data-role=user] [data-testid=message-edit]').click();
  flushSync();
  const box = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  await waitFor(() => box.value === before[0]);
  expect(first).toBeTruthy();
  expect(query('[data-testid=composer-editing]').textContent).toContain('Editing a sent message');
  box.value = 'Does an unknown field refuse the file, and say which?';
  box.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertText' }));
  press(box, 'Enter');
  await waitFor(() => userTexts()[0] === 'Does an unknown field refuse the file, and say which?');
  // The edited prompt took the place of the first one: nothing of the old thread follows it.
  expect(userTexts().filter((text) => before.includes(text))).toEqual([]);
  await waitFor(() => document.querySelector('[data-testid=composer-editing]') === null);
});

test('ArrowUp in an empty box of a thread at rest recalls the last prompt to edit, Escape leaves it untouched', async () => {
  await openIdleThread();
  const before = userTexts();
  const box = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  box.focus();
  press(box, 'ArrowUp');
  flushSync();
  await waitFor(() => document.querySelector('[data-testid=composer-editing]') !== null);
  expect(box.value).toBe(before.at(-1));
  press(box, 'Escape');
  flushSync();
  await waitFor(() => document.querySelector('[data-testid=composer-editing]') === null);
  expect(box.value).toBe('');
  expect(userTexts()).toEqual(before);
});

test('Ctrl+Shift+S on a recalled prompt sets the text aside and leaves edit mode, so the next prompt is new', async () => {
  await openIdleThread();
  const before = userTexts();
  const box = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  box.focus();
  press(box, 'ArrowUp');
  flushSync();
  await waitFor(() => document.querySelector('[data-testid=composer-editing]') !== null);
  box.dispatchEvent(new KeyboardEvent('keydown', { key: 's', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }));
  flushSync();
  await waitFor(() => document.querySelector('[data-testid=composer-editing]') === null);
  expect(box.value).toBe('');
  expect(store.composerStates['t-descriptors']?.editing ?? null).toBeNull();
  expect(userTexts()).toEqual(before);
});

test('a prompt left in a paused queue takes Edit and Retry away until it is sent or removed', async () => {
  await openIdleThread();
  expect(document.querySelector('[data-testid=message-edit]')).not.toBeNull();
  const state = store.composerStates['t-descriptors']!;
  state.queued.push({ text: 'waiting', attachments: [] });
  state.paused = true;
  flushSync();
  await waitFor(() => document.querySelector('[data-testid=message-edit]') === null);
  expect(document.querySelector('[data-testid=message-retry]')).toBeNull();
  state.queued.splice(0);
  state.paused = false;
  flushSync();
  await waitFor(() => document.querySelector('[data-testid=message-edit]') !== null);
});

test('fork from an answer opens a new thread holding the history, the source untouched', async () => {
  await openIdleThread();
  const before = userTexts();
  query<HTMLButtonElement>('[data-testid=turn-summary] [data-testid=message-fork]').click();
  await waitFor(() => document.querySelector('[data-testid=context-menu] [data-value=here]') !== null);
  query<HTMLButtonElement>('[data-testid=context-menu] [data-value=here]').click();
  await waitFor(() => store.openThread !== null && store.openThread.id !== 't-descriptors');
  expect(store.openThread!.title).toMatch(/\(fork\)$/);
  expect(userTexts()).toEqual(before.slice(0, 1));
  expect(store.threads.some((t) => t.id === 't-descriptors')).toBe(true);
});

test('retry sits on the last finished turn only and sends its prompt again in place of the answer', async () => {
  await openIdleThread();
  const box = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  box.value = 'And the roots entry outside the folder?';
  box.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertText' }));
  press(box, 'Enter');
  await waitFor(() => document.querySelectorAll('[data-testid=turn-summary][data-status=done]').length >= 2 && !store.busy);
  const before = userTexts();
  const answered = store.openThread!.turns.at(-1)!.id;
  const summaries = document.querySelectorAll('[data-testid=turn-summary]');
  expect(summaries[0]!.querySelector('[data-testid=message-retry]')).toBeNull();
  (summaries[summaries.length - 1]!.querySelector('[data-testid=message-retry]') as HTMLButtonElement).click();
  // A new turn in place of the old one, on the same prompt.
  await waitFor(() => store.openThread?.turns.at(-1)?.id !== answered && store.openThread?.turns.at(-1)?.status === 'done');
  expect(userTexts()).toEqual(before);
  expect(store.openThread!.turns.some((turn) => turn.id === answered)).toBe(false);
});

test('a retry takes the answer off screen before the core rewinds', async () => {
  await openIdleThread();
  const before = userTexts();
  const answers = document.querySelectorAll('[data-testid=turn-summary]').length;
  const client = store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'threads.rewind') await gate;
    return call(method, params);
  });
  const summaries = document.querySelectorAll('[data-testid=turn-summary]');
  (summaries[summaries.length - 1]!.querySelector('[data-testid=message-retry]') as HTMLButtonElement).click();
  const bubbles = () => Array.from(document.querySelectorAll('[data-testid=message][data-role=user] [data-testid=text-part]')).map(part => part.textContent);
  // Nothing back from the core yet: the last answer is gone and its prompt shows once, as sent again.
  await waitFor(() => document.querySelectorAll('[data-testid=turn-summary]').length === answers - 1);
  expect(bubbles().filter(text => text === before.at(-1))).toHaveLength(1);
  expect(bubbles().at(-1)).toBe(before.at(-1));
  release();
  await waitFor(() => document.querySelectorAll('[data-testid=turn-summary][data-status=done]').length === answers && !store.busy);
  expect(userTexts()).toEqual(before);
});

test('a retry whose resend fails leaves its prompt in the box', async () => {
  await openIdleThread();
  const before = userTexts();
  const sending = vi.spyOn(store, 'send').mockResolvedValue(false);
  const summaries = document.querySelectorAll('[data-testid=turn-summary]');
  (summaries[summaries.length - 1]!.querySelector('[data-testid=message-retry]') as HTMLButtonElement).click();
  const box = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  await waitFor(() => sending.mock.calls.length === 1 && box.value === before.at(-1));
  expect(userTexts()).toEqual(before.slice(0, -1));
  expect(document.querySelector('[data-testid=composer-editing]')).toBeNull();
});

test('the settings bar picks the machine a page changes without moving the window, every page opening on this PC', async () => {
  await mountOnFake('/?fake=1&machines=1');
  await waitFor(() => workspace.machines.length === 2 && workspace.machines.every((machine) => machine.store.connection === 'ready'));
  const remote = workspace.machines.find((machine) => machine.store !== store)!;
  store.localCore = true;
  await workspace.select(remote.store);
  const thread = remote.store.openThread;
  // Settings change the computer in front of the owner: a page opens on this PC, not on the machine the chat is on.
  remote.store.showSettings('plugins');
  await waitFor(() => document.querySelector('[data-testid=settings-machine]') !== null && document.querySelector('[data-testid=plugins-page]') !== null);
  expect(query('[data-testid=settings-machine]').textContent).toContain(`${store.core!.hostname} (you)`);
  // The picker is the machine's name in the title's scope line.
  expect(query('[data-testid=settings-scope]').contains(query('[data-testid=settings-machine]'))).toBe(true);
  expect(query('[data-testid=settings-scope]').textContent).toContain(strings.settings.scopeMachine.split('{machine}')[0]!.trim());
  expect(document.querySelectorAll('[data-testid=settings-machine]')).toHaveLength(1);
  // So does General, mostly this device's cards: the line under its title says so once, and its
  // machine card's phrase holds the picker, which reaches the chat's machine when asked.
  remote.store.showSettings('general', 'quiet');
  await waitFor(() => query('[data-testid=settings-machine]').textContent?.includes(strings.machines.youTag) === true && document.querySelector('[data-testid=setting-mute-agents]') !== null);
  query<HTMLButtonElement>('[data-testid=settings-machine]').click();
  await waitFor(() => document.querySelector('[data-testid=settings-machine-menu]') !== null);
  query<HTMLElement>(`[data-testid=settings-machine-menu] [data-value="${remote.id}"]`).click();
  await waitFor(() => query('[data-testid=settings-machine]').textContent?.includes(remote.label) === true);
  // Muting audio works only on Windows; short answers change on any machine.
  const short = remote.store.settings?.shortAnswers ?? true;
  const own = store.settings?.shortAnswers ?? true;
  query<HTMLInputElement>('[data-testid=setting-short-answers]').click();
  await waitFor(() => (remote.store.settings?.shortAnswers ?? true) === !short);
  expect(store.settings?.shortAnswers ?? true).toBe(own);
  // The window never moved: same machine, same conversation, still on the page it showed.
  expect([workspace.active, remote.store.openThread, remote.store.settingsTab]).toEqual([remote.store, thread, 'general']);
  expect(query('[data-testid=settings-scope]').dataset.scope).toBe('device');
  expect(query('#settings-agent-replies [data-testid=card-scope]').contains(query('[data-testid=settings-machine]'))).toBe(true);
  expect(document.querySelectorAll('[data-testid=settings-machine]')).toHaveLength(1);
  // A page of this device says so once under its title, with no picker; the group's Machines page shows its title alone.
  remote.store.showSettings('appearance');
  await waitFor(() => remote.store.settingsTab === 'appearance' && document.querySelector('[data-testid=settings-machine]') === null);
  expect(query('[data-testid=settings-scope]').textContent?.trim()).toBe(strings.settings.scopeDevice);
  remote.store.showSettings('machines');
  await waitFor(() => remote.store.settingsTab === 'machines' && document.querySelector('[data-testid=settings-scope]') === null);
});

test('a page says where it applies once: one line for most of its cards, a tag only on a card that differs', async () => {
  await mountOnFake('/?fake=1');
  await waitFor(() => workspace.machines.length === 1 && store.connection === 'ready');
  const machine = workspace.machines[0]!;
  // General is mostly this device's switches: the line says "this device" once, each machine card names its machine.
  store.showSettings('general');
  await waitFor(() => document.querySelector('#settings-agent-replies [data-testid=card-scope]') !== null);
  expect(query('[data-testid=settings-scope]').textContent?.trim()).toBe(strings.settings.scopeDevice);
  expect([...document.querySelectorAll<HTMLElement>('[data-testid=card-scope]')].map((tag) => tag.dataset.kind)).toEqual(['machine', 'machine', 'machine', 'machine']);
  expect(query('#settings-agents-alone [data-testid=card-scope]').dataset.kind).toBe('machine');
  expect(query('#settings-discord-presence [data-testid=card-scope]').dataset.kind).toBe('machine');
  expect(document.body.textContent?.split(strings.settings.cardDevice)).toHaveLength(1);
  expect(query('#settings-agent-replies [data-testid=card-scope]').textContent?.trim()).toBe(fill(strings.settings.cardMachine, { machine: machineName(machine) }));
  // Browser holds this device's settings alone: its card carries no tag, the line under the title says it once.
  store.showSettings('browser');
  await waitFor(() => document.querySelector('[data-testid=browser-profiles-card]') !== null && document.querySelector('[data-testid=settings-scope]') !== null);
  expect(query('[data-testid=settings-scope]').dataset.scope).toBe('device');
  expect(query('[data-testid=settings-scope]').textContent?.trim()).toBe(strings.settings.scopeDevice);
  expect(document.querySelectorAll('[data-testid=card-scope]')).toHaveLength(0);
  // A page of the machine's agent settings: "Agent settings apply on studio", the name plain text with nothing to pick.
  store.showSettings('voice');
  await waitFor(() => document.querySelector('[data-testid=settings-scope][data-scope=machine]') !== null);
  expect(query('[data-testid=settings-scope]').textContent?.trim()).toBe(fill(strings.settings.scopeMachine, { machine: machineName(machine) }));
  expect(document.querySelector('[data-testid=settings-scope] [data-testid=settings-machine]')).toBeNull();
  expect(document.querySelectorAll('[data-testid=card-scope]')).toHaveLength(0);
  // The scope sits on the title's own line, the header SettingsShell pins at the top while the page scrolls.
  const titleRow = query('[data-testid=settings-title-row]');
  expect(titleRow.querySelector('h1')?.textContent).toContain(strings.speech.heading);
  expect(titleRow.contains(query('[data-testid=settings-scope]'))).toBe(true);
});

test("a mochi's conversation keeps the thread list at its own width: the title bar, the right panel and the list's handle agree on every page", async () => {
  const drag = (handle: HTMLElement, fromX: number, toX: number) => {
    const pointer = (type: string, x: number) => {
      const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: 100 });
      Object.defineProperties(event, { pointerType: { value: 'mouse' }, pointerId: { value: 1 } });
      return event;
    };
    handle.dispatchEvent(pointer('pointerdown', fromX));
    handle.dispatchEvent(pointer('pointermove', toX));
    handle.dispatchEvent(pointer('pointerup', toX));
    flushSync();
  };
  const agree = (width: number) => {
    expect(query('.app').style.getPropertyValue('--bar-left')).toBe(`calc(${width}px + var(--frame-gap))`);
    expect(query('[data-testid=sidebar]').style.getPropertyValue('--sidebar-width')).toBe(`${width}px`);
    expect(query('[data-testid=sidebar-resize]').getAttribute('aria-valuenow')).toBe(String(width));
    expect(panelSibling(store, 1400)).toBe(width);
  };

  writeExperiments(['resident-agents']);
  await mountOnFake('/?fake=1&agents=1');
  try {
    await waitFor(() => store.openThread !== null);
    store.setSidebarWidth(360);
    flushSync();
    agree(360);
    expect(query('[data-testid=sidebar-resize]').getAttribute('aria-valuemax')).toBe('440');

    // A mochi opens beside the list, not in a column of its own: nothing narrows to the old Mochis column's 280 px.
    workspace.showAgents(store);
    const view = AgentsView.of(store);
    await view.refresh();
    await openAgent(store, view.snapshot!.profiles[0]!.id);
    await waitFor(() => store.page === 'agents' && !!store.openThread?.agentSessionId);
    flushSync();
    expect(document.querySelector('[data-testid=agents-resize]')).toBeNull();
    agree(360);

    // The list's handle moves there the one width every page shares.
    drag(query('[data-testid=sidebar-resize]'), 360, 300);
    agree(300);
    expect(store.sidebarWidth).toBe(300);

    store.showChat();
    await waitFor(() => store.page === 'chat');
    flushSync();
    agree(300);
  } finally {
    store.showChat();
  }
});
