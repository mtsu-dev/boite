/**
 * A merged mochi's domains, as the core answers them (`agents/domains.ts`):
 * the same list, sections, caps and refusals, read and written by the code
 * both share (`agent-domains.ts` in contracts). The fake keeps each mochi's
 * `domains.json` in memory beside its notebooks; it runs no memory pass, so
 * nothing here is ever busy.
 */
import {
  AGENT_DOMAIN_NAME_MAX, AGENT_NOTEBOOK_MAX, agentFaceAvatar, derivedDomains, domainFieldClash, domainPart, domainRoutineIds, domainSections, joinDomainParts, reflowDomain,
  RpcErrorCode, withDomainSections,
  type AgentDomain, type AgentDomainEntry, type AgentDomainRefusal, type AgentDomainsFile, type AgentMergeInfo, type AgentProfile, type AgentRoutine, type RpcParams, type RpcResult,
} from '@boite/contracts';
import { RpcFailure } from '../client';
import type { FakeNotebooks } from './notebooks';

type DomainMethod = 'agents.domains.list' | 'agents.domain.save';

/** What `FakeAgents` lends the domains: its mochis, their routines and notebooks, and the merge that made one. */
export interface FakeDomainsHost {
  profile(agentId: string): AgentProfile;
  /** A mochi of this machine, archived ones included; undefined when there is none. */
  find(agentId: string): AgentProfile | undefined;
  routines(agentId: string): AgentRoutine[];
  merged(agentId: string): AgentMergeInfo | null;
  readonly notebooks: FakeNotebooks;
  bump(): void;
}

interface Read { agent: AgentProfile; at: number | null; entries: AgentDomainEntry[] }

const invalid = (message: string): never => { throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message }); };
const refuse = (message: string, data: Record<string, unknown>): never => { throw new RpcFailure({ code: RpcErrorCode.Refused, message, data }); };
const refuseSave = (message: string, reason: AgentDomainRefusal, data: Record<string, unknown> = {}): never => refuse(`agents.domain.save: ${message}`, { reason, ...data });
/** The core's `text()` (`agents/validation.ts`): a string of at most `max` characters, trimmed. */
function text(value: unknown, field: string, max: number, empty = false): string {
  if (typeof value !== 'string' || value.length > max || (!empty && !value.trim())) invalid(`${field}: expected ${empty ? '0' : '1'} to ${max} characters`);
  return (value as string).trim();
}
/** A hash of the parts as read, as the core's sha256 says whether one changed. */
function revisionOf(texts: readonly (string | null)[]): string {
  const json = JSON.stringify(texts);
  let hash = 2166136261;
  for (let index = 0; index < json.length; index += 1) hash = Math.imul(hash ^ json.charCodeAt(index), 16777619) >>> 0;
  return `${hash.toString(16)}-${json.length}`;
}

export class FakeDomains {
  readonly #files = new Map<string, AgentDomainsFile>();
  constructor(private readonly host: FakeDomainsHost) {}

  /** FakeAgents' handlers for these methods. */
  readonly handlers: { [M in DomainMethod]: (params: RpcParams<M>) => RpcResult<M> } = {
    'agents.domains.list': p => this.list(text(p?.agentId, 'agentId', 160)),
    'agents.domain.save': p => this.save(p),
  };

  /** `domains.json` as a merge writes it. */
  put(agentId: string, file: AgentDomainsFile): void { this.#files.set(agentId, structuredClone(file)); }
  /** The file a move carries with the brain, if the mochi has one. */
  file(agentId: string): AgentDomainsFile | undefined { const file = this.#files.get(agentId); return file && structuredClone(file); }
  forget(agentId: string): void { this.#files.delete(agentId); }

  #read(agentId: string): Read | null {
    const h = this.host;
    const agent = h.profile(agentId);
    const file = this.#files.get(agentId);
    if (file) return { agent, at: file.at, entries: file.domains };
    const heads = h.notebooks.list(agentId).notebooks.map(book => ({ name: book.name, head: h.notebooks.get(agentId, { name: book.name }).text.split('\n', 4).join('\n') }));
    const derived = derivedDomains(agent.instructions, heads, agent.name);
    if (derived === null) return null;
    const merged = h.merged(agentId);
    return {
      agent, at: merged?.at ?? derived.at,
      entries: derived.domains.map(domain => {
        const old = merged?.from.find(from => from.name === domain.from);
        const profile = old === undefined ? undefined : h.find(old.agentId);
        return { ...domain, name: domain.from, agentId: old?.agentId ?? null, avatar: profile ? agentFaceAvatar(profile.id, profile.avatar) : agentFaceAvatar(domain.from, ''), routineIds: [] };
      }),
    };
  }

  #texts(agentId: string, entry: AgentDomainEntry): (string | null)[] {
    return [entry.notebook, ...entry.parts].map(name => { try { return this.host.notebooks.get(agentId, { name }).text; } catch { return null; } });
  }

  #domain(read: Read, entry: AgentDomainEntry): AgentDomain {
    const texts = this.#texts(read.agent.id, entry);
    const revision = revisionOf(texts);
    const characters = texts.reduce((sum: number, part) => sum + (part?.length ?? 0), 0);
    const routines = this.host.routines(read.agent.id);
    if (texts.includes(null)) return { ...entry, routineIds: domainRoutineIds(entry, routines, ''), role: '', instructions: '', rules: null, characters, problem: 'missing', revision };
    const body = joinDomainParts(texts.map(part => domainPart(part!)));
    const sections = domainSections(body);
    return {
      ...entry, routineIds: domainRoutineIds(entry, routines, body), role: sections?.role ?? '', instructions: sections?.instructions ?? '', rules: sections?.rules ?? null,
      characters, problem: sections === null ? 'shape' : null, revision,
    };
  }

  list(agentId: string): RpcResult<'agents.domains.list'> {
    const read = this.#read(agentId);
    return read === null ? { at: null, domains: [] } : { at: read.at, domains: read.entries.map(entry => this.#domain(read, entry)) };
  }

  save(p: RpcParams<'agents.domain.save'>): AgentDomain {
    if (!p || typeof p !== 'object' || Array.isArray(p)) invalid('params: expected an object');
    const agentId = text(p.agentId, 'agentId', 160);
    const notebook = text(p.notebook, 'notebook', 200);
    const expectedRevision = text(p.expectedRevision, 'expectedRevision', 200);
    const name = text(p.name, 'name', AGENT_DOMAIN_NAME_MAX);
    if (/[\r\n]/.test(name)) refuse('name: expected one line', { field: 'name' });
    const room = 4 * AGENT_NOTEBOOK_MAX;
    const role = text(p.role, 'role', room, true);
    const instructions = text(p.instructions, 'instructions', room, true);
    const rules = p.rules === undefined ? undefined : text(p.rules, 'rules', room, true);
    const read = this.#read(agentId);
    const entry = read?.entries.find(domain => domain.notebook === notebook);
    if (!read || !entry) return refuse(`notebook: ${notebook} is no domain of this mochi; agents.domains.list lists them`, { field: 'notebook' });
    const current = this.#domain(read, entry);
    if (current.revision !== expectedRevision) refuseSave(`notebook ${notebook} changed since it was read; read it again before saving`, 'changed', { field: 'expectedRevision' });
    if (current.problem === 'missing') refuseSave(`a part of notebook ${notebook} is gone, so its domain cannot be rewritten here`, 'missing');
    if (current.problem === 'shape') refuseSave(`notebook ${notebook} no longer has the sections a merge writes (## Role, ## Instructions, ## Memory), so its domain cannot be rewritten here`, 'shape');
    if (rules !== undefined && current.rules === null) refuse(`rules: notebook ${notebook} has no brain rules`, { field: 'rules' });
    for (const [field, value] of [['role', role], ['instructions', instructions], ['rules', rules ?? '']] as const) {
      const clash = domainFieldClash(field, value);
      if (clash !== null) refuse(`${field}: the line "${clash}" would end its section of the notebook; write it another way`, { field });
    }
    const names = [entry.notebook, ...entry.parts];
    const texts = this.#texts(agentId, entry);
    const parts = texts.map(part => domainPart(part!));
    const body = withDomainSections(domainSections(joinDomainParts(parts))!, { role, instructions, rules: rules ?? null });
    const placed = reflowDomain(parts.map(part => part.heading), body);
    if ('characters' in placed) {
      return refuseSave(`its domain would hold ${placed.characters} characters, past the ${placed.max} its ${names.length} notebook${names.length === 1 ? '' : 's'} hold; shorten it`, 'full', { field: 'instructions', characters: placed.characters, max: placed.max });
    }
    placed.texts.forEach((next, index) => { if (next !== texts[index]) this.host.notebooks.put(agentId, names[index]!, next); });
    const routines = this.host.routines(agentId);
    const file: AgentDomainsFile = { v: 1, at: read.at, domains: read.entries.map(domain => domain === entry ? { ...domain, name, routineIds: domainRoutineIds(domain, routines, body) } : domain) };
    this.#files.set(agentId, file);
    this.host.bump();
    return this.#domain({ ...read, entries: file.domains }, file.domains.find(domain => domain.notebook === notebook)!);
  }
}
