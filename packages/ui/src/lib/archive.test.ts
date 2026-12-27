import { afterEach, expect } from 'vitest';
import { test } from '../test/fake-client';
import { archiveThread } from './archive';
import { closed } from './archive-history';
import { undo } from './undo.svelte';

afterEach(() => { undo.dismiss(); closed.length = 0; });

test('Undo is offered for an archived conversation, never for an incognito one, which is erased', async ({ ready }) => {
  const { store } = await ready();
  expect(await archiveThread(store, 't-trace')).toBe(true);
  expect(undo.current).not.toBeNull();
  undo.dismiss();
  closed.length = 0;
  store.startDraft(null);
  store.setDraftIncognito(true);
  expect(await store.submit('Private', store.defaultChoice()!)).toBe(true);
  const hidden = store.openThread!;
  expect(await archiveThread(store, hidden.id)).toBe(true);
  expect(undo.current).toBeNull();
  expect(closed).toEqual([]);
});
