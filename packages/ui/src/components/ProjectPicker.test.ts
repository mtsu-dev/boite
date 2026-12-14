import { afterEach, expect, vi } from 'vitest';
import { test } from '../test/fake-client';
import { flushSync, mount, tick, unmount } from 'svelte';
import { open as nativeOpen } from '@tauri-apps/plugin-dialog';
import ProjectPicker from './ProjectPicker.svelte';
import type { FakeClient, FakeClientOptions } from '../lib/fake-client';
import type { Store } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import { strings } from '../lib/strings';
import { RpcFailure } from '../lib/client';
import { RpcErrorCode } from '@boite/contracts';
import { confirm } from '../lib/confirm.svelte';
import { holdingPaletteKeys, holdPaletteKeys } from '../lib/palette-typeahead';

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }));
let component: Record<string, unknown> | undefined;
afterEach(async () => {
  confirm.answer(false);
  if (component) await unmount(component, { outro: false });
  component = undefined;
  workspace.machines = [];
  delete window.__TAURI_INTERNALS__;
  document.body.innerHTML = ''; localStorage.clear(); vi.restoreAllMocks();
});
function deferred<T = void>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(done => { resolve = done; });
  return { promise, resolve };
}

async function settle() { for (let index = 0; index < 5; index++) { await tick(); await Promise.resolve(); } flushSync(); }
async function draw(createStore: (options?: FakeClientOptions) => { store: Store; client: FakeClient }) {
  const { store: a, client: ca } = createStore(), { store: b, client: cb } = createStore({ delayMs: 0, coreId: 'machine-b' });
  a.machineId = 'machine-a'; b.machineId = 'machine-b'; a.attach(ca); b.attach(cb);
  await Promise.all([a.connect(), b.connect()]);
  await cb.call('projects.add', { path: '/B-collision' });
  workspace.machines = [{ id: 'machine-a', label: 'Machine A', store: a }, { id: 'machine-b', label: 'Machine B', store: b }]; workspace.active = a;
  a.projectPickerOpen = true;
  component = mount(ProjectPicker, { target: document.body, props: { store: a } }); await settle();
  return { a, b, ca, cb };
}

test.for(['machine', 'cancel-reopen'])('a delayed project Add keeps its owning machine and respects %s intent', async (intent, { createStore }) => {
  const { a, b, ca } = await draw(createStore);
  const call = ca.call.bind(ca), started = deferred<void>(), released = deferred<void>();
  const spy = vi.spyOn(ca, 'call').mockImplementation(async (method, params) => {
    const result = await call(method, params);
    if (method === 'projects.add') { started.resolve(); await released.promise; }
    return result;
  });
  const input = document.querySelector<HTMLInputElement>('[data-testid=project-path]')!;
  input.value = '/A-project'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=project-add]')!.click(); await started.promise;
  if (intent === 'machine') {
    document.querySelector<HTMLButtonElement>('[data-testid=project-machine]')!.click(); await settle();
    document.querySelector<HTMLButtonElement>('[data-value=machine-b]')!.click(); await settle();
  } else { document.querySelector<HTMLButtonElement>('[data-testid=project-cancel]')!.click(); await settle(); a.projectPickerOpen = true; await settle(); }
  released.resolve(); await settle();
  expect(workspace.active).toBe(a); expect(a.projectPickerOpen).toBe(true);
  expect(b.projects.find(project => project.id === 'p-101')?.path).toBe('/B-collision');
  expect(b.draft?.projectId).not.toBe('p-101');
  expect(spy.mock.calls.filter(([method]) => method === 'projects.add')).toHaveLength(1);
  expect(a.projects.find(project => project.id === 'p-101')?.path).toBe('/A-project');
});

test('cancel and reopen invalidates a pending native folder picker before project creation', async ({ createStore }) => {
  window.__TAURI_INTERNALS__ = {} as never;
  const { a, ca } = await draw(createStore); a.localCore = true; await settle();
  const released = deferred<string>(); vi.mocked(nativeOpen).mockReturnValue(released.promise);
  const spy = vi.spyOn(ca, 'call');
  document.querySelector<HTMLButtonElement>('[data-testid=pick-project]')!.click(); await vi.waitFor(() => expect(nativeOpen).toHaveBeenCalledOnce());
  document.querySelector<HTMLButtonElement>('[data-testid=project-cancel]')!.click(); await settle(); a.projectPickerOpen = true; await settle();
  released.resolve('/A-native'); await settle();
  expect(a.projectPickerOpen).toBe(true); expect(spy.mock.calls.filter(([method]) => method === 'projects.add')).toHaveLength(0);
});

test('a paired device picks the machine in the same menu and adds there; a machine too old to let it says so', async ({ createStore }) => {
  const { store: a, client: ca } = createStore({ principal: 'session' }), { store: b, client: cb } = createStore({ delayMs: 0, coreId: 'machine-b', principal: 'session' });
  a.machineId = 'machine-a'; b.machineId = 'machine-b'; a.attach(ca); b.attach(cb);
  await Promise.all([a.connect(), b.connect()]);
  // Machine A runs a Boite from before deviceProjects: it would refuse the device.
  a.core = { ...a.core!, features: { ...a.core!.features, deviceProjects: false } };
  expect([a.owner, a.addsProjects, b.owner, b.addsProjects]).toEqual([false, false, false, true]);
  workspace.machines = [{ id: 'machine-a', label: 'Machine A', store: a }, { id: 'machine-b', label: 'Machine B', store: b }]; workspace.active = b;
  b.projectPickerOpen = true;
  component = mount(ProjectPicker, { target: document.body, props: { store: b } }); await settle();
  const add = () => document.querySelector<HTMLButtonElement>('[data-testid=project-add]')!;
  const pick = async (id: string) => {
    document.querySelector<HTMLButtonElement>('[data-testid=project-machine]')!.click(); await settle();
    document.querySelector<HTMLButtonElement>(`[data-value=${id}]`)!.click(); await settle();
  };
  const spy = vi.spyOn(ca, 'call');

  await pick('machine-a');
  expect(document.querySelector('[data-testid=project-picker] [role=alert]')?.textContent).toBe(strings.firstRun.deviceOlderCore);
  const input = document.querySelector<HTMLInputElement>('[data-testid=project-path]')!;
  input.value = '/srv/site'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  expect(add().disabled).toBe(true);
  // Browsing to the typed folder asks that core nothing either, and the line stays.
  document.querySelector<HTMLFormElement>('[data-testid=add-project-form]')!.requestSubmit(); await settle();
  expect(document.querySelector('[data-testid=project-picker] [role=alert]')?.textContent).toBe(strings.firstRun.deviceOlderCore);
  expect(spy.mock.calls.filter(([method]) => method === 'projects.add' || method === 'projects.browse')).toHaveLength(0);

  await pick('machine-b');
  expect(document.querySelector('[data-testid=project-picker] [role=alert]')).toBeNull();
  input.value = '/srv/site'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  expect(add().disabled).toBe(false);
  add().click(); await settle();
  await vi.waitFor(() => expect(b.projects.some(project => project.path === '/srv/site')).toBe(true));
  expect(a.projects.some(project => project.path === '/srv/site')).toBe(false);
  expect(b.projectPickerOpen).toBe(false);
});
test('a path typed while the first folder loads stays when the listing arrives', async ({ createStore }) => {
  const { store, client } = createStore();
  store.attach(client); await store.connect();
  workspace.machines = [{ id: 'machine-a', label: 'Machine A', store }]; workspace.active = store;
  const listed = deferred<void>(), browse = store.browseProjects.bind(store);
  vi.spyOn(store, 'browseProjects').mockImplementation(async (target) => { await listed.promise; return browse(target); });
  store.projectPickerOpen = true;
  component = mount(ProjectPicker, { target: document.body, props: { store } }); await settle();
  const input = document.querySelector<HTMLInputElement>('[data-testid=project-path]')!;
  input.value = 'D:\\work\\typed-first'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  listed.resolve(); await settle();
  await vi.waitFor(() => expect(document.querySelector<HTMLButtonElement>('[data-testid=project-add]')!.disabled).toBe(false));
  expect(input.value).toBe('D:\\work\\typed-first');
});

test('a typed folder takes the list there once typing pauses, and a path that lists nothing keeps the list without a refusal', async ({ createStore }) => {
  const { store, client } = createStore();
  store.attach(client); await store.connect();
  workspace.machines = [{ id: 'machine-a', label: 'Machine A', store }]; workspace.active = store;
  store.projectPickerOpen = true;
  component = mount(ProjectPicker, { target: document.body, props: { store } }); await settle();
  const input = document.querySelector<HTMLInputElement>('[data-testid=project-path]')!;
  const listed = () => [...document.querySelectorAll('[data-testid=project-picker] .folders .folder')].map(row => row.textContent?.trim());
  const alert = () => document.querySelector('[data-testid=project-picker] [role=alert]')?.textContent ?? null;
  await vi.waitFor(() => expect(listed()).toContain('boite'));
  input.value = '/workspace/boite'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  // No Return: the list follows the field by itself, and the field keeps what was typed.
  await vi.waitFor(() => expect(listed()).not.toContain('boite'));
  expect(input.value).toBe('/workspace/boite');
  input.value = '/missing/fold'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  await new Promise(done => setTimeout(done, 600)); await settle();
  expect(alert()).toBeNull();
  expect(input.value).toBe('/missing/fold');
});

test('Tab returns focus to the project dialog when its container or the page has focus', async ({ createStore }) => {
  const outside = document.createElement('button');
  document.body.append(outside);
  await draw(createStore);
  const dialog = document.querySelector<HTMLElement>('[data-testid=project-picker]')!;
  const first = dialog.querySelector('button:not(:disabled)');
  const last = [...dialog.querySelectorAll('button:not(:disabled)')].at(-1);

  dialog.focus();
  dialog.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }));
  expect(document.activeElement).toBe(first);
  outside.focus();
  outside.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true }));
  expect(document.activeElement).toBe(last);
});

test('a refused folder reads once, in the form, and goes when another path is typed', async ({ createStore }) => {
  const { store, client } = createStore();
  store.attach(client); await store.connect();
  workspace.machines = [{ id: 'machine-a', label: 'Machine A', store }]; workspace.active = store;
  store.projectPickerOpen = true;
  component = mount(ProjectPicker, { target: document.body, props: { store } }); await settle();
  const input = document.querySelector<HTMLInputElement>('[data-testid=project-path]')!;
  const alert = () => document.querySelector('[data-testid=project-picker] [role=alert]')?.textContent ?? null;
  const type = async (value: string) => { input.value = value; input.dispatchEvent(new Event('input', { bubbles: true })); await settle(); };
  await type('/missing/project');
  document.querySelector<HTMLButtonElement>('[data-testid=project-add]')!.click();
  await vi.waitFor(() => expect(alert()).toBe(strings.connection.folderRefused.missing));
  // The form says it; a toast would say it a second time, in the core's words.
  expect(store.error).toBeNull();
  expect(store.projectPickerOpen).toBe(true);
  await type('/workspace');
  expect(alert()).toBeNull();
  // A path that does not start at the root reads as the form's own sentence too.
  await type('relative/folder');
  document.querySelector<HTMLFormElement>('[data-testid=add-project-form]')!.requestSubmit();
  await vi.waitFor(() => expect(alert()).toBe(strings.connection.folderRefused.relative));
});

test('the folder of an archived project brings it back to the list', async ({ createStore }) => {
  const { store, client } = createStore();
  store.attach(client); await store.connect();
  workspace.machines = [{ id: 'machine-a', label: 'Machine A', store }]; workspace.active = store;
  const project = await client.call('projects.add', { path: '/workspace/kept' });
  await client.call('projects.archive', { projectId: project.id, archived: true });
  await vi.waitFor(() => expect(store.projects.find(p => p.id === project.id)?.archived).toBe(true));
  store.projectPickerOpen = true;
  component = mount(ProjectPicker, { target: document.body, props: { store } }); await settle();
  const input = document.querySelector<HTMLInputElement>('[data-testid=project-path]')!;
  input.value = '/workspace/kept'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=project-add]')!.click();
  await vi.waitFor(() => expect(store.projectPickerOpen).toBe(false));
  await vi.waitFor(() => expect(store.projects.find(p => p.id === project.id)?.archived).toBeUndefined());
});

test('a refused folder reads once, in the dialog, and no toast outlives it', async ({ createStore }) => {
  const { a, ca } = await draw(createStore);
  const call = ca.call.bind(ca);
  vi.spyOn(ca, 'call').mockImplementation(async (method, params) => {
    if (method === 'projects.add' && (params as { path: string }).path === '/home/me') {
      throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'a paired device does not add the home folder, a folder that contains it or a disk root as a project, since it holds every login on this machine; add a folder inside it, or add /home/me on the owner\'s machine', data: { field: 'path', path: '/home/me' } });
    }
    return call(method, params);
  });
  const input = document.querySelector<HTMLInputElement>('[data-testid=project-path]')!;
  input.value = '/home/me'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=project-add]')!.click(); await settle();
  await vi.waitFor(() => expect(document.querySelector('[data-testid=project-picker] [role=alert]')?.textContent).toBe(strings.errors.deviceHomeFolder));
  expect(a.error).toBeNull();
  input.value = '/home/me/Documents'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=project-add]')!.click(); await settle();
  await vi.waitFor(() => expect(a.projects.some(project => project.path === '/home/me/Documents')).toBe(true));
  expect(a.error).toBeNull();
});

test('the home folder or a whole disk becomes a project only once the user confirms it', async ({ createStore }) => {
  const { store, client } = createStore();
  store.attach(client); await store.connect();
  workspace.machines = [{ id: 'machine-a', label: 'Machine A', store }]; workspace.active = store;
  store.projectPickerOpen = true;
  component = mount(ProjectPicker, { target: document.body, props: { store } }); await settle();
  const input = document.querySelector<HTMLInputElement>('[data-testid=project-path]')!;
  // The dialog starts at the machine's home folder (/workspace here): Open as it is asks first.
  expect(input.value).toBe('/workspace');
  document.querySelector<HTMLButtonElement>('[data-testid=project-add]')!.click(); await settle();
  expect(confirm.current?.title).toBe(strings.firstRun.homeTitle);
  confirm.answer(false); await settle();
  expect(store.projects.some(project => project.path === '/workspace')).toBe(false);
  expect(store.projectPickerOpen).toBe(true);
  input.value = '/'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=project-add]')!.click(); await settle();
  expect(confirm.current?.title).toBe(strings.firstRun.rootTitle);
  confirm.answer(false); await settle();
  // A folder inside the home folder opens at once; the home folder itself, once confirmed.
  input.value = '/workspace/notes'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=project-add]')!.click(); await settle();
  expect(confirm.current).toBeNull();
  await vi.waitFor(() => expect(store.projects.some(project => project.path === '/workspace/notes')).toBe(true));
  store.projectPickerOpen = true; await settle();
  input.value = '/workspace/'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=project-add]')!.click(); await settle();
  expect(confirm.current?.title).toBe(strings.firstRun.homeTitle);
  confirm.answer(true);
  await vi.waitFor(() => expect(store.projects.some(project => project.path.replace(/\/$/, '') === '/workspace')).toBe(true));
});

test('keys typed while the dialog loaded land in its Folder field, not in the message box behind it', async ({ createStore }) => {
  const { store, client } = createStore();
  store.attach(client); await store.connect();
  const box = document.createElement('textarea');
  document.body.append(box); box.focus();
  store.projectPickerOpen = true;
  holdPaletteKeys(() => store.projectPickerOpen, () => { store.projectPickerOpen = false; });
  for (const key of '/tmp/x') window.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
  component = mount(ProjectPicker, { target: document.body, props: { store } }); await settle();
  const input = document.querySelector<HTMLInputElement>('[data-testid=project-path]')!;
  expect(input.value).toBe('/tmp/x');
  expect(document.activeElement).toBe(input);
  expect(box.value).toBe('');
  expect(holdingPaletteKeys()).toBe(false);
});
