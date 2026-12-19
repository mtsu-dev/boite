import { expect, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { FAKE_DRAFTS_PATH } from '../lib/fake-client/shared';
import { strings } from '../lib/strings';
import { Store } from '../lib/store.svelte';
import { threadState } from '../lib/thread-state';
import TasksSurface from './TasksSurface.svelte';
import ThreadHeader from './ThreadHeader.svelte';

const URL = 'https://github.com/example/repo/pull/7';

async function settle(): Promise<void> {
  for (let i = 0; i < 5; i++) {
    await new Promise(resolve => setTimeout(resolve, 0));
    await tick();
  }
  flushSync();
}

test('the panel lists the pull requests a thread watches with what the last read saw, and stops one', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const component = mount(TasksSurface, { target: document.body, props: { store } });
  try {
    await settle();
    // No watch, no section.
    expect(document.querySelector('[data-testid=tasks-section-watches]')).toBeNull();
    await expect(client.call('threads.watchPullRequest', { threadId: 't-trace' })).rejects.toThrow('no linked pull request');
    await client.call('threads.watchPullRequest', { threadId: 't-trace', url: URL });
    await settle();
    const row = document.querySelector<HTMLElement>('[data-testid=pr-watch]')!;
    expect(row.querySelector('a')!.getAttribute('href')).toBe(URL);
    expect(row.textContent).toContain('#7');
    expect(row.textContent).toContain('4 checks · 2 running');
    // A thread at rest with a watch whose checks still run reads as watching, not done, read or not.
    expect(threadState(store.openThread!)).toBe('watching');
    expect(threadState({ ...store.openThread!, unread: true })).toBe('watching');

    row.querySelector<HTMLButtonElement>('[data-testid=pr-watch-stop]')!.click();
    await settle();
    expect(document.querySelector('[data-testid=pr-watch]')).toBeNull();
    expect(store.openThread!.pullRequestWatches).toEqual([]);

    // Stop on the thread ends its watches too.
    await client.call('threads.watchPullRequest', { threadId: 't-trace', url: '7' });
    expect((await client.call('turns.stop', { threadId: 't-trace' })).stopped).toBe(true);
    await settle();
    expect(document.querySelector('[data-testid=pr-watch]')).toBeNull();
  } finally {
    await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = ''; window.localStorage.clear();
  }
});

test('the thread header shows the watches with their status and stops one from its menu, phones included', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const component = mount(ThreadHeader, { target: document.body, props: { store } });
  try {
    await settle();
    expect(document.querySelector('[data-testid=thread-watches]')).toBeNull();
    await client.call('threads.watchPullRequest', { threadId: 't-trace', url: URL });
    await settle();
    const trigger = document.querySelector<HTMLButtonElement>('[data-testid=thread-watches-trigger]')!;
    expect(trigger.textContent).toContain('#7');
    trigger.click();
    await settle();
    const items = document.querySelectorAll<HTMLElement>('[data-testid=thread-watches-trigger-menu] [role=menuitem]');
    expect(items).toHaveLength(2);
    expect(items[0]!.textContent).toContain('Open checks #7');
    expect(items[0]!.textContent).toContain('4 checks · 2 running');
    expect(items[1]!.textContent).toContain('Stop watching #7');
    items[1]!.click();
    await settle();
    expect(store.openThread!.pullRequestWatches).toEqual([]);
    expect(document.querySelector('[data-testid=thread-watches]')).toBeNull();
  } finally {
    await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = ''; window.localStorage.clear();
  }
});


test('the checklist shows under its goal while the tracker writes the first list, where the goal bar\'s button leads', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  store.openThread!.activity = { tasks: [], loop: null, goal: { objective: 'Ship it', status: 'active', iterations: 0, error: null,
    checklist: { threadId: 'tracker-1', phase: 'writing', model: null, effort: null, error: null, items: [] } } };
  const component = mount(TasksSurface, { target: document.body, props: { store } });
  try {
    await settle();
    await vi.waitFor(() => expect(document.querySelector('[data-testid=tasks-checklist]')!.textContent).toContain('Writing the checklist'));
    // One block: the goal, then its checklist, in the same section; no header of its own.
    expect(document.querySelector('[data-testid=tasks-goal]')!.closest('section')!.contains(document.querySelector('[data-testid=tasks-checklist]'))).toBe(true);
    expect(document.querySelector('[data-testid=tasks-checklist] [data-testid=goal-checklist-open]')).not.toBeNull();
  } finally {
    unmount(component);
    document.body.innerHTML = '';
  }
});

test('a reviewed goal\'s checklist lists what is left under the goal, folds dropped items, and reviews have their own section', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  store.openThread!.activity = { tasks: [], loop: null, goal: { objective: 'Ship it', status: 'active', iterations: 2, error: null,
    review: { phase: 'working', maxRounds: 5, reviewerThreadId: null, claimTurnId: null, delivered: 1, verdicts: [
      { round: 1, verdict: 'fail', summary: '- The CSV export drops the totals', threadId: 'reviewer-1', finishedAt: 1 },
      { round: 2, verdict: 'pass', summary: 'Both exports work.', threadId: 'reviewer-2', finishedAt: 2 },
    ] },
    checklist: { threadId: null, phase: 'idle', model: null, effort: null, error: null, items: [
      { id: 1, text: 'Add a dark theme', source: 'dark theme', status: 'done' },
      { id: 2, text: 'Export invoices as CSV', source: 'CSV', status: 'open' },
      { id: 3, text: 'Mail the invoices', source: 'mail', status: 'cancelled' },
    ] } } };
  const component = mount(TasksSurface, { target: document.body, props: { store } });
  try {
    await settle();
    await vi.waitFor(() => expect(document.querySelectorAll('[data-testid=tasks-checklist] [data-testid=goal-checklist-item]')).toHaveLength(2));
    const items = () => [...document.querySelectorAll<HTMLElement>('[data-testid=tasks-checklist] [data-testid=goal-checklist-item]')].map(item => [item.dataset.state, item.querySelector('.text')!.textContent]);
    expect(items()).toEqual([['done', 'Add a dark theme'], ['next', 'Export invoices as CSV']]);
    expect(document.querySelector('[data-testid=tasks-checklist-progress]')!.textContent).toContain('1/2 done');
    expect(document.querySelector('[data-testid=tasks-checklist] [data-testid=goal-checklist]')!.classList.contains('dense')).toBe(true);
    // A dropped item waits folded under the list, opened on demand.
    const dropped = document.querySelector<HTMLButtonElement>('[data-testid=goal-checklist-dropped-toggle]')!;
    expect(dropped.textContent).toContain('1 dropped');
    dropped.click();
    flushSync();
    expect(items()).toEqual([['done', 'Add a dark theme'], ['next', 'Export invoices as CSV'], ['cancelled', 'Mail the invoices']]);
    // The agent reported no task list: no empty section says so.
    expect(document.querySelector('[data-testid=tasks-section-agent]')).toBeNull();
    // The bar keeps only the verdict dots: the panel lists each review, newest first, with what it found.
    const reviews = [...document.querySelectorAll<HTMLElement>('[data-testid=tasks-review]')];
    expect(reviews.map(review => review.dataset.verdict)).toEqual(['pass', 'fail']);
    expect(reviews[1]!.textContent).toContain('- The CSV export drops the totals');
    const open = vi.spyOn(store, 'open').mockResolvedValue(undefined as never);
    reviews[1]!.querySelector<HTMLButtonElement>('button')!.click();
    expect(open).toHaveBeenCalledWith('reviewer-1');
  } finally {
    unmount(component);
    document.body.innerHTML = '';
  }
});

test('the board\'s head counts the project todos by state and follows a todo that moves', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const component = mount(TasksSurface, { target: document.body, props: { store } });
  const head = () => document.querySelector('[data-testid=tasks-head]')?.textContent;
  try {
    await settle();
    const before = head();
    await store.addTodo('t-trace', 'Count me in the head');
    await settle();
    expect(head()).not.toBe(before);
    expect(head()).toMatch(/\d+ to do/);
    const todo = store.todos[store.openThread!.projectId!]!.find(item => item.text === 'Count me in the head')!;
    await store.updateTodo('t-trace', todo.id, { status: 'done' });
    await settle();
    expect(head()).toMatch(/\d+ done/);
  } finally {
    await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = ''; window.localStorage.clear();
  }
});

test('a project with no todo leaves the head blank: the section says it once', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  const drafts = await client.call('projects.add', { path: FAKE_DRAFTS_PATH });
  const account = (await client.call('accounts.list', {})).find((one) => one.providerId === 'echo')!;
  const thread = await client.call('threads.create', { projectId: drafts.id, providerId: 'echo', accountId: account.id });
  await store.open(thread.id);
  const component = mount(TasksSurface, { target: document.body, props: { store } });
  try {
    await settle();
    expect(document.body.textContent).toContain(strings.tasks.noTodos);
    expect(document.querySelector('[data-testid=tasks-head]')).toBeNull();
  } finally {
    await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = ''; window.localStorage.clear();
  }
});

test('Enter adds a long todo title, and one over the limit stays in the field with a line saying why', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const component = mount(TasksSurface, { target: document.body, props: { store } });
  const input = () => document.querySelector<HTMLInputElement>('[data-testid=todo-input]')!;
  const type = (value: string) => { input().value = value; input().dispatchEvent(new Event('input', { bubbles: true })); flushSync(); };
  // Enter in the field submits its form, the same way the + button does.
  const enter = () => { input().form!.requestSubmit(); };
  const texts = () => store.todos[store.openThread!.projectId!]!.map(todo => todo.text);
  try {
    await settle();
    type('L'.repeat(600));
    enter();
    await settle();
    expect(texts()).toContain('L'.repeat(600));
    expect(input().value).toBe('');

    const over = 'M'.repeat(2001);
    type(over);
    expect(document.querySelector('[data-testid=todo-too-long]')!.textContent!.trim()).toBe('A todo holds at most 2,000 characters; this one has 2,001.');
    expect(input().getAttribute('aria-invalid')).toBe('true');
    expect(document.querySelector<HTMLButtonElement>('[data-testid=todo-add]')!.disabled).toBe(true);
    const before = texts().length;
    input().form!.dispatchEvent(new Event('submit', { cancelable: true }));
    await settle();
    expect(texts()).toHaveLength(before);
    expect(input().value).toBe(over);

    type('M'.repeat(2000));
    expect(document.querySelector('[data-testid=todo-too-long]')).toBeNull();
  } finally {
    await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = ''; window.localStorage.clear();
  }
});

test('a todo awaiting you has a Confirm button apart from removal, which waits in its menu and can be undone', async () => {
  const { contextMenu } = await import('../lib/context-menu.svelte');
  const { undo } = await import('../lib/undo.svelte');
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const component = mount(TasksSurface, { target: document.body, props: { store } });
  const projectId = () => store.openThread!.projectId!;
  const rowOf = (text: string) => [...document.querySelectorAll<HTMLElement>('[data-testid=todo-row]')].find(row => row.textContent?.includes(text));
  try {
    await settle();
    await store.addTodo('t-trace', 'Ship the strip');
    await settle();
    const todo = store.todos[projectId()]!.find(item => item.text === 'Ship the strip')!;
    await store.updateTodo('t-trace', todo.id, { status: 'claimed' });
    await settle();
    const row = rowOf('Ship the strip')!;
    // No cross on the row: the only way to remove is the row's menu.
    expect(row.querySelector('[data-testid=todo-remove]')).toBeNull();
    // The confirmation is a named button, and the way back to open stays beside it.
    const confirm = row.querySelector<HTMLButtonElement>('[data-testid=todo-done]')!;
    expect(confirm.textContent?.trim()).toBe('Confirm');
    expect(row.querySelector('[data-testid=todo-open]')).not.toBeNull();
    // A refused removal must not offer to create a duplicate.
    const refused = vi.spyOn(client, 'call').mockRejectedValueOnce(new Error('Offline'));
    row.querySelector<HTMLButtonElement>('[data-testid=todo-menu]')!.click();
    contextMenu.current!.onpick('remove');
    contextMenu.close();
    await settle();
    expect(refused).toHaveBeenCalledWith('todos.remove', { threadId: 't-trace', todoId: todo.id });
    refused.mockRestore();
    expect(rowOf('Ship the strip')).not.toBeUndefined();
    expect(undo.current).toBeNull();
    // The menu removes, and the undo offer brings the todo back with its state.
    row.querySelector<HTMLButtonElement>('[data-testid=todo-menu]')!.click();
    expect(contextMenu.current?.items.map(item => item.id)).toContain('remove');
    expect(contextMenu.current?.items.find(item => item.id === 'remove')?.danger).toBe(true);
    contextMenu.current!.onpick('remove');
    contextMenu.close();
    await settle();
    expect(rowOf('Ship the strip')).toBeUndefined();
    expect(undo.current?.message).toContain('Ship the strip');
    await undo.take();
    await settle();
    const back = store.todos[projectId()]!.find(item => item.text === 'Ship the strip');
    expect(back?.status).toBe('claimed');
    expect(rowOf('Ship the strip')).not.toBeUndefined();
    // A right click opens the same menu.
    rowOf('Ship the strip')!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    expect(contextMenu.current?.items.map(item => item.id)).toContain('remove');
    contextMenu.close();
    // Confirmed, it is done.
    rowOf('Ship the strip')!.querySelector<HTMLButtonElement>('[data-testid=todo-done]')!.click();
    await settle();
    expect(store.todos[projectId()]!.find(item => item.text === 'Ship the strip')?.status).toBe('done');
  } finally {
    undo.dismiss();
    await unmount(component);
    store.detach(); client.close(); document.body.innerHTML = ''; window.localStorage.clear();
  }
});

test('confirming, reopening, removing and undoing a shared todo stay on its board', async () => {
  const { sharedFlow } = await import('../test/shared-flow');
  const { contextMenu } = await import('../lib/context-menu.svelte');
  const { undo } = await import('../lib/undo.svelte');
  const pair = await sharedFlow();
  const { a, local, localScope } = pair;
  const store = new Store();
  store.attach(a);
  await store.connect();
  await store.open(local.id);
  await a.call('sharedProjects.configure', { sharedProjectId: localScope.sharedProjectId, board: true });
  await pair.b.call('sharedProjects.configure', { sharedProjectId: pair.bs.sharedProjectId, board: true });
  const localCard = await store.addTodo(local.id, 'Local only');
  const cardId = localCard!.id;
  await a.call('sharedBoard.apply', { ...localScope, command: { kind: 'add', cardId, text: 'Shared only', requestId: 'add-card' } });
  await a.call('todos.update', { ...localScope, todoId: cardId, status: 'claimed' });
  const component = mount(TasksSurface, { target: document.body, props: { store } });
  const row = () => [...document.querySelectorAll<HTMLElement>('[data-testid=todo-row]')].find(item => item.textContent?.includes('Shared only'));
  const cards = () => a.call('todos.list', { threadId: local.id });
  const sharedCard = async () => (await cards()).find(card => card.shared?.sharedProjectId === localScope.sharedProjectId && card.text === 'Shared only');
  try {
    await settle();
    row()!.querySelector<HTMLButtonElement>('[data-testid=todo-done]')!.click();
    await settle();
    expect((await sharedCard())?.status).toBe('done');
    row()!.querySelector<HTMLButtonElement>('[data-testid=todo-open]')!.click();
    await settle();
    expect((await sharedCard())?.status).toBe('open');
    await a.call('todos.update', { ...localScope, todoId: cardId, status: 'claimed' });
    await settle();
    row()!.querySelector<HTMLButtonElement>('[data-testid=todo-menu]')!.click();
    contextMenu.current!.onpick('remove');
    contextMenu.close();
    await settle();
    expect(await sharedCard()).toBeUndefined();
    expect(undo.current?.message).toContain('Shared only');
    await undo.take(error => { throw error; });
    await settle();
    expect((await sharedCard())?.status).toBe('claimed');
    const localCards = (await cards()).filter(card => !card.shared);
    expect(localCards.find(card => card.id === cardId)).toMatchObject({ text: 'Local only', status: 'open' });
    expect(localCards.some(card => card.text === 'Shared only')).toBe(false);
  } finally {
    undo.dismiss(); contextMenu.close();
    await unmount(component);
    store.detach(); pair.close(); document.body.innerHTML = ''; window.localStorage.clear();
  }
});
