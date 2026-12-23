/**
 * A group member may carry its own contact traffic for another member's
 * conversation. The external contact sees a virtual mailbox on its known
 * core; the initiating conversation keeps the actual letters and delivery.
 * Mailboxes never own a provider, a token, or a real conversation.
 */
import { createHash, randomUUID } from 'node:crypto';
import { RpcErrorCode } from '@boite/contracts';
import type { AgentContact, AgentLetter, ContactRequest, CoordinationPeer, RpcParams, RpcResult } from '@boite/contracts';
import type { Core } from '../core.ts';
import { checkRemoteContact, remoteTranscript, checkMatchExtras, PARTIAL, partialList, partialName } from '../coordination-lookup.ts';
import { address, LETTER_TTL_MS, RESIDENT_LETTER_TTL_MS, same, text } from '../coordination-letter.ts';
import { PeerRefusal, type Operation } from '../coordination-wire.ts';
import { refused, unavailable, messageOf, RpcFailure } from '../errors.ts';
import { assertSearchActive, waitForSearch } from '../journal-reads.ts';
import { REPLY_WINDOW_MS } from './reach.ts';
import { checkNormalizedRemote } from './git-remote.ts';
import { contactFace } from './face.ts';
import { contactsOff, contactsOffWord } from './switch.ts';

type ContactSummary = RpcResult<'collaboration.contacts'>[number];
interface SourceRoute { threadId: string; coreId: string; via: string; name: string; stamp: string; admission: number }
interface Mailbox { id: string; source: AgentContact; coreId: string; name: string; contactAt: number; stamp: string; sentAt: number; notified?: boolean }
interface StoredLetter { mailbox: string; direction: string; wire: AgentLetter; canonical: AgentLetter; fingerprint: string; route?: SourceRoute }
interface Row { mailbox: string; direction: string; data: string }
const SOURCES = 'contacts:source-routes';
const MAILBOXES = 'contacts:mailboxes';
const PREFIX = 'cmb_';

/** How long a listing waits on a member that was silent at the last one. */
const SILENT_MEMBER_MS = 1_000;

export class ContactMailboxes {
  /** The members that did not answer the last listing of contacts. */
  readonly #silent = new Set<string>();
  #initialized = false;
  #closed = false;
  readonly #pending = new Set<Promise<unknown>>();
  readonly #busy = new Set<string>();
  #attempt = 0;
  readonly #off: () => void;
  #prunedAt = 0;

  readonly #core: Core;
  readonly #onWork: (() => void) | undefined;
  constructor(core: Core, onWork?: () => void) {
    this.#core = core;
    this.#onWork = onWork;
    this.#off = core.bus.onAny(name => {
      if (name === 'contacts.updated' || name === 'group.updated') {
        this.#onWork?.();
        this.#soon();
      }
    });
  }

  #soon(): void { queueMicrotask(() => this.#core.journal.unattended.once('contact mailboxes', () => this.tick())); }

  #isAdmitted(box: Mailbox): boolean {
    try { this.#admitted(box); return true; } catch { return false; }
  }

  hasWork(): boolean {
    if (this.#busy.size > 0) return true;
    if (this.#sources().some(route => !this.route(route.threadId, route.coreId))) return true;
    const boxes = this.#mailboxes();
    if (boxes.some(box => !box.notified && !this.#isAdmitted(box))) return true;
    if (!boxes.length || contactsOff(this.#core) || !this.#initialized) return false;
    return this.#core.journal.db.query('SELECT 1 FROM temp.contact_route_attempts LIMIT 1').get() !== null;
  }

  #self(): string { return this.#core.coordination.card().coreId; }
  #sources(): SourceRoute[] { return this.#core.journal.getSetting(SOURCES) as SourceRoute[] ?? []; }
  #mailboxes(): Mailbox[] { return this.#core.journal.getSetting(MAILBOXES) as Mailbox[] ?? []; }
  /** The contact moved to another core of its owner's group (`group-link.ts`): routes and mailboxes here name the new one. */
  rekey(from: string, to: string, name: string): void {
    if (this.#sources().some(entry => entry.coreId === from)) this.#core.journal.setSetting(SOURCES, this.#sources().map(entry => entry.coreId === from ? { ...entry, coreId: to, name } : entry));
    if (this.#mailboxes().some(entry => entry.coreId === from)) this.#core.journal.setSetting(MAILBOXES, this.#mailboxes().map(entry => entry.coreId === from ? { ...entry, coreId: to, name } : entry));
  }
  #member(coreId: string): CoordinationPeer {
    const peer = this.#core.group.peers().find(entry => entry.coreId === coreId);
    if (!peer) throw refused('route: expected a current member of this owner\'s group');
    return peer;
  }
  #stamp(coreId: string): string {
    this.#member(coreId);
    const group = this.#core.group.view('owner')!;
    return JSON.stringify([group.id, group.cores.find(entry => entry.coreId === group.self)?.epoch, group.cores.find(entry => entry.coreId === coreId)?.epoch]);
  }
  #source(threadId: string, sending = false): AgentContact {
    this.#core.coordination.checkLookupAccess(threadId, true);
    const from = this.#core.coordination.describe(threadId);
    const config = this.#core.coordination.config(threadId);
    if (sending && config.paused) throw refused('coordination paused by the owner');
    return from;
  }
  #contact(coreId: string): CoordinationPeer {
    const peer = this.#core.contacts.peers().find(entry => entry.coreId === coreId);
    if (!peer) throw refused('route.contact: expected a contact of this gateway');
    return peer;
  }
  #remember(threadId: string, via: string, contact: ContactSummary, admission: number): SourceRoute {
    const routes = this.#sources();
    const route: SourceRoute = { threadId, coreId: contact.coreId, via, name: contact.name, stamp: this.#stamp(via), admission };
    this.#core.journal.setSetting(SOURCES, [...routes.filter(entry => entry.threadId !== threadId || entry.coreId !== contact.coreId), route]);
    return route;
  }
  route(threadId: string, coreId: string): SourceRoute | undefined {
    const found = this.#sources().find(entry => entry.threadId === threadId && entry.coreId === coreId);
    if (!found) return undefined;
    try { return found.stamp === this.#stamp(found.via) ? found : undefined; } catch { return undefined; }
  }
  async contacts(threadId: string): Promise<RpcResult<'collaboration.contacts'>> { return (await this.#discover(threadId)).contacts; }
  /** This thread's contacts, direct and through each group member, and the members that could not say which they carry. */
  async #discover(threadId: string): Promise<{ contacts: RpcResult<'collaboration.contacts'>; unavailable: string[] }> {
    const local = this.#core.contacts.forThread(threadId);
    const config = this.#core.coordination.config(threadId);
    if (config.mode === 'off' || !config.remote || contactsOff(this.#core)) return { contacts: [], unavailable: [] };
    const from = this.#source(threadId);
    const replies = await Promise.all(this.#core.group.peers().sort((a, b) => a.coreId.localeCompare(b.coreId)).map(async peer => {
      try {
        const stamp = this.#stamp(peer.coreId);
        const asked = this.#core.coordination.request(peer, 'contact.route', { action: 'contacts', from }) as Promise<(ContactSummary & { admission: number })[]>;
        // A member that stayed silent at the last listing (a PC that is off) is given a short wait: every listing
        // waited the whole request's time on it, five seconds, before an agent saw any contact.
        // Its answer, even one that comes after the short wait, gives it the whole wait back at the next listing.
        asked.then(() => { this.#silent.delete(peer.coreId); }, () => undefined);
        let timer: ReturnType<typeof setTimeout> | undefined;
        const contacts = await (this.#silent.has(peer.coreId)
          ? Promise.race([asked, new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new Error('silent')), SILENT_MEMBER_MS); })]).finally(() => clearTimeout(timer))
          : asked);
        this.#silent.delete(peer.coreId);
        if (!Array.isArray(contacts) || contacts.length > 32) throw refused('route.contacts: expected at most 32 contacts');
        if (this.#stamp(peer.coreId) !== stamp) throw refused('route: group admission changed during discovery');
        return contacts.map(contact => {
          if (!Number.isSafeInteger(contact.admission) || !['connected', 'connecting', 'offline'].includes(contact.link)) throw refused('route.contact: expected its admission and link state');
          return { via: peer.coreId, admission: contact.admission, contact: { coreId: text(contact.coreId, 'route.contact.coreId', 100), name: text(contact.name, 'route.contact.name', 200), projects: Array.isArray(contact.projects) ? contact.projects.filter(name => typeof name === 'string').slice(0, 256) : [], link: contact.link } };
        });
      } catch (error) {
        // Its signed refusal is an answer: only silence shortens the next wait.
        if (!(error instanceof PeerRefusal) && !(error instanceof RpcFailure && error.code === RpcErrorCode.Refused)) this.#silent.add(peer.coreId);
        return peer.name;
      }
    }));
    // Switched off while the members answered: nothing is remembered or listed.
    if (contactsOff(this.#core)) return { contacts: [], unavailable: [] };
    this.#source(threadId);
    const result = [...local];
    const offered = replies.flatMap(reply => typeof reply === 'string' ? [] : reply);
    for (const { via, contact, admission } of offered) {
      // A contact that opened this core's projects through that member is listed already, and still asked through a mailbox.
      const relayed = this.#core.coordination.trusted().find(peer => peer.coreId === contact.coreId);
      if (contact.coreId === this.#self() || (relayed && !this.#core.contacts.isRelayPeer(relayed))) continue;
      // Each listing refreshes the route's admission; another gateway replaces it only once its own stops offering the contact.
      const existing = this.route(threadId, contact.coreId);
      if (existing && existing.via !== via && offered.some(entry => entry.via === existing.via && entry.contact.coreId === contact.coreId)) continue;
      this.#remember(threadId, via, contact, admission);
      if (!result.some(entry => entry.coreId === contact.coreId)) result.push(contact);
    }
    return { contacts: result, unavailable: replies.flatMap(reply => typeof reply === 'string' ? [reply] : []) };
  }
  async resolve(threadId: string, coreId: string): Promise<SourceRoute | undefined> {
    let route = this.route(threadId, coreId);
    if (route) return route;
    const { unavailable: silent } = await this.#discover(threadId);
    route = this.route(threadId, coreId);
    // Not offered may only mean not heard from: name the members that did not answer.
    if (!route && silent.length) throw refused(`${silent.join(', ')} did not answer; the route to this machine is unknown until they do`);
    return route;
  }
  async #request(route: SourceRoute, body: Record<string, unknown>): Promise<unknown> {
    if (route.stamp !== this.#stamp(route.via)) throw refused('route: group admission changed');
    const answer = await this.#core.coordination.request(this.#member(route.via), 'contact.route', { ...body, admission: route.admission });
    if (route.stamp !== this.#stamp(route.via)) throw refused('route: group admission changed');
    return answer;
  }
  directory(threadId: string): Promise<{ entries: AgentContact[]; unavailable: string[] }> {
    return this.#lookup(threadId, 'directory', { partial: PARTIAL }, (entry, peer) => checkRemoteContact(entry as AgentContact, peer));
  }
  /**
   * One lookup on every contact reached through a group route. A member or a
   * contact that fails, or answers without some of its machines, is named in
   * `unavailable` beside what the others found.
   */
  async #lookup<T>(threadId: string, operation: 'directory' | 'search', payload: Record<string, unknown>, check: (entry: unknown, peer: CoordinationPeer) => T, signal?: AbortSignal): Promise<{ entries: T[]; unavailable: string[] }> {
    assertSearchActive(signal);
    const direct = new Set(this.#core.coordination.trusted().map(peer => peer.coreId));
    const { contacts, unavailable: silent } = await waitForSearch(this.#discover(threadId), signal);
    const from = this.#source(threadId);
    const results = await waitForSearch(Promise.all(contacts.filter(contact => !direct.has(contact.coreId) && this.route(threadId, contact.coreId)).map(async contact => {
      const route = this.route(threadId, contact.coreId)!;
      try {
        const answer = partialList(await this.#request(route, { action: 'lookup', from, coreId: contact.coreId, operation, payload }));
        const peer = { coreId: contact.coreId, name: contact.name, url: '', publicKey: '' };
        return { entries: answer.entries.map(entry => check(entry, peer)), missing: answer.unavailable === 0 ? null : partialName(contact.name, answer.unavailable) };
      } catch { return { entries: [], missing: contact.name }; }
    })), signal);
    this.#source(threadId);
    return { entries: results.flatMap(result => result.entries), unavailable: [...silent, ...results.flatMap(result => result.missing === null ? [] : [result.missing])] };
  }
  async read(threadId: string, coreId: string, payload: unknown): Promise<RpcResult<'collaboration.read'>> {
    const route = await this.resolve(threadId, coreId);
    if (!route) throw refused('destination machine is not trusted for coordination');
    const result = await this.#request(route, { action: 'lookup', from: this.#source(threadId), coreId, operation: 'read', payload }) as RpcResult<'collaboration.read'>;
    this.#source(threadId);
    const contact = checkRemoteContact(result.contact, { coreId, name: route.name, url: '', publicKey: '' });
    if (contact.threadId !== (payload as { threadId: string }).threadId) throw refused('transcript of another thread');
    return remoteTranscript(contact, result, payload as { entry?: string; offset?: number });
  }
  search(threadId: string, words: string[], signal?: AbortSignal): Promise<{ entries: RpcResult<'collaboration.search'>['matches']; unavailable: string[] }> {
    return this.#lookup(threadId, 'search', { words, partial: PARTIAL }, (entry, peer) => ({ ...checkRemoteContact(entry as AgentContact, peer), ...checkMatchExtras(entry as { matched?: unknown; excerpts?: unknown }) }), signal);
  }
  async relay(letter: AgentLetter): Promise<AgentLetter> {
    const route = this.route(letter.from.threadId, letter.to.coreId);
    if (!route) throw refused('route: the group contact route is no longer available');
    const from = this.#source(letter.from.threadId, letter.status === 'queued');
    try { this.#core.contacts.checkSendTier(letter.from.threadId); }
    catch (error) { throw new PeerRefusal(messageOf(error)); }
    const answer = await this.#request(route, { action: 'deliver', from, letter, receipt: letter.status !== 'queued' }) as AgentLetter | { retry: true };
    if ('retry' in answer) throw unavailable('The contact is unreachable; retrying until expiry');
    return answer;
  }
  mayReceive(letter: AgentLetter): boolean | null {
    const provenance = this.#rows("id = ? AND direction = 'source'", letter.id)[0]?.route;
    if (!provenance) return null;
    const route = this.route(letter.to.threadId, letter.from.coreId);
    return route !== undefined && route.via === provenance.via && route.stamp === provenance.stamp && route.admission === provenance.admission;
  }

  #revokeSource(route: SourceRoute, reason: string): void {
    this.#core.journal.setSetting(SOURCES, this.#sources().filter(entry => entry.threadId !== route.threadId || entry.coreId !== route.coreId || entry.via !== route.via));
    this.#core.coordination.rejectRoutedLetters(route.threadId, route.coreId, reason);
  }

  /**
   * `boite threads ask`: this core's Contacts bot picks the contact. A member
   * without one asks through the group's Bots host, which holds the bot
   * (`host-asks.ts`); a core with neither refuses.
   */
  async ask(params: RpcParams<'collaboration.ask'>): Promise<ContactRequest> {
    if (this.#core.contacts.hostAsks.relays()) return this.#core.contacts.hostAsks.ask(params);
    // A thread already in relation with the one it names writes to it, with no second request (`requests.ts`).
    const followed = await this.#core.contacts.requests.followUp(params);
    if (followed) return followed;
    try { return this.#core.contacts.ask(params); }
    catch (error) {
      // `boite threads contacts` lists what the members offer: a contact named there is never called unknown here.
      const named = typeof params.contact === 'string' ? params.contact.trim().toLowerCase() : '';
      if (!named || !(error instanceof RpcFailure) || (error.data as { field?: unknown } | undefined)?.field !== 'contact' || this.#core.contacts.held.find(named)) throw error;
      const offered = (await this.#discover(params.threadId).catch(() => null))?.contacts.find(entry => entry.coreId === named || entry.name.toLowerCase() === named || entry.name.replace(/\s+/g, '-').toLowerCase() === named);
      const via = offered && this.#core.group.peers().find(peer => peer.coreId === this.route(params.threadId, offered.coreId)?.via);
      if (via) throw refused(`contact: ${offered!.name} is linked to ${via.name}, which has not told this machine about it yet; update Boite on ${via.name}, or retry in a minute`, { field: 'contact' });
      throw error;
    }
  }

  /** Only a sealed request from a current group member reaches this handler. */
  async handle(peer: CoordinationPeer, payload: unknown): Promise<unknown> {
    this.#member(peer.coreId);
    const p = payload as { action?: string; from?: AgentContact; coreId?: string; operation?: Operation; payload?: unknown; letter?: AgentLetter; receipt?: boolean; id?: string; text?: string; gitRemote?: string; want?: unknown; admission?: number };
    if (p?.action === 'revoke') {
      const route = this.route(text(p.id, 'route.threadId', 128), text(p.coreId, 'route.coreId', 100));
      if (route?.via === peer.coreId && route.admission === p.admission) this.#revokeSource(route, 'The gateway contact route was revoked');
      return { ok: true };
    }
    if (p?.action === 'return') {
      const letter = p.letter!;
      const route = this.route(address(letter.to, 'letter.to').threadId, address(letter.from, 'letter.from').coreId);
      if (!route || route.via !== peer.coreId || route.admission !== p.admission || letter.to.coreId !== this.#self()) throw refused('route: no matching initiating conversation');
      const stored = this.#store(route.via, 'source', letter, letter);
      this.#save({ ...stored, route });
      return this.#core.coordination.receiveRouted(letter, route.name);
    }
    // The Bots host sends an ask through the member that holds the contact: the asking thread may be any machine's (`host-asks.ts`).
    if (p?.action === 'held-ask') return this.#core.contacts.hostAsks.sendFor(peer, payload);
    const from = checkRemoteContact(p?.from as AgentContact, peer);
    // A member's thread asks this Bots host's Contacts bot: the member's own request, under its id.
    if (p.action === 'host-ask') return this.#core.contacts.hostAsks.filed(peer, from, payload);
    if (p.action === 'contacts') return this.#core.contacts.available().flatMap(contact => {
      const direct = this.#core.contacts.find(contact.coreId);
      return direct ? [{...contact, admission: direct.addedAt}] : [];
    });
    const contactId = p.action === 'deliver' ? address(p.letter?.to as AgentContact, 'letter.to').coreId : text(p.coreId, 'route.coreId', 100);
    if (this.#core.contacts.find(contactId)?.addedAt !== p.admission) throw refused('route: the gateway contact admission changed; discover its contacts again');
    if (p.action === 'lookup') {
      const contact = this.#contact(text(p.coreId, 'route.coreId', 100));
      if (!['directory', 'search', 'read'].includes(p.operation ?? '')) throw refused('route.operation: expected directory, search or read');
      const stamp = this.#stamp(peer.coreId);
      const addedAt = this.#core.contacts.find(contact.coreId)!.addedAt;
      let answer: unknown;
      try { answer = await this.#core.coordination.request(contact, p.operation!, p.payload); }
      catch (error) { if (error instanceof PeerRefusal) throw refused(error.message); throw error; }
      if (this.#stamp(peer.coreId) !== stamp || this.#core.contacts.find(contact.coreId)?.addedAt !== addedAt) throw refused('route: group admission or contact changed during lookup');
      return answer;
    }
    if (p.action === 'ask') {
      this.#core.contacts.checkAttestedTier(from.agent);
      const contact = this.#contact(text(p.coreId, 'route.coreId', 100));
      const box = this.#mailbox(from, contact);
      const id = text(p.id, 'route.ask.id', 100);
      const asks = this.#core.journal.getSetting('contacts:mailbox-asks') as Record<string, ContactRequest> ?? {};
      const key = `${box.id}/${id}`;
      if (asks[key]) return asks[key];
      // This core's Contacts bot settles it like its own threads' requests; without one it is refused.
      const request = this.#core.contacts.askFrom({ ...from, coreId: this.#self(), threadId: box.id }, { contact: contact.coreId, text: text(p.text, 'route.ask.text'), ...(p.want === undefined ? {} : { want: p.want }) }, p.gitRemote === undefined ? undefined : checkNormalizedRemote(p.gitRemote, 'route.ask.gitRemote'));
      this.#core.journal.setSetting('contacts:mailbox-asks', { ...asks, [key]: request });
      return request;
    }
    if (p.action !== 'deliver') throw refused('route.action: expected contacts, lookup, ask, host-ask, held-ask, deliver or return');
    const canonical = p.letter!;
    if (!same(address(canonical.from, 'letter.from'), from)) throw refused('letter.from: expected the authenticated initiating conversation');
    this.#core.contacts.checkAttestedTier(from.agent);
    this.#timestamps(canonical, LETTER_TTL_MS);
    const contact = this.#contact(address(canonical.to, 'letter.to').coreId);
    const box = this.#mailbox(from, contact, canonical.createdAt);
    // The contact reads this owner's name, never the initiating member's (`face.ts`).
    const wire: AgentLetter = { ...canonical, from: { ...from, coreId: this.#self(), threadId: box.id, machine: contactFace(this.#core) }, contact: { coreId: contact.coreId, name: contact.name } };
    const stored = this.#store(box.id, 'out', wire, canonical);
    const currentWire = { ...stored.wire, from: wire.from };
    let answer: AgentLetter;
    try { answer = await this.#core.coordination.request(contact, p.receipt ? 'receipt' : 'deliver', p.receipt ? { id: wire.id, fromThreadId: box.id } : currentWire) as AgentLetter; }
    catch (error) {
      if (error instanceof PeerRefusal) throw refused(error.message);
      return { retry: true };
    }
    this.#valid(box);
    if (!answer || answer.id !== wire.id || !same(answer.from, wire.from) || !same(answer.to, wire.to)) throw refused('route: invalid delivery receipt');
    this.#save({ ...stored, wire: answer });
    return { ...answer, from: canonical.from, to: canonical.to };
  }

  #mailbox(source: AgentContact, contact: CoordinationPeer, sentAt = Date.now()): Mailbox {
    const boxes = this.#mailboxes();
    const stamp = this.#stamp(source.coreId);
    const contactAt = this.#core.contacts.find(contact.coreId)!.addedAt;
    const existing = boxes.find(box => box.source.coreId === source.coreId && box.source.threadId === source.threadId && box.coreId === contact.coreId && box.stamp === stamp && box.contactAt === contactAt);
    const box: Mailbox = { id: existing?.id ?? `${PREFIX}${randomUUID()}`, source, coreId: contact.coreId, name: contact.name, contactAt, stamp, sentAt: Math.max(existing?.sentAt ?? 0, sentAt) };
    this.#core.journal.setSetting(MAILBOXES, [...boxes.filter(entry => entry.id !== box.id), box]);
    this.#onWork?.();
    return box;
  }
  #valid(box: Mailbox): void {
    this.#admitted(box);
    if (Date.now() - box.sentAt > REPLY_WINDOW_MS) throw refused('route: contact reply window ended');
  }
  #admitted(box: Mailbox): void {
    if (box.stamp !== this.#stamp(box.source.coreId) || this.#core.contacts.find(box.coreId)?.addedAt !== box.contactAt) throw refused('route: mailbox admission ended');
  }
  answer(request: ContactRequest, name: string, body: string): boolean {
    if (!request.from.threadId.startsWith(PREFIX)) return false;
    const box = this.#mailboxes().find(entry => entry.id === request.from.threadId && entry.coreId === request.coreId);
    if (!box) return true;
    try { this.#valid(box); } catch { return true; }
    const now = Date.now();
    const wire: AgentLetter = { id: randomUUID(), origin: 'contact', from: { coreId: box.coreId, threadId: request.id, title: `Answer to your request to ${name}`.slice(0, 200), machine: name, resources: '', status: 'idle', mode: 'brief' }, to: { coreId: this.#self(), threadId: box.id }, toTitle: box.source.title, text: body, replyTo: null, createdAt: now, expiresAt: now + RESIDENT_LETTER_TTL_MS, status: 'received', error: null, contact: { coreId: box.coreId, name } };
    this.#store(box.id, 'in', wire, { ...wire, to: { coreId: box.source.coreId, threadId: box.source.threadId } });
    this.#onWork?.();
    this.#soon();
    return true;
  }
  receive(letter: AgentLetter, peer: CoordinationPeer): AgentLetter | null {
    if (typeof letter?.to?.threadId !== 'string' || !letter.to.threadId.startsWith(PREFIX)) return null;
    const box = this.#mailboxes().find(entry => entry.id === letter.to.threadId && entry.coreId === peer.coreId);
    if (!box || letter.to.coreId !== this.#self()) throw refused('letter.to: unknown contact mailbox');
    this.#valid(box);
    const from = checkRemoteContact(letter.from, this.#contact(peer.coreId));
    const human = letter.origin === 'contact-human';
    if (letter.origin !== undefined && !['agent', 'contact-human'].includes(letter.origin)) throw refused('letter.origin: expected contact agent or attested contact-human');
    if (human && this.#core.contacts.find(peer.coreId)?.capabilities?.humanLetters !== 1) throw refused('letter.origin: contact-human requires negotiated humanLetters support');
    if (!human) this.#core.contacts.checkAttestedTier(from.agent);
    this.#timestamps(letter, LETTER_TTL_MS);
    if (letter.replyTo !== null && !this.#rows("mailbox = ? AND direction = 'out' AND id = ?", box.id, letter.replyTo).length) throw refused('replyTo: expected a letter sent from this contact mailbox');
    const accepted: AgentLetter = { ...letter, from, text: text(letter.text, 'letter.text'), status: 'received', error: null, contact: { coreId: box.coreId, name: box.name } };
    if (human) { delete accepted.from.agent; accepted.origin = 'contact-human'; }
    else delete accepted.origin;
    const canonical = { ...accepted, to: { coreId: box.source.coreId, threadId: box.source.threadId }, toTitle: box.source.title, toProject: box.source.project, toMachine: box.source.machine };
    const stored = this.#store(box.id, 'in', accepted, canonical);
    this.#onWork?.();
    this.#soon();
    return stored.wire;
  }
  received(id: string): AgentLetter | null { return this.#rows("id = ? AND direction = 'in'", id)[0]?.wire ?? null; }
  #timestamps(letter: AgentLetter, ttl: number): void {
    text(letter.id, 'letter.id', 100);
    if (!Number.isSafeInteger(letter.createdAt) || !Number.isSafeInteger(letter.expiresAt) || letter.createdAt > Date.now() + 60_000 || letter.expiresAt <= Date.now() || letter.expiresAt > letter.createdAt + ttl) throw refused('message expired or timestamps invalid');
  }
  #init(): void {
    if (this.#initialized) return;
    this.#core.journal.db.exec('CREATE TABLE IF NOT EXISTS contact_route_letters (id TEXT NOT NULL, mailbox TEXT NOT NULL, direction TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY(id, mailbox, direction))');
    this.#core.journal.db.exec("CREATE INDEX IF NOT EXISTS contact_route_pending ON contact_route_letters(direction, json_extract(data, '$.wire.status'))");
    // Rebuild the transient retry order from durable pending letters after a restart.
    this.#core.journal.db.exec('CREATE TEMP TABLE IF NOT EXISTS contact_route_attempts (id TEXT NOT NULL, mailbox TEXT NOT NULL, attempt INTEGER NOT NULL, createdAt INTEGER NOT NULL, PRIMARY KEY(id, mailbox))');
    this.#core.journal.db.exec('CREATE INDEX IF NOT EXISTS temp.contact_route_attempt_order ON contact_route_attempts(attempt, createdAt, id, mailbox)');
    this.#core.journal.db.exec("DELETE FROM temp.contact_route_attempts; INSERT INTO temp.contact_route_attempts SELECT id, mailbox, 0, json_extract(data, '$.wire.createdAt') FROM contact_route_letters WHERE direction = 'in' AND json_extract(data, '$.wire.status') IN ('received', 'uncertain')");
    this.#initialized = true;
  }
  #rows(where = '1 = 1', ...params: (string | number)[]): StoredLetter[] {
    this.#init();
    return (this.#core.journal.db.query(`SELECT mailbox, direction, data FROM contact_route_letters WHERE ${where}`).all(...params) as Row[]).map(row => JSON.parse(row.data) as StoredLetter);
  }
  #save(letter: StoredLetter): void {
    this.#init();
    this.#core.journal.db.query('INSERT OR REPLACE INTO contact_route_letters VALUES (?, ?, ?, ?)').run(letter.wire.id, letter.mailbox, letter.direction, JSON.stringify(letter));
    if (letter.direction === 'in') {
      if (letter.wire.status === 'received' || letter.wire.status === 'uncertain') this.#core.journal.db.query('INSERT OR IGNORE INTO temp.contact_route_attempts VALUES (?, ?, 0, ?)').run(letter.wire.id, letter.mailbox, letter.wire.createdAt);
      else this.#core.journal.db.query('DELETE FROM temp.contact_route_attempts WHERE id = ? AND mailbox = ?').run(letter.wire.id, letter.mailbox);
    }
  }
  #store(mailbox: string, direction: string, wire: AgentLetter, canonical: AgentLetter): StoredLetter {
    const fingerprint = createHash('sha256').update(JSON.stringify([wire.id, wire.from.coreId, wire.from.threadId, wire.to, wire.text, wire.replyTo])).digest('hex');
    const existing = this.#rows('mailbox = ? AND direction = ? AND id = ?', mailbox, direction, wire.id)[0];
    if (existing) {
      if (existing.fingerprint !== fingerprint || (existing.wire.origin === 'contact-human') !== (wire.origin === 'contact-human')) throw refused('message id already used for different content');
      return existing;
    }
    const stored = { mailbox, direction, wire, canonical, fingerprint };
    this.#save(stored);
    return stored;
  }
  tick(): void {
    if (this.#closed) return;
    if (this.#initialized && Date.now() - this.#prunedAt > 3_600_000) {
      this.#prunedAt = Date.now();
      this.#core.journal.db.query("DELETE FROM contact_route_letters WHERE json_extract(data, '$.wire.createdAt') < ?").run(Date.now() - 30 * 24 * 3_600_000);
      this.#core.journal.db.exec("DELETE FROM temp.contact_route_attempts WHERE NOT EXISTS (SELECT 1 FROM contact_route_letters AS letter WHERE letter.id = contact_route_attempts.id AND letter.mailbox = contact_route_attempts.mailbox AND letter.direction = 'in')");
    }
    for (const route of this.#sources()) if (!this.route(route.threadId, route.coreId)) this.#revokeSource(route, 'The group contact route was revoked');
    for (const box of this.#mailboxes()) {
      if (box.notified || this.#busy.has(box.id)) continue;
      try { this.#admitted(box); continue; } catch { /* Invalidated mail is withdrawn from its actual conversation too. */ }
      this.#busy.add(box.id);
      const job = this.#revokeMailbox(box).finally(() => { this.#busy.delete(box.id); this.#pending.delete(job); });
      this.#pending.add(job);
    }
    if (!this.#mailboxes().length) return;
    // Contacts switched off here: the letters wait in the mailbox for the switch, never refused.
    if (contactsOff(this.#core)) return;
    // A queued provider wake can return an uncertain receipt; refresh it until settled.
    this.#init();
    // Reserve one slot for an older retry; new arrivals cannot postpone it until expiry.
    const select = "SELECT letter.id, letter.mailbox, letter.direction, letter.data FROM temp.contact_route_attempts AS retry CROSS JOIN contact_route_letters AS letter WHERE letter.id = retry.id AND letter.mailbox = retry.mailbox AND letter.direction = 'in' AND retry.id NOT IN (SELECT value FROM json_each(?))";
    const order = 'ORDER BY retry.attempt, retry.createdAt, retry.id, retry.mailbox';
    const excluded = [...this.#busy];
    const retry = this.#core.journal.db.query(`${select} AND retry.attempt > 0 ${order} LIMIT 1`).get(JSON.stringify(excluded)) as (Row & { id: string }) | null;
    if (retry) excluded.push(retry.id);
    const remaining = this.#core.journal.db.query(`${select} ${order} LIMIT ?`).all(JSON.stringify(excluded), 4 - (retry ? 1 : 0)) as Row[];
    // Both indexed selections skip in-flight letters before reading at most four payloads.
    const next = (retry ? [retry, ...remaining] : remaining).map(row => JSON.parse(row.data) as StoredLetter);
    for (const letter of next) {
      if (this.#busy.has(letter.wire.id)) continue;
      this.#core.journal.db.query('UPDATE temp.contact_route_attempts SET attempt = ? WHERE id = ? AND mailbox = ?').run(++this.#attempt, letter.wire.id, letter.mailbox);
      this.#busy.add(letter.wire.id);
      const job = this.#forward(letter).finally(() => { this.#busy.delete(letter.wire.id); this.#pending.delete(job); });
      this.#pending.add(job);
    }
  }
  async #revokeMailbox(box: Mailbox): Promise<void> {
    try {
      await this.#core.coordination.request(this.#member(box.source.coreId), 'contact.route', { action: 'revoke', id: box.source.threadId, coreId: box.coreId, admission: box.contactAt });
      if (!this.#closed) this.#core.journal.setSetting(MAILBOXES, this.#mailboxes().map(entry => entry.id === box.id ? { ...entry, notified: true } : entry));
    } catch { /* The durable mailbox retries notification while its source is offline. */ }
  }
  async #forward(letter: StoredLetter): Promise<void> {
    try {
      const box = this.#mailboxes().find(entry => entry.id === letter.mailbox);
      if (!box) throw refused('route: mailbox removed');
      this.#valid(box);
      if (letter.wire.expiresAt <= Date.now()) { this.#save({ ...letter, wire: { ...letter.wire, status: 'expired' } }); return; }
      const answer = await this.#core.coordination.request(this.#member(box.source.coreId), 'contact.route', { action: 'return', letter: letter.canonical, admission: box.contactAt }) as AgentLetter;
      if (this.#closed) return;
      this.#valid(box);
      if (!answer || answer.id !== letter.wire.id || !same(answer.from, letter.canonical.from) || !same(answer.to, letter.canonical.to)) throw refused('route: invalid initiating conversation receipt');
      this.#save({ ...letter, wire: { ...letter.wire, status: answer.status, error: answer.error } });
    } catch (error) {
      // A member whose contacts are switched off keeps the letter waiting: the switch turned back on delivers it.
      if (contactsOffWord(messageOf(error))) return;
      if (!this.#closed && (error instanceof PeerRefusal || error instanceof RpcFailure)) this.#save({ ...letter, wire: { ...letter.wire, status: 'rejected', error: messageOf(error) } });
    }
  }
  beginClose(): void { if (!this.#closed) { this.#closed = true; this.#off(); } }
  async close(): Promise<void> { this.beginClose(); await Promise.allSettled(this.#pending); }
}
