/**
 * Several mochis of this machine merged into one new mochi (`agents.merge`),
 * and the merge undone (`agents.merge.undo`). Owner only (access.ts).
 *
 * The merged mochi is new: its own id, thread and conversation. Its memory
 * stays light: MEMORY.md is a short map, and each old mochi becomes a notebook
 * named after it (its role, instructions, memory, routines, and the open items
 * the merged list had no room for), read when its subject comes up. Their own
 * notebooks, skills, run checkpoints and other brain files are copied, a name
 * two of them share taken apart by the old mochi's name, never overwritten.
 * Their open items join one OPEN.md with their mochi's name in front; their
 * older notes join under one heading each. Their brain rules (AGENTS.md) join
 * after Boite's start: a marked block (`<!-- name -->` … `<!-- /name -->`) or
 * a section two of them hold the same is kept once, then each one's own under
 * its name. Past what a turn reads of AGENTS.md, each one's own go whole to
 * the notebook of its domain (section "Brain rules") and AGENTS.md keeps the
 * shared parts and one line per domain: nothing is cut.
 *
 * Projects are their union; routines are copied (one morning brief stays on),
 * triggers and remote accesses change hands with their address and secret; the desk, entrusted
 * threads, waiting facts, decision books, connector choices and team places
 * go to the merged mochi. Rights and permission mode take the strictest of
 * theirs; route, account and ways of writing come from `into`, the mochi whose
 * menu opened the screen.
 *
 * All or nothing: the brain is written first, in a new folder a setting names
 * (`agents:merging:`); one write then creates the mochi, moves what moves and
 * archives the old ones. A failure before it commits removes the folder; a
 * crash leaves the setting, and the next start removes it. The old mochis keep
 * everything they held, so an undo puts them back as they were. Their work
 * folders stay where they are: the merged mochi works in a new one, and its
 * map names each old folder and the routines whose command ran there.
 */
import { constants, copyFileSync, existsSync, lstatSync, mkdirSync, readdirSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import {
  AGENT_DAILY_BUDGET, AGENT_DOMAINS_FILE, AGENT_NOTEBOOK_MAX, AGENT_NOTEBOOK_NAME_MAX, AGENT_NOTEBOOKS_MAX, AGENT_OPEN_FILE, AGENT_OPEN_HEADER, AGENT_OPEN_ITEMS_MAX, AGENT_OPEN_MAX,
  AGENT_OPEN_TEXT_MAX, AGENT_RIGHTS_LINES_MAX, AGENT_RIGHTS_LISTS, AGENT_ROUTINE_NAME_MAX, AGENT_ROUTINES_MAX, AGENT_TRIGGERS_MAX, AGENT_MAILBOXES_MAX, AGENT_REMOTE_ACCESSES_MAX, distinctRemoteName,
  mergedAgentRights, mergedInstructions, mergedRole, agentFaceAvatar, notebookName, openItemLine, parseOpenItem, domainRulesLines, mergedRulesFile, rulesTogether, spentAgentRoutine, strictestPermissionMode,
  type AgentDomainsFile, type AgentMergeBlock, type AgentMergeCandidate, type AgentMergeInfo, type AgentMergeParams, type AgentMergePlan, type AgentMergePreview, type AgentMergeProblem,
  type AgentMergeResult, type AgentMergeUndoBlock, type AgentOpenItem, type AgentProfile, type AgentRoutine, type AgentRuntimeConfig, type AgentSession,
  type AgentTrigger, type RpcParams, type RpcResult, type WorkFolderCount,
} from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf, refused } from '../errors.ts';
import { newId } from '../ids.ts';
import { checkBrainPath, createBrainFile, readBrainFile, TEMPORARY_FILE } from './brain-files.ts';
import { MEMORY_ARCHIVE } from './context.ts';
import { firmerFollow, joinDesks } from './desk-follows.ts';
import { NOTEBOOKS } from './notebooks.ts';
import { ARCHIVE_HEADER } from './open-items.ts';
import { BRAIN_FILES } from './resident.ts';
import { nextOccurrence, scheduleText } from './routines.ts';
import type { AgentStore } from './store.ts';
import { ids, object, text } from './validation.ts';
import { countBudget, countWorkFolder, workFolderOf } from './work-folder.ts';

/** A brain being written for a merge that has not committed: `{ path, workspace, at }`, by the new mochi's id. */
const MERGING = 'agents:merging:';
/** What a merge did, by the merged mochi's id (`MergeRecord`): what its undo puts back. */
const MERGE = 'agents:merge:';
/** The merged mochi an old one went into, by the old one's id, until the merge is undone. */
const MERGED_INTO = 'agents:merged-into:';
/** What a turn reads of AGENTS.md (`AGENTS_MD_MAX` in `context.ts`) and the skills its context lists (`SKILLS_MAX`). */
const RULES_MAX = 32_000;
const SKILLS_MAX = 50;
/** Maximum number of profiles to merge and length of a name. */
const MERGE_PROFILES_MAX = 50;
const NAME_MAX = 100;
/** An old mochi's notebook name, short enough for `-<part>` and for the names it prefixes. */
const SLUG_MAX = 24;
const ORDER: Record<AgentOpenItem['state'], number> = { 'waits user': 0, doing: 1, 'waits other': 2 };
/** The brain entries the merge writes itself; any other is copied. */
const OWN = new Set(['agents.md', 'memory.md', AGENT_OPEN_FILE.toLowerCase(), MEMORY_ARCHIVE.toLowerCase(), AGENT_DOMAINS_FILE, NOTEBOOKS, 'skills', 'runs']);
/** A temporary file `rewriteBrainFile` left behind. */
const TEMPORARY = TEMPORARY_FILE;

export const MERGE_PROMPT = 'You were just made by merging other mochis, now archived. Your MEMORY.md is a short map: read it, then the notebook of each domain it lists. '
  + 'Introduce yourself to the user in two sentences: who you are now and which domains you follow. '
  + 'Then list your routines (`boite mochi routines`): those of the old mochis carry their names. Propose, one line each, which could be combined or removed, and change none until the user says which.';
/** Added to `MERGE_PROMPT` when their rules went to the notebooks of their domains. */
export const MERGE_RULES_PROMPT ='Their brain rules were too long together for your AGENTS.md, so each one\'s are whole in the notebook of its domain, section "Brain rules", and AGENTS.md lists where. '
  + 'Read them, then propose to the user a few short rules common to all your domains that AGENTS.md could hold; write nothing until the user says which.';

const BLOCKS: Record<AgentMergeBlock, string> = {
  builtin: 'Boite ships it, and a built-in mochi is never merged',
  busy: 'it is at work; wait until its turn and those below it end',
  waiting: 'a question, a decision card or a permission waits for the user on it, which archiving would drop; answer it first',
  moving: 'it is moving to another machine',
};
const UNDO_BLOCKS: Record<AgentMergeUndoBlock, string> = {
  gone: 'one of the mochis it was made of, or the merged one, was deleted',
  restored: 'one of the mochis it was made of was restored meanwhile',
  'merged-again': 'it was merged again into another mochi; undo that merge first',
  busy: 'it is at work or waits on the user; wait until it is free',
};

/** What `AgentStore` lends this file: its thread, its wakes and what a new mochi starts with stay the store's. */
export interface MergeHooks {
  createThread(agent: AgentProfile, lost: AgentSession | null): AgentSession;
  forgetThread(threadId: string): void;
  wakeSoon(agent: AgentProfile, key: string, label: string, prompt: string): void;
  /** The settings a new mochi starts with: no morning brief to offer, no instructions of the user's to tell. */
  born(agentId: string): void;
}

interface Staged { path: string; workspace: string; at: number }

/** What a merge did, for its undo. */
interface MergeRecord {
  v: 1;
  at: number;
  agentId: string;
  into: string;
  from: { agentId: string; name: string; status: 'active' | 'paused'; threadId: string | null }[];
  /** Each trigger that changed hands, with its owner and switch before. */
  triggers: { id: string; agentId: string; enabled: boolean }[];
  /** Each mailbox that changed hands with its owner before; absent from a record written before mailboxes moved. */
  mailboxes?: { id: string; agentId: string }[];
  /** Each remote access that changed hands with its owner and name before; absent from a record written before they moved. */
  remote?: { id: string; agentId: string; name: string }[];
  entrusted: { threadId: string; agentId: string }[];
  /** The desk threads the merged mochi took over: one it follows besides these goes to `into` on undo. */
  follows: string[];
  undoneAt?: number;
}

/** One old mochi as the merge reads it. */
interface Source {
  agent: AgentProfile;
  brain: string;
  /** Its notebook's name in the merged brain. */
  slug: string;
  rules: string;
  memory: string;
  open: string | null;
  archive: string | null;
  /** Entries of its notebooks folder that are notebooks, by name. */
  notebooks: string[];
  /** The other entries of that folder, of `skills/` and of `runs/`, and those at its top. */
  notebookOthers: string[];
  skills: string[];
  runs: string[];
  others: string[];
  routines: AgentRoutine[];
  triggers: AgentTrigger[];
  /** Its work folder, which stays where it is: its path, and what it holds, null when nothing. */
  workFolder: string;
  work: WorkFolderCount | null;
}

interface CopiedRoutine { from: AgentRoutine; agent: string; id: string; name: string; enabled: boolean; morning: boolean; off: 'paused' | 'morning' | null }

/** The merged brain before anything is written: texts by path, files and folders to copy, and the counts the plan checks. */
interface Layout {
  texts: Map<string, string>;
  copies: { from: string; to: string }[];
  notebooks: { name: string; from: string; characters: number }[];
  domains: Map<string, string[]>;
  routines: CopiedRoutine[];
  skills: number;
  /** What the merged AGENTS.md holds, in characters. */
  rules: number;
  /** Their rules together before any went to a notebook, the parts they share, and whether each one's went to its domain's notebook. */
  rulesPlan: NonNullable<AgentMergePlan['rules']>;
}

const day = (at: number): string => new Date(at).toISOString().slice(0, 10);
const names = (list: readonly string[]): string => list.length < 2 ? list.join('') : `${list.slice(0, -1).join(', ')} and ${list.at(-1)}`;

/** The notebook name a mochi's name gives: lowercase letters, digits, `-` and `_`. */
function slugOf(name: string): string {
  const base = name.normalize('NFC').toLowerCase().replace(/[^\p{L}\p{M}\p{N}_-]+/gu, '-').replace(/^[^\p{L}\p{N}]+/u, '').slice(0, SLUG_MAX).replace(/[-_]+$/, '');
  const checked = notebookName(base);
  return 'refused' in checked ? 'mochi' : checked.name;
}

/** Names one folder hands out, in any case once: the wanted one, else numbered. */
class Names {
  readonly #taken = new Set<string>();
  constructor(readonly max = AGENT_NOTEBOOK_NAME_MAX) {}
  has(name: string): boolean { return this.#taken.has(name.toLowerCase()); }
  list(): string[] { return [...this.#taken]; }
  take(wanted: string): string {
    let name = wanted.slice(0, this.max);
    for (let n = 2; this.has(name); n++) name = `${wanted.slice(0, this.max - String(n).length - 1)}-${n}`;
    this.#taken.add(name.toLowerCase());
    return name;
  }
}

/**
 * The entries of one folder across the old brains, placed in the merged one:
 * each keeps its name unless another brain has one of the same `key`, or the
 * name is reserved; then each becomes `<slug>-<name>`.
 */
function place(sources: readonly Source[], entries: (source: Source) => readonly string[], key: (entry: string) => string, taken: Names): Map<Source, Map<string, string>> {
  const count = new Map<string, number>();
  for (const source of sources) for (const entry of entries(source)) count.set(key(entry).toLowerCase(), (count.get(key(entry).toLowerCase()) ?? 0) + 1);
  const placed = new Map<Source, Map<string, string>>();
  for (const source of sources) {
    const own = new Map<string, string>();
    for (const entry of entries(source)) {
      const shared = (count.get(key(entry).toLowerCase()) ?? 0) > 1 || taken.has(entry);
      own.set(entry, taken.take(shared ? `${source.slug}-${entry}` : entry));
    }
    placed.set(source, own);
  }
  return placed;
}

/** A notebook's text split into notebooks of `AGENT_NOTEBOOK_MAX` characters at most, each under its own heading. */
function split(heading: (part: number) => string, body: string): string[] {
  const parts: string[] = [];
  let current = '';
  const room = () => AGENT_NOTEBOOK_MAX - heading(parts.length + 1).length - 3;
  for (const line of body.split('\n')) {
    let rest = line;
    for (;;) {
      const piece = current ? `\n${rest}` : rest;
      if (piece.length <= room() - current.length) { current += piece; break; }
      if (!current) { current = rest.slice(0, room()); rest = rest.slice(room()); }
      parts.push(current);
      current = '';
      if (!rest) break;
    }
  }
  if (current || !parts.length) parts.push(current);
  return parts.map((part, index) => `${heading(index + 1)}\n\n${part}\n`);
}

const problemText = (problem: AgentMergeProblem): string => problem.kind === 'rights' ? `its ${problem.list} list would hold ${problem.lines} lines, past ${problem.max}`
  : problem.kind === 'rules' ? `its brain rules (AGENTS.md) would hold ${problem.characters} characters, past ${problem.max}`
    : `it would hold ${problem.count} ${problem.kind}, past ${problem.max}`;

export class BotMerges {
  readonly #core: Core;
  readonly #store: AgentStore;
  readonly #hooks: MergeHooks;
  /** A test makes the merge's write fail here, after everything but the commit. */
  failBeforeCommit: (() => void) | null = null;
  constructor(core: Core, store: AgentStore, hooks: MergeHooks) {
    this.#core = core;
    this.#store = store;
    this.#hooks = hooks;
    // A merge the core stopped before its write committed: its brain goes, nothing else was written.
    for (const row of core.journal.db.query(`SELECT key FROM settings WHERE key LIKE '${MERGING}%'`).all() as { key: string }[]) {
      const agentId = row.key.slice(MERGING.length);
      try {
        if (store.records.find('profile', agentId) === null) this.#discard(agentId);
        else core.journal.deleteSetting(row.key);
      } catch (error) { core.log('warn', `merge ${agentId} left unfinished: ${messageOf(error)}`); }
    }
  }

  // -- what may be merged -------------------------------------------------------

  /** The names of the mochis this one was made of while its merge may still be undone here; none otherwise. A move ends that (`move.ts`). */
  madeOf(agentId: string): string[] {
    const record = this.#core.journal.getSetting(`${MERGE}${agentId}`) as MergeRecord | undefined;
    return record === undefined || record.undoneAt !== undefined ? [] : record.from.map(from => from.name);
  }

  /** The threads below each mochi thread that are not archived, by that thread. */
  #below(): Map<string, string[]> {
    const children = this.#core.journal.listChildThreads();
    const parent = new Map(children.map(child => [child.id, child.parentThreadId!]));
    const below = new Map<string, string[]>();
    for (const child of children) {
      if (child.archived) continue;
      let root = child.id;
      const seen = new Set([root]);
      for (let up = parent.get(root); up !== undefined && !seen.has(up); up = parent.get(root)) { seen.add(up); root = up; }
      below.set(root, [...below.get(root) ?? [], child.id]);
    }
    return below;
  }

  /** Why this mochi cannot be merged now, or null. `below` null reads its own thread only: what its status shows. */
  #block(agent: AgentProfile, below: Map<string, string[]> | null): AgentMergeBlock | null {
    if (agent.builtin !== undefined) return 'builtin';
    if (this.#store.moves.moving(agent.id)) return 'moving';
    const own = this.#store.sessionOf(agent.id)?.threadId;
    const threads = own === undefined ? [] : [own, ...below?.get(own) ?? []];
    const statuses = threads.map(id => this.#core.journal.getThread(id)?.status);
    if (statuses.some(status => status === 'running' || status === 'queued') || threads.some(id => this.#core.threads.isBusy(id))
      || this.#store.memory.passRunning(agent.id) || this.#store.memory.tidy.running(agent.id)) return 'busy';
    if (statuses.includes('waiting') || threads.some(id => this.#core.threads.listQuestions(id).length > 0 || this.#core.threads.listPermissions(id).length > 0)) return 'waiting';
    return null;
  }

  /** Characters of its MEMORY.md and notebooks. */
  #memory(agent: AgentProfile): number {
    try {
      const brain = this.#store.resident.brain(agent.id);
      return brain.memory.length + this.#store.memory.notebooks.list(brain.path).reduce((sum, notebook) => sum + notebook.characters, 0);
    } catch { return 0; }
  }

  preview(params: RpcParams<'agents.merge.preview'>): RpcResult<'agents.merge.preview'> {
    object(params, 'params');
    const wanted = ids(params.agentIds ?? [], 'agentIds', MERGE_PROFILES_MAX);
    const below = this.#below();
    const candidates: AgentMergeCandidate[] = this.#store.records.list('profile').filter(agent => agent.status !== 'archived').map(agent => ({
      agentId: agent.id, name: agent.name, domain: agent.domain, avatar: agent.avatar, status: agent.status === 'paused' ? 'paused' : 'active',
      memory: this.#memory(agent), blocked: this.#block(agent, below),
    }));
    const checked = wanted.filter(id => candidates.some(candidate => candidate.agentId === id && candidate.blocked === null));
    if (checked.length < 2) return { candidates, plan: null } satisfies AgentMergePreview;
    const into = params.into !== undefined && checked.includes(params.into) ? params.into : checked[0]!;
    const order = [into, ...checked.filter(id => id !== into)];
    const sources = this.#sources(order);
    const intoName = sources[0]!.agent.name;
    return { candidates, plan: this.#plan(sources, this.#layout(sources, intoName, Date.now())) };
  }

  // -- the merged brain -----------------------------------------------------------

  #sources(order: readonly string[]): Source[] {
    const root = this.#store.resident.brainRoot().path;
    const routines = this.#store.records.list('routine');
    const triggers = this.#store.records.list('trigger');
    const slugs = new Names(SLUG_MAX);
    // Their work folders, counted within one bound for the whole look.
    const budget = countBudget();
    const entries = (folder: string): string[] => {
      try { checkBrainPath(root, folder, true); return readdirSync(folder).filter(entry => !TEMPORARY.test(entry)).sort(); } catch { return []; }
    };
    return order.map(id => {
      const agent = this.#store.records.get('profile', id);
      const brain = this.#store.resident.brain(id);
      checkBrainPath(root, brain.path, true);
      let archive: string | null = null;
      try { archive = readBrainFile(root, join(brain.path, MEMORY_ARCHIVE)); } catch (error) { if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error; }
      const shelf = entries(join(brain.path, NOTEBOOKS));
      const isNotebook = (entry: string) => {
        const name = entry.endsWith('.md') ? entry.slice(0, -3) : '';
        const checked = notebookName(name);
        return !('refused' in checked) && checked.name === name;
      };
      const workFolder = workFolderOf(this.#core.dataDir, id);
      return {
        agent, brain: brain.path, slug: slugs.take(slugOf(agent.name)), rules: brain.instructions, memory: brain.memory,
        open: this.#store.memory.open.read(brain.path), archive,
        notebooks: shelf.filter(isNotebook).map(entry => entry.slice(0, -3)), notebookOthers: shelf.filter(entry => !isNotebook(entry)),
        skills: entries(join(brain.path, 'skills')), runs: entries(join(brain.path, 'runs')),
        others: entries(brain.path).filter(entry => !OWN.has(entry.toLowerCase())),
        routines: routines.filter(routine => routine.agentId === id), triggers: triggers.filter(trigger => trigger.agentId === id),
        workFolder, work: countWorkFolder(workFolder, budget),
      };
    });
  }

  /** Every old mochi's open items in one list, its name in front, within the list's caps; the rest stays with its notebook. */
  #open(sources: readonly Source[]): { file: string | null; overflow: Map<Source, string[]>; notes: Map<Source, string[]> } {
    const header = new Set(AGENT_OPEN_HEADER.split('\n').map(line => line.trim()).filter(Boolean));
    const archived = new Map(sources.map(source => [source, new Set([...(source.archive ?? '').matchAll(/\[([a-z0-9]{3,12})\]/g)].map(match => match[1]!))]));
    const entries: { source: Source; index: number; position: number; line: string; item: AgentOpenItem }[] = [];
    const notes = new Map<Source, string[]>();
    const overflow = new Map<Source, string[]>(sources.map(source => [source, []]));
    sources.forEach((source, index) => {
      const lines = (source.open ?? '').split('\n');
      notes.set(source, lines.filter(line => line.trim() && !parseOpenItem(line) && !header.has(line.trim())));
      lines.forEach((line, position) => { const item = parseOpenItem(line); if (item) entries.push({ source, index, position, line, item }); });
    });
    const taken = new Set<string>([...entries.map(entry => entry.item.id), ...[...archived.values()].flatMap(set => [...set])]);
    const given = new Set<string>();
    const kept: { order: [number, number, number]; line: string; source: Source; original: string }[] = [];
    for (const entry of entries) {
      const { source, item } = entry;
      // An id another of them used, here or in its older notes, gets a new one: `boite mochi open` names one item per id.
      const clash = given.has(item.id) || sources.some(other => other !== source && archived.get(other)!.has(item.id));
      const id = clash ? this.#store.memory.open.newId(sources[0]!.brain, taken) : item.id;
      taken.add(id); given.add(id);
      const prefix = `${source.agent.name}: `;
      const named = item.text.startsWith(prefix) ? item.text : `${prefix}${item.text}`;
      if (named.length > AGENT_OPEN_TEXT_MAX) { overflow.get(source)!.push(entry.line.trim()); continue; }
      kept.push({ order: [ORDER[item.state], entry.index, entry.position], line: openItemLine({ ...item, id, text: named }), source, original: entry.line.trim() });
    }
    kept.sort((a, b) => a.order[0] - b.order[0] || a.order[1] - b.order[1] || a.order[2] - b.order[2]);
    const lines: string[] = [];
    let length = AGENT_OPEN_HEADER.length;
    for (const entry of kept) {
      if (lines.length < AGENT_OPEN_ITEMS_MAX && length + entry.line.length + 1 <= AGENT_OPEN_MAX) { lines.push(entry.line); length += entry.line.length + 1; }
      else overflow.get(entry.source)!.push(entry.original);
    }
    return { file: lines.length ? `${AGENT_OPEN_HEADER}${lines.join('\n')}\n` : null, overflow, notes };
  }

  #layout(sources: readonly Source[], name: string, at: number): Layout {
    const date = day(at);
    const texts = new Map<string, string>();
    const copies: Layout['copies'] = [];
    const notebooks: Layout['notebooks'] = [];
    const domains = new Map<string, string[]>();

    // Routines: each copied under its mochi's name; one morning brief stays on, and nothing a paused mochi kept off runs.
    const morningOwner = sources.find(source => source.routines.some(routine => routine.builtin === 'morning'))?.agent.id;
    const routines: CopiedRoutine[] = sources.flatMap(source => source.routines.map(routine => {
      const morning = routine.builtin === 'morning' && source.agent.id === morningOwner;
      const spare = routine.builtin === 'morning' && !morning;
      const named = `${source.agent.name}: ${routine.name}`;
      const off = !routine.enabled ? null : source.agent.status !== 'active' ? 'paused' as const : spare ? 'morning' as const : null;
      return { from: routine, agent: source.agent.name, id: newId('agt_routine_'), name: morning || named.length > AGENT_ROUTINE_NAME_MAX ? routine.name : named, enabled: routine.enabled && off === null, morning, off };
    }));

    const open = this.#open(sources);
    if (open.file !== null) texts.set(AGENT_OPEN_FILE, open.file);

    // Brain rules: Boite's start, the parts they share once, then each one's own under its name. Past what a turn
    // reads, each one's own go whole to the notebook of its domain, and AGENTS.md says where: nothing is cut.
    const base = BRAIN_FILES['AGENTS.md']!;
    // Counted and written by the code the fake client counts and writes them with (`agent-merge-rules.ts` in contracts).
    const merged = rulesTogether(sources, base, RULES_MAX);

    // One notebook per old mochi, split past what a notebook holds.
    const shelf = new Names();
    for (const source of sources) shelf.take(source.slug);
    const domainParts = new Map<Source, string[]>();
    for (const source of sources) {
      const own = routines.filter(routine => routine.agent === source.agent.name && sources.find(other => other.routines.includes(routine.from)) === source);
      const body = [
        `${source.agent.name} was merged into ${name} on ${date}. This is what ${source.agent.name} was for, how it worked and what it knew: follow its instructions for this domain.`,
        '', '## Role', '', source.agent.domain.trim() || '(none written)',
        '', '## Instructions', '', source.agent.instructions.trim() || '(none written)',
        ...domainRulesLines(merged, source),
        '', '## Memory', '', source.memory.trim() || '(empty)',
        ...(own.length ? ['', '## Routines', '', ...own.map(routine => `- "${routine.from.name}" is now "${routine.name}" (${scheduleText(routine.from.schedule)})${routine.off === 'paused' ? `, off: ${source.agent.name} was paused` : routine.off === 'morning' ? `, off: ${name} keeps one morning brief` : !routine.from.enabled ? ', off as it was' : ''}`)] : []),
        ...(open.overflow.get(source)!.length ? ['', '## Open items moved here', '', `${name}'s open list had no room for these; they are as ${source.agent.name} wrote them.`, '', ...open.overflow.get(source)!] : []),
        ...(open.notes.get(source)!.length ? ['', '## Notes from its open list', '', ...open.notes.get(source)!] : []),
      ].join('\n');
      const parts = split(part => `# ${part === 1 ? source.slug : `${source.slug}-${part}`}: domain of ${source.agent.name}${part === 1 ? '' : ` (part ${part})`}`, body);
      const partNames = parts.map((_, index) => index === 0 ? source.slug : shelf.take(`${source.slug}-${index + 1}`));
      partNames.forEach((part, index) => {
        texts.set(join(NOTEBOOKS, `${part}.md`), parts[index]!);
        notebooks.push({ name: part, from: source.agent.name, characters: parts[index]!.length });
      });
      domainParts.set(source, partNames);
    }
    // The list of its domains, a card each in its settings (`agents/domains.ts`).
    const domainList: AgentDomainsFile = { v: 1, at, domains: sources.map(source => ({
      notebook: source.slug, parts: domainParts.get(source)!.slice(1), name: source.agent.name, from: source.agent.name, agentId: source.agent.id,
      avatar: agentFaceAvatar(source.agent.id, source.agent.avatar), routineIds: routines.filter(routine => source.routines.includes(routine.from)).map(routine => routine.id),
    })) };
    texts.set(AGENT_DOMAINS_FILE, `${JSON.stringify(domainList, null, 2)}\n`);

    // Their own notebooks, a name two of them share taken apart.
    const ownNotebooks = place(sources, source => source.notebooks, entry => entry, shelf);
    for (const source of sources) {
      const kept: string[] = [];
      for (const [from, to] of ownNotebooks.get(source)!) {
        const path = join(source.brain, NOTEBOOKS, `${from}.md`);
        let characters = 0;
        try { characters = lstatSync(path).size; } catch { continue; }
        copies.push({ from: path, to: join(NOTEBOOKS, `${to}.md`) });
        notebooks.push({ name: to, from: source.agent.name, characters });
        kept.push(to);
      }
      domains.set(source.agent.id, [...domainParts.get(source)!, ...kept]);
    }
    const folderOthers = new Names(255);
    for (const name of shelf.list()) folderOthers.take(`${name}.md`);
    for (const [source, entries] of place(sources, source => source.notebookOthers, entry => entry, folderOthers)) {
      for (const [from, to] of entries) copies.push({ from: join(source.brain, NOTEBOOKS, from), to: join(NOTEBOOKS, to) });
    }

    // Skills: a skill is `<name>/SKILL.md` or `<name>.md`, so two of the same name clash whatever their form.
    let skills = 0;
    for (const [source, entries] of place(sources, source => source.skills, entry => entry.replace(/\.md$/i, ''), new Names(255))) {
      for (const [from, to] of entries) {
        const path = join(source.brain, 'skills', from);
        try {
          const stat = lstatSync(path);
          if (stat.isDirectory() ? existsSync(join(path, 'SKILL.md')) : from.toLowerCase().endsWith('.md')) skills += 1;
        } catch { continue; }
        copies.push({ from: path, to: join('skills', to) });
      }
    }

    // Checkpoints of routines run apart follow their routine's new id; any other stays by its name.
    const runNames = new Names(255);
    for (const routine of routines) runNames.take(routine.id);
    for (const source of sources) {
      for (const entry of source.runs) {
        const copied = routines.find(routine => routine.from.id === entry && source.routines.includes(routine.from));
        copies.push({ from: join(source.brain, 'runs', entry), to: join('runs', copied?.id ?? runNames.take(entry)) });
      }
    }

    // Any other file or folder of a brain, a name two of them share taken apart.
    for (const [source, entries] of place(sources, source => source.others, entry => entry, new Names(255))) {
      for (const [from, to] of entries) copies.push({ from: join(source.brain, from), to });
    }

    const rules = mergedRulesFile(merged, base, RULES_MAX, source => domainParts.get(source)!);
    texts.set('AGENTS.md', rules);

    // Older notes: each one's under its name.
    const archives = sources.filter(source => source.archive?.trim());
    if (archives.length) {
      texts.set(MEMORY_ARCHIVE, ARCHIVE_HEADER + archives.map(source => {
        const own = (source.archive!.startsWith(ARCHIVE_HEADER) ? source.archive!.slice(ARCHIVE_HEADER.length) : source.archive!).trim();
        return `## From ${source.agent.name}\n\n${own}\n`;
      }).join('\n'));
    }

    // MEMORY.md: the map.
    const threads = sources.map(source => ({ source, threadId: this.#store.sessionOf(source.agent.id)?.threadId ?? null }));
    texts.set('MEMORY.md', [
      `# ${name}: map`, '',
      `${name} was made on ${date} from ${names(sources.map(source => source.agent.name))}. Each one's role, instructions and memory are now its notebook: read it with \`boite mochi memory --domain <name>\` when its subject comes up, and follow the instructions there for that domain.`,
      '', '## Domains', '',
      ...sources.map(source => {
        const what = source.agent.domain.trim().split('\n')[0]!.slice(0, 120);
        const [domain, ...rest] = domains.get(source.agent.id)!;
        return `- ${source.agent.name}${what ? ` (${what})` : ''}: notebook ${domain}${rest.length ? `; also ${rest.join(', ')}` : ''}`;
      }),
      '', '## Before the merge', '',
      ...threads.map(({ source, threadId }) => `- ${source.agent.name}'s conversation is archived${threadId ? ` (thread ${threadId})` : ''}; \`boite mochi recall\` finds what it said.`),
      // Their work folders stay where they are and nothing is copied: the commands their routines ran there now run in the merged mochi's own.
      ...sources.flatMap(source => {
        const checks = routines.filter(routine => source.routines.includes(routine.from) && routine.from.check?.trim() && !spentAgentRoutine(routine.from)).map(routine => `"${routine.name}"`);
        const folder = source.work === null ? null : `${source.agent.name}'s work folder stays at ${source.workFolder}, and you work in a new one.`;
        const commands = checks.length === 0 ? null : `${folder === null ? `${source.agent.name}'s` : 'Its'} routines that run a command: ${checks.join(', ')}; check that each works from your work folder before its next run.`;
        return folder === null && commands === null ? [] : [`- ${[folder, commands].filter(Boolean).join(' ')}`];
      }),
      '',
    ].join('\n'));

    return { texts, copies, notebooks, domains, routines, skills, rules: rules.length, rulesPlan: { characters: merged.together.length, max: RULES_MAX, shared: merged.shared.length, split: merged.split } };
  }

  #plan(sources: readonly Source[], layout: Layout): AgentMergePlan {
    const agents = sources.map(source => source.agent);
    const agentIds = agents.map(agent => agent.id);
    const problems: AgentMergeProblem[] = [];
    const rights = mergedAgentRights(agents.map(agent => agent.rights));
    for (const list of AGENT_RIGHTS_LISTS) {
      const lines = rights?.[list].length ?? 0;
      if (lines > AGENT_RIGHTS_LINES_MAX) problems.push({ kind: 'rights', list, lines, max: AGENT_RIGHTS_LINES_MAX });
    }
    const routines = layout.routines.filter(routine => !spentAgentRoutine(routine.from)).length;
    const triggers = sources.reduce((sum, source) => sum + source.triggers.length, 0);
    const mailboxes = this.#store.records.list('mailbox').filter(mailbox => agentIds.includes(mailbox.agentId)).length;
    const remote = this.#store.records.list('remote').filter(access => agentIds.includes(access.agentId)).length;
    if (layout.notebooks.length > AGENT_NOTEBOOKS_MAX) problems.push({ kind: 'notebooks', count: layout.notebooks.length, max: AGENT_NOTEBOOKS_MAX });
    if (layout.skills > SKILLS_MAX) problems.push({ kind: 'skills', count: layout.skills, max: SKILLS_MAX });
    if (routines > AGENT_ROUTINES_MAX) problems.push({ kind: 'routines', count: routines, max: AGENT_ROUTINES_MAX });
    if (triggers > AGENT_TRIGGERS_MAX) problems.push({ kind: 'triggers', count: triggers, max: AGENT_TRIGGERS_MAX });
    if (mailboxes > AGENT_MAILBOXES_MAX) problems.push({ kind: 'mailboxes', count: mailboxes, max: AGENT_MAILBOXES_MAX });
    if (remote > AGENT_REMOTE_ACCESSES_MAX) problems.push({ kind: 'remote', count: remote, max: AGENT_REMOTE_ACCESSES_MAX });
    if (layout.rules > RULES_MAX) problems.push({ kind: 'rules', characters: layout.rules, max: RULES_MAX });
    const entrusted = this.#store.entrusted.list().filter(entry => agentIds.includes(entry.agentId)).map(entry => entry.threadId);
    const threads = new Set([...agentIds.flatMap(id => this.#store.projects.watchesOf(id).map(watch => watch.threadId)), ...entrusted]);
    const held = sources.flatMap(source => source.work === null ? [] : [source.work]);
    const workFolders = held.length === 0 ? {} : {
      workFolders: { files: held.reduce((sum, work) => sum + work.files, 0), bytes: held.reduce((sum, work) => sum + work.bytes, 0), more: held.some(work => work.more), mochis: held.length },
    };
    const checks = layout.routines.filter(routine => !spentAgentRoutine(routine.from) && routine.from.check?.trim()).length;
    return {
      agentIds, into: agentIds[0]!, notebooks: layout.notebooks, projects: 0, routines, triggers, threads: threads.size,
      connectors: this.#core.mcp.linkedTo(agentIds).map(server => server.name), budgetUsd: this.#budget(agentIds), problems, rules: layout.rulesPlan,
      ...workFolders, ...(checks === 0 ? {} : { checks }),
    };
  }

  /** The sum of their daily budgets, so each domain keeps what it could spend; none when one of them had no cap. */
  #budget(agentIds: readonly string[]): number | null {
    let sum = 0;
    for (const id of agentIds) {
      const budget = this.#store.resident.config(id).dailyBudgetUsd ?? null;
      if (budget === null) return null;
      sum += budget;
    }
    return Math.min(AGENT_DAILY_BUDGET.max, Math.round(sum * 100) / 100);
  }

  /** Writes the merged brain in its new folder: texts first, then copies, nothing over anything. */
  #write(root: string, path: string, layout: Layout): void {
    checkBrainPath(root, path, true);
    mkdirSync(join(path, NOTEBOOKS), { recursive: true });
    mkdirSync(join(path, 'skills'), { recursive: true });
    if (readdirSync(path).some(entry => entry !== NOTEBOOKS && entry !== 'skills')) throw refused(`agents.merge: ${path} already holds files; nothing was merged`, { path });
    for (const [file, content] of layout.texts) createBrainFile(root, join(path, file), content);
    for (const copy of layout.copies) {
      mkdirSync(dirname(join(path, copy.to)), { recursive: true });
      copyTree(copy.from, join(path, copy.to));
    }
  }

  /** Removes what a merge that did not commit wrote, and the setting that named it. */
  #discard(agentId: string): void {
    const staged = this.#core.journal.getSetting(`${MERGING}${agentId}`) as Staged | undefined;
    if (staged !== undefined) {
      for (const folder of [staged.path, staged.workspace]) rmSync(folder, { recursive: true, force: true });
    }
    this.#store.resident.releaseBrain(agentId);
    this.#core.journal.deleteSetting(`${MERGING}${agentId}`);
  }

  // -- merge ------------------------------------------------------------------------

  merge(params: AgentMergeParams): AgentMergeResult {
    object(params, 'params');
    const agentIds = ids(params.agentIds, 'agentIds', MERGE_PROFILES_MAX);
    const into = text(params.into, 'into', 160);
    const name = text(params.name, 'name', NAME_MAX);
    const requestId = params.requestId === undefined ? undefined : text(params.requestId, 'requestId', 128);
    const payload = { agentIds, into, name };
    if (requestId !== undefined) {
      const held = this.#store.records.held<AgentMergeResult>('agents-merge', requestId, payload);
      if (held !== null) return held;
    }
    if (agentIds.length < 2) throw refused('agentIds: expected two or more mochis of this machine', { field: 'agentIds' });
    if (!agentIds.includes(into)) throw refused('into: expected one of agentIds, the mochi whose face and route the merged one takes', { field: 'into' });
    const order = [into, ...agentIds.filter(id => id !== into)];
    const below = this.#below();
    for (const id of order) {
      const agent = this.#store.records.find('profile', id);
      if (agent === null) throw refused(`agentIds: no mochi ${id} on this machine; a mochi of another machine moves here before it merges`, { field: 'agentIds', agentId: id });
      if (agent.status === 'archived') throw refused(`agentIds: ${agent.name} is archived; restore it first`, { field: 'agentIds', agentId: id });
      const blocked = this.#block(agent, below);
      if (blocked !== null) throw refused(`agentIds: ${agent.name} cannot be merged now: ${BLOCKS[blocked]}`, { field: 'agentIds', agentId: id, reason: blocked });
    }
    const sources = this.#sources(order);
    const at = Date.now();
    const layout = this.#layout(sources, name, at);
    const plan = this.#plan(sources, layout);
    if (plan.problems.length) throw refused(`agents.merge: the merged mochi would pass what a mochi holds: ${plan.problems.map(problemText).join('; ')}; nothing was merged`, { field: 'agentIds', problems: plan.problems });

    const agentId = newId('agt_profile_');
    const root = this.#store.resident.brainRoot().path;
    const workspace = join(this.#core.dataDir, 'agent-workspaces', agentId);
    const path = this.#store.resident.reserveBrain(agentId, name);
    this.#core.journal.setSetting(`${MERGING}${agentId}`, { path, workspace, at } satisfies Staged);
    const write: { ran: boolean; committed: boolean; session: AgentSession | null } = { ran: false, committed: false, session: null };
    let result: AgentMergeResult;
    try {
      this.#write(root, path, layout);
      result = this.#core.bus.afterCommit(() => {
        const run = (): AgentMergeResult => {
          write.ran = true;
          const done = this.#commit(agentId, name, sources, layout, plan, at, created => { write.session = created; });
          this.failBeforeCommit?.();
          return done;
        };
        const done = requestId === undefined ? this.#store.records.transaction(run) : this.#store.records.command('agents-merge', requestId, payload, run);
        write.committed = true;
        return done;
      });
    } catch (error) {
      // Only a merge that never committed is taken back: one that did stands whole, its thread and brain kept.
      if (write.ran && write.committed) throw error;
      if (write.session !== null) this.#hooks.forgetThread(write.session.threadId);
      try { this.#discard(agentId); } catch (cleanup) { this.#core.log('warn', `merge ${agentId}: its folder stays after a failed merge: ${messageOf(cleanup)}`); }
      throw error;
    }
    // The same request answered meanwhile: its merge is that one, this folder is not needed.
    if (!write.ran) { this.#discard(agentId); return result; }
    this.#follow(`merge ${agentId}: watching its events`, () => this.#store.triggers.syncWatches());
    this.#follow(`merge ${agentId}: its first turn`, () => this.#hooks.wakeSoon(this.#store.records.get('profile', agentId), 'merged', 'Just merged', layout.rulesPlan.split ? `${MERGE_PROMPT} ${MERGE_RULES_PROMPT}` : MERGE_PROMPT));
    this.#follow(`merge ${agentId}: telling the clients`, () => this.#store.changed());
    return result;
  }

  /** A step after a merge or its undo committed: one that fails is logged, and the caller still gets the result of the write, which stands. */
  #follow(what: string, step: () => void): void {
    try { step(); } catch (error) { this.#core.log('warn', `${what} failed after the write committed: ${messageOf(error)}`); }
  }

  /** The merge's write: the new mochi and what it takes over, the old ones archived. */
  #commit(agentId: string, name: string, sources: readonly Source[], layout: Layout, plan: AgentMergePlan, at: number, created: (session: AgentSession) => void): AgentMergeResult {
    const records = this.#store.records;
    const olds = sources.map(source => source.agent);
    const oldIds = olds.map(agent => agent.id);
    const into = olds[0]!;
    const permissionMode = strictestPermissionMode(olds.map(agent => agent.selection.permissionMode));
    const selection = { ...into.selection, permissionMode };
    const rights = mergedAgentRights(olds.map(agent => agent.rights));
    // Its role starts as its domains' names; each one's role stays in its notebook. Its instructions start with where each notebook is.
    const domain = mergedRole(olds.map(agent => agent.name));
    const instructions = mergedInstructions(name, day(at), sources.map(source => ({ from: source.agent.name, notebook: source.slug })));
    const profile = records.adopt('profile', agentId, {
      name, domain, instructions,
      avatar: agentFaceAvatar(into.id, into.avatar), selection, status: olds.every(agent => agent.status === 'paused') ? 'paused' : 'active',
      projectIds: [],
      ...(into.pinned === true ? { pinned: true } : {}),
      ...(into.notify !== undefined ? { notify: into.notify } : {}),
      ...(into.watchMinutes != null ? { watchMinutes: into.watchMinutes } : {}),
      ...(rights !== null ? { rights } : {}),
    });

    // Its policy: `into`'s routes in the strictest mode; a switch stays on only if all of them had it on.
    const configs = oldIds.map(id => this.#store.resident.config(id));
    const base = configs[0]!;
    const config: AgentRuntimeConfig = {
      defaultRoute: selection,
      allowedRoutes: base.allowedRoutes.map(route => ({ ...route, permissionMode })),
      subagents: { ...base.subagents, enabled: configs.every(c => c.subagents.enabled), paused: configs.some(c => c.subagents.paused), anyModel: configs.every(c => c.subagents.anyModel !== false) },
      autoMemory: base.autoMemory !== false, nightlyTidy: base.nightlyTidy !== false, eventWakes: false,
      addProjects: configs.every(c => c.addProjects === true), dailyBudgetUsd: plan.budgetUsd,
    };
    this.#core.journal.setSetting(`agents:runtime:${agentId}`, config);
    this.#hooks.born(agentId);
    // An account granted to all of them, or to `into` for the route it takes, is granted to it.
    const grants = this.#store.resident.grants();
    const granted = grants.map(grant => grant.agentIds !== null && (oldIds.every(id => grant.agentIds!.includes(id)) || (grant.accountId === selection.accountId && grant.agentIds.includes(into.id)))
      ? { ...grant, agentIds: [...grant.agentIds, agentId] } : grant);
    if (JSON.stringify(granted) !== JSON.stringify(grants)) this.#core.journal.setSetting('agents:account-grants', granted);
    this.#core.mcp.gatherChoices(agentId, oldIds);
    this.#store.decisions.gather(agentId, oldIds);

    for (const routine of layout.routines) {
      const { id: _id, revision: _revision, createdAt: _created, updatedAt: _updated, builtin: _builtin, ...kept } = routine.from;
      records.adopt('routine', routine.id, {
        ...kept, agentId, name: routine.name, enabled: routine.enabled, lastTurnId: null,
        nextAt: !routine.enabled ? null : kept.nextAt ?? (kept.schedule.kind === 'once' ? null : nextOccurrence(kept.schedule, at)),
        ...(routine.morning ? { builtin: 'morning' as const } : {}),
      });
    }
    // Triggers change hands with their address and secret; one of a paused mochi stays off.
    const triggers: MergeRecord['triggers'] = [];
    for (const source of sources) {
      for (const trigger of source.triggers) {
        const { id, revision, createdAt: _created, updatedAt: _updated, ...kept } = trigger;
        records.update('trigger', id, revision, { ...kept, agentId, enabled: trigger.enabled && source.agent.status === 'active', configRevision: revision + 1 });
        triggers.push({ id, agentId: source.agent.id, enabled: trigger.enabled });
      }
    }
    // Mailboxes follow their triggers, their reading place kept: the merged mochi hears a lost connection, reconnects and edits them.
    const mailboxes: NonNullable<MergeRecord['mailboxes']> = [];
    for (const mailbox of records.list('mailbox').filter(entry => oldIds.includes(entry.agentId))) {
      const { id, revision, createdAt: _created, updatedAt: _updated, ...kept } = mailbox;
      records.update('mailbox', id, revision, { ...kept, agentId });
      mailboxes.push({ id, agentId: mailbox.agentId });
    }
    // Remote accesses keep their address and token; a name two of them share takes its old mochi's name after it.
    const remote: NonNullable<MergeRecord['remote']> = [];
    const names = new Set<string>();
    for (const access of records.list('remote').filter(entry => oldIds.includes(entry.agentId))) {
      const owner = olds.find(agent => agent.id === access.agentId)?.name ?? '';
      const name = distinctRemoteName(access.name, owner, names);
      names.add(name.toLowerCase());
      records.update('remote', access.id, access.revision, { ...access, agentId, name, configRevision: access.revision + 1 });
      remote.push({ id: access.id, agentId: access.agentId, name: access.name });
    }

    // The desk: what any of them started, was entrusted or follows, each thread as the firmest of them holds it.
    const desk = joinDesks(oldIds.map(id => this.#store.projects.saved(id)));
    if (Object.keys(desk).length) this.#store.projects.setSaved(agentId, desk);
    this.#store.group.gatherFollows(agentId, oldIds);
    const entrusted = this.#store.entrusted.list().filter(entry => oldIds.includes(entry.agentId)).map(entry => ({ threadId: entry.threadId, agentId: entry.agentId }));
    this.#store.entrusted.reassign(entrusted.map(entry => ({ threadId: entry.threadId, agentId })));
    this.#core.agentRuntime.gather(agentId, oldIds);

    const session = this.#hooks.createThread(profile, null);
    created(session);
    this.#store.group.profileChanged(null, profile);
    const from: MergeRecord['from'] = olds.map(agent => ({ agentId: agent.id, name: agent.name, status: agent.status === 'paused' ? 'paused' : 'active', threadId: this.#store.sessionOf(agent.id)?.threadId ?? null }));
    for (const agent of olds) {
      this.#store.setStatus(agent, 'archived');
      this.#core.journal.setSetting(`${MERGED_INTO}${agent.id}`, agentId);
    }
    const record: MergeRecord = { v: 1, at, agentId, into: into.id, from, triggers, mailboxes, remote, entrusted, follows: Object.keys(desk) };
    this.#core.journal.append({ type: 'agents.merged', threadId: null, version: 1, payload: { agentId, from: oldIds } }, () => this.#core.journal.setSetting(`${MERGE}${agentId}`, record));
    this.#core.journal.deleteSetting(`${MERGING}${agentId}`);
    return { agentId, threadId: session.threadId, name, from: olds.map(agent => agent.name) };
  }

  // -- undo ---------------------------------------------------------------------------

  #record(agentId: string): MergeRecord | null {
    const record = this.#core.journal.getSetting(`${MERGE}${agentId}`) as MergeRecord | undefined;
    return record?.v === 1 ? record : null;
  }

  /** Why this merge cannot be undone now; `below` null reads the merged mochi's own thread only. */
  #undoBlock(record: MergeRecord, below: Map<string, string[]> | null): AgentMergeUndoBlock | null {
    const merged = this.#store.records.find('profile', record.agentId);
    const olds = record.from.map(old => this.#store.records.find('profile', old.agentId));
    if (merged === null || olds.includes(null)) return 'gone';
    if (this.#core.journal.getSetting(`${MERGED_INTO}${record.agentId}`) !== undefined) return 'merged-again';
    if (olds.some(old => old!.status !== 'archived')) return 'restored';
    const blocked = merged.status === 'archived' ? null : this.#block(merged, below);
    if (blocked === 'busy' || blocked === 'waiting' || blocked === 'moving') return 'busy';
    return null;
  }

  /** A merged mochi's merge, while it may be undone or says why not; null for any other mochi. */
  info(agentId: string): AgentMergeInfo | null {
    const record = this.#record(agentId);
    if (record === null || record.undoneAt !== undefined) return null;
    return { at: record.at, from: record.from.map(old => ({ agentId: old.agentId, name: old.name })), undo: this.#undoBlock(record, null) };
  }

  /** The archived conversations of the mochis a merged one was made of, for its recall. */
  formerThreads(agentId: string): { threadId: string; title: string }[] {
    const record = this.#record(agentId);
    return record === null ? [] : record.from.flatMap(old => old.threadId === null ? [] : [{ threadId: old.threadId, title: `${old.name} (before the merge)` }]);
  }

  undo(params: RpcParams<'agents.merge.undo'>): RpcResult<'agents.merge.undo'> {
    object(params, 'params');
    const agentId = text(params.agentId, 'agentId', 160);
    const requestId = params.requestId === undefined ? undefined : text(params.requestId, 'requestId', 128);
    if (requestId !== undefined) {
      const held = this.#store.records.held<RpcResult<'agents.merge.undo'>>('agents-merge-undo', requestId, { agentId });
      if (held !== null) return held;
    }
    const record = this.#record(agentId);
    if (record === null || record.undoneAt !== undefined) throw refused(`agentId: ${agentId} is no merged mochi, or its merge was undone already`, { field: 'agentId' });
    const blocked = this.#undoBlock(record, this.#below());
    if (blocked !== null) throw refused(`agents.merge.undo: ${UNDO_BLOCKS[blocked]}`, { field: 'agentId', reason: blocked });
    const run = (): RpcResult<'agents.merge.undo'> => {
      const records = this.#store.records;
      for (const old of record.from) this.#store.setStatus(records.get('profile', old.agentId), old.status);
      // Mailboxes go back; one connected since goes to `into`. `owners`: who each one, each trigger and each entrusted thread went back to.
      const owners = new Map<string, string>();
      for (const mailbox of records.list('mailbox').filter(entry => entry.agentId === agentId)) {
        const { id, revision, createdAt: _created, updatedAt: _updated, ...kept } = mailbox;
        const owner = record.mailboxes?.find(entry => entry.id === id)?.agentId ?? record.into;
        records.update('mailbox', id, revision, { ...kept, agentId: owner });
        owners.set(id, owner);
      }
      // Triggers go back with their switch; one added to the merged mochi since goes to `into`, and a Mail trigger stays with the mailbox it reads.
      for (const trigger of records.list('trigger').filter(entry => entry.agentId === agentId)) {
        const before = record.triggers.find(entry => entry.id === trigger.id);
        const { id, revision, createdAt: _created, updatedAt: _updated, ...kept } = trigger;
        const owner = (trigger.source.kind === 'mail' ? owners.get(trigger.source.mailboxId) : undefined) ?? before?.agentId ?? record.into;
        records.update('trigger', id, revision, { ...kept, agentId: owner, enabled: before?.enabled ?? trigger.enabled, configRevision: revision + 1 });
        owners.set(id, owner);
      }
      // Remote accesses go back under their names; one added since goes to `into`.
      for (const access of records.list('remote').filter(entry => entry.agentId === agentId)) {
        const before = record.remote?.find(entry => entry.id === access.id);
        records.update('remote', access.id, access.revision, { ...access, agentId: before?.agentId ?? record.into, name: before?.name ?? access.name, configRevision: access.revision + 1 });
      }
      this.#store.entrusted.reassign(this.#store.entrusted.list().filter(entry => entry.agentId === agentId)
        .map(entry => ({ threadId: entry.threadId, agentId: record.entrusted.find(before => before.threadId === entry.threadId)?.agentId ?? record.into })));
      // One that ended since, or went to another mochi, leaves the desk of the mochi that had it, as it left the merged one's.
      const ended = record.entrusted.filter(before => this.#store.entrusted.of(before.threadId)?.agentId !== before.agentId);
      for (const before of ended) this.#store.projects.release(records.get('profile', before.agentId), before.threadId);
      // What its desk took on since the merge, or holds more firmly than they do, goes to `into`; the rest of theirs never changed.
      const oldIds = record.from.map(old => old.agentId);
      const held = joinDesks(oldIds.map(id => this.#store.projects.saved(id)));
      const desk = this.#store.projects.saved(agentId);
      const gained = Object.fromEntries(Object.entries(desk)
        .filter(([threadId, follow]) => held[threadId] ? firmerFollow(follow, held[threadId]) : !record.follows.includes(threadId) || ended.some(before => before.threadId === threadId)));
      if (Object.keys(gained).length) this.#store.projects.setSaved(record.into, joinDesks([this.#store.projects.saved(record.into), gained]));
      // A thread entrusted since brings `into` its follow, even one that another of them already held as firmly.
      const since = this.#store.entrusted.list().filter(entry => entry.agentId === record.into && !record.entrusted.some(before => before.threadId === entry.threadId));
      for (const { threadId } of since) {
        if (desk[threadId] && !this.#store.projects.saved(record.into)[threadId]?.owner) this.#store.projects.follow(record.into, threadId, 'entrusted');
      }
      this.#store.group.returnFollows(agentId, record.into, oldIds);
      // News that waits goes to each old mochi whose desk holds its threads, else to the one its mailbox, trigger or entrusted thread went back to, else to `into`.
      for (const before of record.entrusted) owners.set(before.threadId, before.agentId);
      const olds = oldIds.map(id => records.get('profile', id));
      this.#core.agentRuntime.handBack(agentId, fact => {
        const threads = this.#core.agentRuntime.factThreads(fact);
        const hearers = threads.length === 0 ? [] : olds.filter(old => threads.every(thread => this.#store.projects.mayHear(old, thread)));
        if (hearers.length > 0) return hearers.map(old => old.id);
        return [fact.key.split(':').map(part => owners.get(part)).find(owner => owner !== undefined) ?? record.into];
      });
      this.#store.setStatus(records.get('profile', agentId), 'archived');
      for (const old of record.from) this.#core.journal.deleteSetting(`${MERGED_INTO}${old.agentId}`);
      this.#core.journal.append({ type: 'agents.merge.undone', threadId: null, version: 1, payload: { agentId } }, () => this.#core.journal.setSetting(`${MERGE}${agentId}`, { ...record, undoneAt: Date.now() }));
      return { agentIds: record.from.map(old => old.agentId) };
    };
    const result = this.#core.bus.afterCommit(() => requestId === undefined ? this.#store.records.transaction(run) : this.#store.records.command('agents-merge-undo', requestId, { agentId }, run));
    this.#follow(`undo of merge ${agentId}: watching events`, () => this.#store.triggers.syncWatches());
    this.#follow(`undo of merge ${agentId}: telling the clients`, () => this.#store.changed());
    return result;
  }
}

/** A file or folder copied whole, links left out, refused over anything already there. */
function copyTree(from: string, to: string): void {
  const stat = lstatSync(from);
  if (stat.isSymbolicLink()) return;
  if (stat.isDirectory()) {
    mkdirSync(to);
    for (const entry of readdirSync(from)) copyTree(join(from, entry), join(to, entry));
  } else if (stat.isFile()) copyFileSync(from, to, constants.COPYFILE_EXCL);
}
