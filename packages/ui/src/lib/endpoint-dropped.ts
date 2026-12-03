// Owns shared dropped-group marks and their reconciliation between windows.
import { withoutTrailingSlashes } from '@boite/contracts';

export const DROPPED_STORAGE_KEY = 'boite.group.dropped';
const DROPPED_MAX = 256;
/** Machines remembered as dropped. A removal is never forgotten to make room: past this, nothing a group brings is reached by itself. */
const DROPPED_MEMBERS_MAX = 2048;
/**
 * How long a mark stands against every machine speaking for the group still listing that machine. A roster
 * lagging behind a removal catches up within minutes. Past this, the roster is the word on who is in the group:
 * a mark no admission outranks (an entry saved without one is dropped at the highest there is) would otherwise
 * hide a machine that came back for as long as this device lives. The machine itself still has the last word on
 * what it lets in.
 */
export const DROPPED_HOLD_MS = 10 * 60_000;

/** `group`: the group that dropped the machine at that address, when known. Admissions count apart in each group. */
interface Dropped { at: number; epoch: number; group?: string }

/** What this window knows was dropped: what it read or wrote, less what it cleared itself. */
const known = new Map<string, Dropped>();

/** Address to when the group dropped the machine there, and which admission of it that was. */
export function droppedAddresses(): Record<string, Dropped> {
  try {
    const raw = window.localStorage.getItem(DROPPED_STORAGE_KEY);
    // Storage emptied: nothing is left for this window to put back.
    if (raw === null) known.clear();
    const parsed: unknown = JSON.parse(raw ?? '{}');
    if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return {};
    return Object.fromEntries(Object.entries(parsed as Record<string, Partial<Dropped> | null>)
      .filter((entry): entry is [string, Dropped] => typeof entry[1]?.at === 'number' && typeof entry[1].epoch === 'number'
        && (entry[1].group === undefined || typeof entry[1].group === 'string')));
  } catch {
    return {};
  }
}

function writeDropped(marks: Record<string, Dropped>): void {
  const entries = Object.entries(marks);
  // Addresses make room for newer ones: what was saved for an old one is long gone. Machines do not.
  const members = entries.filter(([key]) => key.startsWith('member ')).slice(0, DROPPED_MEMBERS_MAX);
  const addresses = entries.filter(([key]) => !key.startsWith('member ')).slice(-DROPPED_MAX);
  try {
    window.localStorage.setItem(DROPPED_STORAGE_KEY, JSON.stringify(Object.fromEntries([...members, ...addresses])));
  } catch {
    /* a browser that refuses storage still runs for this session */
  }
}

/**
 * Windows share the record without a lock: two that write at the same instant
 * each start from what they had read, and the later one erases or lowers what
 * the other recorded. A window that hears the record change puts back what it
 * knew. A lower admission is raised again. A machine's mark that went is
 * restored: when a later admission cleared it, that admission is past the mark
 * anyway. One past `DROPPED_HOLD_MS` is not: the group links ended it, and
 * putting it back would have two windows rewrite it without end. An address
 * that went stays gone, since a pairing made by hand clears it and putting it
 * back would hide that machine.
 */
export function keepDropped(): void {
  const now = droppedAddresses();
  const back: Record<string, Dropped> = {};
  for (const [key, was] of known) {
    const mark = now[key];
    if (mark === undefined && (!key.startsWith('member ') || Date.now() - was.at >= DROPPED_HOLD_MS)) known.delete(key);
    // Another group's mark written since is a later drop, not a lowered one: it stays.
    else if (mark === undefined || (mark.group === was.group && mark.epoch < was.epoch)) back[key] = { ...was, at: Math.max(was.at, mark?.at ?? 0) };
  }
  for (const [key, mark] of Object.entries({ ...now, ...back })) known.set(key, mark);
  if (Object.keys(back).length > 0) writeDropped({ ...now, ...back });
}

/**
 * The addresses of machines a group brought and then dropped, shared by every
 * window. Nothing saved for one is read again, whichever window left it and
 * wherever it sits, and no ticket is asked for it on the word of a member that
 * still lists the admission that was dropped. It ends when a new key is
 * issued for that address: by a pairing made by hand, or by the group having
 * admitted the machine again. The group links also end one past `DROPPED_HOLD_MS`
 * once every machine speaking for the group lists that machine.
 */
export function setDropped(url: string, epoch: number | null, group?: string): void {
  setMark(withoutTrailingSlashes(url), epoch, group);
}

/** The same machine under every address it gives: a drop heard for one of them holds for the others. */
export function memberKey(groupId: string, coreId: string): string {
  return `member ${groupId} ${coreId}`;
}

export function setMark(target: string, epoch: number | null, group?: string): void {
  const { [target]: was, ...rest } = droppedAddresses();
  if (epoch === null) {
    known.delete(target);
    if (was !== undefined) writeDropped(rest);
    return;
  }
  // A window that knew an older admission must not lower what another one recorded: the highest admission dropped stays. Only the same
  // group's: another group's drop there is a later one, of admissions counted apart.
  const same = (other: Dropped | undefined): number => (other !== undefined && other.group === group ? other.epoch : epoch);
  const mark: Dropped = { at: Date.now(), epoch: Math.max(same(was), same(known.get(target)), epoch), ...(group === undefined ? {} : { group }) };
  known.set(target, mark);
  writeDropped({ ...rest, [target]: mark });
}

/**
 * Whether the group dropped the machine at this address and nothing brought it
 * back. With `epoch`, the admission a member lists for it now: a later one
 * than the one dropped means the machine was admitted again, and is not dropped.
 * With `group`, the group that admission is of: another group's drop there does not count, one with no group known does.
 */
export function isDropped(url: string, epoch?: number, group?: string): boolean {
  const mark = droppedAddresses()[withoutTrailingSlashes(url)];
  return mark !== undefined && (group === undefined || mark.group === undefined || mark.group === group) && (epoch === undefined || epoch <= mark.epoch);
}

/**
 * Whether the address was dropped after `began`. A ticket exchange that began
 * before the drop and ends after it is for a machine that has left since: its
 * key is not kept, and does not bring the address back. With `epoch`, only a
 * drop of that admission or a later one counts; a key with none known, any.
 */
export function droppedSince(url: string, began: number, member?: { coreId?: string; groupId?: string; epoch?: number }): boolean {
  const marks = droppedAddresses();
  const of = member?.coreId !== undefined && member.groupId !== undefined ? marks[memberKey(member.groupId, member.coreId)] : undefined;
  return [marks[withoutTrailingSlashes(url)], of].some((mark) => mark !== undefined && mark.at >= began && (member?.epoch === undefined || member.epoch <= mark.epoch));
}

/**
 * Whether the group dropped this machine, whatever address it is reached at.
 * With `epoch`, the admission a member lists for it now: a later one than the
 * one dropped is the machine admitted again.
 */
export function isMemberDropped(groupId: string | undefined, coreId: string | undefined, epoch?: number): boolean {
  if (groupId === undefined || coreId === undefined) return false;
  const marks = droppedAddresses();
  const mark = marks[memberKey(groupId, coreId)];
  // No room left to remember a removal: one that could not be written must not look like none.
  if (mark === undefined) return Object.keys(marks).filter((key) => key.startsWith('member ')).length >= DROPPED_MEMBERS_MAX;
  return epoch === undefined || epoch <= mark.epoch;
}

/** When the group dropped the machine at this address, undefined for no mark. */
export function droppedAt(url: string): number | undefined {
  return droppedAddresses()[withoutTrailingSlashes(url)]?.at;
}

/** When the group dropped this machine, undefined for no mark of its own: a full record has none to age. */
export function memberDroppedAt(groupId: string, coreId: string): number | undefined {
  return droppedAddresses()[memberKey(groupId, coreId)]?.at;
}

export function clearMemberDropped(groupId: string, coreId: string): void {
  setMark(memberKey(groupId, coreId), null);
}

