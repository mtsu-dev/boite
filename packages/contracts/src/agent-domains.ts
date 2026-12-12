/**
 * The domains of a merged mochi: one per mochi it was made of, each the
 * notebook its merge wrote (`agents/merge.ts`), split in parts past
 * `AGENT_NOTEBOOK_MAX`. Its settings show one card per domain and rewrite the
 * notebook's own sections (`## Role`, `## Instructions`, `## Brain rules`):
 * the text the mochi reads is the only copy.
 *
 * The list lives in the brain, `domains.json`, so it moves with the brain
 * byte for byte. A mochi merged before the file existed has none: its list is
 * read back from Boite's start of its instructions, else from the headings
 * the merge gave its notebooks, and written on the first save of a card.
 * The core and the fake client read and write them with this code.
 */
import { AGENT_NOTEBOOK_MAX, notebookName } from './agent-memory';

/** The brain file that lists a merged mochi's domains (`AgentDomainsFile`). */
export const AGENT_DOMAINS_FILE = 'domains.json';
/** A domain's name, as a mochi's name. */
export const AGENT_DOMAIN_NAME_MAX = 100;
/** What a merged mochi's role starts as, as a mochi's role. */
export const AGENT_ROLE_MAX = 500;

/** One domain as `domains.json` keeps it. */
export interface AgentDomainEntry {
  /** Its notebook, `notebooks/<notebook>.md`: the first part. */
  notebook: string;
  /** The notebooks it was split into after the first, in order; none when it fits one. */
  parts: string[];
  /** The name its card shows: the mochi's name at the merge until the owner renames it. Its notebook, heading and routines keep `from`. */
  name: string;
  /** The name of the mochi it was, as its notebook and its routines say it. */
  from: string;
  /** That mochi's id on the machine that merged it; null when that is not known. */
  agentId: string | null;
  /** That mochi's face at the merge (`agentFaceAvatar`). */
  avatar: string;
  /** Its routines as the merge copied them. A move gives routines new ids: they are found by name then (`domainRoutineIds`). */
  routineIds: string[];
}

/** `domains.json`. */
export interface AgentDomainsFile {
  v: 1;
  /** When the merge was made; null when not known. */
  at: number | null;
  domains: AgentDomainEntry[];
}

/** Why a domain's card cannot rewrite its notebook: a part is gone, or its sections are no longer those a merge writes. */
export type AgentDomainProblem = 'missing' | 'shape';

/** One domain with what its notebook says, as `agents.domains.list` gives it. */
export interface AgentDomain extends AgentDomainEntry {
  /** Section `## Role`; '' when none is written. */
  role: string;
  /** Section `## Instructions`: the instructions that mochi had. */
  instructions: string;
  /** Section `## Brain rules` without its first line: that mochi's AGENTS.md, when the merge put it there; null when the notebook has no such section. */
  rules: string | null;
  /** Characters of its notebook, parts included. */
  characters: number;
  problem: AgentDomainProblem | null;
  /** Its notebook's parts as read: `agents.domain.save` refuses once one changed. */
  revision: string;
}

export interface AgentDomains {
  at: number | null;
  /** None for a mochi that is not merged. */
  domains: AgentDomain[];
}

/** Why `agents.domain.save` refused, as its `reason`: a part changed since it was read, a memory pass, tidy or move runs, the text would not fit the parts, or a problem of the notebook. */
export type AgentDomainRefusal = 'changed' | 'busy' | 'full' | AgentDomainProblem;

/** `agents.domain.save`: its card's fields; `rules` only for a domain whose notebook has brain rules. */
export interface AgentDomainSaveParams {
  agentId: string;
  notebook: string;
  expectedRevision: string;
  name: string;
  role: string;
  instructions: string;
  rules?: string;
}

/** The domains' methods, part of `AgentsRpcMethods`. */
export interface AgentDomainsRpcMethods {
  /**
   * A merged mochi's domains: one per mochi it was made of, with the role,
   * instructions and brain rules its notebook holds; none for a mochi that is
   * not merged. Writes nothing. Owner and paired devices.
   */
  'agents.domains.list': { params: { agentId: string }; result: AgentDomains };
  /**
   * One domain's card: its name (what its card shows; its notebook, heading and
   * routines keep theirs) in `domains.json`, and its role, instructions and brain
   * rules rewritten in its notebook, over the parts it has. Refused with an
   * `AgentDomainRefusal` as `reason`: `changed` when a part changed since
   * `expectedRevision`, `busy` while a memory pass, tidy or move runs, `full`
   * past what its parts hold (`characters`, `max`). Owner only.
   */
  'agents.domain.save': { params: AgentDomainSaveParams; result: AgentDomain };
}

const listed = (list: readonly string[]): string => list.length < 2 ? list.join('') : `${list.slice(0, -1).join(', ')} and ${list.at(-1)}`;

/** A new merged mochi's role: its domains' names, which say it in any language. */
export function mergedRole(names: readonly string[]): string {
  const role = names.join(', ');
  return role.length > AGENT_ROLE_MAX ? `${role.slice(0, AGENT_ROLE_MAX - 1)}…` : role;
}

const EACH = 'Each one\'s role, instructions and memory are now its notebook:';
const WHEN = 'When a subject of one of those domains comes up, read its notebook first and follow the instructions there for that domain.';
const START = /^You are (.+), made on (\d{4}-\d{2}-\d{2}) from (.+), which are archived\.$/;
const LINE = /^- (.+): notebook (\S+) \(`boite mochi memory --domain (\S+)`\)$/;

/** Boite's start of a merged mochi's instructions: who it is, and the notebook of each domain. `day`: `YYYY-MM-DD`. */
export function mergedInstructions(name: string, day: string, domains: readonly { from: string; notebook: string }[]): string {
  return [
    `You are ${name}, made on ${day} from ${listed(domains.map(domain => domain.from))}, which are archived.`,
    EACH,
    ...domains.map(domain => `- ${domain.from}: notebook ${domain.notebook} (\`boite mochi memory --domain ${domain.notebook}\`)`),
    WHEN,
  ].join('\n');
}

/** A merged mochi's instructions read apart: Boite's start as written, the space after it, and what the owner wrote for all domains. */
export interface MergedInstructions {
  boite: string;
  gap: string;
  own: string;
  day: string;
  domains: { from: string; notebook: string }[];
}

/** Boite's start, when the instructions begin with it exactly as a merge wrote it; null otherwise (not merged, or the owner changed it). */
export function mergedInstructionsParts(text: string): MergedInstructions | null {
  const lines = text.split('\n');
  const start = START.exec(lines[0] ?? '');
  if (start === null || lines[1] !== EACH) return null;
  const domains: MergedInstructions['domains'] = [];
  let index = 2;
  for (; index < lines.length; index += 1) {
    const line = LINE.exec(lines[index]!);
    if (line === null || line[2] !== line[3]) break;
    domains.push({ from: line[1]!, notebook: line[2]! });
  }
  if (!domains.length || lines[index] !== WHEN || listed(domains.map(domain => domain.from)) !== start[3]) return null;
  const boite = lines.slice(0, index + 1).join('\n');
  const rest = text.slice(boite.length);
  const gap = /^\s*/.exec(rest)![0];
  return { boite, gap, own: rest.slice(gap.length), day: start[2]!, domains };
}

/** The instructions again from Boite's start and what the owner writes for all domains: what the mochi reads is unchanged but for that. */
export function joinMergedInstructions(parts: Pick<MergedInstructions, 'boite' | 'gap'>, own: string): string {
  if (!own.trim()) return parts.boite;
  return `${parts.boite}${parts.gap.includes('\n') ? parts.gap : '\n\n'}${own}`;
}

// -- a domain's notebook ------------------------------------------------------------

/** One part of a domain's notebook: its heading line (`# <name>: domain of <from>`), '' when it has none, and the text under it. */
export interface DomainPart { heading: string; body: string }

/** A part as the merge writes it, `<heading>\n\n<body>\n`. */
export function domainPart(text: string): DomainPart {
  const heading = /^# [^\n]*/.exec(text)?.[0] ?? '';
  let rest = heading ? text.slice(heading.length + 1) : text;
  if (heading && rest.startsWith('\n')) rest = rest.slice(1);
  return { heading, body: rest.endsWith('\n') ? rest.slice(0, -1) : rest };
}

export const domainPartText = (part: DomainPart): string => part.heading ? `${part.heading}\n\n${part.body}\n` : `${part.body}\n`;

/** The text of a domain's parts as one: a part left empty at the end (`reflowDomain`) adds nothing. */
export function joinDomainParts(parts: readonly DomainPart[]): string {
  let end = parts.length;
  while (end > 1 && parts[end - 1]!.body === '') end -= 1;
  return parts.slice(0, end).map(part => part.body).join('\n');
}

/** The text one notebook of `heading` holds under it. */
const roomUnder = (heading: string): number => AGENT_NOTEBOOK_MAX - (heading ? heading.length + 3 : 1);

/**
 * `body` placed again over the parts these headings start, line by line as the
 * merge splits it (a line longer than a part is cut): every part is kept, the
 * last ones emptied when the text got shorter. More parts than these would be
 * needed: the characters it holds and the most they take.
 */
export function reflowDomain(headings: readonly string[], body: string): { texts: string[] } | { characters: number; max: number } {
  const bodies: string[] = [];
  let current: string | null = null;
  const refused = () => ({ characters: body.length, max: headings.reduce((sum, heading) => sum + roomUnder(heading), 0) });
  for (const whole of body.split('\n')) {
    let line = whole;
    for (;;) {
      if (bodies.length >= headings.length) return refused();
      const room = roomUnder(headings[bodies.length]!);
      const added: string = current === null ? line : `${current}\n${line}`;
      if (added.length <= room) { current = added; break; }
      if (current !== null) { bodies.push(current); current = null; continue; }
      // A line longer than a whole part: cut, as the merge cuts it.
      bodies.push(line.slice(0, room));
      line = line.slice(room);
      if (!line) break;
    }
  }
  if (current !== null) {
    if (bodies.length >= headings.length) return refused();
    bodies.push(current);
  }
  while (bodies.length < headings.length) bodies.push('');
  return { texts: headings.map((heading, index) => domainPartText({ heading, body: bodies[index]! })) };
}

const ROLE = '## Role';
const INSTRUCTIONS = '## Instructions';
const RULES = '## Brain rules';
const MEMORY = '## Memory';
const NONE = '(none written)';
/** The first line of section `## Brain rules` (`domainRulesLines` in `agent-merge-rules.ts`). */
const RULES_FIRST = /^.+'s own rules from its AGENTS\.md, whole: follow them when you act in this domain\.$/;

/** The sections of a domain's notebook its card rewrites, and the lines around them, which stay as they are. */
export interface DomainSections {
  role: string;
  instructions: string;
  rules: string | null;
  /** The first line of `## Brain rules`, kept when the section is rewritten. */
  rulesFirst: string | null;
  /** The lines before `## Role` and from `## Memory` on. */
  before: string[];
  after: string[];
}

/** Lines without the blank ones at either end. */
function inner(lines: readonly string[]): string {
  let start = 0, end = lines.length;
  while (start < end && !lines[start]!.trim()) start += 1;
  while (end > start && !lines[end - 1]!.trim()) end -= 1;
  return lines.slice(start, end).map((line, index, all) => index === all.length - 1 ? line.trimEnd() : line).join('\n');
}
const written = (text: string): string => text === NONE ? '' : text;
const isLine = (line: string, heading: string): boolean => line.trimEnd() === heading;

/**
 * A domain's sections, from the text of its parts joined: `## Role` up to
 * `## Instructions`, then up to `## Brain rules` or `## Memory`. Null when the
 * notebook no longer reads so, or reads two ways (a second `## Memory` or
 * `## Brain rules` after `## Instructions`): its card then leaves it alone.
 */
export function domainSections(body: string): DomainSections | null {
  const lines = body.split('\n');
  const role = lines.findIndex(line => isLine(line, ROLE));
  const instructions = role < 0 ? -1 : lines.findIndex((line, index) => index > role && isLine(line, INSTRUCTIONS));
  if (instructions < 0) return null;
  const after = (heading: string) => lines.flatMap((line, index) => index > instructions && isLine(line, heading) ? [index] : []);
  const rules = after(RULES), memory = after(MEMORY);
  if (memory.length !== 1 || rules.length > 1 || (rules.length === 1 && rules[0]! > memory[0]!)) return null;
  const end = rules[0] ?? memory[0]!;
  let rulesText: string | null = null, rulesFirst: string | null = null;
  if (rules.length) {
    const section = inner(lines.slice(rules[0]! + 1, memory[0]!)).split('\n');
    if (RULES_FIRST.test(section[0]!.trim())) { rulesFirst = section[0]!; section.shift(); }
    rulesText = written(inner(section));
  }
  return {
    role: written(inner(lines.slice(role + 1, instructions))), instructions: written(inner(lines.slice(instructions + 1, end))),
    rules: rulesText, rulesFirst, before: lines.slice(0, role), after: lines.slice(memory[0]!),
  };
}

/** The line of `text` that would end its section early and make the notebook read otherwise, or null. */
export function domainFieldClash(field: 'role' | 'instructions' | 'rules', text: string): string | null {
  const ends = field === 'role' ? [INSTRUCTIONS, RULES, MEMORY] : [RULES, MEMORY];
  return text.split('\n').find(line => ends.some(heading => isLine(line, heading)))?.trimEnd() ?? null;
}

/** The notebook's text with these sections, the lines around them as they were. */
export function withDomainSections(sections: DomainSections, next: { role: string; instructions: string; rules: string | null }): string {
  const block = (text: string) => inner(text.split('\n')) || NONE;
  return [
    ...sections.before, ROLE, '', block(next.role), '', INSTRUCTIONS, '', block(next.instructions),
    ...(sections.rules !== null ? ['', RULES, '', ...(sections.rulesFirst !== null ? [sections.rulesFirst, ''] : []), block(next.rules ?? sections.rules)] : []),
    '', ...sections.after,
  ].join('\n');
}

// -- the list -----------------------------------------------------------------------

const HEADING = /^# (\S+): domain of (.+?)(?: \(part (\d+)\))?\s*$/;
const INTRO = /^(.+) was merged into (.+) on (\d{4}-\d{2}-\d{2})\. This is what /;

const isString = (value: unknown): value is string => typeof value === 'string';
/** A name a notebook may have, as it is written: never a path. */
const isNotebook = (value: unknown): value is string => { if (typeof value !== 'string') return false; const checked = notebookName(value); return !('refused' in checked) && checked.name === value; };

/** `domains.json` as read, or null when it is not one. */
export function domainsFileOf(value: unknown): AgentDomainsFile | null {
  if (!value || typeof value !== 'object') return null;
  const file = value as Partial<AgentDomainsFile>;
  if (file.v !== 1 || !Array.isArray(file.domains) || (file.at !== null && typeof file.at !== 'number')) return null;
  const domains: AgentDomainEntry[] = [];
  for (const raw of file.domains as unknown[]) {
    const entry = raw as Partial<AgentDomainEntry> | null;
    if (!entry || !isNotebook(entry.notebook) || !isString(entry.name) || !isString(entry.from) || !isString(entry.avatar) || !(entry.agentId === null || isString(entry.agentId))
      || !Array.isArray(entry.parts) || !entry.parts.every(isNotebook) || !Array.isArray(entry.routineIds) || !entry.routineIds.every(isString)) return null;
    domains.push({ notebook: entry.notebook, parts: [...entry.parts], name: entry.name, from: entry.from, agentId: entry.agentId, avatar: entry.avatar, routineIds: [...entry.routineIds] });
  }
  return domains.length ? { v: 1, at: file.at ?? null, domains } : null;
}

const noon = (day: string): number | null => { const at = Date.parse(`${day}T12:00:00Z`); return Number.isNaN(at) ? null : at; };

/**
 * The domains of a mochi merged before `domains.json`: from Boite's start of
 * its instructions when they begin with it, else from the headings the merge
 * gave its notebooks (`# <name>: domain of <from>`), those that say they were
 * merged into `name` first. Each one's parts are its notebooks headed
 * `(part N)` for the same mochi. Null when nothing says it is merged.
 * `notebooks`: each notebook's name and its first lines.
 */
export function derivedDomains(instructions: string, notebooks: readonly { name: string; head: string }[], name: string): { at: number | null; domains: { notebook: string; parts: string[]; from: string }[] } | null {
  const heads = notebooks.flatMap(book => {
    const lines = book.head.split('\n');
    const heading = HEADING.exec(lines[0] ?? '');
    if (heading === null) return [];
    const intro = INTRO.exec(lines.find((line, index) => index > 0 && line.trim()) ?? '');
    return [{ name: book.name, from: heading[2]!, part: heading[3] === undefined ? 1 : Number(heading[3]), into: intro?.[2] ?? null, day: intro?.[3] ?? null }];
  });
  const partsOf = (notebook: string, from: string) => heads
    .filter(head => head.from === from && head.part > 1 && head.name !== notebook && head.name.startsWith(`${notebook}-`))
    .sort((a, b) => a.part - b.part || (a.name < b.name ? -1 : 1)).map(head => head.name);
  const start = mergedInstructionsParts(instructions);
  if (start !== null && start.domains.every(domain => isNotebook(domain.notebook))) return { at: noon(start.day), domains: start.domains.map(domain => ({ notebook: domain.notebook, parts: partsOf(domain.notebook, domain.from), from: domain.from })) };
  const firsts = heads.filter(head => head.part === 1);
  const into = firsts.filter(head => head.into === name);
  const chosen = into.length ? into : firsts;
  if (!chosen.length) return null;
  const day = chosen.find(head => head.day !== null)?.day ?? null;
  return { at: day === null ? null : noon(day), domains: chosen.map(head => ({ notebook: head.name, parts: partsOf(head.name, head.from), from: head.from })) };
}

/**
 * The routines of a domain among its mochi's: those it lists by id, those
 * named after its mochi (`<from>: …`, as the merge names them) and those its
 * notebook's `## Routines` says each one became, in the order of `routines`.
 */
export function domainRoutineIds(entry: Pick<AgentDomainEntry, 'from' | 'routineIds'>, routines: readonly { id: string; name: string }[], body: string): string[] {
  const lines = body.split('\n');
  const start = lines.findIndex(line => isLine(line, '## Routines'));
  const became = new Set<string>();
  if (start >= 0) {
    for (const line of lines.slice(start + 1)) {
      if (/^#{1,2} /.test(line)) break;
      const now = /^- ".*" is now "(.*)" \(/.exec(line)?.[1];
      if (now !== undefined) became.add(now);
    }
  }
  const prefix = `${entry.from}: `;
  return routines.filter(routine => entry.routineIds.includes(routine.id) || routine.name.startsWith(prefix) || became.has(routine.name)).map(routine => routine.id);
}
