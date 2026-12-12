import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import type { Project } from '@boite/contracts';
import ProjectShelf from './ProjectShelf.svelte';
import { contextMenu } from '../lib/context-menu.svelte';
import { projectThreadView } from '../lib/project-threads.svelte';
import { undo } from '../lib/undo.svelte';
import { workspace } from '../lib/workspace.svelte';

let running: Record<string, unknown> | null = null;

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  projectThreadView.folds.idle = false;
  projectThreadView.folds.archived = false;
  contextMenu.close();
  vi.restoreAllMocks();
  document.body.innerHTML = '';
});

async function settle() {
  for (let i = 0; i < 4; i++) { await tick(); await Promise.resolve(); }
  flushSync();
}
/** The fold's rows load on their own at its first opening: once loaded here, the fold's own import resolves within a settle. */
async function unfold(toggle = document.querySelector<HTMLButtonElement>('[data-testid=project-shelf-toggle], [data-testid=archived-shelf-toggle]')!) {
  toggle.click();
  await import('./ProjectShelfRows.svelte');
  await settle();
}

const project = (extra: Partial<Project> = {}): Project => ({ id: 'p-1', name: 'boite', path: '/w/boite', createdAt: 0, ...extra });
const iconless = { projectIconUrl: () => null, loadProjectIcon: async () => {} };
const click = (selector: string, within: ParentNode = document) => within.querySelector<HTMLButtonElement>(selector)!.click();

test('the archived fold restores a project alone from its button, or restores it and starts a thread when the row is chosen', async () => {
  const select = vi.spyOn(workspace, 'select').mockResolvedValue();
  const archiveProject = vi.fn(async () => true);
  const onstart = vi.fn();
  const store = { ...iconless, archiveProject };
  running = mount(ProjectShelf, {
    target: document.body,
    props: { kind: 'archived', projects: [{ machine: { id: 'local', label: 'This machine', store } as never, project: project({ archived: true }) }], multi: false, now: 0, onopen: onstart }
  });
  flushSync();
  const toggle = document.querySelector<HTMLButtonElement>('[data-testid=archived-shelf-toggle]')!;
  expect(toggle.querySelector('.label')?.textContent).toBe('Archived projects');
  expect(toggle.querySelector('.fold-count')?.textContent).toBe('1');
  expect(document.querySelector('[data-testid=archived-project-restore]')).toBeNull();
  await unfold(toggle);
  // One machine: no machine icon on the card.
  expect(document.querySelector('[data-testid=archived-project] [data-testid=project-host]')).toBeNull();

  click('[data-testid=archived-project-restore]');
  await settle();
  expect(archiveProject).toHaveBeenCalledWith('p-1', false);
  expect(select).not.toHaveBeenCalled();
  expect(undo.current).toBeNull();

  click('[data-testid=archived-project-open]');
  await settle();
  expect(archiveProject).toHaveBeenCalledTimes(2);
  expect(select).toHaveBeenCalledWith(store, undefined, 'p-1');
  expect(onstart).toHaveBeenCalledOnce();
  // A phone has no tooltip saying the row restores first: the toast says it, and its undo archives the project again.
  expect(undo.current?.message).toBe('Restored boite');
  await undo.take();
  expect(archiveProject).toHaveBeenLastCalledWith('p-1', true);
});

test('archived projects with matching ids list as one, each card with its machine, and restore on the owning machine', async () => {
  const localRestore = vi.fn(async () => true);
  const remoteRestore = vi.fn(async () => true);
  running = mount(ProjectShelf, {
    target: document.body,
    props: {
      kind: 'archived',
      projects: [
        { machine: { id: 'local', label: 'Workstation', store: { ...iconless, archiveProject: localRestore } } as never, project: project({ archived: true }) },
        { machine: { id: 'remote', label: 'Build server', store: { ...iconless, archiveProject: remoteRestore } } as never, project: project({ archived: true }) }
      ],
      multi: true,
      now: 0
    }
  });
  flushSync();
  await unfold();
  const rows = document.querySelectorAll('[data-testid=archived-project]');
  // No header per machine: one list by name, the machine's label settling a tie, its icon on each card.
  expect(document.querySelectorAll('[data-testid=project-shelf-machine]')).toHaveLength(0);
  expect([...rows].map(r => [r.getAttribute('data-machine-id'), r.querySelector('[data-testid=project-host]')?.getAttribute('aria-label')])).toEqual([['remote', 'Build server'], ['local', 'Workstation']]);
  click('[data-testid=archived-project-restore]', rows[0]!);
  await settle();
  expect(remoteRestore).toHaveBeenCalledWith('p-1', false);
  expect(localRestore).not.toHaveBeenCalled();
});

test('an archived row offers only its restore under the pointer; the owner removes it from the menu, after confirming', async () => {
  const { confirm } = await import('../lib/confirm.svelte');
  const removeProject = vi.fn(async () => {});
  const machine = { id: 'local', label: 'Workstation', store: { ...iconless, owner: true, projects: [], archiveProject: vi.fn(), removeProject } };
  running = mount(ProjectShelf, {
    target: document.body,
    props: { kind: 'archived', projects: [{ machine: machine as never, project: project({ archived: true }) }], multi: false, now: 0 }
  });
  flushSync();
  await unfold();

  // The hover shows the row's one quick action and its menu: a delete beside them would land under a pointer reaching for one.
  const row = document.querySelector<HTMLElement>('[data-testid=archived-project]')!;
  expect([...row.querySelectorAll<HTMLElement>('.actions button')].map(b => b.dataset.testid)).toEqual(['archived-project-restore', 'archived-project-menu']);

  const remove = async () => {
    row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    for (const id of ['manage', 'remove']) {
      expect(contextMenu.current?.items.some(item => 'id' in item && item.id === id)).toBe(true);
      contextMenu.current!.onpick(id);
      await settle();
    }
  };
  const refuse = vi.spyOn(confirm, 'ask').mockResolvedValueOnce(false);
  await remove();
  expect(refuse).toHaveBeenCalledWith(expect.objectContaining({ title: 'Remove boite from Boite?', danger: true }));
  expect(removeProject).not.toHaveBeenCalled();

  vi.spyOn(confirm, 'ask').mockResolvedValueOnce(true);
  await remove();
  expect(removeProject).toHaveBeenCalledWith('p-1');
});

test('removing a project that never held a conversation does not warn that its conversations stop', async () => {
  const { confirm } = await import('../lib/confirm.svelte');
  const { strings } = await import('../lib/strings');
  const store = { ...iconless, owner: true, connection: 'ready', projects: [], threadsOf: () => [], archiveProject: vi.fn(), removeProject: vi.fn() };
  const held = project({ archived: true });
  running = mount(ProjectShelf, {
    target: document.body,
    props: { kind: 'archived', projects: [{ machine: { id: 'local', label: 'Workstation', store } as never, project: held }], multi: false, now: 0 }
  });
  flushSync();
  await unfold();
  const ask = vi.spyOn(confirm, 'ask').mockResolvedValue(false);
  const remove = async () => {
    document.querySelector('[data-testid=archived-project]')!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    for (const id of ['manage', 'remove']) { contextMenu.current!.onpick(id); await settle(); }
  };
  await remove();
  expect(ask).toHaveBeenLastCalledWith(expect.objectContaining({ body: strings.sidebar.removeEmptyProjectBody }));

  // One archived conversation is enough for the usual warning.
  held.archivedThreads = 1;
  await remove();
  expect(ask).toHaveBeenLastCalledWith(expect.objectContaining({ body: strings.sidebar.removeProjectBody }));
});

test('an idle project starts a thread on its own machine when chosen, and archives from its row with an undo', async () => {
  const select = vi.spyOn(workspace, 'select').mockResolvedValue();
  const offer = vi.spyOn(undo, 'offer').mockImplementation(() => {});
  const onstart = vi.fn();
  const local = { ...iconless, projects: [project()], archiveProject: vi.fn(async () => true) };
  const remote = { ...iconless, projects: [project()], archiveProject: vi.fn(async () => true) };
  running = mount(ProjectShelf, {
    target: document.body,
    props: {
      projects: [
        { machine: { id: 'local', label: 'Workstation', store: local } as never, project: project() },
        { machine: { id: 'remote', label: 'Build server', store: remote } as never, project: project() }
      ],
      multi: true,
      now: 0,
      onopen: onstart
    }
  });
  flushSync();
  const toggle = document.querySelector<HTMLButtonElement>('[data-testid=project-shelf-toggle]')!;
  expect(toggle.querySelector('.label')?.textContent).toBe('No conversations');
  await unfold(toggle);
  expect(projectThreadView.folds.idle).toBe(true);
  const rows = document.querySelectorAll('[data-testid=idle-project]');
  // An idle row takes a dragged thread like a project section does; an archived one never does.
  expect(rows[0]!.hasAttribute('data-thread-drop')).toBe(true);
  // The row's action is told on its name alone: the pointer that reaches for the archive button reads that button's own title.
  expect(rows[1]!.querySelector('[data-testid=idle-project-open]')!.hasAttribute('title')).toBe(false);
  expect(rows[1]!.querySelector('.name')!.getAttribute('title')).toBe('New conversation in boite · Workstation\n/w/boite');
  expect(rows[1]!.querySelector('[data-testid=idle-project-archive]')!.getAttribute('title')).toBe('Archive project');

  // By name, then machine: Build server's copy first.
  click('[data-testid=idle-project-open]', rows[0]!);
  await settle();
  expect(select).toHaveBeenCalledWith(remote, undefined, 'p-1');
  expect(onstart).toHaveBeenCalledOnce();

  click('[data-testid=idle-project-archive]', rows[1]!);
  await settle();
  expect(local.archiveProject).toHaveBeenCalledWith('p-1', true);
  expect(remote.archiveProject).not.toHaveBeenCalled();
  expect(offer).toHaveBeenCalledWith('Archived boite', expect.any(Function));
});

test('an idle project whose folder is gone opens its menu instead of starting a thread', async () => {
  const select = vi.spyOn(workspace, 'select').mockResolvedValue();
  const open = vi.spyOn(contextMenu, 'open').mockImplementation(() => {});
  running = mount(ProjectShelf, {
    target: document.body,
    props: { projects: [{ machine: { id: 'local', label: 'Workstation', store: { ...iconless, projects: [] } } as never, project: project({ missing: true }) }], multi: false, now: 0 }
  });
  flushSync();
  await unfold();
  click('[data-testid=idle-project-open]');
  await settle();
  expect(open).toHaveBeenCalledOnce();
  expect(select).not.toHaveBeenCalled();
});

test('an idle project has the card menu on its row too, so a phone reaches Rename without a right click', async () => {
  const open = vi.spyOn(contextMenu, 'open').mockImplementation(() => {});
  running = mount(ProjectShelf, {
    target: document.body,
    props: { projects: [{ machine: { id: 'local', label: 'Workstation', store: { ...iconless, projects: [], owner: true } } as never, project: project() }], multi: false, now: 0 }
  });
  flushSync();
  await unfold();
  const dots = document.querySelector<HTMLButtonElement>('[data-testid=idle-project-menu]')!;
  expect(dots.getAttribute('aria-label')).toBe('Project actions: boite');
  dots.click();
  await settle();
  expect(open).toHaveBeenCalledOnce();
  expect((open.mock.calls[0]![1] as { id: string }[]).map(item => item.id)).toContain('rename');
});

test('idle and archived projects sit in two folds, each by name, the archived one closed on its own', async () => {
  const store = { ...iconless, projects: [], owner: true, archiveProject: vi.fn(async () => true) };
  const machine = { id: 'local', label: 'Workstation', store } as never;
  const idle = mount(ProjectShelf, {
    target: document.body,
    props: { projects: [{ machine, project: project({ id: 'p-zeta', name: 'zeta' }) }, { machine, project: project({ id: 'p-alpha', name: 'alpha' }) }], multi: false, now: 0 }
  });
  running = mount(ProjectShelf, {
    target: document.body,
    props: { kind: 'archived', projects: [{ machine, project: project({ id: 'p-old', name: 'aardvark', archived: true }) }], multi: false, now: 0 }
  });
  try {
    flushSync();
    const toggles = [...document.querySelectorAll<HTMLButtonElement>('.fold-header')];
    expect(toggles.map(toggle => [toggle.dataset.testid, toggle.querySelector('.label')?.textContent, toggle.querySelector('.fold-count')?.textContent]))
      .toEqual([['project-shelf-toggle', 'No conversations', '2'], ['archived-shelf-toggle', 'Archived projects', '1']]);
    // The idle fold says what it holds under the pointer: no thread there.
    expect(toggles[0]!.title).toContain('No conversation in these projects');
    await unfold(toggles[0]);
    expect(projectThreadView.folds.archived).toBe(false);
    expect([...document.querySelectorAll<HTMLElement>('[data-testid=project-shelf] li')].map(row => row.dataset.projectName)).toEqual(['alpha', 'zeta']);
    expect(document.querySelector('[data-testid=archived-shelf] li')).toBeNull();
    await unfold(toggles[1]);
    const archived = [...document.querySelectorAll<HTMLElement>('[data-testid=archived-shelf] li')];
    expect(archived.map(row => [row.dataset.projectName, row.dataset.testid])).toEqual([['aardvark', 'archived-project']]);
    // Its menu is a right click or a long press away, and on the dots beside it.
    const open = vi.spyOn(contextMenu, 'open').mockImplementation(() => {});
    archived[0]!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    expect(open).toHaveBeenCalledOnce();
  } finally { unmount(idle, { outro: false }); }
});
