/**
 * The incidents page's pure side: the search and filters, the counts, the
 * order, the actions a state offers and the `!123` mentions. The types are the
 * contract's (`packages/contracts/src/incidents.ts`).
 */

import type { Incident, IncidentPriority } from '@boite/contracts';

export { incidentParticipation as participation } from '@boite/contracts';
export type { Incident, IncidentActor, IncidentHistoryEntry, IncidentPriority, IncidentStatus } from '@boite/contracts';

/** Mirrors of the contract's lists, kept local so this file loads before the contract's index exports them. */
export const PRIORITIES: readonly IncidentPriority[] = ['P0', 'P1', 'P2', 'P3'];
/** The shortest explanation the core takes for a resolution (`INCIDENT_RESOLUTION_MIN`). */
export const RESOLUTION_MIN = 10;

/** Which incidents the list shows: by state, priority, tag, reporter kind, and words. */
export interface IncidentFilter {
  /** `active` is open and in progress together, the list's default. */
  state: 'active' | 'resolved' | 'all';
  priority: IncidentPriority | null;
  tag: string | null;
  reporter: 'owner' | 'agent' | null;
  query: string;
}

export const DEFAULT_FILTER: IncidentFilter = { state: 'active', priority: null, tag: null, reporter: null, query: '' };

/**
 * A search box line: words match the title, body, tags, machine and people,
 * `#12` or `!12` matches the number, `p0`..`p3` the priority.
 */
export function matchesQuery(incident: Incident, query: string): boolean {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return true;
  const hay = [incident.title, incident.body, ...incident.tags, incident.machine, incident.reporter.label, incident.assignee?.label ?? '', incident.resolution?.text ?? '']
    .join('\n')
    .toLowerCase();
  return words.every((word) => {
    const number = /^[#!]?(\d+)$/.exec(word);
    if (number && Number(number[1]) === incident.id) return true;
    if (/^p[0-3]$/.test(word)) return incident.priority.toLowerCase() === word;
    return hay.includes(word);
  });
}

export function matchesFilter(incident: Incident, filter: IncidentFilter): boolean {
  if (filter.state === 'active' && incident.status === 'resolved') return false;
  if (filter.state === 'resolved' && incident.status !== 'resolved') return false;
  if (filter.priority && incident.priority !== filter.priority) return false;
  if (filter.tag && !incident.tags.includes(filter.tag)) return false;
  if (filter.reporter === 'agent' && incident.reporter.kind !== 'agent') return false;
  if (filter.reporter === 'owner' && incident.reporter.kind === 'agent') return false;
  return matchesQuery(incident, filter.query);
}

/** Active ones first, the most urgent first, then the newest; resolved ones by when they were resolved. */
export function sortIncidents(incidents: readonly Incident[]): Incident[] {
  const rank = (incident: Incident) => (incident.status === 'resolved' ? 1 : 0);
  return [...incidents].sort(
    (a, b) =>
      rank(a) - rank(b) ||
      (rank(a) === 0 ? a.priority.localeCompare(b.priority) : 0) ||
      (b.resolvedAt ?? b.createdAt) - (a.resolvedAt ?? a.createdAt) ||
      b.id - a.id
  );
}

export interface IncidentCounts {
  active: number;
  resolved: number;
  inProgress: number;
  /** Active P0 and P1: what the head shows in the alert colour. */
  urgent: number;
}

/** Counts read before the state filter, so the tabs say what each one would show. */
export function countIncidents(incidents: readonly Incident[], filter: IncidentFilter): IncidentCounts {
  const rest = incidents.filter((incident) => matchesFilter(incident, { ...filter, state: 'all' }));
  const active = rest.filter((incident) => incident.status !== 'resolved');
  return {
    active: active.length,
    resolved: rest.length - active.length,
    inProgress: active.filter((incident) => incident.status === 'in_progress').length,
    urgent: active.filter((incident) => incident.priority === 'P0' || incident.priority === 'P1').length
  };
}

/**
 * The list once `incidents.changed` or an answer brought one incident: it
 * takes the place of the one with its number, or joins the list. An older copy
 * (an event that arrives after the answer it caused) never undoes a newer one.
 */
export function upsertIncident(incidents: readonly Incident[], incident: Incident): Incident[] {
  const at = incidents.findIndex((one) => one.id === incident.id && one.projectId === incident.projectId);
  if (at < 0) return [...incidents, incident];
  if (incidents[at]!.updatedAt > incident.updatedAt) return [...incidents];
  return incidents.map((one, index) => (index === at ? incident : one));
}

/** Every tag of the list, the most used first, for the tag filter. */
export function incidentTags(incidents: readonly Incident[]): string[] {
  const seen = new Map<string, number>();
  for (const incident of incidents) for (const tag of incident.tags) seen.set(tag, (seen.get(tag) ?? 0) + 1);
  return [...seen].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([tag]) => tag);
}

/** Tags as the create form takes them: comma or space separated, lower case, no `#`, at most 12, the core's pattern. */
export function parseTags(text: string): string[] {
  const tags = text
    .split(/[\s,]+/)
    .map((tag) => tag.replace(/^#/, '').trim().toLowerCase())
    .filter((tag) => /^[a-z0-9][a-z0-9.-]{0,31}$/.test(tag));
  return [...new Set(tags)].slice(0, 12);
}

/** The actions an incident offers in its state. Resolve always asks for an explanation. */
export function incidentActions(incident: Incident): ('claim' | 'release' | 'resolve' | 'reopen')[] {
  if (incident.status === 'resolved') return ['reopen'];
  if (incident.status === 'open') return ['claim', 'resolve'];
  return ['release', 'resolve'];
}

/** `!123` at the start of the text or after a space or an opening bracket, never inside a word or a URL. */
const MENTION = /(^|[\s([{])!(\d{1,7})(?![\w-])/g;

/**
 * The `!` word the caret ends, as the composer's menu asks: the digits typed so
 * far (maybe none), and where the word starts. Null when the caret is elsewhere.
 */
export function mentionQueryAt(text: string, caret: number): { start: number; query: string } | null {
  const before = text.slice(0, caret);
  const match = /(^|[\s([{])!(\d{0,7})$/.exec(before);
  if (!match) return null;
  return { start: caret - match[2]!.length - 1, query: match[2]! };
}

/**
 * The incidents the composer's `!` menu offers. They come from the open
 * thread's project list only, so another project's incident never shows.
 */
export function mentionChoices(incidents: readonly Incident[], projectId: string | null, query: string, limit = 8): Incident[] {
  if (projectId === null) return [];
  return sortIncidents(incidents.filter((incident) => incident.projectId === projectId))
    .filter((incident) => (query ? String(incident.id).startsWith(query) : incident.status !== 'resolved'))
    .slice(0, limit);
}

/** The pick written in: `!123 ` in place of the `!` word. */
export function insertMention(text: string, start: number, caret: number, id: number): { text: string; caret: number } {
  const word = `!${id} `;
  const after = text.slice(caret).replace(/^\d+/, '');
  return { text: text.slice(0, start) + word + after.replace(/^ /, ''), caret: start + word.length };
}

/** The numbers a text's `!123` mentions name, in order, once each: what a message asks its project for. */
export function mentionIds(text: string): number[] {
  if (!text.includes('!')) return [];
  const seen = new Set<number>();
  for (const match of text.matchAll(MENTION)) seen.add(Number(match[2]));
  return [...seen];
}

export type MentionPart = { text: string } | { text: string; incident: Incident };

/**
 * A message's text split around its `!123` mentions. A number links only when
 * the incident is in `known`, the list of the message's own project: anything
 * else stays plain text and tells nothing about another project.
 */
export function splitMentions(text: string, known: readonly Incident[], projectId: string | null): MentionPart[] {
  if (projectId === null || !text.includes('!')) return [{ text }];
  const parts: MentionPart[] = [];
  let last = 0;
  for (const match of text.matchAll(MENTION)) {
    const id = Number(match[2]);
    const incident = known.find((one) => one.id === id && one.projectId === projectId);
    if (!incident) continue;
    const start = match.index! + match[1]!.length;
    if (start > last) parts.push({ text: text.slice(last, start) });
    parts.push({ text: `!${id}`, incident });
    last = start + 1 + match[2]!.length;
  }
  if (last < text.length) parts.push({ text: text.slice(last) });
  return parts.length ? parts : [{ text }];
}
