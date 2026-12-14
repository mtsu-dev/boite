import type { ContactGrant } from '@boite/contracts';
import { text } from '../coordination-letter.ts';
import type { Core } from '../core.ts';
import { invalidParams } from '../errors.ts';
import { checkBox } from '../group/seal.ts';
import { checkSigningKey } from './invite.ts';
import type { StoredContact } from './store.ts';

/** A merge into an independent link tracks retries but never gives the sender ownership of that link. */
export interface Handed {
  coreId: string;
  from: string;
  admission: number;
  mergedInto?: number;
  mergeId?: string;
  relationIds?: string[];
  grants?: (ContactGrant & { independent?: true })[];
}

/** Reconcile only the grants this hand supplied. A missing grant on the host stays revoked on replay. */
export function mergeGrants(hand: Handed, current: ContactGrant[], offered: ContactGrant[]): ContactGrant[] {
  const same = (grant: ContactGrant) => (other: ContactGrant) => grant.machine === other.machine && grant.projectId === other.projectId;
  const before = hand.grants ?? [];
  const grants = current.filter(grant => {
    const previous = before.find(same(grant));
    return !previous || previous.independent || previous.grantedAt !== grant.grantedAt || offered.some(same(grant));
  });
  hand.grants = offered.map(grant => {
    const previous = before.find(same(grant));
    const kept = grants.find(same(grant));
    if (!previous) {
      if (kept) return { ...grant, independent: true };
      grants.push(grant);
    } else if (previous.independent || (kept && kept.grantedAt !== previous.grantedAt)) {
      return { ...grant, independent: true };
    } else if (kept) {
      if (kept.readThreads === previous.readThreads) kept.readThreads = grant.readThreads;
      kept.grantedAt = grant.grantedAt;
    }
    return grant;
  });
  return grants;
}

/** On the outside contact, a move receipt belongs to the existing host link that absorbed the old identity. */
const RECEIPTS = 'contacts:move-receipts';
interface Receipt { id: string; coreId: string; addedAt: number }
const receipts = (core: Core) => (core.journal.getSetting(RECEIPTS) as Receipt[] | undefined) ?? [];

export function rememberMove(core: Core, host: StoredContact, id: string): void {
  const receipt = { id, coreId: host.coreId, addedAt: host.addedAt };
  core.journal.setSetting(RECEIPTS, [...receipts(core), receipt].slice(-256));
}

export function confirmedMove(core: Core, host: StoredContact, id: string): boolean {
  return receipts(core).some(row => row.coreId === host.coreId && row.addedAt === host.addedAt && row.id === id);
}

export function handedContact(self: string, value: Partial<StoredContact> | undefined, from: string): StoredContact {
  if (!value || typeof value !== 'object') throw invalidParams('hand.contact: expected a contact');
  const { publicKey, coreId } = checkSigningKey(value.publicKey, value.coreId, 'hand.contact');
  if (!Array.isArray(value.grants) || value.grants.length > 256 || !Array.isArray(value.offers) || value.offers.length > 256) throw invalidParams('hand.contact: expected up to 256 grants and offers');
  const grants = value.grants.map((grant, index) => {
    const projectId = text(grant?.projectId, `hand.contact.grants[${index}].projectId`, 128);
    const machine = grant.machine === undefined ? from : text(grant.machine, `hand.contact.grants[${index}].machine`, 100);
    const kept = { projectId, readThreads: grant.readThreads === true, grantedAt: Number.isSafeInteger(grant.grantedAt) ? grant.grantedAt : Date.now() };
    // A project of this host stops being relayed: it is its own now.
    return machine === self ? kept : { ...kept, machine, name: text(grant.name ?? projectId, `hand.contact.grants[${index}].name`, 200) };
  });
  const name = text(value.name, 'hand.contact.name', 100);
  return {
    coreId, name, machine: text(value.machine ?? name, 'hand.contact.machine', 100), fingerprint: '', role: 'host', trusted: value.trusted === true, grants, offers: value.offers,
    lastSeenAt: null, addedAt: Number.isSafeInteger(value.addedAt) ? value.addedAt! : Date.now(), publicKey, box: checkBox(value.box, 'hand.contact.box'),
    ...(value.capabilities ? { capabilities: value.capabilities } : {}), ...(value.bot ? { bot: value.bot } : {}), ...(typeof value.group === 'string' ? { group: value.group } : {}),
  };
}
