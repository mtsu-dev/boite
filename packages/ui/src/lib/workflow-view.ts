/**
 * What the workflow surface and the chat card read off a run: its phases,
 * its edges, each step's route and progress. Pure, so the layout rules are
 * tested without a DOM.
 */
import { SKIPPED_ON_REQUEST, loopBody, needsUser, subagentWorking, threadActive, unchangeable, workflowHeld, workflowLevels, type DelegationProfile, type Usage, type WorkflowCondition, type WorkflowInstance, type WorkflowNode, type WorkflowRun, type WorkflowStepPlan, type WorkflowStepStatus } from '@boite/contracts';
import { effortName, formatTokens } from './format';
import { keptText } from './kept-words';
import type { Store } from './store.svelte';
import { fill, strings } from './strings';
import { totalTokens } from './usage';

/** Under this width per step a phase no longer fits in a row, and the graph reads as a plain list. */
export const STEP_MIN = 150;
/** The room between two steps of one phase. */
export const STEP_GAP = 12;

/** One phase per dependency level, in plan order inside a phase. */
export function phasesOf(run: WorkflowRun): WorkflowNode[][] {
  const byId = new Map(run.nodes.map(node => [node.id, node]));
  return workflowLevels(run.nodes).map(ids => ids.map(id => byId.get(id)!));
}

/**
 * The arrows of the graph, from a dependency to the step that waits for it.
 * A dependency another one already implies draws no arrow: `report` after
 * `fix` after `review` shows two arrows, not a third jumping over `fix`.
 * The step's detail still lists every dependency.
 */
export function edgesOf(run: WorkflowRun): { from: string; to: string }[] {
  const byId = new Map(run.nodes.map(node => [node.id, node]));
  const reach = new Map<string, Set<string>>();
  const upstream = (id: string): Set<string> => {
    const known = reach.get(id);
    if (known) return known;
    const found = new Set<string>();
    reach.set(id, found);
    for (const dep of byId.get(id)?.after ?? []) {
      if (!byId.has(dep)) continue;
      found.add(dep);
      for (const further of upstream(dep)) found.add(further);
    }
    return found;
  };
  return run.nodes.flatMap(node => {
    const deps = node.after.filter(dep => byId.has(dep));
    return deps.filter(dep => !deps.some(other => other !== dep && upstream(other).has(dep))).map(dep => ({ from: dep, to: node.id }));
  });
}

/**
 * A `repeat` loop as the graph draws it: an arc from the step that closes it
 * back up to the step it starts from, around every step it runs again.
 */
export type WorkflowLoop = {
  from: string;
  to: string;
  body: string[];
  round: number;
  max: number;
  until: WorkflowCondition;
  /** live while one of its steps runs, failed once its closing step failed, over once it held. */
  state: 'idle' | 'live' | 'over' | 'failed';
};

export function loopsOf(run: WorkflowRun): WorkflowLoop[] {
  const byId = new Map(run.nodes.map(node => [node.id, node]));
  return run.plan.steps.flatMap(step => {
    const closing = byId.get(step.id);
    if (!step.repeat || !closing) return [];
    const body = [...loopBody(run.nodes, step.repeat.from, step.id)];
    const state = body.some(id => byId.get(id)?.status === 'running') ? 'live' : closing.status === 'failed' || closing.status === 'stopped' ? 'failed' : closing.status === 'done' ? 'over' : 'idle';
    return [{ from: step.repeat.from, to: step.id, body, round: closing.round ?? 1, max: step.repeat.max, until: step.repeat.until, state }];
  });
}

/** `2/3` while the loop has rounds left, the bare round once a retry went past its last. */
export function roundLabel(loop: Pick<WorkflowLoop, 'round' | 'max'>): string {
  return loop.round > loop.max ? String(loop.round) : `${loop.round}/${loop.max}`;
}

/** Whether a phase of `steps` steps fits side by side in `width` pixels. */
export function fitsPhase(width: number, steps: number): boolean {
  return steps <= 1 || width >= steps * STEP_MIN + (steps - 1) * STEP_GAP;
}

export function ended(status: WorkflowStepStatus): boolean {
  return status === 'done' || status === 'skipped';
}

/** Steps that ended, of all steps: a fan-out counts once. */
export function runProgress(run: WorkflowRun): { done: number; total: number } {
  return { done: run.nodes.filter(node => ended(node.status)).length, total: run.nodes.length };
}

/**
 * The steps of a run at work, as the line above the message box lists them. A step is a subagent with a conversation of
 * its own, so its row says whether it works, by the rule of the list's badge (`workingChildren`); one with no row here
 * (another machine's) is told by its own status.
 */
export function workflowSteps(store: Pick<Store, 'rowOf' | 'modelOf'>, run: WorkflowRun) {
  return run.nodes.flatMap(node => node.instances.flatMap(instance => {
    if (!instance.threadId) return [];
    const row = store.rowOf(instance.threadId);
    if (row ? !subagentWorking(row) : instance.status !== 'running') return [];
    const providerId = instance.providerId ?? row?.providerId;
    if (!providerId) return [];
    const model = store.modelOf({ providerId, accountId: instance.accountId ?? row?.accountId ?? '', model: instance.model, effort: instance.effort ?? null, permissionMode: 'default' });
    const effort = instance.effort ?? model?.effort?.default;
    return [{
      id: instance.threadId, name: instance.label ? `${node.title} · ${instance.label}` : node.title, provider: providerId as string,
      model: model?.name ?? instance.model, effort: effort ? effortName(model, effort) : null,
      asking: !!row && needsUser(row), since: instance.startedAt ?? run.createdAt,
      state: row && !threadActive(row.status) ? strings.delegation.waitingStatus : undefined
    }];
  }));
}

/** `2 of 4 done`, one rule wherever a run's progress shows: the singular for 0 or 1 done, as French agrees with the count done. */
export function stepsLabel(progress: { done: number; total: number }): string {
  return fill(progress.done <= 1 ? strings.workflow.stepsOne : strings.workflow.steps, { done: String(progress.done), total: String(progress.total) });
}

/**
 * A run's elapsed time as `Elapsed` reads it: the union of its executions' intervals, so a pause, a restart or the
 * wait before a retry does not count. The start it gives is shifted by the time no step worked; null before any
 * execution started. While one runs the union grows with the clock, so the shifted start stays put between renders.
 */
export function runTiming(run: WorkflowRun, now = Date.now()): { startedAt: number | null; finishedAt: number | null; active: boolean } {
  return workedTiming(run.nodes.flatMap(node => [...node.instances, ...(node.previous ?? [])]), now);
}

/** The time `executions` worked, their attempts replaced by a retry included, as their tokens count them. */
export function workedTiming(executions: readonly WorkflowInstance[], now = Date.now()): { startedAt: number | null; finishedAt: number | null; active: boolean } {
  const spans = executions.flatMap(inst => [
    ...(inst.previousAttempts ?? []).flatMap(attempt => attempt.startedAt == null ? [] : [[attempt.startedAt, attempt.finishedAt ?? attempt.startedAt] as const]),
    ...(inst.startedAt === null ? [] : [[inst.startedAt, inst.finishedAt ?? (inst.status === 'running' ? Math.max(now, inst.startedAt) : inst.startedAt)] as const]),
  ]).sort((a, b) => a[0] - b[0]);
  if (!spans.length) return { startedAt: null, finishedAt: null, active: false };
  let worked = 0;
  let [start, end] = spans[0]!;
  for (const [from, to] of spans.slice(1)) {
    if (from > end) { worked += end - start; start = from; end = to; } else end = Math.max(end, to);
  }
  worked += end - start;
  const active = executions.some(inst => inst.status === 'running' && inst.startedAt !== null && inst.finishedAt === null);
  return active ? { startedAt: now - worked, finishedAt: null, active } : { startedAt: spans[0]![0], finishedAt: spans[0]![0] + worked, active };
}

/** Executions of one step, for its count and its segmented bar. */
export function nodeProgress(node: WorkflowNode): { done: number; total: number; running: number; failed: number } {
  const count = (status: WorkflowStepStatus) => node.instances.filter(inst => inst.status === status).length;
  return { done: count('done'), total: node.instances.length, running: count('running'), failed: count('failed') + count('stopped') };
}

/** The route a step runs on: its first execution's once started, its profile's before. Null before a step without profile starts: it takes the conversation's model. */
export function routeOf(node: WorkflowNode, profiles: DelegationProfile[], step?: WorkflowStepPlan, instance?: WorkflowInstance) {
  const started = instance ?? node.instances.find(inst => inst.providerId !== null);
  const profile = profiles.find(entry => entry.id === node.profileId);
  if (started?.providerId) return {
    providerId: started.providerId,
    accountId: started.accountId ?? (!started.machine && !started.compute && profile?.providerId === started.providerId ? profile.accountId : undefined),
    model: started.model,
    effort: started.effort === undefined ? step?.effort ?? profile?.effort ?? null : started.effort,
  };
  return profile && !step?.machine && !step?.compute && !step?.model ? { ...profile, effort: step?.effort ?? profile.effort } : null;
}

export function executionTokenLabel(tokens: number | null, partial = false): string {
  return tokens === null ? strings.workflow.tokensUnknown : fill(partial ? strings.workflow.tokensPartial : strings.workflow.tokens, { tokens: formatTokens(tokens) });
}

export function workflowTokenLabel(instances: readonly WorkflowInstance[], aggregate?: Usage, coverage: { measured?: boolean; partial?: boolean } = {}): string {
  const started = instances.filter(inst => inst.startedAt !== null || inst.usage != null);
  const known = started.filter(inst => inst.usage != null);
  const tokens = aggregate ? totalTokens(aggregate) : known.reduce((sum, inst) => sum + totalTokens(inst.usage!), 0);
  return executionTokenLabel(known.length || tokens || coverage.measured ? tokens : null,
    coverage.partial || known.length < started.length || (!known.length && tokens > 0 && !coverage.measured));
}

export function stepTitle(node: WorkflowNode): string {
  if (node.title !== node.id) return node.title;
  const words = node.id.replace(/[-_]+/g, ' ').trim();
  return words ? words[0]!.toUpperCase() + words.slice(1) : node.id;
}

/** The time the step worked, across its executions, their retries and its earlier rounds: none started yet, it has no time of its own. */
export function nodeTiming(node: WorkflowNode, now = Date.now()): { startedAt: number | null; finishedAt: number | null; active: boolean } {
  if (!node.instances.length && !node.previous?.length) return { startedAt: node.startedAt, finishedAt: node.finishedAt, active: false };
  return workedTiming([...node.instances, ...(node.previous ?? [])], now);
}

export function isLive(run: WorkflowRun): boolean {
  return run.status === 'running' || run.status === 'paused';
}

/** The checkpoints that hold a live run: Continue lets the steps after them start. */
export function heldSteps(run: WorkflowRun): WorkflowNode[] {
  return isLive(run) ? run.nodes.filter(node => workflowHeld(run, node)) : [];
}

/** A step Skip may end: it has not started, sits outside any loop, and its run still goes. */
export function skippable(run: WorkflowRun, node: WorkflowNode): boolean {
  return run.nodes.includes(node) && unchangeable(run, node.id) === null;
}

/** Anything a retry could start again. */
export function retryable(run: WorkflowRun): boolean {
  return run.status !== 'done' && run.nodes.some(node => node.status === 'failed' || node.status === 'stopped' || node.instances.some(inst => inst.status === 'failed' || inst.status === 'stopped'));
}

/** A step's output as the detail pane prints it: JSON indented, a string as itself. */
export function shown(value: unknown): string {
  if (value === null || value === undefined) return '';
  return typeof value === 'string' ? value : JSON.stringify(value, null, 2);
}

/**
 * The divider a workflow's wake carries, in the app's language: the core writes it in English
 * (workflows.ts, `display` of a run's summary and of a step's output correction). Null for any other.
 */
export function workflowDisplay(text: string): string | null {
  if (text === 'Workflow output did not match') return strings.workflow.outputMismatch;
  const held = /^Workflow "([\s\S]*)" waits after ([\s\S]*)$/.exec(text);
  if (held) return fill(strings.workflow.checkpointReached, { name: held[1]!, steps: held[2]! });
  const ended = /^Workflow "([\s\S]*)" (finished|failed)$/.exec(text);
  return ended ? fill(ended[2] === 'finished' ? strings.workflow.delivered.done : strings.workflow.delivered.failed, { name: ended[1]! }) : null;
}

/** The reasons the core writes into a run's or a step's error (workflows.ts, workflows/notices.ts), with the words people read for each. */
const REASONS: Record<string, keyof typeof strings.workflow.errors> = {
  'Stopped': 'stopped',
  'Stopped with its thread': 'stoppedWithThread',
  'The thread was archived.': 'archived',
  'Conversation deleted': 'deleted',
  'Not started: another step of the run failed': 'notStarted',
  [SKIPPED_ON_REQUEST]: 'skippedOnRequest',
};
const NO_JSON = 'the answer has no ```json block';
const SPENT = / still did not hold after (\d+) rounds of the loop from /;
const LIMIT = /^(\d+) executions? would pass this run's limit of (\d+) \((\d+) used\); raise limits\.maxSteps up to (\d+)( or narrow the list)?$/;

type ErrorRun = Pick<WorkflowRun, 'nodes'> & Partial<Pick<WorkflowRun, 'plan'>>;

/** A condition in the app's language, such as `review.verdict = "APPROVE"`: the path stays as the plan wrote it. */
export function conditionLabel(condition: WorkflowCondition): string {
  const words = strings.workflow.conditions;
  const path = condition.path;
  if (condition.notEmpty) return fill(words.notEmpty, { path });
  if (condition.empty) return fill(words.empty, { path });
  if ('in' in condition) return fill(words.in, { path, values: (condition.in ?? []).map(value => JSON.stringify(value)).join(', ') });
  return 'notEquals' in condition ? fill(words.notEquals, { path, value: JSON.stringify(condition.notEquals) }) : fill(words.equals, { path, value: JSON.stringify(condition.equals) });
}

function reason(error: string, run?: ErrorRun, node?: WorkflowNode): string {
  const errors = strings.workflow.errors;
  const known = REASONS[error];
  if (known) return errors[known];
  // A step that ended without an error of its own names the run's failure by its status.
  if (Object.hasOwn(strings.workflow.stepStatus, error)) return strings.workflow.stepStatus[error as WorkflowStepStatus];
  const step = node && run?.plan?.steps.find(entry => entry.id === node.id);
  if (error.startsWith('output retry: ')) return fill(errors.outputRetry, { detail: error.slice('output retry: '.length) });
  if (error.startsWith('output: ')) {
    const detail = error.slice('output: '.length);
    if (detail !== NO_JSON) return fill(errors.output, { detail });
    const fields = step?.output && typeof step.output === 'object' && !Array.isArray(step.output) ? Object.keys(step.output) : [];
    return fields.length ? fill(errors.noJsonFields, { fields: fields.join(', ') }) : errors.noJson;
  }
  const spent = SPENT.exec(error);
  if (spent && node?.exhausted && step?.repeat) {
    const from = run!.nodes.find(entry => entry.id === step.repeat!.from);
    return fill(errors.loopSpent, { condition: conditionLabel(step.repeat.until), rounds: spent[1]!, from: from ? stepTitle(from) : step.repeat.from });
  }
  const limit = LIMIT.exec(error);
  if (limit) return fill(limit[1] === '1' ? errors.limitOne : errors.limit, { count: limit[1]!, max: limit[2]!, used: limit[3]!, cap: limit[4]!, list: limit[5] ? errors.limitList : '' });
  return keptText(error);
}

/**
 * A run's or a step's error as the panel shows it: the core's own reasons in the app's language, a run's leading step
 * named by its title. The core keeps its English text, which agents read; an error from a provider stays as it came.
 * The run's plan and the step let a reason name what the step expected: its output fields, its loop's condition.
 */
export function workflowError(error: string, run?: ErrorRun, node?: WorkflowNode): string {
  if (node) return reason(error, run, node);
  const step = run?.nodes.find(entry => error.startsWith(`${entry.title}: `));
  if (!step) return reason(error, run);
  return fill(strings.workflow.stepFailed, { step: step.title, error: reason(error.slice(step.title.length + 2), run, step) });
}
