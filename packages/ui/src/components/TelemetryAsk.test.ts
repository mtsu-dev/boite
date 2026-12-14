import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import TelemetryAsk from './TelemetryAsk.svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { TELEMETRY_ASK_STORAGE_KEY, askDismissed, calm, type CalmState } from '../lib/telemetry-ask';

/**
 * The analytics question left the tour: it is asked once, plainly, at a quiet
 * moment after a first answer, and each of its buttons is the answer.
 */

let running: Record<string, unknown> | null = null;
let store: Store;
let client: FakeClient;

beforeEach(async () => {
  window.localStorage.clear();
  client = new FakeClient({ delayMs: 5 });
  store = new Store();
  store.attach(client);
  await store.connect();
});

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  window.localStorage.clear();
  vi.restoreAllMocks();
  store.detach();
});

function mountAsk(props: { touring?: boolean; covered?: boolean } = {}) {
  running = mount(TelemetryAsk, { target: document.body, props: { store, calmMs: 10, ...props } });
  flushSync();
}

/** One conversation runs a turn to its end, as a first message does. */
async function firstAnswer(): Promise<void> {
  const account = (await client.call('accounts.list', {})).find(row => row.providerId === 'echo')!;
  const thread = await client.call('threads.create', { projectId: store.projects.find(project => project.kind !== 'drafts')!.id, providerId: 'echo', accountId: account.id });
  await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
  await vi.waitFor(() => expect(store.threads.find(row => row.id === thread.id)?.status).toBe('running'), { timeout: 4000 });
  await vi.waitFor(() => expect(store.threads.find(row => row.id === thread.id)?.status).not.toBe('running'), { timeout: 4000 });
}

const card = () => document.querySelector('[data-testid=telemetry-ask]');

test('the quiet moment is the conversation in front, an answer back, nothing running and nothing managed', () => {
  const quiet: CalmState = { owner: true, touring: false, chatInFront: true, answered: true, working: false, managed: false };
  expect(calm(quiet)).toBe(true);
  for (const key of ['touring', 'working', 'managed'] as const) expect(calm({ ...quiet, [key]: true })).toBe(false);
  for (const key of ['owner', 'chatInFront', 'answered'] as const) expect(calm({ ...quiet, [key]: false })).toBe(false);
});

test('nothing is asked on the way to the first message, nor while the tour is open', async () => {
  mountAsk({ touring: true });
  await new Promise(resolve => setTimeout(resolve, 60));
  flushSync();
  expect(card()).toBeNull();
});

test('after a first answer and a quiet moment, a plain question asks once and a button answers it', async () => {
  mountAsk();
  await new Promise(resolve => setTimeout(resolve, 60));
  flushSync();
  expect(card()).toBeNull();

  await firstAnswer();
  await vi.waitFor(() => { flushSync(); expect(card()).not.toBeNull(); }, { timeout: 4000 });
  const text = card()!.textContent ?? '';
  expect(text).toContain('Help improve Boite?');
  expect(text).not.toMatch(/SOUL|DEAL|:c/);
  expect(text).toContain('counted anonymously (except turning analytics off)');
  // Refusing weighs as much as either yes: the three answers are the same button.
  const answers = ['basic', 'enhanced', 'off'].map(mode => document.querySelector<HTMLButtonElement>(`[data-testid=telemetry-ask-${mode}]`)!.className);
  expect(new Set(answers).size).toBe(1);

  const call = vi.spyOn(client, 'call');
  document.querySelector<HTMLButtonElement>('[data-testid=telemetry-ask-enhanced]')!.click();
  await vi.waitFor(() => expect(call).toHaveBeenCalledWith('telemetry.configure', { mode: 'enhanced', countChoice: true }));
  expect(await client.call('telemetry.state', {})).toMatchObject({ mode: 'enhanced' });
  await vi.waitFor(() => { flushSync(); expect(card()).toBeNull(); });
});

test.each(['basic', 'off'] as const)('%s answers in one click, Off without counting the choice', async mode => {
  mountAsk();
  await firstAnswer();
  await vi.waitFor(() => { flushSync(); expect(card()).not.toBeNull(); }, { timeout: 4000 });
  const call = vi.spyOn(client, 'call');
  document.querySelector<HTMLButtonElement>(`[data-testid=telemetry-ask-${mode}]`)!.click();
  await vi.waitFor(() => expect(call).toHaveBeenCalledWith('telemetry.configure', { mode, countChoice: mode !== 'off' }));
  const state = await client.call('telemetry.state', {});
  expect(state.mode).toBe(mode);
  expect(state.undecided).toBeUndefined();
});

test('closing it puts the question off for good on this device, sending nothing', async () => {
  mountAsk();
  await firstAnswer();
  await vi.waitFor(() => { flushSync(); expect(card()).not.toBeNull(); }, { timeout: 4000 });
  const call = vi.spyOn(client, 'call');
  document.querySelector<HTMLButtonElement>('[data-testid=telemetry-ask-later]')!.click();
  await vi.waitFor(() => { flushSync(); expect(card()).toBeNull(); });
  expect(call).not.toHaveBeenCalledWith('telemetry.configure', expect.anything());
  expect(askDismissed()).toBe(true);
  expect(window.localStorage.getItem(TELEMETRY_ASK_STORAGE_KEY)).not.toBeNull();
});

test('a core whose owner already chose is not asked', async () => {
  await client.call('telemetry.configure', { mode: 'basic' });
  mountAsk();
  await firstAnswer();
  await new Promise(resolve => setTimeout(resolve, 80));
  flushSync();
  expect(card()).toBeNull();
});

test('a dialog over the page holds the question back', async () => {
  mountAsk({ covered: true });
  await firstAnswer();
  await new Promise(resolve => setTimeout(resolve, 80));
  flushSync();
  expect(card()).toBeNull();
});
