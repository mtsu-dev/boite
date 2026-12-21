import { expect, test } from 'vitest';
import type { ContactMessage } from '@boite/contracts';
import { PENDING_PER_READ, keepChat, keepScroll, keptChat, pruneChats, readAfter, type HistoryRead } from './contact-chat-cache';

const message = (seq: number, status: ContactMessage['status'] = 'delivered', direction: ContactMessage['direction'] = 'out'): ContactMessage =>
  ({ seq, id: `m-${seq}`, direction, text: `Note ${seq}`, at: 1, status });
const unsettled = (row: ContactMessage) => row.direction === 'out' && (row.status === 'pending' || row.status === 'sending');

test('a delta read appends the new messages in order and refreshes the statuses it asked for', async () => {
  const rows = [message(1, 'pending'), message(2, 'sending', 'out'), message(3, 'delivered', 'in')];
  rows[1]!.inboxFull = true;
  const cursors: { after: number; pending: number[] }[] = [];
  const result = await readAfter(rows, unsettled, async cursor => {
    cursors.push(cursor);
    return { messages: [message(5, 'delivered', 'in'), message(4)], more: false, updates: [{ seq: 1, status: 'delivered' }, { seq: 2, status: 'pending', inboxFull: true }] };
  });
  expect(cursors).toEqual([{ after: 3, pending: [1, 2] }]);
  expect(result).toEqual({ rows: [
    { ...message(1), inboxFull: undefined }, { ...message(2, 'pending'), inboxFull: true }, message(3, 'delivered', 'in'), message(4), message(5, 'delivered', 'in'),
  ] });
  expect(rows[0]!.status, 'the rows read before stay as they were').toBe('pending');
});

test('an empty history asks after 0', async () => {
  const cursors: unknown[] = [];
  const result = await readAfter<ContactMessage>([], unsettled, async cursor => { cursors.push(cursor); return { messages: [message(1)], more: false, updates: [] }; });
  expect(cursors).toEqual([{ after: 0, pending: [] }]);
  expect(result).toEqual({ rows: [message(1)] });
});

test('an older core that ignores the cursor hands back its latest page', async () => {
  const latest: HistoryRead<ContactMessage> = { messages: [message(7)], more: true };
  expect(await readAfter([message(1)], unsettled, async () => latest)).toEqual({ latest });
});

test('pending rows go to the core in batches it accepts', async () => {
  const rows = Array.from({ length: PENDING_PER_READ * 2 + 1 }, (_, index) => message(index + 1, 'pending'));
  const cursors: { after: number; pending: number[] }[] = [];
  const result = await readAfter(rows, unsettled, async cursor => {
    cursors.push(cursor);
    return { messages: [], more: false, updates: cursor.pending.map(seq => ({ seq, status: 'delivered' as const })) };
  });
  expect(cursors.map(({ after, pending }) => [after, pending.length, pending[0]])).toEqual([[rows.length, PENDING_PER_READ, 1], [rows.length, PENDING_PER_READ, PENDING_PER_READ + 1], [rows.length, 1, rows.length]]);
  expect('rows' in result && result.rows.every(row => row.status === 'delivered')).toBe(true);
});

test('a kept chat belongs to one store and to the contact as added then; removal forgets it', () => {
  const store = {};
  const other = {};
  const peer = { coreId: 'core-a', addedAt: 10 };
  keepScroll(store, peer, 50, false);
  expect(keptChat(store, peer), 'scrolling alone never creates a chat').toBeUndefined();
  keepChat(store, peer, [message(1)], true);
  keepScroll(store, peer, 50, false);
  keepChat(store, peer, [message(1), message(2)], true);
  expect(keptChat(store, peer)).toMatchObject({ rows: [message(1), message(2)], more: true, top: 50, bottom: false });
  expect(keptChat(other, peer)).toBeUndefined();
  expect(keptChat(store, { coreId: 'core-a', addedAt: 11 }), 'added again').toBeUndefined();
  expect(keptChat(store, peer), 'a mismatch drops the old one').toBeUndefined();
  keepChat(store, peer, [message(1)], false);
  keepChat(store, { coreId: 'core-b', addedAt: 1 }, [message(1)], false);
  pruneChats(store, [{ coreId: 'core-b', addedAt: 1 }]);
  expect(keptChat(store, peer)).toBeUndefined();
  expect(keptChat(store, { coreId: 'core-b', addedAt: 1 })).toBeDefined();
});
