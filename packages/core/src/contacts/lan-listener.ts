/*
 * The private listener a local network contact dials (`lan.ts`): what an
 * invitation would name now, or why none can be made, and the wait that opens
 * it before a link names it. `ContactsStore` keeps the counts that say when it
 * is wanted; the group opens and closes it (`group.ts`).
 */
import type { ContactLanState } from '@boite/contracts';
import type { Core } from '../core.ts';
import { unavailable } from '../errors.ts';
import { lanRefusal } from './lan.ts';
import type { ContactStore } from './store.ts';

/** A LAN-only policy change leaves Tailscale and Funnel links alone. */
export function refreshLanLinks(core: Core, store: ContactStore): void {
  if (!store.started || store.isClosed) return;
  store.relisten(true);
  for (const contact of store.list()) {
    if (!contact.lan) continue;
    if (core.policy.networkOff('lan')) store.unlink(contact.coreId);
    else if (contact.role === 'guest') store.dial(contact);
  }
  store.changed();
}

/** What a local network invitation would name now, or why none can be made. */
export function lanState(core: Core): ContactLanState {
  if (core.policy.networkOff('lan')) return { url: null, blocked: 'policy' };
  if (core.network.contactsLanAllowed?.() !== true) return { url: null, blocked: 'bound' };
  const port = core.boundEndpoint().port;
  const open = core.group.contactsLan();
  if (open.length > 0) return { url: `http://${open[0]}:${port}`, blocked: null };
  const seen = core.group.lan.peek();
  if (seen.closed) return { url: null, blocked: 'firewall' };
  if (seen.addresses.length === 0) return { url: null, blocked: 'none' };
  return { url: `http://${seen.addresses[0]}:${port}`, blocked: null };
}

/** The private origin a local network guest dials now, while the listener answers there; null otherwise. */
export function lanListening(core: Core): string | null {
  const open = core.group.contactsLan();
  return open.length > 0 ? `http://${open[0]}:${core.boundEndpoint().port}` : null;
}

/**
 * Opens the private listener (Windows reads its firewall first) and names it, or refuses with the reason.
 * `relisten` tells the group what the store wants now; the caller holds the listener wanted meanwhile.
 */
export async function lanOrigin(core: Core, relisten: (force: boolean) => void): Promise<string> {
  const blocked = lanState(core).blocked;
  if (blocked === 'policy' || blocked === 'bound') throw unavailable(lanRefusal(blocked));
  relisten(true);
  await core.group.lan.settled();
  relisten(true);
  const url = lanListening(core);
  if (url !== null) return url;
  const state = lanState(core);
  if (state.blocked !== null) throw unavailable(lanRefusal(state.blocked));
  throw unavailable(`contacts.invite: could not listen on ${state.url ?? 'the local network'}; see the log, then invite again`);
}

/** Local network invitations being made: the private listener opens before their link names it. */
export class LanHolds {
  #count = 0;
  get held(): boolean { return this.#count > 0; }
  /** Keeps the private listener wanted; the returned function lets it go, once. */
  hold(): () => void {
    this.#count += 1;
    let held = true;
    return () => { if (held) { held = false; this.#count -= 1; } };
  }
}
