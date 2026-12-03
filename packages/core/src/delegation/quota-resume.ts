import type { Core } from '../core.ts';
import { PeerRefusal } from '../coordination-wire.ts';
import { requiredText } from '../errors.ts';
import type { Outbox } from './outbox.ts';
import { remoteChildBusy } from './members.ts';
import { appliedStop, stopSequence, type ParentLink, type RemoteChild, type Stop } from './remote-wire.ts';

/** Keep pending Stops on the child record. Leaving the outbox is not proof of delivery. */
export function trackQuotaStops(children: RemoteChild[], outbox: Outbox<Stop>, rootId: string, childId?: string): boolean {
  let changed = false;
  for (const record of children) {
    if (record.childId === null || (childId !== undefined && record.childId !== childId)
      || (!record.quotaResume && record.state?.thread.retry?.kind !== 'usage-limit')) continue;
    const stop = outbox.entries(record.coreId).findLast(entry => entry.parentId === rootId && entry.childId === record.childId);
    if (!stop || stop.key === record.pendingQuotaStop?.key) continue;
    record.pendingQuotaStop = { key: stop.key, seq: stop.seq };
    changed = true;
  }
  return changed;
}

export async function flushQuotaStops(outbox: Outbox<Stop>, children: RemoteChild[], read: () => RemoteChild[], childId?: string) {
  const matches = (record: RemoteChild) => record.pendingQuotaStop !== undefined && (childId === undefined || record.childId === childId);
  const targets = children.filter(matches);
  if (!targets.length) return { pending: 0, busy: 0 };
  await Promise.allSettled([...new Set(targets.map(target => target.coreId))].map(coreId => outbox.flush(coreId)));
  const pending = new Set(read().filter(matches).map(record => record.childId));
  const busy = targets.filter(record => (!record.retired || childId !== undefined)
    && remoteChildBusy(record) && pending.has(record.childId));
  return { pending: pending.size, busy: busy.length };
}

/** Match receipts to the Stops in the acknowledged batch, including retries of the same Stop. */
export function quotaStopReceipts(stops: Stop[], reply: unknown): Map<string, Set<string>> {
  const keys = (reply as { applied?: unknown } | null)?.applied;
  const applied = new Set(Array.isArray(keys) ? keys : []);
  const receipts = new Map<string, Set<string>>();
  for (const stop of stops) {
    if (!applied.has(stop.key)) continue;
    const entries = receipts.get(stop.parentId) ?? new Set<string>();
    entries.add(stop.key);
    receipts.set(stop.parentId, entries);
  }
  return receipts;
}

export function applyQuotaStopReceipts(records: RemoteChild[], keys: Set<string>): boolean {
  const acknowledged = records.filter(record => record.pendingQuotaStop !== undefined && keys.has(record.pendingQuotaStop.key));
  for (const record of acknowledged) delete record.pendingQuotaStop;
  return acknowledged.length > 0;
}

/** A member can confirm only its own assignment, after every preceding Stop reached it. */
export function quotaResumeRequest(payload: unknown) {
  const ask = (payload ?? {}) as Record<string, unknown>;
  const parentId = requiredText(ask.parentId, 'delegation.resume.parentId', 128);
  const childId = requiredText(ask.childId, 'delegation.resume.childId', 128);
  const stop = stopSequence(ask.stop, 'delegation.resume.stop');
  return { parentId, childId, stop };
}

/** Why a resume the parent refused does not go: the planner's and a restart's continuation of one. */
export const PARENT_REFUSED_RESUME = 'the parent no longer accepts the subagent resume';

/** An answer holds for the same assignment and the Stops the child had applied when it asked. */
export function quotaResumeAssignment(link: ParentLink): string {
  return JSON.stringify([link.coreId, link.parentId, link.requestId, appliedStop(link)]);
}

/** An away parent is retried. An explicit refusal or an older parent's reply ends the plan. */
export async function confirmQuotaResume(core: Core, link: ParentLink, childId: string): Promise<boolean | null> {
  const peer = core.group.peers().find(member => member.coreId === link.coreId);
  if (!peer) return false;
  try {
    const answer = await core.coordination.request(peer, 'delegation.resume', { parentId: link.parentId, childId, stop: appliedStop(link) });
    return (answer as { allowed?: boolean } | null)?.allowed === true;
  } catch (error) { return error instanceof PeerRefusal ? false : null; }
}
