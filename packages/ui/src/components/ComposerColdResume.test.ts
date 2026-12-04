import { afterEach, expect } from 'vitest';
import { test as fixtureTest } from '../test/fake-client';
import { mount, unmount } from 'svelte';
import App from '../App.svelte';
import { store } from '../lib/store.svelte';
import { closeTour } from '../lib/onboarding.svelte';
import { chatPrefs, readChatPrefs, setChatPref } from '../lib/chat-prefs.svelte';
import { strings } from '../lib/strings';
import { confirm } from '../lib/confirm.svelte';

/**
 * A message sent to a long conversation whose prompt cache expired, on the
 * whole app over the in-memory fake: the composer asks whether to compact
 * first, and a remembered answer is applied without asking.
 */

let running: Record<string, unknown> | null = null;

const test = fixtureTest.extend<{ app: void }>({
  // oxlint-disable-next-line no-empty-pattern -- Vitest reads fixture dependencies from this pattern
  app: async ({}, use) => {
    window.history.replaceState(null, '', '/?fake=1&open=recent');
    const target = document.createElement('div');
    document.body.appendChild(target);
    store.page = 'chat';
    store.visible = true;
    store.booted = false;
    store.composerStates = {};
    store.openThread = null;
    store.draft = null;
    closeTour();
    running = mount(App, { target });
    await waitFor(() => store.booted && store.openThread !== null && target.querySelector('[data-testid=composer-input]') !== null, 4_000);
    await store.open('t-trace');
    await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
    await use();
  },
});

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  // A question a failed test left open would stand over the next one.
  confirm.answer(false);
  document.body.innerHTML = '';
  window.localStorage.clear();
  Object.assign(chatPrefs, readChatPrefs());
});

const HOUR = 3_600_000;

/** The open thread as a long pause leaves it: 150k tokens measured two hours ago, its one-hour cache gone. */
function coldThread(tokens = 150_000): void {
  const thread = store.openThread!;
  const at = Date.now() - 2 * HOUR;
  thread.context = { tokens, window: 200_000, at };
  thread.promptCache = { at, ttlSeconds: 3600, source: 'reported', readTokens: 140_000, model: thread.model, accountId: thread.accountId };
}

async function waitFor(check: () => boolean, attempts = 1_000): Promise<void> {
  for (let attempt = 0; attempt < attempts; attempt++) {
    if (check()) return;
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  throw new Error(`gave up waiting, body was:\n${document.body.textContent ?? ''}`);
}

function query<T extends Element = HTMLElement>(selector: string): T {
  const found = document.querySelector<T>(selector);
  if (!found) throw new Error(`nothing matches ${selector}`);
  return found;
}

const input = () => query<HTMLTextAreaElement>('[data-testid=composer-input]');
const dialog = () => document.querySelector('[data-testid=confirm-dialog]');

async function write(text: string): Promise<void> {
  const field = input();
  field.focus();
  field.value = text;
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await new Promise((resolve) => setTimeout(resolve, 0));
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
}

const userTexts = () => (store.openThread?.messages ?? []).filter(message => message.role === 'user')
  .map(message => message.parts.map(part => part.type === 'text' ? part.text : '').join(''));
const compactions = () => (store.openThread?.turns ?? []).filter(turn => turn.execution?.operation === 'compact').length;

test('compacting first runs the compaction, then sends the message as the next turn', async ({ app: _app }) => {
  coldThread();
  const before = compactions();
  await write('Pick the trace tab up again');
  await waitFor(() => dialog() !== null);
  expect(query('#confirm-title').textContent).toContain('150K');
  expect(query('[data-testid=confirm-ok]').textContent).toBe(strings.composer.coldCompact);
  expect(query('[data-testid=confirm-alt]').textContent).toBe(strings.composer.coldSend);
  // Nothing left while the question is open.
  expect(userTexts()).not.toContain('Pick the trace tab up again');
  query<HTMLButtonElement>('[data-testid=confirm-ok]').click();
  await waitFor(() => compactions() === before + 1);
  await waitFor(() => userTexts().includes('Pick the trace tab up again') && !store.busy);
  const messages = store.openThread!.messages;
  const compacted = messages.findLastIndex(message => message.parts.some(part => part.type === 'compaction'));
  const sent = messages.findLastIndex(message => message.role === 'user');
  expect(compacted).toBeGreaterThan(-1);
  expect(compacted).toBeLessThan(sent);
  expect(input().value).toBe('');
  // Not remembered: the next cold send asks again.
  expect(readChatPrefs().coldResume).toBe('ask');
});

test('send as is, remembered, sends at once and no longer asks on this device', async ({ app: _app }) => {
  coldThread();
  const before = compactions();
  await write('Carry on');
  await waitFor(() => dialog() !== null);
  query<HTMLInputElement>('[data-testid=confirm-remember]').click();
  query<HTMLButtonElement>('[data-testid=confirm-alt]').click();
  await waitFor(() => userTexts().includes('Carry on') && !store.busy);
  expect(compactions()).toBe(before);
  expect(readChatPrefs().coldResume).toBe('send');

  coldThread();
  await write('Carry on again');
  await waitFor(() => userTexts().includes('Carry on again') && !store.busy);
  expect(dialog()).toBeNull();
  expect(compactions()).toBe(before);
});

test('a remembered compaction runs without asking', async ({ app: _app }) => {
  setChatPref('coldResume', 'compact');
  coldThread();
  const before = compactions();
  await write('Back to it');
  await waitFor(() => userTexts().includes('Back to it') && !store.busy);
  expect(dialog()).toBeNull();
  expect(compactions()).toBe(before + 1);
});

test('cancel keeps the message in the box, and a warm cache, a short thread or no session to compact never ask', async ({ app: _app }) => {
  coldThread();
  await write('Not yet');
  await waitFor(() => dialog() !== null);
  // Remembering applies to an answer, never to Cancel.
  query<HTMLInputElement>('[data-testid=confirm-remember]').click();
  query<HTMLButtonElement>('[data-testid=confirm-cancel]').click();
  await waitFor(() => dialog() === null);
  expect(input().value).toBe('Not yet');
  expect(userTexts()).not.toContain('Not yet');
  expect(readChatPrefs().coldResume).toBe('ask');

  const before = compactions();
  const thread = store.openThread!;
  coldThread();
  thread.promptCache = { ...thread.promptCache!, at: Date.now() - 60_000 };
  await write('Warm');
  await waitFor(() => userTexts().includes('Warm') && !store.busy);
  coldThread(59_000);
  await write('Short');
  await waitFor(() => userTexts().includes('Short') && !store.busy);
  coldThread();
  thread.sessionId = null;
  await write('No session');
  await waitFor(() => userTexts().includes('No session') && !store.busy);
  expect(dialog()).toBeNull();
  expect(compactions()).toBe(before);
});
