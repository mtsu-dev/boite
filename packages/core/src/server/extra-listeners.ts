/*
 * The listeners a grouped core opens beside its main one, on the same port:
 * its tailnet address, and its private LAN addresses so a phone or a computer
 * on the same Wi-Fi reaches it without Tailscale (`group/lan.ts` says which).
 * One listener per address, opened and closed as the wanted set changes; an
 * address that cannot be bound is said once and skipped, the others stay.
 * A private address opened for a local network contact alone answers the
 * contact routes only (`contacts/lan.ts`), until the group wants it too.
 */

import type { ExtraAddresses, ExtraReach, NetworkSink } from '../group/addresses.ts';

export interface Closable { stop(force: boolean): unknown }

export interface ExtraNetworkOptions<S extends Closable> {
  /** The address the main listener bound. */
  host: string;
  port: number;
  /**
   * Whether this core may open anything beside its main listener: `main` says
   * so unless `--host` or `--lan` chose the address; a test core never does.
   */
  enabled: boolean;
  policy: { networkOff(item: 'lan' | 'groups' | 'contacts'): boolean };
  /** `contactsOnly`: read at each request; true while the listener is there for a local network contact alone. */
  serve(host: string, port: number, contactsOnly?: () => boolean): S;
  log(level: 'info' | 'warn', message: string): void;
  stopping(): boolean;
}

const NOTHING: ExtraReach = { tailnet: false, lan: [] };

/** Listeners for the set of extra addresses a group asks for. */
export class ExtraListeners<S extends Closable> {
  readonly #open = new Map<string, S>();
  /** Addresses that failed to bind, said once until they leave the set or bind. */
  readonly #refused = new Set<string>();
  /** Addresses wanted for local network contacts alone: their listeners answer the contact routes only. */
  #contactsOnly: ReadonlySet<string> = new Set();

  constructor(private readonly options: Pick<ExtraNetworkOptions<S>, 'port' | 'serve' | 'log'>) {}

  /**
   * Keeps one listener per address of `wanted` and none other; answers the addresses that listen. Those of
   * `contactsOnly` answer the contact routes alone: the restriction is read at each request, so an address the
   * group wants too opens up to it without a new bind, and closes again when the group leaves.
   */
  set(wanted: readonly string[], contactsOnly: ReadonlySet<string> = new Set()): Set<string> {
    const keep = new Set(wanted);
    this.#contactsOnly = contactsOnly;
    for (const [address, server] of this.#open) {
      if (keep.has(address)) continue;
      // As for the main listener: `stop()` never resolves once a socket was upgraded.
      void server.stop(true);
      this.#open.delete(address);
    }
    for (const address of this.#refused) if (!keep.has(address)) this.#refused.delete(address);
    for (const address of keep) {
      if (this.#open.has(address)) continue;
      try {
        this.#open.set(address, this.options.serve(address, this.options.port, () => this.#contactsOnly.has(address)));
        this.#refused.delete(address);
        this.options.log('info', contactsOnly.has(address)
          ? `listening on ${address}:${this.options.port} too, for contacts on the local network (contact routes only)`
          : `listening on ${address}:${this.options.port} too, for the machines and devices of this core's group`);
      } catch (error) {
        // Asked again at every tick while the address stays unusable: say it once.
        if (!this.#refused.has(address)) this.options.log('warn', `could not listen on ${address}:${this.options.port} for ${contactsOnly.has(address) ? 'contacts on the local network' : 'the group'}: ${error instanceof Error ? error.message : String(error)}`);
        this.#refused.add(address);
      }
    }
    return new Set(this.#open.keys());
  }

  close(): void {
    this.set([]);
  }
}

/**
 * What the server can do for the group: answer on its tailnet address, and on
 * its private LAN ones. A core bound everywhere already answers on all of
 * them through its main listener and opens nothing.
 */
export function extraNetwork<S extends Closable>(options: ExtraNetworkOptions<S>): NetworkSink & { close(): void } {
  const listeners = new ExtraListeners(options);
  const { host, enabled, policy } = options;
  const everywhere = host === '0.0.0.0' || host === '::';
  const lanAllowed = (): boolean => enabled && !everywhere && !options.stopping() && !policy.networkOff('lan') && !policy.networkOff('groups');
  // Bound everywhere, the main listener answers a local network contact already; `--host` elsewhere or a test core never does.
  const contactsLanAllowed = (): boolean => enabled && !options.stopping() && !policy.networkOff('lan') && !policy.networkOff('contacts');
  return {
    lanAllowed,
    contactsLanAllowed,
    also(wanted: ExtraAddresses): ExtraReach {
      if (options.stopping()) return NOTHING;
      const { tailnet } = wanted;
      // An admin policy without groups leaves nothing for the group to reach.
      const extraTailnet = tailnet !== null && !everywhere && tailnet !== host && enabled && !policy.networkOff('groups');
      const lan = lanAllowed() ? wanted.lan.filter((address) => address !== host) : [];
      const contacts = contactsLanAllowed() ? (wanted.contacts ?? []) : [];
      // A listener of their own only where neither the main one nor the group's answers already.
      const contactsOnly = everywhere ? [] : contacts.filter((address) => address !== host && !lan.includes(address));
      const open = listeners.set([...(extraTailnet ? [tailnet] : []), ...lan, ...contactsOnly], new Set(contactsOnly));
      return {
        tailnet: tailnet !== null && (everywhere || tailnet === host || open.has(tailnet)),
        lan: lan.filter((address) => open.has(address)),
        ...(wanted.contacts === undefined ? {} : { contacts: contacts.filter((address) => everywhere || address === host || open.has(address)) }),
      };
    },
    close: () => listeners.close(),
  };
}
