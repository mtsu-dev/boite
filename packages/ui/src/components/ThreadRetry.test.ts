import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../test/fake-client';
import AssistantMessage from './AssistantMessage.svelte';
import FailedAttempts from './FailedAttempts.svelte';
import ThreadRecovery from './ThreadRecovery.svelte';
import ThreadRetry from './ThreadRetry.svelte';

let view: ReturnType<typeof mount> | undefined;
afterEach(() => {
  vi.useRealTimers();
  if (view) unmount(view, { outro: false });
  view = undefined;
  document.body.replaceChildren();
});

test('a capacity retry counts down to its next try and Stop retrying cancels it once', async ({ ready }) => {
  const { store, client } = await ready();
  await store.open('t-trace');
  const turnId = store.openThread!.turns.at(-1)!.id;
  client.planRetry('t-trace', { kind: 'capacity', turnId, at: Date.now() + 90_000, attempt: 2, attempts: 3, resetsAt: null });
  await vi.waitFor(() => expect(store.openThread?.retry?.kind).toBe('capacity'));
  view = mount(ThreadRetry, { target: document.body, props: { store } });
  flushSync();
  const banner = document.querySelector('[data-testid="thread-retry"]')!;
  expect(banner.textContent).toContain('Model at capacity');
  expect(banner.textContent).toMatch(/Trying again in 1m (29|30)s, try 2 of 3\./);
  const spy = vi.spyOn(client, 'call');
  const cancel = document.querySelector<HTMLButtonElement>('[data-testid="thread-retry-cancel"]')!;
  cancel.click();
  cancel.click();
  await vi.waitFor(() => expect(store.openThread?.retry ?? null).toBeNull());
  expect(spy.mock.calls.filter(([method]) => method === 'turns.cancelRetry')).toHaveLength(1);
  flushSync();
  expect(document.querySelector('[data-testid="thread-retry"]')).toBeNull();
});

test('a usage limit resume names the time it resumes at, and a paired phone can cancel it', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, principal: 'session' });
  await store.open('t-trace');
  const turnId = store.openThread!.turns.at(-1)!.id;
  const at = Date.now() + 2 * 3_600_000;
  client.planRetry('t-trace', { kind: 'usage-limit', turnId, at, attempt: 1, attempts: 1, resetsAt: at - 60_000 });
  await vi.waitFor(() => expect(store.openThread?.retry?.kind).toBe('usage-limit'));
  view = mount(ThreadRetry, { target: document.body, props: { store } });
  flushSync();
  const banner = document.querySelector('[data-testid="thread-retry"]')!;
  expect(banner.textContent).toContain('Usage limit reached');
  expect(banner.textContent).toMatch(/Resumes at .+, once the limit has reset, in 1h 59m\./);
  client.planRetry('t-trace', { kind: 'usage-limit', turnId, at: Date.now() + 120_000, attempt: 2, attempts: 4, resetsAt: Date.now() - 60_000 });
  await vi.waitFor(() => expect(banner.textContent).toMatch(/Trying again in (1m 59s|2m.*), try 2 of 4\./));
  expect(banner.textContent).not.toContain('Quota resets at');
  document.querySelector<HTMLButtonElement>('[data-testid="thread-retry-cancel"]')!.click();
  await vi.waitFor(() => expect(store.openThread?.retry ?? null).toBeNull());
});

test('an automatic resume counts down to its try and Do not resume cancels it', async ({ ready }) => {
  const { store, client } = await ready();
  await store.open('t-trace');
  const turnId = store.openThread!.turns.at(-1)!.id;
  client.planRetry('t-trace', { kind: 'auto-continue', turnId, at: Date.now() + 60_000, attempt: 1, attempts: 2, resetsAt: null });
  await vi.waitFor(() => expect(store.openThread?.retry?.kind).toBe('auto-continue'));
  view = mount(ThreadRetry, { target: document.body, props: { store } });
  flushSync();
  const banner = document.querySelector('[data-testid="thread-retry"]')!;
  expect(banner.getAttribute('aria-label')).toBe('Stopped before its answer');
  expect(banner.textContent).toMatch(/Resumes by itself in (59|60)s, resume 1 of 2\./);
  expect(banner.textContent).toContain('Do not resume');
  document.querySelector<HTMLButtonElement>('[data-testid="thread-retry-cancel"]')!.click();
  await vi.waitFor(() => expect(store.openThread?.retry ?? null).toBeNull());
});

test('a failed turn\'s card resumes it in its session, and holds its automatic resume instead of a second notice', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const failed = client.failLastTurn('t-trace', 'API Error: 502 Bad Gateway');
  await store.open('t-trace');
  client.planRetry('t-trace', { kind: 'auto-continue', turnId: failed.id, at: Date.now() + 9_000, attempt: 1, attempts: 2, resetsAt: null });
  await vi.waitFor(() => expect(store.openThread?.retry?.kind).toBe('auto-continue'));
  const answer = store.openThread!.messages.findLast(message => message.turnId === failed.id && message.role === 'assistant')!;
  const prompts = store.openThread!.messages.filter(message => message.role === 'user').length;
  const host = document.body.appendChild(document.createElement('div'));
  const card = mount(AssistantMessage, { target: host, props: { store, threadId: 't-trace', message: answer, signedOut: null, showModel: false } });
  const notices = mount(ThreadRecovery, { target: document.body, props: { store } });
  view = mount(ThreadRetry, { target: document.body, props: { store } });
  try {
    flushSync();
    const part = document.querySelector('[data-testid="error-part"]')!;
    // One notice for one stop: the countdown and its Do not resume are on the card, none docked under it.
    expect(document.querySelector('[data-testid="thread-retry"]')).toBeNull();
    expect(document.querySelector('[data-testid="thread-interrupted"]')).toBeNull();
    expect(part.querySelector('[data-testid="retry-countdown"]')?.textContent).toMatch(/Resumes by itself in [89]s, resume 1 of 2\./);
    expect(part.querySelector('[data-testid="error-retry"]')?.textContent).toBe('Resume now');
    // Do not resume leaves the card's Resume, still the one way back.
    part.querySelector<HTMLButtonElement>('[data-testid="error-resume-cancel"]')!.click();
    await vi.waitFor(() => expect(store.openThread?.retry ?? null).toBeNull());
    flushSync();
    expect(part.querySelector('[data-testid="retry-countdown"]')).toBeNull();
    expect(document.querySelector('[data-testid="thread-interrupted"]')).toBeNull();
    // A cache ping leaves the failed turn as the last one the core can resume.
    store.openThread!.turns.push({ ...failed, id: 'cache-ping', status: 'done', error: null,
      execution: { ...failed.execution!, operation: 'keepalive', automatic: true } });
    flushSync();
    const spy = vi.spyOn(client, 'call');
    const resume = part.querySelector<HTMLButtonElement>('[data-testid="error-retry"]')!;
    expect(resume?.textContent).toBe('Resume');
    resume.click();
    resume.click();
    await vi.waitFor(() => expect(store.openThread?.turns.at(-1)?.execution?.operation).toBe('resume'));
    // It carries on from where the turn stopped: no rewind, the prompt is not sent again.
    const methods = spy.mock.calls.map(([method]) => method);
    expect(methods.filter(method => method === 'turns.resume')).toHaveLength(1);
    expect(methods).not.toContain('turns.start');
    expect(methods).not.toContain('threads.rewind');
    expect(store.openThread!.turns.find(turn => turn.id === failed.id)?.status).toBe('error');
    expect(store.openThread!.messages.filter(message => message.role === 'user')).toHaveLength(prompts);
  } finally {
    unmount(card, { outro: false });
    unmount(notices, { outro: false });
  }
});

test('a run of failures folded into one card still resumes from it, its countdown on it', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const failed = client.failLastTurn('t-trace', 'API Error: 502 Bad Gateway');
  await store.open('t-trace');
  client.planRetry('t-trace', { kind: 'auto-continue', turnId: failed.id, at: Date.now() + 60_000, attempt: 2, attempts: 2, resetsAt: null });
  await vi.waitFor(() => expect(store.openThread?.retry?.kind).toBe('auto-continue'));
  const thread = store.openThread!;
  const attempts = thread.messages.filter(message => message.turnId === failed.id && message.role === 'assistant');
  view = mount(FailedAttempts, { target: document.body, props: { store, threadId: 't-trace', messages: attempts, turns: thread.turns, signedOut: null, canFork: false, reveal: null, oninspect: () => {} } });
  flushSync();
  const part = document.querySelector('[data-testid="failed-attempts"] [data-testid="error-part"]')!;
  expect(part.querySelector('[data-testid="retry-countdown"]')?.textContent).toMatch(/resume 2 of 2\./);
  expect(part.querySelector('[data-testid="failed-attempts-toggle"]')).not.toBeNull();
  const spy = vi.spyOn(client, 'call');
  part.querySelector<HTMLButtonElement>('[data-testid="error-retry"]')!.click();
  await vi.waitFor(() => expect(store.openThread?.turns.at(-1)?.execution?.operation).toBe('resume'));
  expect(spy.mock.calls.map(([method]) => method)).not.toContain('turns.start');
});
