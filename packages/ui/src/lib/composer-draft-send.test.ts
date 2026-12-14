import { expect, vi } from 'vitest';
import { test } from '../test/fake-client';
import { chipChoice } from './composer-choice';

const choice = { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null, permissionMode: 'default' } as const;

test('a private draft left while it is sent still makes a private conversation', async ({ store, client }) => {
  store.startDraft(null);
  store.setDraftIncognito(true);
  const calls = vi.spyOn(client, 'call');
  const sent = store.submit('Private message', choice);
  store.startDraft('p-notes');
  await sent;
  const create = calls.mock.calls.find(([method]) => method === 'threads.create')?.[1] as { incognito?: boolean } | undefined;
  expect(create?.incognito).toBe(true);
});

test('a draft left while it is sent keeps the next draft\'s access mode', async ({ store }) => {
  store.startDraft('p-boite');
  const sent = store.submit('A', choice);
  store.startDraft('p-notes');
  store.remember({ ...choice, permissionMode: 'bypassPermissions' });
  await sent;
  expect(store.draftChoice?.permissionMode).toBe('bypassPermissions');
});

test('a reply in a conversation keeps the access mode a draft last picked', async ({ store }) => {
  store.startDraft('p-boite');
  store.remember({ ...choice, permissionMode: 'acceptEdits' });
  await store.open('t-trace');
  expect(await store.submit('Follow-up', chipChoice(store, store.openThread)!)).toBeTruthy();
  store.startDraft('p-notes', { fresh: true });
  expect(store.defaultChoice()?.permissionMode).toBe('acceptEdits');
});
