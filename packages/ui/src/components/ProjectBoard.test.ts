import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { setLocaleSetting } from '../lib/i18n.svelte';
import { undo, UNDO_MS } from '../lib/undo.svelte';
import BoardDrawer from './BoardDrawer.svelte';
import { confirm } from '../lib/confirm.svelte';
import DrawerTabs from './DrawerTabs.svelte';
import ProjectBoard from './ProjectBoard.svelte';
import TasksSurface from './TasksSurface.svelte';

afterEach(() => {
  confirm.answer(false);
  localStorage.removeItem('boite:drawer-tab');
  document.body.innerHTML = '';
});

async function settle(): Promise<void> {
  for (let i = 0; i < 6; i++) {
    await new Promise(resolve => setTimeout(resolve, 0));
    await tick();
  }
  flushSync();
}

async function ready(options: ConstructorParameters<typeof FakeClient>[0] = {}): Promise<{ store: Store; client: FakeClient }> {
  const client = new FakeClient({ delayMs: 0, boardDemo: true, ...options });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  return { store, client };
}

function texts(column: string): string[] {
  return [...document.querySelectorAll(`[data-column=${column}] [data-testid=board-card-text]`)].map(node => node.textContent!.trim());
}

function card(text: string): HTMLElement {
  const found = [...document.querySelectorAll<HTMLElement>('[data-testid=board-card]')].find(node => node.querySelector('[data-testid=board-card-text]')!.textContent!.trim() === text);
  if (!found) throw new Error(`no card ${text}`);
  return found;
}

async function pick(text: string, id: string): Promise<void> {
  card(text).querySelector<HTMLButtonElement>('[data-testid=board-card-menu]')!.click();
  await settle();
  document.querySelector<HTMLButtonElement>(`[data-value="${id}"]`)!.click();
  await settle();
}

test('the board puts each card in its column, starts a /goal2 for a card put in progress and moves the rest by menu or drop', async () => {
  const { store, client } = await ready();
  const component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
  try {
    await settle();
    expect(texts('todo')).toEqual(['Give the file tree its rows', 'Export invoices as CSV', 'Keyboard shortcut to open the panel']);
    expect(texts('doing')).toEqual(['Dark theme for the settings page']);
    expect(texts('review')).toEqual(['Ship the changes surface', 'Phone chat scroll']);
    expect(texts('done')).toEqual(['Move the trace behind the panel toggle']);
    const dark = card('Dark theme for the settings page');
    expect(dark.querySelector('[data-testid=board-card-progress]')!.textContent).toContain('2/5');
    expect(dark.querySelector('[data-testid=board-card-agent]')!.textContent).toContain('claude-opus-5-5');
    expect(card('Phone chat scroll').querySelector('[data-testid=board-card-state]')!.textContent).toBe('Under review');
    // A card a plugin added says which, and one the owner added says nothing.
    expect(card('Export invoices as CSV').querySelector('[data-testid=board-card-plugin]')!.textContent).toBe('By plugin Standup');
    expect(card('Keyboard shortcut to open the panel').querySelector('[data-testid=board-card-plugin]')).toBeNull();
    expect(card('Ship the changes surface').querySelector('[data-testid=board-card-state]')!.textContent).toBe('Awaiting you');
    // The checklist unfolds under the card's text.
    dark.querySelector<HTMLButtonElement>('[data-testid=board-card-text]')!.click();
    await settle();
    expect(dark.querySelectorAll('[data-testid=goal-checklist-item]')).toHaveLength(5);

    // In progress: a new conversation of the project works on the card as a reviewed goal, and the card links it.
    const before = new Set(store.threads.map(thread => thread.id));
    const calls = vi.spyOn(client, 'call');
    await pick('Export invoices as CSV', 'move:doing');
    expect(calls.mock.calls.some(([method]) => method === 'threads.create')).toBe(false);
    expect(confirm.current?.body).toContain('echo-1');
    expect(confirm.current?.body).toContain('review');
    confirm.answer(true);
    await settle();
    // The fake agent claims at once, so its goal may already be under review.
    expect(texts('todo')).not.toContain('Export invoices as CSV');
    expect([...texts('doing'), ...texts('review')]).toContain('Export invoices as CSV');
    const started = store.threads.find(thread => !before.has(thread.id))!;
    // Named after the card when created. Its first turn then has it retitled (`Echo: /goal2 ...` here, 200 ms
    // later in the fake), which a slow runner reached before this line.
    expect(calls.mock.calls.find(([method]) => method === 'threads.create')?.[1]).toMatchObject({ projectId: 'p-boite', title: 'Export invoices as CSV' });
    expect(started.projectId).toBe('p-boite');
    const [linked] = (await client.call('todos.list', { threadId: 't-trace' })).filter(todo => todo.text === 'Export invoices as CSV');
    expect(linked!.goalThreadId).toBe(started.id);
    const goal = (await client.call('threads.get', { threadId: started.id })).activity?.goal;
    expect(goal).toMatchObject({ objective: 'Export invoices as CSV', review: { maxRounds: 5 } });

    // In review by the menu, then Done: the user's confirmation.
    await pick('Keyboard shortcut to open the panel', 'move:review');
    expect(texts('review')).toContain('Keyboard shortcut to open the panel');
    await pick('Ship the changes surface', 'move:done');
    expect(texts('done')).toEqual(['Move the trace behind the panel toggle', 'Ship the changes surface']);

    // Dropped back in To do, a card lets go of its conversation, which goes on by itself.
    const drag = new Event('dragstart', { bubbles: true }) as DragEvent;
    card('Dark theme for the settings page').dispatchEvent(drag);
    const todo = document.querySelector<HTMLElement>('[data-column=todo]')!;
    todo.dispatchEvent(Object.assign(new Event('dragover', { bubbles: true, cancelable: true })));
    flushSync();
    expect(todo.classList.contains('over')).toBe(true);
    todo.dispatchEvent(new Event('drop', { bubbles: true, cancelable: true }));
    await settle();
    expect(texts('doing')).toContain('Dark theme for the settings page');
    expect(confirm.current?.altLabel).toBe('Detach and keep running');
    confirm.answer('alt');
    await settle();
    expect(calls.mock.calls.some(([method]) => method === 'turns.stop')).toBe(false);
    expect(texts('todo')).toContain('Dark theme for the settings page');
    expect((await client.call('todos.list', { threadId: 't-trace' })).find(entry => entry.id === 'board-todo-3')!.goalThreadId).toBeNull();
  } finally {
    unmount(component);
  }
});

test('a start that loses to another device leaves no stray conversation, and a card whose goal stopped starts it again', async () => {
  const { store, client } = await ready();
  const component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
  try {
    await settle();
    // This device still sees the card unlinked; another one linked it first.
    const stale = { ...(await client.call('todos.list', { threadId: 't-trace' })).find(todo => todo.id === 'board-todo-1')! };
    await client.call('todos.update', { threadId: 't-trace', todoId: 'board-todo-1', goalThreadId: 't-board-scroll' });
    const before = store.threads.map(thread => thread.id).sort();
    expect(await store.startCardGoal('t-trace', stale)).toBeNull();
    await settle();
    expect(store.threads.map(thread => thread.id).sort()).toEqual(before);
    expect(store.error).toContain('already works in conversation t-board-scroll');
    store.error = null;

    // The goal removed from its conversation: the card says so and offers to start it again.
    await client.call('threads.activity.control', { threadId: 't-board-dark', kind: 'goal', action: 'remove' });
    await settle();
    const dark = card('Dark theme for the settings page');
    expect(dark.closest('[data-column]')!.getAttribute('data-column')).toBe('doing');
    expect(dark.querySelector('[data-testid=board-card-state]')!.textContent).toBe('Goal not running');
    await client.call('delegation.configure', { threadId: 't-board-dark', config: { enabled: true, paused: false, profiles: [
      { id: 'check', name: 'Reviewer', providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null }
    ] } });
    await pick('Dark theme for the settings page', 'resume');
    expect(confirm.current?.body).toContain('echo-1 will review');
    expect(confirm.current?.body).toContain('claude-opus-5-5');
    confirm.answer(true);
    await settle();
    expect((await client.call('threads.get', { threadId: 't-board-dark' })).activity?.goal).toMatchObject({ objective: 'Dark theme for the settings page', review: { maxRounds: 5 } });
    expect(card('Dark theme for the settings page').querySelector('[data-testid=board-card-state]')?.textContent).not.toBe('Goal not running');

    // Paused or marked complete by hand in its conversation, the card in progress says so instead of looking at work.
    await client.call('threads.activity.control', { threadId: 't-board-dark', kind: 'goal', action: 'pause' });
    await settle();
    expect(card('Dark theme for the settings page').querySelector('[data-testid=board-card-state]')!.textContent).toBe('Goal paused');
    await client.call('threads.activity.control', { threadId: 't-board-dark', kind: 'goal', action: 'complete' });
    await settle();
    expect(card('Dark theme for the settings page').closest('[data-column]')!.getAttribute('data-column')).toBe('doing');
    expect(card('Dark theme for the settings page').querySelector('[data-testid=board-card-state]')!.textContent).toBe('Goal complete');
  } finally {
    unmount(component);
  }
});

test.each([true, false])('a late confirmation cannot replace a goal another device restored and paused (review: %s)', async review => {
  const { store, client } = await ready();
  const component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
  try {
    await settle();
    const threadId = 't-board-dark';
    await client.call('threads.activity.control', { threadId, kind: 'goal', action: 'remove' });
    await settle();
    await pick('Dark theme for the settings page', 'resume');
    expect(confirm.current).not.toBeNull();
    await client.call('threads.activity.set', { threadId, goal: { objective: 'Check the palette', review } });
    await client.call('threads.activity.control', { threadId, kind: 'goal', action: 'pause' });
    await settle();
    confirm.answer(true);
    await settle();
    expect((await client.call('threads.get', { threadId })).activity?.goal).toMatchObject({ objective: 'Check the palette', status: 'paused' });
    expect(document.querySelector('[data-testid=board-error]')?.textContent).toContain('already has a goal');
  } finally { unmount(component); }
});

test('dropping a card can be cancelled before creating a conversation', async () => {
  const { store, client } = await ready();
  const component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
  try {
    await settle();
    const calls = vi.spyOn(client, 'call');
    card('Export invoices as CSV').dispatchEvent(new Event('dragstart', { bubbles: true }));
    document.querySelector('[data-column=doing]')!.dispatchEvent(new Event('drop', { bubbles: true, cancelable: true }));
    await settle();
    expect(confirm.current?.body).toContain('echo-1');
    confirm.answer(false);
    await settle();
    expect(texts('todo')).toContain('Export invoices as CSV');
    expect(calls.mock.calls.some(([method]) => method === 'threads.create')).toBe(false);
    await pick('Export invoices as CSV', 'move:doing');
    expect(confirm.current?.body).toContain('echo-1');
    store.openThread!.model = 'changed-elsewhere';
    confirm.answer(true);
    await settle();
    expect(calls.mock.calls.some(([method]) => method === 'threads.create')).toBe(false);
  } finally { unmount(component); }
});

test.each(['refused', 'busy', 'pending', 'review', 'turn'])('returning a card to To do waits for Stop (%s)', async outcome => {
  const { store, client } = await ready({ principal: 'session' });
  HTMLElement.prototype.scrollTo = () => {};
  const component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: true } });
  try {
    let threadId = outcome === 'review' ? 't-board-scroll' : 't-board-dark';
    const todoId = outcome === 'review' ? 'board-todo-4' : outcome === 'turn' ? 'board-todo-1' : 'board-todo-3';
    if (outcome === 'turn') {
      // The demo's dark card has a static running badge. Start a real fake
      // turn here so the successful Stop also exercises the scheduler.
      threadId = (await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' })).id;
      await client.call('todos.update', { threadId: 't-trace', todoId, goalThreadId: threadId });
      await client.call('turns.start', { threadId, prompt: '[permission]' });
    }
    await settle();
    const text = store.todos['p-boite']!.find(todo => todo.id === todoId)!.text;
    const call = client.call.bind(client);
    const calls = vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
      if (method === 'turns.stop' && outcome === 'refused') throw new Error('Stop refused');
      if (method === 'turns.stop' && outcome === 'pending') return { stopped: true, pending: 1 };
      return call(method, params);
    });
    await pick(text, 'move:todo');
    expect(confirm.current?.confirmLabel).toBe('Stop and move');
    confirm.answer(true);
    await vi.waitFor(() => {
      flushSync();
      if (outcome === 'review' || outcome === 'turn') expect(texts('todo')).toContain(text);
      else expect(store.error).toContain(outcome === 'refused' ? 'Stop refused' : 'still linked');
    });
    expect(calls.mock.calls).toContainEqual(['turns.stop', { threadId }]);
    const linked = (await client.call('todos.list', { threadId: 't-trace' })).find(todo => todo.id === todoId);
    expect(linked?.goalThreadId).toBe(outcome === 'review' || outcome === 'turn' ? null : threadId);
    if (outcome === 'review') expect((await client.call('threads.get', { threadId })).activity?.goal?.status).toBe('paused');
  } finally { unmount(component); }
});

test('a phone swipes the board one column a screen, a dot per column, and reaches it from a paired device', async () => {
  const { store } = await ready({ principal: 'session' });
  expect(store.owner).toBe(false);
  // jsdom lays nothing out and has no scrolling: the pager's page follows the dot it was sent to.
  const scrolled: number[] = [];
  HTMLElement.prototype.scrollTo = function (this: HTMLElement, options?: ScrollToOptions | number) { scrolled.push(typeof options === 'number' ? options : options?.left ?? 0); } as typeof HTMLElement.prototype.scrollTo;
  const component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: true } });
  try {
    await settle();
    expect(document.querySelector('[data-testid=project-board]')!.classList.contains('pager')).toBe(true);
    // No drag under a finger: a card moves by its menu.
    expect(card('Export invoices as CSV').getAttribute('draggable')).toBe('false');
    const dots = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=board-page]')];
    expect(dots.map(dot => dot.getAttribute('aria-label'))).toEqual(['To do, 3', 'In progress, 1', 'In review, 2', 'Done, 1']);
    expect(dots.map(dot => dot.getAttribute('aria-selected'))).toEqual(['true', 'false', 'false', 'false']);
    dots[2]!.click();
    await settle();
    expect(dots.map(dot => dot.getAttribute('aria-selected'))).toEqual(['false', 'false', 'true', 'false']);
    // A device is the user: it confirms a card an agent claimed.
    await pick('Ship the changes surface', 'move:done');
    expect(texts('done')).toContain('Ship the changes surface');
    expect(dots.map(dot => dot.getAttribute('aria-selected'))).toEqual(['false', 'false', 'false', 'true']);
    // Its conversation gets the screen: the board steps aside rather than covering it.
    store.showBoard();
    await pick('Dark theme for the settings page', 'open');
    await vi.waitFor(() => expect(store.openThread?.id).toBe('t-board-dark'));
    expect(store.boardShown).toBe(false);
  } finally {
    unmount(component);
  }
});

test('Ctrl+J opens the drawer on the tab picked last, the terminal until then; a device without a shell opens the board', async () => {
  const { store } = await ready();
  expect(store.boardAvailable()).toBe(true);
  // Never picked: Ctrl+J is the shell it was before the board.
  store.toggleDrawer();
  expect([store.boardShown, store.terminalShown('t-trace'), store.drawerTab]).toEqual([false, true, 'terminal']);
  store.toggleDrawer();
  expect(store.terminalShown('t-trace')).toBe(false);
  // Picked once, the board is what it opens.
  store.showBoard();
  store.toggleDrawer();
  expect(store.boardShown).toBe(false);
  store.toggleDrawer();
  expect([store.boardShown, store.terminalShown('t-trace'), store.drawerTab]).toEqual([true, false, 'board']);
  // The terminal tab: the board steps aside and Ctrl+J comes back to the shell.
  store.showBoard();
  const tabs = mount(DrawerTabs, { target: document.body, props: { store, current: 'board' } });
  try {
    document.querySelector<HTMLButtonElement>('[data-testid=drawer-tab-terminal]')!.click();
    expect([store.boardShown, store.terminalShown('t-trace'), store.drawerTab]).toEqual([false, true, 'terminal']);
    store.toggleDrawer();
    expect(store.terminalShown('t-trace')).toBe(false);
    store.toggleDrawer();
    expect([store.boardShown, store.terminalShown('t-trace')]).toEqual([false, true]);
    store.showBoard();
    expect([store.boardShown, store.terminalShown('t-trace'), store.drawerTab]).toEqual([true, false, 'board']);
  } finally {
    unmount(tabs);
  }

  // From the keyboard: Right and Left step between the tabs and the focus follows.
  const keyed = mount(DrawerTabs, { target: document.body, props: { store, current: 'board' } });
  try {
    const board = document.querySelector<HTMLButtonElement>('[data-testid=drawer-tab-board]')!;
    expect([board.tabIndex, document.querySelector<HTMLButtonElement>('[data-testid=drawer-tab-terminal]')!.tabIndex]).toEqual([0, -1]);
    board.focus();
    board.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true }));
    await settle();
    expect([store.boardShown, store.terminalShown('t-trace')]).toEqual([false, true]);
    expect(document.activeElement?.getAttribute('data-testid')).toBe('drawer-tab-terminal');
  } finally {
    unmount(keyed);
  }
  const back = mount(DrawerTabs, { target: document.body, props: { store, current: 'terminal' } });
  try {
    document.querySelector<HTMLButtonElement>('[data-testid=drawer-tab-terminal]')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true, cancelable: true }));
    await settle();
    expect([store.boardShown, store.terminalShown('t-trace')]).toEqual([true, false]);
    expect(document.activeElement?.getAttribute('data-testid')).toBe('drawer-tab-board');
  } finally {
    unmount(back);
  }
  // A click on the terminal tab already showing gives the keyboard back to its shell.
  store.toggleTerminal();
  await vi.waitFor(() => expect(store.terminalLayout('t-trace')).not.toBeNull());
  const shown = mount(DrawerTabs, { target: document.body, props: { store, current: 'terminal' } });
  const focus = vi.spyOn(store, 'focusShell');
  try {
    document.querySelector<HTMLButtonElement>('[data-testid=drawer-tab-terminal]')!.click();
    expect(focus).toHaveBeenCalledWith(store.terminalLayout('t-trace')!.active);
    expect([store.boardShown, store.terminalShown('t-trace')]).toEqual([false, true]);
  } finally {
    focus.mockRestore();
    unmount(shown);
  }

  // A terminal left open in another thread stays put away once the board took the drawer.
  store.hideBoard();
  await store.open('t-board-dark');
  store.toggleTerminal();
  expect(store.terminalShown('t-board-dark')).toBe(true);
  await store.open('t-trace');
  store.showBoard();
  await store.open('t-board-dark');
  expect([store.boardShown, store.terminalShown('t-board-dark')]).toEqual([true, false]);
  await store.open('t-trace');

  // A core that does not link cards to goals has no board: Ctrl+J is the terminal again.
  store.core!.features!.projectBoard = false;
  expect(store.boardAvailable()).toBe(false);
  store.hideBoard();
  store.toggleDrawer();
  expect([store.boardShown, store.terminalShown('t-trace')]).toEqual([false, true]);
  store.core!.features!.projectBoard = true;

  const phone = await ready({ principal: 'session' });
  phone.store.toggleDrawer();
  expect(phone.store.boardShown).toBe(true);
  const phoneTabs = mount(DrawerTabs, { target: document.body, props: { store: phone.store, current: 'board' } });
  try {
    expect(document.querySelectorAll('[data-testid=drawer-tab-terminal]')).toHaveLength(0);
  } finally {
    unmount(phoneTabs);
  }
});

/** Holds every call of `method` until released, the way a busy machine answers late. */
function holdCalls(client: FakeClient, method: string): () => void {
  const call = client.call.bind(client);
  const held: Array<() => void> = [];
  vi.spyOn(client, 'call').mockImplementation(((name: string, params: unknown) => name === method
    ? new Promise<void>(resolve => held.push(resolve)).then(() => call(name as never, params as never))
    : call(name as never, params as never)) as never);
  return () => { for (const release of held.splice(0)) release(); };
}

test('a card moved or added shows at once while the machine is slow to answer', async () => {
  const { store, client } = await ready();
  const component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
  try {
    await settle();
    const releaseUpdate = holdCalls(client, 'todos.update');
    await pick('Ship the changes surface', 'move:done');
    // Unanswered yet, the card already sits where it was put, nowhere else.
    expect(texts('done')).toContain('Ship the changes surface');
    expect(texts('review')).not.toContain('Ship the changes surface');
    releaseUpdate();
    await settle();
    expect(texts('done')).toContain('Ship the changes surface');
    vi.restoreAllMocks();

    const releaseAdd = holdCalls(client, 'todos.add');
    document.querySelector<HTMLButtonElement>('[data-testid=board-add]')!.click();
    await settle();
    const input = document.querySelector<HTMLInputElement>('[data-testid=board-add-input]')!;
    input.value = 'Second card here';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    const enter = () => input.form!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    enter();
    flushSync();
    // Enter empties the field at once, so a second Enter on a slow machine adds nothing twice.
    expect(document.querySelector<HTMLInputElement>('[data-testid=board-add-input]')?.value).toBe('');
    enter();
    releaseAdd();
    await settle();
    expect(texts('todo').filter(text => text === 'Second card here')).toHaveLength(1);
  } finally {
    unmount(component);
  }
});

test('a card waits in progress while its conversation is made: a drag or menu move back to To do does nothing meanwhile', async () => {
  const { store, client } = await ready();
  const component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
  try {
    await settle();
    const release = holdCalls(client, 'todos.update');
    await pick('Export invoices as CSV', 'move:doing');
    confirm.answer(true);
    await settle();
    const starting = card('Export invoices as CSV');
    expect(texts('doing')).toContain('Export invoices as CSV');
    expect(starting.getAttribute('draggable')).toBe('false');
    starting.querySelector<HTMLButtonElement>('[data-testid=board-card-menu]')!.click();
    await settle();
    expect(document.querySelector<HTMLButtonElement>('[data-value="move:todo"]')!.disabled).toBe(true);
    document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    await settle();
    // A drop on To do while it starts is not taken: one column, one card.
    starting.dispatchEvent(new Event('dragstart', { bubbles: true }));
    const drop = new Event('drop', { bubbles: true, cancelable: true });
    document.querySelector('[data-column=todo]')!.dispatchEvent(drop);
    await settle();
    expect(texts('todo')).not.toContain('Export invoices as CSV');
    release();
    await settle();
    vi.restoreAllMocks();
    await settle();
    expect(texts('todo')).not.toContain('Export invoices as CSV');
    expect([...texts('doing'), ...texts('review')].filter(text => text === 'Export invoices as CSV')).toHaveLength(1);
    expect(store.todos[store.openThread!.projectId!]!.find(todo => todo.text === 'Export invoices as CSV')!.goalThreadId).toBeTruthy();
  } finally {
    vi.restoreAllMocks();
    unmount(component);
  }
});

test('a very long card names itself in one short line in the removal toast', async () => {
  const { store } = await ready();
  const component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
  try {
    await settle();
    const long = `Giant card ${'body sentence '.repeat(140)}`.trim();
    await store.addTodo('t-trace', long);
    await settle();
    expect(card(long).querySelector('[data-testid=board-card-text]')!.getAttribute('title')).toBe(long);
    await pick(long, 'remove');
    expect(undo.current?.message).toBe('Removed "Giant card body sentence body sentence body sentence body..."');
    await undo.take();
    await settle();
  } finally {
    unmount(component);
  }
});

test('Add a card keeps an over-long text with the limit under it, keeps a draft across a tab switch, and shows the card it adds', async () => {
  const { store } = await ready();
  let component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
  const field = () => document.querySelector<HTMLInputElement>('[data-testid=board-add-input]');
  const type = (text: string) => { field()!.value = text; field()!.dispatchEvent(new Event('input', { bubbles: true })); flushSync(); };
  const enter = async () => { field()!.form!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); await settle(); };
  try {
    await settle();
    document.querySelector<HTMLButtonElement>('[data-testid=board-add]')!.click();
    await settle();
    type('x'.repeat(2400));
    expect(document.querySelector('[data-testid=board-too-long]')!.textContent).toBe('A card holds at most 2,000 characters; this one has 2,400.');
    await enter();
    // Refused before sending: the text stays to be shortened, nothing was added.
    expect(field()!.value).toHaveLength(2400);
    expect(texts('todo')).toHaveLength(3);

    type('Half written draft');
    // The drawer shows the terminal and comes back: the field and its text are there again.
    unmount(component);
    component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
    await settle();
    expect(field()!.value).toBe('Half written draft');

    const list = document.querySelector<HTMLElement>('[data-column=todo] .cards')!;
    list.scrollTop = 400;
    await enter();
    expect(texts('todo')).toContain('Half written draft');
    expect(list.scrollTop).toBe(0);
    expect(field()!.value).toBe('');
  } finally {
    unmount(component);
  }
});

test('a removed card leaves the board and the panel alike, comes back with Undo, and goes once the Undo expires, board closed or not', async () => {
  const { store, client } = await ready();
  let component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
  const panel = mount(TasksSurface, { target: document.body, props: { store } });
  const list = async () => (await client.call('todos.list', { threadId: 't-trace' })).map(todo => todo.text);
  const listed = () => [...document.querySelectorAll('[data-testid=todo-row] .text')].map(node => node.textContent!.trim());
  try {
    await settle();
    expect(listed()).toContain('Dark theme for the settings page');
    await pick('Dark theme for the settings page', 'remove');
    expect(texts('doing')).not.toContain('Dark theme for the settings page');
    // The panel's Project todos agrees with the board while the Undo is offered.
    expect(listed()).not.toContain('Dark theme for the settings page');
    expect(undo.current?.message).toBe('Removed "Dark theme for the settings page"');
    await undo.take();
    await settle();
    // Back in its column with its conversation, never re-created, and back in the panel.
    expect(texts('doing')).toEqual(['Dark theme for the settings page']);
    expect(card('Dark theme for the settings page').querySelector('[data-testid=board-card-agent]')).not.toBeNull();
    expect(listed()).toContain('Dark theme for the settings page');
    expect(await list()).toContain('Dark theme for the settings page');

    // The board closed meanwhile: the Undo stays offered and still brings the card back.
    await pick('Phone chat scroll', 'remove');
    unmount(component);
    await settle();
    expect(await list()).toContain('Phone chat scroll');
    expect(listed()).not.toContain('Phone chat scroll');
    await undo.take();
    await settle();
    expect(listed()).toContain('Phone chat scroll');

    // Once the Undo expires, the machine forgets the card.
    component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
    await settle();
    card('Phone chat scroll').querySelector<HTMLButtonElement>('[data-testid=board-card-menu]')!.click();
    await settle();
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    document.querySelector<HTMLButtonElement>('[data-value="remove"]')!.click();
    flushSync();
    vi.advanceTimersByTime(UNDO_MS);
    vi.useRealTimers();
    await settle();
    expect(await list()).not.toContain('Phone chat scroll');
    expect(undo.current).toBeNull();
    expect(texts('review')).not.toContain('Phone chat scroll');
    expect(listed()).not.toContain('Phone chat scroll');
  } finally {
    vi.useRealTimers();
    unmount(component);
    unmount(panel);
  }
});

test('a board too narrow for four columns pages them like a phone instead of cutting the last off', async () => {
  const { store } = await ready();
  const width = Object.getOwnPropertyDescriptor(Element.prototype, 'clientWidth')!;
  Object.defineProperty(Element.prototype, 'clientWidth', { configurable: true, get() { return (this as HTMLElement).dataset.testid === 'project-board' ? 600 : 0; } });
  const component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
  try {
    await settle();
    expect(document.querySelector('[data-testid=project-board]')!.classList.contains('pager')).toBe(true);
    expect(document.querySelectorAll('[data-testid=board-page]')).toHaveLength(4);
  } finally {
    unmount(component);
    Object.defineProperty(Element.prototype, 'clientWidth', width);
  }
});

test('Add a card the core refuses keeps its text in the field', async () => {
  const { store, client } = await ready();
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'todos.add') throw new Error('board offline');
    return call(method, params);
  });
  const component = mount(ProjectBoard, { target: document.body, props: { store, threadId: 't-trace', narrow: false } });
  const field = () => document.querySelector<HTMLInputElement>('[data-testid=board-add-input]')!;
  try {
    await settle();
    document.querySelector<HTMLButtonElement>('[data-testid=board-add]')!.click();
    await settle();
    field().value = 'Card the core refuses';
    field().dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    field().form!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    await settle();
    expect(store.error).toContain('board offline');
    expect(field().value).toBe('Card the core refuses');
  } finally {
    unmount(component);
    vi.restoreAllMocks();
  }
});

test('the drawer names the drafts project in the app language', async () => {
  const { store } = await ready();
  const project = store.projects.find(entry => entry.id === store.openThread!.projectId)!;
  Object.assign(project, { name: 'Drafts', kind: 'drafts' });
  await setLocaleSetting('fr');
  const drawer = mount(BoardDrawer, { target: document.body, props: { store, threadId: 't-trace', closing: false, attach: () => ({ destroy() {} }), onexit: () => {} } });
  try {
    await settle();
    const name = document.querySelector('[data-testid=board-drawer] [data-testid=board-project]')!;
    expect(name.textContent).toBe('Brouillons');
    // A name behind its folder, outside the tab strip: nothing there reads as a third tab.
    expect(name.closest('[role=tablist]')).toBeNull();
    expect(name.querySelector('svg')).not.toBeNull();
  } finally {
    unmount(drawer);
    await setLocaleSetting('en');
  }
});
