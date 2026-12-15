/** Local owner mail follows the lifetime of a single contact, including when two cores link again. */
import { CONTACT_UNREAD_LIMIT, RpcErrorCode, type Contact, type ContactMessage } from '@boite/contracts';
import { RpcFailure } from '../client';
import type { FakeContext } from './context';

const histories = new WeakMap<Contact, ContactMessage[]>();

export function checkMessageId(id: unknown): void {
  if (typeof id !== 'string' || !/^[a-zA-Z0-9_-]{1,128}$/.test(id)) {
    throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'requestId: expected 1 to 128 letters, digits, _ or -' });
  }
}

export function checkMessageCursor(seq: number): void {
  if (!Number.isSafeInteger(seq) || seq <= 0) {
    throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'seq: expected a positive message number' });
  }
}

export function inbox(contact: Contact): ContactMessage[] {
  let rows = histories.get(contact);
  if (!rows) histories.set(contact, rows = []);
  return rows;
}

export function appendMessage(ctx: FakeContext, contact: Contact, data: Omit<ContactMessage, 'seq'>): ContactMessage {
  const rows = inbox(contact);
  const message = { ...data, seq: rows.length + 1 };
  rows.push(message);
  contact.latest = { text: message.text.slice(0, 100), at: message.at, unread: (contact.latest?.unread ?? 0) + Number(message.direction === 'in') };
  ctx.emit('contacts.updated', {});
  return message;
}

/** A receipt requires an actual copy in the recipient's history. */
export function deliverMessages(ctx: FakeContext, contact: Contact, remote: FakeContext, peer: Contact): void {
  const pending = histories.get(contact)?.filter(row => row.direction === 'out' && row.status === 'pending');
  if (!pending?.length) return;
  for (const row of pending) {
    const copy = inbox(peer).find(message => message.direction === 'in' && message.id === row.id);
    if (!copy && (peer.latest?.unread ?? 0) >= CONTACT_UNREAD_LIMIT) {
      row.inboxFull = true;
      break;
    }
    delete row.inboxFull;
    if (!copy) appendMessage(remote, peer, { ...row, direction: 'in', status: 'delivered', at: remote.now() });
    row.status = copy && copy.text !== row.text ? 'rejected' : 'delivered';
  }
  ctx.emit('contacts.updated', {});
}
