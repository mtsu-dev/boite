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

test('a reply whose steps are folded away has its divider on the row that reads after it', () => {
  const row = (id: string, turnId: string, role = 'assistant') => ({ id, turnId, role }) as Message;
  const whole = [row('u', 't', 'user'), row('steps', 't'), row('steer', 't', 'user'), row('answer', 't'), row('u2', 'next', 'user')];
  const drawn = whole.filter(message => message.id !== 'steps');
  const unread = new UnreadMessages(() => drawn, () => true, undefined, () => whole);
  unread.replyId = 'steps';
  expect(unread.first).toBe('answer');
  // The last row seen folded when its turn ended: what follows it is still new.
  unread.replyId = undefined;
  unread.seenLast = 'steps';
  expect(unread.first).toBe('steer');
  expect(unread.count).toBe(3);
  // A turn that left nothing to read lends no row of another.
  unread.seenLast = null;
  unread.replyId = 'steps';
  drawn.splice(0, drawn.length, whole[0]!, whole[4]!);
  expect(new UnreadMessages(() => drawn, () => false, { firstUnreadMessageId: 'steps' } as never, () => whole).first).toBeUndefined();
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
