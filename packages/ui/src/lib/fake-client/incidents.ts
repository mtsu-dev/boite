/**
 * The incidents register as the core keeps it (`packages/contracts/src/incidents.ts`):
 * one list per project, numbered from 1, refused while the `incidents` setting
 * is off. Who acts is read from the caller, never from the params.
 */
import { incidentParticipation, incidentWindow, reachRefusal } from '@boite/contracts';
import type { Incident, IncidentAction, IncidentActor, IncidentScope, IncidentsRpcMethods, IncidentStatus, ProjectId } from '@boite/contracts';
import { mochiWorksIn } from './checks';
import { refusal } from './shared';
import type { FakeContext } from './context';
import { sortIncidents } from '../incidents';

type Methods = { [M in keyof IncidentsRpcMethods]: (params: IncidentsRpcMethods[M]['params']) => Promise<IncidentsRpcMethods[M]['result']> };

const registers = new WeakMap<FakeContext, Map<string, Incident[]>>();
const TAG = /^[a-z0-9][a-z0-9.-]{0,31}$/;

function register(ctx: FakeContext, projectId: string): Incident[] {
  let all = registers.get(ctx);
  if (!all) registers.set(ctx, (all = new Map()));
  let list = all.get(projectId);
  if (!list) all.set(projectId, (list = []));
  return list;
}

function ensureOn(ctx: FakeContext): void {
  if (!(ctx.settingsInForce() as { incidents?: boolean }).incidents) throw refusal('incidents are off: turn on Incidents in Settings, Experiments');
}

/** The project a call names, and the thread when it names one. An agent may only name its own thread. */
function scopeOf(ctx: FakeContext, scope: IncidentScope): { projectId: ProjectId; threadId: string | null } {
  if (scope.threadId) {
    if (ctx.bus.principal === 'agent' && ctx.agentThreadId !== scope.threadId) throw refusal('threadId: an agent reads incidents of its own thread only');
    const ownProject = ctx.thread(scope.threadId).projectId;
    const projectId = scope.projectId ?? ownProject;
    if (projectId && projectId !== ownProject) {
      const snapshot = ctx.agents.snapshot();
      const id = snapshot.sessions.find(row => row.threadId === scope.threadId)?.agentId
        ?? snapshot.status?.find(row => row.threadId === scope.threadId)?.agentId;
      const mochi = snapshot.profiles.find(row => row.id === id);
      // As the core: a personal mochi reaches any active project outside drafts; a built-in only its own.
      if (!mochi || mochi.builtin || mochi.status === 'archived' || !mochiWorksIn(ctx, projectId)) {
        throw refusal('projectId: this conversation cannot access this project');
      }
    }
    if (projectId === null) throw refusal('threadId: this conversation has no project');
    return { projectId, threadId: scope.threadId };
  }
  if (ctx.bus.principal === 'agent') throw refusal('projectId: an agent passes its own threadId');
  if (!scope.projectId) throw refusal('scope: expected threadId or projectId');
  return { projectId: scope.projectId, threadId: null };
}

/** The same for what an agent may leave in another project, of which it reads nothing. */
function placeOf(ctx: FakeContext, scope: IncidentScope): { projectId: ProjectId; threadId: string | null; far: boolean } {
  const own = scope.threadId ? ctx.thread(scope.threadId).projectId : null;
  if (ctx.bus.principal !== 'agent' || !scope.threadId || ctx.agentThreadId !== scope.threadId || !own || !scope.projectId || scope.projectId === own) {
    return { ...scopeOf(ctx, scope), far: false };
  }
  if (ctx.settingsInForce().coordinationReach === 'project') throw refusal(reachRefusal('project', 'machine'));
  if (!mochiWorksIn(ctx, scope.projectId)) throw refusal('projectId: no project at work here');
  return { projectId: scope.projectId, threadId: scope.threadId, far: true };
}

function actorOf(ctx: FakeContext, threadId: string | null, far = false): IncidentActor {
  if (ctx.bus.principal === 'agent' && threadId) return { kind: 'agent', label: far ? 'Agent of another project' : ctx.threads.get(threadId)?.title ?? 'Agent', threadId };
  if (ctx.bus.principal === 'session') return { kind: 'device', label: 'Phone' };
  return { kind: 'owner', label: 'Owner' };
}

function emit(ctx: FakeContext, incident: Incident, change: IncidentAction): void {
  ctx.emit('incidents.changed', { projectId: incident.projectId, incident: structuredClone(incident), change, critical: incident.status !== 'resolved' && (incident.priority === 'P0' || incident.priority === 'P1') });
}

function tagsOf(tags: string[] | undefined): string[] {
  const clean = [...new Set((tags ?? []).map((tag) => tag.trim().toLowerCase()))];
  if (clean.length > 12 || clean.some((tag) => !TAG.test(tag))) throw refusal('tags: expected up to 12 tags matching a-z, 0-9, dot and dash');
  return clean;
}

export function incidentMethods(ctx: FakeContext): Methods {
  return {
    'incidents.list': async (params) => {
      ensureOn(ctx);
      const { projectId, threadId } = scopeOf(ctx, params);
      const list = register(ctx, projectId);
      const counts: Record<IncidentStatus, number> = { open: 0, in_progress: 0, resolved: 0 };
      for (const incident of list) counts[incident.status]++;
      const query = params.query?.trim().toLowerCase();
      const incidents = list.filter((incident) =>
        (!params.participated || (threadId && incidentParticipation(incident, threadId))) &&
        (!params.status?.length || params.status.includes(incident.status)) &&
        (!params.priority?.length || params.priority.includes(incident.priority)) &&
        (!params.tags?.length || params.tags.every((tag) => incident.tags.includes(tag))) &&
        (!params.ids || params.ids.includes(incident.id)) &&
        (!query || `${incident.title}\n${incident.body}`.toLowerCase().includes(query)));
      const { rows, nextBeforeId } = incidentWindow(incidents, params.beforeId);
      return { incidents: structuredClone(sortIncidents(rows).slice(0, 500)), counts, nextBeforeId };
    },
    'incidents.create': async (params) => {
      ensureOn(ctx);
      const { projectId, threadId, far } = placeOf(ctx, params);
      const title = params.title?.trim() ?? '';
      if (!title || title.length > 200) throw refusal('title: expected 1 to 200 characters');
      const list = register(ctx, projectId);
      const key = params.fingerprint ?? title.toLowerCase().replace(/\s+/g, ' ');
      const at = ctx.now();
      const actor = actorOf(ctx, threadId, far);
      const incident = (id: number): Incident => ({
        id, projectId, threadId, title, body: params.body?.trim() ?? '', status: 'open', priority: params.priority ?? 'P2', tags: tagsOf(params.tags),
        machine: ctx.identity.name, reporter: actor, assignee: null, resolution: null, reports: 1,
        ...(params.fingerprint ? { fingerprint: params.fingerprint } : {}),
        createdAt: at, updatedAt: at, resolvedAt: null, history: [{ at, actor, action: 'created' }]
      });
      const same = list.find((one) => one.status !== 'resolved' && (one.fingerprint ?? one.title.toLowerCase().replace(/\s+/g, ' ')) === key);
      if (same) {
        same.reports++;
        same.updatedAt = at;
        same.history.push({ at, actor, action: 'reported-again' });
        emit(ctx, same, 'reported-again');
        return { incident: far ? incident(same.id) : structuredClone(same), duplicate: true };
      }
      const created = incident(list.reduce((top, one) => Math.max(top, one.id), 0) + 1);
      list.push(created);
      emit(ctx, created, 'created');
      return { incident: structuredClone(created), duplicate: false };
    },
    'incidents.fix': async (params) => {
      ensureOn(ctx);
      const { projectId, threadId, far } = placeOf(ctx, params);
      const incident = register(ctx, projectId).find((one) => one.id === params.incidentId);
      if (!incident) throw ctx.notFound('incident', String(params.incidentId));
      if (incident.status === 'resolved') throw refusal(`incidents: !${incident.id} is resolved already`);
      if (!/^https:\/\/[^/]+\/[^/]+\/[^/]+\/pull\/[1-9]\d*$/.test(params.url)) throw refusal('pull request url must be https://host/owner/repository/pull/number');
      const at = ctx.now();
      const by = actorOf(ctx, threadId, far);
      // Nothing is ever merged here.
      const known = incident.fix?.url === params.url;
      incident.fix = { url: params.url, by, at };
      if (!known) {
        incident.updatedAt = at;
        incident.history.push({ at, actor: by, action: 'note', note: `Fixed by ${params.url}: its merge into main closes this.` });
        emit(ctx, incident, 'note');
      }
      return { incidentId: incident.id, url: params.url, base: 'main', closed: false };
    },
    'incidents.update': async (params) => {
      ensureOn(ctx);
      const { projectId, threadId } = scopeOf(ctx, params);
      const incident = register(ctx, projectId).find((one) => one.id === params.incidentId);
      if (!incident) throw ctx.notFound('incident', String(params.incidentId));
      const at = ctx.now();
      const actor = actorOf(ctx, threadId);
      let change: IncidentAction = 'edited';
      if (params.status === 'resolved' && incident.status !== 'resolved') {
        const text = params.resolution?.trim() ?? '';
        if (text.length < 10 || text.length > 4000) throw refusal('resolution: say what fixed it, 10 to 4000 characters');
        incident.status = 'resolved';
        if (actor.kind === 'agent' && actor.threadId) incident.resolverThreadIds = [...new Set([...(incident.resolverThreadIds ?? []), actor.threadId])];
        incident.resolution = { text, by: actor, at };
        delete incident.fix;
        incident.resolvedAt = at;
        change = 'resolved';
        incident.history.push({ at, actor, action: 'resolved', note: text });
      } else if (params.status && params.status !== 'resolved' && incident.status === 'resolved') {
        const note = params.note?.trim() ?? '';
        if (!note) throw refusal('note: say why the incident is back');
        incident.status = params.status;
        incident.resolution = null;
        incident.resolvedAt = null;
        change = 'reopened';
        incident.history.push({ at, actor, action: 'reopened', note });
      }
      if (params.assign === 'self') {
        incident.assignee = actor;
        if (incident.status === 'open') incident.status = 'in_progress';
        change = 'assigned';
        incident.history.push({ at, actor, action: 'assigned' });
      } else if (params.assign === null) {
        incident.assignee = null;
        if (incident.status === 'in_progress') incident.status = 'open';
        change = 'unassigned';
        incident.history.push({ at, actor, action: 'unassigned' });
      }
      if (params.priority && params.priority !== incident.priority) {
        incident.history.push({ at, actor, action: 'priority', from: incident.priority, to: params.priority });
        incident.priority = params.priority;
        change = 'priority';
      }
      if (params.tags) { incident.tags = tagsOf(params.tags); change = 'tags'; }
      if (params.title?.trim()) incident.title = params.title.trim();
      if (params.body !== undefined) incident.body = params.body.trim();
      incident.updatedAt = at;
      emit(ctx, incident, change);
      return structuredClone(incident);
    }
  };
}

/** A demo project's register for captures: invented incidents in every state. */
export function seedIncidents(ctx: FakeContext, projectId: string, threadId: string | null, now: number): void {
  const agent: IncidentActor = { kind: 'agent', label: 'Build agent', ...(threadId ? { threadId } : {}) };
  const owner: IncidentActor = { kind: 'owner', label: 'Owner' };
  const minute = 60_000;
  const base = { projectId: projectId as ProjectId, threadId: threadId as Incident['threadId'], machine: 'demo-desktop', resolution: null, reports: 1, resolvedAt: null, body: '' } as const;
  const list = register(ctx, projectId);
  list.length = 0;
  list.push(
    { ...base, id: 1, title: 'Release build fails on the asset step', body: 'The packer stops on a texture larger than the atlas. Seen on two runs in a row.', status: 'open', priority: 'P0', tags: ['build', 'assets'], reporter: agent, assignee: null, createdAt: now - 12 * minute, updatedAt: now - 12 * minute, history: [{ at: now - 12 * minute, actor: agent, action: 'created' }] },
    { ...base, id: 2, title: 'Save file grows after each night', status: 'in_progress', priority: 'P1', tags: ['saves'], reporter: owner, assignee: agent, reports: 3, createdAt: now - 3 * 60 * minute, updatedAt: now - 30 * minute, history: [{ at: now - 3 * 60 * minute, actor: owner, action: 'created' }, { at: now - 30 * minute, actor: agent, action: 'assigned' }] },
    { ...base, id: 3, title: 'Menu text overlaps at 4K', status: 'open', priority: 'P3', tags: ['ui'], reporter: owner, assignee: null, machine: 'demo-laptop', createdAt: now - 26 * 60 * minute, updatedAt: now - 26 * 60 * minute, history: [{ at: now - 26 * 60 * minute, actor: owner, action: 'created' }] },
    { ...base, id: 4, title: 'Test runner timed out on CI', status: 'resolved', priority: 'P2', tags: ['ci'], reporter: owner, assignee: agent, resolution: { text: 'Raised the per-test timeout for the shader suite and split it in two.', by: agent, at: now - 50 * minute }, resolvedAt: now - 50 * minute, createdAt: now - 5 * 60 * minute, updatedAt: now - 50 * minute, history: [{ at: now - 5 * 60 * minute, actor: owner, action: 'created' }, { at: now - 50 * minute, actor: agent, action: 'resolved' }] }
  );
  // A second !1 belongs to an unrelated conversation in a different project.
  register(ctx, 'p-notes').push({
    ...base, id: 1, projectId: 'p-notes', threadId: 't-descriptors', title: 'Search misses recently edited notes',
    body: 'The index still contains the previous title until the notebook is reopened.',
    status: 'open', priority: 'P1', tags: ['search'], reporter: owner, assignee: null,
    createdAt: now - 40 * minute, updatedAt: now - 40 * minute,
    history: [{ at: now - 40 * minute, actor: owner, action: 'created' }]
  });
}
