/*
 * The link between two contacts: one WebSocket the guest keeps open to its
 * host, which carries the signed requests of both and their answers.
 *
 * The host cannot dial its guest (only the host's machine is shared, or on
 * Funnel), so its requests go down the link. The guest's go up it too, once
 * the host said it answers them there (`caps`): a connection of its own for
 * each one is a DNS lookup, a TCP and a TLS handshake through Tailscale's
 * relay every time. The guest watches the link (`beat`): a path that went
 * silent without closing is hung up and dialed again.
 */
import { randomUUID } from 'node:crypto';
import type { CoordinationBridgeResponse, RpcEvents } from '@boite/contracts';
import type { BridgeRoute } from '../coordination-bridge.ts';
import type { Core } from '../core.ts';
import { unavailable } from '../errors.ts';
import { clockGap } from '../peer-clock.ts';
import { UpgradeError, type TextSocket } from '../ws-client.ts';
import { dialContact, helloClock, type ContactSocketData } from './link-hello.ts';
import { assertContacts, contactsOff } from './switch.ts';

/**
 * What crosses a link, each way: a signed request and its answer. `caps` is
 * the host's first word: `duplex` says it answers the guest's requests on the
 * link too, which a guest asks then there rather than on a connection of its own.
 */
type Frame = { t: 'req'; id: string; body: string; signature: string } | { t: 'res'; id: string; status: number; body: string; signature: string } | { t: 'caps'; duplex: 1 };

export interface LinkSocket { send(data: string): unknown; close(code?: number, reason?: string): void; terminate?(): void }
/** The guest's end of a link: `since` is when it opened, `pingedAt` when the host was last asked for a sign of life. */
interface DialedLink { lan: boolean; socket: TextSocket | null; state: 'connecting' | 'connected'; routeId: string; since: number; pingedAt: number; capsTimer: ReturnType<typeof setTimeout> | null }
/** A lost link is dialed again at once, once in this long: a host that takes the dial and drops it is not hammered. */
const REDIAL_AT_ONCE_MS = 5_000;
/**
 * How long a newly opened link waits for the host's immediate `caps` frame
 * before flushing over HTTP POST for an older host that never sends `caps`.
 */
const CAPS_WAIT_MS = 25;
/** First retry wait after a transient transport failure, doubling up to `REDIAL_MAX_MS`. */
const REDIAL_TRANSPORT_FIRST_MS = 25;
/** First retry wait after an explicit 403 refusal (clock mismatch, contacts off), doubling up to `REDIAL_MAX_MS`. */
const REDIAL_REFUSAL_FIRST_MS = 500;
const REDIAL_MAX_MS = 60_000;

/** What the links read and change of the contacts they carry (`ContactStore`). */
export interface LinkOwner {
  readonly isClosed: boolean;
  readonly started: boolean;
  find(coreId: string): { coreId: string; name: string; role: 'host' | 'guest'; url?: string; lan?: true; publicKey: string } | undefined;
  has(coreId: string): boolean;
  /** The contact was just heard from on a new link: its sync goes again. */
  seen(coreId: string): void;
  members: { mark(members: Iterable<string>): void; holdersOf(coreId: string): string[] };
  flush(coreId: string): void;
  changed(): void;
  background(job: Promise<unknown>): void;
  helloHeaders(to: string): Record<string, string>;
}

export class ContactLinks {
  readonly #core: Core;
  readonly #store: LinkOwner;
  /** Guest side: the link this core keeps to each host. */
  readonly #dialed = new Map<string, DialedLink>();
  /** When each host was last dialed again at once. */
  readonly #redialed = new Map<string, number>();
  /** Host side: the link each guest keeps to this core, by the guest's id. */
  readonly #hosted = new Map<string, { lan: boolean; routeId: string; socket: LinkSocket; heardAt: number; beats: boolean }>();
  /** Per-contact backoff state and exact retry timers so transient drops recover without 1s tick quantization. */
  readonly #waits = new Map<string, { failures: number; nextAt: number }>();
  readonly #retryTimers = new Map<string, ReturnType<typeof setTimeout>>();
  /**
   * A guest asks its host for a sign of life this often, and hangs up a link
   * that gave none for `linkDeadMs`: a path that went silent without closing
   * (a laptop asleep, a NAT that forgot the flow, a relay that moved) is then
   * dialed again within half a minute, where nothing told the guest before.
   * A host drops a guest that stopped asking after twice as long.
   */
  linkBeatMs = 10_000;
  linkDeadMs = 25_000;

  constructor(core: Core, store: LinkOwner) { this.#core = core; this.#store = store; }

  #clearRetryTimer(coreId: string): void {
    const timer = this.#retryTimers.get(coreId);
    if (timer !== undefined) {
      clearTimeout(timer);
      this.#retryTimers.delete(coreId);
    }
  }

  #clearWait(coreId: string): void {
    this.#waits.delete(coreId);
    this.#clearRetryTimer(coreId);
  }

  #clearCapsTimer(link: DialedLink): void {
    if (link.capsTimer !== null) {
      clearTimeout(link.capsTimer);
      link.capsTimer = null;
    }
  }

  #scheduleRetry(coreId: string, refusal: boolean): void {
    const failures = (this.#waits.get(coreId)?.failures ?? 0) + 1;
    const firstMs = refusal ? REDIAL_REFUSAL_FIRST_MS : REDIAL_TRANSPORT_FIRST_MS;
    const delay = Math.min(firstMs * 2 ** Math.min(failures - 1, 16), REDIAL_MAX_MS);
    this.#waits.set(coreId, { failures, nextAt: Date.now() + delay });
    this.#clearRetryTimer(coreId);
    const timer = setTimeout(() => {
      this.#retryTimers.delete(coreId);
      if (this.#store.isClosed || !this.#store.started || contactsOff(this.#core)) return;
      const contact = this.#store.find(coreId);
      if (contact && contact.role === 'guest' && this.due(coreId)) this.dial(contact);
    }, delay);
    timer.unref?.();
    this.#retryTimers.set(coreId, timer);
  }

  /** The guest's socket is open: it becomes the bridge route for that contact, replacing an older one. */
  attach(data: ContactSocketData['contact'], socket: LinkSocket): void {
    const contact = this.#store.find(data.coreId);
    if (this.#store.isClosed || contactsOff(this.#core, contact?.lan) || !contact || contact.role !== 'host') { socket.close(1008, 'not a contact'); return; }
    // A probe's only frame proves this core's key (`dialProven`), which hangs up on any other; a link is told it carries both ways.
    if (data.proof) socket.send(JSON.stringify({ t: 'proof', signature: data.proof }));
    else socket.send(JSON.stringify({ t: 'caps', duplex: 1 } satisfies Frame));
    const previous = this.#hosted.get(data.coreId);
    if (previous) {
      this.#core.coordination.bridge.disconnect(previous.routeId);
      previous.socket.close(1000, 'replaced by a newer link');
    }
    this.#hosted.set(data.coreId, { lan: !!contact.lan, routeId: data.routeId, socket, heardAt: Date.now(), beats: false });
    const route: BridgeRoute = {
      id: data.routeId,
      sendEvent: (_name, payload: RpcEvents['collaboration.bridge.request']) => {
        assertContacts(this.#core, undefined, contact.lan);
        socket.send(JSON.stringify({ t: 'req', id: payload.requestId, body: payload.body, signature: payload.signature } satisfies Frame));
      },
    };
    this.#core.coordination.bridge.register(data.coreId, true, route);
    this.#greet(data.coreId, () => this.#hosted.get(data.coreId)?.routeId === data.routeId);
  }

  /** A link opened: written from the socket's own callback, where a throw stops the core. */
  #greet(coreId: string, open: () => boolean): void {
    this.#core.journal.unattended.run('contact link', () => {
      if (this.#store.isClosed || !open()) return;
      if (this.#store.has(coreId)) this.#store.seen(coreId);
      this.#store.members.mark(this.#store.members.holdersOf(coreId));
      if (!this.awaitingCaps(coreId)) this.#store.flush(coreId);
    });
  }

  /** A link closed: the members that hold the contact's projects hear of it. */
  #tellHolders(coreId: string): void {
    this.#core.journal.unattended.run('contact link', () => { if (!this.#store.isClosed) this.#store.members.mark(this.#store.members.holdersOf(coreId)); });
  }

  /** A frame from a guest: the answers to this core's requests, and the guest's own, answered as if posted to this core. */
  frame(data: ContactSocketData['contact'], raw: string | Buffer): void {
    let frame: Partial<Extract<Frame, { t: 'res' }>> | Partial<Extract<Frame, { t: 'req' }>>;
    try { frame = JSON.parse(typeof raw === 'string' ? raw : raw.toString('utf8')) as typeof frame; } catch { return; }
    const hosted = this.#hosted.get(data.coreId);
    if (hosted?.routeId !== data.routeId || contactsOff(this.#core, hosted.lan)) return;
    this.heard(data);
    if (typeof frame?.id !== 'string' || typeof frame.body !== 'string' || typeof frame.signature !== 'string') return;
    if (frame.t === 'req') { this.#store.background(this.#answer(data, { id: frame.id, body: frame.body, signature: frame.signature })); return; }
    if (frame.t !== 'res' || typeof frame.status !== 'number') return;
    try { this.#core.coordination.bridge.reply(frame.id, { status: frame.status, body: frame.body, signature: frame.signature }, { id: data.routeId }); } catch { /* A late or unknown answer. */ }
  }

  /** The guest gave a sign of life on its link: a frame, or the ping it sends when it has nothing to say. */
  heard(data: ContactSocketData['contact'], ping = false): void {
    const hosted = this.#hosted.get(data.coreId);
    if (hosted?.routeId !== data.routeId) return;
    hosted.heardAt = Date.now();
    if (ping) hosted.beats = true;
  }

  /** A guest's request, carried up its link: the desk checks it as one posted here, and the answer goes back on the same socket. */
  async #answer(data: ContactSocketData['contact'], request: { id: string; body: string; signature: string }): Promise<void> {
    let response: CoordinationBridgeResponse;
    try { response = await this.#core.coordination.forward({ coreId: data.coreId, body: request.body, signature: request.signature }); }
    catch { response = { status: 400, body: '', signature: '' }; }
    const hosted = this.#hosted.get(data.coreId);
    if (hosted?.routeId !== data.routeId) return;
    try { hosted.socket.send(JSON.stringify({ t: 'res', id: request.id, ...response } satisfies Frame)); } catch { /* The link closed meanwhile: the guest asks again at this core's address. */ }
  }

  detach(data: ContactSocketData['contact']): void {
    this.#core.coordination.bridge.disconnect(data.routeId);
    if (this.#hosted.get(data.coreId)?.routeId !== data.routeId) return;
    this.#hosted.delete(data.coreId);
    if (!this.#store.isClosed) { this.#store.changed(); this.#tellHolders(data.coreId); }
  }

  // -- The link: the guest's side.

  dial(contact: NonNullable<ReturnType<LinkOwner['find']>>): void {
    if (this.#store.isClosed || !this.#store.started || contact.role !== 'guest' || contact.url === undefined || this.#dialed.has(contact.coreId) || contactsOff(this.#core, contact.lan)) return;
    const headers = this.#store.helloHeaders(contact.coreId);
    const coreId = contact.coreId;
    this.#clearRetryTimer(coreId);
    const link: DialedLink = { lan: !!contact.lan, socket: null, state: 'connecting', routeId: `link:${randomUUID()}`, since: 0, pingedAt: 0, capsTimer: null };
    this.#dialed.set(coreId, link);
    const lost = (error?: unknown) => {
      if (this.#dialed.get(coreId) !== link) return;
      this.#clearCapsTimer(link);
      this.#dialed.delete(coreId);
      this.#core.coordination.bridge.disconnect(link.routeId);
      if (this.#store.isClosed) return;
      this.#store.changed();
      if (link.state === 'connected') this.#tellHolders(coreId);
      // The host refused a hello dated by another clock and said its own time: the next dial is dated by it.
      const clock = error instanceof UpgradeError ? helloClock(error.head, headers, contact.publicKey) : null;
      const taught = clock !== null && this.#core.coordination.clocks.learn(coreId, clock);
      if (taught) this.#core.log('warn', `contacts: ${contact.name}'s clock and this machine's are ${clockGap(clock - Date.now())} apart; what goes to it is dated by its clock from now on`, { source: 'contacts' });
      // A link that carried and then dropped is dialed again now: the host restarted, or the path changed under it.
      const now = Date.now();
      // So is one whose hello the host's clock corrected. Each at most once in a while: a host that drops every link,
      // or signs another time at each hello, is dialed at the backoff's pace.
      // An endpoint that accepts and instantly closes must still back off.
      if (link.state === 'connected' && now - link.since >= REDIAL_AT_ONCE_MS) this.#clearWait(coreId);
      const why = taught ? `clock:${coreId}` : link.state === 'connected' ? coreId : null;
      const again = why !== null && now - (this.#redialed.get(why) ?? 0) >= REDIAL_AT_ONCE_MS ? this.#store.find(coreId) : undefined;
      if (again && why !== null) { this.#redialed.set(why, now); this.dial(again); return; }
      const refusal = error instanceof UpgradeError && error.head !== undefined && /^HTTP\/1\.1 403\b/.test(error.head);
      this.#scheduleRetry(coreId, refusal);
    };
    // The hello rides in the upgrade's headers. The name is checked again at each dial (its DNS answer may have left
    // the tailnet since the join), and the policy once the link opens: contacts turned off drop it, to be dialed later.
    const url = contact.url;
    dialContact(this.#core, url, headers, contact.lan).then(socket => {
      if (this.#store.isClosed || this.#dialed.get(coreId) !== link || (contactsOff(this.#core, contact.lan) && this.#dialed.delete(coreId))) { socket.close(1000); return; }
      link.socket = socket;
      link.state = 'connected';
      link.since = link.pingedAt = Date.now();
      // Listen and arm the brief `caps` wait before emitting `seen()` so no flush races ahead of duplex registration.
      socket.onClose(() => lost());
      socket.onMessage(text => { this.#store.background(this.#serve(coreId, link, socket, text)); });
      if (this.#dialed.get(coreId) !== link) return;
      if (!this.#core.coordination.bridge.available(coreId)) {
        link.capsTimer = setTimeout(() => {
          link.capsTimer = null;
          if (this.#dialed.get(coreId) === link && !this.#store.isClosed) this.#store.flush(coreId);
        }, CAPS_WAIT_MS);
        link.capsTimer.unref?.();
      }
      this.#greet(coreId, () => this.#dialed.get(coreId) === link);
    }, lost);
  }

  /**
   * A frame of the host. Its request, carried down the link, is answered by the same handler as one posted to
   * this core. Its `caps` opens the link to this core's own requests, and its `res` answers one of them.
   */
  async #serve(hostId: string, link: DialedLink, socket: TextSocket, data: string): Promise<void> {
    if (this.#dialed.get(hostId) !== link || contactsOff(this.#core, link.lan)) return;
    let frame: { t?: unknown; id?: unknown; body?: unknown; signature?: unknown; status?: unknown; duplex?: unknown };
    try { frame = JSON.parse(data) as typeof frame; } catch { return; }
    if (frame?.t === 'caps') {
      if (frame.duplex !== 1 || !socket.open) return;
      this.#core.coordination.bridge.register(hostId, true, {
        id: link.routeId,
        sendEvent: (_name, payload: RpcEvents['collaboration.bridge.request']) => {
          assertContacts(this.#core, undefined, link.lan);
          if (!socket.open) throw unavailable('the link to this contact closed');
          socket.send(JSON.stringify({ t: 'req', id: payload.requestId, body: payload.body, signature: payload.signature } satisfies Frame));
        },
      });
      if (link.capsTimer !== null) {
        this.#clearCapsTimer(link);
        this.#store.flush(hostId);
      }
      return;
    }
    if (frame?.t === 'res') {
      if (typeof frame.id !== 'string' || typeof frame.status !== 'number' || typeof frame.body !== 'string' || typeof frame.signature !== 'string') return;
      try { this.#core.coordination.bridge.reply(frame.id, { status: frame.status, body: frame.body, signature: frame.signature }, { id: link.routeId }); } catch { /* A late or unknown answer. */ }
      return;
    }
    if (frame?.t !== 'req' || typeof frame.id !== 'string' || typeof frame.body !== 'string' || typeof frame.signature !== 'string') return;
    let response: CoordinationBridgeResponse;
    try { response = await this.#core.coordination.forward({ coreId: hostId, body: frame.body, signature: frame.signature }); }
    catch { response = { status: 400, body: '', signature: '' }; }
    if (socket.open && this.#dialed.get(hostId) === link && !contactsOff(this.#core, link.lan)) socket.send(JSON.stringify({ t: 'res', id: frame.id, ...response } satisfies Frame));
  }

  /** Closes this core's side of a contact's link. */
  unlink(coreId: string): void {
    const dialed = this.#dialed.get(coreId);
    if (dialed) { this.#clearCapsTimer(dialed); this.#dialed.delete(coreId); this.#core.coordination.bridge.disconnect(dialed.routeId); dialed.socket?.close(1000, 'contact removed'); }
    this.#core.coordination.clocks.forget(coreId);
    this.#redialed.delete(coreId);
    this.#redialed.delete(`clock:${coreId}`);
    const hosted = this.#hosted.get(coreId);
    if (hosted) {
      this.#hosted.delete(coreId);
      this.#core.coordination.bridge.disconnect(hosted.routeId);
      hosted.socket.close(1000, 'contact removed');
    }
    this.#clearWait(coreId);
  }

  /** Signs of life on the links: asked of each host, and a link that gave none hung up, each side for its own. */
  beat(): void {
    const now = Date.now();
    for (const link of [...this.#dialed.values()]) {
      const socket = link.socket;
      if (link.state !== 'connected' || socket === null) continue;
      // Hung up without a close handshake: the path carries none. `lost` dials again at once.
      if (now - Math.max(socket.heardAt, link.since) > this.linkDeadMs) { socket.drop('the host gave no sign of life'); continue; }
      if (now - link.pingedAt >= this.linkBeatMs) { link.pingedAt = now; socket.ping(); }
    }
    for (const [coreId, hosted] of [...this.#hosted]) {
      // Only a guest that asks for signs of life is held to giving them: an older one says nothing while idle.
      if (!hosted.beats || now - hosted.heardAt <= 2 * this.linkDeadMs) continue;
      try { if (hosted.socket.terminate) hosted.socket.terminate(); else hosted.socket.close(1001, 'the guest gave no sign of life'); } catch { /* Gone already. */ }
      this.detach({ coreId, routeId: hosted.routeId });
    }
  }

  // -- What the store reads.

  hosts(coreId: string): boolean { return this.#hosted.has(coreId); }
  /** True during the brief post-open wait for the host's `caps` frame before falling back to HTTP POST. */
  awaitingCaps(coreId: string): boolean { return this.#dialed.get(coreId)?.capsTimer != null; }
  /** The state of the link this core dials to `coreId`, undefined while none is. */
  dialing(coreId: string): 'connecting' | 'connected' | undefined { return this.#dialed.get(coreId)?.state; }
  /** Whether a guest link to `coreId` may be dialed now: none is, and its last failure's wait is over. */
  due(coreId: string): boolean { return !this.#dialed.has(coreId) && (this.#waits.get(coreId)?.nextAt ?? 0) <= Date.now(); }

  /** Contacts turned on again: the waits earned by failures before the switch do not delay the first dial. */
  rested(): void {
    for (const timer of this.#retryTimers.values()) clearTimeout(timer);
    this.#retryTimers.clear();
    this.#waits.clear();
    this.#redialed.clear();
  }

  close(): void {
    this.rested();
    for (const link of this.#dialed.values()) {
      this.#clearCapsTimer(link);
      this.#core.coordination.bridge.disconnect(link.routeId);
      link.socket?.close(1001, 'core stopping');
    }
    this.#dialed.clear();
    for (const { socket } of this.#hosted.values()) socket.close(1001, 'core stopping');
    this.#hosted.clear();
  }
}
