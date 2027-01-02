/** A thread's goal, loop and task list, and the timer that runs them. */
import { errorText } from '../errors';
import { agentTaskLimitProblem, applyAgentTaskChange, attachmentError, RpcErrorCode, threadActive, type AgentTask, type Thread, type ThreadActivity, type Turn } from '@boite/contracts';
import { RpcFailure } from '../client';
import { refusal } from './shared';
import type { FakeContext, FakeMethods } from './context';
import { threadModel } from './provider-catalog';

export function pauseActivity(ctx: FakeContext, thread: Thread): void {
  const timer = ctx.activityTimers.get(thread.id);
  if (timer) clearTimeout(timer);
  ctx.activityTimers.delete(thread.id);
  if (!thread.activity) return;
  for (const kind of ['goal', 'loop'] as const) {
    const item = thread.activity[kind];
    if (item?.status === 'active') item.status = 'paused';
  }
  if (thread.activity.loop) thread.activity.loop.nextRunAt = null;
  ctx.publishActivity(thread);
}

function scheduleActivity(ctx: FakeContext, threadId: string, delay = 0): void {
  const old = ctx.activityTimers.get(threadId);
  if (old) clearTimeout(old);
  ctx.activityTimers.delete(threadId);
  const thread = ctx.threads.get(threadId);
  const activity = thread?.activity;
  if (!thread || thread.archived || !activity || (activity.goal?.status !== 'active' && activity.loop?.status !== 'active')) return;
  ctx.activityTimers.set(threadId, setTimeout(() => {
    ctx.activityTimers.delete(threadId);
    if (ctx.inFlight.has(threadId) || threadActive(thread.status)) return;
    const kind = activity.loop?.status === 'active' && (activity.loop.nextRunAt ?? 0) <= Date.now() ? 'loop' : activity.goal?.status === 'active' ? 'goal' : null;
    if (!kind) {
      if (activity.loop?.status === 'active') scheduleActivity(ctx, threadId, Math.max(0, (activity.loop.nextRunAt ?? Date.now()) - Date.now()));
      return;
    }
    try {
      const key = `${threadId}:${kind}`;
      const turn = ctx.startTurn(threadId, kind === 'goal' ? activity.goal!.objective : activity.loop!.prompt, ctx.activityAttachments.get(key) ?? [], undefined, kind);
      ctx.activityAttachments.delete(key);
      ctx.activityTurns.set(turn.id, { kind, generation: ctx.activityGenerations.get(`${threadId}:${kind}`) ?? 0 });
      activity[kind]!.iterations++;
      if (kind === 'loop') {
        activity.loop!.nextRunAt = null;
        activity.loop!.history = [...(activity.loop!.history ?? []), { iteration: activity.loop!.iterations, turnId: turn.id, status: 'running' as const, summary: '', startedAt: Date.now(), finishedAt: null }].slice(-50);
      }
      ctx.publishActivity(thread);
    } catch (error) {
      pauseActivity(ctx, thread);
      activity[kind]!.error = errorText(error);
      ctx.publishActivity(thread);
    }
  }, delay));
}

/** What a finished turn does to its thread's goal and loop, before `turn.finished` goes out. */
export function finishActivityTurn(ctx: FakeContext, turn: Turn): void {
  const owned = ctx.activityTurns.get(turn.id);
  ctx.activityTurns.delete(turn.id);
  const thread = ctx.threads.get(turn.threadId);
  const current = owned && owned.generation === (ctx.activityGenerations.get(`${turn.threadId}:${owned.kind}`) ?? 0);
  if (thread?.activity) {
    if (owned?.kind === 'loop' && current && thread.activity.loop) {
      const loop = thread.activity.loop;
      const run = loop.history?.find(run => run.turnId === turn.id);
      if (run) {
        run.status = turn.status === 'done' ? 'done' : turn.status === 'stopped' ? 'stopped' : 'error';
        run.finishedAt = turn.finishedAt ?? Date.now();
        run.summary = thread.messages.filter(message => message.turnId === turn.id && message.role === 'assistant').flatMap(message => message.parts.filter(part => part.type === 'text').map(part => part.text)).join('\n').slice(0, 4000);
      }
      if (turn.status === 'done' && loop.maxIterations && loop.iterations >= loop.maxIterations) { loop.status = 'complete'; loop.nextRunAt = null; }
      else if (loop.status === 'active') loop.nextRunAt = Date.now() + loop.intervalMs;
      ctx.publishActivity(thread);
    }
    if (turn.status !== 'done' && (!owned || current)) pauseActivity(ctx, thread);
    else {
      // The in-memory agent completes its fake goal after one echo turn. An
      // objective that asks a question stands for an agent that cannot answer
      // it alone: the goal stops on a blocker, as a real one ending its answer
      // on the marker would.
      const goal = thread.activity.goal;
      if (owned?.kind === 'goal' && current && goal?.status === 'active') {
        if (goal.objective.trim().endsWith('?')) { goal.status = 'paused'; goal.blocked = true; goal.error = 'The agent reported a blocker. Reply to resume.'; }
        else goal.status = 'complete';
        ctx.publishActivity(thread);
      }
      scheduleActivity(ctx, thread.id, 250);
    }
  }
}

type ActivitySet = Parameters<FakeMethods['threads.activity.set']>[0];
type ActivityControl = Parameters<FakeMethods['threads.activity.control']>[0];
type GoalInput = Exclude<ActivitySet['goal'], undefined>;
type LoopInput = Exclude<ActivitySet['loop'], undefined>;

function activityAttachments(ctx: FakeContext, thread: Thread, params: ActivitySet) {
  const attachments = params.attachments ?? [];
  if (!Array.isArray(attachments)) throw refusal('attachments must be an array');
  if (attachments.length) {
    const provider = ctx.providers.find(provider => provider.id === thread.providerId);
    if (!provider) throw ctx.notFound('provider', thread.providerId);
    const error = attachmentError(attachments, provider, threadModel(ctx, thread));
    if (error) throw new RpcFailure({ code: RpcErrorCode.Refused, ...error });
  }
  if (attachments.length && Number(!!params.goal) + Number(!!params.loop) !== 1) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'attachments require exactly one new goal or loop' });
  return attachments;
}

function validateGoal(goal: GoalInput): RpcFailure | null {
  if (goal && (goal as { review?: unknown }).review === true) return refusal('reviewed goals were removed; start a plain /goal instead', { field: 'goal.review', expected: 'absent or false' });
  if (goal !== null && !goal.objective?.trim()) return new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'goal.objective must be non-empty text' });
  return null;
}

function setGoal(activity: ThreadActivity, goal: GoalInput): void {
  const error = validateGoal(goal);
  if (error) throw error;
  activity.goal = goal === null ? null : { objective: goal.objective.trim(), status: 'active', iterations: 0, error: null };
}

function validateLoop(loop: LoopInput): RpcFailure | null {
  if (loop !== null && (!loop.prompt?.trim() || !Number.isInteger(loop.intervalMs) || (loop.intervalMs < 1000 && !(loop.intervalMs === 0 && loop.maxIterations)) || loop.intervalMs > 86400000 || (loop.maxIterations != null && (!Number.isInteger(loop.maxIterations) || loop.maxIterations < 1 || loop.maxIterations > 1000)))) return new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'loop requires text and an interval from 1000 to 86400000 ms, or 0 with 1 to 1000 iterations' });
  return null;
}

function setLoop(activity: ThreadActivity, loop: LoopInput): void {
  const error = validateLoop(loop);
  if (error) throw error;
  activity.loop = loop === null ? null : { prompt: loop.prompt.trim(), intervalMs: loop.intervalMs, maxIterations: loop.maxIterations ?? null, status: 'active', iterations: 0, nextRunAt: Date.now(), error: null, history: [] };
}

function updateActivityAttachments(ctx: FakeContext, thread: Thread, params: ActivitySet, attachments: NonNullable<ActivitySet['attachments']>): void {
  for (const kind of ['goal', 'loop'] as const) if (params[kind] !== undefined) {
    const key = `${thread.id}:${kind}`;
    ctx.activityGenerations.set(key, (ctx.activityGenerations.get(key) ?? 0) + 1);
    if (params[kind] && attachments.length) ctx.activityAttachments.set(key, JSON.parse(JSON.stringify(attachments)));
    else ctx.activityAttachments.delete(key);
  }
}

function validateControl(thread: Thread, params: ActivityControl): ThreadActivity {
  const activity = thread.activity;
  if (params.action === 'resume' && thread.archived) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'cannot resume activity on an archived thread' });
  const item = activity?.[params.kind];
  if (!activity || !item) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `this thread has no ${params.kind}` });
  if (params.action === 'complete' && params.kind !== 'goal') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'only a goal can be completed' });
  if (params.action === 'resume' && params.kind === 'goal' && activity.goal?.retired) throw refusal('Reviewed goals were removed. Remove this goal or start a new /goal.', { reason: 'retired' });
  if (params.action === 'resume' && params.kind === 'loop' && activity.loop?.maxIterations && activity.loop.iterations >= activity.loop.maxIterations) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'this loop has finished all its iterations' });
  return activity;
}

function setActivityStatus(activity: ThreadActivity, kind: ActivityControl['kind'], status: 'active' | 'paused'): void {
  const item = activity[kind]!;
  item.status = status;
  item.error = null;
  if (kind === 'goal' && activity.goal) {
    activity.goal.dismissed = false;
    delete activity.goal.blocked;
  }
}

function completeGoal(activity: ThreadActivity, kind: ActivityControl['kind']): void {
  if (!activity.goal) { setActivityStatus(activity, kind, 'paused'); return; }
  activity.goal.status = 'complete';
  delete activity.goal.blocked;
}

const CONTROL_ACTIONS = new Map<ActivityControl['action'], (activity: ThreadActivity, kind: ActivityControl['kind']) => void>([
  ['remove', (activity, kind) => { activity[kind] = null; }],
  ['complete', completeGoal],
  ['resume', (activity, kind) => setActivityStatus(activity, kind, 'active')],
  ['pause', (activity, kind) => setActivityStatus(activity, kind, 'paused')],
]);

function applyControl(activity: ThreadActivity, params: ActivityControl): void {
  const apply = CONTROL_ACTIONS.get(params.action) ?? CONTROL_ACTIONS.get('pause')!;
  apply(activity, params.kind);
}

function updateLoopClock(activity: ThreadActivity, params: ActivityControl): void {
  if (activity.loop && activity.loop.status !== 'active') activity.loop.nextRunAt = null;
  if (params.kind === 'loop' && params.action === 'resume' && activity.loop) activity.loop.nextRunAt = Date.now();
}

/** `LONG` in `crates/core/src/tasks.rs`. */
const MAX_TASK_LENGTH = 2000;

export function activityMethods(ctx: FakeContext) {
  function setTasks(thread: Thread, tasks: AgentTask[]): ThreadActivity {
    const problem = agentTaskLimitProblem(tasks.length);
    if (problem) throw refusal(problem, { count: tasks.length });
    const long = tasks.find(task => [...task.text].length > MAX_TASK_LENGTH);
    if (long) throw refusal(`a task is at most ${MAX_TASK_LENGTH} characters, task ${long.id} has ${[...long.text].length}`, { id: long.id });
    const activity: ThreadActivity = structuredClone(thread.activity ?? { goal: null, loop: null, tasks: [] });
    activity.tasks = tasks.map(({ id, text, status }) => ({ id, text, status }));
    // A fresh list is something new to look at, so a dismissal does not hold.
    activity.tasksDismissed = false;
    thread.activity = activity;
    ctx.publishActivity(thread);
    return structuredClone(activity);
  }
  return {
    'threads.activity.set': async (params) => {
      const thread = ctx.thread(params.threadId);
      if (thread.archived) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'activity requires an unarchived thread' });
      const attachments = activityAttachments(ctx, thread, params);
      const activity = structuredClone(thread.activity ?? { goal: null, loop: null, tasks: [] });
      if (params.goal !== undefined) setGoal(activity, params.goal);
      if (params.loop !== undefined) setLoop(activity, params.loop);
      updateActivityAttachments(ctx, thread, params, attachments);
      thread.activity = activity;
      ctx.publishActivity(thread);
      scheduleActivity(ctx, thread.id);
      return structuredClone(activity);
    },
    'threads.activity.control': async (params) => {
      const thread = ctx.thread(params.threadId);
      const activity = validateControl(thread, params);
      applyControl(activity, params);
      if (params.action === 'remove' || params.action === 'complete') {
        const key = `${thread.id}:${params.kind}`;
        const generation = ctx.activityGenerations.get(key) ?? 0;
        // As the core: removed, it stops the turn it started that still runs.
        const turn = thread.turns.find(turn => turn.status === 'running');
        const own = turn && ctx.activityTurns.get(turn.id);
        const running = ctx.inFlight.get(thread.id);
        if (params.action === 'remove' && running && own?.kind === params.kind && own.generation === generation) running.cancelled = true;
        ctx.activityGenerations.set(key, generation + 1);
        ctx.activityAttachments.delete(key);
      }
      updateLoopClock(activity, params);
      ctx.publishActivity(thread);
      scheduleActivity(ctx, thread.id);
      return structuredClone(activity);
    },
    'threads.tasks.set': async ({ threadId, tasks }) => setTasks(ctx.thread(threadId), tasks),
    'threads.tasks.change': async (params) => {
      const thread = ctx.thread(params.threadId);
      const change = params.action === 'add' ? { ...params, text: params.text.trim() } : params;
      const count = change.action === 'add' ? [...change.text].length : 0;
      if (count > MAX_TASK_LENGTH) {
        throw refusal(`A task is at most ${MAX_TASK_LENGTH} characters, this one is ${count}.`, { says: 'task-long', max: MAX_TASK_LENGTH, count });
      }
      let tasks: AgentTask[];
      try {
        tasks = applyAgentTaskChange(thread.activity?.tasks ?? [], change);
      } catch (error) {
        throw refusal(errorText(error));
      }
      return setTasks(thread, tasks);
    },
    'threads.tasks.get': async (params) => {
      return structuredClone(ctx.thread(params.threadId).activity?.tasks ?? []);
    },
  } satisfies Partial<FakeMethods>;
}
