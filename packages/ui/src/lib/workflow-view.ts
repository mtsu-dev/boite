/**
 * What the workflow surface and the chat card read off a run: its phases,
 * its edges, each step's route and progress. Pure, so the layout rules are
 * tested without a DOM.
 */
import { loopBody, workflowLevels, type DelegationProfile, type Usage, type WorkflowCondition, type WorkflowInstance, type WorkflowNode, type WorkflowRun, type WorkflowStepPlan, type WorkflowStepStatus } from '@boite/contracts';
import { formatTokens } from './format';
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

/** When the step started and ended, across its executions. */
export function nodeTiming(node: WorkflowNode): { startedAt: number | null; finishedAt: number | null; active: boolean } {
  const starts = node.instances.map(inst => inst.startedAt).filter((at): at is number => at !== null);
  const active = node.instances.some(inst => inst.status === 'running');
  const startedAt = starts.length ? Math.min(...starts) : node.startedAt;
  const ends = node.instances.map(inst => inst.finishedAt).filter((at): at is number => at !== null);
  const finishedAt = active ? null : ends.length ? Math.max(...ends) : node.finishedAt;
  return { startedAt, finishedAt, active };
}

export function isLive(run: WorkflowRun): boolean {
  return run.status === 'running' || run.status === 'paused';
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

/** The reasons the core writes into a run's or a step's error (workflows.ts, workflows/notices.ts), with the words people read for each. */
const REASONS: Record<string, keyof typeof strings.workflow.errors> = {
  'Stopped': 'stopped',
  'Stopped with its thread': 'stoppedWithThread',
  'The thread was archived.': 'archived',
  'Conversation deleted': 'deleted',
  'Not started: another step of the run failed': 'notStarted',
};
const NO_JSON = 'the answer has no ```json block';

function reason(error: string): string {
  const known = REASONS[error];
  if (known) return strings.workflow.errors[known];
  // A step that ended without an error of its own names the run's failure by its status.
  if (Object.hasOwn(strings.workflow.stepStatus, error)) return strings.workflow.stepStatus[error as WorkflowStepStatus];
  if (error.startsWith('output retry: ')) return fill(strings.workflow.errors.outputRetry, { detail: error.slice('output retry: '.length) });
  if (error.startsWith('output: ')) {
    const detail = error.slice('output: '.length);
    return detail === NO_JSON ? strings.workflow.errors.noJson : fill(strings.workflow.errors.output, { detail });
  }
  return error;
}

/**
 * A run's or a step's error as the panel shows it: the core's own reasons in the app's language, a run's leading step
 * named by its title. The core keeps its English text, which agents read; an error from a provider stays as it came.
 */
export function workflowError(error: string, run?: Pick<WorkflowRun, 'nodes'>): string {
  const step = run?.nodes.find(node => error.startsWith(`${node.title}: `));
  if (!step) return reason(error);
  return fill(strings.workflow.stepFailed, { step: step.title, error: reason(error.slice(step.title.length + 2)) });
}
