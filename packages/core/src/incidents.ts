/*
 * The private incident register: per project, on this core only, behind the
 * `incidents` experiment (a machine setting, off by default). One journal
 * setting row per project holds its incidents and the next number, so a
 * restart keeps them and a number is never reused. Every change sends
 * `incidents.changed` with the one incident; the server hands it to the owner,
 * paired devices, and the agents of that project only (agentHearsEvent).
 *
 * Who did what is the core's word: the reporter, the assignee, the resolver
 * and each history entry come from the connection, never from params. Text
 * passes `maskIncidentSecrets` before it is stored. See docs/internals/incidents.md.
 */

import {
  INCIDENT_AGENT_OPEN_MAX,
  INCIDENT_BODY_MAX,
  INCIDENT_CRITICAL,
  INCIDENT_DEFAULT_PRIORITY,
  INCIDENT_FINGERPRINT_MAX,
  INCIDENT_HISTORY_MAX,
  INCIDENT_LIST_MAX,
  INCIDENT_NOTE_MAX,
  INCIDENT_PRIORITIES,
  INCIDENT_RESOLUTION_MAX,
  INCIDENT_RESOLUTION_MIN,
  INCIDENT_STATUSES,
  INCIDENT_TAG_PATTERN,
  INCIDENT_TAGS_MAX,
  INCIDENT_TITLE_MAX,
  incidentKey,
  incidentParticipation,
  incidentWindow,
  maskIncidentSecrets,
} from '@boite/contracts';
import type {
  Incident,
  IncidentAction,
  IncidentActor,
  IncidentHistoryEntry,
  IncidentPriority,
  IncidentStatus,
  ProjectId,
  RpcParams,
  RpcResult,
  ThreadId,
} from '@boite/contracts';
import type { Core } from './core.ts';
import { refused } from './errors.ts';
import { machineName } from './paths.ts';
import type { Identity } from './sessions.ts';

export const INCIDENTS_OFF = 'incidents are off: the owner turns them on in Settings > Experiments > Incidents, or an agent asks with `boite settings request incidents true --why "..."`';

interface Register {
  next: number;
  incidents: Incident[];
}

function key(projectId: ProjectId): string {
  return `incidents:${projectId}`;
}

export function incidentsEnabled(core: Core): boolean {
  return core.settings.get().incidents === true;
}

function requireEnabled(core: Core): void {
  if (!incidentsEnabled(core)) throw refused(INCIDENTS_OFF, { setting: 'incidents' });
}

function load(core: Core, projectId: ProjectId): Register {
  const saved = core.journal.getSetting(key(projectId)) as Partial<Register> | null | undefined;
  if (saved === null || typeof saved !== 'object' || !Array.isArray(saved.incidents)) return { next: 1, incidents: [] };
  const incidents = saved.incidents.filter((row): row is Incident => typeof row === 'object' && row !== null && Number.isInteger((row as Incident).id) && INCIDENT_STATUSES.includes((row as Incident).status));
  const highest = incidents.reduce((max, row) => Math.max(max, row.id), 0);
  const next = Number.isInteger(saved.next) && (saved.next as number) > highest ? saved.next as number : highest + 1;
  return { next, incidents };
}

function store(core: Core, projectId: ProjectId, register: Register): void {
  core.journal.setSetting(key(projectId), register);
}

/** The project a call is about: an agent's thread's, a named thread's, or a named project. */
function scopeOf(core: Core, params: { threadId?: ThreadId; projectId?: ProjectId }): { projectId: ProjectId; threadId: ThreadId | null } {
  if (typeof params.threadId === 'string' && params.projectId !== undefined) return grantedScope(core, params.threadId, params.projectId);
  if (typeof params.threadId === 'string') {
    const thread = core.threads.require(params.threadId);
    // A mochi's own conversation stands in no project: its incidents are those of the projects granted to it.
    if (thread.projectId === null) throw refused(`incidents: thread ${params.threadId} is in no project; a mochi names a project granted to it (\`--project <id>\`, projectId)`, { threadId: params.threadId, field: 'projectId' });
    return { projectId: core.projects.require(thread.projectId).id, threadId: params.threadId };
  }
  if (typeof params.projectId === 'string') return { projectId: core.projects.require(params.projectId).id, threadId: null };
  throw refused('incidents: threadId or projectId is required', {});
}

/**
 * A thread and a project together: the thread's own project, or a local project
 * granted to the active mochi whose own conversation that thread is, read from
 * its profile at the moment of the call (as `resident.*` does). Anything else is
 * refused, so a thread of project B never reaches project A by naming it.
 */
function grantedScope(core: Core, threadId: ThreadId, projectId: unknown): { projectId: ProjectId; threadId: ThreadId } {
  if (typeof projectId !== 'string') throw refused('incidents: projectId must be a string', { field: 'projectId' });
  const thread = core.threads.require(threadId);
  if (thread.projectId === projectId) return { projectId: core.projects.require(projectId).id, threadId };
  const mochi = core.workforce.agentOfThread(threadId);
  const project = core.journal.getProject(projectId);
  if (mochi === null || mochi.status === 'archived' || !mochi.projectIds?.includes(projectId) || project === null || project.archived) {
    throw refused(`incidents: thread ${threadId} reaches only its own project, or a project granted to its mochi; ${projectId} is neither`, { threadId, projectId });
  }
  return { projectId: project.id, threadId };
}

/** Who is calling, as the core knows it. Params never name the actor. */
export function incidentActor(core: Core, identity: Identity): IncidentActor {
  if (identity.principal === 'agent' && identity.threadId !== null) {
    const thread = core.journal.getThread(identity.threadId);
    const model = thread ? [thread.providerId, thread.model].filter(Boolean).join('/') : '';
    return { kind: 'agent', label: thread?.title || 'Agent', threadId: identity.threadId, ...(model ? { model } : {}) };
  }
  if (identity.principal === 'session' && identity.sessionId !== null) {
    const row = core.journal.listSessions().find((session) => session.id === identity.sessionId);
    return { kind: 'device', label: row?.client_name || 'Paired device', deviceId: identity.sessionId };
  }
  if (identity.principal === 'owner' || identity.principal === 'session') return { kind: 'owner', label: 'Owner' };
  throw refused(`incidents are for the owner, paired devices and agents, not a ${identity.principal}`, { principal: identity.principal });
}

function text(value: unknown, field: string, max: number, required: boolean): string {
  if (value === undefined && !required) return '';
  if (typeof value !== 'string') throw refused(`incidents: ${field} must be a string`, { field });
  const trimmed = maskIncidentSecrets(value.trim());
  if (required && trimmed.length === 0) throw refused(`incidents: ${field} must not be empty`, { field });
  if (trimmed.length > max) throw refused(`incidents: ${field} is at most ${max} characters, this one is ${trimmed.length}`, { field, length: trimmed.length, max });
  return trimmed;
}

function priority(value: unknown): IncidentPriority {
  if (!INCIDENT_PRIORITIES.includes(value as IncidentPriority)) throw refused(`incidents: priority is ${INCIDENT_PRIORITIES.join(', ')}, not ${String(value)}`, { field: 'priority' });
  return value as IncidentPriority;
}

function status(value: unknown): IncidentStatus {
  if (!INCIDENT_STATUSES.includes(value as IncidentStatus)) throw refused(`incidents: status is ${INCIDENT_STATUSES.join(', ')}, not ${String(value)}`, { field: 'status' });
  return value as IncidentStatus;
}

function tags(value: unknown): string[] {
  if (!Array.isArray(value)) throw refused('incidents: tags must be a list of strings', { field: 'tags' });
  const out = [...new Set(value.map((tag) => typeof tag === 'string' ? tag.trim().toLowerCase() : ''))];
  const bad = out.find((tag) => !INCIDENT_TAG_PATTERN.test(tag));
  if (bad !== undefined) throw refused(`incidents: a tag is lower case letters, digits, "-" and ".", at most 32 characters, not ${JSON.stringify(bad)}`, { field: 'tags' });
  if (out.length > INCIDENT_TAGS_MAX) throw refused(`incidents: at most ${INCIDENT_TAGS_MAX} tags, not ${out.length}`, { field: 'tags' });
  return out;
}

function rank(priority: IncidentPriority): number {
  return INCIDENT_PRIORITIES.indexOf(priority);
}

function critical(incident: Incident): boolean {
  return incident.status !== 'resolved' && INCIDENT_CRITICAL.includes(incident.priority);
}

function push(incident: Incident, entry: IncidentHistoryEntry): void {
  incident.history.push(entry);
  // The creation stays; the oldest changes after it go first.
  if (incident.history.length > INCIDENT_HISTORY_MAX) incident.history.splice(1, incident.history.length - INCIDENT_HISTORY_MAX);
}

function emit(core: Core, incident: Incident, change: IncidentAction, raisedAttention: boolean): void {
  core.bus.emit('incidents.changed', { projectId: incident.projectId, incident, change, critical: raisedAttention && critical(incident) });
}

function order(incidents: Incident[]): Incident[] {
  const active = incidents.filter((row) => row.status !== 'resolved').sort((a, b) => rank(a.priority) - rank(b.priority) || b.createdAt - a.createdAt);
  const resolved = incidents.filter((row) => row.status === 'resolved').sort((a, b) => (b.resolvedAt ?? 0) - (a.resolvedAt ?? 0));
  return [...active, ...resolved];
}

export function listIncidents(core: Core, params: RpcParams<'incidents.list'>): RpcResult<'incidents.list'> {
  requireEnabled(core);
  const { projectId, threadId } = scopeOf(core, params);
  if (params.beforeId !== undefined && (!Number.isSafeInteger(params.beforeId) || params.beforeId < 0)) throw refused('incidents: beforeId must be a non-negative integer', { field: 'beforeId' });
  const all = load(core, projectId).incidents;
  const counts: Record<IncidentStatus, number> = { open: 0, in_progress: 0, resolved: 0 };
  for (const row of all) counts[row.status] += 1;
  const statuses = params.status?.map(status);
  const priorities = params.priority?.map(priority);
  const wanted = params.tags === undefined ? undefined : tags(params.tags);
  const ids = params.ids === undefined ? undefined : new Set(params.ids.filter((id) => Number.isInteger(id)));
  const words = typeof params.query === 'string' ? params.query.toLowerCase().split(/\s+/).filter(Boolean) : [];
  const matches = all.filter((row) => {
    if (params.participated && (!threadId || !incidentParticipation(row, threadId))) return false;
    if (statuses && !statuses.includes(row.status)) return false;
    if (priorities && !priorities.includes(row.priority)) return false;
    if (wanted && !wanted.every((tag) => row.tags.includes(tag))) return false;
    if (ids && !ids.has(row.id)) return false;
    if (words.length === 0) return true;
    const hay = `!${row.id} ${row.title} ${row.body} ${row.tags.join(' ')}`.toLowerCase();
    return words.every((word) => hay.includes(word));
  });
  const { rows, nextBeforeId } = incidentWindow(matches, params.beforeId);
  return { incidents: order(rows).slice(0, INCIDENT_LIST_MAX), counts, nextBeforeId };
}

export function createIncident(core: Core, params: RpcParams<'incidents.create'>, identity: Identity): RpcResult<'incidents.create'> {
  requireEnabled(core);
  const { projectId, threadId } = scopeOf(core, params);
  const actor = incidentActor(core, identity);
  const title = text(params.title, 'title', INCIDENT_TITLE_MAX, true).replace(/\s+/g, ' ');
  const body = text(params.body, 'body', INCIDENT_BODY_MAX, false);
  const level = params.priority === undefined ? INCIDENT_DEFAULT_PRIORITY : priority(params.priority);
  const labels = params.tags === undefined ? [] : tags(params.tags);
  const fingerprint = params.fingerprint === undefined ? undefined : text(params.fingerprint, 'fingerprint', INCIDENT_FINGERPRINT_MAX, true);
  const register = load(core, projectId);
  const now = Date.now();
  const wantedKey = incidentKey(title, fingerprint);
  const same = register.incidents.find((row) => row.status !== 'resolved' && incidentKey(row.title, row.fingerprint) === wantedKey);
  if (same !== undefined) {
    same.reports += 1;
    same.updatedAt = now;
    push(same, { at: now, actor, action: 'reported-again', ...(body ? { note: body.slice(0, 500) } : {}) });
    const raised = rank(level) < rank(same.priority);
    if (raised) {
      push(same, { at: now, actor, action: 'priority', from: same.priority, to: level });
      same.priority = level;
    }
    const merged = [...new Set([...same.tags, ...labels])].slice(0, INCIDENT_TAGS_MAX);
    if (merged.length !== same.tags.length) same.tags = merged;
    store(core, projectId, register);
    emit(core, same, 'reported-again', true);
    return { incident: same, duplicate: true };
  }
  if (actor.kind === 'agent') {
    const active = register.incidents.filter((row) => row.status !== 'resolved').length;
    if (active >= INCIDENT_AGENT_OPEN_MAX) throw refused(`an agent reports an incident only while the project holds fewer than ${INCIDENT_AGENT_OPEN_MAX} open ones, this one has ${active}`, { limit: INCIDENT_AGENT_OPEN_MAX, count: active });
  }
  const incident: Incident = {
    id: register.next,
    projectId,
    threadId,
    title,
    body,
    status: 'open',
    priority: level,
    tags: labels,
    machine: machineName(),
    reporter: actor,
    assignee: null,
    resolution: null,
    reports: 1,
    ...(fingerprint !== undefined ? { fingerprint } : {}),
    createdAt: now,
    updatedAt: now,
    resolvedAt: null,
    history: [{ at: now, actor, action: 'created', to: level }],
  };
  register.next += 1;
  register.incidents.push(incident);
  store(core, projectId, register);
  emit(core, incident, 'created', true);
  return { incident, duplicate: false };
}

export function updateIncident(core: Core, params: RpcParams<'incidents.update'>, identity: Identity): Incident {
  requireEnabled(core);
  const { projectId } = scopeOf(core, params);
  const actor = incidentActor(core, identity);
  const register = load(core, projectId);
  const incident = register.incidents.find((row) => row.id === params.incidentId);
  if (incident === undefined) throw refused(`no incident !${String(params.incidentId)} in this project`, { incidentId: params.incidentId });
  const now = Date.now();
  const note = params.note === undefined ? undefined : text(params.note, 'note', INCIDENT_NOTE_MAX, true);
  const next = params.status === undefined ? undefined : status(params.status);
  const changed: { action: IncidentAction | null } = { action: null };
  let attention = false;
  const record = (entry: Omit<IncidentHistoryEntry, 'at' | 'actor'>): void => {
    push(incident, { at: now, actor, ...entry });
    changed.action = entry.action;
  };

  if (next === 'resolved' && incident.status !== 'resolved') {
    if (params.resolution === undefined) throw refused(`incidents: resolving !${incident.id} needs resolution, the explanation of what was done or found (at least ${INCIDENT_RESOLUTION_MIN} characters)`, { field: 'resolution' });
  }
  if (params.resolution !== undefined && next !== 'resolved') throw refused('incidents: resolution goes with status resolved', { field: 'resolution' });
  if (incident.status === 'resolved' && next !== undefined && next !== 'resolved' && note === undefined) {
    throw refused(`incidents: reopening !${incident.id} needs note, why it is not resolved`, { field: 'note' });
  }

  if (params.title !== undefined) {
    const title = text(params.title, 'title', INCIDENT_TITLE_MAX, true).replace(/\s+/g, ' ');
    if (title !== incident.title) { record({ action: 'edited', from: incident.title, to: 'title' }); incident.title = title; }
  }
  if (params.body !== undefined) {
    const body = text(params.body, 'body', INCIDENT_BODY_MAX, false);
    if (body !== incident.body) { record({ action: 'edited', to: 'body' }); incident.body = body; }
  }
  if (params.priority !== undefined) {
    const level = priority(params.priority);
    if (level !== incident.priority) {
      record({ action: 'priority', from: incident.priority, to: level });
      attention ||= rank(level) < rank(incident.priority) && INCIDENT_CRITICAL.includes(level);
      incident.priority = level;
    }
  }
  if (params.tags !== undefined) {
    const labels = tags(params.tags);
    if (labels.join(',') !== incident.tags.join(',')) { record({ action: 'tags', from: incident.tags.join(','), to: labels.join(',') }); incident.tags = labels; }
  }
  if (params.assign === 'self') {
    if (incident.status === 'resolved' && next === undefined) throw refused(`incidents: !${incident.id} is resolved; reopen it with status open and a note first`, { incidentId: incident.id });
    const sameActor = incident.assignee !== null && incident.assignee.kind === actor.kind && incident.assignee.threadId === actor.threadId && incident.assignee.deviceId === actor.deviceId;
    if (!sameActor) { record({ action: 'assigned', ...(incident.assignee ? { from: incident.assignee.label } : {}), to: actor.label }); incident.assignee = actor; }
  } else if (params.assign === null) {
    if (incident.assignee !== null) { record({ action: 'unassigned', from: incident.assignee.label }); incident.assignee = null; }
  } else if (params.assign !== undefined) {
    throw refused(`incidents: assign is "self" or null, not ${JSON.stringify(params.assign)}`, { field: 'assign' });
  }

  let target = next;
  // Taking an open incident starts the work on it.
  if (target === undefined && params.assign === 'self' && incident.status === 'open') target = 'in_progress';
  if (target !== undefined && target !== incident.status) {
    if (target === 'resolved') {
      const resolution = text(params.resolution, 'resolution', INCIDENT_RESOLUTION_MAX, true);
      if (resolution.length < INCIDENT_RESOLUTION_MIN) throw refused(`incidents: a resolution is at least ${INCIDENT_RESOLUTION_MIN} characters, this one is ${resolution.length}`, { field: 'resolution' });
      if (actor.kind === 'agent' && actor.threadId) incident.resolverThreadIds = [...new Set([...(incident.resolverThreadIds ?? []), actor.threadId])];
      incident.resolution = { text: resolution, by: actor, at: now };
      incident.resolvedAt = now;
      record({ action: 'resolved', from: incident.status, to: 'resolved', note: resolution });
    } else if (incident.status === 'resolved') {
      incident.resolution = null;
      incident.resolvedAt = null;
      record({ action: 'reopened', from: 'resolved', to: target, ...(note ? { note } : {}) });
      attention = true;
    } else {
      record({ action: 'status', from: incident.status, to: target, ...(note ? { note } : {}) });
    }
    incident.status = target;
  } else if (note !== undefined) {
    record({ action: 'note', note });
  }

  if (changed.action === null) return incident;
  incident.updatedAt = now;
  store(core, projectId, register);
  emit(core, incident, changed.action, attention);
  return incident;
}

/**
 * What the agent prompt says while the experiment is on: `!123`, and that a
 * guard it worked around is still an incident to report.
 */
export function incidentsGuide(core: Core): string | null {
  if (!incidentsEnabled(core)) return null;
  return [
    'Incidents: this project keeps a private incident list. `boite report "<title>" [--body <text>] [--priority P0..P3] [--tag <t>]` files one;',
    'report a broken tool, a crash or a guard, even one you worked around, and keep working. `!123` in a message names incident 123 of this project;',
    '`boite incidents [show <n>|take <n>|resolve <n> --why <text>|reopen <n> --why <text>]` reads and closes them. Never put a secret in one.',
  ].join(' ');
}

export function registerIncidentMethods(core: Core): void {
  core.router.register('incidents.list', (params) => listIncidents(core, params));
  core.router.register('incidents.create', (params, ctx) => createIncident(core, params, ctx.connection.identity));
  core.router.register('incidents.update', (params, ctx) => updateIncident(core, params, ctx.connection.identity));
}
