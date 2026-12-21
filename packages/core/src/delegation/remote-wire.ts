/** What two machines of the group say to each other about a subagent (`delegation/remote.ts`), and the check of a start. */
import type { ContextPreset, ContextRequest, DelegationInput, DelegationWorktree, PermissionMode, RpcParams, ThreadSummary, Turn } from '@boite/contracts';
import { invalidParams, refused, requiredText as text } from '../errors.ts';
import { PERMISSION_MODES } from '../threads/group-spawn.ts';

export function parseRemoteSpawn(params: RpcParams<'delegation.spawn'>, mochi: boolean, workflow: boolean) {
  const requestId = text(params.requestId, 'requestId', 128);
  const task = text(params.task, 'task', 12000);
  const title = params.title === undefined ? task.split('\n')[0]!.slice(0, 80) : text(params.title, 'title', 120);
  if (params.worktree !== undefined && typeof params.worktree !== 'boolean') throw invalidParams('worktree: expected true, false or absent');
  const worktree = params.worktree === true;
  const project = params.project === undefined ? undefined : text(params.project, 'project', 4096).trim();
  if (mochi && !project) {
    throw refused(workflow
      ? "delegation.spawn.project: a mochi must name the project in the workflow step"
      : 'delegation.spawn.project: a mochi names the project on that machine with --project', { field: 'project' });
  }
  const context = params.context;
  if (context !== undefined && (context === null || (typeof context !== 'string' && typeof context !== 'object') || Array.isArray(context))) throw invalidParams('context: expected a preset or a context request');
  const request = {
    profileId: params.profileId ?? null,
    ...(params.model === undefined ? {} : { model: text(params.model, 'model', 256).trim() }),
    ...(params.effort === undefined ? {} : { effort: text(params.effort, 'effort', 32).trim() }),
    ...(params.speed === undefined ? {} : { speed: text(params.speed, 'speed', 64).trim() }),
  };
  return { requestId, task, title, worktree, project, context, request };
}

/** The model a child runs on there. `strict`: picked from that machine's list, so exactly that or nothing. */
export interface WireRoute { providerId: string; model: string | null; effort: string | null; speed: string | null; strict?: true }

/** What the caller's machine sends with `delegation.start`. */
export interface Start {
  /** `incognito`: whether the parent is an incognito conversation, whose child here keeps its work out of what others see. Absent from an older caller, which could not say. */
  parent: { threadId: string; title: string; projectId: string; project: string; incognito?: boolean };
  requestId: string;
  /** The caller's fingerprint of the spawn: the same request id with another one is refused. */
  fingerprint: string;
  task: string;
  title: string;
  worktree: boolean;
  workflow?: boolean;
  /** The parent is a personal mochi: the member checks its lease, `groupBots` and the explicit `project` (`GroupBotHost.mochiProject`). */
  mochi?: true;
  project?: string;
  context?: ContextRequest | ContextPreset;
  route: WireRoute;
  permissionMode: PermissionMode;
}

/** A child as the member last saw it: what `delegate list` shows on the caller's machine. */
export interface ChildState {
  thread: ThreadSummary;
  /** This member sends fresh state when a PR wait starts or ends between turns. */
  reportsWatchChanges?: true;
  lastTurn: Turn | null;
  result: string | null;
  needsInput?: DelegationInput[];
  worktree?: DelegationWorktree;
  /** Its project's name on the member. */
  project?: string;
  /** Its cut turn will continue or is waiting for a queued follow-up. Absent once that stop is final. */
  restarting?: true;
  /** The turn targeted by this workflow stop, even after a new turn starts. */
  workflowStop?: { seq: number; turn: Pick<Turn, 'id' | 'finishedAt' | 'usage'> };
}

/** What a member answers to `delegation.start`. */
export interface Started { childId: string; at: number; state: ChildState }

/** One entry of the member's outbox to the caller. */
export interface Report {
  key: string;
  parentId: string;
  childId: string;
  requestId: string;
  at: number;
  state?: ChildState;
  removed?: true;
  letter?: { origin: 'result' | 'question' | 'agent'; requestId: string; text: string; checkpoint?: true; owed?: true };
}

/**
 * One entry of the caller's outbox to the member. Each stop asked is numbered
 * in the order the caller asked it: the member applies it once, and never
 * after one it applied later, however often or late it arrives.
 */
export interface Stop { key: string; seq: number; parentId: string; childId: string; retire?: true; workflow?: true; silent?: true }
export type StopIntent = Pick<Stop, 'seq' | 'retire' | 'workflow' | 'silent'>;

/** The caller's record of a child on another machine. `childId` is null until that machine answered or reported. */
export interface RemoteChild {
  coreId: string;
  machine: string;
  childId: string | null;
  requestId: string;
  fingerprint: string;
  task: string;
  profileId: string;
  title: string;
  state: ChildState | null;
  /** When the member took the state kept here; an older one arriving late is ignored. */
  at: number;
  createdAt: number;
  retired?: true;
  /** A stop asked before the member named the child: it goes once a report or a late answer names it. */
  stopping?: true;
  workflowStop?: number;
  workflowStopTurnId?: string;
  /** A workflow step's: its run follows it, so `delegate list` does not show it and its result and questions are not mail. */
  workflow?: true;
  /** This child received permission to resume after a quota reset. */
  quotaResume?: true;
  /** The latest Stop for a quota retry that its machine has yet to confirm. */
  pendingQuotaStop?: Pick<Stop, 'key' | 'seq'>;
  /** The member could not continue this checkpoint, retained across later state reports and caller restarts. */
  interruption?: { turnId: string; error: string };
}

/** The member's link from a child here to its parent on another machine. `stop`: the number of the last stop applied to it. `mochi`: its parent is a personal mochi there. */
export interface ParentLink { coreId: string; machine: string; parentId: string; title: string; projectId: string; project: string; requestId: string; fingerprint: string; at: number; workflow?: boolean; stop?: number; workflowStop?: { seq: number; turnId: string }; incognito?: boolean; mochi?: true }

export function remoteWorkflow(link: ParentLink): boolean {
  // Older callers and journalled links only have the generated workflow request id.
  return link.workflow ?? /^wf-[a-f0-9]{64}$/.test(link.requestId);
}

export function stopSequence(value: unknown, field: string): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) throw invalidParams(`${field}: expected the stop's number`);
  return value;
}

/** The number of the last stop applied to a child here, 0 when none was. */
export function appliedStop(link: ParentLink | undefined): number {
  return typeof link?.stop === 'number' ? link.stop : 0;
}

function attachedStop(raw: Record<string, unknown>): StopIntent {
  return { seq: stopSequence(raw.stop, 'delegation.letter.stop'), workflow: raw.workflowStop === true ? true : undefined, silent: raw.silentStop === true ? true : undefined };
}

export function attachedStops(raw: Record<string, unknown>): StopIntent[] {
  if (raw.stop === undefined) return [];
  const latest = attachedStop(raw);
  if (raw.earlierStops === undefined) return [latest];
  if (!Array.isArray(raw.earlierStops)) throw invalidParams('delegation.letter.earlierStops: expected a list');
  const stops = [...raw.earlierStops.map(entry => attachedStop(entry ?? {})), latest];
  if (stops.some((stop, index) => index > 0 && stop.seq <= stops[index - 1]!.seq)) {
    throw invalidParams('delegation.letter.earlierStops: expected stops in increasing order before the latest stop');
  }
  return stops;
}

/** Keep the latest Stop in the original fields for members on an earlier version. */
export function stopsForLetter(entries: Stop[], childId: string) {
  const earlier = entries.filter(stop => stop.childId === childId).sort((a, b) => a.seq - b.seq);
  const latest = earlier.pop();
  if (!latest) return {};
  return {
    stop: latest.seq, workflowStop: latest.workflow, silentStop: latest.silent,
    ...(earlier.length ? { earlierStops: earlier.map(stop => ({ stop: stop.seq, workflowStop: stop.workflow, silentStop: stop.silent })) } : {}),
  };
}

export function trackWorkflowStop(record: RemoteChild, next: () => number): number {
  if (record.workflowStop !== undefined) return record.workflowStop;
  const turn = record.state?.lastTurn;
  if (turn && turn.finishedAt === null) record.workflowStopTurnId = turn.id;
  return record.workflowStop = next();
}

export function workflowStopReceipt(receipt: ParentLink['workflowStop'], last: Turn | null, getTurn: (id: string) => Turn | null): ChildState['workflowStop'] {
  if (!receipt) return undefined;
  const turn = receipt.turnId === last?.id ? last : getTurn(receipt.turnId);
  return turn ? { seq: receipt.seq, turn: { id: turn.id, finishedAt: turn.finishedAt, usage: turn.usage } } : undefined;
}

export const readableState = (value: unknown): value is ChildState => {
  const state = value as ChildState | null;
  return typeof state?.thread?.id === 'string' && typeof state.thread.status === 'string' && typeof state.thread.title === 'string'
    && (state.lastTurn === null || typeof state.lastTurn?.id === 'string') && (state.result === null || typeof state.result === 'string')
    && (state.needsInput === undefined || Array.isArray(state.needsInput))
    && (state.reportsWatchChanges === undefined || state.reportsWatchChanges === true)
    && (state.workflowStop === undefined || Number.isSafeInteger(state.workflowStop?.seq) && typeof state.workflowStop.turn?.id === 'string');
};

/** A `delegation.start` request checked field by field. */
export function checkStart(value: unknown): Start {
  const raw = (value ?? {}) as Record<string, unknown>;
  const parent = (raw.parent ?? {}) as Record<string, unknown>;
  const route = (raw.route ?? {}) as Record<string, unknown>;
  const optional = (field: unknown, name: string, max: number): string | null => (field === null || field === undefined ? null : text(field, `delegation.start.route.${name}`, max));
  if (typeof raw.worktree !== 'boolean') throw invalidParams('delegation.start.worktree: expected true or false');
  if (raw.workflow !== undefined && typeof raw.workflow !== 'boolean') throw invalidParams('delegation.start.workflow: expected true, false or absent');
  if (raw.mochi !== undefined && raw.mochi !== true) throw invalidParams('delegation.start.mochi: expected true or absent');
  if (typeof raw.permissionMode !== 'string' || !(PERMISSION_MODES as readonly string[]).includes(raw.permissionMode)) throw invalidParams(`delegation.start.permissionMode: expected ${PERMISSION_MODES.join(', ')}`);
  if (route.strict !== undefined && route.strict !== true) throw invalidParams('delegation.start.route.strict: expected true or absent');
  if (parent.incognito !== undefined && typeof parent.incognito !== 'boolean') throw invalidParams('delegation.start.parent.incognito: expected true, false or absent');
  const context = raw.context;
  if (context !== undefined && (context === null || (typeof context !== 'string' && typeof context !== 'object') || Array.isArray(context))) throw invalidParams('delegation.start.context: expected a preset or a context request');
  return {
    parent: {
      threadId: text(parent.threadId, 'delegation.start.parent.threadId', 128),
      title: text(parent.title, 'delegation.start.parent.title', 200),
      projectId: typeof parent.projectId === 'string' ? parent.projectId.slice(0, 128) : '',
      project: typeof parent.project === 'string' ? parent.project.slice(0, 200) : '',
      ...(typeof parent.incognito === 'boolean' ? { incognito: parent.incognito } : {}),
    },
    requestId: text(raw.requestId, 'delegation.start.requestId', 128),
    fingerprint: text(raw.fingerprint, 'delegation.start.fingerprint', 128),
    task: text(raw.task, 'delegation.start.task', 12_000),
    title: text(raw.title, 'delegation.start.title', 120),
    worktree: raw.worktree,
    ...(raw.workflow === undefined ? {} : { workflow: raw.workflow }),
    ...(raw.mochi === true ? { mochi: true as const } : {}),
    ...(raw.project === undefined ? {} : { project: text(raw.project, 'delegation.start.project', 4096) }),
    ...(context === undefined ? {} : { context: context as ContextRequest | ContextPreset }),
    route: {
      providerId: text(route.providerId, 'delegation.start.route.providerId', 128),
      model: optional(route.model, 'model', 256),
      effort: optional(route.effort, 'effort', 64),
      speed: optional(route.speed, 'speed', 64),
      ...(route.strict === true ? { strict: true as const } : {}),
    },
    permissionMode: raw.permissionMode as PermissionMode,
  };
}
