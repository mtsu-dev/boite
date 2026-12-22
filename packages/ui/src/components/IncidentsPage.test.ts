import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { followDesktopOf } from '../lib/experiments';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import IncidentsEntry from './IncidentsEntry.svelte';
import IncidentsSurface from './IncidentsSurface.svelte';
import IncidentsPage from './IncidentsPage.svelte';

let app: ReturnType<typeof mount> | undefined;
let store: Store;
let client: FakeClient;

async function connect() {
  store = new Store();
  client = new FakeClient({ delayMs: 0, incidentsDemo: true });
  followDesktopOf(store);
  store.attach(client);
  await store.connect();
}

const ids = (testId: string) => Array.from(document.querySelectorAll<HTMLElement>(`[data-testid="${testId}"]`), node => node.dataset.id);
const rendered = (selector: string) => new Promise<void>(resolve => {
  const observer = new MutationObserver(check);
  function check() {
    if (!document.querySelector(selector)) return;
    observer.disconnect();
    resolve();
  }
  observer.observe(document.body, { childList: true, subtree: true });
  flushSync();
  check();
});

afterEach(async () => {
  if (app) await unmount(app);
  vi.restoreAllMocks();
  store.detach();
  client.close();
  followDesktopOf(null);
  document.body.replaceChildren();
});

test('the agent panel opens a resolved incident on the full project page', async () => {
  await connect();
  await store.open('t-trace');
  app = mount(IncidentsSurface, { target: document.body, props: { store } });
  await rendered('[data-testid=agent-incident]');
  expect(ids('agent-incident')).toEqual(['1', '4']);
  document.querySelector<HTMLButtonElement>('[data-testid=agent-incident][data-id="4"]')!.click();
  expect(store.page).toBe('incidents');
  expect(store.incidentPage).toEqual({ projectId: 'p-boite', incidentId: 4 });
  await unmount(app);
  app = mount(IncidentsPage, { target: document.body, props: { store, projectId: 'p-boite', onopenthread() {} } });
  await rendered('[data-testid=incident-resolution]');
  expect(ids('incident-row')).toEqual(['1', '2', '3', '4']);
  expect(document.querySelector('[data-testid=incident-resolution]')?.textContent).toContain('Build agent');
  document.querySelector<HTMLButtonElement>('[data-testid=incident-reopen]')!.click();
  flushSync();
  expect(document.querySelector('[data-testid=incident-ask]')).not.toBeNull();
  store.showIncidents('p-boite', 1);
  flushSync();
  expect(document.querySelector('[data-testid=incident-ask]')).toBeNull();
  expect(document.querySelector('[data-testid=incident-resolve]')).not.toBeNull();
});

test('the top-level entry opens all projects without an open conversation and keeps numbers local', async () => {
  await connect();
  app = mount(IncidentsEntry, { target: document.body, props: { store } });
  document.querySelector<HTMLButtonElement>('[data-testid=global-incidents]')!.click();
  expect(store.page).toBe('incidents');
  expect(store.incidentPage?.projectId).toBeNull();
  await unmount(app);
  app = mount(IncidentsPage, { target: document.body, props: { store, projectId: null, onopenthread() {} } });
  await vi.waitFor(() => expect(ids('incident-row')).toHaveLength(4));
  expect(ids('incident-row')).toEqual(['1', '1', '2', '3']);
  const notes = document.querySelector<HTMLButtonElement>('[data-testid=incident-row][data-project="p-notes"]')!;
  notes.click();
  flushSync();
  expect(document.querySelector('[data-testid=incident-fiche] h3')?.textContent).toContain('edited notes');
  expect(document.querySelectorAll('[data-testid=incident-row][aria-current]')).toHaveLength(1);
  document.querySelector<HTMLButtonElement>('[data-testid=incident-claim]')!.click();
  await rendered('[data-project="p-notes"][data-status="in_progress"]');
  expect(document.querySelector('[data-project="p-boite"][data-id="1"]')?.getAttribute('data-status')).toBe('open');
  await client.call('incidents.create', { projectId: 'p-notes', title: 'Preview stuck', priority: 'P0' });
  await rendered('[data-project="p-notes"][data-id="2"]');
  expect(ids('incident-row')).toHaveLength(5);
});

test('same project and incident ids on two machines route actions to the selected owner', async () => {
  await connect();
  const remote = new Store();
  const other = new FakeClient({ delayMs: 0, incidentsDemo: true });
  remote.attach(other);
  await remote.connect();
  try {
    vi.spyOn(workspace, 'machinesOr').mockReturnValue([
      { id: 'home', label: 'Home', store },
      { id: 'away', label: 'Away', store: remote }
    ]);
    store.showIncidents();
    app = mount(IncidentsPage, { target: document.body, props: { store, projectId: null, onopenthread() {} } });
    await vi.waitFor(() => expect(ids('incident-row')).toHaveLength(8));
    const rows = [...document.querySelectorAll<HTMLButtonElement>('[data-project="p-notes"]')];
    rows.find(row => row.textContent?.includes('Away'))!.click();
    flushSync();
    document.querySelector<HTMLButtonElement>('[data-testid=incident-claim]')!.click();
    await rendered('[data-project="p-notes"][data-status="in_progress"]');
    expect((await other.call('incidents.list', { projectId: 'p-notes' })).incidents[0]?.status).toBe('in_progress');
    expect((await client.call('incidents.list', { projectId: 'p-notes' })).incidents[0]?.status).toBe('open');
    remote.settings = { ...remote.settings!, incidents: false };
    await vi.waitFor(() => expect(ids('incident-row')).toHaveLength(4));
    expect(document.querySelector('[data-testid=incident-fiche]')).toBeNull();
  } finally {
    remote.detach();
    other.close();
  }
});

test('replacing unrelated settings keeps an open report in place and preserves its form', async () => {
  await connect();
  store.showIncidents();
  app = mount(IncidentsPage, { target: document.body, props: { store, projectId: null, onopenthread() {} } });
  await rendered('[data-project="p-notes"]');
  document.querySelector<HTMLButtonElement>('[data-project="p-notes"]')!.click();
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid=incident-resolve]')!.click();
  flushSync();
  const field = document.querySelector<HTMLTextAreaElement>('[data-testid=incident-ask] textarea')!;
  field.focus();
  const rpc = vi.spyOn(client, 'call');
  store.settings = { ...store.settings! };
  flushSync();
  expect(rpc.mock.calls.filter(([method]) => method === 'incidents.list')).toHaveLength(0);
  expect(document.activeElement).toBe(field);
});

test('the global page skips archived projects and the drafts folder', async () => {
  await connect();
  store.projects = [
    ...store.projects.map(project => project.id === 'p-notes' ? { ...project, archived: true } : project),
    { ...store.projects[0]!, id: 'drafts', kind: 'drafts' }
  ];
  const rpc = vi.spyOn(client, 'call');
  store.showIncidents();
  app = mount(IncidentsPage, { target: document.body, props: { store, projectId: null, onopenthread() {} } });
  await rendered('[data-project="p-boite"]');
  expect(rpc.mock.calls.filter(([method]) => method === 'incidents.list').map(([, query]) => query))
    .toEqual([{ projectId: 'p-boite', beforeId: 0 }]);
  expect(ids('incident-row')).toEqual(['1', '2', '3']);
});

test('retry only reads failed projects and leaves the other reports visible', async () => {
  await connect();
  const rpc = vi.spyOn(client, 'call').mockRejectedValueOnce(new Error('Unavailable project'));
  store.showIncidents();
  app = mount(IncidentsPage, { target: document.body, props: { store, projectId: null, onopenthread() {} } });
  await rendered('.notice button');
  expect(ids('incident-row')).toEqual(['1']);
  rpc.mockClear();
  document.querySelector<HTMLButtonElement>('.notice button')!.click();
  flushSync();
  expect(ids('incident-row')).toContain('1');
  await vi.waitFor(() => expect(ids('incident-row')).toHaveLength(4));
  expect(rpc.mock.calls.filter(([method]) => method === 'incidents.list')).toHaveLength(1);
});

test('a personal mochi lists incidents for the live projects without assignments', async () => {
  const local = new FakeClient({ delayMs: 0, incidentsDemo: true });
  followDesktopOf(store);
  store.attach(local);
  try {
    await store.connect();
    const bot = await local.call('agents.profile.save', { value: { name: 'Mira', domain: '', instructions: '', avatar: '', status: 'active', selection: { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null, permissionMode: 'default' } } });
    const { threadId } = await local.call('agents.open', { agentId: bot.id });
    await store.open(threadId);
    app = mount(IncidentsSurface, { target: document.body, props: { store } });
    const names = () => [...document.querySelectorAll('[data-testid=incidents-project]')].map(button => button.textContent?.trim());
    const projects = store.projects.filter(p => !p.archived && p.kind !== 'drafts');
    expect(projects.length).toBeGreaterThan(1);
    await vi.waitFor(() => expect(names()).toEqual(projects.map(p => p.name)));
    await local.call('projects.archive', { projectId: 'p-notes' });
    await vi.waitFor(() => expect(names()).toEqual(projects.filter(p => p.id !== 'p-notes').map(p => p.name)));
  } finally { local.close(); }
});
