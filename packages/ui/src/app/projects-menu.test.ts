import { expect, vi } from 'vitest';
import { confirm } from '../lib/confirm.svelte';
import { store } from '../lib/store.svelte';
import { projectMenu, renameProject } from '../lib/project-menu';
import { actionNotice } from '../lib/action-notice.svelte';
import { projectName } from '../lib/format';
import { press, query, test, type, waitFor, mountOnFake, showMobileThreads } from '../test/app';
import { flushSync } from 'svelte';
import { type RpcMethodName } from '@boite/contracts';
import { strings } from '../lib/strings';

vi.mock('@tauri-apps/plugin-opener', () => import('../test/opener'));

test('renaming a project selects its current name, rejects blanks, saves with Enter and cancels with Escape', async ({ app: _app }) => {
  const project = store.projects.find(p => p.id === 'p-boite')!;
  const path = project.path;
  async function rename() {
    query('[data-project-id="p-boite"][data-testid=project-row]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 40, clientY: 30 }));
    await waitFor(() => document.querySelector('[data-testid=context-menu] [data-value=rename]') !== null);
    query<HTMLButtonElement>('[data-testid=context-menu] [data-value=rename]').click();
    await waitFor(() => document.activeElement?.getAttribute('data-testid') === 'confirm-name');
    return query<HTMLInputElement>('[data-testid=confirm-name]');
  }
  const input = await rename();
  expect(input.value).toBe(project.name);
  expect([input.selectionStart, input.selectionEnd]).toEqual([0, project.name.length]);
  await type(input, '  ');
  expect(query<HTMLButtonElement>('[data-testid=confirm-ok]').disabled).toBe(true);
  await type(input, '  My project  ');
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  await waitFor(() => store.projects.find(p => p.id === project.id)?.name === 'My project');
  expect(store.projects.find(p => p.id === project.id)?.path).toBe(path);
  await waitFor(() => document.querySelector('[data-testid=confirm-dialog]') === null);
  expect(query('[data-project-id="p-boite"][data-testid=project-row]').textContent).toContain('My project');
  // A long name is cut on the row: its tooltip carries it whole, over the folder.
  expect(query('[data-project-id="p-boite"][data-testid=project-row] .name').getAttribute('title')).toBe(`My project\n${path}`);
  const again = await rename();
  await type(again, 'Discard this');
  again.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await waitFor(() => document.querySelector('[data-testid=confirm-dialog]') === null);
  expect(store.projects.find(p => p.id === project.id)?.name).toBe('My project');
});

test('project menus keep Mark done separate from Archive, which can stop pending work', async ({ app: _app }) => {
  await waitFor(() => document.querySelectorAll('[data-testid=thread-row]').length === 4);

  const row = query<HTMLButtonElement>('[data-thread-id="t-bench"]');
  row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 40, clientY: 60 }));
  await waitFor(() => document.querySelector('[data-testid=context-menu]') !== null);
  const labelOf = (el: Element) => el.textContent?.trim().replace(/\s+/g, ' ');
  const labels = Array.from(document.querySelectorAll('[data-testid=context-menu] [data-row]'), labelOf);
  // Open, Open in a new tab and Add to message come first, then title, pin and ID actions, then Hide until later beside Done and Archive. t-bench is still working, so Mark done is disabled and says why.
  expect(labels).toEqual(['Open', 'Open in a new tab', 'Add to message', 'Rename', 'Regenerate title', 'Pin', 'Copy conversation ID', 'Hide until later', 'Mark done Still working', 'Archive', 'Move to a project', 'Delete']);
  expect(query('[data-testid=context-menu] [data-value=more]').getAttribute('aria-haspopup')).toBe('menu');
  const groups = () => Array.from(query('[data-testid=context-menu]').querySelectorAll('[data-row], [role=separator]'))
    .map(el => el.getAttribute('role') === 'separator' ? '|' : labelOf(el)).join(',');
  expect(groups()).toBe('Open,Open in a new tab,Add to message,|,Rename,Regenerate title,Pin,Copy conversation ID,|,Hide until later,Mark done Still working,Archive,|,Move to a project,|,Delete');
  // The group opens its list beside its row, no panel in it (the panel selector has them), and ArrowLeft closes it.
  query<HTMLButtonElement>('[data-testid=context-menu] [data-value=more]').click();
  await waitFor(() => document.querySelector('[data-testid=menu-cascade] [data-value=copy]') !== null);
  const submenu = () => Array.from(query('[data-testid=menu-cascade]').querySelectorAll('[data-row], [role=separator]'))
    .map(el => el.getAttribute('role') === 'separator' ? '|' : labelOf(el)).join(',');
  expect(submenu()).toBe('Move to project,Copy path');
  expect(groups()).toBe('Open,Open in a new tab,Add to message,|,Rename,Regenerate title,Pin,Copy conversation ID,|,Hide until later,Mark done Still working,Archive,|,Move to a project,|,Delete');
  expect(query('[data-testid=menu-cascade] [data-value=copy]').getAttribute('title')).toBe('C:\\src\\boite');
  // t-bench waits on a permission: its turn still runs, and a move would wait for it to end.
  expect(query<HTMLButtonElement>('[data-testid=menu-cascade] [data-value=move]').disabled).toBe(false);
  press('ArrowLeft');
  await waitFor(() => document.querySelector('[data-testid=menu-cascade]') === null);
  expect(query<HTMLButtonElement>('[data-testid=context-menu] [data-value=done]').disabled).toBe(true);
  expect(query<HTMLButtonElement>('[data-testid=context-menu] [data-value=archive]').disabled).toBe(false);
  query<HTMLButtonElement>('[data-testid=context-menu] [data-value=archive]').click();
  await waitFor(() => document.querySelector('[data-testid=context-menu]') === null);
  await waitFor(() => document.querySelector('[data-thread-id="t-bench"]') === null);
  expect(store.pendingPermissions.some(p => p.threadId === 't-bench')).toBe(false);
  expect(document.querySelector('[data-testid=confirm-dialog]')).toBeNull();
  // The undo toast follows the row's collapse (row-collapse.ts), not the archive call.
  await waitFor(() => document.querySelector('[data-testid=undo-action]') !== null);
  query<HTMLButtonElement>('[data-testid=undo-action]').click();
  await waitFor(() => document.querySelector('[data-thread-id="t-bench"]') !== null);
  query<HTMLButtonElement>('[data-thread-id="t-bench"]').click();
  await waitFor(() => store.openThread?.id === 't-bench');
  query('[data-testid=thread-title]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 40, clientY: 60 }));
  await waitFor(() => document.querySelector('[data-testid=context-menu]') !== null);
  expect(query<HTMLButtonElement>('[data-testid=context-menu] [data-value=archive]').disabled).toBe(false);

  query<HTMLButtonElement>('[data-testid=context-menu] [data-value=archive]').click();
  await waitFor(() => document.querySelector('[data-testid=context-menu]') === null);
  // Restoring stopped work also keeps the header's direct archive action.
  await waitFor(() => document.querySelectorAll('[data-testid=thread-row]').length === 3);
  expect(document.querySelector('[data-thread-id="t-bench"]')).toBeNull();
  expect(document.querySelector('[data-testid=confirm-dialog]')).toBeNull();
});

test('removing a project asks first, and Cancel keeps it', async ({ app: _app }) => {
  const head = query('[data-project-id="p-notes"][data-testid=project-row]');
  head.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 40, clientY: 30 }));
  await waitFor(() => document.querySelector('[data-testid=context-menu]') !== null);
  await waitFor(() => document.querySelector('[data-testid=context-menu] [data-value=manage]') !== null);
  query<HTMLButtonElement>('[data-testid=context-menu] [data-value=manage]').click();
  await waitFor(() => document.querySelector('[data-testid=menu-cascade] [data-value=remove]') !== null);
  // The second level opens beside its row: no way back, and no rule before its first row.
  const submenu = query('[data-testid=menu-cascade]');
  expect(submenu.querySelector('[data-value=back]')).toBeNull();
  expect(submenu.querySelector('[data-row]')?.previousElementSibling).toBeNull();
  query<HTMLButtonElement>('[data-testid=menu-cascade] [data-value=remove]').click();
  await waitFor(() => document.querySelector('[data-testid=confirm-dialog]') !== null);
  expect(document.querySelector('[data-testid=confirm-dialog]')?.textContent).toContain('notes');

  query<HTMLButtonElement>('[data-testid=confirm-cancel]').click();
  await waitFor(() => document.querySelector('[data-testid=confirm-dialog]') === null);
  expect(store.projects.length).toBe(2);
});

test('Drafts cannot leave Boite: its menu offers no Remove and the fake core refuses it', async ({ app: _app }) => {
  const project = await store.client!.call('projects.drafts', {});
  projectMenu(new MouseEvent('contextmenu', { clientX: 40, clientY: 30 }), store, project);
  await waitFor(() => document.querySelector('[data-testid=context-menu] [data-value=manage]') !== null);
  query<HTMLButtonElement>('[data-testid=context-menu] [data-value=manage]').click();
  await waitFor(() => document.querySelector('[data-testid=menu-cascade] [data-value=secrets]') !== null);
  expect(document.querySelector('[data-testid=menu-cascade] [data-value=remove]')).toBeNull();
  await expect(store.client!.call('projects.remove', { projectId: project.id })).rejects.toThrow('the drafts project cannot be removed');
});

test('a project rename belongs to its own machine and a prompt cannot follow a replaced client', async ({ app: _app, ready }) => {
  const remote = await ready({ delayMs: 0 });
  const project = remote.store.projects.find(p => p.id === 'p-boite')!;
  const localName = store.projects.find(p => p.id === project.id)!.name;
  async function prompt() {
    projectMenu(new MouseEvent('click', { clientX: 30, clientY: 50 }), remote.store, project);
    await waitFor(() => document.querySelector('[data-testid=context-menu] [data-value=rename]') !== null);
    query<HTMLButtonElement>('[data-testid=context-menu] [data-value=rename]').click();
    await waitFor(() => document.activeElement?.getAttribute('data-testid') === 'confirm-name');
  }
  await prompt();
  await type(query<HTMLInputElement>('[data-testid=confirm-name]'), 'Remote project');
  query<HTMLButtonElement>('[data-testid=confirm-ok]').click();
  await waitFor(() => remote.store.projects.find(p => p.id === project.id)?.name === 'Remote project');
  expect(store.projects.find(p => p.id === project.id)?.name).toBe(localName);
  await waitFor(() => document.querySelector('[data-testid=confirm-dialog]') === null);
  await prompt();
  remote.store.detach();
  remote.store.attach(remote.client);
  await remote.store.connect();
  const asked = vi.spyOn(remote.client, 'call');
  await type(query<HTMLInputElement>('[data-testid=confirm-name]'), 'Wrong client');
  query<HTMLButtonElement>('[data-testid=confirm-ok]').click();
  await waitFor(() => confirm.current === null);
  expect(asked.mock.calls.some(([method]) => method === 'projects.rename')).toBe(false);
  expect(remote.store.projects.find(p => p.id === project.id)?.name).toBe('Remote project');
});

test('the project filter cuts a long name on one line and shows each folder as the picker does', async ({ app: _app }) => {
  const { workspace } = await import('../lib/workspace.svelte');
  const { shortPath } = await import('../lib/format');
  const project = store.projects.find(p => p.id === 'p-boite')!;
  await store.renameProject(project.id, 'ProjetAvecUnNomSansAucunEspace'.repeat(4));
  workspace.view = 'recent';
  await waitFor(() => document.querySelector('[data-testid=grouping-options]') !== null);
  query<HTMLButtonElement>('[data-testid=grouping-options]').click();
  await waitFor(() => document.querySelector('[data-testid=project-filter]') !== null);
  query<HTMLButtonElement>('[data-testid=project-filter]').click();
  const rowOf = () => [...document.querySelectorAll<HTMLElement>('[data-testid=project-filter-menu] .item')].find(item => item.textContent?.includes('ProjetAvec'));
  await waitFor(() => rowOf() !== undefined);
  const item = rowOf()!;
  expect(item.classList.contains('clip')).toBe(true);
  expect(item.title).toBe(project.path);
  expect(item.querySelector('.hint')?.textContent).toBe(shortPath(project.path));
  workspace.view = 'projects';
});

test('a right click on an empty card opens its project menu, as on its name', async ({ app: _app }) => {
  const { contextMenu } = await import('../lib/context-menu.svelte');
  const project = (await store.addProject('C:/Dev/Empty', { navigate: false }))!;
  // A card without a thread sits in the No threads fold unless it is open: starting a draft there keeps it a card.
  const { workspace } = await import('../lib/workspace.svelte');
  await workspace.select(store, undefined, project.id);
  const line = () => document.querySelector<HTMLElement>(`[data-testid=sidebar] section[data-project-id="${project.id}"] .none`);
  await waitFor(() => line() !== null);
  line()!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 40 }));
  expect(contextMenu.current?.items.some(item => 'id' in item && item.id === 'rename')).toBe(true);
  contextMenu.close();
});

test('Copy path says in a toast that the path is on the clipboard', async ({ app: _app }) => {
  const writeText = vi.fn(async () => {});
  Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
  try {
    const project = store.projects.find(p => p.id === 'p-boite')!;
    projectMenu(new MouseEvent('contextmenu', { clientX: 40, clientY: 30 }), store, project);
    await waitFor(() => document.querySelector('[data-testid=context-menu] [data-value=copy]') !== null);
    query<HTMLButtonElement>('[data-testid=context-menu] [data-value=copy]').click();
    await waitFor(() => document.querySelector('[data-testid=action-toast]') !== null);
    expect(writeText).toHaveBeenCalledWith(project.path);
    expect(query('[data-testid=action-toast]').textContent).toContain('Path copied');
    expect(query('[data-testid=action-toast]').textContent).toContain(project.path);
    // It only tells: no button to run.
    expect(document.querySelector('[data-testid=action-toast-run]')).toBeNull();
  } finally {
    actionNotice.dismiss();
    delete (navigator as { clipboard?: unknown }).clipboard;
  }
});

test('Keys for agents from Manage project says the keys are every project\'s and leads back', async ({ app: _app }) => {
  const project = store.projects.find(p => p.id === 'p-boite')!;
  projectMenu(new MouseEvent('contextmenu', { clientX: 40, clientY: 30 }), store, project);
  await waitFor(() => document.querySelector('[data-testid=context-menu] [data-value=manage]') !== null);
  query<HTMLButtonElement>('[data-testid=context-menu] [data-value=manage]').click();
  await waitFor(() => document.querySelector('[data-testid=menu-cascade] [data-value=secrets]') !== null);
  query<HTMLButtonElement>('[data-testid=menu-cascade] [data-value=secrets]').click();
  await waitFor(() => document.querySelector('[data-testid=secrets-from]') !== null);
  expect(query('[data-testid=secrets-from]').textContent).toContain(`shared by every project, ${projectName(project)} included`);
  query<HTMLButtonElement>('[data-testid=secrets-from-back]').click();
  await waitFor(() => store.page !== 'settings');
});

test('F2 on a project card renames that project, as its menu does; Drafts keeps its name', async ({ app: _app }) => {
  const row = query<HTMLButtonElement>('[data-project-id="p-boite"][data-testid=project-row]');
  row.focus();
  row.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true, cancelable: true }));
  await waitFor(() => document.activeElement?.getAttribute('data-testid') === 'confirm-name');
  const input = query<HTMLInputElement>('[data-testid=confirm-name]');
  await type(input, 'Renamed by F2');
  query<HTMLButtonElement>('[data-testid=confirm-ok]').click();
  await waitFor(() => store.projects.find(p => p.id === 'p-boite')?.name === 'Renamed by F2');
  await waitFor(() => document.querySelector('[data-testid=confirm-dialog]') === null);
  const drafts = await store.client!.call('projects.drafts', {});
  await renameProject(store, drafts);
  expect(confirm.current).toBeNull();
});

/** Add a project is the display menu's last row: open the menu, then press it. */
async function openAddProject(): Promise<void> {
  query<HTMLButtonElement>('[data-testid=grouping-options]').click();
  await waitFor(() => document.querySelector('[data-testid=add-project]') !== null);
  query<HTMLButtonElement>('[data-testid=add-project]').click();
}

test('browser Add project opens a path form and starts a draft in the added folder', async ({ app: _app }) => {
  const before = store.projects.length;
  store.sidebarOpen = true;
  await openAddProject();
  // The form is loaded on demand: the first test of a file pays that import.
  await waitFor(() => document.querySelector('[data-testid=add-project-form]') !== null);
  expect(store.page).toBe('chat');
  await type(query<HTMLInputElement>('[data-testid=project-path]'), 'D:\\work\\another-project');
  query<HTMLButtonElement>('[data-testid=project-add]').click();
  await waitFor(() => store.projects.length === before + 1);
  const added = store.projects.find((p) => p.path === 'D:\\work\\another-project')!;
  expect(store.draft?.projectId).toBe(added.id);
  expect(store.sidebarOpen).toBe(false);
  await waitFor(() => document.querySelector('[data-testid=add-project-form]') === null);
});

test('browser Add project keeps refused paths and Escape returns to its button', async ({ app: _app }) => {
  await openAddProject();
  await waitFor(() => document.querySelector('[data-testid=project-path]') !== null);
  const field = query<HTMLInputElement>('[data-testid=project-path]');
  await waitFor(() => document.activeElement === field);
  const client = store.client!;
  const call = client.call.bind(client);
  const spy = vi.spyOn(client, 'call').mockImplementation((method, params) => {
    if (method === 'projects.add') return Promise.reject(new Error('folder not found'));
    return call<RpcMethodName>(method, params);
  });
  try {
    await type(field, 'D:\\missing-project');
    query<HTMLButtonElement>('[data-testid=project-add]').click();
    await waitFor(() => document.querySelector('[data-testid=project-picker] [role=alert]')?.textContent === 'folder not found');
    // Said once, in the form: no toast repeats it.
    expect(store.error).toBeNull();
    expect(field.value).toBe('D:\\missing-project');
    field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await waitFor(() => document.querySelector('[data-testid=add-project-form]') === null);
    // Its button went with the display menu, so focus lands on the menu's button.
    expect(document.activeElement).toBe(query('[data-testid=grouping-options]'));
    expect(store.page).toBe('chat');
  } finally {
    spy.mockRestore();
  }
});

test('a paired device adds a project through the same form, and its core checks the folder', async () => {
  await mountOnFake('/?fake=1&principal=session');
  expect([store.owner, store.addsProjects]).toEqual([false, true]);
  const before = store.projects.length;
  store.sidebarOpen = true;
  await openAddProject();
  await waitFor(() => document.querySelector('[data-testid=add-project-form]') !== null);
  const field = query<HTMLInputElement>('[data-testid=project-path]');
  // Boite's own data folder is never a device's project: the core says why, and the path stays.
  await type(field, 'C:\\Users\\you\\AppData\\Local\\boite2\\logs');
  query<HTMLButtonElement>('[data-testid=project-add]').click();
  const alert = () => document.querySelector('[data-testid=project-picker] [role=alert]')?.textContent;
  await waitFor(() => alert() === strings.connection.folderRefused['device-kept']);
  expect(field.value).toBe('C:\\Users\\you\\AppData\\Local\\boite2\\logs');
  expect(store.projects).toHaveLength(before);
  // Nor the home folder, which holds every login of the machine.
  await type(field, 'D:\\work');
  await waitFor(() => alert() === undefined);
  await type(field, 'C:\\Users\\you');
  query<HTMLButtonElement>('[data-testid=project-add]').click();
  await waitFor(() => alert() === strings.connection.folderRefused['device-kept']);
  expect(store.projects).toHaveLength(before);

  await type(field, 'D:\\work\\from-the-phone');
  query<HTMLButtonElement>('[data-testid=project-add]').click();
  await waitFor(() => store.projects.length === before + 1);
  const added = store.projects.find((p) => p.path === 'D:\\work\\from-the-phone')!;
  expect(store.draft?.projectId).toBe(added.id);
  await waitFor(() => document.querySelector('[data-testid=add-project-form]') === null);
});

test('the phone list header holds the search and the new thread, its display options add a project, and nothing there manages one', async ({ viewport }) => {
  viewport.resize(true);
  await mountOnFake();
  store.startDraft('p-boite');
  await showMobileThreads();
  expect(document.querySelector('[data-testid=mobile-header] [data-testid=mobile-new]')).not.toBeNull();
  expect(document.querySelector('[data-testid=mobile-tabs] [data-testid=mobile-new]')).toBeNull();
  expect(document.querySelector('[data-testid=mobile-project-actions]')).toBeNull();
  // Adding a project is the display options' last row, beside the search the magnifier opens.
  query<HTMLButtonElement>('[data-testid=mobile-search-open]').click();
  await waitFor(() => document.querySelector('[data-testid=mobile-grouping-options]') !== null);
  query<HTMLButtonElement>('[data-testid=mobile-grouping-options]').click();
  await waitFor(() => document.querySelector('[data-testid=add-project]') !== null);
  query<HTMLButtonElement>('[data-testid=add-project]').click();
  await waitFor(() => store.projectPickerOpen);
});

test('a project menu cannot archive an already archived project or offer a misleading undo', async ({ app: _app }) => {
  const row = query('[data-testid=project-row]');
  const project = store.projects.find(p => p.id === row.getAttribute('data-project-id'))!;
  const archive = vi.spyOn(store, 'archiveProject');
  // The menu opens on the row; once archived the row leaves the list, and the menu is asked for the archived project itself.
  const openManagement = async () => {
    const current = store.projects.find(p => p.id === project.id)!;
    if (current.archived) projectMenu(new MouseEvent('contextmenu', { clientX: 10, clientY: 10 }), store, current);
    else query(`[data-testid=project-row][data-project-id="${project.id}"]`).dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    await waitFor(() => document.querySelector('[data-value=manage]') !== null);
    query<HTMLButtonElement>('[data-value=manage]').click();
    await waitFor(() => document.querySelector('[data-value=archive-project]') !== null);
  };
  try {
    await openManagement();
    // Another client can archive the project while this menu stays open.
    store.projects = store.projects.map(p => p.id === project.id ? { ...p, archived: true } : p);
    flushSync();
    query<HTMLButtonElement>('[data-value=archive-project]').click();
    await waitFor(() => document.querySelector('[data-testid=context-menu]') === null);
    expect(archive).not.toHaveBeenCalled();
    expect(document.querySelector('[data-testid=undo-toast]')).toBeNull();
    await openManagement();
    expect(query<HTMLButtonElement>('[data-value=archive-project]').disabled).toBe(true);
  } finally {
    archive.mockRestore();
  }
});
