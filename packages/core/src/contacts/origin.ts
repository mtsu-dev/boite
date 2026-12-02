/*
 * Where a guest dials its host, kept right after the join. The host tells its
 * guests its origins on every sync, from the same sources an invitation uses:
 * a host that took another tailnet name, or moved its data to another machine
 * while the link held, is dialed there next time. A link already broken cannot
 * carry that: the owner gives the guest the new origin (`contacts.update`).
 */
import { refused } from '../errors.ts';
import { checkTailnetName, contactUrl } from './invite.ts';

/** What a host's `contact.sync` says of where it answers: `url` on its tailnet, `internet` on Funnel while that is mounted. */
export interface HostOrigin { url?: string; internet?: string }

/** This core's origins as a host, those it can name now: none on a machine off the tailnet with Funnel down. */
export async function hostOrigin(store: { selfUrl: (share: boolean, fresh?: boolean) => Promise<string>; publicUrl: () => string | null }): Promise<HostOrigin> {
  const url = await store.selfUrl(false, false).catch(() => null);
  const internet = store.publicUrl();
  return { ...(url ? { url } : {}), ...(internet ? { internet } : {}) };
}

/**
 * The origin its host announced for a guest that dials `current`, or undefined
 * when it named none. It stays on the same road: a guest that dials Funnel
 * (https) takes the host's Funnel origin, any other its tailnet one. An origin
 * this core would not dial is ignored: the rest of the sync stands. The store
 * takes it only when it differs from the last one announced, so the owner's
 * repair holds until the host names yet another origin.
 */
export function announcedOrigin(current: string | undefined, raw: unknown): string | undefined {
  if (current === undefined || !raw || typeof raw !== 'object') return undefined;
  const origin = raw as { url?: unknown; internet?: unknown };
  const wanted = current.startsWith('https:') ? origin.internet : origin.url;
  if (wanted === undefined) return undefined;
  let url: string;
  try { url = contactUrl(wanted, 'sync.origin'); } catch { return undefined; }
  return url;
}

/** A host keeps no origin for its guest: only the guest can be told where its host answers. */
export const dialsThisCore = () => refused('url: this contact dials this core, which keeps no address for it; change it on the contact\'s side', { field: 'url' });

/** The origin the owner gives a contact this core dials, checked as an invitation's (`join.ts`); refused for a contact that dials this core. */
export async function repairedOrigin(role: 'host' | 'guest', raw: unknown): Promise<string> {
  if (role !== 'guest') throw dialsThisCore();
  const url = contactUrl(raw, 'url');
  await checkTailnetName(url, 'url');
  return url;
}
