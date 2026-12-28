import type { ProjectId, ThreadId, Timestamp } from './ids';

/*
 * Private incidents: a register per core and per project of what went wrong
 * (a crash, a broken tool, a guard an agent had to work around), which the
 * owner and the agents of that project read, take and close. Behind the
 * `incidents` experiment, a machine setting that starts off: with it off every
 * method is refused and nothing is written. See docs/internals/incidents.md.
 *
 * An incident has a number, unique inside its project and never reused, which
 * a message names as `!123`. Project ids collide across machines, so a number
 * means something only with the machine (Store) and the project of the
 * conversation it is written in.
 */

export const INCIDENT_STATUSES = ['open', 'in_progress', 'resolved'] as const;
export type IncidentStatus = (typeof INCIDENT_STATUSES)[number];

export const INCIDENT_PRIORITIES = ['P0', 'P1', 'P2', 'P3'] as const;
/** P0 is the most urgent. A P0 or P1 is critical: its creation and its reopening raise an alert. */
export type IncidentPriority = (typeof INCIDENT_PRIORITIES)[number];
export const INCIDENT_DEFAULT_PRIORITY: IncidentPriority = 'P2';
export const INCIDENT_CRITICAL: readonly IncidentPriority[] = ['P0', 'P1'];

export const INCIDENT_TITLE_MAX = 200;
export const INCIDENT_BODY_MAX = 20_000;
export const INCIDENT_RESOLUTION_MIN = 10;
export const INCIDENT_RESOLUTION_MAX = 4000;
export const INCIDENT_NOTE_MAX = 4000;
export const INCIDENT_TAGS_MAX = 12;
/** A tag: lower case letters, digits, `-` and `.`, starting with a letter or digit. */
export const INCIDENT_TAG_PATTERN = /^[a-z0-9][a-z0-9.-]{0,31}$/;
export const INCIDENT_FINGERPRINT_MAX = 200;
/** How many history entries an incident keeps; the oldest after the creation go first. */
export const INCIDENT_HISTORY_MAX = 200;
/** Open and in-progress incidents an agent may hold in one project before its create is refused. */
export const INCIDENT_AGENT_OPEN_MAX = 500;
/** What `incidents.list` answers at most. */
export const INCIDENT_LIST_MAX = 500;

/** Who did something to an incident. Always derived by the core from the connection, never from params. */
export interface IncidentActor {
  /** `owner`: this machine's app or CLI with the owner token. `device`: a paired phone or computer. `agent`: a conversation's agent. */
  kind: 'owner' | 'device' | 'agent';
  /** What the app shows: "Owner", the device name, or the conversation's title. */
  label: string;
  /** The conversation of an agent. */
  threadId?: ThreadId;
  /** The agent's provider and model at that moment, such as `claude/claude-opus-5-5`, when the core knows it. */
  model?: string;
  /** The paired device's id. */
  deviceId?: string;
}

export type IncidentAction = 'created' | 'reported-again' | 'edited' | 'priority' | 'tags' | 'assigned' | 'unassigned' | 'status' | 'resolved' | 'reopened' | 'note';

export interface IncidentHistoryEntry {
  at: Timestamp;
  actor: IncidentActor;
  action: IncidentAction;
  /** The value before, for `priority`, `status`, `tags` (comma-joined), `edited` (the field name in `to`). */
  from?: string;
  to?: string;
  /** A resolution, a reopening reason, a note or the first lines of a duplicate report, secrets masked. */
  note?: string;
}

export interface IncidentResolution {
  /** Why it is resolved: what was done or found. Required to resolve. */
  text: string;
  by: IncidentActor;
  at: Timestamp;
}

export interface Incident {
  /** The number inside the project: `!id`. */
  id: number;
  projectId: ProjectId;
  /** The conversation it was reported from, null when the owner or a device reported it outside one. */
  threadId: ThreadId | null;
  title: string;
  body: string;
  status: IncidentStatus;
  priority: IncidentPriority;
  tags: string[];
  /** The name of the machine whose core holds it (this core's host name). */
  machine: string;
  reporter: IncidentActor;
  /** Agent resolutions survive reopening and pruning of the bounded history. */
  resolverThreadIds?: ThreadId[];
  assignee: IncidentActor | null;
  /** Present while resolved; the last one stays in the history after a reopening. */
  resolution: IncidentResolution | null;
  /** The pull request whose merge into the default branch closes it, and who said so. Gone once it is resolved. */
  fix?: { url: string; by: IncidentActor; at: Timestamp };
  /** How many times it was reported, the first time included (duplicates fold into it). */
  reports: number;
  /** The deduplication key a reporter gave (automatic detection), absent when the title is the key. */
  fingerprint?: string;
  createdAt: Timestamp;
  updatedAt: Timestamp;
  resolvedAt: Timestamp | null;
  /** Oldest first. */
  history: IncidentHistoryEntry[];
}

/**
 * Which project a call is about. An agent names its own thread (the access
 * check holds it to its token's thread) and reaches that thread's project only.
 * The owner and a paired device name a project, or a thread of it.
 * A mochi's own conversation names its thread and a project the owner granted
 * it (`AgentProfile.projectIds`): an Incidents trigger wakes it about that
 * project, whose numbers mean nothing in its own conversation's project.
 * Any other agent names another project only in `incidents.create` and
 * `incidents.fix`, as far as `coordinationReach` lets it: it leaves a report
 * or a link there and reads nothing back.
 */
export type IncidentScope =
  | { threadId: ThreadId; projectId?: ProjectId }
  | { projectId: ProjectId; threadId?: undefined };

export function incidentParticipation(row: Incident, threadId: ThreadId): 'created' | 'resolved' | 'both' | null {
  const agent = (who: IncidentActor | undefined) => who?.kind === 'agent' && who.threadId === threadId;
  const created = agent(row.reporter);
  const resolved = agent(row.resolution?.by) || row.resolverThreadIds?.includes(threadId)
    || row.history.some(entry => entry.action === 'resolved' && agent(entry.actor));
  return created ? (resolved ? 'both' : 'created') : (resolved ? 'resolved' : null);
}

export interface IncidentListFilter {
  /** Only work created or resolved by the agent of the supplied thread. */
  participated?: boolean;
  /** Request a stable creation-number window, starting at the newest when zero. */
  beforeId?: number;
  /** Absent: every status. */
  status?: IncidentStatus[];
  priority?: IncidentPriority[];
  /** Incidents carrying every one of these tags. */
  tags?: string[];
  /** Words matched in the title, the body, the tags and the `!id`, case-insensitive. */
  query?: string;
  /** Exactly these numbers, as `!123` mentions resolve. Unknown numbers are left out, never an error. */
  ids?: number[];
}

// A status change between calls cannot reorder the window. Legacy callers keep priority order.
export function incidentWindow(rows: Incident[], beforeId?: number): { rows: Incident[]; nextBeforeId?: number } {
  if (beforeId === undefined) return { rows };
  const window = rows.filter(row => beforeId === 0 || row.id < beforeId).sort((a, b) => b.id - a.id);
  if (window.length <= INCIDENT_LIST_MAX) return { rows: window };
  const page = window.slice(0, INCIDENT_LIST_MAX);
  return { rows: page, nextBeforeId: page[page.length - 1]!.id };
}

export interface IncidentsRpcMethods {
  /**
   * The project's incidents: open and in progress first, then by priority,
   * then newest; resolved last, newest resolution first. At most
   * `INCIDENT_LIST_MAX`. Refused while the experiment is off.
   */
  'incidents.list': { params: IncidentScope & IncidentListFilter; result: { incidents: Incident[]; nextBeforeId?: number; counts: Record<IncidentStatus, number> } };
  /**
   * Report an incident. An open or in-progress incident of the same project
   * with the same key (`fingerprint`, else the title folded to lower case and
   * single spaces) takes the report instead: `duplicate` is true, `reports`
   * grows, a `reported-again` entry keeps the new body's first lines, and a
   * higher priority raises it. A resolved one never takes it: the new report
   * opens a new number. Secrets in the text are masked before anything is stored.
   * To the agent of another project, `incident` is what it sent and the number
   * that has it, never what was there.
   */
  'incidents.create': {
    params: IncidentScope & { title: string; body?: string; priority?: IncidentPriority; tags?: string[]; fingerprint?: string };
    result: { incident: Incident; duplicate: boolean };
  };
  /**
   * Change one incident. `status: 'resolved'` needs `resolution`
   * (at least `INCIDENT_RESOLUTION_MIN` characters). Leaving `resolved` is a
   * reopening and needs `note` (why). `assign: 'self'` takes it (the caller
   * becomes the assignee, status moves to in_progress when it was open);
   * `assign: null` lets it go. `note` alone adds a note. Every change appends
   * history and sends `incidents.changed`.
   */
  'incidents.update': {
    params: IncidentScope & {
      incidentId: number;
      title?: string;
      body?: string;
      status?: IncidentStatus;
      priority?: IncidentPriority;
      tags?: string[];
      assign?: 'self' | null;
      resolution?: string;
      note?: string;
    };
    result: Incident;
  };
  /**
   * Says which pull request fixes an open incident. Its merge into the default
   * branch of its repository resolves the incident; closed, or merged into
   * another branch, it resolves nothing. Boite reads its state and never its
   * text, which anybody may write. For an incident of another project, the
   * pull request must be of the repository of the agent's own. `closed`: it was
   * merged already. An incident reopened since that merge refuses it.
   */
  'incidents.fix': {
    params: IncidentScope & { incidentId: number; url: string };
    result: { incidentId: number; url: string; base: string; closed: boolean };
  };
}

export interface IncidentsRpcEvents {
  /**
   * One incident after a change. `critical` is set when this change made a
   * P0 or P1 need attention (created, reported again, reopened, or raised to
   * P0/P1), which a mochi or the app turns into an alert. Sent to the owner,
   * paired devices, and the agents of that project only.
   */
  'incidents.changed': { projectId: ProjectId; incident: Incident; change: IncidentAction; critical: boolean };
}

/** Capture the leading space or opening bracket separately to keep it outside the link. */
export const INCIDENT_MENTION_PATTERN = /(^|[\s([{])!([1-9]\d{0,8})(?![\w-])/g;

/** The incident numbers a text mentions, in order, without repeats. */
export function incidentMentions(text: string): number[] {
  if (!text.includes('!')) return [];
  const seen = new Set<number>();
  for (const match of text.matchAll(INCIDENT_MENTION_PATTERN)) seen.add(Number(match[2]));
  return [...seen];
}

/** The deduplication key: the fingerprint, else the title folded to lower case with single spaces. */
export function incidentKey(title: string, fingerprint?: string): string {
  const raw = fingerprint !== undefined && fingerprint.trim() !== '' ? `f:${fingerprint.trim()}` : `t:${title}`;
  return raw.toLowerCase().replace(/\s+/g, ' ').trim();
}

const MASK = '[secret]';

/**
 * Values that look like credentials, masked before an incident is stored or
 * sent: provider keys, tokens, private key blocks, `name=value` pairs whose
 * name says secret, URL passwords and bearer headers.
 */
const SECRET_PATTERNS: readonly [RegExp, (match: string, ...groups: string[]) => string][] = [
  [/-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|$)/g, () => MASK],
  [/\b(?:sk|rk|pk)-(?:ant-|proj-|live-|test-)?[A-Za-z0-9_-]{16,}/g, () => MASK],
  [/\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}\b/g, () => MASK],
  [/\bgithub_pat_[A-Za-z0-9_]{20,}\b/g, () => MASK],
  [/\bglpat-[A-Za-z0-9_-]{16,}\b/g, () => MASK],
  [/\bxox[abposr]-[A-Za-z0-9-]{10,}\b/g, () => MASK],
  [/\b(?:AKIA|ASIA)[A-Z0-9]{16}\b/g, () => MASK],
  [/\bAIza[0-9A-Za-z_-]{30,}\b/g, () => MASK],
  [/\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b/g, () => MASK],
  [/\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=-]{12,}/gi, (_m, scheme) => `${scheme} ${MASK}`],
  [/(\b[a-z][a-z0-9+.-]*:\/\/[^\s:/@]+:)[^\s@/]+@/gi, (_m, head) => `${head}${MASK}@`],
  [/(\b[A-Za-z0-9_.-]*(?:pass(?:word|wd)?|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|credential|auth)[A-Za-z0-9_.-]*\s*[:=]\s*)(["']?)([^\s"',;]{4,})\2/gi, (_m, head, quote) => `${head}${quote}${MASK}${quote}`],
];

/** `text` with every value that looks like a credential replaced by `[secret]`. */
export function maskIncidentSecrets(text: string): string {
  let out = text;
  for (const [pattern, replacement] of SECRET_PATTERNS) out = out.replace(pattern, replacement);
  return out;
}
