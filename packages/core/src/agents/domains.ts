/**
 * A merged mochi's domains (`agents.domains.list`, `agents.domain.save`): one
 * card per mochi it was made of, read from and written to the notebook its
 * merge gave each (`agent-domains.ts` in contracts, which the fake client
 * shares). `domains.json` in its brain lists them; a mochi merged before that
 * file has its list read back from its instructions or its notebooks' headings,
 * and written on the first save of a card.
 *
 * A save rewrites the sections `## Role`, `## Instructions` and `## Brain rules`
 * of the notebook over the parts it has, never more, and refuses when a part
 * changed since the card read it, or while a memory pass, a tidy or a move
 * runs: the pass rewrites notebooks and refuses itself when one it read
 * changed. A rename changes the name the card shows only: the notebook, its
 * heading, Boite's start of the instructions and the routines keep theirs.
 */
import { join } from 'node:path';
import {
  AGENT_DOMAIN_NAME_MAX, AGENT_DOMAINS_FILE, AGENT_NOTEBOOK_MAX, agentFaceAvatar, derivedDomains, domainFieldClash, domainPart, domainRoutineIds, domainSections,
  domainsFileOf, joinDomainParts, reflowDomain, withDomainSections,
  type AgentDomain, type AgentDomainEntry, type AgentDomainRefusal, type AgentDomains, type AgentDomainsFile, type AgentProfile, type RpcParams,
} from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf, refused } from '../errors.ts';
import { createBrainFile, readBrainFile, rewriteBrainFile } from './brain-files.ts';
import { notebookHash } from './notebooks.ts';
import { object, text } from './validation.ts';

/** The first lines of a notebook that say whose domain it is. */
const HEAD_LINES = 4;

interface Read {
  agent: AgentProfile;
  brainPath: string;
  /** Whether `domains.json` holds the list, or it was read back. */
  stored: boolean;
  at: number | null;
  entries: AgentDomainEntry[];
}

function readList(core: Core, agentId: string): Read | null {
  const store = core.workforce;
  const agent = store.records.get('profile', agentId);
  const brainPath = store.resident.brain(agentId).path;
  const root = store.resident.brainRoot().path;
  let raw: string | null = null;
  try { raw = readBrainFile(root, join(brainPath, AGENT_DOMAINS_FILE)); } catch (error) { if ((error as NodeJS.ErrnoException).code !== 'ENOENT') core.log('warn', `${agent.name}'s ${AGENT_DOMAINS_FILE} cannot be read: ${messageOf(error)}`); }
  if (raw !== null) {
    let parsed: unknown = null;
    try { parsed = JSON.parse(raw); } catch { /* read back below */ }
    const file = domainsFileOf(parsed);
    if (file !== null) return { agent, brainPath, stored: true, at: file.at, entries: file.domains };
    core.log('warn', `${agent.name}'s ${AGENT_DOMAINS_FILE} is not a list of domains; its domains are read from its notebooks`);
  }
  const shelf = store.memory.notebooks;
  const heads = shelf.list(brainPath).flatMap(book => {
    try { return [{ name: book.name, head: (shelf.read(brainPath, book.name) ?? '').split('\n', HEAD_LINES).join('\n') }]; } catch { return []; }
  });
  const derived = derivedDomains(agent.instructions, heads, agent.name);
  if (derived === null) return null;
  // On the machine that merged it, the merge names the mochis and their faces; elsewhere a face is drawn from the name.
  const merged = store.merges.info(agentId)?.from ?? [];
  const entries = derived.domains.map(domain => {
    const old = merged.find(from => from.name === domain.from);
    const profile = old === undefined ? null : store.records.find('profile', old.agentId);
    return { ...domain, name: domain.from, agentId: old?.agentId ?? null, avatar: profile ? agentFaceAvatar(profile.id, profile.avatar) : agentFaceAvatar(domain.from, ''), routineIds: [] };
  });
  return { agent, brainPath, stored: false, at: store.merges.info(agentId)?.at ?? derived.at, entries };
}

/** One domain with what its notebook says. */
function domainOf(core: Core, read: Read, entry: AgentDomainEntry): AgentDomain {
  const shelf = core.workforce.memory.notebooks;
  const texts = [entry.notebook, ...entry.parts].map(name => { try { return shelf.read(read.brainPath, name); } catch { return null; } });
  const revision = notebookHash(JSON.stringify(texts));
  const characters = texts.reduce((sum, part) => sum + (part?.length ?? 0), 0);
  const routines = core.workforce.records.list('routine').filter(routine => routine.agentId === read.agent.id);
  if (texts.includes(null)) return { ...entry, routineIds: domainRoutineIds(entry, routines, ''), role: '', instructions: '', rules: null, characters, problem: 'missing', revision };
  const body = joinDomainParts(texts.map(part => domainPart(part!)));
  const sections = domainSections(body);
  return {
    ...entry, routineIds: domainRoutineIds(entry, routines, body), role: sections?.role ?? '', instructions: sections?.instructions ?? '', rules: sections?.rules ?? null,
    characters, problem: sections === null ? 'shape' : null, revision,
  };
}

export function listDomains(core: Core, agentId: string): AgentDomains {
  const read = readList(core, agentId);
  return read === null ? { at: null, domains: [] } : { at: read.at, domains: read.entries.map(entry => domainOf(core, read, entry)) };
}

const refuse = (message: string, reason: AgentDomainRefusal, data: Record<string, unknown> = {}) => refused(`agents.domain.save: ${message}`, { reason, ...data });

export function saveDomain(core: Core, params: RpcParams<'agents.domain.save'>): AgentDomain {
  object(params, 'params');
  const agentId = text(params.agentId, 'agentId', 160);
  const notebook = text(params.notebook, 'notebook', 200);
  const expectedRevision = text(params.expectedRevision, 'expectedRevision', 200);
  const name = text(params.name, 'name', AGENT_DOMAIN_NAME_MAX);
  if (/[\r\n]/.test(name)) throw refused('name: expected one line', { field: 'name' });
  const room = 4 * AGENT_NOTEBOOK_MAX;
  const role = text(params.role, 'role', room, true);
  const instructions = text(params.instructions, 'instructions', room, true);
  const rules = params.rules === undefined ? undefined : text(params.rules, 'rules', room, true);
  const store = core.workforce;
  const read = readList(core, agentId);
  const entry = read?.entries.find(domain => domain.notebook === notebook);
  if (read === null || entry === undefined) throw refused(`notebook: ${notebook} is no domain of this mochi; agents.domains.list lists them`, { field: 'notebook' });
  const agent = read.agent;
  if (store.memory.passRunning(agentId) || store.memory.tidy.running(agentId) || store.moves.moving(agentId)) {
    throw refuse(`${agent.name}'s memory is being tidied or it is moving; save once that ends`, 'busy');
  }
  const current = domainOf(core, read, entry);
  if (current.revision !== expectedRevision) throw refuse(`notebook ${notebook} changed since it was read; read it again before saving`, 'changed', { field: 'expectedRevision' });
  if (current.problem === 'missing') throw refuse(`a part of notebook ${notebook} is gone, so its domain cannot be rewritten here`, 'missing');
  if (current.problem === 'shape') throw refuse(`notebook ${notebook} no longer has the sections a merge writes (## Role, ## Instructions, ## Memory), so its domain cannot be rewritten here`, 'shape');
  if (rules !== undefined && current.rules === null) throw refused(`rules: notebook ${notebook} has no brain rules`, { field: 'rules' });
  for (const [field, value] of [['role', role], ['instructions', instructions], ['rules', rules ?? '']] as const) {
    const clash = domainFieldClash(field, value);
    if (clash !== null) throw refused(`${field}: the line "${clash}" would end its section of the notebook; write it another way`, { field });
  }

  const root = store.resident.brainRoot().path;
  const names = [entry.notebook, ...entry.parts];
  const parts = names.map(part => domainPart(store.memory.notebooks.read(read.brainPath, part)!));
  const body = withDomainSections(domainSections(joinDomainParts(parts))!, { role, instructions, rules: rules ?? null });
  const placed = reflowDomain(parts.map(part => part.heading), body);
  if ('characters' in placed) {
    throw refuse(`its domain would hold ${placed.characters} characters, past the ${placed.max} its ${names.length} notebook${names.length === 1 ? '' : 's'} hold; shorten it`, 'full', { field: 'instructions', characters: placed.characters, max: placed.max });
  }
  // Names `domains.json` and the instructions give are notebook names, never paths (`domainsFileOf`, `derivedDomains`).
  placed.texts.forEach((next, index) => {
    if (next !== store.memory.notebooks.read(read.brainPath, names[index]!)) store.memory.notebooks.write(read.brainPath, names[index]!, next, false);
  });
  const routines = store.records.list('routine').filter(routine => routine.agentId === agentId);
  const file: AgentDomainsFile = {
    v: 1, at: read.at,
    domains: read.entries.map(domain => domain === entry ? { ...domain, name, routineIds: domainRoutineIds(domain, routines, body) } : domain),
  };
  const path = join(read.brainPath, AGENT_DOMAINS_FILE);
  const json = `${JSON.stringify(file, null, 2)}\n`;
  if (read.stored) rewriteBrainFile(root, path, json); else createBrainFile(root, path, json);
  store.changed();
  return domainOf(core, { ...read, stored: true, entries: file.domains }, file.domains.find(domain => domain.notebook === notebook)!);
}

export function registerDomainMethods(core: Core): void {
  core.router.register('agents.domains.list', params => {
    object(params, 'params');
    return listDomains(core, text(params.agentId, 'agentId', 160));
  });
  core.router.register('agents.domain.save', params => saveDomain(core, params));
}
