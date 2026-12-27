import { afterEach, expect, test, vi } from 'vitest';
import { mount, unmount } from 'svelte';
import type { ThreadSummary } from '@boite/contracts';
import App from './App.svelte';
import { store } from './lib/store.svelte';
import { workspace } from './lib/workspace.svelte';
import { writeExperiments } from './lib/experiments';
import { closeTour } from './lib/onboarding.svelte';
import { work } from './lib/work-prefs.svelte';
import { projectView } from './lib/project-view.svelte';
import { projectThreadView } from './lib/project-threads.svelte';
import { categorize, categoryFolds, moveCategory } from './lib/project-categories.svelte';
import type { Store } from './lib/store.svelte';

/*
 * The project-categories experiment over the in-memory fake: in the custom
 * order, the categories the user names replace Working, Inactive and No
 * conversations; the recent order and the experiment switched off keep them.
 */

const { openUrl } = vi.hoisted(() => ({ openUrl: vi.fn(async (_url: string) => {}) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl }));

let running: Record<string, unknown> | null = null;

afterEach(() => {
  vi.restoreAllMocks();
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  writeExperiments([]);
  window.localStorage.clear();
  work.load();
  workspace.view = 'projects';
  projectView.order = 'recent';
  projectView.keys = [];
  projectThreadView.resetFolds();
  categoryFolds.folded = [];
});

async function waitFor(check: () => boolean, attempts = 2000): Promise<void> {
  for (let attempt = 0; attempt < attempts; attempt++) {
    if (check()) return;
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  throw new Error(`gave up waiting, body was:\n${document.body.textContent ?? ''}`);
}

async function mountOnFake(): Promise<void> {
  window.history.replaceState(null, '', '/?fake=1&open=recent');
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
  workspace.view = 'projects';
  await waitFor(() => document.querySelectorAll('section[data-testid=project]').length === 2);
}

function setThread(id: string, change: Partial<ThreadSummary>): void {
  store.threads = store.threads.map((t) => (t.id === id ? { ...t, ...change } : t));
}
async function newProject(name: string) {
  return store.client!.call('projects.add', { path: `/workspace/${name}`, name });
}
async function newThread(projectId: string, title: string): Promise<ThreadSummary> {
  const created = await store.client!.call('threads.create', { projectId, providerId: 'echo', accountId: 'a-echo', title });
  await waitFor(() => store.threads.some((t) => t.id === created.id));
  return created;
}
const categories = () => [...document.querySelectorAll<HTMLElement>('[data-testid=category-projects]')].map((s) => s.dataset['categoryName']);
const inCategory = (name: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid=category-projects][data-category-name="${name}"] section[data-testid=project]`)].map((s) => s.dataset['projectId']);
const looseCards = () => [...document.querySelectorAll<HTMLElement>('[data-testid=sidebar] section[data-testid=project]')]
  .filter((s) => !s.closest('[data-testid=category-projects]')).map((s) => s.dataset['projectId']);
const toggle = (name: string) => document.querySelector<HTMLButtonElement>(`[data-testid=category-projects][data-category-name="${name}"] [data-testid=category-projects-toggle]`)!;

async function pick(selector: string): Promise<void> {
  // A submenu opens beside the menu, in its own popover.
  await waitFor(() => document.querySelector(`[role=menu] ${selector}`) !== null);
  document.querySelector<HTMLElement>(`[role=menu] ${selector}`)!.click();
}

test('in the custom order, categories replace the automatic sections; a folded one shows its count of projects apart from what its threads need', async () => {
  await mountOnFake();
  writeExperiments(['project-categories']);
  // A project with no conversation, and one at rest: the automatic folds would take them.
  const empty = await newProject('orchard');
  const resting = await newProject('harbor');
  const quiet = await newThread(resting.id, 'Nothing to do');
  setThread(quiet.id, { status: 'idle', unread: false });
  const focus = (await store.addProjectCategory('Focus'))!;
  const later = (await store.addProjectCategory('Later'))!;
  await store.setProjectCategory('p-boite', focus.id);
  await store.setProjectCategory(resting.id, later.id);
  await store.setProjectCategory(empty.id, later.id);

  // Recent order: the experiment changes nothing, Inactive and No conversations stay.
  await waitFor(() => document.querySelector('[data-testid=paused-projects]') !== null);
  expect(categories()).toEqual([]);
  expect(document.querySelector('[data-testid=project-shelf]')).not.toBeNull();

  // Custom order: each category in its order, then the loose projects in a No category fold; no automatic section.
  projectView.order = 'manual';
  await waitFor(() => categories().length === 2);
  expect(categories()).toEqual(['Focus', 'Later']);
  expect(document.querySelector('[data-testid=paused-projects]')).toBeNull();
  expect(document.querySelector('[data-testid=working-projects]')).toBeNull();
  expect(document.querySelector('[data-testid=project-shelf]')).toBeNull();
  expect(looseCards()).toEqual(['p-notes']);
  const loose = document.querySelector<HTMLElement>('[data-testid=loose-projects]')!;
  expect(loose.querySelector('[data-testid=category-projects-toggle]')?.textContent).toContain('No category');
  const lastCategory = [...document.querySelectorAll('[data-testid=category-projects]')].at(-1)!;
  expect(lastCategory.compareDocumentPosition(loose) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(inCategory('Focus')).toEqual(['p-boite']);
  expect(inCategory('Later')!.sort()).toEqual([empty.id, resting.id].sort());

  // Folded, a category hides its cards and says how many it holds; what waits there is a count of its own, in words,
  // never a mark beside the number of projects, which read as that many threads at work.
  setThread(quiet.id, { status: 'waiting' });
  toggle('Later').click();
  await waitFor(() => toggle('Later').getAttribute('aria-expanded') === 'false');
  expect(toggle('Later').querySelector('.fold-count')?.textContent).toBe('2');
  const counts = () => toggle('Later').querySelector<HTMLElement>('[data-testid=category-counts]');
  await waitFor(() => counts()?.dataset['state'] === 'waiting');
  expect(counts()?.dataset['count']).toBe('1');
  expect(counts()?.textContent).toBe('Needs you1');
  expect(counts()?.getAttribute('aria-label')).toBe('Later: 1 need you');
  setThread(quiet.id, { status: 'running' });
  await waitFor(() => counts()?.dataset['state'] === 'working');
  expect(counts()?.textContent).toBe('Working1');
  expect(toggle('Later').querySelector('.fold-count')?.textContent).toBe('2');
  setThread(quiet.id, { status: 'idle' });
  await waitFor(() => counts() === null);
  expect(JSON.parse(localStorage.getItem('boite.categoryFolds.v1') ?? '[]')).toEqual(['later']);
  // An open category draws no count: its cards show their own.
  expect(toggle('Focus').querySelector('[data-testid=category-counts]')).toBeNull();

  // Switched off, the custom order is back to its sections.
  writeExperiments([]);
  await waitFor(() => categories().length === 0 && document.querySelector('[data-testid=project-shelf]') !== null);
});

test('the project menu puts a project in a category, makes a new one, and takes it out; the category menu reorders and deletes', async () => {
  await mountOnFake();
  writeExperiments(['project-categories']);
  projectView.order = 'manual';
  const focus = (await store.addProjectCategory('Focus'))!;
  await store.addProjectCategory('Later');
  await waitFor(() => categories().length === 2);
  expect(document.querySelector('[data-testid=category-empty]')).not.toBeNull();

  // Project menu > Category > Focus.
  document.querySelector<HTMLButtonElement>('section[data-project-id=p-notes] [data-testid=project-menu]')!.click();
  await pick('[data-value=category]');
  await pick('[data-value=category-0]');
  await waitFor(() => inCategory('Focus').includes('p-notes'));
  expect(store.projects.find((p) => p.id === 'p-notes')?.category).toBe(focus.id);

  // Project menu > Category > New category, named in the dialog.
  document.querySelector<HTMLButtonElement>('section[data-project-id=p-boite] [data-testid=project-menu]')!.click();
  await pick('[data-value=category]');
  await pick('[data-value=category-new]');
  await waitFor(() => document.querySelector('[data-testid=confirm-name]') !== null);
  const input = document.querySelector<HTMLInputElement>('[data-testid=confirm-name]')!;
  input.value = 'Side quests';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => !document.querySelector<HTMLButtonElement>('[data-testid=confirm-ok]')!.disabled);
  document.querySelector<HTMLButtonElement>('[data-testid=confirm-ok]')!.click();
  await waitFor(() => inCategory('Side quests').includes('p-boite'));
  expect(categories()).toEqual(['Focus', 'Later', 'Side quests']);

  // Category menu > Move up, without a mouse drag.
  document.querySelector<HTMLButtonElement>('[data-category-name="Side quests"] [data-testid=category-menu]')!.click();
  await pick('[data-value=up]');
  await waitFor(() => categories().join() === 'Focus,Side quests,Later');

  // Project menu > Category > No category: the card goes back under the categories.
  document.querySelector<HTMLButtonElement>('section[data-project-id=p-notes] [data-testid=project-menu]')!.click();
  await pick('[data-value=category]');
  await pick('[data-value=category-none]');
  await waitFor(() => looseCards().includes('p-notes'));

  // Category menu > Delete, confirmed: its project is in none, the category gone.
  document.querySelector<HTMLButtonElement>('[data-category-name="Side quests"] [data-testid=category-menu]')!.click();
  await pick('[data-value=delete]');
  await waitFor(() => document.querySelector('[data-testid=confirm-ok]') !== null);
  document.querySelector<HTMLButtonElement>('[data-testid=confirm-ok]')!.click();
  await waitFor(() => categories().join() === 'Focus,Later');
  expect(looseCards().sort()).toEqual(['p-boite', 'p-notes']);
  expect(store.projects.find((p) => p.id === 'p-boite')?.category).toBeUndefined();
});

// A machine switched off stays `connecting`, its client trying again; `closed` is one the client gave up on.
test.each(['connecting', 'closed'])('an offline machine (%s) keeps its categories in the list, but the ones that answer say their order', async (away) => {
  const machine = (connectionShown: string, ...names: string[]) => {
    const each = { connectionShown, projectCategories: names.map(name => ({ id: name, name })), orderProjectCategories: vi.fn(async (ids: string[]) => { each.projectCategories = ids.map(id => ({ id, name: id })); }) };
    return each;
  };
  const off = machine(away, 'Focus', 'Attic', 'Later'), on = machine('ready', 'Focus', 'Later');
  const stores = [off, on] as unknown as Store[];
  const order = () => categorize([], stores).categories.map(group => group.name);
  expect(order()).toEqual(['Focus', 'Later', 'Attic']);
  await moveCategory(categorize([], stores).categories, 'later', 'focus', false, stores);
  expect(order()).toEqual(['Later', 'Focus', 'Attic']);
  expect(off.orderProjectCategories).not.toHaveBeenCalled();
});
