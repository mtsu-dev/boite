/** Private mail between contact owners. No thread, agent wake, model or project grant. */
import { CONTACT_UNREAD_LIMIT } from '@boite/contracts';
import type { AgentLetter, Contact, ContactMessage, CoordinationPeer, RpcParams } from '@boite/contracts';
import type { Core } from '../core.ts';
import { PeerRefusal } from '../coordination-wire.ts';
import { text } from '../coordination-letter.ts';
import { invalidParams, refused } from '../errors.ts';
import { assertContacts, contactsOffWord } from './switch.ts';

const PAGE = 40;
const FIELDS = 'seq, id, direction, text, at, status';

function checkId(value: unknown): string {
  if (typeof value !== 'string' || !/^[a-zA-Z0-9_-]{1,128}$/.test(value)) throw invalidParams('requestId: expected 1 to 128 letters, digits, _ or -');
  return value;
}

function cursor(value: number): number {
  if (!Number.isSafeInteger(value) || value <= 0) throw invalidParams('seq: expected a positive message number');
  return value;
}

export class ContactMessages {
  readonly #core: Core;
  #ready = false;
  /** After an inbox-full receipt, repeated flushes must not immediately resend the same text. */
  readonly #busy = new Map<string, { seq: number; delay: number; until: number }>();
  readonly #moves = new Map<string, { id: string; addedAt: number; until: number }>();
  readonly #sent = new Map<string, { host: string; inbox: string; addedAt: number; after: number }>();

  constructor(core: Core) { this.#core = core; }

  get #db() {
    const db = this.#core.journal.db;
    if (!this.#ready) {
      db.exec(`CREATE TABLE IF NOT EXISTS contact_messages (
        seq INTEGER PRIMARY KEY AUTOINCREMENT, peer TEXT NOT NULL, id TEXT NOT NULL,
        direction TEXT NOT NULL, text TEXT NOT NULL, at INTEGER NOT NULL,
        status TEXT NOT NULL, unread INTEGER NOT NULL, UNIQUE(peer,direction,id)
      );
      CREATE INDEX IF NOT EXISTS contact_history ON contact_messages(peer,seq);
      CREATE INDEX IF NOT EXISTS contact_unread ON contact_messages(peer) WHERE unread=1;
      CREATE INDEX IF NOT EXISTS contact_pending ON contact_messages(peer,seq) WHERE status IN ('pending','sending');
      CREATE TABLE IF NOT EXISTS contact_handoffs (seq INTEGER PRIMARY KEY);`);
      this.#ready = true;
    }
    return db;
  }

  #contact(coreId: string) {
    const contact = this.#core.contacts.find(coreId);
    if (!contact) throw invalidParams('coreId: expected a linked contact on this machine');
    return contact;
  }

  preview(coreId: string): Contact['latest'] {
    const last = this.#db.query('SELECT substr(text,1,100) AS text, at FROM contact_messages WHERE peer=? ORDER BY seq DESC LIMIT 1').get(coreId) as { text: string; at: number } | null;
    if (!last) return;
    return { ...last, unread: this.#unread(coreId) };
  }

  #unread(coreId: string): number {
    const { unread } = this.#db.query('SELECT count(*) AS unread FROM contact_messages WHERE peer=? AND unread=1').get(coreId) as { unread: number };
    return unread;
  }

  /** Filter before paging so letters to unrelated threads never displace this conversation. */
  topicHistory({ threadId, coreId, remoteThreadId, before }: RpcParams<'contacts.topicHistory'>) {
    if (!this.#core.contacts.reach.byRelation(threadId, coreId, remoteThreadId)) {
      throw refused('threadId: expected an open contact conversation');
    }
    const rows = this.#core.journal.db.query(`SELECT rowid AS seq, data FROM coordination_letters
      WHERE thread_id=? AND rowid<? AND (
        (direction='in' AND json_extract(data,'$.from.coreId')=? AND json_extract(data,'$.from.threadId')=?) OR
        (direction='out' AND json_extract(data,'$.to.coreId')=? AND json_extract(data,'$.to.threadId')=?))
      ORDER BY rowid DESC LIMIT ?`).all(threadId, before === undefined ? Number.MAX_SAFE_INTEGER : cursor(before),
        coreId, remoteThreadId, coreId, remoteThreadId, PAGE + 1) as { seq: number; data: string }[];
    const messages = rows.slice(0, PAGE).reverse().map(({ seq, data }) => ({ seq, letter: JSON.parse(data) as AgentLetter }));
    return { messages, more: rows.length > PAGE };
  }

  history({ coreId, before }: RpcParams<'contacts.history'>) {
    this.#contact(coreId);
    const messages = this.#db.query(`SELECT ${FIELDS} FROM contact_messages WHERE peer=? AND seq<? ORDER BY seq DESC LIMIT ?`)
      .all(coreId, before === undefined ? Number.MAX_SAFE_INTEGER : cursor(before), PAGE + 1) as ContactMessage[];
    const busy = this.#busy.get(coreId);
    if (busy) for (const row of messages) {
      if (row.seq === busy.seq && (row.status === 'pending' || row.status === 'sending')) row.inboxFull = true;
    }
    return { more: messages.length > PAGE, messages: messages.slice(0, PAGE).reverse() };
  }

  read({ coreId, through }: RpcParams<'contacts.read'>) {
    this.#contact(coreId);
    if (this.#db.query('UPDATE contact_messages SET unread=0 WHERE peer=? AND unread=1 AND seq<=?').run(coreId, cursor(through)).changes) this.#core.contacts.changed();
    return { ok: true as const };
  }

  #append(coreId: string, direction: ContactMessage['direction'], id: string, body: string): ContactMessage {
    const incoming = direction === 'in';
    const result = this.#db.query(`INSERT INTO contact_messages(peer,direction,id,text,at,status,unread)
      VALUES(?,?,?,?,?,?,?) ON CONFLICT(peer,direction,id) DO NOTHING`)
      .run(coreId, direction, id, body, Date.now(), incoming ? 'delivered' : 'pending', incoming ? 1 : 0);
    const message = this.#db.query(`SELECT ${FIELDS} FROM contact_messages WHERE peer=? AND direction=? AND id=?`).get(coreId, direction, id) as ContactMessage;
    if (message.text !== body) throw invalidParams('requestId: already used for a different message');
    if (result.changes) this.#core.contacts.changed();
    return message;
  }

  send({ coreId, requestId, text: body }: RpcParams<'contacts.message'>) {
    assertContacts(this.#core);
    if (this.#contact(coreId).capabilities?.directMessages !== 1) throw refused('coreId: expected a contact with directMessages version 1');
    const message = this.#append(coreId, 'out', checkId(requestId), text(body, 'text', 4000));
    this.#core.contacts.flush(coreId);
    return message;
  }

  receive(coreId: string, payload: unknown) {
    assertContacts(this.#core);
    this.#contact(coreId);
    const message = payload as { id?: unknown; text?: unknown } | null;
    const id = checkId(message?.id);
    const body = text(message?.text, 'text', 4000);
    // A replay after a lost receipt must succeed even if that message filled the inbox.
    if (this.#unread(coreId) >= CONTACT_UNREAD_LIMIT &&
        !this.#db.query("SELECT 1 FROM contact_messages WHERE peer=? AND direction='in' AND id=?").get(coreId, id)) {
      return { busy: true };
    }
    this.#append(coreId, 'in', id, body);
    return { id };
  }

  cancel({ coreId, requestId }: RpcParams<'contacts.cancelMessage'>) {
    this.#contact(coreId);
    // Once sent the peer may have stored it even if we lost its receipt.
    const cancelled = !!this.#db.query("UPDATE contact_messages SET status='cancelled' WHERE peer=? AND direction='out' AND id=? AND status='pending'").run(coreId, checkId(requestId)).changes;
    if (cancelled) this.#core.contacts.changed();
    return { cancelled };
  }

  /** Serialized by ContactStore.flush. A transport failure leaves the same id for the next link. */
  async flush(coreId: string, peer: () => CoordinationPeer, now = Date.now) {
    const store = this.#core.contacts;
    while (!store.isClosed) {
      const contact = store.find(coreId);
      if (contact?.capabilities?.directMessages !== 1 || store.linkOf(coreId) !== 'connected') return;
      const row = this.#db.query("SELECT seq,id,text,status FROM contact_messages WHERE peer=? AND status IN ('pending','sending') ORDER BY seq LIMIT 1").get(coreId) as ContactMessage | null;
      if (!row) { this.#busy.delete(coreId); return; }
      const busy = this.#busy.get(coreId);
      if (busy?.seq === row.seq && now() < busy.until) return;
      if (row.status === 'pending') {
        this.#db.query("UPDATE contact_messages SET status='sending' WHERE seq=?").run(row.seq);
        store.changed();
      }
      let status = 'delivered';
      try {
        const receipt = await this.#core.coordination.request(peer(), 'contact.message', { id: row.id, text: row.text }) as { id?: string; busy?: boolean } | null;
        // Only a definite "not stored" allows cancellation again. Retry in order on the next flush.
        if (receipt?.busy === true) status = 'pending';
        else if (receipt?.id !== row.id) return;
      } catch (error) {
        if (!(error instanceof PeerRefusal) || contactsOffWord(error.message)) return;
        status = 'rejected';
      }
      if (store.isClosed) return;
      // A busy receipt only covers this link. A second sender may already hold the same message.
      const copied = status === 'pending' && this.#db.query('SELECT 1 FROM contact_handoffs WHERE seq=?').get(row.seq);
      if (!this.#db.query('UPDATE contact_messages SET status=? WHERE seq=?').run(copied ? 'sending' : status, row.seq).changes) return;
      if (status === 'pending') {
        const delay = busy?.seq === row.seq ? Math.min(300_000, busy.delay * 2) : 30_000;
        this.#busy.set(coreId, { seq: row.seq, delay, until: now() + delay });
      } else this.#busy.delete(coreId);
      store.changed();
      if (status === 'pending') return;
    }
  }

  /** The other owner moved to a different machine in the same group. */
  rekey(from: string, to: string) {
    if (from === to) return;
    this.#db.transaction(() => {
      this.#db.query('UPDATE OR IGNORE contact_messages SET peer=? WHERE peer=?').run(to, from);
      this.forget(from);
    })();
  }

  /** Five worst-case JSON strings (4000 control characters each) fit in one sealed request. */
  batch(coreId: string, after: number) {
    const rows = this.#db.query(`SELECT ${FIELDS},unread FROM contact_messages WHERE peer=? AND seq>? ORDER BY seq LIMIT 5`)
      .all(coreId, after) as (ContactMessage & { unread: number })[];
    // Handing off a pending row starts delivery. Cancellation can no longer promise it stayed here.
    const sending = rows.filter(row => row.status === 'pending' || row.status === 'sending');
    if (sending.length) this.#db.transaction(() => {
      for (const row of sending) {
        this.#db.query('INSERT OR IGNORE INTO contact_handoffs(seq) VALUES(?)').run(row.seq);
        if (row.status !== 'pending') continue;
        this.#db.query("UPDATE contact_messages SET status='sending' WHERE seq=?").run(row.seq);
        row.status = 'sending';
      }
    })();
    return rows;
  }

  /** Keep the source until the destination acknowledged every batch, including new arrivals during the move. */
  async transfer(contact: Pick<Contact, 'coreId' | 'addedAt'>, host: CoordinationPeer, inbox: string | undefined, release?: () => void): Promise<void> {
    const sent = this.#sent.get(contact.coreId);
    let after = sent && sent.host === host.coreId && sent.inbox === inbox && sent.addedAt === contact.addedAt ? sent.after : 0;
    while (!this.#core.contacts.isClosed && this.#core.contacts.find(contact.coreId)?.addedAt === contact.addedAt && this.#core.group.roleOf('botsHome') === host.coreId) {
      const messages = this.batch(contact.coreId, after);
      if (!messages.length) {
        release?.();
        return;
      }
      const ack = await this.#core.coordination.request(host, 'contact.hand', { action: 'messages', contact: contact.coreId, inbox, messages }) as { ok?: unknown } | null;
      if (ack?.ok !== true) throw refused('contact.hand: waiting for the host to store private messages');
      after = messages.at(-1)!.seq;
      if (inbox) this.#sent.set(contact.coreId, { host: host.coreId, inbox, addedAt: contact.addedAt, after });
    }
    throw refused('contact.hand: the group or contact changed during the transfer');
  }

  beginMove(from: string, coreId: string, addedAt: number) {
    for (const [key, move] of this.#moves) if (move.until < Date.now()) this.#moves.delete(key);
    const key = `${from}/${coreId}`;
    const previous = this.#moves.get(key);
    // Reoffers can resume only while this host still holds the same inbox.
    const id = previous?.addedAt === addedAt ? previous.id : crypto.randomUUID();
    this.#moves.set(key, { id, addedAt, until: Date.now() + 300_000 });
    return id;
  }

  /** Only accepted on a sealed group handover to this machine, never over a contact link. */
  adopt(from: string, coreId: string, id: unknown, raw: unknown) {
    const move = this.#moves.get(`${from}/${coreId}`);
    if (!move || move.id !== id || move.until < Date.now() || this.#contact(coreId).addedAt !== move.addedAt) {
      throw refused('hand.messages: expected a current handover from this member');
    }
    move.until = Date.now() + 300_000;
    if (!Array.isArray(raw) || !raw.length || raw.length > 5) throw invalidParams('hand.messages: expected 1 to 5 messages');
    const insert = this.#db.query(`INSERT INTO contact_messages(peer,direction,id,text,at,status,unread)
      VALUES(?,?,?,?,?,?,?) ON CONFLICT(peer,direction,id) DO NOTHING`);
    this.#db.transaction(() => {
      for (const row of raw) {
        if (!row || !Number.isSafeInteger(row.at) || !['in','out'].includes(row.direction)
          || !['pending','sending','cancelled','delivered','rejected'].includes(row.status)
          || (row.direction === 'in' && row.status !== 'delivered')) throw invalidParams('hand.messages: expected owner messages with direction, time and status');
        insert.run(coreId, row.direction, checkId(row.id), text(row.text, 'text', 4000), row.at, row.status, Number(row.direction === 'in' && row.unread === 1));
      }
    })();
    this.#core.contacts.changed();
    this.#core.contacts.flush(coreId);
    return { ok: true };
  }

  forget(coreId: string) {
    this.#sent.delete(coreId);
    this.#busy.delete(coreId);
    for (const key of this.#moves.keys()) if (key.endsWith(`/${coreId}`)) this.#moves.delete(key);
    this.#db.query('DELETE FROM contact_handoffs WHERE seq IN (SELECT seq FROM contact_messages WHERE peer=?)').run(coreId);
    this.#db.query('DELETE FROM contact_messages WHERE peer=?').run(coreId);
  }
}
