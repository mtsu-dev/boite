/** Existing agent entry points use exact association scopes once owners associate a contact. */
import type { AgentTranscript, CoordinationPeer } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { Operation } from '../coordination-wire.ts';
import { RpcFailure, refused } from '../errors.ts';
import { NOT_SHARED, projectAddress } from './project-policy.ts';
import { memberLocalThreadId } from './member-address.ts';
import { queryPayload, transcriptQuery } from '../coordination-lookup.ts';

/**
 * Rereads a lookup's answer as the associations standing now allow it. The
 * caller calls it after its own last await, right before it exposes the answer:
 * what came through an association revoked meanwhile is dropped.
 */
export type ScopedAnswer = () => unknown;

export async function projectCoordination(core: Core, threadId: string, peer: CoordinationPeer, method: 'directory' | 'search' | 'read', payload: unknown, signal?: AbortSignal): Promise<ScopedAnswer> {
  const service = core.sharedProjects;
  if (!service.hasContact(peer.coreId)) {
    const answer = await core.coordination.request(peer, method as Operation, payload);
    return () => answer;
  }
  const scopes = service.forThread(threadId, peer.coreId).map(shared => ({ threadId, sharedProjectId: shared.id }));
  const standing = () => new Set(service.forThread(threadId, peer.coreId).map(shared => shared.id));
  const live = <T>(results: T[]) => {
    const current = standing();
    return results.filter((_, index) => current.has(scopes[index]!.sharedProjectId));
  };
  if (method === 'directory') {
    const results = await Promise.all(scopes.map(scope => service.threads(scope)));
    if (results.some(r => r.unavailable.length)) throw refused('shared project endpoint is unavailable');
    return () => live(results).flatMap(r => r.threads.filter(t => t.ref.project.ownerCoreId === peer.coreId).map(t => t.agent)).slice(0, 100);
  }
  if (method === 'search') {
    const query = (payload as { words: string[] }).words.join(' ');
    const results = await Promise.all(scopes.map(scope => service.search({ ...scope, query }, undefined, signal)));
    if (results.some(r => r.unavailable.length)) throw refused('shared project endpoint is unavailable');
    return () => live(results).flatMap(r => r.matches.filter(t => t.coreId === peer.coreId)).slice(0, 100);
  }
  const p = payload as { threadId: string; limit?: number; before?: number; entry?: string; offset?: number };
  // Asked by id, not looked up in the shared list: a finished thread, or one past the list's 100, reads by its mention too.
  for (const scope of scopes) {
    const { remote } = service.scope(scope);
    // A thread on a member of the contact's group goes by its alias there (`memberThreadId`); the member reads its own id.
    const local = remote.ownerCoreId === remote.coreId ? p.threadId : memberLocalThreadId(remote.coreId, p.threadId);
    if (remote.ownerCoreId !== peer.coreId || local === null) continue;
    const target = { project: remote, threadId: local, address: projectAddress(remote, local) };
    let answer: AgentTranscript;
    try { answer = await service.read({ ...scope, target, ...queryPayload(transcriptQuery(p)) }); }
    catch (error) { if (error instanceof RpcFailure && error.message.includes(NOT_SHARED)) continue; throw error; }
    return () => {
      if (!standing().has(scope.sharedProjectId)) throw refused('target.threadId: the source project association was revoked');
      return answer;
    };
  }
  throw refused('target.threadId: not an allowed thread of this source project association');
}
