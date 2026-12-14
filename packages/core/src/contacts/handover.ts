import type { ContactGrant, CoordinationPeer } from '@boite/contracts';
import { text } from '../coordination-letter.ts';
import { PeerRefusal } from '../coordination-wire.ts';
import type { Core } from '../core.ts';
import { invalidParams, refused } from '../errors.ts';
import { checkBox } from '../group/seal.ts';
import { checkSigningKey } from './invite.ts';
import { memberLocalThreadId } from './member-address.ts';
import type { StoredRequest } from './requests.ts';
import type { StoredContact } from './store.ts';

/** A merge into an independent link tracks retries but never gives the sender ownership of that link. */
export interface Handed {
  coreId: string;
  from: string;
  admission: number;
  mergedInto?: number;
  mergeId?: string;
  followed?: true;
  relationIds?: string[];
  waiting?: { since: number; last?: number; answer: string[]; cancel: string[]; close: string[] };
  grants?: (ContactGrant & { independent?: true })[];
}

const HANDED = 'contacts:handed';
export const hands = (core: Core) => (core.journal.getSetting(HANDED) as Handed[] | undefined) ?? [];
export function saveHands(core: Core, records: Handed[]) {
  core.journal.setSetting(HANDED, records.slice(-256));
}

export interface MoveOffer { prepare?: unknown; moved?: unknown }

/** A second link is not a receipt. Keep the member as sole sender until the outside contact has switched identities. */
export async function prepareMerge(core: Core, from: string, contact: StoredContact, held: StoredContact, offer: MoveOffer, requests: StoredRequest[], relations: { id: string }[]): Promise<Handed> {
  const { coreId, addedAt: admission } = contact;
  const records = hands(core);
  let hand = records.find(item => item.coreId === coreId && item.from === from &&
    item.admission === admission && (item.mergedInto ?? admission) === held.addedAt);
  if (offer.moved !== undefined && offer.moved !== hand?.mergeId) throw refused('contact.hand: the merge changed');
  if (hand && (hand.mergedInto === undefined || hand.followed)) return hand;
  const retry = !!hand?.mergeId;
  if (!hand) {
    hand = { coreId, from, admission, mergedInto: held.addedAt };
    records.push(hand);
  }
  hand.mergeId ??= crypto.randomUUID();
  if (offer.prepare === true) {
    // The contact can switch to this link before the member returns with the receipt.
    hand.waiting = {
      since: hand.waiting?.since ?? Date.now(), // A retry refreshes the ids, never the overall deadline.
      last: Date.now(),
      answer: requests.filter(row => row.direction === 'out').map(row => row.id),
      cancel: requests.flatMap(row => row.direction === 'in' && typeof row.remoteId === 'string' ? [row.remoteId] : []),
      close: relations.map(row => row.id),
    };
  }
  saveHands(core, records);
  const canCheck = held.capabilities?.moveCheck === 1 || contact.capabilities?.moveCheck === 1;
  if (offer.moved === hand.mergeId || (retry && canCheck && await checkMove(core, coreId, hand.mergeId))) hand.followed = true;
  return hand;
}

/**
 * A held item no longer blocks a current contact's queue, and an older
 * contact's first held id proves the move, so the hold lasts as long as a
 * contact's queued work does: a member asleep after the move still commits
 * later without the contact losing a decision.
 */
export const HANDOVER_HOLD_MS = 7 * 24 * 60 * 60_000;
/**
 * An older contact (no `moveCheck`, so no `PeerHeld`) stops its whole queue on
 * a 503: it is held only while the member keeps preparing, and its first held
 * id proves the move for the member's next retry.
 */
export const OLDER_HOLD_MS = 15 * 60_000;

/** The prepared hands of this contact's current admission still waiting for their commit. */
export function pendingHands(core: Core, coreId: string): Handed[] {
  const held = core.contacts.find(coreId);
  if (!held) return [];
  const now = Date.now();
  const current = held.capabilities?.moveCheck === 1;
  return preparedHands(core, coreId).filter(hand => hand.waiting!.since > now - HANDOVER_HOLD_MS &&
    (current || (hand.waiting!.last ?? hand.waiting!.since) > now - OLDER_HOLD_MS));
}

/** The prepared hands of this contact's current admission from a member still in the group, held or not. */
function preparedHands(core: Core, coreId: string): Handed[] {
  const held = core.contacts.find(coreId);
  if (!held) return [];
  return hands(core).filter(hand => hand.coreId === coreId && hand.mergedInto === held.addedAt && hand.waiting !== undefined &&
    core.group.peers().some(peer => peer.coreId === hand.from));
}

/**
 * A letter or receipt the host would refuse waits while a hand is pending: the
 * contact re-keyed it to this host, but the member's grants and relations
 * behind its target (the member's, this host's or another member's thread)
 * arrive only with the commit. A letter to the member's thread at its address
 * here proves the contact followed, like a held decision.
 */
export function heldLetter(core: Core, coreId: string, operation: string, payload: unknown): boolean {
  if (operation !== 'deliver' && operation !== 'receipt') return false;
  const pending = pendingHands(core, coreId);
  const thread = operation === 'deliver' ? (payload as { to?: { threadId?: unknown } } | null)?.to?.threadId : undefined;
  for (const hand of preparedHands(core, coreId)) if (typeof thread === 'string' && memberLocalThreadId(hand.from, thread) !== null) followed(core, hand);
  return pending.length > 0;
}

/**
 * Only an unknown decision for this admission's prepared snapshot needs to wait.
 * It came over the host's own link under the host's identity, so it also proves
 * the contact followed: the member's next hand commits even when an older
 * contact cannot answer `contact.move { check }`.
 */
export function awaitingImport(core: Core, coreId: string, operation: string, payload: unknown): boolean {
  const kind = operation === 'contact.answer' ? 'answer' : operation === 'contact.cancel' ? 'cancel' : operation === 'contact.relation' ? 'close' : null;
  if (!kind) return false;
  const id = (payload as { id?: unknown } | null)?.id;
  if (typeof id !== 'string') return false;
  // A late id still proves the move after the hold ended, though the host no longer holds it.
  const hand = preparedHands(core, coreId).find(row => row.waiting![kind].includes(id));
  if (!hand) return false;
  const known = kind === 'close' ? core.contacts.relations.of(coreId).some(row => row.id === id)
    : core.contacts.requests.list().some(row => row.coreId === coreId &&
      (kind === 'answer' ? row.direction === 'out' && row.id === id : row.direction === 'in' && row.remoteId === id));
  if (known) return false;
  followed(core, hand);
  return pendingHands(core, coreId).some(row => row.mergeId === hand.mergeId && row.from === hand.from);
}

/** The member's next hand commits: the contact spoke to this host under the identity it took over. */
function followed(core: Core, hand: Handed): void {
  const records = hands(core);
  const stored = records.find(row => row.coreId === hand.coreId && row.from === hand.from && row.admission === hand.admission && row.mergeId === hand.mergeId);
  if (stored && !stored.followed) { stored.followed = true; saveHands(core, records); }
}

/** Recover a lost move reply over the host's own authenticated link. */
async function checkMove(core: Core, coreId: string, id: string): Promise<boolean> {
  const peer = core.contacts.peers().find(row => row.coreId === coreId && !core.contacts.isRelayPeer(row));
  if (!peer || core.contacts.linkOf(coreId) !== 'connected') return false;
  try {
    const reply = await core.coordination.request(peer, 'contact.move', { check: id }) as { confirmed?: boolean };
    return reply?.confirmed === true;
  } catch { return false; }
}

/** A re-grant is a distinct owner decision even when the wall clock repeats or goes backwards. */
export function nextGrantTime(core: Core): number {
  const key = 'contacts:last-grant';
  const next = Math.max(Date.now(), ((core.journal.getSetting(key) as number | undefined) ?? 0) + 1);
  core.journal.setSetting(key, next);
  return next;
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
    } else if (!kept) {
      // A repeated snapshot stays revoked. A new owner grant has a new timestamp.
      if (grant.grantedAt !== previous.grantedAt) grants.push(grant);
    } else if (previous.independent || kept.grantedAt !== previous.grantedAt) {
      return { ...grant, independent: true };
    } else {
      if (kept.readThreads === previous.readThreads) kept.readThreads = grant.readThreads;
      kept.grantedAt = grant.grantedAt;
    }
    return grant;
  });
  return grants;
}

/** The member can repeat a confirmed commit even if the contact cannot answer receipt checks. */
const COMMITS = 'contacts:move-commits';
interface Commit { coreId: string; addedAt: number; host: string; id: string }
const commits = (core: Core) => (core.journal.getSetting(COMMITS) as Commit[] | undefined) ?? [];

export function rememberCommit(core: Core, contact: StoredContact, host: string, id: string): void {
  const { coreId, addedAt } = contact;
  const kept = commits(core).filter(entry => entry.coreId !== coreId);
  core.journal.setSetting(COMMITS, [...kept, { coreId, addedAt, host, id }].slice(-256));
}

export function forgetCommit(core: Core, coreId: string): void {
  const kept = commits(core).filter(entry => entry.coreId !== coreId);
  if (kept.length !== commits(core).length) core.journal.setSetting(COMMITS, kept);
}

export interface HandAnswer { card?: unknown; signature?: unknown; held?: unknown; linked?: unknown; seat?: unknown; inbox?: string; mergeId?: string }

/** Send a hand. A host that lost the merge a kept commit names (the contact was removed and admitted again there) gets a fresh prepare next. */
export async function offerHand(core: Core, host: CoordinationPeer, offer: object, coreId: string, confirmed: string | undefined): Promise<HandAnswer | null> {
  const changed = () => { forgetCommit(core, coreId); return refused('contact.hand: the merge changed'); };
  let answer: HandAnswer | null;
  try { answer = await core.coordination.request(host, 'contact.hand', offer) as HandAnswer | null; }
  catch (error) { throw confirmed && error instanceof PeerRefusal && error.message.includes('the merge changed') ? changed() : error; }
  if (confirmed && (!answer?.held || answer.mergeId !== confirmed)) throw changed();
  return answer;
}

export function pendingCommit(core: Core, contact: StoredContact, host: string): string | undefined {
  return commits(core).find(row => row.coreId === contact.coreId && row.addedAt === contact.addedAt && row.host === host)?.id;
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
