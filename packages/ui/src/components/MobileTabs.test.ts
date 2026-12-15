import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import MobileTabs from './MobileTabs.svelte';

let app: ReturnType<typeof mount> | undefined, client: FakeClient, store: Store;
const settle = async () => { for (let i = 0; i < 15; i++) { await Promise.resolve(); flushSync(); } };
beforeEach(async () => {
  client = new FakeClient({ delayMs: 0, principal: 'session' }); store = new Store(); store.attach(client); await store.connect();
});
afterEach(async () => { if (app) await unmount(app); app = undefined; store.detach(); client.close(); vi.restoreAllMocks(); document.body.innerHTML = ''; localStorage.clear(); });
const tab = (id: string) => document.querySelector<HTMLButtonElement>(`[data-testid="${id}"]`);

test('the bar holds only places and marks the current one; a new conversation and Settings are the header\'s', async () => {
  const navigate = vi.fn();
  app = mount(MobileTabs, { target: document.body, props: { store, screen: 'threads', navigate } }); await settle();
  expect(tab('mobile-conversations')!.textContent).toBe('Conversations');
  expect(tab('mobile-new')).toBeNull();
  expect(tab('mobile-conversations')!.getAttribute('aria-current')).toBe('page');
  for (const [id, destination] of [['mobile-conversations', 'threads'], ['mobile-limits', 'limits']]) {
    tab(id!)!.click(); await settle();
    expect(navigate).toHaveBeenLastCalledWith(destination);
  }
  // Settings is the header's gear and Activity its inbox, not tabs: three places, Bots the last, with nothing stored.
  expect([...document.querySelectorAll('.mobile-tabs .tab')].map((node) => node.getAttribute('data-testid'))).toEqual(['mobile-conversations', 'mobile-limits', 'mobile-agents']);
  expect(tab('mobile-settings')).toBeNull();
  expect(tab('mobile-activity')).toBeNull();
});

test('Limits is marked on its screen and carries a dot once an account runs low, its state in the tab\'s name', async () => {
  app = mount(MobileTabs, { target: document.body, props: { store, screen: 'limits', navigate: () => {} } });
  await vi.waitFor(async () => { await settle(); expect(tab('mobile-limits-notice')).not.toBeNull(); });
  expect(tab('mobile-limits')!.getAttribute('aria-current')).toBe('page');
  expect(tab('mobile-conversations')!.getAttribute('aria-current')).toBeNull();
  const kind = tab('mobile-limits-notice')!.dataset.limit;
  expect(['low', 'out']).toContain(kind);
  expect(tab('mobile-limits')!.getAttribute('aria-label')).toBe(`Limits, ${kind === 'out' ? 'An account is out' : 'An account runs low'}`);
});

test('Mochis carries a dot while mochis work, in the waiting colour once one asks the user; the count is in its name only', async () => {
  const { agentDirectory } = await import('../lib/agent-directory.svelte');
  app = mount(MobileTabs, { target: document.body, props: { store, screen: 'threads', navigate: () => {} } }); await settle();
  const rest = { status: 'idle', openQuestions: 0, backgroundWork: null, unread: false } as const;
  store.threads = store.threads.map(thread => ({ ...thread, ...rest, ...(thread.id === 't-trace' ? { agentSessionId: 'session-1' } : {}) }));
  agentDirectory(store).snapshot = { profiles: [{ id: 'agent-1', name: 'Mira', status: 'active' }], sessions: [{ id: 'session-1', agentId: 'agent-1' }], work: [], runs: [], entrusted: [] } as never;
  await settle();
  expect(tab('mobile-agents-at-work')).toBeNull();
  store.threads = store.threads.map(thread => thread.id === 't-trace' ? { ...thread, status: 'running' } : thread); await settle();
  // A dot, no number: the waiting count is the header inbox's.
  expect(tab('mobile-agents-at-work')!.textContent).toBe('');
  expect(tab('mobile-agents')!.getAttribute('aria-label')).toBe('Mochis, 1 at work');
  expect(tab('mobile-agents-at-work')!.dataset.waiting).toBe('false');
  store.threads = store.threads.map(thread => thread.id === 't-trace' ? { ...thread, status: 'idle', openQuestions: 1 } : thread); await settle();
  expect(tab('mobile-agents-at-work')!.dataset.waiting).toBe('true');
  expect(tab('mobile-agents')!.getAttribute('aria-label')).toBe('Mochis, 1 at work, something needs you');
});

test('Contacts keeps a tab of its own after Limits, before Mochis, marked on its page: no switch hides it behind the Mochis tab', async () => {
  client.close(); store.detach();
  client = new FakeClient({ delayMs: 0 }); store = new Store(); store.attach(client); await store.connect();
  app = mount(MobileTabs, { target: document.body, props: { store, screen: 'threads', navigate: () => {} } }); await settle();
  // Limits takes Activity's old place; Contacts follows it, before the bots.
  expect([...document.querySelectorAll('.mobile-tabs .tab')].map((node) => node.getAttribute('data-testid'))).toEqual(['mobile-conversations', 'mobile-limits', 'mobile-contacts', 'mobile-agents']);
  tab('mobile-contacts')!.click(); await settle();
  expect(store.page).toBe('home');
  expect(tab('mobile-contacts')!.getAttribute('aria-current')).toBe('page');
  expect(tab('mobile-agents')!.getAttribute('aria-current')).toBeNull();
});
