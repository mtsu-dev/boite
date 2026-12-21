import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { followDesktopOf } from '../lib/experiments';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import IncidentsSurface from './IncidentsSurface.svelte';
import IncidentsPage from './IncidentsPage.svelte';

let app: ReturnType<typeof mount> | undefined;
const store = new Store();
const client = new FakeClient({ delayMs: 0, incidentsDemo: true });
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
  store.detach();
  client.close();
  followDesktopOf(null);
  document.body.replaceChildren();
});

test('the agent panel opens a resolved incident on the full project page', async () => {
  followDesktopOf(store);
  store.attach(client);
  await store.connect();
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
