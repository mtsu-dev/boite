/*
 * Relations: two threads, one here and one on a contact's core, that the
 * Contacts bots put in touch. Each may write to the other for as long as the
 * relation lasts, whatever projects are opened; a relation carries letters,
 * never files, reads or commands. Either side ends it, and tells the other
 * with a sealed `contact.relation`, retried with the contact's other news.
 */
import type { AgentContact, ContactRelation, ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { invalidParams, refused } from '../errors.ts';
import { newId } from '../ids.ts';

const RELATIONS = 'contacts:relations';
/** Relations ended here the contact has not heard of yet, by its core id. */
const ENDED = 'contacts:relations-ended';
export const MAX_RELATIONS = 64;
type NewRelation = Omit<ContactRelation, 'id' | 'createdAt'> & { id?: string };

export class ContactRelations {
  readonly #core: Core;

  constructor(core: Core) {
    this.#core = core;
    // A thread archived or deleted ends its relations: nobody answers there any more.
    core.bus.onAny((name, payload) => {
      if (name === 'thread.updated' && (payload as ThreadSummary).archived === true) this.#threadGone((payload as ThreadSummary).id);
      else if (name === 'thread.removed') this.#threadGone((payload as { threadId: string }).threadId);
    });
  }

  list(): ContactRelation[] { return (this.#core.journal.getSetting(RELATIONS) as ContactRelation[] | undefined) ?? []; }
  find(id: unknown): ContactRelation | undefined { return typeof id === 'string' ? this.list().find(relation => relation.id === id) : undefined; }
  of(coreId: string): ContactRelation[] { return this.list().filter(relation => relation.coreId === coreId); }

  /** A live relation joins this thread here with that contact's thread (any of its threads when `remote` is not given). */
  joins(coreId: string, localThreadId: string, remoteThreadId?: string): boolean {
    return this.list().some(relation => relation.coreId === coreId && relation.local.threadId === localThreadId && (remoteThreadId === undefined || relation.remote.threadId === remoteThreadId));
  }

  /** The newest relation a request made, either side. */
  forRequest(coreId: string, requestId: string): ContactRelation | undefined {
    return this.list().find(relation => relation.coreId === coreId && relation.requestId === requestId);
  }

  #save(relations: ContactRelation[]): void {
    const key = (relation: ContactRelation): string => JSON.stringify([relation.id, relation.coreId, relation.local.threadId, relation.remote.threadId]);
    const before = this.list(), was = new Set(before.map(key)), now = new Set(relations.map(key));
    this.#core.journal.setSetting(RELATIONS, relations.sort((a, b) => b.createdAt - a.createdAt));
    this.#core.contacts.changed();
    // A relation of a member's thread, kept here as the group's Bots host: that member's copy of the contact names it.
    this.#core.contacts.members.relationsChanged([...before.filter(relation => !now.has(key(relation))), ...relations.filter(relation => !was.has(key(relation)))].map(relation => relation.local.threadId));
  }

  /** `id` comes from the side that accepted, so both sides name the relation the same way. */
  add(input: NewRelation): ContactRelation {
    return this.addMany([input])[0]!;
  }

  /** Check the incoming hand before replacing its waiting entry or publishing the contact. */
  checkRoom(inputs: NewRelation[]): void {
    if (!inputs.length) return;
    const staged = this.list();
    if (staged.length + inputs.length > MAX_RELATIONS) for (const input of inputs) this.#append(staged, input);
  }

  /** Stage a whole hand before saving. A full host must leave the member free to retry the same batch. */
  addMany(inputs: NewRelation[]): ContactRelation[] {
    const relations = this.list();
    const before = relations.length;
    const result = inputs.map(input => this.#append(relations, input));
    if (relations.length !== before) this.#save(relations);
    return result;
  }

  #append(relations: ContactRelation[], input: NewRelation): ContactRelation {
    const same = relations.find(relation => relation.coreId === input.coreId && relation.local.threadId === input.local.threadId && relation.remote.threadId === input.remote.threadId);
    if (same) return same;
    if (relations.filter(relation => relation.coreId === input.coreId).length >= MAX_RELATIONS) {
      throw refused(`at most ${MAX_RELATIONS} relations with ${input.contact}; cut one first with boite contacts cut`);
    }
    const relation: ContactRelation = {
      id: input.id ?? newId('crel_'), coreId: input.coreId, contact: input.contact,
      local: { threadId: input.local.threadId, title: input.local.title.slice(0, 200) }, remote: input.remote,
      requestId: input.requestId, createdAt: Date.now(),
    };
    relations.push(relation);
    return relation;
  }

  /**
   * Ends the relations `which` picks. `tell`: the contact hears it on the next
   * flush; false when the contact ended them itself or is gone. Letters that no
   * longer reach their thread are refused with `reason`.
   */
  end(which: (relation: ContactRelation) => boolean, reason: string, tell = true): ContactRelation[] {
    const relations = this.list();
    const ended = relations.filter(which);
    if (!ended.length) return [];
    this.#save(relations.filter(relation => !ended.includes(relation)));
    if (tell) {
      const queue = this.#ended();
      for (const relation of ended) queue[relation.coreId] = [...new Set([...(queue[relation.coreId] ?? []), relation.id])].slice(-MAX_RELATIONS);
      this.#core.journal.setSetting(ENDED, queue);
    }
    for (const coreId of new Set(ended.map(relation => relation.coreId))) {
      this.#core.coordination.rejectContactLetters(coreId, reason);
      if (tell) this.#core.contacts.flush(coreId);
    }
    return ended;
  }

  /** The contact ended one of its relations with this core. */
  endedByContact(coreId: string, payload: unknown): { ok: true } {
    const body = payload as { id?: unknown; ended?: unknown } | null;
    if (typeof body?.id !== 'string' || body.id.length > 100 || body.ended !== true) throw invalidParams('relation: expected { id, ended: true }');
    const name = this.#core.contacts.known(coreId)?.name ?? 'the contact';
    this.end(relation => relation.coreId === coreId && relation.id === body.id, `Relation ended by ${name}`, false);
    return { ok: true };
  }

  /** The contact made relation `id` for a request this owner had cancelled: it never starts here, and the contact hears it ended. */
  withdrawn(coreId: string, id: string): void {
    const queue = this.#ended();
    queue[coreId] = [...new Set([...(queue[coreId] ?? []), id])].slice(-MAX_RELATIONS);
    this.#core.journal.setSetting(ENDED, queue);
    this.#core.contacts.flush(coreId);
  }

  /**
   * What `boite threads contacts` shows a thread: beside each contact, the
   * threads of it this one is in relation with, at the address it writes to now.
   */
  destinations<T extends { name: string; coreId: string }>(threadId: string, contacts: T[]): (T & { relations?: { address: string; title: string }[] })[] {
    const mine = this.list().filter(relation => relation.local.threadId === threadId);
    return contacts.map(contact => {
      const relations = mine.filter(relation => relation.coreId === contact.coreId)
        .map(relation => ({ address: `${contact.name.replace(/\s+/g, '-')}/${relation.remote.threadId}`, title: relation.remote.title }));
      return relations.length ? { ...contact, relations } : contact;
    });
  }

  #ended(): Record<string, string[]> { return (this.#core.journal.getSetting(ENDED) as Record<string, string[]> | undefined) ?? {}; }
  /** What the contact must still hear: relation ids ended here. */
  untold(coreId: string): string[] { return this.#ended()[coreId] ?? []; }
  told(coreId: string, id: string): void {
    const queue = this.#ended();
    const left = (queue[coreId] ?? []).filter(entry => entry !== id);
    if (left.length) queue[coreId] = left; else delete queue[coreId];
    this.#core.journal.setSetting(ENDED, queue);
  }

  /** The owner renamed the contact: its relations take that name, the one the directory gives its threads' addresses (`coordination-directory.ts`). */
  renamed(coreId: string, name: string): void {
    const relations = this.list();
    if (relations.some(relation => relation.coreId === coreId && relation.contact !== name)) this.#save(relations.map(relation => relation.coreId === coreId ? { ...relation, contact: name } : relation));
  }

  /** The contact moved to another core of its owner's group (`group-link.ts`): its relations follow it, its threads under their new address. */
  rekey(from: string, to: string, name: string, address: (thread: AgentContact) => AgentContact): void {
    const relations = this.list();
    if (relations.some(relation => relation.coreId === from)) this.#save(relations.map(relation => relation.coreId !== from ? relation : { ...relation, coreId: to, contact: name, remote: address(relation.remote) }));
    const queue = this.#ended();
    if (!(from in queue)) return;
    queue[to] = [...(queue[to] ?? []), ...queue[from]!];
    delete queue[from];
    this.#core.journal.setSetting(ENDED, queue);
  }

  /** The contact moved to the group's Bots host, which keeps its relations now (`group-link.ts`): they leave this core without a word to it. */
  handOver(coreId: string): void {
    const relations = this.list();
    if (relations.some(relation => relation.coreId === coreId)) this.#save(relations.filter(relation => relation.coreId !== coreId));
  }

  /** The contact is removed: its relations end without telling it, and nothing waits to be told. */
  forget(coreId: string): void {
    const queue = this.#ended();
    if (coreId in queue) { delete queue[coreId]; this.#core.journal.setSetting(ENDED, queue); }
    this.end(relation => relation.coreId === coreId, 'Contact removed', false);
  }

  #threadGone(threadId: string): void {
    if (!this.list().some(relation => relation.local.threadId === threadId)) return;
    this.end(relation => relation.local.threadId === threadId, 'The thread in relation was archived');
  }
}
