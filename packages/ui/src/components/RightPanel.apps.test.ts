import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { PanelApp } from '@boite/contracts';
import { confirm } from '../lib/confirm.svelte';
import { FakeClient } from '../lib/fake-client';
import { panelAppEntry } from '../lib/panel-app-entry';
import { PANEL_STORAGE_KEY, RightPanelStore, rightPanel } from '../lib/right-panel.svelte';
import { Store } from '../lib/store.svelte';
import RightPanel from './RightPanel.svelte';

const threadId = 't-trace';
let store: Store, client: FakeClient, view: ReturnType<typeof mount> | undefined;
const settle = async () => { for (let n = 0; n < 20; n++) { await Promise.resolve(); flushSync(); } };
const query = (selector: string) => document.querySelector<HTMLElement>(selector);
const click = async (testid: string) => { query(`[data-testid="${testid}"]`)!.click(); await settle(); };
const create = (name: string, thread = threadId) => client.call('panelApps.create', {
  threadId: thread, name, mission: 'Track changes', html: '<p>Private document</p>', state: { text: 'Private state' }
});

beforeEach(async () => {
  localStorage.clear();
  rightPanel.load();
  client = new FakeClient({ delayMs: 0 });
  store = new Store();
  store.machineId = 'remote';
  store.attach(client);
  await store.connect();
  await store.open(threadId);
  store.panel.closeAll();
  await panelAppEntry!.load();
});

afterEach(async () => {
  confirm.answer(false);
  if (view) await unmount(view);
  view = undefined;
  store.detach();
  client.close();
  vi.restoreAllMocks();
  document.body.innerHTML = '';
  localStorage.clear();
  rightPanel.load();
  window.innerWidth = 1024;
  window.dispatchEvent(new Event('resize'));
});

async function show() {
  view = mount(RightPanel, { target: document.body, props: { store, panel: store.panel, attach: () => ({ destroy() {} }), onexit() {} } });
  await settle();
}

test('apps stay off by default, then the launcher and + open distinct tabs on the viewing machine', async () => {
  const calls = vi.spyOn(client, 'call');
  await show();
  expect(calls.mock.calls.some(([name]) => name.startsWith('panelApps.'))).toBe(false);
  await client.call('settings.set', { panelApps: true });
  const a = await create('Board');
  const b = await create('Calendar');
  await settle();
  expect(store.panel.surfaces.map(tab => tab.title)).toEqual(['Board', 'Calendar']);
  expect(rightPanel.for(threadId).surfaces).toHaveLength(0);
  expect(new RightPanelStore().for(store.threadKey(threadId)).active?.appId).toBe(b.id);
  const saved = localStorage.getItem(PANEL_STORAGE_KEY)!;
  expect(saved).not.toContain('Private document');
  expect(saved).not.toContain('Private state');
  store.panel.closeAll();
  await settle();
  query(`[data-app-id="${a.id}"]`)!.click();
  await settle();
  expect(store.panel.active?.appId).toBe(a.id);
  await click('panel-add');
  query(`[data-value="app:${b.id}"]`)!.click();
  await settle();
  expect(store.panel.active?.appId).toBe(b.id);
  await client.call('panelApps.open', { threadId, id: a.id });
  await settle();
  expect(store.panel.surfaces).toHaveLength(2);
  expect(store.panel.active?.appId).toBe(a.id);
  rightPanel.for(threadId).openApp(a.id, a.projectId);
  store.panel.openFiles();
  await client.call('settings.set', { panelApps: false });
  await settle();
  expect(store.panel.surfaces.map(tab => tab.kind)).toEqual(['files']);
  expect(rightPanel.for(threadId).active?.appId).toBe(a.id);
});

test('switching apps clears the old controls before the next read resolves', async () => {
  await client.call('settings.set', { panelApps: true });
  const first = await create('First');
  await create('Second');
  await show();
  await click('panel-app-details');
  expect(query('[data-testid=panel-app-remove]')).not.toBeNull();
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) =>
    method === 'panelApps.read' ? new Promise(() => {}) : call(method as never, params as never)) as typeof client.call);
  await client.call('panelApps.open', { threadId, id: first.id });
  await settle();
  expect(query('[data-testid=panel-app-remove]')).toBeNull();
  expect(query('iframe')).toBeNull();
});

test('data and permissions refresh in place, publication replaces the frame, deletion requires confirmation', async () => {
  await client.call('settings.set', { panelApps: true });
  const { id } = await create('Forecast');
  const target = { threadId, id };
  await show();
  const frame = query('iframe');
  expect(frame).not.toBeNull();
  const calls = vi.spyOn(client, 'call');
  await client.call('panelApps.save', { ...target, version: 1, stateVersion: 1, state: { day: 2 } });
  const requested = await client.call('panelApps.request', { ...target, spec: { kind: 'file', path: 'data/days.json' } });
  await settle();
  expect(calls).toHaveBeenCalledWith('panelApps.read', { ...target, knownVersion: 1 });
  expect(calls.mock.calls.some(([name]) => name === 'panelApps.list')).toBe(false);
  await click('panel-app-details');
  await click('panel-app-pin');
  expect((await client.call('panelApps.list', { threadId: 't-scheduler' })).map(row => row.id)).toEqual([id]);
  const sourceId = requested.sources[0]!.id;
  expect(query('[data-testid=panel-app-info]')?.textContent).toContain(sourceId);
  expect(query('[data-testid=panel-app-info]')?.textContent).toContain('data/days.json');
  await click('panel-app-allow');
  expect(confirm.current?.body).toContain('data/days.json');
  expect((await client.call('panelApps.read', target)).sources[0]?.approved).toBe(false);
  confirm.answer(true);
  await settle();
  expect((await client.call('panelApps.read', target)).sources[0]?.approved).toBe(true);
  await click('panel-app-revoke');
  expect((await client.call('panelApps.read', target)).sources).toEqual([]);
  expect(query('iframe')).toBe(frame);
  await client.call('panelApps.update', { ...target, version: 1, name: 'Weather', html: '<p>Weekend</p>' });
  await settle();
  expect(query('iframe')).not.toBe(frame);
  expect(query('iframe')?.getAttribute('title')).toBe('Weather');
  expect(store.panel.active?.title).toBe('Weather');
  await click('panel-app-remove');
  confirm.answer(false);
  await settle();
  expect(store.panel.active?.appId).toBe(id);
  const second = rightPanel.for(store.threadKey('t-scheduler'));
  await client.call('panelApps.open', { ...target, threadId: 't-scheduler' });
  expect(second.active?.appId).toBe(id);
  await click('panel-app-remove');
  confirm.answer(true);
  await settle();
  expect(store.panel.surfaces).toEqual([]);
  expect(second.surfaces).toEqual([]);
  expect(query('iframe')).toBeNull();
});

test('a project pin appears and disappears while the launcher menu stays open', async () => {
  await client.call('settings.set', { panelApps: true });
  const other = 't-scheduler';
  const { id } = await create('Notes', other);
  const row = () => query(`[data-value="app:${id}"]`);
  store.panel.openFiles();
  await show();
  await click('panel-add');
  expect(row()).toBeNull();
  await client.call('panelApps.pin', { threadId: other, id, pinned: true });
  await settle();
  expect(row()?.textContent).toContain('Notes');
  await client.call('panelApps.pin', { threadId: other, id, pinned: false });
  await settle();
  expect(row()).toBeNull();
});

test('a late read cannot undo a newer source error or replace its frame', async () => {
  await client.call('settings.set', { panelApps: true });
  const initial = await create('Status');
  const target = { threadId, id: initial.id };
  await show();
  const frame = query('iframe');
  const call = client.call.bind(client);
  let release!: (value: PanelApp) => void;
  const delayed = new Promise<PanelApp>(resolve => { release = resolve; });
  let reads = 0;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method !== 'panelApps.read') return call(method as never, params as never);
    if (++reads === 1) return delayed;
    return call('panelApps.read', target).then(app => {
      app.sources[0]!.error = 'unavailable';
      return app;
    });
  }) as typeof client.call);
  const requested = await client.call('panelApps.request', { ...target, spec: { kind: 'https', url: 'https://example.test/data' } });
  await client.call('panelApps.allow', { ...target, sourceId: requested.sources[0]!.id });
  await settle();
  release(initial);
  await settle();
  await click('panel-app-details');
  expect(query('[data-source-id] code[dir=ltr]')?.textContent).toBe('https://example.test/data');
  expect(query('[data-source-id] [role=alert]')?.textContent).toBe('Data unavailable');
  expect(query('iframe')).toBe(frame);
});

test('a pinned app on a paired phone uses the viewing thread and has no management actions', async () => {
  await client.call('settings.set', { panelApps: true });
  const target = { threadId: 't-scheduler', id: (await create('Tracker', 't-scheduler')).id };
  await create('Unpinned', 't-scheduler');
  await client.call('panelApps.pin', { ...target, pinned: true });
  await client.call('panelApps.request', { ...target, spec: { kind: 'thread' } });
  client.becomes('session');
  store.principal = 'session';
  window.innerWidth = 390;
  window.dispatchEvent(new Event('resize'));
  store.panel.openFiles();
  const calls = vi.spyOn(client, 'call');
  await show();
  await click('panel-add');
  expect(document.querySelectorAll('[data-value^="app:"]')).toHaveLength(1);
  query(`[data-value="app:${target.id}"]`)!.click();
  await settle();
  expect(calls).toHaveBeenCalledWith('panelApps.read', { threadId, id: target.id });
  await click('panel-app-details');
  expect(query('[data-testid=panel-app-info]')?.textContent).toContain(target.threadId);
  for (const action of ['pin', 'allow', 'revoke', 'remove']) expect(query(`[data-testid="panel-app-${action}"]`)).toBeNull();
  await click('panel-add');
  query('[data-value=close-tab]')!.click();
  await settle();
  expect(store.panel.active?.kind).toBe('files');
  await client.call('panelApps.open', { threadId, id: target.id });
  await settle();
  expect(store.panel.active?.appId).toBe(target.id);
  client.becomes('owner');
  await client.call('panelApps.pin', { ...target, pinned: false });
  await settle();
  expect(store.panel.active?.kind).toBe('files');
  expect(rightPanel.for(store.threadKey(target.threadId)).surfaces.some(tab => tab.appId === target.id)).toBe(true);
});

test('a mochi, whose conversation is in no project, has its own app, its tab and no pin', async () => {
  store.detach();
  client.close();
  client = new FakeClient({ delayMs: 0, agentsDemo: true });
  store.attach(client);
  await store.connect();
  await client.call('settings.set', { panelApps: true });
  const { profiles } = await client.call('agents.snapshot', {});
  const thread = { id: (await client.call('agents.open', { agentId: profiles[0]!.id })).threadId };
  await store.open(thread.id);
  store.panel.closeAll();
  await show();
  const app = await create('Ink', thread.id);
  await settle();
  expect(app.projectId).toBeUndefined();
  expect(store.panel.active?.appId).toBe(app.id);
  // The tab of another launch of this page is the same.
  expect(new RightPanelStore().for(store.threadKey(thread.id)).active?.appId).toBe(app.id);
  await client.call('panelApps.request', { threadId: thread.id, id: app.id, spec: { kind: 'file', path: 'ink.json' } });
  await settle();
  await click('panel-app-details');
  expect(query('[data-testid=panel-app-info]')?.textContent).toContain('File of this conversation');
  expect(query('[data-testid=panel-app-pin]')).toBeNull();
  await expect(client.call('panelApps.pin', { threadId: thread.id, id: app.id, pinned: true })).rejects.toThrow('project');
  store.panel.closeAll();
  await settle();
  expect(query(`[data-app-id="${app.id}"]`)).not.toBeNull();
});
