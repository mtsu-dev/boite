import { afterEach, expect, test, vi } from 'vitest';
import { mount, unmount } from 'svelte';
import { FakeClient } from './fake-client';
import { rightPanel } from './right-panel.svelte';
import { openQuestionPage } from './question-page';
import { browserPicks } from './agent-browser-watch.svelte';
import { Store } from './store.svelte';
import ThreadDecision from '../components/ThreadDecision.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.innerHTML = '';
});

async function setup(): Promise<{ client: FakeClient; store: Store }> {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  return { client, store };
}

const ask = (client: FakeClient, threadId: string, url: string) =>
  client.call('questions.ask', { threadId, text: 'To read the build logs', options: ['Signed in', 'Skip'], open: url });

/** The thread's panel shows its browser, on that page. */
async function shown(client: FakeClient, store: Store, threadId: string, url: string): Promise<void> {
  const panel = rightPanel.for(store.threadKey(threadId));
  await vi.waitFor(() => expect(panel.active?.kind).toBe('agent-browser'));
  expect(panel.isOpen).toBe(true);
  expect((await client.call('browser.remoteStatus', { threadId })).tabs).toMatchObject([{ url, active: true }]);
}

test('in the thread, Open on a question asked with --open shows its page in the panel, on the Browser tab', async () => {
  const { client, store } = await setup();
  // The decision card at the timeline's end holds the question the thread waits on: the seeded one is skipped first.
  for (const question of store.pendingQuestions.filter((pending) => pending.threadId === 't-trace')) await store.skipQuestion('t-trace', question.id);
  await ask(client, 't-trace', 'https://ci.example/login');
  mounted = mount(ThreadDecision, { target: document.body, props: { store, threadId: 't-trace' } });
  await vi.waitFor(() => expect(document.querySelector('[data-testid=question-open]')).not.toBeNull());
  const open = document.querySelector<HTMLButtonElement>('[data-testid=question-open]')!;
  expect([open.textContent, open.title]).toEqual(['Open the page', 'https://ci.example/login']);
  open.click();
  await shown(client, store, 't-trace', 'https://ci.example/login');
});

test('from the Agents page, Open on an ordinary thread\'s question opens that thread in the chat with its page in the panel', async () => {
  const { client, store } = await setup();
  const other = store.threads.find((thread) => thread.id !== 't-trace' && !thread.archived && !thread.agentSessionId)!.id;
  const { questionId } = await ask(client, other, 'https://ci.example/login');
  store.showAgents();
  await openQuestionPage(store, other, questionId);
  await shown(client, store, other, 'https://ci.example/login');
  expect(store.page).toBe('chat');
  expect(store.openThread?.id).toBe(other);
});

test('Open shows the tab the agent already has on that page, rather than opening a second copy', async () => {
  const { client, store } = await setup();
  const { tabId } = await client.call('browser.command', { threadId: 't-trace', action: { kind: 'open', url: 'https://ci.example/login?next=%2Fruns' } });
  await client.call('browser.command', { threadId: 't-trace', action: { kind: 'open', url: 'https://docs.example/' } });
  const { questionId } = await ask(client, 't-trace', 'https://ci.example/login');
  await openQuestionPage(store, 't-trace', questionId);
  const panel = rightPanel.for(store.threadKey('t-trace'));
  await vi.waitFor(() => expect(panel.active?.kind).toBe('agent-browser'));
  const { tabs } = await client.call('browser.remoteStatus', { threadId: 't-trace' });
  expect(tabs.map((tab) => [tab.url, tab.active])).toEqual([['https://ci.example/login?next=%2Fruns', true], ['https://docs.example/', false]]);
  expect(browserPicks[store.threadKey('t-trace')]).toBe(tabId);
});

test('Open shows the same tab again once its sign-in led it elsewhere, as the core remembers it', async () => {
  const { client, store } = await setup();
  const { questionId } = await ask(client, 't-trace', 'https://ci.example/login');
  await openQuestionPage(store, 't-trace', questionId);
  const first = browserPicks[store.threadKey('t-trace')]!;
  expect(first).toBeTruthy();
  await client.call('browser.command', { threadId: 't-trace', tabId: first, action: { kind: 'navigate', url: 'https://ci.example/runs' } });
  await client.call('browser.command', { threadId: 't-trace', action: { kind: 'open', url: 'https://docs.example/' } });
  delete browserPicks[store.threadKey('t-trace')];
  await openQuestionPage(store, 't-trace', questionId);
  expect(browserPicks[store.threadKey('t-trace')]).toBe(first);
  expect((await client.call('browser.remoteStatus', { threadId: 't-trace' })).tabs).toHaveLength(2);
});
