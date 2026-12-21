import { CONTACT_PENDING_BATCH } from '@boite/contracts';

/**
 * The direct chat with a contact, kept in memory while the app runs so that
 * reopening it shows the rows read last time at once, where the reader left
 * them. One entry per store (the machine whose core holds the history) and
 * contact, valid only for the contact added at `addedAt`: a contact removed
 * then added again starts empty.
 */
export interface KeptChat<T> {
  rows: T[];
  /** Older pages remain on the core. */
  more: boolean;
  /** The history's scroll offset, and whether it sat at the newest message. */
  top: number;
  bottom: boolean;
}
type Peer = { coreId: string; addedAt: number };
type Entry = KeptChat<unknown> & { addedAt: number };

const chats = new WeakMap<object, Map<string, Entry>>();

export function keptChat<T>(store: object, peer: Peer): KeptChat<T> | undefined {
  const entry = chats.get(store)?.get(peer.coreId);
  if (!entry) return undefined;
  if (entry.addedAt === peer.addedAt) return entry as KeptChat<T>;
  chats.get(store)!.delete(peer.coreId);
  return undefined;
}

/** Keeps what the last read returned, with the scroll position read so far. */
export function keepChat<T>(store: object, peer: Peer, rows: T[], more: boolean): void {
  const kept = chats.get(store) ?? new Map<string, Entry>();
  chats.set(store, kept);
  const previous = keptChat<T>(store, peer);
  kept.set(peer.coreId, { addedAt: peer.addedAt, rows, more, top: previous?.top ?? 0, bottom: previous?.bottom ?? true });
}

/** Records the scroll position of a chat already kept; never creates one. */
export function keepScroll(store: object, peer: Peer, top: number, bottom: boolean): void {
  const entry = chats.get(store)?.get(peer.coreId);
  if (entry?.addedAt === peer.addedAt) Object.assign(entry, { top, bottom });
}

/** Drops the chats of contacts this store no longer lists, or lists as added again. */
export function pruneChats(store: object, contacts: readonly Peer[]): void {
  const kept = chats.get(store);
  if (!kept) return;
  const added = new Map(contacts.map(contact => [contact.coreId, contact.addedAt]));
  for (const [coreId, entry] of kept) if (added.get(coreId) !== entry.addedAt) kept.delete(coreId);
}

/** What a delta read needs from a row. */
export interface SyncedRow { seq: number; direction: 'in' | 'out'; status: string; inboxFull?: true }
export interface HistoryRead<T extends SyncedRow> {
  messages: T[];
  more: boolean;
  /** Absent from an older core, which ignored the cursor and answered its latest page. */
  updates?: { seq: number; status: T['status']; inboxFull?: true }[];
}
/** The core reads at most this many pending rows per call. */
export const PENDING_PER_READ = CONTACT_PENDING_BATCH;

/**
 * Reads only what changed since `rows`, the core's history as of an earlier
 * read: the messages after the newest one, and the status of each row
 * `unsettled` still names. Two answers:
 * - `rows`: the same rows, statuses refreshed, followed by the new messages;
 * - `latest`: an older core ignored the cursor and answered its latest page;
 */
export async function readAfter<T extends SyncedRow>(
  rows: readonly T[],
  unsettled: (row: T) => boolean,
  read: (cursor: { after: number; pending: number[] }) => Promise<HistoryRead<T>>,
): Promise<{ rows: T[] } | { latest: HistoryRead<T> }> {
  let after = rows.at(-1)?.seq ?? 0;
  const pending = rows.filter(unsettled).map(row => row.seq);
  const added = new Map<number, T>();
  const updates = new Map<number, NonNullable<HistoryRead<T>['updates']>[number]>();
  let more = true;
  for (let start = 0; more || start < pending.length; start += PENDING_PER_READ) {
    const page = await read({ after, pending: pending.slice(start, start + PENDING_PER_READ) });
    if (!page.updates) return { latest: page };
    const previous = after;
    for (const message of page.messages) {
      if (message.seq > previous) added.set(message.seq, message);
      after = Math.max(after, message.seq);
    }
    more = page.more && after > previous;
    for (const update of page.updates) updates.set(update.seq, update);
  }
  const merged = rows.map(row => {
    const update = updates.get(row.seq);
    return update ? { ...row, status: update.status, inboxFull: update.inboxFull } : row;
  });
  return { rows: [...merged, ...[...added.values()].sort((a, b) => a.seq - b.seq)] };
}
