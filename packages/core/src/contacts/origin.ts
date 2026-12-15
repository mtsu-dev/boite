/*
 * Where a guest dials its host, kept right after the join. The host tells its
 * guests its origins on every sync, from the same sources an invitation uses:
 * a host that took another tailnet name, or moved its data to another machine
 * while the link held, is dialed there next time. A link already broken cannot
 * carry that: the owner gives the guest the new origin (`contacts.update`).
 */
import { refused } from '../errors.ts';
import { checkTailnetName, contactUrl } from './invite.ts';
import { isLanOrigin, lanOrigin } from './lan.ts';

/**
 * What a host's `contact.sync` says of where it answers: `url` on its tailnet, `internet` on Funnel while that is mounted,
 * `lan` on its private network while that listener is open, told to a guest that joined there only.
 */
export interface HostOrigin { url?: string; internet?: string; lan?: string }

/** This core's origins as a host, those it can name now: none on a machine off the tailnet with Funnel down. `lan`: for a local network guest. */
export async function hostOrigin(store: { selfUrl: (share: boolean, fresh?: boolean) => Promise<string>; publicUrl: () => string | null; lanListening: () => string | null }, lan = false): Promise<HostOrigin> {
  const url = await store.selfUrl(false, false).catch(() => null);
  const internet = store.publicUrl();
  const local = lan ? store.lanListening() : null;
  return { ...(url ? { url } : {}), ...(internet ? { internet } : {}), ...(local ? { lan: local } : {}) };
}

type OriginSource = Parameters<typeof hostOrigin>[0];

/** The origins each guest heard last on a sync, so a host retells only those that changed since. */
export class OriginsTold {
  readonly #told = new Map<string, string>();
  told(coreId: string, origin: HostOrigin): void { this.#told.set(coreId, JSON.stringify(origin)); }
  forget(coreId: string): void { this.#told.delete(coreId); }

  /** Of the linked `guests` that heard an origin already, those whose origins changed since (a local network guest's include its private one). */
  async stale(store: OriginSource, guests: readonly { coreId: string; lan?: true }[]): Promise<string[]> {
    const told = guests.filter(guest => this.#told.has(guest.coreId));
    if (told.length === 0) return [];
    const now = JSON.stringify(await hostOrigin(store));
    const local = told.some(guest => guest.lan === true) ? JSON.stringify(await hostOrigin(store, true)) : now;
    return told.filter(guest => this.#told.get(guest.coreId) !== (guest.lan === true ? local : now)).map(guest => guest.coreId);
  }
}

/**
 * The origin its host announced for a guest that dials `current`, or undefined
 * when it named none. It stays on the same road: a guest that dials Funnel
 * (https) takes the host's Funnel origin, any other its tailnet one. An origin
 * this core would not dial is ignored: the rest of the sync stands. The store
 * takes it only when it differs from the last one announced, so the owner's
 * repair holds until the host names yet another origin.
 */
export function announcedOrigin(current: string | undefined, raw: unknown, lan = false): string | undefined {
  if (current === undefined || !raw || typeof raw !== 'object') return undefined;
  const origin = raw as { url?: unknown; internet?: unknown; lan?: unknown };
  // A guest that joined on the local network stays there while it dials a private address: never moved onto one otherwise.
  const local = lan && isLanOrigin(current);
  const wanted = local ? origin.lan : current.startsWith('https:') ? origin.internet : origin.url;
  if (wanted === undefined) return undefined;
  let url: string;
  try { url = local ? lanOrigin(wanted, 'sync.origin') : contactUrl(wanted, 'sync.origin'); } catch { return undefined; }
  return url;
}

/** A host keeps no origin for its guest: only the guest can be told where its host answers. */
export const dialsThisCore = () => refused('url: this contact dials this core, which keeps no address for it; change it on the contact\'s side', { field: 'url' });

/**
 * The origin the owner gives a contact this core dials, checked as an invitation's (`join.ts`); refused for a contact
 * that dials this core. A private address only for a contact that joined on the local network (`lan`), and only
 * inside this machine's own network; `lan` in the answer says whether it still dials one.
 */
export async function repairedOrigin(role: 'host' | 'guest', raw: unknown, lan = false): Promise<{ url: string; lan: boolean }> {
  if (role !== 'guest') throw dialsThisCore();
  const local = lan && typeof raw === 'string' && isLanOrigin(raw.trim());
  const url = local ? lanOrigin(raw.trim(), 'url') : contactUrl(raw, 'url');
  await checkTailnetName(url, 'url');
  return { url, lan: local };
}
