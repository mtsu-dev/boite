import { afterEach, expect, vi } from 'vitest';
import { test as fixtureTest } from '../test/fake-client';
import { mount, unmount } from 'svelte';
import App from '../App.svelte';
import { store } from '../lib/store.svelte';
import { closeTour } from '../lib/onboarding.svelte';
import { chatPrefs, readChatPrefs, setChatPref } from '../lib/chat-prefs.svelte';
import { fill, strings } from '../lib/strings';
import { COMPACTION_FAILED } from '@boite/contracts';
import { confirm } from '../lib/confirm.svelte';
import { workspace } from '../lib/workspace.svelte';

/**
 * A message sent to a long conversation whose prompt cache expired, on the
 * whole app over the in-memory fake: the composer asks whether to compact
 * first, and a remembered answer is applied without asking.
 */

let running: Record<string, unknown> | null = null;

async function mountApp(search: string): Promise<void> {
  window.history.replaceState(null, '', search);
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
}

const test = fixtureTest.extend<{ app: void; machines: void }>({
  // oxlint-disable-next-line no-empty-pattern -- Vitest reads fixture dependencies from this pattern
  app: async ({}, use) => { await mountApp('/?fake=1&open=recent'); await use(); },
  // A second machine, Builder, beside this one.
  // oxlint-disable-next-line no-empty-pattern -- Vitest reads fixture dependencies from this pattern
  machines: async ({}, use) => { await mountApp('/?fake=1&machines=1&open=recent'); await use(); },
});

afterEach(() => {
  vi.restoreAllMocks();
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

test('pointing at the cold word beside the context meter says what a cold cache means', async ({ app: _app }) => {
  coldThread();
  await waitFor(() => document.querySelector('[data-testid=prompt-cache][data-state=cold]') !== null);
  query<HTMLButtonElement>('[data-testid=context-trigger]').click();
  await waitFor(() => document.querySelector('[data-testid=prompt-cache-cold]') !== null);
  expect(query('[data-testid=prompt-cache-cold]').textContent).toBe(strings.thread.cacheColdNote);
  // The chip beside the ring had no name on hover: the meter's title says it, as its label does.
  expect(query('[data-testid=context-trigger]').title).toContain(strings.thread.cacheChipCold);
});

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
  // The Enter that answered, still held: its repeats reach the emptied box and must not Send now over the compaction.
  await waitFor(() => input().value === '');
  for (let i = 0; i < 3; i++) input().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', repeat: true, bubbles: true, cancelable: true }));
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

test('the dialog takes no held Enter and Enter on the checkbox only ticks it', async ({ app: _app }) => {
  coldThread();
  await write('Read me first');
  await waitFor(() => dialog() !== null);
  // The Enter that sent the message, still held: the focused button must not answer unread.
  const held = new KeyboardEvent('keydown', { key: 'Enter', repeat: true, bubbles: true, cancelable: true });
  query('[data-testid=confirm-ok]').dispatchEvent(held);
  expect(held.defaultPrevented).toBe(true);
  const box = query<HTMLInputElement>('[data-testid=confirm-remember]');
  box.focus();
  box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
  await new Promise((resolve) => setTimeout(resolve, 10));
  expect(dialog()).not.toBeNull();
  expect(box.checked).toBe(true);
  expect(userTexts()).not.toContain('Read me first');
  query<HTMLButtonElement>('[data-testid=confirm-cancel]').click();
  await waitFor(() => dialog() === null);
});

test('typing on or leaving the thread while the core answers sends nothing and keeps every word', async ({ app: _app }) => {
  const client = store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  let gate = new Promise<void>((resolve) => { release = resolve; });
  const capabilities = vi.fn();
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'threads.capabilities') { capabilities(); await gate; }
    return call(method, params);
  });
  coldThread();
  await write('First half');
  await waitFor(() => capabilities.mock.calls.length === 1);
  const field = input();
  field.value = 'First half and the rest';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  release();
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(dialog()).toBeNull();
  expect(input().value).toBe('First half and the rest');
  expect(userTexts()).not.toContain('First half');
  expect(userTexts()).not.toContain('First half and the rest');

  gate = new Promise<void>((resolve) => { release = resolve; });
  coldThread();
  const sent = store.openThread!.messages.length;
  await write('Meant for the trace tab');
  await waitFor(() => capabilities.mock.calls.length === 2);
  const other = store.threads.find(thread => thread.id !== 't-trace' && thread.status === 'idle')!;
  await store.open(other.id);
  release();
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(dialog()).toBeNull();
  expect(store.openThread!.messages.some(message => message.parts.some(part => part.type === 'text' && part.text === 'Meant for the trace tab'))).toBe(false);
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace');
  expect(store.openThread!.messages.length).toBe(sent);
  expect(input().value).toBe('Meant for the trace tab');

  // Away and back to the same thread before the core answered: the send was left, it does not resume.
  gate = new Promise<void>((resolve) => { release = resolve; });
  coldThread();
  await write('Meant for the trace tab');
  await waitFor(() => capabilities.mock.calls.length === 3);
  await store.open(other.id);
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace');
  coldThread();
  release();
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(dialog()).toBeNull();
  expect(store.openThread!.messages.length).toBe(sent);
  expect(input().value).toBe('Meant for the trace tab');

  // Another device changes the thread's agent, account or model meanwhile: the question no longer fits.
  gate = new Promise<void>((resolve) => { release = resolve; });
  coldThread();
  await write('Under the old model');
  await waitFor(() => capabilities.mock.calls.length === 4);
  store.openThread!.selectionVersion = (store.openThread!.selectionVersion ?? 0) + 1;
  release();
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(dialog()).toBeNull();
  expect(store.openThread!.messages.length).toBe(sent);
  expect(input().value).toBe('Under the old model');
});

/** Holds every call of `method` on `client` until the returned release is called. */
function hold(client: NonNullable<typeof store.client>, method: string) {
  const call = client.call.bind(client);
  const calls = vi.fn();
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  vi.spyOn(client, 'call').mockImplementation(async (name, params) => {
    if (name === method) { calls(); await gate; }
    return call(name, params);
  });
  return { calls, release: () => release() };
}

test('while the compaction is asked for, the prompt stays in the box, comes once after it, and an edit is never sent', async ({ app: _app }) => {
  let compact = hold(store.client!, 'threads.compact');
  coldThread();
  await write('Resume the trace tab');
  await waitFor(() => dialog() !== null);
  query<HTMLButtonElement>('[data-testid=confirm-ok]').click();
  await waitFor(() => compact.calls.mock.calls.length === 1);
  // Still in the box, where a reload keeps it, and a second Enter waits for the first.
  expect(input().value).toBe('Resume the trace tab');
  input().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
  await new Promise((resolve) => setTimeout(resolve, 10));
  expect(dialog()).toBeNull();
  expect(userTexts()).not.toContain('Resume the trace tab');
  compact.release();
  await waitFor(() => userTexts().includes('Resume the trace tab') && !store.busy);
  expect(userTexts().filter(text => text === 'Resume the trace tab')).toHaveLength(1);
  expect(input().value).toBe('');

  // Rewritten while the core starts the compaction: the compaction runs, the new words stay unsent.
  vi.restoreAllMocks();
  compact = hold(store.client!, 'threads.compact');
  coldThread();
  const before = compactions();
  await write('Resume the panel');
  await waitFor(() => dialog() !== null);
  query<HTMLButtonElement>('[data-testid=confirm-ok]').click();
  await waitFor(() => compact.calls.mock.calls.length === 1);
  await write('Resume the panel, then the logs');
  compact.release();
  await waitFor(() => compactions() === before + 1 && !store.busy);
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(userTexts()).not.toContain('Resume the panel');
  expect(userTexts()).not.toContain('Resume the panel, then the logs');
  expect(input().value).toBe('Resume the panel, then the logs');
});

test('a compaction another device ran while the question is open is not run again: the message goes as is', async ({ app: _app }) => {
  coldThread();
  const before = compactions();
  await write('Resume after the other device');
  await waitFor(() => dialog() !== null);
  // Another device, same thread, same box and selection: it compacts.
  await store.client!.call('threads.compact', { threadId: 't-trace' });
  await waitFor(() => compactions() === before + 1 && store.openThread?.status === 'idle');
  query<HTMLButtonElement>('[data-testid=confirm-ok]').click();
  await waitFor(() => userTexts().includes('Resume after the other device') && !store.busy);
  expect(compactions()).toBe(before + 1);
});

test('a thread resting in error after a failed turn still asks', async ({ app: _app }) => {
  // A usage limit or a network error, then hours away: the typical cold resume.
  store.openThread!.status = 'error';
  coldThread();
  await write('Try again after the limit');
  await waitFor(() => dialog() !== null);
  query<HTMLButtonElement>('[data-testid=confirm-cancel]').click();
  await waitFor(() => dialog() === null);
  expect(input().value).toBe('Try again after the limit');
});

test.for([['Send as is', 'confirm-alt'], ['Compact, then send', 'confirm-ok']])('%s never overtakes a message queued while the question was open', async ([, button], { app: _app }) => {
  coldThread();
  const before = compactions();
  await write('After the queued one');
  await waitFor(() => dialog() !== null);
  // Another device queued a message on the paused queue meanwhile.
  store.composerStates['t-trace']!.paused = true;
  store.queuePrompt('t-trace', { text: 'Queued meanwhile', attachments: [] });
  query<HTMLButtonElement>(`[data-testid=${button}]`).click();
  await waitFor(() => userTexts().some(text => text.includes('After the queued one')) && !store.busy);
  const all = userTexts().join('\n');
  expect(all.indexOf('Queued meanwhile')).toBeGreaterThan(-1);
  expect(all.indexOf('Queued meanwhile')).toBeLessThan(all.indexOf('After the queued one'));
  // The queue goes first: no compaction is started in front of it.
  expect(compactions()).toBe(before);
});

test('an edit another device opened while the dialog was open never turns the send into a rewind', async ({ app: _app }) => {
  coldThread();
  const before = store.openThread!.messages.length;
  const earlier = store.openThread!.messages.find(message => message.role === 'user')!;
  await write('Same words as the old one');
  await waitFor(() => dialog() !== null);
  // The synced box: same text and pictures, now editing an older message.
  store.composerStates['t-trace']!.editing = earlier.id;
  query<HTMLButtonElement>('[data-testid=confirm-alt]').click();
  await waitFor(() => dialog() === null);
  await new Promise((resolve) => setTimeout(resolve, 30));
  expect(store.openThread!.messages.length).toBe(before);
  expect(input().value).toBe('Same words as the old one');
  store.composerStates['t-trace']!.editing = null;
});

test('a question the agent asked while the dialog was open is not answered with the message', async ({ app: _app }) => {
  coldThread();
  await write('Meant as a new message');
  await waitFor(() => dialog() !== null);
  const answered = vi.spyOn(store, 'answerQuestion');
  store.pendingQuestions = [{ id: 'q-cold', threadId: 't-trace', text: 'Which tab?', options: [], allowText: true, createdAt: Date.now() } as never];
  query<HTMLButtonElement>('[data-testid=confirm-alt]').click();
  await waitFor(() => dialog() === null);
  await new Promise((resolve) => setTimeout(resolve, 30));
  expect(answered).not.toHaveBeenCalled();
  expect(userTexts()).not.toContain('Meant as a new message');
  expect(input().value).toBe('Meant as a new message');
  store.pendingQuestions = [];
});

test('a refused compaction sends nothing and leaves the message in the box', async ({ app: _app }) => {
  const client = store.client!;
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'threads.compact') throw new Error('The agent cannot compact now');
    return call(method, params);
  });
  coldThread();
  const sent = store.openThread!.messages.length;
  await write('Keep me');
  await waitFor(() => dialog() !== null);
  query<HTMLButtonElement>('[data-testid=confirm-ok]').click();
  await waitFor(() => dialog() === null);
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(store.openThread!.messages.length).toBe(sent);
  expect(store.composerStates['t-trace']!.queued).toHaveLength(0);
  expect(input().value).toBe('Keep me');
});

test('leaving for another machine while the core answers or the question is open sends nothing on either', async ({ machines: _machines }) => {
  await waitFor(() => workspace.machines.some(machine => machine.label === 'Builder'));
  const home = workspace.active;
  const builder = workspace.machines.find(machine => machine.label === 'Builder')!.store;
  await waitFor(() => builder.threads.length > 0);
  const capabilities = hold(home.client!, 'threads.capabilities');
  coldThread();
  const before = home.openThread!.messages.length;
  await write('Only for this machine');
  await waitFor(() => capabilities.calls.mock.calls.length === 1);
  await workspace.select(builder, builder.threads[0]!.id);
  await waitFor(() => workspace.active === builder && builder.openThread !== null);
  // Builder's composer is not held by the send waiting on this machine.
  builder.openThread!.context = { tokens: 1_000, window: 200_000, at: Date.now() };
  await write('Built on Builder');
  await waitFor(() => builder.openThread!.messages.some(message => message.parts.some(part => part.type === 'text' && part.text === 'Built on Builder')));
  capabilities.release();
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(dialog()).toBeNull();
  expect(home.composerStates['t-trace']!.text).toBe('Only for this machine');

  // The question already open: the answer comes back to another machine.
  await workspace.select(home, 't-trace');
  await waitFor(() => workspace.active === home && home.openThread?.id === 't-trace');
  coldThread();
  await write('Only for this machine');
  await waitFor(() => dialog() !== null);
  await workspace.select(builder, builder.threads[0]!.id);
  await waitFor(() => workspace.active === builder);
  query<HTMLButtonElement>('[data-testid=confirm-alt]').click();
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(home.openThread!.messages.length).toBe(before);
  expect(builder.openThread!.messages.some(message => message.parts.some(part => part.type === 'text' && part.text === 'Only for this machine'))).toBe(false);
  expect(home.composerStates['t-trace']!.text).toBe('Only for this machine');
});

test('a message held behind a failed compaction says why, and a new send leaves it held', async ({ app: _app }) => {
  const state = store.composerStates['t-trace'] ??= { text: '', attachments: [], queued: [], sending: false, paused: false };
  state.queued = [{ id: 'held-after-compact', text: 'Meant for the summary', attachments: [], afterCompaction: 'turn-compact',
    request: { id: 'held-after-compact', choice: null, queuedAt: Date.now(), failed: COMPACTION_FAILED } }];
  state.paused = true;
  await waitFor(() => document.querySelector('[data-testid=composer-outbox-failed]') !== null);
  expect(query('[data-testid=composer-outbox-failed]').textContent).toBe(fill(strings.composer.outboxFailed, { reason: strings.composer.coldFailed }));
  await write('Something else');
  await new Promise((resolve) => setTimeout(resolve, 30));
  expect(userTexts()).not.toContain('Meant for the summary');
  expect(store.composerStates['t-trace']!.queued[0]!.request?.failed).toBe(COMPACTION_FAILED);
});

test('Send now on the message waiting for the compaction stops the compaction and sends it as is', async ({ app: _app }) => {
  coldThread();
  await write('Do not wait for the summary');
  await waitFor(() => dialog() !== null);
  query<HTMLButtonElement>('[data-testid=confirm-ok]').click();
  await waitFor(() => input().value === '' && store.composerStates['t-trace']!.queued.length === 1);
  const compaction = store.openThread!.turns.findLast(turn => turn.execution?.operation === 'compact')!;
  const waiting = store.composerStates['t-trace']!.queued[0]!.id;
  const calls = vi.spyOn(store.client!, 'call');
  // A fresh press of Enter in the empty box, not a repeat: Send now.
  input().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
  await waitFor(() => userTexts().includes('Do not wait for the summary') && !store.busy);
  expect(store.openThread!.turns.find(turn => turn.id === compaction.id)?.status).toBe('stopped');
  // The put names the message the click was for, so a hold that crossed it is lifted on that one only.
  expect(calls.mock.calls.some(([method, params]) => method === 'composer.put' && (params as { sendNowFor?: string }).sendNowFor === waiting)).toBe(true);
});
