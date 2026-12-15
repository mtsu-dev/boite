import { randomUUID } from 'node:crypto';
import type { CoordinationBridgeResponse, RpcEvents } from '@boite/contracts';
import type { Connection } from './router.ts';
import { invalidParams, messageOf, refused, RpcFailure, unavailable } from './errors.ts';
import { RpcErrorCode } from '@boite/contracts';
import { firstAnswer, MAX_ANSWER, PeerBusy, PeerHeld, REQUEST_MS } from './coordination-wire.ts';

/**
 * Where a relayed request goes: an owner app's connection, or a contact's
 * link socket, which carries this core's requests to a contact it cannot dial.
 */
export interface BridgeRoute {
  id: string;
  sendEvent(name: 'collaboration.bridge.request', payload: RpcEvents['collaboration.bridge.request']): void;
}
type Pending = {
  coreId: string;
  connectionId: string;
  finish: (response: CoordinationBridgeResponse | Error) => void;
};

/** An owner app relays signed envelopes; it never supplies a peer's identity or permissions. */
export class CoordinationBridge {
  private readonly routes = new Map<string, Map<string, BridgeRoute>>();
  private readonly pending = new Map<string, Pending>();

  register(coreId: string, enabled: boolean, connection: BridgeRoute): { ok: true } {
    if (typeof enabled !== 'boolean') throw invalidParams('enabled: expected a boolean');
    const routes = this.routes.get(coreId) ?? new Map<string, BridgeRoute>();
    if (enabled) routes.set(connection.id, connection);
    else {
      routes.delete(connection.id);
      for (const request of this.pending.values()) if (request.coreId === coreId && request.connectionId === connection.id) request.finish(unavailable('owner app disconnected from this machine'));
    }
    if (routes.size) this.routes.set(coreId, routes);
    else this.routes.delete(coreId);
    return { ok: true };
  }

  available(coreId: string): boolean { return (this.routes.get(coreId)?.size ?? 0) > 0; }

  /**
   * `ms`: how long the app has to bring the answer back (`deadlineOf` in `coordination-wire.ts`).
   * `signal`: the asker gave up; the app may still carry the request, its answer is dropped.
   */
  request(coreId: string, envelope: Omit<RpcEvents['collaboration.bridge.request'], 'requestId'>, ms = REQUEST_MS, signal?: AbortSignal): Promise<CoordinationBridgeResponse> {
    signal?.throwIfAborted();
    const connections = [...(this.routes.get(coreId)?.values() ?? [])];
    const connection = connections.at(-1);
    if (!connection) throw unavailable('open the owner app connected to both machines to read this client');
    if (this.pending.size >= 32) throw unavailable('too many agent requests are waiting for the owner app');
    const requestId = randomUUID();
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => finish(unavailable(`owner app did not relay the request within ${ms / 1000} seconds`)), ms);
      const abort = () => finish(signal!.reason instanceof Error ? signal!.reason : new Error('request called off'));
      const finish = (response: CoordinationBridgeResponse | Error) => {
        if (!this.pending.delete(requestId)) return;
        clearTimeout(timer);
        signal?.removeEventListener('abort', abort);
        if (response instanceof Error) reject(response); else resolve(response);
      };
      this.pending.set(requestId, { coreId, connectionId: connection.id, finish });
      signal?.addEventListener('abort', abort, { once: true });
      try { connection.sendEvent('collaboration.bridge.request', { ...envelope, requestId }); }
      catch { finish(unavailable('owner app connection closed')); }
    });
  }

  reply(requestId: string, response: CoordinationBridgeResponse, connection: Pick<Connection, 'id'>): { ok: true } {
    const request = this.pending.get(requestId);
    if (!request || request.connectionId !== connection.id) throw refused('requestId: expected a request sent to this owner connection');
    if (!response || !Number.isInteger(response.status) || response.status < 100 || response.status > 599
      || typeof response.body !== 'string' || Buffer.byteLength(response.body) > MAX_ANSWER
      || typeof response.signature !== 'string' || response.signature.length > 1000) {
      throw invalidParams(`response: expected HTTP status, body up to ${MAX_ANSWER} bytes and signature up to 1000 characters`);
    }
    request.finish(response);
    return { ok: true };
  }

  revoke(coreId: string): void {
    this.routes.delete(coreId);
    for (const request of this.pending.values()) if (request.coreId === coreId) request.finish(refused('machine permission revoked'));
  }

  disconnect(connectionId: string): void {
    for (const [coreId, routes] of this.routes) {
      routes.delete(connectionId);
      if (!routes.size) this.routes.delete(coreId);
    }
    for (const request of this.pending.values()) if (request.connectionId === connectionId) request.finish(unavailable('owner app connection closed'));
  }

  close(): void {
    this.routes.clear();
    for (const request of this.pending.values()) request.finish(unavailable('the core is stopping'));
  }
}

/**
 * One request to a peer outside any group: an owner's machine or a contact.
 * `attempt(null)` asks on the bridge, `attempt(url)` at an address. A contact
 * this core dials is asked on the link it holds open (`link`) and, when the
 * link does not carry the request (gone silent, or cut since), at its
 * address. A contact this core hosts has no address to ask.
 */
export async function askContact<T>(peer: { name: string; url: string; viaClient?: boolean }, contact: boolean, link: boolean, attempt: (url: string | null) => Promise<T>): Promise<T> {
  if (!link && !peer.viaClient) return attempt(peer.url);
  try { return await attempt(null); }
  catch (error) {
    // The bridge words its failures for an owner's app; a hosted contact's route is its own link.
    if (contact && peer.viaClient && error instanceof RpcFailure && error.code === RpcErrorCode.Unavailable) throw unavailable(`${peer.name} did not answer on its link to this machine; its core dials again by itself`);
    // A signed hold or quota refusal came over the link: the address would only hear it again.
    if (!contact || peer.viaClient || !link || error instanceof PeerHeld || error instanceof PeerBusy) throw error;
    return attempt(peer.url);
  }
}

/**
 * One request to a member of this core's group: its addresses (`firstAnswer`),
 * then `attempt(null)`, the owner app's relay, as a last try while `relays()`.
 * Once `signal` aborts, the attempts stopped for that reason and the relay is
 * not asked in their place. `moving`: a thread move, which waits out a signed
 * quota refusal (`threads/move-machine.ts`), so that refusal is kept from
 * whichever route heard it and never spent again through the relay. A signed
 * handover hold (`PeerHeld`) is kept the same way for every request.
 */
export async function askMember<T>(routes: readonly string[], moving: boolean, relays: () => boolean, attempt: (url: string | null) => Promise<T>, signal?: AbortSignal): Promise<T> {
  try { return await firstAnswer(routes, attempt); }
  catch (error) {
    signal?.throwIfAborted();
    const errors = error instanceof AggregateError ? error.errors : [error];
    const direct = errors.find(reason => reason instanceof PeerHeld) ?? (moving ? errors.find(reason => reason instanceof PeerBusy) : undefined) ?? errors[0] ?? new Error('peer unreachable');
    if (!relays() || direct instanceof PeerHeld || (moving && direct instanceof PeerBusy)) throw direct;
    // When the relay fails too, why the addresses did comes first, or the relay's word hides it.
    try { return await attempt(null); }
    catch (relayed) {
      if (relayed instanceof PeerHeld || (moving && relayed instanceof PeerBusy)) throw relayed;
      const both = `${messageOf(direct)}; through the owner app: ${messageOf(relayed)}`;
      throw relayed instanceof RpcFailure ? new RpcFailure(relayed.code, both, relayed.data) : new Error(both, { cause: relayed });
    }
  }
}
