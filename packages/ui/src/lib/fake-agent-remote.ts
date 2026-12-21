import {
  AGENT_REMOTE_ACCESSES_MAX, AGENT_REMOTE_NAME_MAX, AGENT_REMOTE_NOTICE_MAX, AGENT_REMOTE_ROUTE, RpcErrorCode,
  type AgentProfile, type AgentRemoteAccess, type AgentRemoteRpcMethods, type RpcParams, type RpcResult,
} from '@boite/contracts';
import { RpcFailure } from './client';

interface FakeRemoteHost {
  profile: (agentId: string) => AgentProfile;
  changed: () => void;
  /** The mochi whose own conversation the thread is. */
  ownerOf: (threadId: string) => string | null;
  /** The Remote access experiment is on (`remoteAccess`): off, the core refuses all but a removal. */
  enabled: () => boolean;
}

const HEADER = /^([A-Za-z0-9-]{1,64}):\s*([\x20-\x7e]{1,4096})$/;
const RESERVED = new Set(['host', 'content-length', 'cookie', 'transfer-encoding', 'content-type', 'user-agent', 'idempotency-key', 'connection']);

/**
 * The core's remote accesses (`agents/remote.ts`) for the browser fixture:
 * the records, a token shown once, Test notice and `boite mochi notice`.
 * Nothing goes out; a notify URL whose host starts with `fail.` answers 500.
 */
export class FakeAgentRemote {
  readonly #accesses = new Map<string, AgentRemoteAccess>();
  #seq = 0;

  constructor(private readonly host: FakeRemoteHost) {}

  /** FakeAgents' handlers for these methods. */
  readonly handlers: { [M in keyof AgentRemoteRpcMethods]: (params: RpcParams<M>) => RpcResult<M> } = {
    'agents.remote.save': p => this.save(p),
    'agents.remote.rotateToken': p => this.rotateToken(p),
    'agents.remote.remove': p => this.remove(p),
    'agents.remote.testNotice': p => this.testNotice(p),
    'agents.remote.notice': p => this.notice(p),
  };

  /** A merge or its undo moves an access to another mochi, its token kept, as the core's `merge.ts` does. */
  handOver(id: string, agentId: string, name: string): void {
    const access = this.#accesses.get(id);
    if (!access) return;
    const revision = access.revision + 1;
    this.#accesses.set(id, { ...access, agentId, name, revision, configRevision: revision, updatedAt: Date.now() });
  }

  list(agentId?: string | null): AgentRemoteAccess[] {
    const all = [...this.#accesses.values()];
    if (agentId === undefined || agentId === null) return structuredClone(all);
    // A mochi reads its own, each notify URL cut to its origin, as the core answers it.
    return all.filter(access => access.agentId === agentId)
      .map(access => ({ ...structuredClone(access), notify: { ...access.notify, url: access.notify.url === null ? null : new URL(access.notify.url).origin } }));
  }

  save(params: RpcParams<'agents.remote.save'>): RpcResult<'agents.remote.save'> {
    this.#open('agents.remote.save');
    const value = params.value;
    const agent = this.host.profile(value.agentId);
    if (agent.status === 'archived') this.#refuse(`value.agentId: ${agent.name} is archived`);
    const name = value.name.trim();
    if (!name || name.length > AGENT_REMOTE_NAME_MAX) this.#invalid(`value.name: expected 1 to ${AGENT_REMOTE_NAME_MAX} characters`);
    const previous = params.id === undefined ? null : this.#get(params.id);
    if (previous && previous.agentId !== agent.id) this.#refuse('value.agentId: a remote access cannot change mochi');
    if (previous) {
      const revision = params.expectedRevision ?? 0;
      if (revision < (previous.configRevision ?? previous.revision) || revision > previous.revision) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: `remote ${previous.id}: expected revision ${previous.revision}, received ${revision}`, data: { kind: 'remote', id: previous.id, expectedRevision: previous.revision } });
      }
    }
    const siblings = [...this.#accesses.values()].filter(other => other.agentId === agent.id && other.id !== previous?.id);
    if (!previous && siblings.length >= AGENT_REMOTE_ACCESSES_MAX) this.#refuse(`remote: a mochi may have at most ${AGENT_REMOTE_ACCESSES_MAX} remote accesses`);
    if (siblings.some(other => other.name.toLowerCase() === name.toLowerCase())) this.#refuse(`value.name: ${agent.name} already has a remote access named ${name}`);
    const url = value.notifyUrl === null || value.notifyUrl.trim() === '' ? null : value.notifyUrl.trim();
    if (url !== null) {
      let parsed: URL | null = null;
      try { parsed = new URL(url); } catch { /* Refused below. */ }
      if (!parsed || parsed.protocol !== 'https:' || parsed.username || parsed.password || parsed.hash) {
        this.#invalid('value.notifyUrl: expected an HTTPS URL without a user name, password or fragment, up to 2048 characters');
      }
    }
    if (typeof value.notifyHeader === 'string') {
      const match = HEADER.exec(value.notifyHeader.trim());
      if (!match) this.#invalid('value.notifyHeader: expected one header line, such as Authorization: Bearer <token>');
      if (RESERVED.has(match[1]!.toLowerCase())) this.#invalid(`value.notifyHeader: ${match[1]} is set by Boite; expected another header, such as Authorization`);
    }
    const id = previous?.id ?? `agt_remote_${String(++this.#seq).padStart(20, '0')}`;
    const now = Date.now();
    const hasHeader = value.notifyHeader === undefined ? previous?.notify.hasHeader ?? false : value.notifyHeader !== null;
    const revision = (previous?.revision ?? 0) + 1;
    const access: AgentRemoteAccess = {
      id, agentId: agent.id, name, enabled: value.enabled, configRevision: revision,
      endpointPath: AGENT_REMOTE_ROUTE + id,
      notify: { url, hasHeader, onReply: value.onReply },
      lastCall: previous?.lastCall ?? null, lastNotice: previous?.lastNotice ?? null, hasToken: true,
      revision, createdAt: previous?.createdAt ?? now, updatedAt: now,
    };
    this.#accesses.set(id, access);
    this.host.changed();
    return previous ? { access: structuredClone(access) } : { access: structuredClone(access), token: this.#token() };
  }

  rotateToken(params: RpcParams<'agents.remote.rotateToken'>): RpcResult<'agents.remote.rotateToken'> {
    this.#open('agents.remote.rotateToken');
    return { access: structuredClone(this.#get(params.accessId)), token: this.#token() };
  }

  remove(params: RpcParams<'agents.remote.remove'>): { removed: true } {
    this.#get(params.accessId);
    this.#accesses.delete(params.accessId);
    this.host.changed();
    return { removed: true };
  }

  removeForAgent(agentId: string): void {
    for (const access of this.#accesses.values()) if (access.agentId === agentId) this.#accesses.delete(access.id);
  }

  testNotice(params: RpcParams<'agents.remote.testNotice'>): RpcResult<'agents.remote.testNotice'> {
    this.#open('agents.remote.testNotice');
    const access = this.#get(params.accessId);
    if (access.notify.url === null) this.#refuse('accessId: set a notify URL before testing it');
    const failed = new URL(access.notify.url).hostname.startsWith('fail.');
    const outcome = failed ? { at: Date.now(), outcome: 'failed' as const, status: 500 } : { at: Date.now(), outcome: 'ok' as const, status: 200 };
    const next = { ...access, lastNotice: outcome, revision: access.revision + 1, updatedAt: Date.now() };
    this.#accesses.set(access.id, next);
    this.host.changed();
    return { access: structuredClone(next), outcome };
  }

  notice(params: RpcParams<'agents.remote.notice'>): RpcResult<'agents.remote.notice'> {
    this.#open('agents.remote.notice');
    const agentId = this.host.ownerOf(params.threadId);
    if (agentId === null) this.#refuse('agents.remote.notice: only a mochi sends a notice, from its own conversation');
    const text = params.text.trim();
    if (!text || text.length > AGENT_REMOTE_NOTICE_MAX) this.#invalid(`text: expected 1 to ${AGENT_REMOTE_NOTICE_MAX} characters`);
    const own = [...this.#accesses.values()].filter(access => access.agentId === agentId && access.enabled);
    let targets: AgentRemoteAccess[];
    if (params.access !== undefined) {
      const wanted = params.access.trim().toLowerCase();
      const named = own.find(access => access.name.toLowerCase() === wanted || access.id === wanted);
      if (!named) this.#refuse(`access: expected the name of one of ${this.host.profile(agentId).name}'s enabled remote accesses`);
      targets = [named];
    } else {
      targets = own.filter(access => access.notify.url !== null);
      if (targets.length === 0) this.#refuse(`agents.remote.notice: ${this.host.profile(agentId).name} has no enabled remote access with a notify URL`);
    }
    return { notices: targets.map(access => ({ accessId: access.id, name: access.name, cursor: String(++this.#seq) })) };
  }

  #open(method: string): void {
    if (!this.host.enabled()) this.#refuse(`${method}: remoteAccess is off; expected the Remote access experiment on`);
  }

  #get(id: string): AgentRemoteAccess {
    const access = this.#accesses.get(id);
    if (!access) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `unknown remote ${id}` });
    return access;
  }

  #token(): string {
    return [...crypto.getRandomValues(new Uint8Array(32))].map(byte => byte.toString(16).padStart(2, '0')).join('');
  }

  #refuse(message: string): never { throw new RpcFailure({ code: RpcErrorCode.Refused, message }); }
  #invalid(message: string): never { throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message }); }
}
