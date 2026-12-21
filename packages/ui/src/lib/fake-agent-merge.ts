import {
  AGENT_BRAIN_RULES, AGENT_DAILY_BUDGET, AGENT_NOTEBOOKS_MAX, AGENT_RIGHTS_LINES_MAX, AGENT_RIGHTS_LISTS, AGENT_ROUTINE_NAME_MAX, AGENT_ROUTINES_MAX, AGENT_TRIGGERS_MAX, AGENT_MAILBOXES_MAX, AGENT_REMOTE_ACCESSES_MAX, distinctRemoteName,
  agentFaceAvatar, domainRulesLines, firmerWatch, mergedAgentRights, mergedInstructions, mergedRole, mergedRulesFile, nextAgentOccurrence, notebookName, RpcErrorCode, rulesTogether, spentAgentRoutine, strictestPermissionMode,
  type AgentAccountGrant, type AgentBrain, type AgentEntrustment, type AgentMergeBlock, type AgentMergeCandidate, type AgentMergeInfo, type AgentMergeParams,
  type AgentMergePlan, type AgentMergeProblem, type AgentMergeResult, type AgentMergeUndoBlock, type AgentProfile, type AgentRecord, type AgentRoutine,
  type AgentRuntimeConfig, type AgentWatch, type RpcParams, type RpcResult, type WorkFolderCount,
} from '@boite/contracts';
import { RpcFailure } from './client';
import { fakeCountBudget, type FakeCountBudget } from './fake-agent-move';
import type { FakeAgentMailboxes } from './fake-agent-mail';
import type { FakeAgentRemote } from './fake-agent-remote';
import type { FakeAgentTriggers } from './fake-agent-triggers';
import type { FakeDomains } from './fake-client/domains';
import type { FakeNotebooks } from './fake-client/notebooks';

/** The core's merge texts (`agents/merge.ts`): why a mochi is not merged now, why an undo is refused, and the merged mochi's first wake. */
const MERGE_BLOCKS: Record<AgentMergeBlock, string> = {
  builtin: 'Boite ships it, and a built-in mochi is never merged',
  busy: 'it is at work; wait until its turn and those below it end',
  waiting: 'a question, a decision card or a permission waits for the user on it, which archiving would drop; answer it first',
  moving: 'it is moving to another machine',
};
const MERGE_UNDO_BLOCKS: Record<AgentMergeUndoBlock, string> = {
  gone: 'one of the mochis it was made of, or the merged one, was deleted',
  restored: 'one of the mochis it was made of was restored meanwhile',
  'merged-again': 'it was merged again into another mochi; undo that merge first',
  busy: 'it is at work or waits on the user; wait until it is free',
};
const MERGE_PROMPT = 'You were just made by merging other mochis, now archived. Your MEMORY.md is a short map: read it, then the notebook of each domain it lists. '
  + 'Introduce yourself to the user in two sentences: who you are now and which domains you follow. '
  + 'Then list your routines (`boite mochi routines`): those of the old mochis carry their names. Propose, one line each, which could be combined or removed, and change none until the user says which.';

const byCreation = (a: AgentRecord, b: AgentRecord) => a.createdAt - b.createdAt || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
/** What a turn reads of a mochi's brain rules (the core's `RULES_MAX` in `agents/merge.ts`). */
const RULES_MAX = 32_000;

/** What a merge did, by the merged mochi, as the core's `agents:merge:` setting keeps it for the undo. */
interface FakeMerge {
  at: number;
  agentId: string;
  into: string;
  from: { agentId: string; name: string; status: 'active' | 'paused' }[];
  triggers: { id: string; agentId: string; enabled: boolean }[];
  mailboxes: { id: string; agentId: string }[];
  remote: { id: string; agentId: string; name: string }[];
  entrusted: { threadId: string; agentId: string }[];
  /** The desk threads it took over: one it follows besides these goes to `into` on undo. */
  follows: string[];
  undoneAt?: number;
}

/** What `FakeAgents` lends the merge: its records, and how it stamps, places, wakes and announces them. */
export interface FakeMergeHost {
  readonly profiles: Map<string, AgentProfile>;
  readonly brains: Map<string, AgentBrain>;
  readonly notebooks: FakeNotebooks;
  readonly domains: FakeDomains;
  readonly routines: Map<string, AgentRoutine>;
  /** A mochi's work folder, which stays where it is, and what it holds within the look's bound (the core's `countWorkFolder`). */
  workFolder(agentId: string, budget: FakeCountBudget): { path: string; work: WorkFolderCount | null };
  readonly triggers: FakeAgentTriggers;
  readonly mail: FakeAgentMailboxes;
  readonly remote: FakeAgentRemote;
  readonly configs: Map<string, AgentRuntimeConfig>;
  watches: AgentWatch[];
  entrusted: AgentEntrustment[];
  /** An entrustment ended: the watch it made goes with it. */
  release(agentId: string, threadId: string): void;
  grants: AgentAccountGrant[];
  liveProfiles(): AgentProfile[];
  profile(id: string): AgentProfile;
  stamp<T extends object>(value: T, previous: AgentRecord | undefined, prefix: string): T & AgentRecord;
  place(agent: AgentProfile): void;
  runtime(id: string): AgentRuntimeConfig;
  makeThread(agent: AgentProfile): string;
  threadOf(agentId: string): string | null;
  busy(agentId: string): boolean;
  moving(agentId: string): boolean;
  /** A question, a card or a permission waits on this thread. */
  waiting(threadId: string): boolean;
  archiveThread(threadId: string): void;
  restoreThread(threadId: string): void;
  /** Names of the connectors linked to one of these mochis, and the merged one's choices for them (the core's McpRegistry.linkedTo and gatherChoices). */
  connectors(agentIds: readonly string[]): string[];
  gatherConnectors(agentId: string, from: readonly string[]): void;
  wake(agentId: string, prompt: string, operation: 'routine' | 'event', label: string): void;
  refuse(message: string): never;
  bump(): void;
}

/** Merging mochis, as the core's `agents/merge.ts`: one new mochi made of several, the old ones archived, and the undo. */
export class FakeAgentMerges {
  readonly #merges = new Map<string, FakeMerge>();
  /** The merged mochi an archived one went into, until that merge is undone. */
  readonly #mergedInto = new Map<string, string>();

  constructor(private readonly host: FakeMergeHost) {}

  /** Why this mochi cannot be merged now, or null. The fake holds no team of another machine. */
  #block(agent: AgentProfile): AgentMergeBlock | null {
    const h: FakeMergeHost = this.host;
    if (agent.builtin) return 'builtin';
    if (h.moving(agent.id)) return 'moving';
    if (h.busy(agent.id)) return 'busy';
    const threadId = h.threadOf(agent.id);
    if (threadId && h.waiting(threadId)) return 'waiting';
    return null;
  }

  preview(p: RpcParams<'agents.merge.preview'>): RpcResult<'agents.merge.preview'> {
    const h: FakeMergeHost = this.host;
    const candidates: AgentMergeCandidate[] = h.liveProfiles().map(agent => ({
      agentId: agent.id, name: agent.name, domain: agent.domain, avatar: agent.avatar, status: agent.status === 'paused' ? 'paused' : 'active',
      memory: (h.brains.get(agent.id)?.memory.length ?? 0) + h.notebooks.list(agent.id).notebooks.reduce((sum, book) => sum + book.characters, 0),
      blocked: this.#block(agent),
    }));
    const checked = (Array.isArray(p.agentIds) ? p.agentIds : []).filter(id => candidates.some(candidate => candidate.agentId === id && candidate.blocked === null));
    if (checked.length < 2) return { candidates, plan: null };
    const into = typeof p.into === 'string' && checked.includes(p.into) ? p.into : checked[0]!;
    return { candidates, plan: this.#layout([into, ...checked.filter(id => id !== into)], h.profile(into).name).plan };
  }

  /** What merging these mochis would write: a notebook per mochi named after it, theirs prefixed where two share a name, routines under their mochi's name. */
  #layout(order: readonly string[], name: string) {
    const h: FakeMergeHost = this.host;
    const olds = order.map(id => h.profile(id));
    const taken = new Set<string>();
    const take = (wanted: string) => { let next = wanted; for (let n = 2; taken.has(next); n++) next = `${wanted}-${n}`; taken.add(next); return next; };
    const slugs = olds.map(agent => {
      const base = agent.name.normalize('NFC').toLowerCase().replace(/[^\p{L}\p{M}\p{N}_-]+/gu, '-').replace(/^[^\p{L}\p{N}]+/u, '').slice(0, 24).replace(/[-_]+$/, '');
      return take('refused' in notebookName(base) ? 'mochi' : base);
    });
    const day = new Date().toISOString().slice(0, 10);
    // Brain rules (AGENTS.md), counted and written by the code the core uses (`agent-merge-rules.ts` in contracts): Boite's start, the marked
    // blocks and sections several hold kept once, each one's own under its name. Past what a turn reads, each one's own go to its domain's notebook.
    const sources = olds.map((agent, index) => ({ agent, slug: slugs[index]!, rules: h.brains.get(agent.id)?.instructions ?? agent.instructions }));
    const ruled = rulesTogether(sources, AGENT_BRAIN_RULES, RULES_MAX);
    // A domain's notebook is one notebook here: the fake does not split a long one into parts as the core does.
    const rules = mergedRulesFile(ruled, AGENT_BRAIN_RULES, RULES_MAX, source => [source.slug]);
    const books = olds.map((agent, index) => ({ name: slugs[index]!, from: agent.name, text: [
      `# ${slugs[index]}: domain of ${agent.name}`, '', `${agent.name} was merged into ${name} on ${day}. This is what ${agent.name} was for, how it worked and what it knew: follow its instructions for this domain.`,
      '', '## Role', '', agent.domain.trim() || '(none written)', '', '## Instructions', '', agent.instructions.trim() || '(none written)', ...domainRulesLines(ruled, sources[index]!),
      '', '## Memory', '', h.brains.get(agent.id)?.memory.trim() || '(empty)', '',
    ].join('\n') }));
    const own = olds.flatMap((agent, index) => h.notebooks.list(agent.id).notebooks.map(book => ({ entry: book.name, slug: slugs[index]!, agent, text: h.notebooks.get(agent.id, { name: book.name }).text })));
    for (const book of own) {
      const shared = own.filter(other => other.entry === book.entry).length > 1 || taken.has(book.entry);
      books.push({ name: take(shared ? `${book.slug}-${book.entry}` : book.entry), from: book.agent.name, text: book.text });
    }
    const morningOwner = olds.find(agent => [...h.routines.values()].some(routine => routine.agentId === agent.id && routine.builtin === 'morning'))?.id;
    const routines = olds.flatMap(agent => [...h.routines.values()].filter(routine => routine.agentId === agent.id).sort(byCreation).map(routine => {
      const morning = routine.builtin === 'morning' && agent.id === morningOwner;
      const named = `${agent.name}: ${routine.name}`;
      const off = routine.enabled && (agent.status !== 'active' || (routine.builtin === 'morning' && !morning));
      return { from: routine, morning, name: morning || named.length > AGENT_ROUTINE_NAME_MAX ? routine.name : named, enabled: routine.enabled && !off };
    }));
    const triggers = h.triggers.list().filter(trigger => order.includes(trigger.agentId)).sort(byCreation);
    const threads = new Set([...h.watches.filter(watch => order.includes(watch.agentId)).map(watch => watch.threadId), ...h.entrusted.filter(entry => order.includes(entry.agentId)).map(entry => entry.threadId)]);
    const caps = order.map(id => h.runtime(id).dailyBudgetUsd ?? null);
    const budget = caps.includes(null) ? null : Math.min(AGENT_DAILY_BUDGET.max, Math.round(caps.reduce((sum: number, cap) => sum + cap!, 0) * 100) / 100);
    const rights = mergedAgentRights(olds.map(agent => agent.rights));
    const problems: AgentMergeProblem[] = [];
    for (const list of AGENT_RIGHTS_LISTS) if ((rights?.[list].length ?? 0) > AGENT_RIGHTS_LINES_MAX) problems.push({ kind: 'rights', list, lines: rights![list].length, max: AGENT_RIGHTS_LINES_MAX });
    const counts = { notebooks: [books.length, AGENT_NOTEBOOKS_MAX], routines: [routines.filter(routine => !spentAgentRoutine(routine.from)).length, AGENT_ROUTINES_MAX], triggers: [triggers.length, AGENT_TRIGGERS_MAX], mailboxes: [h.mail.list().filter(box => order.includes(box.agentId)).length, AGENT_MAILBOXES_MAX], remote: [h.remote.list().filter(access => order.includes(access.agentId)).length, AGENT_REMOTE_ACCESSES_MAX] } as const;
    for (const [kind, [count, max]] of Object.entries(counts) as [keyof typeof counts, readonly [number, number]][]) if (count > max) problems.push({ kind, count, max });
    // Even with each one's own in its notebook, what they share may not fit.
    if (rules.length > RULES_MAX) problems.push({ kind: 'rules', characters: rules.length, max: RULES_MAX });
    // Their work folders stay where they are, counted within one bound for the whole look; the routines that run a command run in the new one.
    const budgetOfLook = fakeCountBudget();
    const folders = olds.map(agent => h.workFolder(agent.id, budgetOfLook));
    const held = folders.flatMap(folder => folder.work === null ? [] : [folder.work]);
    const checks = routines.filter(routine => !spentAgentRoutine(routine.from) && routine.from.check?.trim()).length;
    const plan: AgentMergePlan = {
      agentIds: [...order], into: order[0]!, notebooks: books.map(book => ({ name: book.name, from: book.from, characters: book.text.length })),
      projects: 0, routines: counts.routines[0], triggers: triggers.length, threads: threads.size,
      connectors: h.connectors(order), budgetUsd: budget,
      rules: { characters: ruled.together.length, max: RULES_MAX, shared: ruled.shared.length, split: ruled.split }, problems,
      ...(held.length === 0 ? {} : { workFolders: { files: held.reduce((sum, work) => sum + work.files, 0), bytes: held.reduce((sum, work) => sum + work.bytes, 0), more: held.some(work => work.more), mochis: held.length } }),
      ...(checks === 0 ? {} : { checks }),
    };
    const map = [
      `# ${name}: map`, '', `${name} was made on ${day} from ${olds.map(agent => agent.name).join(', ')}. Each one's role, instructions and memory are now its notebook: read it with \`boite mochi memory --domain <name>\` when its subject comes up.`,
      '', '## Domains', '', ...olds.map((agent, index) => `- ${agent.name}${agent.domain.trim() ? ` (${agent.domain.trim().split('\n')[0]!.slice(0, 120)})` : ''}: notebook ${slugs[index]}`),
      '', '## Before the merge', '',
      ...olds.map(agent => { const threadId = h.threadOf(agent.id); return `- ${agent.name}'s conversation is archived${threadId ? ` (thread ${threadId})` : ''}; \`boite mochi recall\` finds what it said.`; }),
      ...olds.flatMap((agent, index) => {
        const named = routines.filter(routine => routine.from.agentId === agent.id && routine.from.check?.trim() && !spentAgentRoutine(routine.from)).map(routine => `"${routine.name}"`);
        const folder = folders[index]!.work === null ? null : `${agent.name}'s work folder stays at ${folders[index]!.path}, and you work in a new one.`;
        const commands = named.length === 0 ? null : `${folder === null ? `${agent.name}'s` : 'Its'} routines that run a command: ${named.join(', ')}; check that each works from your work folder before its next run.`;
        return folder === null && commands === null ? [] : [`- ${[folder, commands].filter(Boolean).join(' ')}`];
      }),
      '',
    ].join('\n');
    return { plan, olds, slugs, books, routines, triggers, rights, map, rules, day };
  }

  merge(p: AgentMergeParams): AgentMergeResult {
    const h: FakeMergeHost = this.host;
    const invalid = (message: string): never => { throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message }); };
    if (!Array.isArray(p.agentIds) || p.agentIds.some(id => typeof id !== 'string')) invalid('agentIds: expected a list of mochi ids');
    const name = typeof p.name === 'string' ? p.name.trim() : '';
    if (!name || name.length > 100) invalid('name: expected 1 to 100 characters');
    const agentIds = [...new Set(p.agentIds)];
    if (agentIds.length < 2) h.refuse('agentIds: expected two or more mochis of this machine');
    if (!agentIds.includes(p.into)) h.refuse('into: expected one of agentIds, the mochi whose face and route the merged one takes');
    const order = [p.into, ...agentIds.filter(id => id !== p.into)];
    for (const id of order) {
      const agent = h.profiles.get(id);
      if (!agent) h.refuse(`agentIds: no mochi ${id} on this machine; a mochi of another machine moves here before it merges`);
      if (agent.status === 'archived') h.refuse(`agentIds: ${agent.name} is archived; restore it first`);
      const blocked = this.#block(agent);
      if (blocked) h.refuse(`agentIds: ${agent.name} cannot be merged now: ${MERGE_BLOCKS[blocked]}`);
    }
    const layout = this.#layout(order, name);
    const at = Date.now();
    if (layout.plan.problems.length) h.refuse('agents.merge: the merged mochi would pass what a mochi holds; nothing was merged');
    const into = layout.olds[0]!;
    const permissionMode = strictestPermissionMode(layout.olds.map(agent => agent.selection.permissionMode));
    // As the core: its role starts as its domains' names, its instructions with where each one's notebook is.
    const agent = h.stamp({
      name, domain: mergedRole(layout.olds.map(old => old.name)), avatar: agentFaceAvatar(into.id, into.avatar), selection: { ...into.selection, permissionMode },
      instructions: mergedInstructions(name, layout.day, layout.olds.map((old, index) => ({ from: old.name, notebook: layout.slugs[index]! }))),
      status: layout.olds.every(old => old.status === 'paused') ? 'paused' as const : 'active' as const, projectIds: [],
      ...(into.pinned === true ? { pinned: true } : {}), ...(into.notify !== undefined ? { notify: into.notify } : {}), ...(into.watchMinutes != null ? { watchMinutes: into.watchMinutes } : {}),
      ...(layout.rights !== null ? { rights: layout.rights } : {}),
    }, undefined, 'agent') as AgentProfile;
    h.profiles.set(agent.id, agent);
    h.place(agent);
    const configs = order.map(id => h.runtime(id));
    const base = configs[0]!;
    h.configs.set(agent.id, {
      ...base, defaultRoute: agent.selection, allowedRoutes: base.allowedRoutes.map(route => ({ ...route, permissionMode })),
      subagents: { ...base.subagents, enabled: configs.every(c => c.subagents.enabled), paused: configs.some(c => c.subagents.paused), anyModel: configs.every(c => c.subagents.anyModel !== false) },
      addProjects: configs.every(c => c.addProjects === true), dailyBudgetUsd: layout.plan.budgetUsd,
    });
    h.brains.set(agent.id, { path: '', instructions: layout.rules, memory: layout.map, revision: '1' });
    for (const book of layout.books) h.notebooks.put(agent.id, book.name, book.text);
    h.grants = h.grants.map(grant => grant.agentIds !== null && (order.every(id => grant.agentIds!.includes(id)) || (grant.accountId === agent.selection.accountId && grant.agentIds.includes(into.id)))
      ? { ...grant, agentIds: [...grant.agentIds, agent.id] } : grant);
    h.gatherConnectors(agent.id, order);
    const copied = new Map<string, string[]>();
    for (const routine of layout.routines) {
      const { id: _id, revision: _revision, createdAt: _created, updatedAt: _updated, builtin: _builtin, ...kept } = routine.from;
      const nextAt = !routine.enabled ? null : kept.nextAt ?? (kept.schedule.kind === 'once' ? null : nextAgentOccurrence(kept.schedule, Date.now()));
      const copy = h.stamp({ ...kept, agentId: agent.id, name: routine.name, enabled: routine.enabled, lastTurnId: null, nextAt, ...(routine.morning ? { builtin: 'morning' as const } : {}) }, undefined, 'routine') as AgentRoutine;
      h.routines.set(copy.id, copy);
      copied.set(routine.from.agentId, [...copied.get(routine.from.agentId) ?? [], copy.id]);
    }
    // Its list of domains, a card each in its settings, as the core's `domains.json`.
    h.domains.put(agent.id, { v: 1, at, domains: layout.olds.map((old, index) => ({
      notebook: layout.slugs[index]!, parts: [], name: old.name, from: old.name, agentId: old.id, avatar: agentFaceAvatar(old.id, old.avatar), routineIds: copied.get(old.id) ?? [],
    })) });
    const triggers = layout.triggers.map(trigger => ({ id: trigger.id, agentId: trigger.agentId, enabled: trigger.enabled }));
    for (const trigger of layout.triggers) h.triggers.handOver(trigger.id, agent.id, trigger.enabled && h.profile(trigger.agentId).status === 'active');
    const mailboxes = h.mail.list().filter(box => order.includes(box.agentId)).map(box => ({ id: box.id, agentId: box.agentId }));
    for (const box of mailboxes) h.mail.handOver(box.id, agent.id);
    // Remote accesses keep their token; a name two of them share takes its old mochi's name after it.
    const remote = h.remote.list().filter(access => order.includes(access.agentId)).sort(byCreation).map(access => ({ id: access.id, agentId: access.agentId, name: access.name }));
    const names = new Set<string>();
    for (const access of remote) {
      const name = distinctRemoteName(access.name, h.profile(access.agentId).name, names);
      names.add(name.toLowerCase());
      h.remote.handOver(access.id, agent.id, name);
    }
    const desk = new Map<string, AgentWatch>();
    for (const watch of h.watches) {
      const held = desk.get(watch.threadId);
      if (order.includes(watch.agentId) && (!held || firmerWatch(watch.origin, held.origin))) desk.set(watch.threadId, { ...structuredClone(watch), agentId: agent.id });
    }
    h.watches.push(...desk.values());
    const entrusted = h.entrusted.filter(entry => order.includes(entry.agentId)).map(entry => ({ threadId: entry.threadId, agentId: entry.agentId }));
    h.entrusted = h.entrusted.map(entry => order.includes(entry.agentId) ? { ...entry, agentId: agent.id } : entry);
    const threadId = h.makeThread(agent);
    for (const old of layout.olds) {
      h.profiles.set(old.id, h.stamp({ ...old, status: 'archived' as const }, old, 'agent') as AgentProfile);
      const own = h.threadOf(old.id);
      if (own) h.archiveThread(own);
      this.#mergedInto.set(old.id, agent.id);
    }
    this.#merges.set(agent.id, {
      at, agentId: agent.id, into: into.id, from: layout.olds.map(old => ({ agentId: old.id, name: old.name, status: old.status === 'paused' ? 'paused' : 'active' })),
      triggers, mailboxes, remote, entrusted, follows: [...desk.keys()],
    });
    if (agent.status === 'active') h.wake(agent.id, MERGE_PROMPT, 'event', 'Just merged');
    h.bump();
    return { agentId: agent.id, threadId, name, from: layout.olds.map(old => old.name) };
  }

  #undoBlock(record: FakeMerge): AgentMergeUndoBlock | null {
    const h: FakeMergeHost = this.host;
    const merged = h.profiles.get(record.agentId);
    const olds = record.from.map(old => h.profiles.get(old.agentId));
    if (!merged || olds.some(old => !old)) return 'gone';
    if (this.#mergedInto.has(record.agentId)) return 'merged-again';
    if (olds.some(old => old!.status !== 'archived')) return 'restored';
    const blocked = merged.status === 'archived' ? null : this.#block(merged);
    return blocked === 'busy' || blocked === 'waiting' || blocked === 'moving' ? 'busy' : null;
  }

  /** A merged mochi's merge, while it may be undone or says why not; null for any other mochi. */
  info(agentId: string): AgentMergeInfo | null {
    const record = this.#merges.get(agentId);
    if (!record || record.undoneAt !== undefined) return null;
    return { at: record.at, from: record.from.map(old => ({ agentId: old.agentId, name: old.name })), undo: this.#undoBlock(record) };
  }

  undo(agentId: string): RpcResult<'agents.merge.undo'> {
    const h: FakeMergeHost = this.host;
    const record = this.#merges.get(agentId);
    if (!record || record.undoneAt !== undefined) h.refuse(`agentId: ${agentId} is no merged mochi, or its merge was undone already`);
    const blocked = this.#undoBlock(record);
    if (blocked) h.refuse(`agents.merge.undo: ${MERGE_UNDO_BLOCKS[blocked]}`);
    for (const old of record.from) {
      const agent = h.profile(old.agentId);
      h.profiles.set(agent.id, h.stamp({ ...agent, status: old.status }, agent, 'agent') as AgentProfile);
      const own = h.threadOf(agent.id);
      if (own) h.restoreThread(own);
      this.#mergedInto.delete(agent.id);
    }
    const owners = new Map<string, string>();
    for (const box of h.mail.list(agentId)) {
      const owner = record.mailboxes.find(entry => entry.id === box.id)?.agentId ?? record.into;
      h.mail.handOver(box.id, owner);
      owners.set(box.id, owner);
    }
    for (const access of h.remote.list(null).filter(entry => entry.agentId === agentId)) {
      const before = record.remote.find(entry => entry.id === access.id);
      h.remote.handOver(access.id, before?.agentId ?? record.into, before?.name ?? access.name);
    }
    for (const trigger of h.triggers.list().filter(entry => entry.agentId === agentId)) {
      const before = record.triggers.find(entry => entry.id === trigger.id);
      const owner = (trigger.source.kind === 'mail' ? owners.get(trigger.source.mailboxId) : undefined) ?? before?.agentId ?? record.into;
      h.triggers.handOver(trigger.id, owner, before?.enabled ?? trigger.enabled);
    }
    h.entrusted = h.entrusted.map(entry => entry.agentId === agentId ? { ...entry, agentId: record.entrusted.find(before => before.threadId === entry.threadId)?.agentId ?? record.into } : entry);
    // One that ended since, or went to another mochi, leaves the desk of the mochi that had it, as it left the merged one's.
    const ended = record.entrusted.filter(before => !h.entrusted.some(entry => entry.threadId === before.threadId && entry.agentId === before.agentId));
    for (const before of ended) h.release(before.agentId, before.threadId);
    const olds = record.from.map(old => old.agentId);
    const desk = h.watches.filter(watch => watch.agentId === agentId);
    const gained = desk.filter(watch => {
      const held = h.watches.filter(kept => olds.includes(kept.agentId) && kept.threadId === watch.threadId);
      return held.length ? held.every(kept => firmerWatch(watch.origin, kept.origin)) : !record.follows.includes(watch.threadId) || ended.some(before => before.threadId === watch.threadId);
    });
    h.watches = h.watches.filter(watch => watch.agentId !== agentId && !gained.some(own => watch.agentId === record.into && watch.threadId === own.threadId));
    for (const watch of gained) h.watches.push({ ...watch, agentId: record.into });
    // A thread entrusted since brings `into` its follow, even one that another of them already held as firmly.
    for (const { threadId } of h.entrusted.filter(entry => entry.agentId === record.into && !record.entrusted.some(before => before.threadId === entry.threadId))) {
      const own = desk.find(watch => watch.coreId === undefined && watch.threadId === threadId);
      if (own && !h.watches.some(watch => watch.agentId === record.into && watch.coreId === undefined && watch.threadId === threadId)) h.watches.push({ ...own, agentId: record.into, origin: 'entrusted' });
    }
    const merged = h.profile(agentId);
    h.profiles.set(merged.id, h.stamp({ ...merged, status: 'archived' as const }, merged, 'agent') as AgentProfile);
    const own = h.threadOf(merged.id);
    if (own) h.archiveThread(own);
    record.undoneAt = Date.now();
    h.bump();
    return { agentIds: record.from.map(old => old.agentId) };
  }
}
