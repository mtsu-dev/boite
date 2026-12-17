import { expect, test, vi } from 'vitest';
import { flushSync } from 'svelte';
import type { Message } from '@boite/contracts';
import { UnreadMessages } from './latest.svelte';

test('only the visible start of a batch is read and later arrivals keep the first unread reply', () => {
  const messages = $state(['previous', 'visible', 'below'].map(id => ({ id } as Message)));
  const unread = new UnreadMessages(() => messages, () => true);
  unread.seenLast = 'previous';
  unread.seeArrivals('previous', id => id === 'visible');
  expect(unread.first).toBe('below');
  expect(unread.count).toBe(1);

  messages.push({ id: 'later' } as Message);
  unread.seeArrivals('below', () => true);
  expect(unread.first).toBe('below');
  expect(unread.count).toBe(2);
});

test.each([true, false])('an unread jump waits for its row and succeeds only once (newer page: %s)', async cut => {
  const box = document.createElement('div');
  let ready = $state(false);
  const jump = vi.fn(() => ready);
  const dispose = $effect.root(() => {
    const unread = new UnreadMessages(() => [{ id: 'first' } as Message], () => false);
    unread.replyId = 'first';
    unread.reveal(() => box, () => cut, () => undefined, jump);
  });
  try {
    flushSync();
    await vi.waitFor(() => expect(jump).toHaveBeenCalledWith('first'));
    ready = true;
    flushSync();
    expect(jump).toHaveLastReturnedWith(true);
    ready = false;
    flushSync();
    expect(jump).toHaveBeenCalledTimes(2);
  } finally { dispose(); }
});
