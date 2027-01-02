import { afterEach, beforeAll, expect, onTestFinished, vi } from 'vitest';
import { setExperiment } from '../lib/experiments';
import { test as fixtureTest } from '../test/fake-client';
import { flushSync, mount, unmount } from 'svelte';
import { RpcErrorCode, SECRET_PASTE_BATCH_LIMIT, type RpcParams } from '@boite/contracts';
import App from '../App.svelte';
import { FakeClient } from '../lib/fake-client';
import { fakeCore } from '../lib/fake-client/coordination';
import { recordContactDelivery } from '../lib/fake-client/contact-hold';
import { TestComposerCore } from '../test/composer-core';
import { RpcFailure } from '../lib/client';
import { runCommand } from '../lib/commands.svelte';
import { archiveThread } from '../lib/archive';
import { undo } from '../lib/undo.svelte';
import { actionNotice } from '../lib/action-notice.svelte';
import { latest } from '../lib/latest.svelte';
import { defaultPrefs, PREFS_STORAGE_KEY, STASH_STORAGE_KEY } from '../lib/prefs';
import { Store, store } from '../lib/store.svelte';
import { repliesOf, sendAnswer, TYPING_PAUSE_MS } from '../lib/question-reply.svelte';
import { closeTour } from '../lib/onboarding.svelte';
import { freshWork, work, WORK_STORAGE_KEY } from '../lib/work-prefs.svelte';
import { followRead } from '../lib/draft-attachments';
import { retryTurn } from '../lib/composer-edit';
import { fill, strings } from '../lib/strings';
import { phoneWidth } from '../test/phone-width';
import { AgentsView } from '../lib/agents.svelte';
import { lose } from '../test/lost';

/**
 * The three composer keys, on the whole app over the in-memory fake: Ctrl+Enter
 * sends in place (or opens the next draft from a draft), ArrowUp walks this thread's sent prompts, and
 * Ctrl+Shift+S puts the text aside and takes it back. Then the reasoning chip, which
 * carries the level the picker used to hide.
 */

let running: Record<string, unknown> | null = null;

let queueCore: TestComposerCore;

const test = fixtureTest.extend<{ app: void; queueApp: void }>({
  // oxlint-disable-next-line no-empty-pattern -- Vitest reads fixture dependencies from this pattern
  app: async ({}, use) => {
    await mountOnFake();
    await use();
  },
  // oxlint-disable-next-line no-empty-pattern -- Vitest reads fixture dependencies from this pattern
  queueApp: async ({}, use) => {
    queueCore = new TestComposerCore();
    await mountOnFake(0, undefined, queueCore);
    await use();
  },
});

// A mochi's page is fetched when it opens: a cold worker compiles it for longer than a scenario waits.
beforeAll(async () => { await import('./agents/AgentsLayout.svelte'); }, 120_000);

const previewReference = { id: 'composer-element', url: 'https://example.test', selector: '#save', text: 'Save', bounds: { x: 0, y: 0, width: 80, height: 30 } };

test('the context ring stays clickable without a reading and below the text threshold', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => !store.busy);
  for (const tokens of [null, 138_000, 140_000]) {
    store.openThread!.context = tokens === null ? null : { tokens, window: 200_000, at: Date.now() };
    flushSync();
    const trigger = document.querySelector<HTMLButtonElement>('[data-testid=context-trigger]');
    expect(trigger).not.toBeNull();
    expect(trigger!.querySelector('.ring')).not.toBeNull();
    expect(trigger!.querySelector('.percent')?.textContent ?? '').toBe(tokens === 140_000 ? '30% context left' : '');
    trigger!.click();
    await waitFor(() => document.querySelector('[data-testid=context-popup]') !== null);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    await waitFor(() => document.querySelector('[data-testid=context-popup]') === null);
  }
});

test('a message in a right-to-left language starts at the right of the box, its paint with it', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => !store.busy);
  expect(document.querySelector('[data-testid=composer-input]')?.getAttribute('dir')).toBe('auto');
  const paint = document.querySelector('[data-testid=composer-highlight] .input-paint');
  if (paint) expect(paint.getAttribute('dir')).toBe('auto');
});

test('preview mentions insert at the caret inside prose and keep identical labels distinct', async ({ app: _app }) => {
  await openIdle('t-trace');
  await type('Change this please');
  input().setSelectionRange(7, 11);
  input().dispatchEvent(new MouseEvent('click', { bubbles: true }));
  store.addPreviewReference('t-trace', previewReference);
  await waitFor(() => input().value === 'Change @Save please');
  expect(query('[data-testid="composer"] .input-wrap [data-testid="preview-reference"]').textContent).toBe('@Save');
  input().setSelectionRange(input().value.length, input().value.length);
  input().dispatchEvent(new MouseEvent('click', { bubbles: true }));
  store.addPreviewReference('t-trace', { ...previewReference, id: 'other-element', selector: '#other' });
  await waitFor(() => input().value === 'Change @Save please @Save');
  expect(store.composerStates['t-trace']!.previewReferences?.map(ref => ref.id)).toEqual(['composer-element', 'other-element']);
  await type('Change @Save please');
  expect(store.composerStates['t-trace']!.previewReferences?.map(ref => ref.id)).toEqual(['composer-element']);
  await type('Change @Sav please');
  expect(store.composerStates['t-trace']!.previewReferences).toEqual([]);
});

test('an intact preview mention never opens file completion, while editing it restores file completion', async ({ app: _app }) => {
  await openIdle('t-trace');
  const call = vi.spyOn(store.client!, 'call');
  store.addPreviewReference('t-trace', previewReference);
  await waitFor(() => input().value === '@Save');
  input().focus();
  for (const at of [2, 5]) {
    input().setSelectionRange(at, at);
    input().dispatchEvent(new MouseEvent('click', { bubbles: true }));
    await new Promise(resolve => setTimeout(resolve, 90));
    expect(mentionMenu()).toBeNull();
    expect(call.mock.calls.filter(([method]) => method === 'projects.files')).toEqual([]);
  }
  await type('@Sav');
  expect(store.composerStates['t-trace']!.previewReferences).toEqual([]);
  await waitFor(() => call.mock.calls.some(([method]) => method === 'projects.files'));
  expect(mentionMenu()).not.toBeNull();
});

test('preview references survive queuing and a failed drain, and stashing refuses without changing the draft', async ({ queueApp: _app }) => {
  await openIdle('t-trace');
  await type('Change the selected control');
  store.addPreviewReference('t-trace', previewReference);
  const reference = store.composerStates['t-trace']!.previewReferences![0]!;
  await waitFor(() => input().value.endsWith('@Save'));
  input().focus();
  press('s', { ctrlKey: true, shiftKey: true });
  expect(store.error).toContain('cannot be stashed');
  expect(input().value).toBe('Change the selected control @Save');
  expect(store.composerStates['t-trace']?.previewReferences).toEqual([reference]);
  queueCore.start.mockRejectedValue(new Error('Preview delivery refused'));
  store.composerStates['t-trace']!.paused = true;
  store.openThread!.status = 'running';
  await new Promise(resolve => setTimeout(resolve, 0));
  press('Enter');
  await waitFor(() => store.composerStates['t-trace']?.queued.length === 1);
  expect(store.composerStates['t-trace']!.queued[0]!.previewReferences).toEqual([reference]);
  expect(store.composerStates['t-trace']!.previewReferences).toEqual([]);
  await waitFor(() => !!store.composerStates['t-trace']?.queued[0]?.request?.failed);
  expect(queueCore.start).toHaveBeenCalledWith(expect.objectContaining({ prompt: 'Change the selected control @Save', previewReferences: [reference] }));
  expect(store.composerStates['t-trace']!.queued[0]!.previewReferences).toEqual([reference]);
  input().focus(); press('ArrowUp');
  await waitFor(() => input().value === 'Change the selected control @Save');
  expect(store.composerStates['t-trace']!.previewReferences).toEqual([reference]);
});

test('preview references remain after refused activity commands and return with recalled sent prompts', async ({ app: _app }) => {
  await openIdle('t-trace');
  await type('/goal Change the control');
  store.addPreviewReference('t-trace', previewReference);
  await waitFor(() => input().value.endsWith('@Save'));
  input().focus(); press('Enter');
  await waitFor(() => !!store.error?.includes('references cannot be used'));
  // The command left the box as it went; refused, it comes back with its reference.
  await waitFor(() => store.composerStates['t-trace']!.previewReferences?.length === 1);
  expect(input().value).toBe('/goal Change the control @Save');
  await send('Change the control @Save');
  expect(store.composerStates['t-trace']!.previewReferences).toEqual([]);
  expect(query('[data-role="user"] [data-testid="preview-reference"]').textContent).toBe('@Save');
  input().focus(); press('ArrowUp');
  await waitFor(() => input().value === 'Change the control @Save');
  expect(store.composerStates['t-trace']!.previewReferences?.[0]?.id).toBe(previewReference.id);
  await type('Change the control');
  await waitFor(() => !document.querySelector('[data-testid="composer"] [data-testid="preview-reference"]'));
  expect(input().value).toBe('Change the control');
});

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  window.localStorage.clear();
  // Each test's fake numbers its questions from one again, on the same store.
  const replies = repliesOf(store);
  for (const pause of replies.pauses.values()) clearTimeout(pause);
  Object.assign(replies, { picks: {}, ignored: {}, docked: null, chosen: null, waiting: {}, typing: {}, pauses: new Map() });
  // The device's work record is module state: the next test starts with no record.
  work.load();
  vi.restoreAllMocks();
});

/** Opens `threadId` and waits until the store is done loading it. */
async function openIdle(threadId: string): Promise<void> {
  await store.open(threadId);
  await waitFor(() => !store.busy);
}

/** A touch keyboard: only `(pointer: coarse)` answers yes, until the afterEach restores the mocks. */
function touchKeyboard(): void {
  vi.spyOn(window, 'matchMedia').mockImplementation(media => Object.assign(new EventTarget(), {
    media, matches: media === '(pointer: coarse)', onchange: null, addListener() {}, removeListener() {},
  }) as unknown as MediaQueryList);
}

/** A codec that takes 5 ms a picture and brings each to 100 KB; the afterEach restores it, a test may sooner. */
async function slowCodec() {
  const { browserCodec } = await import('../lib/image-prepare');
  return vi.spyOn(browserCodec, 'decode').mockImplementation(async () => ({
    width: 1170, height: 2532, hasAlpha: () => false, close() {},
    async encode(_width, _height, mimeType) {
      await new Promise((resolve) => setTimeout(resolve, 5));
      return new Blob([new Uint8Array(100 * 1024)], { type: mimeType });
    }
  }));
}

async function waitFor(check: () => boolean, attempts = 400): Promise<void> {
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

function input(): HTMLTextAreaElement {
  return query<HTMLTextAreaElement>('[data-testid=composer-input]');
}

/** A key on whatever holds the focus; false back means something took it. */
function press(key: string, init: KeyboardEventInit = {}): boolean {
  const target = document.activeElement ?? document.body;
  return target.dispatchEvent(
    new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init })
  );
}

/** Type into the composer the way a user does, then let the effects settle. */
async function type(text: string): Promise<void> {
  const field = input();
  field.focus();
  field.value = text;
  field.dispatchEvent(new Event('input', { bubbles: true }));
  await new Promise((resolve) => setTimeout(resolve, 0));
}

async function mountOnFake(delayMs?: number, missing?: string[], composerState?: TestComposerCore): Promise<void> {
  window.history.replaceState(null, '', `/?fake=1&open=recent${missing ? `&missing=${missing.join(',')}` : ''}`);
  const target = document.createElement('div');
  document.body.appendChild(target);
  // The store is a singleton: the previous test's thread and its draft would
  // otherwise stand, and a boot that already has one opens nothing.
  store.page = 'chat';
  store.visible = true;
  store.booted = false;
  store.composerStates = {};
  store.openThread = null;
  store.draft = null;
  // The tour would be up over the composer on a device that has not seen it.
  closeTour();
  running = mount(App, { target });
  await waitFor(() => store.booted && store.openThread !== null
    && target.querySelector('[data-testid=composer-input]') !== null
    && target.querySelector('[data-testid=sidebar], [data-testid=mobile-header]') !== null, 4_000);
  if (delayMs !== undefined) { store.attach(new FakeClient({ delayMs, ...(missing ? { missing } : {}), ...(composerState ? { composerState } : {}) })); await store.connect(); }
}

/** One finished turn on the thread that is open, sent from the composer. */
async function send(prompt: string): Promise<void> {
  await waitFor(() => !store.busy);
  const before = store.openThread?.messages.length ?? 0;
  await type(prompt);
  input().focus();
  press('Enter');
  await waitFor(() => (store.openThread?.messages.length ?? 0) >= before + 2 && !store.busy);
}

/** Set up an agent question without starting the composer's typing pause. */
async function openQuestionReply(): Promise<void> {
  await openIdle('t-trace');
  expect(await store.send('check this [ask]')).toBe(true);
  await waitFor(() => !store.busy && document.querySelector('[data-testid=composer-reply]') !== null);
}

test.for([false, true])('editing replaces the sent message and later turns without leaving the thread (Ctrl: %s)', async (ctrlKey, { app: _app }) => {
  await store.open('t-trace');
  await send('original request');
  const original = store.openThread!.messages.findLast(message => message.role === 'user')!;
  const kept = store.openThread!.messages.slice(0, store.openThread!.messages.indexOf(original)).map(message => message.id);
  await send('later request');
  const removed = store.openThread!.messages.filter(message => !kept.includes(message.id)).map(message => message.id);
  const row = Array.from(document.querySelectorAll('[data-testid=message][data-role=user]')).find(row => row.querySelector('[data-testid=text-part]')?.textContent === 'original request')!;
  row.querySelector<HTMLButtonElement>('[data-testid=message-edit]')!.click();
  await waitFor(() => input().value === 'original request');
  expect(document.querySelector('[data-testid=composer-editing]')).not.toBeNull();
  await type('changed request');
  input().focus();
  press('Enter', { ctrlKey });
  await waitFor(() => !store.busy && input().value === '');
  const updated = await store.client!.call('threads.get', { threadId: 't-trace' });
  expect(updated.messages.slice(0, kept.length).map(message => message.id)).toEqual(kept);
  expect(updated.messages.some(message => removed.includes(message.id))).toBe(false);
  expect(updated.messages.filter(message => message.role === 'user').at(-1)?.parts).toEqual([{ type: 'text', text: 'changed request' }]);
  expect(store.openThread?.id).toBe('t-trace');
  expect(store.draft).toBeNull();
});

test('a /redo sent instead of an edit drops the edit: the next prompt is a fresh send', async ({ app: _app }) => {
  await store.open('t-trace');
  await send('original request');
  const row = Array.from(document.querySelectorAll('[data-testid=message][data-role=user]')).find(row => row.querySelector('[data-testid=text-part]')?.textContent === 'original request')!;
  row.querySelector<HTMLButtonElement>('[data-testid=message-edit]')!.click();
  await waitFor(() => input().value === 'original request');
  await type('/redo');
  input().focus();
  press('Enter');
  await waitFor(() => input().value === '');
  expect(store.composerStates['t-trace']?.editing ?? null).toBeNull();
  expect(document.querySelector('[data-testid=composer-editing]')).toBeNull();
});

test('a turn that starts during editing does not silently turn the edit into a queued resend', async ({ app: _app }) => {
  await store.open('t-trace');
  await send('original request');
  const row = Array.from(document.querySelectorAll('[data-testid=message][data-role=user]')).find(row => row.querySelector('[data-testid=text-part]')?.textContent === 'original request')!;
  row.querySelector<HTMLButtonElement>('[data-testid=message-edit]')!.click();
  await waitFor(() => input().value === 'original request');
  await type('changed request');
  const messageId = store.composerStates['t-trace']!.editing;
  await store.client!.call('turns.start', { threadId: 't-trace', prompt: '[question] another client started this turn' });
  await waitFor(() => store.openThread?.status === 'waiting');
  input().focus(); press('Enter');
  await waitFor(() => !store.composerStates['t-trace']!.sending);
  expect(store.composerStates['t-trace']!.editing).toBe(messageId);
  expect(store.composerStates['t-trace']!.queued).toEqual([]);
  expect(input().value).toBe('changed request');
  expect(store.openThread!.messages.some(message => message.id === messageId)).toBe(true);
  // What the refused edit hid is back on screen, and its replacement is gone.
  expect(userBubbles()).toContain('original request');
  expect(userBubbles()).not.toContain('changed request');
});

/** The words of every user bubble on screen, top to bottom. */
function userBubbles(): string[] {
  return Array.from(document.querySelectorAll('[data-testid=message][data-role=user] [data-testid=text-part]')).map(part => part.textContent ?? '');
}

test('an edit replaces the message on screen before the core rewinds', async ({ app: _app }) => {
  await store.open('t-trace');
  await send('original request');
  await send('later request');
  const kept = userBubbles().slice(0, -2);
  const client = store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'threads.rewind') await gate;
    return call(method, params);
  });
  const row = Array.from(document.querySelectorAll('[data-testid=message][data-role=user]')).find(row => row.querySelector('[data-testid=text-part]')?.textContent === 'original request')!;
  row.querySelector<HTMLButtonElement>('[data-testid=message-edit]')!.click();
  await waitFor(() => input().value === 'original request');
  await type('changed request');
  input().focus(); press('Enter');
  // The core has not answered: the old prompt and what followed are gone, the new one shows, the box is empty.
  await waitFor(() => userBubbles().at(-1) === 'changed request');
  expect(userBubbles()).toEqual([...kept, 'changed request']);
  expect(input().value).toBe('');
  release();
  await waitFor(() => !store.busy && !store.composerStates['t-trace']!.sending && store.openThread!.messages.at(-1)?.role === 'assistant');
  expect(userBubbles()).toEqual([...kept, 'changed request']);
});

test('an edit submitted before navigation replaces the original thread on its owning machine', async ({ app: _app }) => {
  await store.open('t-trace');
  await send('original request');
  const message = store.openThread!.messages.findLast(message => message.role === 'user')!;
  store.startEdit('t-trace', message);
  await type('changed request');
  const rewind = store.rewind.bind(store);
  let release!: () => void;
  const paused = new Promise<void>(resolve => { release = resolve; });
  vi.spyOn(store, 'rewind').mockImplementation(async (...args) => { await paused; return rewind(...args); });
  input().focus(); press('Enter');
  await waitFor(() => store.composerStates['t-trace']!.sending);
  await store.open('t-descriptors');
  const before = await store.client!.call('threads.get', { threadId: 't-descriptors' });
  release();
  await waitFor(() => !store.composerStates['t-trace']!.sending);
  const after = await store.client!.call('threads.get', { threadId: 't-descriptors' });
  expect(after.messages).toEqual(before.messages);
  const original = await store.client!.call('threads.get', { threadId: 't-trace' });
  expect(original.messages.some(item => item.id === message.id)).toBe(false);
  expect(original.messages.filter(item => item.role === 'user').at(-1)?.parts).toEqual([{ type: 'text', text: 'changed request' }]);
  expect(store.openThread?.id).toBe('t-descriptors');
});

test('Ctrl+Enter sends without leaving an existing thread, and opens the next draft only from a draft', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  const thread = store.openThread;
  if (!thread) throw new Error('no open thread');
  const before = store.threads.length;

  await type('Send this one and stay in the thread');
  input().focus();
  expect(press('Enter', { ctrlKey: true })).toBe(false);

  await waitFor(() => !store.composerStates['t-trace']!.sending && input().value === '');
  expect(store.openThread?.id).toBe('t-trace');
  expect(store.draft).toBeNull();
  // The prompt went into the thread it was typed in, and no thread was created.
  expect(store.threads.length).toBe(before);
  const sentTo = await store.client?.call('threads.get', { threadId: 't-trace' });
  expect(sentTo?.messages.filter((m) => m.role === 'user').at(-1)?.parts).toEqual([
    { type: 'text', text: 'Send this one and stay in the thread' }
  ]);

  query<HTMLButtonElement>('[data-testid=new-thread]').click();
  await waitFor(() => store.draft !== null && store.openThread === null);
  // Start a draft explicitly, then check Ctrl+Enter preserves its resolved picker values.
  expect(store.draft?.projectId).toBe(thread.projectId);
  const choice = store.defaultChoice();
  expect(choice).toMatchObject({ providerId: thread.providerId, accountId: thread.accountId, model: thread.model, permissionMode: thread.permissionMode });
  expect(input().value).toBe('');
  await waitFor(() => document.activeElement === input());

  // The same key on that draft: the thread is created first, then the next draft.
  await type('And one more thread');
  input().focus();
  press('Enter', { ctrlKey: true });
  await waitFor(() => store.threads.length === before + 1);
  await waitFor(() => store.draft !== null && store.openThread === null);
  expect(store.threads.at(-1)?.title).toBe('And one more thread');
  expect(store.draft?.projectId).toBe(thread.projectId);
  expect(store.defaultChoice()).toEqual(choice);
});

test('keys typed while Ctrl+Enter sends a draft go to the next draft, not into the sent thread', async () => {
  await mountOnFake(40);
  query<HTMLButtonElement>('[data-testid=new-thread]').click();
  await waitFor(() => store.draft !== null && store.openThread === null);
  const before = store.threads.length;
  await type('MARKONE');
  input().focus();
  press('Enter', { ctrlKey: true });
  // Typed at once: these land while the thread is still being created.
  await type('ZEBRA after send');
  await waitFor(() => store.threads.length === before + 1);
  await waitFor(() => store.draft !== null && store.openThread === null && !Object.values(store.composerStates).some(state => state.sending));
  const sent = store.threads.find(thread => thread.title === 'MARKONE');
  expect(sent).toBeDefined();
  expect(input().value).toBe('ZEBRA after send');
  expect(store.composerStates[sent!.id]?.text ?? '').toBe('');
});

test('Ctrl+N pressed while a draft is still being sent opens the next draft, and the keys typed go there', async () => {
  await mountOnFake(40);
  query<HTMLButtonElement>('[data-testid=new-thread]').click();
  await waitFor(() => store.draft !== null && store.openThread === null);
  const before = store.threads.length;
  await type('load 1');
  input().focus();
  press('Enter');
  press('n', { ctrlKey: true });
  await type('b');
  await type('burst 2');
  await waitFor(() => store.threads.length === before + 1 && !Object.values(store.composerStates).some(state => state.sending));
  const sent = store.threads.find(thread => thread.title === 'load 1');
  expect(sent).toBeDefined();
  expect(store.openThread).toBeNull();
  expect(input().value).toBe('burst 2');
  expect(store.composerStates[sent!.id]?.text ?? '').toBe('');
});

test('a click on Send while typed keys are still landing sends the whole message, not its start', async ({ app: _app }) => {
  await openIdle('t-trace');
  const send = vi.spyOn(store, 'send');
  await type('AAAA BBBB');
  await waitFor(() => !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
  query<HTMLButtonElement>('[data-testid=composer-send]').click();
  // The webview delivers the keys it held back after the click.
  await type('AAAA BBBB CCCC');
  await type('AAAA BBBB CCCC DDDD');
  await waitFor(() => send.mock.calls.length === 1);
  expect(send.mock.calls[0]![0]).toBe('AAAA BBBB CCCC DDDD');
  await waitFor(() => input().value === '');
});

test('a click on Send is not lost when another conversation opens before the typed keys settled', async ({ app: _app }) => {
  // A new conversation left for another by a click, then a thread left by the app's own shortcut.
  for (const leave of ['click', 'shortcut']) {
    if (leave === 'click') {
      query<HTMLButtonElement>('[data-testid=new-thread]').click();
      await waitFor(() => store.draft !== null);
    } else await openIdle('t-trace');
    const draft = store.draft?.id;
    const create = vi.spyOn(store, 'createThread'), send = vi.spyOn(store, 'send');
    await type(`left by ${leave}`);
    await waitFor(() => !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
    query<HTMLButtonElement>('[data-testid=composer-send]').click();
    if (leave === 'click') {
      query('[data-testid=new-thread]').dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }));
      query<HTMLButtonElement>('[data-testid=new-thread]').click();
    } else press('n', { ctrlKey: true });
    await waitFor(() => store.draft !== null && store.draft.id !== draft);
    await waitFor(() => send.mock.calls.length === 1);
    expect(send.mock.calls[0]![0]).toBe(`left by ${leave}`);
    expect(create).toHaveBeenCalledTimes(leave === 'click' ? 1 : 0);
    expect(input().value).toBe('');
    create.mockRestore(); send.mockRestore();
  }
});

test('New conversation on an empty draft gives the keyboard back to the box, so Enter never opens another one', async ({ app: _app }) => {
  const button = query<HTMLButtonElement>('[data-testid=new-thread]');
  button.click();
  await waitFor(() => store.draft !== null && document.activeElement === input());
  const draft = store.draft!.id;
  button.focus();
  button.click();
  await waitFor(() => document.activeElement === input());
  expect(store.draft!.id).toBe(draft);
});

test('Ctrl+Z in the box an archive left the keyboard in brings the conversation back, and after typing undoes the text', async ({ app: _app }) => {
  await openIdle('t-trace');
  await archiveThread(store, 't-trace');
  await waitFor(() => undo.current !== null && document.activeElement === input());
  press('z', { ctrlKey: true });
  await waitFor(() => store.openThread?.id === 't-trace');
  expect(undo.current).toBeNull();

  await archiveThread(store, 't-trace');
  await waitFor(() => undo.current !== null && document.activeElement === input());
  await new Promise(resolve => setTimeout(resolve, 5));
  await type('typed since');
  press('z', { ctrlKey: true });
  expect(input().value).toBe('');
  expect(undo.current).not.toBeNull();
  // Nothing typed is left to undo: the next one is the archive's.
  press('z', { ctrlKey: true });
  await waitFor(() => store.openThread?.id === 't-trace');
});

test('a conversation deleted then restored by Undo comes back with its unsent text, which the core kept', async ({ queueApp: _app }) => {
  await openIdle('t-trace');
  await type('unsent words');
  const saved = async () => (await store.client!.call('composer.get', { section: 'inputs', id: 't-trace' })).value?.input.text;
  await expect.poll(saved).toBe('unsent words');
  const put = vi.spyOn(store.client!, 'call');
  await store.removeThread('t-trace');
  await new Promise(resolve => setTimeout(resolve, 50));
  expect(put.mock.calls.filter(([method, params]) => method === 'composer.put' && (params as RpcParams<'composer.put'>).id === 't-trace')).toEqual([]);
  expect(await saved()).toBe('unsent words');
  await store.restoreDeletedThread('t-trace');
  await store.open('t-trace');
  await waitFor(() => input().value === 'unsent words');
});

test('on a touch keyboard Enter writes a new line and only the button sends', async ({ app: _app }) => {
  touchKeyboard();
  await openIdle('t-trace');
  const send = vi.spyOn(store, 'send');
  await type('first line');
  input().focus();
  // Not prevented, so the browser writes its newline; jsdom has no such default to check.
  expect(press('Enter')).toBe(true);
  await new Promise(resolve => setTimeout(resolve, 10));
  expect(send).not.toHaveBeenCalled();
  await waitFor(() => !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
  query<HTMLButtonElement>('[data-testid=composer-send]').click();
  await waitFor(() => send.mock.calls.length === 1);
  await new Promise(resolve => setTimeout(resolve, 90));
  expect(send).toHaveBeenCalledTimes(1);
  expect(send.mock.calls[0]![0]).toBe('first line');
});

test('a click on the card beside the field or between the chips puts the caret in the field', async ({ app: _app }) => {
  await openIdle('t-trace');
  const card = query<HTMLElement>('[data-testid=composer]');
  for (const target of [card, query<HTMLElement>('[data-composer-bar]')]) {
    card.focus();
    const press = new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 });
    target.dispatchEvent(press);
    expect(press.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(input());
  }
  // A chip keeps its own press.
  card.focus();
  const chip = query<HTMLElement>('[data-composer-bar] button');
  const press = new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 0 });
  chip.dispatchEvent(press);
  expect(press.defaultPrevented).toBe(false);
  expect(document.activeElement).toBe(card);
});

test('the card the script focuses on a touch screen lights its ring only after a key, never after a tap', async ({ app: _app }) => {
  await openIdle('t-trace');
  const card = query<HTMLElement>('[data-testid=composer]');
  // A tap anywhere, then the script focus a touch screen gives the card: the browser counted it as keyboard focus.
  document.body.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  card.focus();
  flushSync();
  expect(card.classList.contains('keys')).toBe(false);
  document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true }));
  flushSync();
  expect(card.classList.contains('keys')).toBe(true);
  document.body.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  flushSync();
  expect(card.classList.contains('keys')).toBe(false);
});

test('ArrowUp recalls the sent prompts of this thread and ArrowDown comes back', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);

  await send('the older one');
  await send('the newer one');
  await waitFor(() => input().value === '');

  input().focus();
  expect(press('ArrowUp')).toBe(false);
  await waitFor(() => input().value === 'the newer one');
  // The caret sits at the end of what was recalled.
  expect(input().selectionStart).toBe('the newer one'.length);

  press('ArrowUp');
  await waitFor(() => input().value === 'the older one');

  // One older again is the prompt the thread was seeded with.
  press('ArrowUp');
  await waitFor(() => input().value === 'What does the trace tab need from the core?');
  // Nothing older: the oldest stays, and the caret does not run off.
  press('ArrowUp');
  expect(input().value).toBe('What does the trace tab need from the core?');

  press('ArrowDown');
  await waitFor(() => input().value === 'the older one');
  press('ArrowDown');
  await waitFor(() => input().value === 'the newer one');
  // Past the newest the composer is empty again.
  press('ArrowDown');
  expect(input().value).toBe('');
  // And past that, ArrowDown is the caret's own key once more.
  expect(press('ArrowDown')).toBe(true);

  // Typing leaves recall, so the next ArrowUp starts from the most recent.
  await type('something of my own');
  expect(press('ArrowUp')).toBe(true);
  expect(input().value).toBe('something of my own');
  await type('');
  press('ArrowUp');
  await waitFor(() => input().value === 'the newer one');
});

test('Ctrl+S folds the sidebar without stashing, and Ctrl+Shift+S stashes and restores the composer', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);

  await type('a prompt I am not ready to send');
  input().focus();
  const collapsed = store.sidebarCollapsed;
  expect(press('s', { ctrlKey: true })).toBe(false);
  expect(store.sidebarCollapsed).toBe(!collapsed);
  expect(input().value).toBe('a prompt I am not ready to send');
  expect(window.localStorage.getItem(STASH_STORAGE_KEY)).toBeNull();
  expect(press('s', { ctrlKey: true, shiftKey: true })).toBe(false);

  expect(input().value).toBe('');
  expect(JSON.parse(window.localStorage.getItem(STASH_STORAGE_KEY) ?? 'null')).toEqual({
    't-trace': 'a prompt I am not ready to send'
  });
  // A toast says where the text went, and its button gives it back.
  expect(actionNotice.current).toMatchObject({ title: 'Text stashed', detail: 'Ctrl+Shift+S in an empty box brings it back.' });
  actionNotice.take();
  expect(input().value).toBe('a prompt I am not ready to send');
  press('s', { ctrlKey: true, shiftKey: true });
  expect(input().value).toBe('');

  // The empty composer takes it back, and the stash is spent.
  input().focus();
  press('s', { ctrlKey: true, shiftKey: true });
  expect(input().value).toBe('a prompt I am not ready to send');
  expect(input().selectionStart).toBe('a prompt I am not ready to send'.length);
  expect(window.localStorage.getItem(STASH_STORAGE_KEY)).toBeNull();

  // The browser's own save dialog stays shut wherever the focus is.
  input().blur();
  expect(press('s', { ctrlKey: true, shiftKey: true })).toBe(false);
});

test('a second text set aside goes under the first, and both come back', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  for (const text of ['the first idea', 'the second idea']) {
    await type(text);
    press('s', { ctrlKey: true, shiftKey: true });
    expect(input().value).toBe('');
  }
  press('s', { ctrlKey: true, shiftKey: true });
  expect(input().value).toBe('the first idea\n\nthe second idea');
  expect(window.localStorage.getItem(STASH_STORAGE_KEY)).toBeNull();
});

test('the palette\'s Stash row stashes and restores the composer like its chord', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  await type('set aside from the palette');
  runCommand(store, 'stash', false);
  await waitFor(() => input().value === '');
  expect(JSON.parse(window.localStorage.getItem(STASH_STORAGE_KEY) ?? 'null')).toEqual({ 't-trace': 'set aside from the palette' });
  runCommand(store, 'stash', false);
  await waitFor(() => input().value === 'set aside from the palette');
  expect(window.localStorage.getItem(STASH_STORAGE_KEY)).toBeNull();
});

/** The model chip's popover: open it, then find a row (the chip's provider opens on its list). */
function inPicker(testid: string): HTMLElement | null {
  if (!document.querySelector('[data-testid=composer-picker-menu]')) {
    document.querySelector<HTMLElement>('[data-testid=composer-picker]')?.click();
    flushSync();
  }
  return document.querySelector<HTMLElement>(`[data-testid=${testid}]`);
}

/** The "+" holds attach, mention, commands and the worktree switch: open it, then find the item. */
function plusItem(testid: string): HTMLElement | null {
  if (!document.querySelector('[data-testid=composer-options-sheet]')) {
    document.querySelector<HTMLElement>('[data-testid=composer-options]')?.click();
    flushSync();
  }
  return document.querySelector<HTMLElement>(`[data-testid=${testid}]`);
}

/** The effort chip beside the model chip, or null while the model offers no scale. */
function effortChip(): HTMLElement | null {
  return document.querySelector<HTMLElement>('[data-testid=composer-effort]');
}

/** Opens the effort chip's slider. */
async function openEffort(): Promise<void> {
  if (!document.querySelector('[data-testid=composer-effort-menu]')) effortChip()!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-effort-menu]') !== null);
}

/** The levels the open slider draws a dot for, in order. */
function effortRows(): (string | null)[] {
  return Array.from(document.querySelectorAll('[data-testid=composer-effort-menu] [data-dot]')).map((el) =>
    el.getAttribute('data-dot')
  );
}

/** The word a chip reads at rest, its icons aside. */
function chipText(testid: string): string | null {
  return document.querySelector(`[data-testid=${testid}]`)?.textContent?.trim() ?? null;
}

async function openDraft(): Promise<void> {
  query<HTMLButtonElement>('[data-testid=new-thread]').click();
  await waitFor(() => store.draft !== null);
  await waitFor(() => query('[data-testid=composer-picker]').textContent?.includes('Opus 5.6') === true);
  // The built-in default shows its scale before discovery; wait for the account's own catalog.
  await waitFor(() => { const choice = store.defaultChoice(); return !!choice && store.modelsOf(choice.providerId, choice.accountId).length > 0; });
}

test('the reasoning chip reads the model default level and saves the pick on the open thread', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  // The thread runs the echo model, whose scale is two levels with high as its default.
  expect(store.openThread?.effort).toBeNull();
  await waitFor(() => effortChip() !== null);
  expect(chipText('composer-effort')).toBe('Effort High');

  const update = vi.spyOn(store, 'update');
  await openEffort();
  expect(effortRows()).toEqual(['low', 'high']);

  query<HTMLButtonElement>('[data-testid=composer-effort-menu] [data-value=low]').click();
  await waitFor(() => store.openThread?.effort === 'low');
  expect(update).toHaveBeenCalledWith('t-trace', { accountId: 'a-echo', model: 'echo-1', effort: 'low', speed: null, expectedSelectionVersion: 0 });
  // The effort chip names the live level; the model chip names the model alone.
  await waitFor(() => chipText('composer-effort') === 'Effort Low');
  expect(query('[data-testid=composer-picker]').textContent).not.toContain('Low');
});

test('a conversation on a Claude model the list no longer has keeps it, and its level still changes', async ({ app: _app }) => {
  // The demo list has no Opus 5.4: Claude Code runs it, and names it once launched on it.
  const thread = await store.client!.call('threads.create', { projectId: store.projects[0]!.id, title: 'Former model', providerId: 'claude', accountId: 'a-claude-main', model: 'claude-opus-5-6' });
  fakeCore(store.core!.coreId!)!.thread(thread.id).model = 'claude-opus-5-4';
  await store.open(thread.id);
  await waitFor(() => effortChip() !== null);
  expect(query('[data-testid=composer-picker]').textContent).toContain('Opus 5.4');

  await openEffort();
  query<HTMLButtonElement>('[data-testid=composer-effort-menu] [data-value=low]').click();
  await waitFor(() => store.openThread?.effort === 'low');
  expect(store.openThread?.model).toBe('claude-opus-5-4');
  await waitFor(() => chipText('composer-effort') === 'Effort Low');
});

test('picking the model already ticked keeps the level picked for it on a thread', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  await waitFor(() => effortChip() !== null);
  await openEffort();
  query<HTMLButtonElement>('[data-testid=composer-effort-menu] [data-value=low]').click();
  await waitFor(() => store.openThread?.effort === 'low');
  const update = vi.spyOn(store, 'update');
  inPicker('composer-picker-menu');
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu] [data-model="echo-1"]') !== null);
  query<HTMLButtonElement>('[data-testid=composer-picker-menu] [data-model="echo-1"]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') === null);
  expect(update).not.toHaveBeenCalled();
  expect(store.openThread?.effort).toBe('low');
  expect(chipText('composer-effort')).toBe('Effort Low');
});

test('picking the model already ticked in a draft keeps the level picked for it', async ({ app: _app }) => {
  await openDraft();
  await waitFor(() => effortChip() !== null);
  await openEffort();
  query<HTMLButtonElement>('[data-testid=composer-effort-menu] [data-value=xhigh]').click();
  await waitFor(() => chipText('composer-effort') === 'Effort Extra high');
  inPicker('composer-picker-menu');
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu] [data-model="claude-opus-5-6"]') !== null);
  query<HTMLButtonElement>('[data-testid=composer-picker-menu] [data-model="claude-opus-5-6"]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') === null);
  expect(chipText('composer-effort')).toBe('Effort Extra high');
});

test('a level that would rebuild a long thread\'s cache shuts the slider first, so the question sits on top, also as a phone sheet', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  store.openThread!.context = { ...(store.openThread!.context ?? { window: 200_000 }), tokens: 120_000, window: 200_000, at: Date.now() } as never;
  await waitFor(() => effortChip() !== null);
  await openEffort();
  query<HTMLButtonElement>('[data-testid=composer-effort-menu] [data-value=low]').click();
  await waitFor(() => document.querySelector('[data-testid=confirm-dialog]') !== null);
  // The slider's sheet would cover the dialog on a phone: it is gone before the question asks.
  await waitFor(() => document.querySelector('[data-testid=composer-effort-menu]') === null);
  query<HTMLButtonElement>('[data-testid=confirm-ok]').click();
  await waitFor(() => store.openThread?.effort === 'low');
});

test('the reasoning chip remembers the level a draft picks', async ({ app: _app }) => {
  await openDraft();
  await waitFor(() => effortChip() !== null);
  expect(chipText('composer-effort')).toBe('Effort Medium');
  await openEffort();
  expect(effortRows()).toEqual(['low', 'medium', 'high', 'xhigh', 'max', 'ultrathink']);

  query<HTMLButtonElement>('[data-testid=composer-effort-menu] [data-value=xhigh]').click();
  await waitFor(() => store.prefs.effort === 'xhigh');
  expect(JSON.parse(window.localStorage.getItem(PREFS_STORAGE_KEY) ?? 'null')).toMatchObject({
    model: 'claude-opus-5-6',
    effort: 'xhigh'
  });
  await waitFor(() => chipText('composer-effort') === 'Effort Extra high');
});

test('the reasoning slider draws one dot per level, the arrows move it and a hovered dot previews its level under it', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  await waitFor(() => effortChip() !== null);
  await openEffort();
  // The echo model runs two levels, so the track carries two dots and its value is the index of the live one.
  const track = () => query('[data-testid=effort-track]');
  expect(effortRows()).toEqual(['low', 'high']);
  expect(track().getAttribute('aria-valuemax')).toBe('1');
  expect(track().getAttribute('aria-valuenow')).toBe('1');
  // The track takes the keyboard the moment the popover is there.
  await waitFor(() => document.activeElement === track());

  const update = vi.spyOn(store, 'update');
  expect(press('ArrowLeft')).toBe(false);
  await waitFor(() => store.openThread?.effort === 'low');
  expect(update).toHaveBeenCalledWith('t-trace', { accountId: 'a-echo', model: 'echo-1', effort: 'low', speed: null, expectedSelectionVersion: 0 });
  await waitFor(() => track().getAttribute('aria-valuenow') === '0');
  expect(chipText('composer-effort')).toBe('Effort Low');

  // One dot right takes the same save path, and the popover stays open under it.
  press('ArrowRight');
  await waitFor(() => store.openThread?.effort === 'high');
  expect(update).toHaveBeenCalledWith('t-trace', { accountId: 'a-echo', model: 'echo-1', effort: 'high', speed: null, expectedSelectionVersion: 1 });
  expect(document.querySelector('[data-testid=composer-effort-menu]')).not.toBeNull();
  await waitFor(() => chipText('composer-effort') === 'Effort High');

  // A mouse over the low dot names it in the heading before any pick; leaving puts the live level back.
  const line = query('[data-testid=effort-track] .line');
  line.getBoundingClientRect = () => ({ left: 0, width: 100, top: 0, height: 24, right: 100, bottom: 24, x: 0, y: 0, toJSON() {} });
  track().dispatchEvent(new PointerEvent('pointermove', { clientX: 2, pointerType: 'mouse', bubbles: true }));
  await waitFor(() => query('[data-testid=effort-level]').textContent === 'Low');
  expect(query('[data-testid=effort-level]').hasAttribute('data-previewing')).toBe(true);
  expect(store.openThread?.effort).toBe('high');
  track().dispatchEvent(new PointerEvent('pointerleave', { pointerType: 'mouse' }));
  await waitFor(() => query('[data-testid=effort-level]').textContent === 'High');
  expect(query('[data-testid=effort-level]').hasAttribute('data-previewing')).toBe(false);

  press('Home');
  await waitFor(() => track().getAttribute('aria-valuenow') === '0');
  press('End');
  await waitFor(() => track().getAttribute('aria-valuenow') === '1');
});

test('a model with no reasoning scale gets no chip at all', async ({ app: _app }) => {
  await openDraft();
  await waitFor(() => effortChip() !== null);

  // Haiku 4.5 is the one legacy model the descriptor gives no levels.
  inPicker('picker-legacy')!.click();
  await waitFor(() => document.querySelector('[data-model="claude-haiku-4-5-20251001"]') !== null);
  query<HTMLButtonElement>('[data-model="claude-haiku-4-5-20251001"]').click();

  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') === null);
  await waitFor(() => effortChip() === null);
  expect(query('[data-testid=composer-picker]').textContent).toContain('Haiku 4.5');
});

test('a first run shows the model, reasoning and permission chips at their defaults, the worktree in the "+", nothing to pin', async () => {
  window.localStorage.setItem(WORK_STORAGE_KEY, JSON.stringify(freshWork()));
  work.load();
  await mountOnFake();
  store.startDraft('p-boite');
  await waitFor(() => query('[data-testid=composer-picker]').textContent?.includes('Opus 5.6') === true);
  // The calm preset hides nothing from the bar: every chip is there at the model's default.
  await waitFor(() => effortChip() !== null);
  expect(chipText('composer-effort')).toBe('Effort Medium');
  // The built-in entry shows the scale at once; the account's catalog adds the fast mode.
  await waitFor(() => store.modelOf(store.defaultChoice())?.speeds !== undefined);
  // Three chips in a row, each reading its value at rest.
  const chips = Array.from(query('[data-testid=composer-picker]').closest('.chips')!.querySelectorAll('[data-testid=composer-picker], [data-testid=composer-effort], [data-testid=composer-mode]')).map((el) => el.getAttribute('data-testid'));
  expect(chips).toEqual(['composer-picker', 'composer-effort', 'composer-mode']);
  expect(chipText('composer-mode')).toBe('Ask first');
  expect(plusItem('composer-worktree')?.getAttribute('aria-checked')).toBe('false');
  await waitFor(() => document.activeElement?.closest('[data-testid=composer-options-sheet]') != null);
  // The switch is a setting: the menu stays, and the keys stay with it.
  plusItem('composer-worktree')!.focus(); plusItem('composer-worktree')!.click();
  await waitFor(() => plusItem('composer-worktree')?.getAttribute('aria-checked') === 'true');
  expect((document.activeElement as HTMLElement).dataset.testid).toBe('composer-worktree');
  press('Escape');
  await waitFor(() => query('[data-testid=composer-options]').getAttribute('aria-expanded') === 'false');
  expect(document.querySelector('[data-testid=composer-more]')).toBeNull();
  expect(document.querySelector('[data-testid=composer-pin-effort]')).toBeNull();

  await openEffort();
  // Opus 5.6 has a fast mode: its bolt sits in the slider's heading, before the level.
  const heading = query('[data-testid=composer-effort-menu] .heading');
  expect(heading.firstElementChild?.getAttribute('data-testid')).toBe('effort-speed');
  expect(document.querySelector('[data-testid=effort-fast-mark]')).toBeNull();
  expect(query('[data-testid=effort-speed-label]').textContent).toBe('Fast');
  query<HTMLButtonElement>('[data-testid=effort-speed]').click();
  await waitFor(() => query('[data-testid=effort-speed]').getAttribute('aria-pressed') === 'true');
  // Switched on, the chip carries a bolt, so the choice shows with the popover shut.
  press('Escape');
  await waitFor(() => document.querySelector('[data-testid=composer-effort-menu]') === null);
  query('[data-testid=effort-fast-mark]');
});

test('the bolt cycles fast, ultrafast and standard in a draft and saves each native tier on a thread', async ({ app: _app }) => {
  await openDraft();
  const choice = store.defaultChoice()!;
  await store.probeModels(choice.providerId, choice.accountId);
  const model = store.modelOf(choice)!;
  store.probedModels = { ...store.probedModels, [choice.providerId + '::' + choice.accountId]: [{ ...model, speeds: [{ id: 'ultrafast', label: 'Ultrafast' }, { id: 'fast', label: 'Fast' }] }] };
  await openEffort();
  await waitFor(() => document.querySelector('[data-testid=effort-speed]') !== null);
  // Fast before Ultrafast, whatever order the agent lists them in.
  for (const speed of ['fast', 'ultrafast', null]) {
    query<HTMLButtonElement>('[data-testid=effort-speed]').click();
    await waitFor(() => store.draftChoice?.speed === speed);
    // The switch names the tier that runs, and the first one while off.
    expect(query('[data-testid=effort-speed-label]').textContent).toBe(speed === 'ultrafast' ? 'Ultrafast' : 'Fast');
    expect(query('[data-testid=effort-speed]').getAttribute('aria-pressed')).toBe(String(speed !== null));
  }
  press('Escape');
  await waitFor(() => document.querySelector('[data-testid=composer-effort-menu]') === null);
  const account = store.accounts.find(entry => entry.providerId === 'codex')!;
  await store.probeModels('codex', account.id);
  const created = await store.client!.call('threads.create', { projectId: 'p-boite', providerId: 'codex', accountId: account.id, model: 'codex-demo', permissionMode: 'bypassPermissions' });
  await store.open(created.id);
  await waitFor(() => !store.busy && query('[data-testid=composer-picker]').textContent?.includes('demo') === true);
  const update = vi.spyOn(store, 'update');
  await waitFor(() => effortChip() !== null);
  await openEffort();
  await waitFor(() => document.querySelector('[data-testid=effort-speed]') !== null);
  for (const speed of ['fast', 'ultrafast', null]) {
    await waitFor(() => !document.querySelector('[data-testid=composer-picker]')?.hasAttribute('disabled'));
    query<HTMLButtonElement>('[data-testid=effort-speed]').click();
    await waitFor(() => store.openThread?.speed === speed);
    expect(update).toHaveBeenLastCalledWith(created.id, expect.objectContaining({ speed }));
    expect((await store.client!.call('threads.get', { threadId: created.id })).speed).toBe(speed);
  }
});

test('the bolt switches a draft to a separate fast model without losing its effort', async ({ app: _app }) => {
  await openDraft();
  const choice = store.defaultChoice()!;
  await store.probeModels(choice.providerId, choice.accountId);
  const model = store.modelOf(choice)!;
  const base = { ...model, id: 'grok-4.7', name: 'Grok 4.7', speeds: undefined };
  store.probedModels = { ...store.probedModels, [choice.providerId + '::' + choice.accountId]: [base, { ...base, id: 'grok-4.7-fast', name: 'Grok 4.7 Fast' }] };
  store.draftChoice = { ...choice, model: base.id, effort: 'high', speed: null };
  await waitFor(() => query('[data-testid=composer-picker]').textContent?.includes('Grok 4.7') === true);
  await openEffort();
  await waitFor(() => document.querySelector('[data-testid=effort-speed]') !== null);
  query<HTMLButtonElement>('[data-testid=effort-speed]').click();
  await waitFor(() => store.draftChoice?.model === 'grok-4.7-fast');
  expect(store.draftChoice?.effort).toBe('high');
  expect(store.draftChoice?.speed).toBeNull();
  await waitFor(() => query('[data-testid=effort-speed]').getAttribute('aria-pressed') === 'true');
  query<HTMLButtonElement>('[data-testid=effort-speed]').click();
  await waitFor(() => store.draftChoice?.model === 'grok-4.7');
  expect(store.draftChoice?.effort).toBe('high');
});

test('the picker keeps row, account and legacy keyboard navigation separate', async ({ app: _app }) => {
  // Both seats signed in: a signed-out one is disabled and takes no focus.
  store.accounts.find((account) => account.id === 'a-claude-side')!.status = 'ok';
  await openDraft();
  query<HTMLButtonElement>('[data-testid=composer-picker]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu] [data-provider=claude]') !== null);

  // The rail's arrows walk the tiles; the account list under the name owns its own arrows and Escape.
  const claudeTile = query<HTMLButtonElement>('[data-provider=claude]');
  claudeTile.focus();
  expect(press('ArrowDown')).toBe(false);
  expect(document.activeElement).toBe(query('[data-provider=echo]'));

  query<HTMLButtonElement>('[data-provider=claude]').click();
  await waitFor(() => document.querySelector('[data-testid=picker-account]') !== null);
  const accountButton = query<HTMLButtonElement>('[data-testid=picker-account]');
  accountButton.click();
  await waitFor(() => document.querySelector('[data-instance="claude::a-claude-main"]') !== null);
  const firstSeat = query<HTMLButtonElement>('[data-instance="claude::a-claude-main"]');
  const secondSeat = query<HTMLButtonElement>('[data-instance="claude::a-claude-side"]');
  await waitFor(() => document.activeElement === firstSeat);
  expect(press('ArrowDown')).toBe(false);
  expect(document.activeElement).toBe(secondSeat);
  expect(press('ArrowUp')).toBe(false);
  expect(document.activeElement).toBe(firstSeat);
  expect(press('Escape')).toBe(false);
  await waitFor(() => document.querySelector('[data-testid=picker-accounts]') === null);
  expect(document.activeElement).toBe(accountButton);

  await waitFor(() => document.querySelector('[data-testid=picker-legacy]') !== null);
  const legacyRow = query<HTMLButtonElement>('[data-testid=picker-legacy]');
  legacyRow.focus();
  expect(press('ArrowRight')).toBe(false);
  await waitFor(() => document.activeElement?.closest('[data-testid=picker-legacy-menu]') !== null);
  expect(press('ArrowLeft')).toBe(false);
  expect(document.activeElement).toBe(legacyRow);
});

test('a refused turn keeps the prompt for Enter and Ctrl+Enter', async ({ app: _app }) => {
  await store.open('t-trace');
  const client = store.client!;
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((method, params) => {
    if (method === 'turns.start') return Promise.reject(new Error('model refused'));
    return call(method, params);
  });
  for (const ctrlKey of [false, true]) {
    await type('keep my prompt');
    press('Enter', { ctrlKey });
    await waitFor(() => store.error === 'model refused');
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(input().value).toBe('keep my prompt');
    expect(store.openThread?.id).toBe('t-trace');
    expect(store.draft).toBeNull();
  }
});

test('reconnecting queues a send instead of sending it, and a new thread queues to start with the machine', async ({ app: _app }) => {
  await store.open('t-trace');
  const submit = vi.spyOn(store, 'submit');
  store.connection = 'connecting';
  await type('wait for connection');
  expect(query<HTMLButtonElement>('[data-testid=composer-send]').disabled).toBe(false);
  press('Enter');
  await waitFor(() => input().value === '' && store.composerStates['t-trace']?.queued.length === 1);
  expect(submit).not.toHaveBeenCalled();
  // A draft queues too: its conversation starts once the machine is back, under the prompt's request id.
  store.connection = 'ready';
  await openDraft();
  lose(store);
  await type('a new thread');
  expect(input().placeholder).toContain('the conversation starts when it reconnects');
  expect(query<HTMLButtonElement>('[data-testid=composer-send]').disabled).toBe(false);
  press('Enter');
  await waitFor(() => input().value === '' && store.composerStates.draft?.queued.length === 1);
  expect(store.composerStates.draft!.queued[0]).toMatchObject({ text: 'a new thread', request: { id: expect.any(String), choice: expect.objectContaining({ providerId: expect.any(String) }) } });
  expect(submit).not.toHaveBeenCalled();
  expect(store.draftEntries.find(entry => entry.active)).toMatchObject({ text: 'a new thread', queued: 'waiting' });
});

test('each queued prompt is a dashed bubble above the composer card: a press edits it, Delete removes it', async ({ queueApp: _app }) => {
  await store.open('t-trace');
  await store.client!.call('turns.start', { threadId: 't-trace', prompt: 'Wait [permission]' });
  await waitFor(() => store.openThread?.status === 'waiting');
  // The turn holds on a permission the core will not let go of: what is sent meanwhile waits in the queue.
  vi.spyOn(store, 'answer').mockResolvedValue(false);
  await type('first pending');
  press('Enter');
  await type('second pending');
  press('Enter');
  await waitFor(() => input().value === '' && store.composerStates['t-trace']?.queued.length === 2);
  const lines = Array.from(document.querySelectorAll<HTMLElement>('[data-testid=composer-queued-item]'));
  expect(lines).toHaveLength(2);
  // Outside the card: the field stays where it is however many wait.
  expect(lines.every((line) => line.closest('[data-testid=composer]') === null)).toBe(true);
  expect(lines.map((line) => line.querySelector('.queued-text')?.textContent)).toEqual(['first pending', 'second pending']);
  for (const line of lines) {
    const remove = line.querySelector<HTMLButtonElement>('[data-testid=composer-queued-remove]')!;
    expect(remove.getAttribute('aria-label')).toBe('Delete this pending message');
  }
  // Delete takes that prompt out; a press on the other bubble takes it, and only it, back into the box.
  lines[1]!.querySelector<HTMLButtonElement>('[data-testid=composer-queued-remove]')!.click();
  flushSync();
  await waitFor(() => store.composerStates['t-trace']!.queued.length === 1);
  expect(store.composerStates['t-trace']!.queued.map((entry) => entry.text)).toEqual(['first pending']);
  document.querySelector<HTMLButtonElement>('[data-testid=composer-queued-item] .queued-bubble')!.click();
  flushSync();
  await waitFor(() => input().value === 'first pending');
  expect(store.composerStates['t-trace']!.queued).toEqual([]);
});

test('a prompt queued behind a running turn takes the reader to the end of the conversation', async ({ queueApp: _app }) => {
  await store.open('t-trace');
  await store.client!.call('turns.start', { threadId: 't-trace', prompt: 'Wait [permission]' });
  await waitFor(() => store.openThread?.status === 'waiting');
  vi.spyOn(store, 'answer').mockResolvedValue(false);
  const jump = vi.fn();
  latest.jump = jump;
  // Already at the end, nothing moves: the way back would let go of the room the last prompt keeps under it.
  latest.behind = false;
  await type('while you work');
  press('Enter');
  await waitFor(() => store.composerStates['t-trace']?.queued.length === 1);
  expect(jump).not.toHaveBeenCalled();
  // Scrolled up in the history: the timeline lends its way back to the end.
  latest.behind = true;
  await type('and this too');
  press('Enter');
  await waitFor(() => store.composerStates['t-trace']?.queued.length === 2);
  expect(jump).toHaveBeenCalledTimes(1);
});

test('ArrowUp removes the latest queued prompt and restores its images for editing', async ({ queueApp: _app }) => {
  await store.open('t-trace');
  await store.client!.call('turns.start', { threadId: 't-trace', prompt: 'Wait [permission]' });
  await waitFor(() => store.openThread?.status === 'waiting');
  // The turn holds on a permission the core will not let go of: what is sent meanwhile waits in the queue.
  vi.spyOn(store, 'answer').mockResolvedValue(false);
  await type('first pending');
  press('Enter');
  await type('edit this pending prompt');
  const image = { kind: 'image' as const, mimeType: 'image/png' as const, data: 'aW1hZ2U=', name: 'draft.png' };
  store.composerStates['t-trace']!.attachments = [image];
  press('Enter');
  await waitFor(() => input().value === '');
  expect(document.querySelector('[data-testid=composer-queued]')?.textContent).toContain('edit this pending prompt');
  press('ArrowUp');
  await waitFor(() => input().value === 'edit this pending prompt');
  expect(store.composerStates['t-trace']!.queued.map((entry) => entry.text)).toEqual(['first pending']);
  expect(store.composerStates['t-trace']!.attachments).toEqual([image]);
  await type('edited pending prompt');
  press('Enter');
  await waitFor(() => input().value === '');
  expect(store.composerStates['t-trace']!.queued.map((entry) => entry.text)).toEqual(['first pending', 'edited pending prompt']);
});

test('ArrowUp shows a queued prompt under its own banner, and Escape returns it to the queue untouched', async ({ queueApp: _app }) => {
  await store.open('t-trace');
  await store.client!.call('turns.start', { threadId: 't-trace', prompt: 'Wait [permission]' });
  await waitFor(() => store.openThread?.status === 'waiting');
  vi.spyOn(store, 'answer').mockResolvedValue(false);
  const stop = vi.spyOn(store, 'stop');
  await type('first pending');
  press('Enter');
  await type('second pending');
  press('Enter');
  await waitFor(() => input().value === '');
  press('ArrowUp');
  await waitFor(() => input().value === 'second pending');
  const banner = document.querySelector('[data-testid=composer-editing]');
  expect(banner?.textContent).toContain(strings.composer.editingQueuedPrompt);
  expect(banner?.textContent).not.toContain(strings.composer.editing);
  await type('changed words');
  press('Escape');
  await waitFor(() => input().value === '');
  expect(store.composerStates['t-trace']!.queued.map((entry) => entry.text)).toEqual(['first pending', 'second pending']);
  expect(document.querySelector('[data-testid=composer-editing]')).toBeNull();
  expect(stop).not.toHaveBeenCalled();
  expect(store.composerStates['t-trace']!.editing ?? null).toBeNull();
});

test('Escape stops the running turn and sends pending input next', async () => {
  // A turn at work: with a permission docked instead, Escape is its Deny.
  await mountOnFake(40);
  await store.open('t-trace');
  await store.client!.call('turns.start', { threadId: 't-trace', prompt: 'Keep reading [tools]' });
  await waitFor(() => store.openThread?.status === 'running');
  await type('Read this immediately');
  press('Enter');
  await waitFor(() => input().value === '');
  press('Escape');
  await waitFor(() => !store.busy && store.composerStates['t-trace']?.queued.length === 0 && !store.composerStates['t-trace']?.sending);
  const prompts = store.openThread!.messages.filter((message) => message.role === 'user');
  expect(prompts.at(-1)?.parts).toEqual([{ type: 'text', text: 'Read this immediately' }]);
  expect(store.openThread!.turns.some((turn) => turn.status === 'stopped')).toBe(true);
});

test('Escape in the box that answers a question keeps the question and its turn', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  await type('one question please');
  press('Enter');
  await waitFor(() => document.querySelector('[data-testid=composer-reply]') !== null, TYPING_PAUSE_MS);
  const stop = vi.spyOn(store, 'stop');
  input().focus();
  press('Escape');
  // It stopped the turn, and the question went with it: "No longer waiting for an answer".
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(stop).not.toHaveBeenCalled();
  expect(store.busy).toBe(true);
  expect(document.querySelector('[data-testid=question-card][data-state=pending]')).not.toBeNull();
});

test('a part that lands past the end of the copy on screen leaves no gap, and the chips still follow the next thread', async ({ app: _app }) => {
  const client = store.client as FakeClient;
  const claude = await client.call('threads.create', { projectId: 'p-boite', providerId: 'claude', accountId: 'a-claude-main', model: 'claude-opus-5-5' });
  const opencode = await client.call('threads.create', { projectId: 'p-boite', providerId: 'opencode', accountId: 'a-opencode' });
  await openIdle(opencode.id);
  client.redrawCommand(opencode.id, 'building');
  const { messageId, partIndex } = client.streamPastClient(opencode.id, 2);
  await waitFor(() => store.openThread?.messages.some(message => message.id === messageId && message.parts.length > partIndex) ?? false);
  const parts = store.openThread!.messages.find(message => message.id === messageId)!.parts;
  // Array.from turns a hole into undefined; every() alone skips holes.
  expect(Array.from(parts).every(part => part !== undefined)).toBe(true);
  // A hole made every reader of the parts throw, which stopped the screen's effects: the
  // box kept the previous thread's model and account and sent them to this one.
  await store.open(claude.id);
  await waitFor(() => input().placeholder.includes('Claude'));
  await store.open(opencode.id);
  await waitFor(() => input().placeholder.includes('OpenCode'));
  expect(query('[data-testid=composer-picker]').textContent).not.toContain('Opus');
});

test('a thread of a machine that dropped still opens and queues its prompts until the machine is back', async ({ queueApp: _app }) => {
  await openIdle('t-trace');
  const other = store.threads.find((t) => t.id === 't-descriptors')!;
  expect(other.status).toBe('idle');
  const fake = store.client as FakeClient;
  const rpc = vi.spyOn(fake, 'call');
  fake.drop();
  lose(store);
  await waitFor(() => store.connection !== 'ready');
  // Its rows turn grey and still open.
  await waitFor(() => document.querySelector('[data-thread-id="t-descriptors"]')?.closest('.thread')?.classList.contains('offline') === true);
  await store.open(other.id);
  expect(store.openThread?.id).toBe(other.id);
  expect(store.error).toBeFalsy();
  await waitFor(() => input().placeholder === fill(strings.composer.placeholderAway, { machine: 'studio' }));
  // One notice over the box names the machine and holds Reconnect; the field still takes the prompt for the outbox.
  await waitFor(() => document.querySelector('[data-testid=composer-offline]') !== null);
  expect(document.querySelectorAll('[data-testid=composer-offline]')).toHaveLength(1);
  expect(query('[data-testid=composer-offline]').textContent).toContain('is offline');
  expect(query<HTMLButtonElement>('[data-testid=thread-reconnect]').disabled).toBe(false);
  expect(input().disabled).toBe(false);
  // A turn last seen running there is its last known state: nothing here can stop it, by button or by Escape.
  store.openThread!.status = 'running';
  flushSync();
  expect(document.querySelector('[data-testid=composer-stop]')).toBeNull();
  input().focus();
  press('Escape');
  expect(rpc).not.toHaveBeenCalled();
  store.openThread!.status = 'idle';
  flushSync();
  await type('Run this once you are back');
  press('Enter');
  await waitFor(() => input().value === '' && store.composerStates[other.id]?.queued.length === 1);
  expect(query('[data-testid=composer-queued]').textContent).toContain('Run this once you are back');
  // It sits in the outbox, says what it waits for, and already holds its request id.
  expect(query('[data-testid=composer-outbox-pending]').textContent).toContain('Waiting for');
  const id = store.composerStates[other.id]!.queued[0]!.request!.id;
  expect(rpc).not.toHaveBeenCalled();
  await fake.restore();
  const start = () => queueCore.start.mock.calls[0]?.[0];
  await waitFor(() => start() !== undefined && store.composerStates[other.id]?.queued.length === 0);
  const started = start();
  expect(started).toMatchObject({ threadId: other.id, prompt: 'Run this once you are back', clientRequestId: id });
  expect(document.querySelector('[data-testid=composer-offline]')).toBeNull();
  // What the offline open skipped is read once the machine is back.
  const asked = (method: string) => rpc.mock.calls.some(([name, params]) => name === method && (params as { threadId?: string }).threadId === other.id);
  await waitFor(() => asked('threads.get') && asked('collaboration.get') && asked('workflows.list') && asked('delegation.get'));
});

test('an outbox prompt the core refuses shows why, holds the next one, and goes again on Send again', async ({ queueApp: _app }) => {
  await openIdle('t-descriptors');
  const fake = store.client as FakeClient;
  const starts: { prompt: string; clientRequestId?: string }[] = [];
  const start = queueCore.start.getMockImplementation()!;
  let refuse = true;
  queueCore.start.mockImplementation(async params => {
    starts.push(params);
    if (refuse) { refuse = false; throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'The account is signed out' }); }
    return start(params);
  });
  fake.drop();
  lose(store);
  await waitFor(() => input().placeholder === fill(strings.composer.placeholderAway, { machine: 'studio' }));
  for (const prompt of ['First while away', 'Second while away', 'Third while away']) {
    await type(prompt);
    press('Enter');
    await waitFor(() => input().value === '');
  }
  expect(store.composerStates['t-descriptors']!.queued.map(entry => entry.text)).toEqual(['First while away', 'Second while away', 'Third while away']);
  await fake.restore();
  await waitFor(() => document.querySelector('[data-testid=composer-outbox-failed]') !== null);
  expect(query('[data-testid=composer-outbox-failed]').textContent).toContain('The account is signed out');
  // The refused head holds the ones written after it.
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(starts.map(start => start.prompt)).toEqual(['First while away']);
  // The last one is cancelled; Send again sends the first under the same id, then the second.
  document.querySelectorAll<HTMLButtonElement>('[data-testid=composer-queued-remove]')[2]!.click();
  flushSync();
  await waitFor(() => store.composerStates['t-descriptors']!.queued.length === 2);
  query<HTMLButtonElement>('[data-testid=composer-outbox-retry]').click();
  await waitFor(() => store.composerStates['t-descriptors']!.queued.length === 0 && !store.busy);
  expect(starts.map(start => start.prompt)).toEqual(['First while away', 'First while away', 'Second while away']);
  expect(starts[1]!.clientRequestId).toBe(starts[0]!.clientRequestId);
  expect(starts[2]!.clientRequestId).not.toBe(starts[0]!.clientRequestId);
  const sent = store.openThread!.messages.filter(message => message.role === 'user').map(message => JSON.stringify(message.parts));
  expect(sent.filter(parts => parts.includes('while away'))).toHaveLength(2);
  expect(sent.some(parts => parts.includes('Third while away'))).toBe(false);
});

test('a saved copy says so where no box carries the notice: under a stop notice, and over a done thread', async ({ app: _app }) => {
  await openIdle('t-trace');
  // The copy this device kept, past the wait for a hello: what `offlineCopy` and `offlineCopyNotice` say before any.
  Object.defineProperty(store, 'offlineCopy', { configurable: true, get: () => true });
  Object.defineProperty(store, 'offlineCopyNotice', { configurable: true, get: () => true });
  // The app's Store outlives the test: the stand-ins go back to the class's getters whatever happens.
  onTestFinished(() => { for (const name of ['offlineCopy', 'offlineCopyNotice']) Reflect.deleteProperty(store, name); });
  (store.client as FakeClient).drop();
  lose(store);
  await waitFor(() => store.connection !== 'ready');
  const copyNotice = () => document.querySelector('[data-testid=composer-offline][data-kind=copy]');
  await waitFor(() => copyNotice() !== null);
  store.openThread!.worktreeRemoved = { path: '/workspace/.worktrees/trace', branch: 'trace', branchDeleted: false, reason: 'clean', removedAt: Date.now() };
  await waitFor(() => document.querySelector('[data-testid=folder-recovery]') !== null);
  expect(copyNotice()).not.toBeNull();
  store.openThread!.worktreeRemoved = null;
  store.openThread!.archived = true;
  await waitFor(() => document.querySelector('[data-testid=done-thread-notice]') !== null);
  expect(copyNotice()?.textContent).toContain('saved copy');
  expect(document.querySelectorAll('[data-testid=composer-offline]')).toHaveLength(1);
});

test('the last words stay in place when the line of a machine that was away goes', async ({ app: _app }) => {
  await openIdle('t-descriptors');
  const fake = store.client as FakeClient, list = query('[data-testid=timeline]'), column = list.firstElementChild as HTMLElement;
  let top = 400;
  Object.defineProperties(list, { scrollHeight: { value: 900 }, clientHeight: { value: 500 }, scrollTop: { get: () => top, set() {} } });
  const tall = (node: Element, height: number) => { node.getBoundingClientRect = () => new DOMRect(0, 0, 300, height); };
  tall(column, 860);
  const away = async () => {
    fake.drop();
    await waitFor(() => document.querySelector('[data-testid=composer-offline]') !== null);
    tall(query('[data-testid=composer-offline]').parentElement!, 102);
    expect(column.style.minHeight).toBe('');
  };
  const back = async () => { await fake.restore(); await waitFor(() => document.querySelector('[data-testid=composer-offline]') === null); };
  // Its room stays under them, until the line is there again.
  await away();
  await back();
  expect(column.style.minHeight).toBe('962px');
  await away();
  await back();
  expect(column.style.minHeight).toBe('962px');
  // Whoever scrolls away sees nothing of it, and it goes.
  top = 200;
  list.dispatchEvent(new Event('scroll'));
  expect(column.style.minHeight).toBe('');
  // There, nothing moves when the line goes.
  await away();
  await back();
  expect(column.style.minHeight).toBe('');
});

test('a saved copy still on screen once its machine answered keeps Send off until the machine\'s page replaces it', async ({ app: _app }) => {
  await openIdle('t-trace');
  const send = vi.spyOn(store, 'send');
  await type('against the copy');
  await waitFor(() => !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
  // Connected, but the page shown is still the one this device kept (`fromCopy`).
  Object.defineProperty(store, 'fromCopy', { configurable: true, value: (id: string) => id === 't-trace' });
  onTestFinished(() => { Reflect.deleteProperty(store, 'fromCopy'); });
  store.openThread = { ...store.openThread! };
  await waitFor(() => query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
  expect(store.connection).toBe('ready');
  expect(input().placeholder).toContain('Read-only');
  input().focus();
  press('Enter');
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(send).not.toHaveBeenCalled();
});

test('a thread that cannot run draws its notice in the box\'s place, not a disabled box under it', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  const restPlaceholder = fill(strings.composer.placeholder, { name: 'Echo' });
  expect(input().placeholder).toBe(restPlaceholder);
  await type('one more change');
  const call = vi.spyOn(store.client!, 'call');
  const card = query<HTMLElement>('[data-testid=composer]');
  store.openThread!.worktreeRemoved = { path: '/workspace/.worktrees/trace', branch: 'trace', branchDeleted: false, reason: 'clean', removedAt: Date.now() };
  await waitFor(() => input().disabled);
  // The notice stands where the box was: the box is not drawn, and its placeholder does not repeat the notice.
  expect(card.hidden).toBe(true);
  const notice = query<HTMLElement>('[data-testid=folder-recovery]');
  expect(notice.classList.contains('replaces')).toBe(true);
  expect(notice.querySelectorAll('button:not([data-testid$=-info])')).toHaveLength(3);
  expect(input().placeholder).toBe(restPlaceholder);
  // Enter on the field sends nothing: the notice's buttons are the ways on.
  input().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(call.mock.calls.filter(([method]) => method === 'turns.start')).toHaveLength(0);
  expect(input().value).toBe('one more change');
  store.openThread!.worktreeRemoved = null;
  await waitFor(() => !input().disabled);
  expect(card.hidden).toBe(false);
  expect(query<HTMLButtonElement>('[data-testid=composer-send]').disabled).toBe(false);
  // Contact mail holding the thread stops it the same way.
  store.openThread!.contactHold = { contacts: ['Chris'] };
  await waitFor(() => card.hidden === true);
  expect(query<HTMLElement>('[data-testid=contact-hold]').classList.contains('replaces')).toBe(true);
  store.openThread!.contactHold = null;
  await waitFor(() => !card.hidden);
  expect(input().value).toBe('one more change');
  const { coreId } = await store.client!.call('collaboration.identity', {});
  recordContactDelivery(fakeCore(coreId)!, 't-trace');
  await waitFor(() => document.querySelector('[data-testid=contact-hold-trust]') !== null);
  expect(input().disabled).toBe(false);
  expect(card.hidden).toBe(false);
  query<HTMLButtonElement>('[data-testid=contact-hold-trust]').click();
  await waitFor(() => document.querySelector('[data-testid=contact-hold]') === null);
  expect(call).toHaveBeenCalledWith('threads.trustContactHistory', { threadId: 't-trace' });
  expect(input().value).toBe('one more change');
});

/** The asks of the open thread; the fixture keeps others waiting elsewhere. */
function asks(): typeof store.pendingPermissions {
  return store.pendingPermissions.filter((request) => request.threadId === 't-trace');
}

test('in the emptied field Shift+Enter always allows and Ctrl+Shift+Enter allows the folder; with words in it Shift+Enter stays a new line', async ({ app: _app }) => {
  await store.open('t-trace');
  const rpc = vi.spyOn(store.client!, 'call');
  const answers = () => rpc.mock.calls.filter(([method]) => method === 'permissions.answer').map(([, params]) => params);
  await type('Read it [permission-file:/workspace/reports/q3.pdf]');
  press('Enter');
  await waitFor(() => asks().length > 0);
  expect(asks()[0]?.folder).toBe('/workspace/reports');
  // Words in the box: Shift+Enter is theirs, a new line, and nothing is answered.
  await type('wait');
  expect(press('Enter', { shiftKey: true })).toBe(true);
  expect(answers()).toEqual([]);
  await type('');
  input().focus();
  expect(press('Enter', { shiftKey: true, ctrlKey: true })).toBe(false);
  await waitFor(() => asks().length === 0);
  await waitFor(() => !store.busy);
  // The folder is granted: another file in it asks nothing.
  await type('And this one [permission-file:/workspace/reports/q4.pdf]');
  press('Enter');
  await waitFor(() => !store.busy);
  expect(asks()).toHaveLength(0);
  // A card without a folder: Ctrl+Shift+Enter is left alone, Shift+Enter is Always allow.
  await type('Hold on [permission]');
  press('Enter');
  await waitFor(() => asks().length > 0);
  input().focus();
  press('Enter', { shiftKey: true, ctrlKey: true });
  expect(asks()).toHaveLength(1);
  input().focus();
  press('Enter', { shiftKey: true });
  await waitFor(() => asks().length === 0);
  expect(answers()).toEqual([
    { requestId: expect.any(String), decision: 'allow', always: true, scope: 'folder' },
    { requestId: expect.any(String), decision: 'allow', always: true }
  ]);
  await waitFor(() => !store.busy);
});


test('the permission waits on its command row in the timeline, the field says a message is the other way out, and Enter or Escape in the emptied field answer it', async ({ app: _app }) => {
  await store.open('t-trace');
  await type('Hold on [permission]');
  press('Enter');
  await waitFor(() => store.openThread?.status === 'waiting' && document.querySelector('[data-testid=timeline] [data-testid=permission-card][data-decision=pending]') !== null);
  // Beside the row's Deny and Allow once, the field offers the third way: words for the agent.
  await waitFor(() => /^Or decline, tell .+ what to do$/.test(input().placeholder));
  // The decision lives in the transcript, once, on its own row: neither the composer card nor the question above it holds it.
  expect(document.querySelectorAll('[data-testid=permission-card]')).toHaveLength(1);
  expect(document.querySelector('[data-testid=composer] [data-testid=permission-card]')).toBeNull();
  expect(document.querySelector('[data-testid=thread-decision] [data-testid=permission-card]')).toBeNull();
  // A run that held only that ask leaves no empty row behind it.
  expect(Array.from(document.querySelectorAll('[data-testid=timeline] .part')).filter((part) => part.children.length === 0)).toHaveLength(0);
  // The row under the field stays whole:
  // the "+", the named model chip, then one round button, Stop or Send, never both.
  // A turn standing on the owner's answer keeps its Stop: a mouse can end it without refusing anything.
  const row = () => Array.from(query('[data-testid=composer] .bar').querySelectorAll<HTMLElement>('[data-testid=composer-options], [data-testid=composer-picker], [data-testid=composer-stop], [data-testid=composer-send]:not(.resting)')).map((node) => node.dataset.testid);
  expect(row()).toEqual(['composer-options', 'composer-picker', 'composer-stop']);
  expect(query('[data-testid=composer-picker]').querySelector('.label')?.textContent?.trim()).toBeTruthy();
  const rpc = vi.spyOn(store.client!, 'call');
  input().focus();
  press('Enter');
  await waitFor(() => asks().length === 0);
  await waitFor(() => !store.busy);
  // Escape in the emptied field denies the next one.
  await type('Again [permission]');
  press('Enter');
  await waitFor(() => asks().length > 0);
  input().focus();
  press('Escape');
  await waitFor(() => asks().length === 0);
  expect(rpc.mock.calls.filter(([method]) => method === 'permissions.answer').map(([, params]) => (params as { decision: string }).decision)).toEqual(['allow', 'deny']);
  expect(rpc.mock.calls.filter(([method]) => method === 'turns.stop')).toHaveLength(0);
  await waitFor(() => !store.busy);
  // The round Stop beside a waiting ask ends the turn and answers nothing: the card reads Not answered.
  await type('Once more [permission]');
  press('Enter');
  await waitFor(() => asks().length > 0 && document.querySelector('[data-testid=composer-stop]') !== null);
  query<HTMLButtonElement>('[data-testid=composer-stop]').click();
  // Said before the core answers, let alone the agent.
  expect(store.stopping).toBe(store.openThread!.turns.at(-1)!.id);
  await waitFor(() => !store.busy);
  expect(rpc.mock.calls.filter(([method]) => method === 'turns.stop')).toHaveLength(1);
  expect(rpc.mock.calls.filter(([method]) => method === 'permissions.answer')).toHaveLength(2);
  await waitFor(() => Array.from(document.querySelectorAll<HTMLElement>('[data-testid=timeline] [data-testid=permission-card]')).at(-1)?.dataset.unanswered === 'true');
  // That Stop arrived: the line of a machine that is away says nothing of it.
  (store.client as FakeClient).drop();
  await waitFor(() => document.querySelector('[data-testid=composer-offline]') !== null);
  expect(query('[data-testid=composer-offline]').textContent).not.toContain(fill(strings.composer.machineOfflineStop, { machine: '' }).trim());
});

test('a question in the field keeps Enter and Escape from a permission waiting beside it, and so does a machine out of reach', async ({ app: _app }) => {
  await openQuestionReply();
  const ask = { id: 'perm-beside', threadId: 't-trace', turnId: store.openThread!.turns.at(-1)?.id ?? 'turn', toolName: 'Bash', input: { command: 'ls' }, description: null, createdAt: Date.now() };
  store.pendingPermissions = [...store.pendingPermissions, ask];
  flushSync();
  const answer = vi.spyOn(store, 'answer').mockResolvedValue(undefined as never);
  // The field answers the question: Enter is never the tool's Allow, nor Escape its Deny.
  input().focus();
  press('Enter');
  press('Escape');
  expect(answer).not.toHaveBeenCalled();
  // No question, the machine gone: the decision cannot reach it, so the keys leave it alone.
  query<HTMLButtonElement>('[data-testid=activity-question-toggle]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-reply]') === null);
  (store.client as FakeClient).drop();
  await waitFor(() => store.connection !== 'ready');
  if (!store.pendingPermissions.some((request) => request.id === ask.id)) store.pendingPermissions = [...store.pendingPermissions, ask];
  flushSync();
  input().focus();
  press('Enter');
  press('Escape');
  expect(answer).not.toHaveBeenCalled();
  await (store.client as FakeClient).restore();
  store.pendingPermissions = store.pendingPermissions.filter((request) => request.id !== ask.id);
});

test('the field\'s Enter never allows a root command, which only its card allows; Escape still denies it', async ({ app: _app }) => {
  await openIdle('t-trace');
  const ask = { id: 'perm-root', threadId: 't-trace', turnId: store.openThread!.turns.at(-1)?.id ?? 'turn', toolName: 'RootCommand', input: { command: 'systemctl restart nginx' }, description: null, createdAt: Date.now() };
  store.pendingPermissions = [...store.pendingPermissions, ask];
  flushSync();
  const answer = vi.spyOn(store, 'answer').mockResolvedValue(true);
  input().focus();
  press('Enter');
  expect(answer).not.toHaveBeenCalled();
  press('Escape');
  expect(answer.mock.calls).toEqual([['perm-root', 'deny']]);
  store.pendingPermissions = store.pendingPermissions.filter((request) => request.id !== ask.id);
});

test('a message sent while a permission waits declines it and redirects, and Send says so: the denial goes, and the message is the next turn', async ({ app: _app }) => {
  await store.open('t-trace');
  await type('Hold on [permission]');
  press('Enter');
  await waitFor(() => asks().length > 0);
  const turnId = asks()[0]!.turnId;
  const send = () => query<HTMLButtonElement>('[data-testid=composer-send]');
  // The field empty: the ordinary send arrow, disabled.
  expect(send().dataset.declines).toBeUndefined();
  expect(send().classList.contains('send')).toBe(true);
  expect(send().disabled).toBe(true);
  const rpc = vi.spyOn(store.client!, 'call');
  await type('Write it somewhere else');
  // Text in the field: Send states its consequence in words, in the outline secondary (never the accent), and its
  // tooltip names the decision it declines.
  await waitFor(() => send().dataset.declines === 'true');
  expect(send().textContent?.trim()).toBe('Decline and send');
  expect(send().classList.contains('secondary')).toBe(true);
  expect(send().classList.contains('primary')).toBe(false);
  expect(send().disabled).toBe(false);
  await waitFor(() => send().title !== 'Declines this request, then sends your message');
  expect(send().title).toMatch(/^Declines this request \(.+\), then sends your message$/);
  send().click();
  await waitFor(() => asks().length === 0);
  expect(rpc.mock.calls.filter(([method]) => method === 'permissions.answer').map(([, params]) => (params as { decision: string }).decision)).toEqual(['deny']);
  // Never an answer to the ask, never part of the turn that asked: its own turn after it.
  await waitFor(() => !store.busy && store.composerStates['t-trace']?.queued.length === 0
    && store.openThread!.messages.some((message) => message.role === 'user' && message.parts.some((part) => part.type === 'text' && part.text === 'Write it somewhere else')));
  const sent = store.openThread!.messages.find((message) => message.role === 'user' && message.parts.some((part) => part.type === 'text' && part.text === 'Write it somewhere else'))!;
  expect(sent.turnId).not.toBe(turnId);
});

test('Send now interrupts a turn on the default model, though the chips show the model it resolves to', async () => {
  await mountOnFake(40);
  await store.open('t-trace');
  await store.client!.call('threads.update', { threadId: 't-trace', model: null });
  await waitFor(() => store.openThread?.model === null);
  const turn = await store.client!.call('turns.start', { threadId: 't-trace', prompt: 'Keep reading [tools]' });
  await waitFor(() => store.openThread?.status === 'running');
  await type('Focus on this detail');
  press('Enter');
  await waitFor(() => store.composerStates['t-trace']?.queued.length === 1);
  query<HTMLButtonElement>('[data-testid=composer-send-now]').click();
  await waitFor(() => store.composerStates['t-trace']?.queued.length === 0);
  const thread = await store.client!.call('threads.get', { threadId: 't-trace' });
  expect(thread.turns.find(row => row.id === turn.id)?.status).toBe('stopped');
  expect(thread.messages.find(message => message.role === 'user' && message.parts.some(part => part.type === 'text' && part.text === 'Focus on this detail'))?.turnId).not.toBe(turn.id);
  await waitFor(() => !store.busy);
});

test('Send now stops the old turn and starts the follow-up through the core', async () => {
  const core = new TestComposerCore();
  await mountOnFake(40, undefined, core);
  await store.open('t-trace');
  await type('Keep reading [tools]');
  press('Enter');
  await waitFor(() => store.openThread?.status === 'running');
  const rpc = vi.spyOn(store.client!, 'call');
  await type('Focus on this detail');
  press('Enter');
  await waitFor(() => store.composerStates['t-trace']?.queued.length === 1);
  query<HTMLButtonElement>('[data-testid=composer-send-now]').click();
  await waitFor(() => store.composerStates['t-trace']?.queued.length === 0 && !store.composerStates['t-trace']?.sending);
  expect(store.openThread?.status).toBe('running');
  expect(core.steer).not.toHaveBeenCalled();
  expect(core.start).toHaveBeenCalledTimes(1);
  expect(store.openThread?.turns.at(-2)?.status).toBe('stopped');
  expect(rpc.mock.calls.filter(([method]) => method === 'turns.steer')).toHaveLength(0);
  expect(rpc.mock.calls.filter(([method]) => method === 'turns.stop')).toHaveLength(0);
  await waitFor(() => !store.busy);
});

test('/goal is the one goal row in the slash menu and starts a plain goal', async ({ app: _app }) => {
  await store.open('t-trace');
  await type('/goa');
  await waitFor(() => slashMenu() !== null);
  expect(slashRows().filter(row => row.startsWith('goal'))).toEqual(['goal']);
  const call = vi.spyOn(store.client!, 'call');
  await type('/goal Rename the empty state');
  press('Enter');
  await waitFor(() => document.querySelector('[data-testid=activity-goal]')?.textContent?.includes('Goal') === true);
  expect(call.mock.calls.find(([method]) => method === 'threads.activity.set')?.[1]).toMatchObject({ goal: { objective: 'Rename the empty state' } });
  await store.stop();
  await waitFor(() => !store.busy);
});

test('a running loop turn leaves Stop to the loop bar: no Stop square, no second Working line', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  store.openThread!.status = 'running';
  flushSync();
  await waitFor(() => document.querySelector('[data-testid=composer-stop]') !== null);
  store.openThread!.activity = { goal: null, tasks: [], loop: { prompt: 'hello', intervalMs: 0, maxIterations: 10, status: 'active', iterations: 6, nextRunAt: null, error: null, history: [] } };
  flushSync();
  expect(document.querySelector('[data-testid=composer-stop]')).toBeNull();
  await type('abc queued');
  flushSync();
  expect(document.querySelector('[data-testid=agent-dock-label]')).toBeNull();
  store.openThread!.status = 'idle';
});

test('goal and loop coexist above the composer with expandable agent tasks', async ({ app: _app }) => {
  await store.open('t-trace');
  const call = vi.spyOn(store.client!, 'call');
  await type('/goal Finish the release');
  press('Enter');
  await waitFor(() => document.querySelector('[data-testid=activity-goal]') !== null);
  expect(call.mock.calls.some(([method, params]) => method === 'threads.activity.set' && 'goal' in params)).toBe(true);
  await store.stop();
  await waitFor(() => !store.busy);
  await type('/loop 5m Check CI');
  press('Enter');
  await waitFor(() => document.querySelector('[data-testid=activity-loop]') !== null);
  await store.stop();
  await waitFor(() => !store.busy);
  store.openThread!.activity!.tasks = [
    { id: '1', text: 'Run checks', status: 'completed' },
    { id: '2', text: 'Review the result', status: 'in_progress' }
  ];
  await waitFor(() => document.querySelector('[data-testid=activity-tasks-toggle]') !== null);
  const toggle = query<HTMLButtonElement>('[data-testid=activity-tasks-toggle]');
  expect(toggle.getAttribute('aria-expanded')).toBe('false');
  toggle.click();
  await waitFor(() => toggle.getAttribute('aria-expanded') === 'true');
  expect(query('[data-testid=activity-tasks]').textContent).toContain('Review the result');
  expect(query('[data-testid=thread-activity]').textContent).toContain('Finish the release');
  expect(query('[data-testid=activity-loop]').textContent).toContain('Iteration');
  expect(query('[data-testid=activity-loop] .objective').getAttribute('title')).toBe('Check CI');
});

test('a /loop leaves the box as it goes: what is typed meanwhile is its own message, and a refused one comes back', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => !store.busy);
  const client = store.client!;
  const original = client.call.bind(client);
  let release: (() => void) | null = null;
  let refuse = false;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method !== 'threads.activity.set') return original(method as never, params as never);
    if (refuse) return Promise.reject(new RpcFailure({ code: RpcErrorCode.Refused, message: 'no loop now' }));
    return new Promise(resolve => { release = () => resolve(original(method as never, params as never)); });
  }) as typeof client.call);
  await type('/loop 3 first_loop');
  press('Enter');
  await waitFor(() => release !== null);
  expect(input().value).toBe('');
  await type('/loop 3 second_loop');
  press('Enter');
  await waitFor(() => (store.composerStates['t-trace']?.queued.length ?? 0) === 1);
  expect(store.composerStates['t-trace']!.queued.map(entry => entry.text)).toEqual(['/loop 3 second_loop']);
  expect(input().value).toBe('');
  release!();
  // Each command is its own loop: the second, queued, never joins the first one's prompt.
  await waitFor(() => ['first_loop', 'second_loop'].includes(store.openThread?.activity?.loop?.prompt ?? ''));
  expect(input().value).toBe('');
  await store.stop();
  await waitFor(() => !store.busy);
  store.composerStates['t-trace']!.queued = [];
  refuse = true;
  await type('/loop 2 refused');
  press('Enter');
  await waitFor(() => input().value === '/loop 2 refused');
});

test('all queued prompts run together on their thread without reopening it', async ({ app: _app }) => {
  await store.open('t-trace');
  await store.send('question');
  await waitFor(() => store.openThread?.status === 'waiting');
  const question = store.pendingQuestions.find(item => item.threadId === 't-trace')!;
  // The composer would answer the question: folding it sets it aside to queue ordinary prompts.
  await waitFor(() => document.querySelector('[data-testid=composer-reply]') !== null);
  query<HTMLButtonElement>('[data-testid=activity-question-toggle]').click();
  await type('first queued prompt');
  press('Enter');
  await type('second queued prompt');
  press('Enter');
  await type('third queued prompt');
  press('Enter');
  await waitFor(() => input().value === '');
  await store.open('t-descriptors');
  await waitFor(() => store.openThread?.id === 't-descriptors');
  await store.answerQuestion('t-trace', question.id, [], 'Continue');
  await waitFor(() => store.composerStates['t-trace']?.queued.length === 0 && !store.composerStates['t-trace']?.sending);
  expect(store.openThread?.id).toBe('t-descriptors');
  await store.open('t-trace');
  await waitFor(() => store.openThread!.messages.filter((m) => m.role === 'user').length === 3 && !store.busy);
  expect(store.openThread!.messages.filter((m) => m.role === 'user').slice(2).map((m) => m.parts)).toEqual([
    [{ type: 'text', text: 'first queued prompt\n\nsecond queued prompt\n\nthird queued prompt' }]
  ]);
  // The batch belongs to t-trace, even after switching to another thread.
  const other = await store.client!.call('threads.get', { threadId: 't-descriptors' });
  expect(other.messages.some((m) => m.parts.some((p) => p.type === 'text' && p.text.includes('queued prompt')))).toBe(false);
});



test('a draft keeps its prompt in the created thread when turns.start fails', async ({ app: _app }) => {
  store.startDraft();
  await waitFor(() => store.draft !== null);
  const client = store.client!;
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((method, params) => {
    if (method === 'turns.start') return Promise.reject(new Error('draft turn refused'));
    return call(method, params);
  });
  await type('the first prompt must survive');
  press('Enter');
  await waitFor(() => store.error === 'draft turn refused');
  expect(store.openThread?.title).toBe('the first prompt must survive');
  expect(input().value).toBe('the first prompt must survive');
});

test('a pending send cannot duplicate a turn or erase text typed for the next prompt', async ({ app: _app }) => {
  await store.open('t-trace');
  const client = store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  const rpc = vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'turns.start') await gate;
    return call(method, params);
  });
  await type('send this once');
  press('Enter');
  press('Enter');
  await type('still composing the next prompt');
  paste(pngFile('next.png'));
  await waitFor(() => input().value.includes('[Image 1]'));
  release();
  await waitFor(() => store.busy);
  expect(input().value).toBe('still composing the next prompt [Image 1] ');
  expect(store.composerStates['t-trace']!.attachments.map(item => item.name)).toEqual(['next.png']);
  expect(rpc.mock.calls.filter(([method]) => method === 'turns.start')).toHaveLength(1);
});

test('a prompt on its way when the app dies comes back after a restart, its images too, and reaches the thread once', async ({ app: _app }) => {
  await openIdle('t-trace');
  const client = store.client!;
  const call = client.call.bind(client);
  const starts: string[] = [];
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    // A prompt and its picture uploading over a slow link: the app dies before the core has it.
    if (method === 'turns.start') { starts.push((params as { clientRequestId: string }).clientRequestId); return new Promise(() => {}); }
    return call(method, params);
  });
  await type('a long prompt in flight ');
  paste(pngFile('flight.png'));
  await waitFor(() => chips().length === 1);
  press('Enter');
  await waitFor(() => starts.length === 1 && input().value === '');
  await new Promise(resolve => setTimeout(resolve, 0));
  // No pagehide, no flush: the page is gone. The next app reads the synchronous backup the old one left.
  const core = (client as FakeClient).core!;
  const next = new Store();
  next.machineId = store.machineId;
  next.endpointUrl = store.endpointUrl;
  const recoveringCore = new TestComposerCore();
  const restarted = new FakeClient({ delayMs: 0, composerState: recoveringCore });
  const nextStarts: string[] = [];
  const nextCall = restarted.call.bind(restarted);
  vi.spyOn(restarted, 'call').mockImplementation(async (method, params) => {
    if (method === 'turns.start') nextStarts.push((params as { clientRequestId: string }).clientRequestId);
    return nextCall(method, params);
  });
  await restarted.connect();
  restarted.core!.hostname = core.hostname;
  restarted.core!.dataDir = core.dataDir;
  next.attach(restarted);
  try {
    await next.connect();
    // Asked again under the id it first went out with, so a core that did take it answers with that turn.
    await waitFor(() => recoveringCore.start.mock.calls.length === 1, 2000);
    expect(recoveringCore.start.mock.calls.map(([params]) => params.clientRequestId)).toEqual(starts);
    expect(nextStarts).toEqual([]);
    await waitFor(() => (next.composerStates['t-trace']?.queued.length ?? 0) === 0, 2000);
    const thread = await restarted.call('threads.get', { threadId: 't-trace' });
    const sent = thread.messages.filter(message => message.role === 'user' && message.parts.some(part => part.type === 'text' && part.text.includes('a long prompt in flight')));
    expect(sent).toHaveLength(1);
    expect(sent[0]!.parts.filter(part => part.type === 'image')).toHaveLength(1);
  } finally { next.detach(); restarted.close(); }
});

test('a new conversation whose creation is on its way when the app dies comes back as its draft, image included', async ({ app: _app }) => {
  store.startDraft(store.projects[0]!.id);
  await waitFor(() => store.draft !== null);
  const client = store.client!;
  const call = client.call.bind(client);
  let creating = false;
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'threads.create') { creating = true; return new Promise(() => {}); }
    return call(method, params);
  });
  await type('the first prompt of a new conversation ');
  paste(pngFile('first.png'));
  await waitFor(() => chips().length === 1);
  press('Enter');
  await waitFor(() => creating && input().value === '');
  await new Promise(resolve => setTimeout(resolve, 0));
  const core = (client as FakeClient).core!;
  const next = new Store();
  next.machineId = store.machineId;
  next.endpointUrl = store.endpointUrl;
  const restarted = new FakeClient({ delayMs: 0 });
  await restarted.connect();
  restarted.core!.hostname = core.hostname;
  restarted.core!.dataDir = core.dataDir;
  next.attach(restarted);
  try {
    await next.connect();
    // Its conversation may or may not exist: the words wait in their draft, nothing starts by itself.
    await waitFor(() => next.draftEntries.some(row => row.text.startsWith('the first prompt of a new conversation')), 2000);
    const id = next.draftEntries.find(row => row.text.startsWith('the first prompt of a new conversation'))!.id;
    next.startDraft(store.projects[0]!.id, { draftId: id });
    expect(next.composerStates.draft?.text).toBe('the first prompt of a new conversation [Image 1] ');
    expect(next.composerStates.draft?.attachments.map(item => item.name)).toEqual(['first.png']);
    expect(next.composerStates.draft?.queued).toEqual([]);
  } finally { next.detach(); restarted.close(); }
});

// -- images -------------------------------------------------------------------

/** One transparent pixel, the smallest real PNG. */
const PIXEL =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

function pngFile(name = 'pixel.png'): File {
  const bytes = Uint8Array.from(atob(PIXEL), (character) => character.charCodeAt(0));
  return new File([bytes], name, { type: 'image/png' });
}

/**
 * jsdom builds neither `DataTransfer` nor `ClipboardEvent`, so the paste lands
 * as a plain event carrying the same `clipboardData` shape the handler reads.
 */
function paste(file: File): void {
  const event = new Event('paste', { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'clipboardData', {
    value: { items: [{ kind: 'file', type: file.type, getAsFile: () => file }] }
  });
  input().dispatchEvent(event);
}

function pasteText(text: string): boolean {
  const event = new Event('paste', { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'clipboardData', { value: { items: [], getData: () => text } });
  return input().dispatchEvent(event);
}

test('pasting a key waits outside the draft and undo history, then replaces just the selection with safe text', async ({ app: _app }) => {
  await openIdle('t-trace');
  await type('Keep this sentence');
  input().setSelectionRange(5, 9);
  const key = 'sk-' + 'sample'.repeat(7);
  expect(pasteText('normal text')).toBe(true);
  expect(pasteText(`using ${key}`)).toBe(false);
  await waitFor(() => document.querySelector('[data-testid=paste-key]') !== null);
  const dialog = query('[data-testid=paste-key]');
  expect(dialog.textContent).not.toContain(key);
  expect(dialog.querySelector('[aria-checked=true]')?.textContent).toBe(strings.secrets.lifetimes.hour);
  expect(input().value).toBe('Keep this sentence');
  expect(JSON.stringify(store.composerStates)).not.toContain(key);
  query('[data-testid=protect-key]').click();
  await waitFor(() => input().value.includes('secret:sec_'));
  expect(input().value).toMatch(/^Keep using secret:sec_\w+ sentence$/);
  expect(JSON.stringify(store.composerStates)).not.toContain(key);
  input().focus();
  press('z', { ctrlKey: true });
  await waitFor(() => input().value === 'Keep this sentence');
});

test('Settings opening over the conversation closes the pasted key', async ({ app: _app }) => {
  await openIdle('t-trace');
  expect(pasteText('sk-' + 'sample'.repeat(7))).toBe(false);
  await waitFor(() => document.querySelector('[data-testid=paste-key]') !== null);
  store.showSettings();
  await waitFor(() => document.querySelector('[data-testid=paste-key]') === null);
});

test('pasted keys are previewed in order and revealed individually without entering the draft', async ({ app: _app }) => {
  await openIdle('t-trace');
  const first = 'sk-' + 'sample'.repeat(5) + '1234';
  const next = 'hf_' + 'another'.repeat(5) + '5678';
  const raw = [first, next, first].join('\n');
  expect(pasteText(raw)).toBe(false);
  await waitFor(() => document.querySelector('[data-testid=paste-key]') !== null);
  const dialog = query('[data-testid=paste-key]');
  const keys = () => [...dialog.querySelectorAll('li code')].map(code => code.textContent);
  expect(keys()).toEqual([expect.stringMatching(/^sk-.*1234$/), expect.stringMatching(/^hf_.*5678$/)]);
  expect(dialog.innerHTML).not.toContain(first);
  expect(dialog.innerHTML).not.toContain(next);
  const buttons = dialog.querySelectorAll<HTMLButtonElement>('li button');
  buttons[1]!.click();
  await waitFor(() => keys()[1] === next);
  expect(dialog.innerHTML).not.toContain(first);
  expect(input().value).toBe('');
  expect(JSON.stringify(store.composerStates)).not.toContain(next);
  buttons[0]!.click();
  await waitFor(() => keys()[0] === first && !dialog.innerHTML.includes(next));
  window.dispatchEvent(new Event('blur'));
  await waitFor(() => !dialog.innerHTML.includes(first));
  query('[data-testid=protect-key]').click();
  await waitFor(() => input().value.includes('secret:sec_'));
  const refs = input().value.split('\n');
  expect(refs).toHaveLength(3);
  expect(refs.every(ref => /^secret:sec_paste_\w+$/.test(ref))).toBe(true);
  expect(refs[0]).toBe(refs[2]);
  expect(refs[0]).not.toBe(refs[1]);
  await waitFor(() => document.querySelector('[data-testid=paste-key]') === null);
  expect(pasteText(first)).toBe(false);
  await waitFor(() => document.querySelectorAll('[data-testid=paste-key] li').length === 1);
  expect(query('[data-testid=paste-key]').innerHTML).not.toContain(first);
});

test('the paste limit allows a full batch and keeps an oversized batch out of the draft until override', async ({ app: _app }) => {
  await openIdle('t-trace');
  const max = SECRET_PASTE_BATCH_LIMIT;
  const keys = Array.from({ length: max + 1 }, (_, i) => 'sk-' + 'sample'.repeat(6) + i);
  expect(pasteText(keys.slice(0, max).join('\n'))).toBe(false);
  await waitFor(() => document.querySelector('[data-testid=protect-key]') !== null);
  expect(query<HTMLButtonElement>('[data-testid=protect-key]').disabled).toBe(false);
  press('Escape');
  await waitFor(() => document.querySelector('[data-testid=paste-key]') === null);

  const raw = keys.join('\n');
  expect(pasteText(raw)).toBe(false);
  await waitFor(() => document.activeElement?.matches('[data-testid=paste-key]') === true);
  const dialog = query('[data-testid=paste-key]');
  expect(dialog.querySelectorAll('li')).toHaveLength(max);
  expect(dialog.querySelector('[role=alert]')?.textContent).toBe(fill(strings.secrets.tooMany, { max: String(max) }));
  expect(query<HTMLButtonElement>('[data-testid=protect-key]').disabled).toBe(true);
  expect(input().value).toBe('');
  query('[data-testid=paste-anyway]').click();
  expect(input().value).toBe(raw);
});

test('Escape discards the paste and only Paste anyway inserts the original text', async ({ app: _app }) => {
  await type('Start ');
  const raw = 'API_KEY=synthetic-value';
  expect(pasteText(raw)).toBe(false);
  await waitFor(() => document.querySelector('[data-testid=paste-key]') !== null);
  expect(query('[data-testid=paste-key] code').textContent).toBe('••••ue');
  press('Escape');
  await waitFor(() => document.querySelector('[data-testid=paste-key]') === null);
  expect(input().value).toBe('Start ');
  expect(pasteText(raw)).toBe(false);
  await waitFor(() => document.querySelector('[data-testid=paste-key]') !== null);
  query('[data-testid=paste-anyway]').click();
  expect(input().value).toBe('Start ' + raw);
});

test.each(['plain', null] as const)('a plain link (%s, null from an older core) never receives the pasted value even when Protect is clicked', async link => {
  await mountOnFake(0);
  store.attach(new FakeClient({ delayMs: 0, link }));
  await store.connect();
  const client = store.client!;
  const call = client.call.bind(client);
  const sent: string[] = [];
  client.call = ((method: Parameters<typeof call>[0], params: never) => {
    sent.push(JSON.stringify(params));
    return call(method, params);
  }) as typeof client.call;
  await type('Unchanged');
  expect(pasteText('API_KEY=synthetic-value')).toBe(false);
  await waitFor(() => document.querySelector('[data-testid=protect-key]') !== null);
  query('[data-testid=protect-key]').click();
  await waitFor(() => document.querySelector('[data-testid=paste-key] [role=alert]')?.textContent === strings.secrets.plainLinkPaste);
  expect(sent.join('')).not.toContain('synthetic-value');
  expect(input().value).toBe('Unchanged');
});

function chips(): HTMLElement[] {
  return Array.from(document.querySelectorAll<HTMLElement>('[data-testid=composer-attachment]'));
}

/** Every file shows as a tile at once; true once none is still being read. */
function loaded(): boolean {
  return document.querySelector('[data-testid=composer-attachment][data-loading]') === null;
}

test('undo restores a completed upload that can still be sent', async ({ app: _app }) => {
  await openIdle('t-trace');
  const call = vi.spyOn(store.client!, 'call');
  paste(new File([new Uint8Array(6 * 1024 * 1024)], 'archive.zip', { type: 'application/zip' }));
  await waitFor(() => chips().length === 1 && loaded());
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => chips().length === 0);
  input().focus();
  press('z', { ctrlKey: true });
  await waitFor(() => chips().length === 1 && loaded());
  expect(call.mock.calls.some(([method]) => method === 'attachments.cancel')).toBe(false);
  press('Enter');
  await waitFor(() => document.querySelector('[data-testid=file-part]') !== null);
  const sent = store.openThread!.messages.filter(message => message.role === 'user').at(-1)!;
  expect(sent.parts).toContainEqual(expect.objectContaining({ type: 'file', name: 'archive.zip', data: expect.stringMatching(/^upload:/) }));
});

test('a pasted image becomes a chip, comes off again, and rides the prompt', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  // The echo agent reads images, so the bar offers its "+" with the paperclip in it.
  await waitFor(() => document.querySelector('[data-testid=composer-options]') !== null);

  paste(pngFile());
  await waitFor(() => chips().length === 1 && loaded());
  expect(chips()[0]?.getAttribute('title')).toBe('[Image 1] · pixel.png');
  // No decoder here to make a thumbnail: the tile draws the picture by URL, never a data: string.
  const tile = query<HTMLImageElement>('[data-testid=composer-attachment] img').getAttribute('src');
  expect(tile).toMatch(/^blob:/);
  input().focus();
  query<HTMLButtonElement>('[data-testid=composer-image-open]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') !== null);
  expect(document.activeElement).toBe(input());
  await type('Keep writing while looking');
  expect(query<HTMLImageElement>('[data-testid=composer-image-preview] img').getAttribute('src')).toBe(tile);
  press('Escape');
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') === null);
  expect(input().value).toBe('Keep writing while looking');
  query<HTMLButtonElement>('[data-testid=composer-image-open]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') !== null);
  input().dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }));
  query('[data-testid=composer-image-preview] img').dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }));
  expect(document.querySelector('[data-testid=composer-image-preview]')).not.toBeNull();
  const outside = document.createElement('button');
  document.body.appendChild(outside);
  outside.focus();
  outside.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }));
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') === null);
  expect(document.activeElement).toBe(outside);
  expect(input().value).toBe('Keep writing while looking');
  outside.remove();
  // A second click on the tile, or one on the enlarged picture, puts it away.
  query<HTMLButtonElement>('[data-testid=composer-image-open]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') !== null);
  query<HTMLButtonElement>('[data-testid=composer-image-open]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') === null);
  query<HTMLButtonElement>('[data-testid=composer-image-open]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') !== null);
  query<HTMLButtonElement>('[data-testid=composer-image-shrink]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') === null);
  expect(input().value).toBe('Keep writing while looking');
  query<HTMLButtonElement>('[data-testid=composer-image-open]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') !== null);

  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-attachments]') === null);
  expect(document.querySelector('[data-testid=composer-image-preview]')).toBeNull();

  paste(pngFile());
  await waitFor(() => chips().length === 1);
  await type('look at this');
  input().focus();
  press('Enter');
  await waitFor(() => (store.openThread?.messages.length ?? 0) >= 4 && !store.busy);

  const sent = store.openThread!.messages.filter((m) => m.role === 'user').at(-1)!;
  expect(sent.parts[0]).toEqual({ type: 'text', text: 'look at this' });
  expect(sent.parts[1]).toEqual({
    type: 'image',
    mimeType: 'image/png',
    data: PIXEL,
    alt: 'pixel.png'
  });
  // The timeline draws it under the text of that bubble.
  await waitFor(() => document.querySelectorAll('[data-testid=image-part]').length === 1);

  const answer = store
    .openThread!.messages.at(-1)!
    .parts.filter((part) => part.type === 'text')
    .map((part) => (part.type === 'text' ? part.text : ''))
    .join('');
  expect(answer.startsWith('[image image/png, 70 bytes, pixel.png] ')).toBe(true);
  expect(answer.endsWith('look at this')).toBe(true);

  // What went out left the composer, text and picture together.
  expect(input().value).toBe('');
  expect(document.querySelector('[data-testid=composer-attachments]')).toBeNull();
});

test('a picture tile draws a small thumbnail, the preview the bytes by URL, both revoked when it leaves', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  await waitFor(() => document.querySelector('[data-testid=composer-options]') !== null);
  let made = 0;
  const created = vi.fn((blob: Blob) => `blob:test/${++made}-${blob.type}`);
  const revoked = vi.fn();
  const decoded = vi.fn(async (_blob: Blob, _options?: ImageBitmapOptions) => ({ width: 1, height: 1, close: vi.fn() }));
  class Canvas {
    constructor(readonly width: number, readonly height: number) {}
    getContext() { return { drawImage: vi.fn(), imageSmoothingQuality: 'low' }; }
    async convertToBlob(options: ImageEncodeOptions) { return new Blob(['thumb'], { type: options.type }); }
  }
  const native = { createObjectURL: URL.createObjectURL, revokeObjectURL: URL.revokeObjectURL };
  const drawing = { createImageBitmap: globalThis.createImageBitmap, OffscreenCanvas: globalThis.OffscreenCanvas };
  Object.assign(URL, { createObjectURL: created, revokeObjectURL: revoked });
  // Assigned rather than stubbed: unstubbing would also take the setup's ResizeObserver away.
  Object.assign(globalThis, { createImageBitmap: decoded, OffscreenCanvas: Canvas });
  try {
    paste(pngFile());
    await waitFor(() => document.querySelector('[data-testid=composer-attachment] img') !== null);
    const tile = query<HTMLImageElement>('[data-testid=composer-attachment] img').getAttribute('src');
    // The tile never decodes the picture whole: it draws a WebP made once at twice its size.
    expect(tile).toBe('blob:test/1-image/webp');
    expect(decoded).toHaveBeenCalledTimes(1);
    expect(decoded.mock.calls[0]![1]).toMatchObject({ resizeWidth: 1, resizeHeight: 1 });

    query<HTMLButtonElement>('[data-testid=composer-image-open]').click();
    await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') !== null);
    expect(query<HTMLImageElement>('[data-testid=composer-image-preview] img').getAttribute('src')).toBe('blob:test/2-image/png');
    await type('one more letter');
    expect(created).toHaveBeenCalledTimes(2);

    query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
    await waitFor(() => document.querySelector('[data-testid=composer-attachments]') === null);
    expect(revoked.mock.calls.map(([url]) => url).sort()).toEqual(['blob:test/1-image/webp', 'blob:test/2-image/png']);
  } finally {
    Object.assign(globalThis, drawing);
    Object.assign(URL, native);
  }
});

/** The field while a question at the top of the box takes a written answer beside its options: Send reads Answer and answers it. */
const ANSWER_PLACEHOLDER = strings.composer.answerPlaceholder;
const ANSWER_LABEL = 'Answer';
const sendWords = () => query('[data-testid=composer-send]').textContent?.trim();

/** The question's card at the end of the timeline. */
function pendingCard(): HTMLElement {
  return query('[data-testid=thread-decision] [data-testid=question-card][data-state=pending]');
}

test('a waiting question takes the composer as its free answer, with the card pick and a photo', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  await type('one question please');
  press('Enter');
  // The question takes the composer only once the typing pause has run out:
  // a budget counted in attempts of at least 2 ms each, well past that pause.
  await waitFor(() => document.querySelector('[data-testid=composer-reply]') !== null, TYPING_PAUSE_MS);
  expect(input().placeholder).toBe(ANSWER_PLACEHOLDER);
  // One commit: the composer's Send reads Answer, and the card has no Answer of its own and no hint line repeating the placeholder.
  expect(sendWords()).toBe(ANSWER_LABEL);
  expect(pendingCard().querySelector('[data-testid=question-submit]')).toBeNull();
  expect(pendingCard().querySelector('[data-testid=question-skip]')?.textContent?.trim()).toBe(strings.chat.questionSkip);
  expect(pendingCard().textContent).not.toContain(ANSWER_PLACEHOLDER);
  // Nothing picked or typed: Answer is disabled and its tooltip says what makes it act.
  const waits = query<HTMLButtonElement>('[data-testid=composer-send]');
  expect([waits.disabled, waits.classList.contains('primary'), waits.title]).toEqual([true, false, strings.chat.questionPickOrType]);
  // The question is written once, at the top of the composer card: the timeline draws no second copy.
  expect(document.querySelectorAll('[data-testid=question-text]')).toHaveLength(1);
  expect(document.querySelector('[data-testid=composer] [data-testid=thread-decision] [data-testid=question-text]')).not.toBeNull();
  expect(document.querySelector('[data-testid=timeline] [data-testid=question-text]')).toBeNull();
  expect(document.querySelector('[data-testid=timeline] [data-testid=question-waiting]')).toBeNull();
  expect(document.querySelector('[data-testid=question-reply-hint]')).toBeNull();

  // Folding the question gives the composer back to ordinary messages; opened again, the card offers it again.
  query<HTMLButtonElement>('[data-testid=activity-question-toggle]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-reply]') === null);
  expect(sendWords()).not.toBe(ANSWER_LABEL);
  query<HTMLButtonElement>('[data-testid=activity-question-toggle]').click();
  await waitFor(() => pendingCard().querySelector('[data-testid=question-write]') !== null);
  // Set aside, the box sends messages: the card answers its picks with its own Answer.
  expect(pendingCard().querySelector('[data-testid=question-submit]')).not.toBeNull();
  expect(document.querySelector('[data-testid=composer-reply]')).toBeNull();
  pendingCard().querySelector<HTMLButtonElement>('[data-testid=question-write]')!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-reply]') !== null);

  pendingCard().querySelector<HTMLButtonElement>('[data-option=short]')!.click();
  flushSync();
  // A pick is enough: Answer turns primary.
  const live = query<HTMLButtonElement>('[data-testid=composer-send]');
  expect([live.disabled, live.classList.contains('primary'), live.title]).toEqual([false, true, '']);
  await type('one line please');
  paste(pngFile('mockup.png'));
  await waitFor(() => chips().length === 1);
  const call = vi.spyOn(store.client!, 'call');
  input().focus();
  press('Enter');
  await waitFor(() => document.querySelector('[data-testid=question-card][data-state=pending]') === null);
  const answered = call.mock.calls.find(([method]) => method === 'questions.answer')?.[1] as
    { optionIds: string[]; text: string; attachments?: { kind: string; name?: string }[] };
  // The pasted photo keeps its reference in the text, as it does in a prompt.
  expect(answered).toMatchObject({ optionIds: ['short'], text: 'one line please [Image 1]' });
  expect(answered.attachments?.map((file) => [file.kind, file.name])).toEqual([['image', 'mockup.png']]);
  // The answer left the composer, which writes ordinary messages again.
  expect(input().value).toBe('');
  expect(chips()).toHaveLength(0);
  await waitFor(() => !store.busy && document.querySelector('[data-testid=composer-reply]') === null);
  expect(input().placeholder).not.toBe(ANSWER_PLACEHOLDER);
  expect(call.mock.calls.filter(([method]) => method === 'turns.start')).toHaveLength(0);
});

test('while a question takes the field during a turn, its button is Answer alone and the foot\'s line holds Stop', async ({ app: _app }) => {
  await openQuestionReply();
  store.openThread!.status = 'running';
  flushSync();
  // No Stop in the field: an empty field shows Answer, disabled, with its reason.
  expect(document.querySelector('[data-testid=composer-stop]')).toBeNull();
  const sendButton = query<HTMLButtonElement>('[data-testid=composer-send]');
  expect(sendButton.disabled).toBe(true);
  expect(sendWords()).toBe(ANSWER_LABEL);
  // The turn's Stop is on the foot's waiting line, said as Working.
  await waitFor(() => document.querySelector('[data-testid=agent-dock-stop]') !== null);
  expect(query('[data-testid=agent-dock-label]').textContent).toBe(strings.chat.working);
  const stop = vi.spyOn(store, 'stop').mockResolvedValue(undefined as never);
  query<HTMLButtonElement>('[data-testid=agent-dock-stop]').click();
  await waitFor(() => stop.mock.calls.length === 1);
  stop.mockRestore();
  // Typed words make it live, and it sends them as the answer, never as a turn.
  await type('port 4000');
  expect(query<HTMLButtonElement>('[data-testid=composer-send]').disabled).toBe(false);
  const call = vi.spyOn(store.client!, 'call');
  query<HTMLButtonElement>('[data-testid=composer-send]').click();
  await waitFor(() => call.mock.calls.some(([method]) => method === 'questions.answer'));
  expect(call.mock.calls.find(([method]) => method === 'questions.answer')?.[1]).toMatchObject({ text: 'port 4000' });
  expect(call.mock.calls.filter(([method]) => method === 'turns.start')).toHaveLength(0);
});

test('the second click of a double click on Send never stops the turn the first one began', async ({ app: _app }) => {
  await openIdle('t-trace');
  const press = (id: string, detail: number, timeStamp: number) => {
    const event = new MouseEvent('click', { bubbles: true, detail });
    Object.defineProperty(event, 'timeStamp', { value: timeStamp });
    query<HTMLButtonElement>(`[data-testid=${id}]`).dispatchEvent(event);
  };
  const start = vi.spyOn(store, 'send').mockResolvedValue(true as never);
  const stop = vi.spyOn(store, 'stop').mockResolvedValue(undefined as never);
  await type('Do it');
  press('composer-send', 1, 1_000);
  await type('');
  store.openThread!.status = 'running';
  flushSync();
  await waitFor(() => document.querySelector('[data-testid=composer-stop]') !== null);
  press('composer-stop', 2, 1_200);
  expect(stop).not.toHaveBeenCalled();
  press('composer-stop', 1, 1_250);
  expect(stop).toHaveBeenCalledTimes(1);
  // Somebody who keeps clicking means Stop: the browser counts on, and the third click ends the turn.
  press('composer-stop', 3, 1_300);
  expect(stop).toHaveBeenCalledTimes(2);

  // A phone that counts no taps: the time between them tells.
  touchKeyboard();
  press('composer-stop', 1, 1_250);
  expect(stop).toHaveBeenCalledTimes(2);
  press('composer-stop', 1, 1_400);
  expect(stop).toHaveBeenCalledTimes(3);
  start.mockRestore();
  stop.mockRestore();
  store.openThread!.status = 'idle';
  flushSync();
});

test('while a turn runs, typed words take the round button for Send and the turn\'s Stop waits on the foot\'s line', async ({ app: _app }) => {
  await openIdle('t-trace');
  store.openThread!.status = 'running';
  flushSync();
  // An empty field: the round button is Stop, and the foot has no line of its own.
  await waitFor(() => document.querySelector('[data-testid=composer-stop]') !== null);
  expect(document.querySelector('[data-testid=agent-dock-stop]')).toBeNull();
  // A follow-up typed meanwhile: Send takes the button, and a finger still has a Stop.
  await type('and then the tests');
  await waitFor(() => document.querySelector('[data-testid=composer-stop]') === null);
  await waitFor(() => document.querySelector('[data-testid=agent-dock-stop]') !== null);
  expect(query('[data-testid=agent-dock-label]').textContent).toBe(strings.chat.working);
  const stop = vi.spyOn(store, 'stop').mockResolvedValue(undefined as never);
  query<HTMLButtonElement>('[data-testid=agent-dock-stop]').click();
  await waitFor(() => stop.mock.calls.length === 1);
  stop.mockRestore();
  // Cleared, the field gives Stop back to the button and the line goes.
  await type('');
  await waitFor(() => document.querySelector('[data-testid=composer-stop]') !== null && document.querySelector('[data-testid=agent-dock-stop]') === null);
  store.openThread!.status = 'idle';
  flushSync();
});

test('an ignored async question stays docked while an ordinary message goes out as a turn', async ({ app: _app }) => {
  await openQuestionReply();
  const asked = store.pendingQuestions.find((question) => question.threadId === 't-trace')!;
  expect(query('[data-testid=composer-reply]').dataset.question).toBe(asked.id);
  query<HTMLButtonElement>('[data-testid=activity-question-toggle]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-reply]') === null);
  await send('something else entirely');
  const prompt = store.openThread!.messages.filter((message) => message.role === 'user').at(-1)!;
  expect(prompt.parts).toEqual([{ type: 'text', text: 'something else entirely' }]);
  expect(store.pendingQuestions.map((question) => question.id)).toContain(asked.id);
  expect(document.querySelector('[data-testid=activity-question]')).not.toBeNull();
});

test('a question asked over a draft leaves it an ordinary message until its card is chosen', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  await type('my own steering message');
  // Another client starts a turn that asks without stopping, while the draft is in the box.
  await store.client!.call('turns.start', { threadId: 't-trace', prompt: '[ask] from elsewhere' });
  await waitFor(() => store.pendingQuestions.some((question) => question.threadId === 't-trace'));
  const asked = store.pendingQuestions.find((question) => question.threadId === 't-trace')!;
  await new Promise((resolve) => setTimeout(resolve, TYPING_PAUSE_MS + 50));
  // The pause passed, but the draft predates the question: the box still writes messages.
  expect(document.querySelector('[data-testid=composer-reply]')).toBeNull();
  expect(input().placeholder).not.toBe(ANSWER_PLACEHOLDER);
  expect(input().value).toBe('my own steering message');
  // The card's "Answer in writing" hands the question the box, draft included.
  query<HTMLButtonElement>('[data-testid=question-write]').click();
  await waitFor(() => document.querySelector<HTMLElement>('[data-testid=composer-reply]')?.dataset.question === asked.id);
  expect(input().value).toBe('my own steering message');
});

test('a question asked while the user types takes the emptied composer only after a pause', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  await type('half a thought');
  await type('');
  await store.client!.call('turns.start', { threadId: 't-trace', prompt: '[ask] from elsewhere' });
  await waitFor(() => store.pendingQuestions.some((question) => question.threadId === 't-trace'));
  expect(document.querySelector('[data-testid=composer-reply]')).toBeNull();
  const asked = store.pendingQuestions.find((question) => question.threadId === 't-trace')!;
  // Typing in another thread within that pause does not end this one's.
  await type('');
  await store.open('t-descriptors');
  await waitFor(() => store.openThread?.id === 't-descriptors');
  await type('elsewhere');
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace');
  expect(document.querySelector('[data-testid=composer-reply]')).toBeNull();
  await waitFor(() => document.querySelector<HTMLElement>('[data-testid=composer-reply]')?.dataset.question === asked.id, 2000);
  expect(input().placeholder).toBe(ANSWER_PLACEHOLDER);
  // Once released, typing again does not hand the box back to messages.
  await type('my answer');
  expect(query('[data-testid=composer-reply]').dataset.question).toBe(asked.id);
});

test('a question card\'s own submit never answers with a file still being read', async ({ app: _app }) => {
  await openQuestionReply();
  const asked = store.pendingQuestions.find((question) => question.threadId === 't-trace')!;
  await type('here are the notes');
  let release!: () => void;
  const read = FileReader.prototype.readAsDataURL;
  vi.spyOn(FileReader.prototype, 'readAsDataURL').mockImplementation(function (this: FileReader, blob: Blob) { release = () => read.call(this, blob); });
  paste(new File(['notes'], 'notes.txt', { type: 'text/plain' }));
  await waitFor(() => chips().length === 1 && !loaded());
  const call = vi.spyOn(store.client!, 'call');
  // The card's submit (`sendAnswer`) does not go through the box's Send, which waits.
  expect(await sendAnswer(store, asked)).toBe(false);
  expect(call.mock.calls.some(([method]) => method === 'questions.answer')).toBe(false);
  expect(store.error).toBe('A file is still loading. Answer once it is ready.');
  release();
  await waitFor(() => loaded());
  expect(await sendAnswer(store, asked)).toBe(true);
  const answered = call.mock.calls.find(([method]) => method === 'questions.answer')![1] as { attachments?: { data: string }[] };
  expect(answered.attachments?.map(file => file.data)).toEqual([btoa('notes')]);
});

test('a question card does not take a sent message being edited as its answer', async ({ app: _app }) => {
  await openQuestionReply();
  const row = Array.from(document.querySelectorAll('[data-testid=message][data-role=user]')).find(row => row.querySelector('[data-testid=text-part]')?.textContent === 'check this [ask]')!;
  row.querySelector<HTMLButtonElement>('[data-testid=message-edit]')!.click();
  await waitFor(() => input().value === 'check this [ask]');
  const editing = store.composerStates['t-trace']!.editing;
  expect(editing).toBeTruthy();
  expect(document.querySelector('[data-testid=composer-reply]')).toBeNull();
  const call = vi.spyOn(store.client!, 'call');
  pendingCard().querySelector<HTMLButtonElement>('[data-testid=question-submit]')?.click();
  await new Promise((resolve) => setTimeout(resolve, 20));
  const answered = call.mock.calls.find(([method]) => method === 'questions.answer')?.[1] as { text: string } | undefined;
  expect(answered?.text ?? '').not.toContain('check this');
  // The edit stays armed with its text: the next Send replaces the message as asked.
  expect(input().value).toBe('check this [ask]');
  expect(store.composerStates['t-trace']!.editing).toBe(editing);
});

/**
 * On a phone the focus is the keyboard: a press that moved it closed the
 * keyboard (Send took two taps), and removing a chip focused the box and opened it.
 */
test('the composer buttons keep the focus where it was, and a removed chip opens no keyboard', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  paste(pngFile());
  await waitFor(() => chips().length === 1 && loaded());
  const pressed = (selector: string) => {
    const event = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
    query(selector).dispatchEvent(event);
    return event.defaultPrevented;
  };
  for (const selector of ['[data-testid=composer-send]', '[data-testid=composer-attachment-remove]', '[data-testid=composer-image-open]']) {
    expect(pressed(selector), selector).toBe(true);
  }

  // Keyboard closed: neither the preview nor the removal focuses the box. Each
  // press starts from an empty focus and is checked before anything else runs:
  // on a loaded runner, another close path can hand the focus back to the
  // composer later, which says nothing about the press.
  const focus = vi.spyOn(input(), 'focus');
  const nothingFocused = () => { (document.activeElement as HTMLElement | null)?.blur(); focus.mockClear(); };
  nothingFocused();
  query<HTMLButtonElement>('[data-testid=composer-image-open]').click();
  expect(focus).not.toHaveBeenCalled();
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') !== null);
  // Nothing has the focus, so Escape reaches the app: it closes the preview first.
  nothingFocused();
  document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  expect(focus).not.toHaveBeenCalled();
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') === null);
  nothingFocused();
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  expect(focus).not.toHaveBeenCalled();
  await waitFor(() => chips().length === 0);
  focus.mockRestore();

  // Keyboard open: it stays open through the removal.
  paste(pngFile());
  await waitFor(() => chips().length === 1);
  input().focus();
  const blur = vi.fn();
  input().addEventListener('blur', blur);
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => chips().length === 0);
  expect(document.activeElement).toBe(input());
  expect(blur).not.toHaveBeenCalled();

  // A keyboard user's remove button goes with its chip: the focus comes back to the box.
  paste(pngFile());
  await waitFor(() => chips().length === 1);
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').focus();
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => chips().length === 0);
  expect(document.activeElement).toBe(input());
});

test('a picture that cannot be drawn says so on its tile, opens nothing and comes off', async ({ app: _app }) => {
  await store.open('t-trace');
  paste(new File(['not a picture'], 'broken.png', { type: 'image/png' }));
  await waitFor(() => chips().length === 1 && loaded());
  query('[data-testid=composer-attachment] img').dispatchEvent(new Event('error'));
  await waitFor(() => chips()[0]!.textContent?.includes(strings.composer.attachUnreadable) === true);
  expect(chips()[0]!.textContent).toContain('broken.png');
  expect(chips()[0]!.querySelector('img, [data-testid=composer-image-open]')).toBeNull();
  query('[data-testid=composer-image-reference]').click();
  flushSync();
  expect(document.querySelector('[data-testid=composer-image-preview]')).toBeNull();
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => chips().length === 0);
});

test('image references follow the caret, mixed attachments and removal without losing browser references', async ({ app: _app }) => {
  await store.open('t-trace');
  await type('Before after');
  input().setSelectionRange(7, 7);
  input().dispatchEvent(new MouseEvent('click', { bubbles: true }));
  paste(pngFile('first.png'));
  await waitFor(() => input().value === 'Before [Image 1] after');
  paste(new File(['notes'], 'notes.txt', { type: 'text/plain' }));
  await waitFor(() => chips().length === 2);
  input().setSelectionRange(input().value.length, input().value.length);
  input().dispatchEvent(new MouseEvent('click', { bubbles: true }));
  store.addPreviewReference('t-trace', previewReference);
  await waitFor(() => input().value.endsWith('@Save'));
  paste(pngFile('second.png'));
  await waitFor(() => input().value.endsWith('[Image 2] ') && loaded());
  const references = () => Array.from(document.querySelectorAll<HTMLElement>('[data-testid=composer-image-reference]'));
  expect(references().map(item => item.textContent)).toEqual(['[Image 1]', '[Image 2]']);
  references()[1]!.dispatchEvent(new Event('pointerenter'));
  await waitFor(() => chips()[2]!.classList.contains('highlighted'));
  references()[1]!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]')?.textContent?.includes('second.png') === true);
  chips()[0]!.querySelector<HTMLButtonElement>('[data-testid=composer-attachment-remove]')!.click();
  await waitFor(() => references().length === 1);
  expect(references()[0]!.textContent).toBe('[Image 1]');
  expect(query('[data-testid=composer-image-preview]').textContent).toContain('second.png');
  expect(query('[data-testid=composer-image-preview]').textContent).toContain('[Image 1]');
  const browserReference = store.composerStates['t-trace']!.previewReferences![0]!;
  expect(input().value.slice(browserReference.mention!.start, browserReference.mention!.end)).toBe('@Save');
  const stop = vi.spyOn(store, 'stop').mockResolvedValue(undefined);
  store.openThread!.status = 'running';
  press('Escape');
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') === null);
  expect(stop).not.toHaveBeenCalled();
  references()[0]!.click();
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') !== null);
  store.startDraft();
  await waitFor(() => store.draft !== null);
  expect(document.querySelector('[data-testid=composer-image-preview]')).toBeNull();
});

test('a picture sent with only its own mark in the box goes without the words [Image 1]', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  input().focus();
  input().dispatchEvent(new MouseEvent('click', { bubbles: true }));
  paste(pngFile());
  await waitFor(() => input().value === '[Image 1] ' && loaded());
  const submit = vi.spyOn(store, 'submit');
  press('Enter');
  await waitFor(() => submit.mock.calls.length === 1);
  expect(submit.mock.calls[0]![0]).toBe('');
  expect(submit.mock.calls[0]![2]).toHaveLength(1);
});

test('a new conversation started with a picture alone is titled after its file, not after its mark', async ({ app: _app }) => {
  await openDraft();
  input().focus();
  input().dispatchEvent(new MouseEvent('click', { bubbles: true }));
  paste(pngFile('pic2.png'));
  await waitFor(() => input().value === '[Image 1] ' && loaded());
  const calls = vi.spyOn(store.client!, 'call');
  press('Enter');
  await waitFor(() => calls.mock.calls.some(([method]) => method === 'threads.create'));
  const [, params] = calls.mock.calls.find(([method]) => method === 'threads.create')!;
  expect((params as { title?: string }).title).toBe('pic2.png');
});

test('a click on an image name in a box without the focus opens its preview and leaves the caret in the box', async ({ app: _app }) => {
  await store.open('t-trace');
  paste(pngFile('pic2.png'));
  await waitFor(() => input().value === '[Image 1] ' && loaded());
  input().blur();
  query<HTMLElement>('[data-testid=composer-image-reference]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-image-preview]') !== null);
  // The keys that follow land in the box, after the name.
  expect(document.activeElement).toBe(input());
  expect(input().selectionStart).toBe(input().value.length);
});

test('deleting one character of an image reference removes the reference and its image', async ({ app: _app }) => {
  await store.open('t-trace');
  await type('A ');
  paste(pngFile('first.png'));
  await waitFor(() => input().value === 'A [Image 1] ');
  paste(pngFile('second.png'));
  await waitFor(() => input().value === 'A [Image 1] [Image 2] ' && loaded());
  // Backspace with the caret right after the first reference's bracket.
  input().setSelectionRange(11, 11);
  input().dispatchEvent(new Event('beforeinput', { bubbles: true }));
  input().value = 'A [Image 1 [Image 2] ';
  input().setSelectionRange(10, 10);
  input().dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'deleteContentBackward' }));
  await waitFor(() => chips().length === 1);
  expect(input().value).toBe('A  [Image 1] ');
  expect(input().selectionStart).toBe(2);
  expect(chips()[0]!.getAttribute('title')).toBe('[Image 1] · second.png');
});

test('Send pressed during a file read goes once the file is ready, unless the user types on', async ({ app: _app }) => {
  await store.open('t-trace');
  await type('Read these notes');
  const original = FileReader.prototype.readAsDataURL;
  let release!: () => void;
  vi.spyOn(FileReader.prototype, 'readAsDataURL').mockImplementation(function (this: FileReader, blob: Blob) {
    release = () => original.call(this, blob);
  });
  paste(new File(['notes'], 'notes.txt', { type: 'text/plain' }));
  // The tile is there before a byte is read, and the box still takes keys.
  await waitFor(() => chips().length === 1);
  expect(loaded()).toBe(false);
  const before = store.openThread!.messages.length;
  const send = () => query<HTMLButtonElement>('[data-testid=composer-send]');
  press('Enter');
  await waitFor(() => send().dataset.waiting === 'true');
  // Typing on means the prompt is not finished: the waiting send is dropped.
  await type('Read these notes, all of them');
  await waitFor(() => send().dataset.waiting === undefined);
  press('Enter');
  await waitFor(() => send().dataset.waiting === 'true');
  expect(store.openThread!.messages.length).toBe(before);
  release();
  await waitFor(() => store.openThread!.messages.length > before && !store.busy);
  const sent = store.openThread!.messages.filter(m => m.role === 'user').at(-1)!;
  expect(sent.parts.some(part => part.type === 'text' && part.text === 'Read these notes, all of them')).toBe(true);
  const history = await store.client!.call('threads.get', { threadId: 't-trace' });
  expect(history.messages.find(message => message.id === sent.id)?.parts).toContainEqual({
    type: 'file', mimeType: 'text/plain', name: 'notes.txt', data: btoa('notes')
  });
  expect(input().value).toBe('');
});

test('a send waiting on a file never sends a box a sync swapped in, even with the same words', async ({ app: _app }) => {
  await store.open('t-trace');
  await type('Mine, with notes');
  vi.spyOn(FileReader.prototype, 'readAsDataURL').mockImplementation(() => {});
  paste(new File(['notes'], 'notes.txt', { type: 'text/plain' }));
  await waitFor(() => chips().length === 1);
  const before = store.openThread!.messages.length;
  press('Enter');
  await waitFor(() => query<HTMLButtonElement>('[data-testid=composer-send]').dataset.waiting === 'true');
  // A conflict sets this box aside and writes the other side's in its place, as `#write` does: same words, another file.
  const state = Object.values(store.composerStates).find(one => one.text === 'Mine, with notes')!;
  state.attachments = [{ kind: 'file', mimeType: 'text/plain', name: 'theirs.txt', data: btoa('theirs') }];
  await waitFor(() => query<HTMLButtonElement>('[data-testid=composer-send]').dataset.waiting === undefined);
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(store.openThread!.messages.length).toBe(before);
  expect(chips().map(chip => chip.getAttribute('title'))).toEqual(['theirs.txt']);
});

test('a send waiting on a draft\'s file never sends another draft opened in the same box', async ({ app: _app }) => {

  await openDraft();
  await type('Second draft words');
  const parked = store.draft!.id!;
  store.startDraft(undefined, { fresh: true });
  await waitFor(() => store.draft?.id !== parked && input().value === '');
  await type('First words');
  vi.spyOn(FileReader.prototype, 'readAsDataURL').mockImplementation(() => {});
  paste(new File(['notes'], 'notes.txt', { type: 'text/plain' }));
  await waitFor(() => chips().length === 1);
  const send = () => query<HTMLButtonElement>('[data-testid=composer-send]');
  press('Enter');
  await waitFor(() => send().dataset.waiting === 'true');
  // Same store, same 'draft' key, another box: what waited stays with the box it was pressed in.
  store.startDraft(undefined, { draftId: parked });
  await waitFor(() => input().value === 'Second draft words');
  await new Promise(resolve => setTimeout(resolve, 300));
  expect(store.draft?.id).toBe(parked);
  expect(input().value).toBe('Second draft words');
  expect(send().dataset.waiting).toBeUndefined();
});

test.for([true, false])('an image pasted during a pending send preserves only unsent content when accepted=%s', async (accepted, { app: _app }) => {
  await store.open('t-trace');
  paste(pngFile('sent.png'));
  await waitFor(() => chips().length === 1);
  await type('send this once [Image 1]');
  input().setSelectionRange(input().value.length, input().value.length);
  input().dispatchEvent(new MouseEvent('click', { bubbles: true }));
  const client = store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'turns.start') {
      await gate;
      if (!accepted) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'send refused' });
    }
    return call(method, params);
  });
  press('Enter');
  await waitFor(() => store.composerStates['t-trace']!.sending);
  // The box emptied as the prompt left: the next picture starts the next prompt.
  paste(pngFile('next.png'));
  await waitFor(() => chips().length === 1 && input().value === '[Image 1] ');
  release();
  await waitFor(() => !store.composerStates['t-trace']!.sending);
  expect(input().value).toBe('[Image 1] ');
  expect(store.composerStates['t-trace']!.attachments.map(item => item.name)).toEqual(['next.png']);
  if (accepted) {
    const sent = store.openThread!.messages.filter(message => message.role === 'user').at(-1)!;
    expect(sent.parts[0]).toEqual({ type: 'text', text: 'send this once [Image 1]' });
    expect(sent.parts.filter(part => part.type === 'image').map(part => part.alt)).toEqual(['sent.png']);
  } else {
    // The refused prompt comes back whole at the head of the queue, held, beside the one being written.
    expect(store.error).toBe('send refused');
    const state = store.composerStates['t-trace']!;
    expect(state.paused).toBe(true);
    expect(state.queued.map(entry => [entry.text, entry.attachments.map(item => item.name)])).toEqual([['send this once [Image 1]', ['sent.png']]]);
  }
});

test('a draft shows its first prompt while the thread is still being created', async ({ app: _app }) => {
  store.startDraft('p-boite');
  await waitFor(() => store.draft !== null && store.openThread === null);
  const client = store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'threads.create') await gate;
    return call(method, params);
  });
  await type('first words of a new thread');
  press('Enter');
  const shown = () => [...document.querySelectorAll('[data-testid=message][data-role=user]')].filter(node => node.textContent?.includes('first words of a new thread'));
  await waitFor(() => shown().length === 1);
  expect(store.openThread).toBeNull();
  expect(input().value).toBe('');
  expect(document.querySelector('[data-testid=draft-empty]')).toBeNull();
  // Already the thread's composer, or it shrinks a second time when the thread opens.
  expect(document.querySelector('[data-testid=chat]')!.classList.contains('drafting')).toBe(false);
  expect(document.querySelector('.composer-wrap')!.classList.contains('centered')).toBe(false);
  expect(document.querySelector('[data-testid=draft-starting]')).not.toBeNull();
  await type('also check the docs');
  press('Enter');
  await waitFor(() => store.composerStates.draft!.queued.length === 1);
  expect(input().value).toBe('');
  release();
  await waitFor(() => store.openThread !== null && !store.busy && Object.keys(store.staged).length === 0);
  expect(shown().length).toBe(1);
  await waitFor(() => store.openThread!.messages.filter(message => message.role === 'user').length === 2);
  expect(store.openThread!.messages.filter(message => message.role === 'user').map(message => message.parts[0])).toEqual([
    { type: 'text', text: 'first words of a new thread' }, { type: 'text', text: 'also check the docs' }
  ]);
});

test('a refused creation holds the first prompt ahead of its follow-up without starting a second thread', async ({ queueApp: _app }) => {
  store.startDraft('p-boite', { fresh: true });
  const client = store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  const spy = vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'threads.create') {
      await gate;
      throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'creation refused' });
    }
    return call(method, params);
  });
  await type('first prompt');
  press('Enter');
  await waitFor(() => spy.mock.calls.some(([method]) => method === 'threads.create'));
  await type('follow up');
  press('Enter');
  await waitFor(() => store.composerStates.draft!.queued.length === 1);
  release();
  await waitFor(() => !store.composerStates.draft!.sending);
  const held = store.composerStates.draft!;
  expect(held.paused).toBe(true);
  expect(held.queued.map(entry => entry.text)).toEqual(['first prompt', 'follow up']);
  expect(store.openThread).toBeNull();
  expect(queueCore.start).not.toHaveBeenCalled();
  const resume = document.querySelector<HTMLButtonElement>('[data-testid=composer-send-now]');
  expect(resume).not.toBeNull();
  resume!.click();
  await waitFor(() => !held.paused);
  expect(held.queued.map(entry => entry.text)).toEqual(['first prompt', 'follow up']);
});

test('a follow-up cannot change the privacy or destination of a draft already starting', async ({ app: _app }) => {
  store.startDraft(null, { fresh: true });
  const client = store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  const spy = vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'threads.create') await gate;
    return call(method, params);
  });
  await type('ordinary conversation');
  press('Enter');
  await waitFor(() => spy.mock.calls.some(([method]) => method === 'threads.create'));
  try {
    const draft = store.draft!;
    expect(document.querySelector<HTMLButtonElement>('[data-testid=draft-incognito]')?.disabled).toBe(true);
    store.setDraftIncognito(true);
    store.setDraftProject('p-boite');
    expect(store.draft).toBe(draft);
    expect(store.draft?.incognito).toBeFalsy();
  } finally { release(); }
  await waitFor(() => store.openThread !== null && !store.busy);
});

test('a pending first send stays with its draft across navigation', async ({ app: _app }) => {
  store.startDraft('p-boite', { fresh: true });
  const first = store.draft!.id!;
  const client = store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  let started = false;
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'threads.create') { started = true; await gate; }
    return call(method, params);
  });
  await type('one private draft');
  press('Enter');
  await waitFor(() => started);
  try {
    store.startDraft('p-notes', { fresh: true });
    flushSync();
    expect(document.querySelector('[data-testid=message]')).toBeNull();
    expect(store.draftEntries.find(entry => entry.id === first)).toMatchObject({ queued: 'starting', text: 'one private draft' });
    await type('another note');
    store.startDraft('p-boite', { draftId: first });
    await waitFor(() => !!document.querySelector('[data-testid=message]')?.textContent?.includes('one private draft'));
  } finally { release(); }
  await waitFor(() => store.openThread !== null && !store.busy);
  expect(store.draftEntries.map(entry => entry.text)).toContain('another note');
  expect(store.draftEntries.some(entry => entry.id === first)).toBe(false);
});

test.for([true, false])('a sent prompt leaves the box and shows in the timeline before the core answers, accepted=%s', async (accepted, { app: _app }) => {
  await store.open('t-trace');
  const before = store.openThread!.messages.length;
  const client = store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'turns.start') {
      await gate;
      if (!accepted) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'send refused' });
    }
    return call(method, params);
  });
  await type('instant prompt');
  press('Enter');
  await waitFor(() => store.staged['t-trace'] !== undefined);
  // The core has not answered: the box is already free and the prompt is on screen, unticked.
  expect(input().value).toBe('');
  expect(store.openThread!.messages.length).toBe(before);
  const shown = () => [...document.querySelectorAll('[data-testid=message][data-role=user]')].filter(node => node.textContent?.includes('instant prompt'));
  await waitFor(() => shown().length === 1);
  expect(shown()[0]!.querySelectorAll('.tick.received').length).toBe(0);
  // A second prompt typed meanwhile queues behind it instead of waiting for the box.
  await type('typed behind it');
  press('Enter');
  await waitFor(() => store.composerStates['t-trace']!.queued.length === 1);
  expect(input().value).toBe('');
  release();
  await waitFor(() => !store.composerStates['t-trace']!.sending && store.staged['t-trace'] === undefined);
  if (accepted) {
    await waitFor(() => shown().length === 1 && store.openThread!.messages.length > before);
    expect(store.openThread!.messages.filter(message => message.role === 'user' && message.parts.some(part => part.type === 'text' && part.text === 'instant prompt')).length).toBe(1);
  } else {
    expect(store.error).toBe('send refused');
    expect(shown().length).toBe(0);
    expect(input().value).toBe('instant prompt');
  }
});

test('an image the provider cannot read is refused before it is read, whatever thread opens next', async () => {
  window.localStorage.setItem(PREFS_STORAGE_KEY, JSON.stringify({ ...defaultPrefs(), providerId: 'opencode', accountId: 'a-opencode', model: 'default' }));
  await mountOnFake();
  store.startDraft();
  await waitFor(() => store.draft !== null && store.defaultChoice()?.providerId === 'opencode');
  const read = vi.spyOn(FileReader.prototype, 'readAsDataURL');
  // The image is refused before it is read: nothing is left to land in the next thread.
  paste(new File([Uint8Array.from(atob(PIXEL), (character) => character.charCodeAt(0))], 'loop.gif', { type: 'image/gif' }));
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace');
  await waitFor(() => store.error !== null);
  expect(read).not.toHaveBeenCalled();
  expect(store.error).toBe('OpenCode takes no images: send the prompt without them.');
  expect(Object.values(store.composerStates).every(state => state.attachments.length === 0)).toBe(true);
});

test('a provider that reads no image still takes files and refuses an image paste', async () => {
  window.localStorage.setItem(
    PREFS_STORAGE_KEY,
    JSON.stringify({ ...defaultPrefs(), providerId: 'opencode', accountId: 'a-opencode', model: 'default' })
  );
  await mountOnFake();
  store.startDraft();
  await waitFor(() => store.draft !== null);
  await waitFor(() => store.defaultChoice()?.providerId === 'opencode');

  expect(plusItem('composer-attach')).not.toBeNull();

  paste(pngFile());
  await waitFor(() => store.error !== null);
  expect(store.error).toBe('OpenCode takes no images: send the prompt without them.');
  expect(document.querySelector('[data-testid=composer-attachments]')).toBeNull();
  paste(new File(['hello'], 'notes.txt', { type: 'text/plain' }));
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') !== null);
  expect(query('[data-testid=composer-attachment]').textContent).toContain('notes.txt');
});

test('pi default on an open thread follows the model its session resumes on', async () => {
  await mountOnFake();
  await openIdle('t-trace');
  const account = store.accounts.find(entry => entry.providerId === 'pi')!;
  await store.probeModels('pi', account.id);
  // pi starts new sessions on its text-only demo model; the core reads that this session resumes on one that reads images.
  const capabilities = store.threadCapabilities.bind(store);
  let sessionImages = true;
  const asked = vi.spyOn(store, 'threadCapabilities').mockImplementation(async (threadId) => {
    const value = await capabilities(threadId);
    return value && { ...value, images: { supported: sessionImages, available: sessionImages, reason: sessionImages ? null : 'unsupported' } };
  });
  expect(await store.update('t-trace', { accountId: account.id, model: 'default' })).toBe(true);
  await send('Start a pi session');
  await waitFor(() => store.openThread?.providerId === 'pi' && !!store.openThread.sessionId && !store.busy);
  // Back on pi's own model, which a resumed session takes from the session itself.
  expect(await store.update('t-trace', { model: 'default' })).toBe(true);
  await waitFor(() => store.openThread?.model === 'default' && !!store.openThread.sessionId);
  expect(chipText('composer-picker')).toBe('pi demo model');
  // Until the core answers for this session, the composer reads the account's catalog.
  await waitFor(() => asked.mock.calls.length > 0);
  await asked.mock.results.at(-1)!.value;
  flushSync();
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') !== null);
  expect(store.error).toBeNull();
  expect(document.querySelector('[data-testid=composer-image-warning]')).toBeNull();
  // A turn that ends may leave the session on another model: the composer asks again.
  sessionImages = false;
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') === null);
  // Sent as a client without a picker would, so the thread stays on pi's own model.
  await store.client!.call('turns.start', { threadId: 't-trace', prompt: 'Another turn' });
  await waitFor(() => store.openThread?.status === 'running');
  await waitFor(() => store.openThread?.status === 'idle' && store.openThread.model === 'default');
  // A picture asks again: it waits on the box for the answer, which refuses it there.
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-image-warning]') !== null);
  expect(store.error).toBeNull();
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') === null);
  // So does a new catalog for the account, which the core reads the session's model in.
  sessionImages = true;
  store.error = null;
  const key = `pi::${account.id}`;
  const calls = asked.mock.calls.length;
  store.probedModels = { ...store.probedModels, [key]: [...store.probedModels[key]!, { id: 'pi-new', name: 'pi new model' }] };
  await waitFor(() => asked.mock.calls.length > calls);
  await asked.mock.results.at(-1)!.value;
  flushSync();
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') !== null);
  expect(store.error).toBeNull();
  // A refresh that puts another pi pair behind the same id changes only its name: the core may read another model there.
  sessionImages = false;
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') === null);
  const renamed = asked.mock.calls.length;
  store.probedModels = { ...store.probedModels, [key]: store.probedModels[key]!.map(model => model.id === 'pi-new' ? { ...model, name: 'Other / pi new model' } : model) };
  await waitFor(() => asked.mock.calls.length > renamed);
  await asked.mock.results.at(-1)!.value;
  flushSync();
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-image-warning]') !== null);
  expect(query<HTMLButtonElement>('[data-testid=composer-send]').disabled).toBe(true);
});

test('pi default on an open thread before its first turn asks the core, which reads the folder', async () => {
  await mountOnFake();
  await openIdle('t-trace');
  const account = store.accounts.find(entry => entry.providerId === 'pi')!;
  await store.probeModels('pi', account.id);
  // The account's probe saw pi start on a text-only model; this folder's pi settings choose another one.
  const key = `pi::${account.id}`;
  store.probedModels = { ...store.probedModels, [key]: store.probedModels[key]!.map(model => model.id === 'default' ? { ...model, images: false as const } : model) };
  const capabilities = store.threadCapabilities.bind(store);
  const asked = vi.spyOn(store, 'threadCapabilities').mockImplementation(async (threadId) => {
    const value = await capabilities(threadId);
    return value && { ...value, images: { supported: true, available: true, reason: null } };
  });
  expect(await store.update('t-trace', { accountId: account.id, model: 'default' })).toBe(true);
  await waitFor(() => store.openThread?.providerId === 'pi' && store.openThread.model === 'default');
  await waitFor(() => asked.mock.calls.length > 0);
  await asked.mock.results.at(-1)!.value;
  flushSync();
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') !== null);
  expect(store.error).toBeNull();
  // Moved to another folder before its first turn, the thread keeps its id and session: the core reads the new folder.
  const before = asked.mock.calls.length;
  store.openThread = { ...store.openThread!, cwd: `${store.openThread!.cwd}-moved` };
  await waitFor(() => asked.mock.calls.length > before);
});

test('a named pi model the catalog lists text-only asks the core, which reads the folder\'s extensions', async () => {
  await mountOnFake();
  await openIdle('t-trace');
  const account = store.accounts.find(entry => entry.providerId === 'pi')!;
  await store.probeModels('pi', account.id);
  const capabilities = store.threadCapabilities.bind(store);
  const asked = vi.spyOn(store, 'threadCapabilities').mockImplementation(async (threadId) => {
    const value = await capabilities(threadId);
    return value && { ...value, images: { supported: true, available: true, reason: null } };
  });
  // The catalog marks pi's demo model text-only; an extension of this folder registers it with images.
  expect(await store.update('t-trace', { accountId: account.id, model: 'pi-demo' })).toBe(true);
  await waitFor(() => store.openThread?.providerId === 'pi' && store.openThread.model === 'pi-demo');
  await waitFor(() => asked.mock.calls.length > 0);
  await asked.mock.results.at(-1)!.value;
  flushSync();
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') !== null);
  expect(store.error).toBeNull();
  // A model the catalog says reads images needs no answer.
  const key = `pi::${account.id}`;
  store.probedModels = { ...store.probedModels, [key]: store.probedModels[key]!.map(({ images, ...model }) => model.id === 'pi-demo' ? model : { ...model, images }) };
  const calls = asked.mock.calls.length;
  flushSync();
  await new Promise(resolve => setTimeout(resolve, 50));
  expect(asked.mock.calls.length).toBe(calls);
});

test('an edit on pi leaves a picture to the core, which reads the session its cut leaves', async () => {
  await mountOnFake();
  await openIdle('t-trace');
  const account = store.accounts.find(entry => entry.providerId === 'pi')!;
  await store.probeModels('pi', account.id);
  // The current session runs a text-only model; the one an edit leaves may read images.
  const capabilities = store.threadCapabilities.bind(store);
  vi.spyOn(store, 'threadCapabilities').mockImplementation(async (threadId) => {
    const value = await capabilities(threadId);
    return value && { ...value, images: { supported: false, available: false, reason: 'unsupported' } };
  });
  expect(await store.update('t-trace', { accountId: account.id, model: 'default' })).toBe(true);
  await waitFor(() => store.openThread?.providerId === 'pi' && store.openThread.model === 'default');
  await send('original request');
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-image-warning]') !== null);
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') === null);

  const client = store.client!;
  const call = client.call.bind(client);
  const rewinds: unknown[] = [];
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'threads.rewind') rewinds.push(params);
    return call(method, params);
  });
  const row = Array.from(document.querySelectorAll('[data-testid=message][data-role=user]')).find(row => row.querySelector('[data-testid=text-part]')?.textContent === 'original request')!;
  row.querySelector<HTMLButtonElement>('[data-testid=message-edit]')!.click();
  await waitFor(() => input().value === 'original request');
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') !== null);
  expect(store.error).toBeNull();
  expect(document.querySelector('[data-testid=composer-image-warning]')).toBeNull();
  input().focus(); press('Enter');
  await waitFor(() => rewinds.length === 1);
  expect(rewinds[0]).toMatchObject({ threadId: 't-trace', images: true });
});

test('a pi draft on its own model asks the core, which reads the project folder', async ({ app: _app }) => {
  await openDraft();
  const account = store.accounts.find(entry => entry.providerId === 'pi')!;
  await store.probeModels('pi', account.id);
  // The account's probe saw pi start on a text-only model; the project's pi settings choose another one.
  const key = `pi::${account.id}`;
  // Its name carries a line break, which must not move into the request's fields.
  store.probedModels = { ...store.probedModels, [key]: store.probedModels[key]!.map(model => model.id === 'default' ? { ...model, name: 'pi own\nmodel', images: false as const } : model) };
  // The folder's settings first chose a text-only model, then an edit there chose one that reads images.
  const asked = vi.spyOn(store, 'draftImages').mockResolvedValueOnce({ supported: false }).mockResolvedValue({ supported: true });
  store.draftChoice = { ...store.defaultChoice()!, providerId: 'pi', accountId: account.id, model: 'default', effort: null };
  await waitFor(() => asked.mock.calls.length > 0);
  expect(asked.mock.calls.at(-1)![0]).toEqual({ projectId: store.draft!.projectId, providerId: 'pi', accountId: account.id, model: 'default' });
  await asked.mock.results.at(-1)!.value;
  flushSync();
  // A picture asks again rather than meet the refusal the core gave before that edit.
  const before = asked.mock.calls.length;
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') !== null);
  expect(asked.mock.calls.length).toBe(before + 1);
  await asked.mock.results.at(-1)!.value;
  flushSync();
  expect(document.querySelector('[data-testid=composer-image-warning]')).toBeNull();
  expect(store.error).toBeNull();
  // A named model the catalog lists text-only: the project's extensions may give it images.
  const calls = asked.mock.calls.length;
  store.draftChoice = { ...store.draftChoice!, model: 'pi-demo' };
  await waitFor(() => asked.mock.calls.length > calls);
  expect(asked.mock.calls.at(-1)![0]).toEqual({ projectId: store.draft!.projectId, providerId: 'pi', accountId: account.id, model: 'pi-demo' });
  // A new worktree holds none of the project's untracked pi settings: the request says so, and asks again once the
  // draft's preparation (started by the pasted picture) reserved that worktree, which the core then reads.
  const reserved: (string | null)[] = [];
  asked.mockImplementation(async () => { reserved.push(store.preparedFolder(store.draft)); return { supported: true }; });
  const call = store.client!.call.bind(store.client!);
  let open = () => {};
  const gate = new Promise<void>(resolve => { open = resolve; });
  // The worktree is made at once; only its answer waits, so nothing else the preparation changes asks again after it.
  vi.spyOn(store.client!, 'call').mockImplementation(((method: string, params: unknown) => {
    const answer = call(method as never, params as never);
    return method === 'drafts.prepare' ? answer.then(async value => { await gate; return value; }) : answer;
  }) as typeof call);
  const folder = asked.mock.calls.length;
  store.setDraftWorktree(true);
  await waitFor(() => asked.mock.calls.length > folder);
  expect(asked.mock.calls.at(-1)![0]).toEqual({ projectId: store.draft!.projectId, providerId: 'pi', accountId: account.id, model: 'pi-demo', worktree: true });
  await new Promise(resolve => setTimeout(resolve, 100));
  expect(reserved.every(id => id === null)).toBe(true);
  const unreserved = asked.mock.calls.length;
  open();
  await waitFor(() => store.preparedFolder(store.draft) !== null && asked.mock.calls.length > unreserved);
  expect(reserved.at(-1)).toBe(store.preparedFolder(store.draft));
  expect(asked.mock.calls.at(-1)![0]).toMatchObject({ model: 'pi-demo', worktree: true });
});

test('a copied picture and one the composer converts ask the core again before pi\'s old answer refuses them', async ({ app: _app }) => {
  await openIdle('t-trace');
  paste(pngFile('copied.png'));
  await waitFor(() => input().value === '[Image 1] ' && loaded());
  input().focus();
  input().setSelectionRange(0, 9);
  const copied = clipboard();
  expect(clipboardEvent('copy', copied).defaultPrevented).toBe(true);
  await openDraft();
  const account = store.accounts.find(entry => entry.providerId === 'pi')!;
  await store.probeModels('pi', account.id);
  const key = `pi::${account.id}`;
  store.probedModels = { ...store.probedModels, [key]: store.probedModels[key]!.map(model => model.id === 'default' ? { ...model, images: false as const } : model) };
  // The folder's settings chose a text-only model, then an edit there chose one that reads images.
  const asked = vi.spyOn(store, 'draftImages').mockResolvedValueOnce({ supported: false }).mockResolvedValue({ supported: true });
  store.draftChoice = { ...store.defaultChoice()!, providerId: 'pi', accountId: account.id, model: 'default', effort: null };
  await waitFor(() => asked.mock.calls.length > 0);
  await asked.mock.results.at(-1)!.value;
  flushSync();
  const before = asked.mock.calls.length;
  input().focus();
  expect(clipboardEvent('paste', copied).defaultPrevented).toBe(true);
  await waitFor(() => asked.mock.calls.length === before + 1 && chips().length === 1);
  expect(store.error).toBeNull();
  // A HEIC photo becomes a picture too: it asks again as well.
  await asked.mock.results.at(-1)!.value;
  flushSync();
  const photo = asked.mock.calls.length;
  paste(new File([new Uint8Array([0, 0, 0, 24, 102, 116, 121, 112, 104, 101, 105, 99])], 'photo.heic', { type: 'image/heic' }));
  await waitFor(() => asked.mock.calls.length === photo + 1);
});

test('a draft started before the drafts exist asks about the folder its preparation made there', async ({ app: _app }) => {
  await openDraft();
  expect(store.draftsProject).toBeNull();
  store.startDraft(null);
  await waitFor(() => store.draft?.projectId === null);
  const account = store.accounts.find(entry => entry.providerId === 'pi')!;
  await store.probeModels('pi', account.id);
  const key = `pi::${account.id}`;
  store.probedModels = { ...store.probedModels, [key]: store.probedModels[key]!.map(model => model.id === 'default' ? { ...model, images: false as const } : model) };
  const asked = vi.spyOn(store, 'draftImages').mockResolvedValue({ supported: true });
  store.draftChoice = { ...store.defaultChoice()!, providerId: 'pi', accountId: account.id, model: 'default', effort: null };
  // No folder exists yet, so the first turn decides, as the core does: the picture is taken even by a core that
  // prepares no draft, where nothing makes the drafts before Send.
  const features = store.core!.features;
  store.core = { ...store.core!, features: { ...features, draftPreparation: false } };
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') !== null);
  await type('Read the picture');
  expect(store.error).toBeNull();
  expect(document.querySelector('[data-testid=composer-image-warning]')).toBeNull();
  expect(store.draftsProject).toBeNull();
  expect(asked).not.toHaveBeenCalled();
  // A preparation makes the drafts and a folder of this draft's own in them, which the core then reads.
  store.core = { ...store.core!, features };
  await waitFor(() => store.draftsProject !== null && store.preparedFolder(store.draft) !== null);
  expect(store.draft!.projectId).toBeNull();
  await waitFor(() => asked.mock.calls.length > 0);
  expect(asked.mock.calls.at(-1)![0]).toEqual({ projectId: store.draftsProject!.id, providerId: 'pi', accountId: account.id, model: 'default' });
});

test('a Send held in an incognito draft goes nowhere once the draft leaves incognito', async ({ app: _app }) => {
  await openDraft();
  const drafts = await store.client!.call('projects.drafts', {});
  await store.refreshProjects();
  store.startDraft(drafts.id);
  await waitFor(() => store.draft?.projectId === drafts.id);
  store.setDraftIncognito(true);
  await waitFor(() => store.draft?.incognito === true);
  const account = store.accounts.find(entry => entry.providerId === 'pi')!;
  await store.probeModels('pi', account.id);
  const key = `pi::${account.id}`;
  store.probedModels = { ...store.probedModels, [key]: store.probedModels[key]!.map(model => model.id === 'default' ? { ...model, images: false as const } : model) };
  let answer: (value: { supported: boolean }) => void = () => {};
  const asked = vi.spyOn(store, 'draftImages').mockImplementation(() => new Promise(resolve => { answer = resolve; }));
  store.draftChoice = { ...store.defaultChoice()!, providerId: 'pi', accountId: account.id, model: 'default', effort: null };
  await waitFor(() => asked.mock.calls.length > 0);
  // A draft of the drafts starts in a new folder: the request says which kind, incognito here.
  expect(asked.mock.calls.at(-1)![0]).toEqual({ projectId: drafts.id, providerId: 'pi', accountId: account.id, model: 'default', incognito: true });
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') !== null);
  await type('Read the private picture');
  const sent = vi.spyOn(store.client!, 'call');
  const prompts = () => sent.mock.calls.filter(([method, params]) => method !== 'composer.put' && JSON.stringify(params ?? null).includes('Read the private picture'));
  press('Enter');
  flushSync();
  const before = asked.mock.calls.length;
  store.setDraftIncognito(false);
  await waitFor(() => asked.mock.calls.length > before);
  answer({ supported: true });
  await waitFor(() => !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
  await new Promise(resolve => setTimeout(resolve, 50));
  // The Send was pressed for a private conversation: it never starts an ordinary one.
  expect(prompts()).toEqual([]);
  expect(input().value).toBe('Read the private picture');
});

test('a picture pasted while the core reads pi\'s own model is held, and Send waits for that answer', async ({ app: _app }) => {
  await openDraft();
  const account = store.accounts.find(entry => entry.providerId === 'pi')!;
  await store.probeModels('pi', account.id);
  // The account's catalog says pi's own model reads no images; only the core's answer for this folder decides.
  const key = `pi::${account.id}`;
  store.probedModels = { ...store.probedModels, [key]: store.probedModels[key]!.map(model => model.id === 'default' ? { ...model, images: false as const } : model) };
  let answer: (value: { supported: boolean }) => void = () => {};
  const asked = vi.spyOn(store, 'draftImages').mockImplementation(() => new Promise(resolve => { answer = resolve; }));
  store.draftChoice = { ...store.defaultChoice()!, providerId: 'pi', accountId: account.id, model: 'default', effort: null };
  await waitFor(() => asked.mock.calls.length > 0);
  // The answer on its way may predate an edit of the folder's settings: the picture asks again.
  const pending = asked.mock.calls.length;
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') !== null && asked.mock.calls.length === pending + 1);
  expect(store.error).toBeNull();
  await type('Read the picture');
  press('Enter');
  flushSync();
  expect(input().value).toBe('Read the picture');
  // The core says no: the picture is refused and nothing went.
  answer({ supported: false });
  await waitFor(() => document.querySelector('[data-testid=composer-image-warning]') !== null);
  expect(input().value).toBe('Read the picture');
  // A reconnection asks again: the old answer no longer holds while the new one is on its way.
  store.connection = 'connecting';
  flushSync();
  store.connection = 'ready';
  await waitFor(() => document.querySelector('[data-testid=composer-image-warning]') === null);
  answer({ supported: false });
  await waitFor(() => document.querySelector('[data-testid=composer-image-warning]') !== null);
  // Another catalog asks again; Send pressed meanwhile goes once the core says yes.
  const calls = asked.mock.calls.length;
  store.probedModels = { ...store.probedModels, [key]: [...store.probedModels[key]!, { id: 'pi-new', name: 'pi new model' }] };
  await waitFor(() => asked.mock.calls.length > calls);
  await waitFor(() => document.querySelector('[data-testid=composer-image-warning]') === null);
  const sent = vi.spyOn(store.client!, 'call');
  // The draft's own saves (`composer.put`) carry the text too; only a request that sends it counts.
  const prompts = () => sent.mock.calls.filter(([method, params]) => method !== 'composer.put' && JSON.stringify(params ?? null).includes('Read the picture'));
  // The draft moved to a new worktree before the answer: the Send pressed for the project folder goes nowhere.
  press('Enter');
  flushSync();
  const toWorktree = asked.mock.calls.length;
  store.setDraftWorktree(true);
  await waitFor(() => asked.mock.calls.length > toWorktree);
  answer({ supported: true });
  await waitFor(() => document.querySelector('[data-testid=composer-image-warning]') === null && !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
  await new Promise(resolve => setTimeout(resolve, 50));
  expect(prompts()).toEqual([]);
  const back = asked.mock.calls.length;
  store.setDraftWorktree(false);
  await waitFor(() => asked.mock.calls.length > back);
  // Another agent picked before the answer: the Send pressed for pi goes nowhere.
  press('Enter');
  flushSync();
  const piChoice = store.draftChoice!;
  const reader = store.accounts.find(entry => entry.providerId !== 'pi' && store.providerOf(entry.providerId)?.capabilities.images === true)!;
  store.draftChoice = { ...piChoice, providerId: reader.providerId, accountId: reader.id, model: null };
  await waitFor(() => chipText('composer-picker') !== 'pi');
  await new Promise(resolve => setTimeout(resolve, 50));
  expect(prompts()).toEqual([]);
  store.draftChoice = piChoice;
  await waitFor(() => chipText('composer-picker') === 'pi');
  press('Enter');
  flushSync();
  expect(prompts()).toEqual([]);
  answer({ supported: true });
  // The fake core keeps its own text-only catalog and refuses the turn: what counts here is that it went.
  await waitFor(() => prompts().length > 0);
});

test('switching from audio to a text model keeps the recorded note as a playable file through send', async ({ app: _app }) => {
  setExperiment('raw-audio', true);
  onTestFinished(() => setExperiment('raw-audio', false));
  await openDraft();
  const account = store.accountsOf('codex')[0]!;
  await store.probeModels('codex', account.id);
  store.draftChoice = { ...store.defaultChoice()!, providerId: 'codex', accountId: account.id, model: 'codex-demo', effort: null };
  await waitFor(() => document.querySelector('[data-mode=note]:enabled') !== null);
  const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
  onTestFinished(() => pause.mockRestore());
  const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue();
  onTestFinished(() => play.mockRestore());
  const name = 'voice-note-123-4800.webm';
  paste(new File(['voice'], name, { type: 'audio/webm' }));
  await waitFor(() => document.querySelector('[data-testid=voice-note-play]') !== null);
  const other = store.accountsOf('pi')[0]!;
  await store.probeModels('pi', other.id);
  store.draftChoice = { ...store.draftChoice!, providerId: 'pi', accountId: other.id, model: 'pi-demo', effort: null };
  await waitFor(() => document.querySelector('[data-mode=dictation]:enabled') !== null);
  expect(chips()[0]?.textContent).toContain('0:05');
  await type('Keep the file');
  query<HTMLButtonElement>('[data-testid=composer-send]').click();
  await waitFor(() => document.querySelector('[data-testid=file-part] [data-testid=voice-note-play]') !== null);
  const sent = store.openThread!.messages.find(message => message.role === 'user')!;
  expect(sent.parts[1]).toMatchObject({ type: 'file', name, dataDeferred: true });
  query<HTMLButtonElement>('[data-testid=file-part] [data-testid=voice-note-play]').click();
  await waitFor(() => play.mock.calls.length === 1);
  expect(sent.parts[1]).toMatchObject({ data: btoa('voice') });
  expect(store.openThread!.model).toBe('pi-demo');
});

test('changing the model keeps the same microphone, so a note being recorded survives the switch', async ({ app: _app }) => {
  setExperiment('raw-audio', true);
  onTestFinished(() => setExperiment('raw-audio', false));
  await openDraft();
  const account = store.accountsOf('codex')[0]!;
  await store.probeModels('codex', account.id);
  store.draftChoice = { ...store.defaultChoice()!, providerId: 'codex', accountId: account.id, model: 'codex-demo', effort: null };
  await waitFor(() => document.querySelector('[data-mode=note]:enabled') !== null);
  const microphone = query('[data-testid=dictation]');
  const other = store.accountsOf('pi')[0]!;
  await store.probeModels('pi', other.id);
  store.draftChoice = { ...store.draftChoice!, providerId: 'pi', accountId: other.id, model: 'pi-demo', effort: null };
  await waitFor(() => document.querySelector('[data-mode=dictation]:enabled') !== null);
  // A remount would dispose a recording in progress without attaching it.
  expect(query('[data-testid=dictation]')).toBe(microphone);
});

test('switching a draft to a text-only pi model blocks its image but keeps file attachments', async ({ app: _app }) => {
  await openDraft();
  const account = store.accounts.find(entry => entry.providerId === 'pi')!;
  await store.probeModels('pi', account.id);
  store.draftChoice = { ...store.defaultChoice()!, providerId: 'pi', accountId: account.id, model: 'default', effort: null };
  await waitFor(() => chipText('composer-picker') === 'pi');
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') !== null);
  await type('Read the attachments');

  store.draftChoice = { ...store.draftChoice!, model: 'pi-demo' };
  await waitFor(() => chipText('composer-picker')?.includes('demo model') === true);
  expect(query('[data-testid=composer-image-warning]').textContent).toContain('pi demo model');
  const send = query<HTMLButtonElement>('[data-testid=composer-send]');
  expect(send.disabled).toBe(true);
  press('Enter');
  expect(input().value).toBe('Read the attachments');

  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-image-warning]') === null);
  paste(pngFile());
  await waitFor(() => document.querySelector('[data-testid=composer-image-warning]')?.textContent?.includes('pi demo model') === true);
  expect(send.disabled).toBe(true);
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]') === null);
  paste(new File(['hello'], 'notes.txt', { type: 'text/plain' }));
  await waitFor(() => document.querySelector('[data-testid=composer-attachment]')?.textContent?.includes('notes.txt') === true);
  expect(send.disabled).toBe(false);
});

// -- the slash menu -----------------------------------------------------------

function slashRows(): string[] {
  return Array.from(document.querySelectorAll('[data-testid=slash-row]')).map(
    (row) => row.getAttribute('data-name') ?? ''
  );
}

function slashMenu(): HTMLElement | null {
  return document.querySelector<HTMLElement>('[data-testid=slash-menu]');
}

test('Commands in the + menu opens the slash menu, and Escape takes its slash out of the box again', async ({ app: _app }) => {
  await waitFor(() => store.openThread?.id === 't-descriptors' && !store.busy);
  plusItem('composer-commands')!.click();
  await waitFor(() => slashMenu() !== null);
  expect(input().value).toBe('/');
  input().focus();
  press('Escape');
  await waitFor(() => slashMenu() === null);
  expect(input().value).toBe('');
  // A slash typed by hand stays, its menu shut.
  await type('/mo');
  await waitFor(() => slashMenu() !== null);
  input().focus();
  press('Escape');
  await waitFor(() => slashMenu() === null);
  expect(input().value).toBe('/mo');
});

// It opened no chip, and took what was typed with it.
test('/effort is offered only by a model that has levels or speeds', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  await type('/');
  await waitFor(() => slashRows().includes('effort'));
  await type('');
  const modelsOf = store.modelsOf.bind(store);
  vi.spyOn(store, 'modelsOf').mockImplementation((...asked) => modelsOf(...asked).map(({ effort: _, speeds: __, ...model }) => model));
  await store.open('t-descriptors');
  await waitFor(() => store.openThread?.id === 't-descriptors' && !store.busy);
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  await type('/');
  await waitFor(() => slashRows().includes('model'));
  expect(slashRows()).not.toContain('effort');
});

test('/undo takes back the last exchange and returns its message to the box', async ({ app: _app }) => {
  await waitFor(() => store.openThread?.id === 't-descriptors' && !store.busy);
  const thread = store.openThread!;
  const last = thread.messages.findLast(message => message.role === 'user')!;
  const words = last.parts.flatMap(part => part.type === 'text' ? [part.text] : []).join('');
  const rewind = vi.spyOn(store.client!, 'call');
  await type('/und');
  await waitFor(() => slashRows().includes('undo'));
  input().focus();
  expect(press('Enter')).toBe(false);
  await waitFor(() => rewind.mock.calls.some(([method]) => method === 'threads.rewind'));
  expect(rewind).toHaveBeenCalledWith('threads.rewind', { threadId: thread.id, messageId: last.id, keep: true });
  await waitFor(() => !store.openThread!.messages.some(message => message.id === last.id));
  await waitFor(() => input().value === words);
});

// Typed when the menu did not offer it, /redo went to the agent as a message.
test('/redo with nothing to put back says so and sends nothing', async ({ app: _app }) => {
  await waitFor(() => store.openThread?.id === 't-descriptors' && !store.busy);
  const shown = store.openThread!.messages.length;
  const calls = vi.spyOn(store.client!, 'call');
  const reported = vi.spyOn(store, 'reportError');
  await type('/redo');
  input().focus();
  press('Escape');
  await waitFor(() => slashMenu() === null);
  press('Enter');
  await waitFor(() => reported.mock.calls.some(([message]) => message === strings.composer.redoNothing));
  expect(calls.mock.calls.some(([method]) => method === 'turns.start')).toBe(false);
  expect(store.openThread!.messages).toHaveLength(shown);
  expect(input().value).toBe('');
});

test('the toast after /undo and /redo put the same exchange back', async ({ app: _app }) => {
  await waitFor(() => store.openThread?.id === 't-descriptors' && !store.busy);
  const shown = store.openThread!.messages.map(message => message.id);
  const last = store.openThread!.messages.findLast(message => message.role === 'user')!;
  const words = last.parts.flatMap(part => part.type === 'text' ? [part.text] : []).join('');
  await type('/re');
  await waitFor(() => slashMenu() !== null);
  expect(slashRows()).not.toContain('redo');
  const undoLast = async () => {
    await type('/und');
    await waitFor(() => slashRows().includes('undo'));
    input().focus();
    press('Enter');
    await waitFor(() => !store.openThread!.messages.some(message => message.id === last.id) && input().value === words);
  };
  await undoLast();
  await waitFor(() => document.querySelector('[data-testid=undo-toast]')?.textContent?.includes(strings.composer.undone) === true);
  // The button puts the exchange back: a second "Undo" beside "undone" would read as undoing it again.
  expect(query('[data-testid=undo-action]').textContent).toBe(strings.composer.putBack);
  const calls = vi.spyOn(store.client!, 'call');
  query<HTMLButtonElement>('[data-testid=undo-action]').click();
  await waitFor(() => store.openThread!.messages.map(message => message.id).join() === shown.join());
  expect(calls).toHaveBeenCalledWith('threads.unrewind', { threadId: 't-descriptors', messageId: last.id });
  // Its message leaves the box it had come back to.
  await waitFor(() => input().value === '');

  await undoLast();
  await type('/red');
  await waitFor(() => slashRows().includes('redo'));
  input().focus();
  press('Enter');
  await waitFor(() => store.openThread!.messages.map(message => message.id).join() === shown.join());
  // Put back once: the row is gone until the next /undo.
  await type('/re');
  await waitFor(() => slashMenu() !== null);
  expect(slashRows()).not.toContain('redo');
});

test('recognized slash tokens are colored without changing the editable prompt', async ({ app: _app }) => {
  for (const prompt of ['/goal', '/loop 2 repeat this', '/shout hello\nnext line', '/model']) {
    await type(prompt);
    const highlight = query('[data-testid=composer-highlight]');
    expect(highlight.getAttribute('aria-hidden')).toBe('true');
    expect(highlight.querySelector('.command-token')?.textContent).toBe(prompt.split(/\s/)[0]);
    expect(highlight.textContent).toBe(`${prompt}\n`);
    expect(input().value).toBe(prompt);
    expect(input().classList.contains('highlighted')).toBe(true);
  }
  input().scrollTop = 45;
  input().dispatchEvent(new Event('scroll'));
  await waitFor(() => query('.input-paint').style.transform === 'translateY(-45px)');
  for (const prompt of ['/loo', '/unknown words', 'mention /goal here', '']) {
    await type(prompt);
    expect(document.querySelector('[data-testid=composer-highlight]')).toBeNull();
    expect(input().classList.contains('highlighted')).toBe(false);
  }
});

/** The permission menu's rows: each mode's word, and the plain line under it. */
function modeRows(): [string | null, string | null][] {
  return Array.from(query('[data-testid=composer-mode-menu]').querySelectorAll('[data-value]')).map((row) => [
    row.querySelector('.label .ui-label, .label.ui-label')?.textContent?.trim() ?? null,
    row.querySelector('.hint')?.textContent?.trim() ?? null,
  ]);
}

test('the permission chip reads its mode in a word, offers No limits beside Auto and keeps a legacy mode until another is picked', async ({ app: _app }) => {
  await waitFor(() => !store.busy);
  for (const legacy of ['plan', 'dontAsk'] as const) {
    store.openThread!.permissionMode = legacy;
    await waitFor(() => chipText('composer-mode') === (legacy === 'plan' ? 'Plan' : 'Auto-deny'));
    expect(store.openThread?.permissionMode).toBe(legacy);
  }
  query<HTMLButtonElement>('[data-testid=composer-mode]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-mode-menu]') !== null);
  // Each mode is a word and one plain line; the live legacy mode keeps a row of its own at the end until another is picked.
  expect(modeRows()).toEqual([['No limits', 'Approves every request, even the risky ones'], ['Auto', 'Runs all but what the agent flags as risky'], ['Edit freely', 'Edits files freely, asks before commands'], ['Ask first', 'Reads freely, asks before edits and commands'], ['Auto-deny', 'Refuses anything that needs asking']]);
  expect(query('[data-testid=composer-mode-menu] [aria-checked=true]').getAttribute('data-value')).toBe('dontAsk');
  for (const [mode, word] of [['yolo', 'No limits'], ['bypassPermissions', 'Auto'], ['acceptEdits', 'Edit freely'], ['default', 'Ask first']]) {
    if (!document.querySelector('[data-testid=composer-mode-menu]')) query<HTMLButtonElement>('[data-testid=composer-mode]').click();
    await waitFor(() => document.querySelector('[data-testid=composer-mode-menu]') !== null);
    query(`[data-testid=composer-mode-menu] [data-value="${mode}"]`).click();
    await waitFor(() => store.openThread?.permissionMode === mode);
    // The pick closes the menu and the chip says it at rest.
    await waitFor(() => chipText('composer-mode') === word);
  }
  query<HTMLButtonElement>('[data-testid=composer-mode]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-mode-menu]') !== null);
  expect(modeRows().map(([word]) => word)).toEqual(['No limits', 'Auto', 'Edit freely', 'Ask first']);
});

test('a phone shows the model, effort and permission chips in one row, the permission opening its own sheet, and the "+" holds no mode', async () => {
  const restore = phoneWidth();
  try {
    await mountOnFake();
    await waitFor(() => !store.busy && effortChip() !== null);
    // The same three chips as a desktop, in the same order: the "+" no longer hides the permission.
    const chips = Array.from(query('.chips').querySelectorAll('[data-testid=composer-picker], [data-testid=composer-effort], [data-testid=composer-mode]')).map((el) => el.getAttribute('data-testid'));
    expect(chips).toEqual(['composer-picker', 'composer-effort', 'composer-mode']);
    expect(chipText('composer-mode')).toBe('Ask first');
    expect(plusItem('composer-attach')).not.toBeNull();
    expect(query('[data-testid=composer-options-sheet]').querySelector('[data-testid=composer-mode]')).toBeNull();
    await waitFor(() => document.activeElement?.closest('[data-testid=composer-options-sheet]') != null);
    press('Escape'); flushSync();
    await waitFor(() => document.querySelector('[data-testid=composer-options-sheet]') === null);
    query<HTMLButtonElement>('.chips [data-testid=composer-mode]').click(); flushSync();
    await waitFor(() => document.querySelector('[data-testid=composer-mode-menu]') !== null);
    expect(query<HTMLElement>('[data-testid=composer-mode-menu]').dataset.mobileSheet).toBe('true');
    expect(modeRows().map(([word]) => word)).toEqual(['No limits', 'Auto', 'Edit freely', 'Ask first']);
    await waitFor(() => document.activeElement?.getAttribute('data-value') === 'default');
    query('[data-testid=composer-mode-menu] [data-value=acceptEdits]').click();
    await waitFor(() => store.openThread?.permissionMode === 'acceptEdits');
    await waitFor(() => document.querySelector('[data-testid=composer-mode-menu]') === null);
    expect(chipText('composer-mode')).toBe('Edit freely');
  } finally { restore(); }
});

test("a mochi's composer shows the same three chips as a thread, each reading its value and opening the thread's menu", async ({ app: _app }) => {
  const selection = { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: 'low', permissionMode: 'bypassPermissions' as const };
  const agent = await store.client!.call('agents.profile.save', { value: { name: 'Ada', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const { threadId } = await store.client!.call('agents.open', { agentId: agent.id });
  await AgentsView.of(store).refresh();
  await store.open(threadId);
  await waitFor(() => store.openThread?.id === threadId && effortChip() !== null && document.querySelector('[data-testid=composer-mode]') !== null);
  const chips = Array.from(query('.chips').querySelectorAll('[data-testid=composer-picker], [data-testid=composer-effort], [data-testid=composer-mode]'));
  // One chip per setting, not "model · effort" merged into one: the same order and form as a thread's.
  expect(chips.map((el) => el.getAttribute('data-testid'))).toEqual(['composer-picker', 'composer-effort', 'composer-mode']);
  expect(chips.map((el) => el.tagName)).toEqual(['BUTTON', 'BUTTON', 'BUTTON']);
  expect(chipText('composer-effort')).toBe('Effort Low');
  expect(chipText('composer-mode')).toBe('Auto');
  expect(chips.every((el) => el.getAttribute('title') === "Set in Ada's settings")).toBe(true);
  // The owner changes them here: the same menus as a thread's (picks: BotComposerChips.test.ts).
  query<HTMLElement>('[data-testid=composer-mode]').click();
  flushSync();
  await waitFor(() => document.querySelector('[data-testid=composer-mode-menu]') !== null);
});

test('a slash lists the agent commands first, filters, and completes the box', async ({ app: _app }) => {
  // The thread a boot opens has already run a turn, so the echo agent has
  // already said what it takes.
  await waitFor(() => store.openThread?.id === 't-descriptors' && !store.busy);
  expect(store.openThread?.commands.map((command) => command.name)).toEqual(['shout', 'whisper']);

  await type('/');
  await waitFor(() => slashMenu() !== null);
  const rows = slashRows();
  // The agent's two, in its own order, before every one of Boite's.
  expect(rows.slice(0, 2)).toEqual(['shout', 'whisper']);
  expect(rows).toContain('model');
  expect(rows).not.toContain('theme-dark');
  expect(rows).not.toContain('sidebar');
  expect(rows).not.toContain('settings');
  expect(slashMenu()?.textContent).toContain('The prompt back in capitals');
  expect(slashMenu()?.textContent).toContain('<text>');
  // A command's chord is a key cap at the row's end, as in the palette, never grey text glued to its name.
  const model = query('[data-testid=slash-row][data-name=model]');
  expect(model.querySelector('.hint')).toBeNull();
  expect(model.querySelector('[data-testid=slash-keys]')?.classList.contains('kbd')).toBe(true);
  expect(model.querySelector('[data-testid=slash-keys]')?.textContent).toBe(store.keyLabel('composer-model'));
  expect(document.body.textContent).toContain('Agent');
  expect(document.body.textContent).toContain('Boite');

  await type('/sho');
  await waitFor(() => slashRows().length === 1);
  expect(slashRows()).toEqual(['shout']);

  // Enter takes the row the keyboard is on: the box completes, the menu goes.
  input().focus();
  expect(press('Enter')).toBe(false);
  await waitFor(() => slashMenu() === null);
  expect(input().value).toBe('/shout ');

  // The completed command is a plain prompt, and the fake echoes it in capitals.
  await type('/shout hello');
  input().focus();
  press('Enter');
  await waitFor(() => (store.openThread?.messages.length ?? 0) >= 4 && !store.busy);
  const answer = store
    .openThread!.messages.at(-1)!
    .parts.filter((part) => part.type === 'text')
    .map((part) => (part.type === 'text' ? part.text : ''))
    .join('');
  expect(answer).toBe('HELLO');
});

test('manual skills complete on a draft with sharing on or off and disappear after disconnect', async ({ app: _app }) => {
  await store.client!.call('brain.configure', { path: '/shared/brain', enabled: true });
  store.startDraft();
  await waitFor(() => store.draft !== null);
  await type('/');
  await waitFor(() => slashRows().includes('focus'));
  expect(slashRows()).not.toContain('code-review');
  expect(slashMenu()?.textContent).toContain('Work through one task at a time.');
  expect(slashMenu()?.textContent).toContain('Skills');
  expect(slashRows()).not.toContain('shout');
  query('[data-testid=slash-row][data-name=focus]').click();
  await waitFor(() => input().value === '/focus ');
  await waitFor(() => slashMenu() === null);
  await store.client!.call('brain.configure', { path: '/shared/brain', enabled: false });
  await type('/');
  await store.loadBrainCommands();
  await waitFor(() => slashRows().includes('focus'));
  expect(slashMenu()?.textContent).toContain('Work through one task at a time.');
  expect(slashRows()).not.toContain('code-review');
  query('[data-testid=slash-row][data-name=focus]').click();
  await waitFor(() => input().value === '/focus ');
  await waitFor(() => slashMenu() === null);
  await store.client!.call('brain.configure', { path: null, enabled: false });
  await type('/');
  await waitFor(() => slashMenu() !== null && store.brainCommands.length === 0);
  expect(slashRows()).not.toContain('focus');
});

test('a composer command opens its control without sending a prompt', async ({ app: _app }) => {
  await waitFor(() => store.openThread !== null && !store.busy);

  await type('/model');
  await waitFor(() => slashMenu() !== null);
  expect(slashRows()).toEqual(['model']);

  input().focus();
  expect(press('Enter')).toBe(false);
  await waitFor(() => slashMenu() === null);
  expect(input().value).toBe('');
  await waitFor(() => document.querySelector('[data-testid=composer-picker-menu]') !== null);
  // Nothing was sent: a Boite command is not a prompt.
  expect(store.busy).toBe(false);
});

// -- the mention menu ---------------------------------------------------------

function mentionRows(): string[] {
  return Array.from(document.querySelectorAll('[data-testid=mention-row]')).map(
    (row) => row.getAttribute('data-name') ?? ''
  );
}

function mentionMenu(): HTMLElement | null {
  return document.querySelector<HTMLElement>('[data-testid=mention-menu]');
}

test('an at sign lists the project files, narrows on the word, and writes the pick in as a path', async ({ app: _app }) => {
  await waitFor(() => store.openThread !== null && !store.busy);

  // Anywhere in the text, not only at the start: the word under the caret is the query.
  await type('please read @');
  await waitFor(() => mentionMenu() !== null && mentionRows().length > 0);
  expect(mentionRows()).toContain('src/lib/store.svelte.ts');
  expect(mentionMenu()?.textContent).toContain('store.svelte.ts');
  expect(mentionMenu()?.textContent).toContain('src/lib');
  // The slash menu stays shut: `@` is not `/`.
  expect(slashMenu()).toBeNull();

  await type('please read @stri');
  await waitFor(() => mentionRows().length === 1);
  expect(mentionRows()).toEqual(['src/lib/strings.ts']);

  input().focus();
  expect(press('Enter')).toBe(false);
  await waitFor(() => mentionMenu() === null);
  expect(input().value).toBe('please read @src/lib/strings.ts ');
  // Nothing was sent: the pick completes the text, the user goes on.
  expect(store.busy).toBe(false);

  // A second mention further along ranks on its own word, and the first one stands.
  await type('please read @src/lib/strings.ts and @composer');
  await waitFor(() => mentionRows()[0] === 'src/components/Composer.svelte');
  expect(mentionRows()).toEqual(['src/components/Composer.svelte']);
  input().focus();
  expect(press('Tab')).toBe(false);
  await waitFor(() => mentionMenu() === null);
  expect(input().value).toBe('please read @src/lib/strings.ts and @src/components/Composer.svelte ');
});

test('Escape shuts the mention menu, a space closes it, and nothing matches says so', async ({ app: _app }) => {
  await waitFor(() => store.openThread !== null && !store.busy);

  await type('@');
  await waitFor(() => mentionMenu() !== null);
  input().focus();
  expect(press('Escape')).toBe(false);
  await waitFor(() => mentionMenu() === null);
  expect(input().value).toBe('@');

  await type('@nothing-here');
  await waitFor(() => document.querySelector('[data-testid=mention-empty]') !== null);
  expect(mentionRows()).toEqual([]);

  // Enter with nothing to pick is the send, as always.
  await type('@main ');
  await waitFor(() => mentionMenu() === null);
});

test('Escape shuts the slash menu and keeps what is typed', async ({ app: _app }) => {
  await waitFor(() => store.openThread !== null && !store.busy);

  await type('/');
  await waitFor(() => slashMenu() !== null);

  input().focus();
  expect(press('Escape')).toBe(false);
  await waitFor(() => slashMenu() === null);
  expect(input().value).toBe('/');

  // It stays shut on that text, and the next keystroke opens it again.
  press('ArrowDown');
  expect(slashMenu()).toBeNull();
  await type('/wh');
  await waitFor(() => slashMenu() !== null);
  expect(slashRows()).toEqual(['whisper']);

  // Tab picks what Enter picks.
  input().focus();
  expect(press('Tab')).toBe(false);
  await waitFor(() => slashMenu() === null);
  expect(input().value).toBe('/whisper ');
});

test('queued prompts survive settings and wait for a ready connection', async ({ queueApp: _app }) => {
  await store.open('t-trace');
  const client = store.client as FakeClient;
  client.drop();
  await waitFor(() => store.connection !== 'ready');
  await type('queue through settings'); press('Enter');
  await waitFor(() => input().value === '');
  store.page = 'settings';
  await waitFor(() => document.querySelector('.settings-layer.over') !== null);
  expect(queueCore.start).not.toHaveBeenCalled();
  store.page = 'chat';
  await waitFor(() => document.querySelector('[data-testid=composer-queued]') !== null);
  store.page = 'settings';
  await client.restore();
  await waitFor(() => store.composerStates['t-trace']?.queued.length === 0);
  expect(queueCore.start).toHaveBeenCalledWith(expect.objectContaining({ threadId: 't-trace', prompt: 'queue through settings', clientRequestId: expect.any(String) }));
  expect(queueCore.start).toHaveBeenCalledTimes(1);
});

test('a refused prompt keeps its place in the queue and the next send resumes it in order', async ({ queueApp: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  const client = store.client as FakeClient;
  const start = queueCore.start.getMockImplementation()!;
  let refuse = true;
  queueCore.start.mockImplementation(params => refuse ? Promise.reject(new Error('account at its cap')) : start(params));
  await client.call('turns.start', { threadId: 't-trace', prompt: 'Wait [permission]' });
  await waitFor(() => store.openThread?.status === 'waiting');
  // Two prompts queued behind a running turn, a third typed while it runs.
  await type('P1');
  press('Enter');
  await type('P2');
  press('Enter');
  await waitFor(() => input().value === '');
  await type('P3');

  // The turn ends, the queue drains, and the core refuses the first prompt.
  await client.call('permissions.answer', { requestId: store.pendingPermissions[0]!.id, decision: 'allow' });
  await waitFor(() => store.composerStates['t-trace']?.queued[0]?.request?.failed === 'account at its cap');
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(store.composerStates['t-trace']?.queued.map((entry) => entry.text)).toEqual(['P1', 'P2']);
  expect(input().value).toBe('P3');

  // Sending the third is the explicit retry: it goes in behind what waits.
  refuse = false;
  input().focus();
  press('Enter');
  await waitFor(() => (store.composerStates['t-trace']?.queued.length ?? 1) === 0 && !store.busy);

  const sent = store
    .openThread!.messages.filter((message) => message.role === 'user')
    .filter(message => message.parts.some(part => part.type === 'text' && /^P[123]/.test(part.text)))
    .map((message) => message.parts.map((part) => (part.type === 'text' ? part.text : '')).join(''));
  // P1 keeps its refused request id; unsent P2 and P3 share the next turn.
  expect(sent).toEqual(['P1', 'P2\n\nP3']);
});

test('a turn the core opened on its own holds the prompt, then sends it without an error', async ({ queueApp: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  const client = store.client!;
  const call = client.call.bind(client);
  // The core has just opened a turn by itself (held answers to an asynchronous
  // question) and this client has not heard of it yet: it still shows idle.
  let refusals = 1;
  const rpc = vi.spyOn(client, 'call').mockImplementation((method, params) => {
    if (method === 'turns.start' && refusals-- > 0) {
      const thread = { ...store.threads.find((row) => row.id === 't-trace')!, status: 'running' as const };
      return Promise.reject(new RpcFailure({ code: RpcErrorCode.Refused, message: 'this thread already has an in-flight turn',
        data: { threadId: 't-trace', reason: 'turn-in-flight', thread } }));
    }
    return call(method, params);
  });

  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  const start = queueCore.start.getMockImplementation()!;
  queueCore.start.mockImplementation(async params => { await gate; return start(params); });
  try {
    // Sent straight from the box: refused as early, so it waits in the queue.
    await type('sent into a busy thread');
    press('Enter');
    await waitFor(() => store.composerStates['t-trace']?.queued.length === 1);
    expect(input().value).toBe('');
    expect(store.busy).toBe(true);
    expect(store.error).toBeNull();

    release();
    // The composer owner explicitly synchronizes the refused direct send.
    await waitFor(() => store.composerStates['t-trace']?.queued.length === 0 && store.openThread!.messages.some(m => m.role === 'user'
      && m.parts.some(p => p.type === 'text' && p.text === 'sent into a busy thread')));
    expect(rpc.mock.calls.filter(([method]) => method === 'turns.start')).toHaveLength(1);
    expect(queueCore.start).toHaveBeenCalledTimes(1);
    expect(store.error).toBeNull();
  } finally { release(); }
});

test('the mention menu never opens on the project the composer just left', async ({ app: _app }) => {
  await store.open('t-trace');
  await waitFor(() => store.openThread?.id === 't-trace' && !store.busy);
  const client = store.client!;
  const call = client.call.bind(client);
  // The fake ranks one list for every project, so each gets its own here: what
  // is on the screen has to name the project the composer is standing in.
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method !== 'projects.files') return call(method, params);
    return { files: [`${(params as { projectId: string }).projectId}/one.ts`], total: 1, capped: false };
  });

  await type('read @o');
  await waitFor(() => mentionRows().length === 1);
  expect(mentionRows()).toEqual(['p-boite/one.ts']);

  await store.open('t-descriptors');
  await waitFor(() => store.openThread?.id === 't-descriptors');
  await type('read @o');

  // The frame it opens on holds nothing of the project just left.
  expect(mentionRows()).toEqual([]);
  await waitFor(() => mentionRows().length === 1);
  expect(mentionRows()).toEqual(['p-notes/one.ts']);
});


test('/btw bypasses the queue while busy, leaves history alone and Escape only closes its answer', async ({ app: _app }) => {
  await openIdle('t-trace');
  store.openThread!.status = 'running';
  const before = JSON.parse(JSON.stringify(store.openThread!.messages));
  const call = vi.spyOn(store.client!, 'call');
  await type('/btw Which file?');
  press('Enter');
  await waitFor(() => document.querySelector('[data-testid=btw-answer]')?.textContent?.includes('Side answer: Which file?') === true);
  expect(call.mock.calls.some(([method]) => method === 'threads.btw')).toBe(true);
  expect(call.mock.calls.some(([method]) => method === 'turns.start' || method === 'turns.steer')).toBe(false);
  expect(store.composerStates['t-trace']?.queued).toEqual([]);
  expect(store.openThread!.messages).toEqual(before);
  expect(input().value).toBe('');
  press('Escape');
  await waitFor(() => !document.querySelector('[data-testid=btw-answer]'));
  expect(store.busy).toBe(true);
  expect(call.mock.calls.some(([method]) => method === 'turns.stop')).toBe(false);
});

test('a ! command runs on the machine without a turn, shows its output in the conversation and comes back on ArrowUp', async ({ app: _app }) => {
  await openIdle('t-trace');
  store.openThread!.status = 'running';
  const turns = store.openThread!.turns.length;
  const call = vi.spyOn(store.client!, 'call');
  await type('!echo from the box');
  expect(query('[data-testid=composer-run-intent]').textContent).toContain(strings.terminal.run.intent);
  press('Enter');
  await waitFor(() => document.querySelector('[data-testid=composer-run]') !== null);
  expect(call.mock.calls.find(([method]) => method === 'terminals.run')?.[1]).toEqual({ threadId: 't-trace', command: 'echo from the box' });
  expect(call.mock.calls.some(([method]) => method === 'turns.start' || method === 'turns.steer')).toBe(false);
  expect(store.composerStates['t-trace']?.queued).toEqual([]);
  expect(input().value).toBe('');
  await waitFor(() => document.querySelector('[data-testid=user-run-output]')?.textContent === 'from the box');
  expect(document.querySelector('[data-testid=composer-run]')).toBeNull();
  const card = query('[data-testid=user-run]');
  expect(card.textContent).toContain(strings.terminal.run.ran);
  expect(card.textContent).toContain('echo from the box');
  expect(store.openThread!.turns.length).toBe(turns);
  store.openThread!.status = 'idle'; flushSync();
  input().focus();
  press('ArrowUp');
  await waitFor(() => input().value === '!echo from the box');
  // A long thread lets its oldest messages go, the run's own included: the run stays done.
  store.openThread!.messages = store.openThread!.messages.filter(message => !message.parts.some(part => 'userRun' in part && part.userRun));
  flushSync();
  expect(document.querySelector('[data-testid=composer-run]')).toBeNull();
});

test('a ! command can be stopped from above the box, and a paired device keeps it in the box', async ({ app: _app }) => {
  await openIdle('t-trace');
  await type('!sleep 30');
  press('Enter');
  await waitFor(() => document.querySelector('[data-testid=composer-run-stop]') !== null);
  query<HTMLButtonElement>('[data-testid=composer-run-stop]').click();
  await waitFor(() => document.querySelector('[data-testid=user-run-ending]')?.textContent === strings.terminal.run.stopped);
  expect(document.querySelector('[data-testid=composer-run]')).toBeNull();
  vi.spyOn(store, 'owner', 'get').mockReturnValue(false);
  const call = vi.spyOn(store.client!, 'call');
  await type('!ls');
  // The hint says it before the send: no promise of a run there.
  expect(query('[data-testid=composer-run-intent]').textContent).toContain(strings.terminal.run.ownerOnly);
  press('Enter');
  await waitFor(() => store.error === strings.terminal.run.ownerOnly);
  expect(input().value).toBe('!ls');
  expect(call.mock.calls.some(([method]) => method === 'terminals.run' || method === 'turns.start' || method === 'turns.steer')).toBe(false);
});

test('a fifth ! command at once stays in the box with a sentence, here or refused by the core', async ({ app: _app }) => {
  await openIdle('t-trace');
  const busy = 'This conversation already runs 4 commands. Wait for one to end.';
  for (const name of ['A', 'B', 'C', 'D']) {
    await type(`!sleep 30; echo ${name}`);
    press('Enter');
    await waitFor(() => input().value === '');
  }
  await waitFor(() => document.querySelectorAll('[data-testid=composer-run]').length === 4);
  const original = store.client!.call.bind(store.client!);
  const call = vi.spyOn(store.client!, 'call');
  await type('!sleep 30; echo E');
  press('Enter');
  await waitFor(() => store.error === busy);
  expect(input().value).toBe('!sleep 30; echo E');
  expect(call.mock.calls.some(([method]) => method === 'terminals.run')).toBe(false);
  for (const stop of document.querySelectorAll<HTMLButtonElement>('[data-testid=composer-run-stop]')) stop.click();
  await waitFor(() => document.querySelectorAll('[data-testid=composer-run]').length === 0);
  // Four started from another window: the core's refusal reads the same, never its method's name.
  store.error = null;
  call.mockImplementation(((method: string, params: never) => method === 'terminals.run'
    ? Promise.reject(new RpcFailure({ code: RpcErrorCode.Refused, message: 'terminals.run runs at most 4 commands per thread at once', data: { field: 'running', expected: 'fewer than 4' } }))
    : original(method as never, params)) as typeof original);
  await type('!sleep 30; echo F');
  press('Enter');
  await waitFor(() => store.error === busy);
  await waitFor(() => input().value === '!sleep 30; echo F');
});

test('on a phone the ! command and its output fit the width', async () => {
  const restore = phoneWidth();
  try {
    await mountOnFake();
    await openIdle('t-trace');
    await type('!echo phone');
    press('Enter');
    await waitFor(() => document.querySelector('[data-testid=user-run-output]')?.textContent === 'phone');
    expect(query('[data-testid=user-run]').closest('[data-testid=timeline]')).not.toBeNull();
    expect(query('[data-testid=user-run-toggle]').getAttribute('aria-expanded')).toBe('true');
  } finally { restore(); }
});

test('a side answer arriving after navigation stays out of the newly opened conversation', async ({ app: _app }) => {
  await openIdle('t-trace');
  const client = store.client!, original = client.call.bind(client);
  let resolve!: (value: { requestId: string }) => void;
  vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'threads.btw'
    ? new Promise(done => { resolve = done; }) : original(method, params));
  await type('/btw late question');
  press('Enter');
  await waitFor(() => !!resolve);
  await store.open('t-descriptors');
  resolve({ requestId: 'side_late' });
  await new Promise(done => setTimeout(done, 30));
  expect(document.querySelector('[data-testid=btw-answer]')).toBeNull();
  expect(document.body.textContent).not.toContain('late answer from another chat');
});


test('a delivered side answer survives a late admission failure', async ({ app: _app }) => {
  await openIdle('t-trace');
  const client = store.client!, original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    const result = await original(method, params);
    if (method === 'threads.btw') {
      await new Promise(done => setTimeout(done, 30));
      throw new Error('admission acknowledgement lost');
    }
    return result;
  });
  await type('/btw already delivered');
  press('Enter');
  await waitFor(() => document.querySelector('[data-testid=btw-answer]')?.textContent?.includes('Side answer: already delivered') === true);
  await new Promise(done => setTimeout(done, 60));
  expect(document.querySelector('[data-testid=btw-answer]')?.textContent).not.toContain('admission acknowledgement lost');
});

test('the side answer fork button opens a fresh conversation holding the exchange', async ({ app: _app }) => {
  await openIdle('t-trace');
  const before = structuredClone(await store.client!.call('threads.get', { threadId: 't-trace' }));
  await type('/btw Which file?');
  press('Enter');
  await waitFor(() => !!document.querySelector('[data-testid=btw-fork]'));
  query<HTMLButtonElement>('[data-testid=btw-fork]').click();
  await waitFor(() => store.openThread?.id !== 't-trace' && !!store.openThread);
  expect(store.openThread!.messages.slice(-2).map(message => message.parts)).toEqual([
    [{ type: 'text', text: 'Which file?' }], [{ type: 'text', text: 'Side answer: Which file?' }],
  ]);
  expect(store.openThread!.sessionId).toBeNull();
  expect(store.openThread!.status).toBe('idle');
  expect(await store.client!.call('threads.get', { threadId: 't-trace' })).toEqual(before);
  expect(document.querySelector('[data-testid=btw-answer]')).toBeNull();
});

test('a delayed side fork acknowledgement preserves navigation to another conversation', async ({ app: _app }) => {
  await openIdle('t-trace');
  const client = store.client!, original = client.call.bind(client);
  let release: (() => void) | undefined;
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    const result = await original(method, params);
    if (method === 'threads.btw.fork') await new Promise<void>(resolve => { release = resolve; });
    return result;
  });
  await type('/btw Which file?');
  press('Enter');
  await waitFor(() => !!document.querySelector('[data-testid=btw-fork]'));
  query<HTMLButtonElement>('[data-testid=btw-fork]').click();
  await waitFor(() => !!release);
  await store.open('t-descriptors');
  release!();
  await new Promise(resolve => setTimeout(resolve, 30));
  expect(store.openThread!.id).toBe('t-descriptors');
  expect(document.querySelector('[data-testid=btw-answer]')).toBeNull();
});

/** One keystroke's worth of editing: the browser's beforeinput, the new value, then input. */
function edit(inputType: string, value: string, caret: number, data: string | null = null): void {
  const field = input();
  field.dispatchEvent(new InputEvent('beforeinput', { bubbles: true, cancelable: true, inputType, data }));
  field.value = value;
  field.setSelectionRange(caret, caret);
  field.dispatchEvent(new InputEvent('input', { bubbles: true, inputType, data }));
}

/** jsdom has no DataTransfer: the clipboard a copy writes and a paste reads, as a plain map. */
function clipboard(): DataTransfer {
  const data = new Map<string, string>();
  return {
    items: [],
    getData: (type: string) => data.get(type) ?? '',
    setData: (type: string, value: string) => { data.set(type, value); }
  } as unknown as DataTransfer;
}

function clipboardEvent(type: 'copy' | 'cut' | 'paste', data: DataTransfer): Event {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'clipboardData', { value: data });
  input().dispatchEvent(event);
  return event;
}

test('a text too long for the box is pasted as a file that holds all of it, one undo step', async ({ app: _app }) => {
  await openIdle('t-trace');
  await type('Read this: ');
  // The longest text the box takes goes in as the browser puts it.
  expect(pasteText('a'.repeat(50_000))).toBe(true);
  const log = 'une ligne écrite en entier\n'.repeat(2000);
  expect(pasteText(log)).toBe(false);
  await waitFor(() => chips().length === 1 && loaded());
  expect(input().value).toBe('Read this: ');
  const [file] = store.composerStates['t-trace']!.attachments;
  expect([file!.kind, file!.mimeType, file!.name]).toEqual(['file', 'text/plain', 'Pasted text.txt']);
  expect(Buffer.from(file!.data, 'base64').toString()).toBe(log);
  press('z', { ctrlKey: true });
  await waitFor(() => chips().length === 0);
  expect(input().value).toBe('Read this: ');
});

test('Ctrl+Z after deleting everything and a stray key brings back the text and its images, and Ctrl+Y redoes', async ({ app: _app }) => {
  await openIdle('t-trace');
  await type('Look at ');
  paste(pngFile('first.png'));
  await waitFor(() => input().value === 'Look at [Image 1] ');
  paste(pngFile('second.png'));
  await waitFor(() => input().value === 'Look at [Image 1] [Image 2] ' && loaded());
  const full = input().value;
  input().focus();
  // Ctrl+A, Backspace: every reference goes, and every picture with it.
  input().setSelectionRange(0, full.length);
  edit('deleteContentBackward', '', 0);
  await waitFor(() => chips().length === 0);
  edit('insertText', 'x', 1, 'x');
  expect(input().value).toBe('x');

  expect(press('z', { ctrlKey: true })).toBe(false);
  await waitFor(() => input().value === '');
  press('z', { ctrlKey: true });
  await waitFor(() => input().value === full && chips().length === 2);
  expect(chips().map(chip => chip.getAttribute('title'))).toEqual(['[Image 1] · first.png', '[Image 2] · second.png']);
  expect([input().selectionStart, input().selectionEnd]).toEqual([0, full.length]);

  press('y', { ctrlKey: true });
  await waitFor(() => input().value === '' && chips().length === 0);
  press('z', { ctrlKey: true, shiftKey: true });
  await waitFor(() => input().value === 'x');
  // The context menu's Undo is ours too, and never reaches the textarea's own stack.
  const undo = new InputEvent('beforeinput', { bubbles: true, cancelable: true, inputType: 'historyUndo' });
  input().dispatchEvent(undo);
  expect(undo.defaultPrevented).toBe(true);
  await waitFor(() => input().value === '');

  // A sent prompt is gone for good: undo after Enter brings nothing back.
  press('z', { ctrlKey: true });
  await waitFor(() => input().value === full);
  await type('sent prompt');
  input().focus();
  press('Enter');
  await waitFor(() => input().value === '' && !store.busy);
  press('z', { ctrlKey: true });
  await new Promise(resolve => setTimeout(resolve, 10));
  expect(input().value).toBe('');
  expect(chips()).toEqual([]);
});

test('a pasted copy over the byte total holds Send until its pictures are fitted', async ({ app: _app }) => {
  const { copyImages } = await import('../lib/composer-clipboard');
  const { ATTACHMENTS_TOTAL_MAX_BYTES, decodedBytes } = await import('@boite/contracts');
  // Thirty pictures of 400 KB, 12 MB together; the codec takes its time and brings each to 100 KB.
  const heavy = Array.from({ length: 30 }, (_, at) => ({ kind: 'image' as const, mimeType: 'image/jpeg' as const, data: Buffer.alloc(400 * 1024, at).toString('base64'), name: `shot-${at}.jpg` }));
  const decode = await slowCodec();
  try {
    const from = { text: heavy.map((_, at) => `[Image ${at + 1}]`).join(' '), attachments: heavy, queued: [], sending: false, paused: false };
    const copied = clipboard();
    expect(copyImages(copied, from, 0, from.text.length)).toBe(true);
    await openIdle('t-trace');
    const before = store.openThread!.messages.length;
    await type('look ');
    input().focus();
    input().setSelectionRange(5, 5);
    expect(clipboardEvent('paste', copied).defaultPrevented).toBe(true);
    // Enter at once, while the box still weighs 12 MB, then a few more words while it waits: those were not in what Enter sent.
    press('Enter');
    const pressed = input().value;
    await type(`${pressed} and more`);
    const fitted = () => store.composerStates['t-trace']!.attachments.reduce((sum, one) => sum + decodedBytes(one.data), 0) <= ATTACHMENTS_TOTAL_MAX_BYTES;
    await waitFor(fitted, 4000);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(store.openThread!.messages).toHaveLength(before);
    expect(input().value).toBe(`${pressed} and more`);
    // The box kept all of it; the next Enter sends all of it.
    press('Enter');
    await waitFor(() => (store.openThread?.messages.length ?? 0) > before, 4000);
    const sent = store.openThread!.messages.filter((message) => message.role === 'user').at(-1)!.parts.filter((part) => part.type === 'image');
    expect(sent).toHaveLength(30);
    expect(sent.reduce((sum, part) => sum + decodedBytes(part.type === 'image' ? part.data : ''), 0)).toBeLessThanOrEqual(ATTACHMENTS_TOTAL_MAX_BYTES);
    expect(store.openThread!.messages.filter((message) => message.role === 'user').at(-1)!.parts.find((part) => part.type === 'text')).toMatchObject({ text: expect.stringContaining('and more') });
  } finally { decode.mockRestore(); }
});

test('Send pressed over the byte total goes by itself once the pictures are fitted', async ({ app: _app }) => {
  const { copyImages } = await import('../lib/composer-clipboard');
  const heavy = Array.from({ length: 30 }, (_, at) => ({ kind: 'image' as const, mimeType: 'image/jpeg' as const, data: Buffer.alloc(400 * 1024, at).toString('base64'), name: `shot-${at}.jpg` }));
  const decode = await slowCodec();
  try {
    const from = { text: heavy.map((_, at) => `[Image ${at + 1}]`).join(' '), attachments: heavy, queued: [], sending: false, paused: false };
    const copied = clipboard();
    expect(copyImages(copied, from, 0, from.text.length)).toBe(true);
    await openIdle('t-trace');
    const before = store.openThread!.messages.length;
    await type('look ');
    input().focus();
    input().setSelectionRange(5, 5);
    expect(clipboardEvent('paste', copied).defaultPrevented).toBe(true);
    // One Enter while the box still weighs 12 MB, nothing typed after it.
    press('Enter');
    await waitFor(() => (store.openThread?.messages.length ?? 0) > before, 4000);
    const sent = store.openThread!.messages.filter((message) => message.role === 'user');
    expect(sent.at(-1)!.parts.filter((part) => part.type === 'image')).toHaveLength(30);
    expect(sent.at(-1)!.parts.find((part) => part.type === 'text')).toMatchObject({ text: expect.stringContaining('look') });
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(store.openThread!.messages.filter((message) => message.role === 'user')).toHaveLength(sent.length);
    expect(input().value).toBe('');
  } finally { decode.mockRestore(); }
});

test('thirty pasted screenshots over the byte total show at once, and Send pressed while they load sends them all, fitted', async ({ app: _app }) => {
  const { browserCodec } = await import('../lib/image-prepare');
  const { ATTACHMENTS_TOTAL_MAX_BYTES, decodedBytes } = await import('@boite/contracts');
  // Each one prepared weighs 400 KB, 12 MB together; any lighter step the fit takes brings it to 100 KB.
  const decode = vi.spyOn(browserCodec, 'decode').mockImplementation(async () => ({
    width: 1170, height: 2532, hasAlpha: () => false, close() {},
    async encode(_width, _height, mimeType, quality) {
      await new Promise((resolve) => setTimeout(resolve, 2));
      return new Blob([new Uint8Array((quality === 0.85 ? 400 : 100) * 1024)], { type: mimeType });
    }
  }));
  // jsdom's 5 MB storage cannot back up the 10 MB the box holds before its fit; a browser keeps it in its journal.
  const save = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {});
  const client = store.client!;
  const call = client.call.bind(client);
  // The codec above simulates the encoded sizes. Its output has no pixels for the thumbnail decoder to read.
  const preview = vi.spyOn(client, 'call').mockImplementation((method, params) => {
    if (method === 'messages.attachment' && (params as RpcParams<'messages.attachment'>).previewMax !== undefined) {
      return Promise.resolve({ data: PIXEL, mimeType: 'image/png', bytes: decodedBytes(PIXEL) });
    }
    return call(method, params as never);
  });
  try {
    await openIdle('t-trace');
    const before = store.openThread!.messages.length;
    await type('look ');
    const files = Array.from({ length: 30 }, (_, at) => new File([new Uint8Array(1024)], `shot-${at}.jpg`, { type: 'image/jpeg' }));
    const event = new Event('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(event, 'clipboardData', { value: { items: files.map(file => ({ kind: 'file', type: file.type, getAsFile: () => file })) } });
    input().dispatchEvent(event);
    const box = store.composerStates['t-trace']!;
    expect(box.attachments).toHaveLength(30);
    await waitFor(() => chips().length > 0);
    expect(loaded()).toBe(false);
    press('Enter');
    await waitFor(() => (store.openThread?.messages.length ?? 0) > before, 8000);
    const thread = await client.call('threads.get', { threadId: 't-trace' });
    const sent = thread.messages.filter((message) => message.role === 'user').at(-1)!;
    const images = sent.parts.filter((part) => part.type === 'image');
    expect(images).toHaveLength(30);
    const sizes = images.map(part => decodedBytes(part.data));
    expect(sizes.every(bytes => bytes > 0)).toBe(true);
    expect(sizes.reduce((sum, bytes) => sum + bytes, 0)).toBeLessThanOrEqual(ATTACHMENTS_TOTAL_MAX_BYTES);
    expect(store.error).toBeNull();
    expect(input().value).toBe('');
  } finally { decode.mockRestore(); save.mockRestore(); preview.mockRestore(); }
});

test('a pasted copy that stays over the byte total at its smallest says to remove pictures, and keeps them', async ({ app: _app }) => {
  const { copyImages } = await import('../lib/composer-clipboard');
  const { browserCodec } = await import('../lib/image-prepare');
  const heavy = Array.from({ length: 30 }, (_, at) => ({ kind: 'image' as const, mimeType: 'image/jpeg' as const, data: Buffer.alloc(400 * 1024, at).toString('base64'), name: `shot-${at}.jpg` }));
  // Every encoding still weighs 400 KB: no size brings the box under 10 MB.
  const decode = vi.spyOn(browserCodec, 'decode').mockImplementation(async () => ({
    width: 1170, height: 2532, hasAlpha: () => false, close() {},
    async encode(_width, _height, mimeType) { return new Blob([new Uint8Array(400 * 1024)], { type: mimeType }); }
  }));
  // jsdom's 5 MB storage cannot back up a 12 MB draft and would say so at any save; a browser keeps it in its journal.
  const save = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {});
  try {
    const from = { text: heavy.map((_, at) => `[Image ${at + 1}]`).join(' '), attachments: heavy, queued: [], sending: false, paused: false };
    const copied = clipboard();
    expect(copyImages(copied, from, 0, from.text.length)).toBe(true);
    await openIdle('t-trace');
    input().focus();
    expect(clipboardEvent('paste', copied).defaultPrevented).toBe(true);
    const over = 'These files still weigh over 10 MB together, even with the pictures at their smallest: remove some before sending.';
    await waitFor(() => store.error === over, 4000);
    expect(store.composerStates['t-trace']!.attachments).toHaveLength(30);
    // Enter then keeps the box and says it again, rather than sending what the core would refuse.
    const before = await store.client!.call('threads.get', { threadId: 't-trace' });
    store.error = null;
    press('Enter');
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(store.error).toBe(over);
    expect(store.composerStates['t-trace']!.attachments).toHaveLength(30);
    expect(store.composerStates['t-trace']!.queued).toHaveLength(0);
    expect((await store.client!.call('threads.get', { threadId: 't-trace' })).messages).toEqual(before.messages);
  } finally { decode.mockRestore(); save.mockRestore(); }
});

test('a send held by a fit is dropped when the composer moves to another thread meanwhile', async ({ app: _app }) => {
  const { copyImages } = await import('../lib/composer-clipboard');
  const { ATTACHMENTS_TOTAL_MAX_BYTES, decodedBytes } = await import('@boite/contracts');
  const heavy = Array.from({ length: 30 }, (_, at) => ({ kind: 'image' as const, mimeType: 'image/jpeg' as const, data: Buffer.alloc(400 * 1024, at).toString('base64'), name: `shot-${at}.jpg` }));
  const decode = await slowCodec();
  try {
    await openIdle('t-descriptors');
    await type('a draft for later');
    const before = await store.client!.call('threads.get', { threadId: 't-descriptors' });
    const from = { text: heavy.map((_, at) => `[Image ${at + 1}]`).join(' '), attachments: heavy, queued: [], sending: false, paused: false };
    const copied = clipboard();
    expect(copyImages(copied, from, 0, from.text.length)).toBe(true);
    await openIdle('t-trace');
    await type('look ');
    input().focus();
    input().setSelectionRange(5, 5);
    expect(clipboardEvent('paste', copied).defaultPrevented).toBe(true);
    press('Enter');
    // Away before the pictures fit: the held send must not take the other thread's draft.
    await store.open('t-descriptors');
    const traced = store.composerStates['t-trace']!;
    await waitFor(() => traced.attachments.reduce((sum, one) => sum + decodedBytes(one.data), 0) <= ATTACHMENTS_TOTAL_MAX_BYTES, 4000);
    await new Promise((resolve) => setTimeout(resolve, 50));
    const after = await store.client!.call('threads.get', { threadId: 't-descriptors' });
    expect(after.messages).toEqual(before.messages);
    expect(input().value).toBe('a draft for later');
    expect(traced.text.startsWith('look ')).toBe(true);
  } finally { decode.mockRestore(); }
});

/** A question on t-trace the composer answers, pictures pasted over the byte total on a slow codec, and every answer recorded. */
async function answerWhileFitting() {
  const { copyImages } = await import('../lib/composer-clipboard');
  const { writeAnswer } = await import('../lib/question-reply.svelte');
  const heavy = Array.from({ length: 30 }, (_, at) => ({ kind: 'image' as const, mimeType: 'image/jpeg' as const, data: Buffer.alloc(400 * 1024, at).toString('base64'), name: `shot-${at}.jpg` }));
  await slowCodec();
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {});
  await store.open('t-trace');
  await store.send('question');
  await waitFor(() => store.openThread?.status === 'waiting');
  const question = store.pendingQuestions.find(item => item.threadId === 't-trace')!;
  store.pendingQuestions = [...store.pendingQuestions, { ...question, id: `${question.id}-other` }];
  writeAnswer(store, question.id);
  const answers: { id: string; bytes: number; text: string }[] = [];
  const { decodedBytes } = await import('@boite/contracts');
  vi.spyOn(store, 'answerQuestion').mockImplementation(async (_thread, id, _options, text, attachments) => {
    answers.push({ id, bytes: (attachments ?? []).reduce((sum, one) => sum + decodedBytes(one.data), 0), text: text ?? '' });
    return true;
  });
  const from = { text: heavy.map((_, at) => `[Image ${at + 1}]`).join(' '), attachments: heavy, queued: [], sending: false, paused: false };
  const copied = clipboard();
  expect(copyImages(copied, from, 0, from.text.length)).toBe(true);
  await type('see ');
  input().focus();
  input().setSelectionRange(4, 4);
  expect(clipboardEvent('paste', copied).defaultPrevented).toBe(true);
  const fitted = () => waitFor(() => store.composerStates['t-trace']!.attachments.reduce((sum, one) => sum + decodedBytes(one.data), 0) <= 10 * 1024 * 1024, 4000);
  return { question, answers, fitted, writeAnswer };
}

test('a card answered while its pictures are fitted sends them once they fit', async ({ app: _app }) => {
  const { sendAnswer } = await import('../lib/question-reply.svelte');
  const { question, answers } = await answerWhileFitting();
  // The card's Send, while the box still weighs 12 MB.
  expect(await sendAnswer(store, question)).toBe(true);
  expect(answers).toHaveLength(1);
  expect(answers[0]!.id).toBe(question.id);
  expect(answers[0]!.bytes).toBeLessThanOrEqual(10 * 1024 * 1024);
});

test('words typed while an answer waits for its pictures stay in the box, out of the answer', async ({ app: _app }) => {
  const { sendAnswer } = await import('../lib/question-reply.svelte');
  const { question, answers } = await answerWhileFitting();
  const written = input().value;
  const sending = sendAnswer(store, question);
  await type(`${written} and later`);
  expect(await sending).toBe(true);
  expect(answers).toHaveLength(1);
  expect(answers[0]!.text).toBe(written.trim());
  expect(input().value).toBe(`${written} and later`);
});

test('another question chosen while the answer waits for its pictures does not take the draft', async ({ app: _app }) => {
  const { question, answers, fitted, writeAnswer } = await answerWhileFitting();
  press('Enter');
  writeAnswer(store, `${question.id}-other`);
  await fitted();
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(answers).toEqual([]);
  expect(store.composerStates['t-trace']!.attachments).toHaveLength(30);
});

test('Edit on a sent message over a long unsent draft is one undo step: Ctrl+Z gives the draft back as a plain draft', async ({ app: _app }) => {
  await store.open('t-trace');
  await send('the sent prompt');
  const draft = 'an unsent draft that took an hour to write '.repeat(500);
  await type(draft);
  paste(pngFile('unsent.png'));
  await waitFor(() => chips().length === 1);
  const full = input().value;
  const row = Array.from(document.querySelectorAll('[data-testid=message][data-role=user]')).find(row => row.querySelector('[data-testid=text-part]')?.textContent === 'the sent prompt')!;
  row.querySelector<HTMLButtonElement>('[data-testid=message-edit]')!.click();
  await waitFor(() => input().value === 'the sent prompt');
  const message = store.composerStates['t-trace']!.editing;
  expect(message).toBeTruthy();
  input().focus();
  press('z', { ctrlKey: true });
  await waitFor(() => input().value === full && chips().length === 1);
  // Back to what it was: a draft, which sending would not turn into an edit of that message.
  expect(store.composerStates['t-trace']!.editing ?? null).toBeNull();
  expect(document.querySelector('[data-testid=composer-editing]')).toBeNull();
  press('y', { ctrlKey: true });
  await waitFor(() => input().value === 'the sent prompt');
  expect(store.composerStates['t-trace']!.editing).toBe(message);
});

test('on a phone, a draft emptied at once or replaced by Edit offers Undo in a toast that brings back its text and images', async ({ app: _app }) => {
  await store.open('t-trace');
  await send('the sent prompt');
  touchKeyboard();
  await type('a long prompt typed on the phone '.repeat(300));
  paste(pngFile('phone.png'));
  await waitFor(() => chips().length === 1);
  const full = input().value;
  input().focus();
  // Select all, then the keyboard's delete: the phone has no Ctrl+Z to take it back.
  input().setSelectionRange(0, full.length);
  edit('deleteContentBackward', '', 0);
  await waitFor(() => chips().length === 0 && document.querySelector('[data-testid=undo-toast]') !== null);
  expect(query('[data-testid=undo-toast]')!.textContent).toContain(strings.composer.draftCleared);
  query<HTMLButtonElement>('[data-testid=undo-action]').click();
  await waitFor(() => input().value === full && chips().length === 1);
  // Edit on a sent message replaces the draft the same way, and the toast gives it back.
  const row = Array.from(document.querySelectorAll('[data-testid=message][data-role=user]')).find(row => row.querySelector('[data-testid=text-part]')?.textContent === 'the sent prompt')!;
  row.querySelector<HTMLButtonElement>('[data-testid=message-edit]')!.click();
  await waitFor(() => input().value === 'the sent prompt' && document.querySelector('[data-testid=undo-toast]')?.textContent?.includes(strings.composer.draftReplaced) === true);
  query<HTMLButtonElement>('[data-testid=undo-action]').click();
  await waitFor(() => input().value === full && chips().length === 1);
  expect(store.composerStates['t-trace']!.editing ?? null).toBeNull();
});

test('on a phone, cutting a whole draft with its image offers Undo that brings both back', async ({ app: _app }) => {
  await openIdle('t-trace');
  touchKeyboard();
  await type('a long prompt typed on the phone '.repeat(300));
  paste(pngFile('phone.png'));
  // A picture still loading is not copied: the cut waits until it is read.
  await waitFor(() => chips().length === 1 && loaded());
  const full = input().value;
  input().focus();
  // Cut takes the `[Image 1]` reference and its picture through the composer's own clipboard path.
  input().setSelectionRange(0, full.length);
  clipboardEvent('cut', clipboard());
  await waitFor(() => input().value === '' && chips().length === 0);
  await waitFor(() => document.querySelector('[data-testid=undo-toast]')?.textContent?.includes(strings.composer.draftCleared) === true);
  query<HTMLButtonElement>('[data-testid=undo-action]').click();
  await waitFor(() => input().value === full && chips().length === 1);
});

test('on a phone, the Undo offer of a cleared draft ends when another conversation opens, so it never rewrites the one left behind', async ({ app: _app }) => {
  await openIdle('t-trace');
  touchKeyboard();
  await type('a long prompt typed on the phone '.repeat(300));
  const full = input().value;
  input().focus();
  input().setSelectionRange(0, full.length);
  edit('deleteContentBackward', '', 0);
  await waitFor(() => document.querySelector('[data-testid=undo-toast]') !== null);
  // The same box now writes to another conversation: an Undo here would put the first one's draft back behind the user's back.
  await store.open('t-descriptors');
  await waitFor(() => store.openThread?.id === 't-descriptors' && !store.busy);
  await waitFor(() => document.querySelector('[data-testid=undo-toast]') === null);
  expect(store.composerStates['t-trace']?.text ?? '').toBe('');
});

test('on a phone, the Undo offer of a cleared new conversation ends when another new conversation opens in the same box', async ({ app: _app }) => {
  store.startDraft(null, { fresh: true });
  await waitFor(() => !store.openThread && store.draft !== null && input() !== null);
  touchKeyboard();
  await type('another conversation, parked');
  const other = store.draft!.id;
  store.startDraft(null, { fresh: true });
  await waitFor(() => store.draft !== null && store.draft.id !== other && input().value === '');
  await type('a long prompt typed on the phone '.repeat(300));
  const full = input().value;
  input().focus();
  input().setSelectionRange(0, full.length);
  edit('deleteContentBackward', '', 0);
  await waitFor(() => document.querySelector('[data-testid=undo-toast]') !== null);
  // Both are the box's `draft` key: only the draft's own identity tells them apart.
  store.startDraft(null, { draftId: other });
  await waitFor(() => store.draft?.id === other && input().value === 'another conversation, parked');
  await waitFor(() => document.querySelector('[data-testid=undo-toast]') === null);
});

test('on a phone, a file attached after the draft was cleared ends the Undo offer, which would take the file back instead', async ({ app: _app }) => {
  await openIdle('t-trace');
  touchKeyboard();
  await type('a long prompt typed on the phone '.repeat(300));
  const full = input().value;
  input().focus();
  input().setSelectionRange(0, full.length);
  edit('deleteContentBackward', '', 0);
  await waitFor(() => chips().length === 0 && document.querySelector('[data-testid=undo-toast]') !== null);
  paste(new File(['notes'], 'notes.txt', { type: 'text/plain' }));
  await waitFor(() => chips().length === 1);
  await waitFor(() => document.querySelector('[data-testid=undo-toast]') === null);
});

test('on a phone, removing the only file or picture of a draft offers Undo that brings it back', async ({ app: _app }) => {
  await openIdle('t-trace');
  touchKeyboard();
  paste(new File(['notes'], 'notes.txt', { type: 'text/plain' }));
  await waitFor(() => chips().length === 1);
  // The chip's remove button fires no input event, yet it empties the draft as surely as select-all and delete.
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => chips().length === 0 && document.querySelector('[data-testid=undo-toast]')?.textContent?.includes(strings.composer.draftCleared) === true);
  query<HTMLButtonElement>('[data-testid=undo-action]').click();
  await waitFor(() => chips().length === 1);
  // A picture leaves only the space after its `[Image 1]` reference behind: the draft is just as empty.
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => chips().length === 0);
  paste(pngFile('only.png'));
  await waitFor(() => chips().length === 1 && input().value.includes('[Image 1]') && document.querySelector('[data-testid=undo-toast]') === null);
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => chips().length === 0 && document.querySelector('[data-testid=undo-toast]')?.textContent?.includes(strings.composer.draftCleared) === true);
  query<HTMLButtonElement>('[data-testid=undo-action]').click();
  await waitFor(() => chips().length === 1 && input().value.includes('[Image 1]'));
});

test('on a phone, a file that finishes reading in a conversation left behind keeps the Undo offer of the one on screen', async ({ app: _app }) => {
  await openIdle('t-trace');
  touchKeyboard();
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  const read = FileReader.prototype.readAsDataURL;
  vi.spyOn(FileReader.prototype, 'readAsDataURL').mockImplementation(function (this: FileReader, file: Blob) { void gate.then(() => read.call(this, file)); });
  paste(new File(['notes'], 'slow.txt', { type: 'text/plain' }));
  await store.open('t-descriptors');
  await waitFor(() => store.openThread?.id === 't-descriptors' && !store.busy);
  await type('a long prompt typed on the phone '.repeat(300));
  const full = input().value;
  input().focus();
  input().setSelectionRange(0, full.length);
  edit('deleteContentBackward', '', 0);
  await waitFor(() => document.querySelector('[data-testid=undo-toast]') !== null);
  release();
  await waitFor(() => store.composerStates['t-trace']?.attachments.length === 1);
  expect(document.querySelector('[data-testid=undo-toast]')).not.toBeNull();
});

test('a retry whose resend fails leaves the words typed meanwhile in the box and holds its prompt in the queue', async ({ app: _app }) => {
  await store.open('t-trace');
  await send('the prompt to retry');
  const prompt = store.openThread!.messages.findLast(message => message.role === 'user')!;
  const client = store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'turns.start') { await gate; throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'resend refused' }); }
    return call(method, params);
  });
  const retrying = retryTurn(store, 't-trace', prompt);
  await type('the next prompt, typed while the retry went out');
  release();
  await retrying;
  expect(input().value).toBe('the next prompt, typed while the retry went out');
  expect(store.composerStates['t-trace']!.queued.map(entry => entry.text)).toEqual(['the prompt to retry']);
  expect(store.composerStates['t-trace']!.paused).toBe(true);
});

test('a picture refused while it loads leaves no undo step naming it, and keeps the typing done meanwhile', async ({ app: _app }) => {
  await openIdle('t-trace');
  await type('Look at ');
  let fail: (() => void) | undefined;
  vi.spyOn(FileReader.prototype, 'readAsDataURL').mockImplementation(function (this: FileReader) {
    fail = () => this.onerror?.(new ProgressEvent('error') as ProgressEvent<FileReader>);
  });
  paste(pngFile('broken.png'));
  await waitFor(() => input().value === 'Look at [Image 1] ' && fail !== undefined);
  input().focus();
  // Typing while it loads records steps that hold its placeholder.
  edit('insertText', 'Look at [Image 1] a', 19, 'a');
  fail!();
  await waitFor(() => chips().length === 0);
  expect(store.error).toContain('broken.png');
  expect(input().value).toBe('Look at  a');
  const seen: string[] = [];
  for (let step = 0; step < 4; step++) {
    press('z', { ctrlKey: true });
    await new Promise(resolve => setTimeout(resolve, 10));
    seen.push(input().value);
  }
  expect(seen.filter(value => value.includes('[Image'))).toEqual([]);
  // The letter typed during the read is its own step, then the box before the paste.
  expect(seen.slice(0, 2)).toEqual(['Look at  ', 'Look at ']);
});

test('a loading tile removed before its read ends stays gone once the read lands', async ({ app: _app }) => {
  await openIdle('t-trace');
  await type('Look at ');
  const original = FileReader.prototype.readAsDataURL;
  let release: (() => void) | undefined;
  vi.spyOn(FileReader.prototype, 'readAsDataURL').mockImplementation(function (this: FileReader, blob: Blob) {
    release = () => original.call(this, blob);
  });
  paste(pngFile('gone.png'));
  await waitFor(() => input().value === 'Look at [Image 1] ' && release !== undefined);
  const placeholder = store.composerStates['t-trace']!.attachments[0]!;
  const read = new Promise<void>(resolve => followRead(placeholder, () => resolve()));
  query<HTMLButtonElement>('[data-testid=composer-attachment-remove]').click();
  await waitFor(() => chips().length === 0);
  release!();
  await read;
  flushSync();
  expect(chips()).toEqual([]);
  expect(input().value).toBe('Look at  ');
  // Undo back past the removal brings the tile back as the read left it: loaded, its reference beside it.
  press('z', { ctrlKey: true });
  await waitFor(() => chips().length === 1);
  expect(input().value).toBe('Look at [Image 1] ');
  expect(loaded()).toBe(true);
});

test('copying an image reference carries its picture to another composer, and stays text in its own', async ({ app: _app }) => {
  await openIdle('t-trace');
  await type('A ');
  paste(pngFile('first.png'));
  await waitFor(() => input().value === 'A [Image 1] ');
  paste(pngFile('second.png'));
  await waitFor(() => input().value === 'A [Image 1] [Image 2] ' && loaded());
  input().focus();
  input().setSelectionRange(12, 21);
  const copied = clipboard();
  expect(clipboardEvent('copy', copied).defaultPrevented).toBe(true);
  expect(copied.getData('text/plain')).toBe('[Image 2]');

  // Back into the same prompt it is plain text: its reference already names that picture.
  input().setSelectionRange(input().value.length, input().value.length);
  expect(clipboardEvent('paste', copied).defaultPrevented).toBe(false);
  expect(chips()).toHaveLength(2);

  await store.open('t-descriptors');
  await waitFor(() => store.openThread?.id === 't-descriptors' && !store.busy);
  await type('see ');
  input().focus();
  input().setSelectionRange(4, 4);
  expect(clipboardEvent('paste', copied).defaultPrevented).toBe(true);
  await waitFor(() => input().value === 'see [Image 1]');
  expect(chips().map(chip => chip.getAttribute('title'))).toEqual(['[Image 1] · second.png']);
  // Twice is the same picture under the same number, and the text-only fallback finds the copy too.
  const stripped = clipboard();
  stripped.setData('text/plain', '[Image 2]');
  expect(clipboardEvent('paste', stripped).defaultPrevented).toBe(true);
  await waitFor(() => input().value === 'see [Image 1][Image 1]');
  expect(chips()).toHaveLength(1);
  // The paste is one step: undo takes its text and its picture together.
  press('z', { ctrlKey: true });
  press('z', { ctrlKey: true });
  await waitFor(() => input().value === 'see ' && chips().length === 0);
  expect(store.composerStates['t-trace']!.attachments).toHaveLength(2);
});

test('the agent\'s suggested next message fills the empty box on Tab without sending, Esc dismisses it for that turn only', async ({ app: _app }) => {
  // The fake agent suggests after a turn that finished well, as Claude and Codex do; the message sent clears it.
  store.attach(new FakeClient({ suggestDemo: true }));
  await store.connect();
  await openIdle('t-trace');
  await waitFor(() => !!store.openThread?.suggestion);
  expect(store.openThread!.suggestion!.text).toContain('trace.get');
  await send('first request');
  await waitFor(() => !!store.openThread?.suggestion);
  const suggestion = store.openThread!.suggestion!;
  expect(suggestion.turnId).toBe(store.openThread!.turns.at(-1)!.id);
  await waitFor(() => document.querySelector('[data-testid=composer-suggestion]') !== null);
  expect(query('[data-testid=composer-suggestion] .ghost-text').textContent).toBe(suggestion.text);
  expect(input().placeholder).toBe('');

  const sent = vi.spyOn(store, 'send');
  input().focus();
  expect(press('Tab')).toBe(false);
  flushSync();
  expect(input().value).toBe(suggestion.text);
  expect(document.querySelector('[data-testid=composer-suggestion]')).toBeNull();
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(sent).not.toHaveBeenCalled();

  // Cleared, the draft gives the suggestion back; Esc puts it away.
  await type('');
  await waitFor(() => document.querySelector('[data-testid=composer-suggestion]') !== null);
  input().focus();
  expect(press('Escape')).toBe(false);
  flushSync();
  expect(document.querySelector('[data-testid=composer-suggestion]')).toBeNull();
  expect(document.querySelector('[data-testid=composer-suggestion-chip]')).toBeNull();
  expect(press('Tab')).toBe(true);
  expect(input().value).toBe('');

  // The next turn's suggestion shows again; the message that starts it clears the old one at once.
  sent.mockRestore();
  await type('second request');
  input().focus();
  press('Enter');
  await waitFor(() => store.openThread?.suggestion === null || store.openThread?.suggestion?.turnId !== suggestion.turnId);
  await waitFor(() => !store.busy && !!store.openThread?.suggestion && store.openThread.suggestion.turnId !== suggestion.turnId);
  await waitFor(() => document.querySelector('[data-testid=composer-suggestion]') !== null);
});

test('a phone taps the suggestion chip to write it in, and its x dismisses it', async ({ app: _app }) => {
  await openIdle('t-trace');
  store.openThread!.suggestion = { turnId: 'turn-phone', text: 'Now update the docs to match', at: Date.now() };
  flushSync();
  const chip = query('[data-testid=composer-suggestion-chip]');
  expect(chip.querySelector('[data-testid=composer-suggestion-use]')!.textContent).toBe('Now update the docs to match');
  query<HTMLButtonElement>('[data-testid=composer-suggestion-use]').click();
  flushSync();
  expect(input().value).toBe('Now update the docs to match');
  expect(document.querySelector('[data-testid=composer-suggestion-chip]')).toBeNull();
  await type('');
  await waitFor(() => document.querySelector('[data-testid=composer-suggestion-chip]') !== null);
  query<HTMLButtonElement>('[data-testid=composer-suggestion-dismiss]').click();
  flushSync();
  expect(document.querySelector('[data-testid=composer-suggestion-chip]')).toBeNull();
  expect(input().value).toBe('');
});

test('no suggestion with the setting off', async ({ app: _app }) => {
  await openIdle('t-trace');
  store.openThread!.suggestion = { turnId: 'turn-off', text: 'Commit this with a short message', at: Date.now() };
  flushSync();
  expect(document.querySelector('[data-testid=composer-suggestion]')).not.toBeNull();
  store.settings = { ...store.settings!, promptSuggestions: false };
  flushSync();
  expect(document.querySelector('[data-testid=composer-suggestion]')).toBeNull();
});
