import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { LIMIT_SWITCH_NO_QUOTA } from '@boite/contracts';
import { setLocaleSetting } from '../lib/i18n.svelte';
import { FakeContext } from '../lib/fake-client/context';
import { offerRecovery, resumeTurn } from '../lib/fake-client/recovery';
import { seed } from '../lib/fake-client/seed';
import { test } from '../test/fake-client';
import ThreadRecovery from './ThreadRecovery.svelte';

let view: ReturnType<typeof mount> | undefined;
afterEach(() => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  document.body.replaceChildren();
});

test('a held prompt resumes once on its owning store, retaining input and execution', async ({ ready }) => {
  const { store, client } = await ready();
  const held = client.holdAfterRestart('t-trace', 'keep this exact prompt');
  await store.open('t-trace');
  await expect(client.call('threads.archive', { threadId: held.threadId, onlyIfIdle: true })).rejects.toThrow('threadId: a turn is still running; expected an idle conversation family');
  await store.archive(held.threadId, true);
  expect(store.error).toBe(`An agent is still at work in "${store.openThread!.title}". Wait for its end, or stop it.`);
  const before = store.openThread!.messages.filter(message => message.turnId === held.id && message.role === 'user');
  const spy = vi.spyOn(client, 'call');
  view = mount(ThreadRecovery, { target: document.body, props: { store } });
  flushSync();
  expect(document.body.textContent).toContain('Prompt saved before restart');
  const resume = document.querySelector<HTMLButtonElement>('button')!;
  resume.click();
  resume.click();
  await vi.waitFor(() => expect(spy.mock.calls.filter(([method]) => method === 'turns.recover')).toHaveLength(1));
  await client.settled();
  const after = await client.call('threads.get', { threadId: held.threadId });
  expect(after.turns.find(turn => turn.id === held.id)).toMatchObject({ status: 'done', execution: held.execution });
  expect(after.messages.filter(message => message.turnId === held.id && message.role === 'user')).toEqual(before);
  flushSync();
  expect(document.querySelector('[data-testid="thread-recovery"]')).toBeNull();
});

test('a paired client can discard exactly the held prompt without starting a turn', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, principal: 'session' });
  const held = client.holdAfterRestart('t-trace', 'discard this');
  await store.open('t-trace');
  view = mount(ThreadRecovery, { target: document.body, props: { store } });
  flushSync();
  document.querySelectorAll<HTMLButtonElement>('button')[1]!.click();
  await vi.waitFor(() => expect(store.openThread?.turns.find(turn => turn.id === held.id)?.status).toBe('stopped'));
  expect((await client.call('scheduler.get', {})).running.filter(run => run.threadId === held.threadId)).toEqual([]);
  const repeated = await client.call('turns.recover', { threadId: held.threadId, turnId: held.id, action: 'resume' });
  expect(repeated.status).toBe('stopped');
  expect(repeated.queueHold).toBeNull();
});

test('a paired client can resume a usage-limited turn on a different offered model and its selected effort', async ({ ready }) => {
  const { store, client } = await ready({ principal: 'session', delayMs: 0 });
  const threadId = 't-trace';
  await client.call('threads.update', { threadId, accountId: 'a-claude-main', model: 'claude-sonnet-5-5' });
  await store.probeModels('claude', 'a-claude-main');
  await store.open(threadId);
  const thread = store.openThread!;
  const turnId = thread.turns.at(-1)!.id;
  const model = store.modelsOf(thread.providerId, thread.accountId).find(entry => entry.id !== thread.model)!;
  const effort = model.effort!.levels.find(level => level.id !== model.effort!.default)!.id;
  const alias = `${model.id}-${effort}`;
  const offered = store.modelsOf.bind(store);
  vi.spyOn(store, 'modelsOf').mockImplementation((provider, account) => offered(provider, account).map(row =>
    row.id === model.id ? { ...row, aliases: [{ id: alias, effort }] } : row));
  vi.spyOn(store, 'catalogHas').mockReturnValue(true);
  client.offerRecovery(threadId, { kind: 'usage-limit', turnId, resetsAt: Date.now() + 60_000 });
  await vi.waitFor(() => expect(store.openThread?.recovery?.kind).toBe('usage-limit'));
  view = mount(ThreadRecovery, { target: document.body, props: { store } });
  flushSync();
  expect(document.body.textContent).toContain('Quota resets at');
  document.querySelector<HTMLButtonElement>('[aria-label="Resume with another model"]')!.click();
  const search = () => document.querySelector<HTMLInputElement>('[data-testid=picker-search]');
  await vi.waitFor(() => expect(search()).not.toBeNull());
  search()!.value = alias;
  search()!.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  const option = () => document.querySelector<HTMLButtonElement>(`[data-model="${model.id}"]`);
  await vi.waitFor(() => expect(option()?.textContent).toContain(model.name));
  option()!.click();
  await vi.waitFor(() => expect(store.openThread?.turns.at(-1)?.execution).toMatchObject({ operation: 'resume', model: model.id, effort }));
  const resumedId = store.openThread?.turns.at(-1)?.id;
  expect((await client.call('turns.resume', { threadId, turnId, model: model.id, effort })).id).toBe(resumedId);
  await expect(client.call('turns.resume', { threadId, turnId, model: model.id, effort: model.effort!.default })).rejects.toThrow('already resumed');
  expect(store.openThread?.recovery).toBeNull();
});

test('the core\'s no-quota reason after a switch reads in the user\'s language', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  const threadId = 't-trace';
  await store.open(threadId);
  const turnId = store.openThread!.turns.at(-1)!.id;
  client.offerRecovery(threadId, { kind: 'usage-limit', turnId, resetsAt: null, detail: LIMIT_SWITCH_NO_QUOTA });
  await vi.waitFor(() => expect(store.openThread?.recovery?.detail).toBe(LIMIT_SWITCH_NO_QUOTA));
  try {
    view = mount(ThreadRecovery, { target: document.body, props: { store } });
    flushSync();
    expect(document.body.textContent).toContain('The selected account or model has no confirmed quota left.');
    // The selection was read and found spent: its reset is not what is unknown.
    expect(document.body.textContent).not.toContain('The quota reset time is unknown.');
    await setLocaleSetting('fr');
    flushSync();
    expect(document.body.textContent).toContain('Le compte ou le modèle choisi n\'a plus de quota confirmé.');
    expect(document.body.textContent).not.toContain('L\'heure de réinitialisation du quota est inconnue.');
    expect(document.body.textContent).not.toContain(LIMIT_SWITCH_NO_QUOTA);
  } finally { await setLocaleSetting('en'); }
});

test('the fake client remembers the overridden effort of a removed resume alias', async () => {
  const ctx = new FakeContext({ delayMs: 0 });
  seed(ctx);
  const thread = ctx.thread('t-trace');
  const turnId = thread.turns.at(-1)!.id;
  const model = {
    id: 'alternate', name: 'Alternate',
    effort: { default: 'low', levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }] },
  };
  const alias = 'alternate-high';
  const key = `${thread.providerId}::${thread.accountId}`;
  ctx.modelCatalogs.set(key, [{ ...model, aliases: [{ id: alias, effort: 'high' }] }]);
  offerRecovery(ctx, thread.id, { kind: 'usage-limit', turnId, resetsAt: Date.now() + 60_000 });
  const request = { threadId: thread.id, turnId, model: alias };
  const resumed = resumeTurn(ctx, { ...request, effort: 'low' });
  await ctx.inFlight.get(thread.id)?.done;
  expect(resumed.execution).toMatchObject({ model: model.id, effort: 'low' });

  ctx.modelCatalogs.set(key, [model]);
  expect(resumeTurn(ctx, { ...request, effort: 'low' }).id).toBe(resumed.id);
  expect(() => resumeTurn(ctx, request)).toThrow('already resumed with another reasoning effort');
});

test('offline controls stay disabled and a response from a detached machine cannot replace the current thread', async ({ ready }) => {
  const { store, client } = await ready();
  const held = client.holdAfterRestart('t-trace', 'later');
  await store.open('t-trace');
  view = mount(ThreadRecovery, { target: document.body, props: { store } });
  store.connection = 'closed';
  flushSync();
  expect([...document.querySelectorAll<HTMLButtonElement>('button')].every(button => button.disabled)).toBe(true);
  store.connection = 'ready';
  let reject: (error: Error) => void = () => undefined;
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'turns.recover'
    ? new Promise((_, failure) => { reject = failure; }) : call(method, params));
  const pending = store.recoverTurn(held.threadId, held.id, 'resume');
  await store.open('t-descriptors');
  reject(new Error('old machine failed'));
  await pending;
  expect(store.openThread?.id).toBe('t-descriptors');
  expect(store.error).not.toBe('old machine failed');
});
