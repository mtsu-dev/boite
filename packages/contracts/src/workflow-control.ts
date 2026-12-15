/**
 * What the core and the in-memory client share to change a run on its way: a
 * checkpoint holds the steps after it until the run's conversation continues
 * it, and a step that has not started may still change or be skipped. Pure,
 * so both engines hold, refuse and apply the same way.
 */
import { deviceBound } from './access';
import type { Principal } from './agent-door';
import type { WorkflowNode, WorkflowRun, WorkflowStepPlan } from './workflows';
import { WorkflowPlanError, checkSteps, loopBody, type CheckedStep } from './workflow-plan';
import { loopOf } from './workflow-loop';

/** The error a step skipped by `workflows.control` `skip` keeps, which the panel says in the app's language. */
export const SKIPPED_ON_REQUEST = 'Skipped on request';

const planStep = (run: WorkflowRun, id: string): WorkflowStepPlan | undefined => run.plan.steps.find(step => step.id === id);
const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);

/** A checkpoint that ended done and was not continued: the steps after it and the run's end wait. */
export function workflowHeld(run: WorkflowRun, node: WorkflowNode): boolean {
  return node.status === 'done' && node.continued !== true && planStep(run, node.id)?.checkpoint === true;
}

/**
 * Whether the steps that depend on `node` may open. A skipped step passes only
 * once its own dependencies have, so skipping cannot jump a checkpoint or a
 * step still running.
 */
export function workflowPassed(run: WorkflowRun, node: WorkflowNode): boolean {
  if (node.status === 'skipped') return node.after.every(id => { const dep = run.nodes.find(entry => entry.id === id); return !dep || workflowPassed(run, dep); });
  return node.status === 'done' && !workflowHeld(run, node);
}

/** Every step ended done or skipped and no checkpoint holds: the run is over. */
export function workflowComplete(run: WorkflowRun): boolean {
  return run.nodes.every(node => workflowPassed(run, node));
}

/** The steps that have not started and wait on one of `held`, directly or not. */
export function waitingBehind(run: WorkflowRun, held: Iterable<string>): string[] {
  const reached = new Set(held);
  for (let grew = true; grew;) {
    grew = false;
    for (const node of run.nodes) {
      if (reached.has(node.id) || !node.after.some(id => reached.has(id))) continue;
      reached.add(node.id);
      grew = true;
    }
  }
  return run.nodes.filter(node => reached.has(node.id) && node.status === 'waiting' && node.instances.length === 0).map(node => node.id);
}

/**
 * Why step `id` cannot change or be skipped now, or null when it can. A step
 * the run does not have is a bad parameter, thrown as a plan error on `field`.
 */
export function unchangeable(run: WorkflowRun, id: string, field = 'stepId'): string | null {
  const node = run.nodes.find(entry => entry.id === id);
  if (!node) throw new WorkflowPlanError(`${field}: no step ${id} in this run`);
  if (run.status !== 'running' && run.status !== 'paused') return `the run is ${run.status}; only a running or paused run changes`;
  if (node.status !== 'waiting' || node.instances.length) return `step ${id} is ${node.status === 'waiting' ? 'starting' : node.status}; only a step that has not started changes`;
  const loop = loopOf(run, id);
  if (loop) return `step ${id} runs in the loop of ${loop.step.id}; the steps of a loop stay as planned`;
  return null;
}

/**
 * Step `change.id` with the fields `change` gives, `null` removing one, checked
 * as `extend` checks a new step against the rest of the run; or why the step
 * cannot change. Nothing is applied: see `applyWorkflowEdit`.
 */
export function checkWorkflowEdit(run: WorkflowRun, change: unknown, profiles: string[]): CheckedStep | string {
  if (!isRecord(change) || typeof change.id !== 'string') throw new WorkflowPlanError('step.id: name the step to change');
  const id = change.id;
  const refusal = unchangeable(run, id, 'step.id');
  if (refusal) return refusal;
  if (change.repeat != null) throw new WorkflowPlanError('step.repeat: a loop is added with extend, with every step it runs again');
  const merged: Record<string, unknown> = { ...planStep(run, id) };
  for (const [key, value] of Object.entries(change)) {
    if (value === null) delete merged[key];
    else merged[key] = value;
  }
  const others = run.nodes.filter(node => node.id !== id).map(node => ({ id: node.id, after: node.after, repeat: planStep(run, node.id)?.repeat }));
  let step: CheckedStep;
  try {
    step = checkSteps([merged], { profiles, existing: others }, 'step')[0]!;
  } catch (error) {
    if (error instanceof WorkflowPlanError) throw new WorkflowPlanError(error.message.replaceAll('step[0]', 'step'));
    throw error;
  }
  // New dependencies could pull the step into a loop, which would then run it again.
  const graph = run.nodes.map(node => ({ id: node.id, after: node.id === id ? step.deps : node.after }));
  for (const closing of run.plan.steps) {
    if (closing.repeat && loopBody(graph, closing.repeat.from, closing.id).has(id)) throw new WorkflowPlanError(`step: ${id} would run again in the loop of ${closing.id}; the steps of a loop stay as planned`);
  }
  return step;
}

/** Puts a step `checkWorkflowEdit` accepted in place of the old one, in the plan and in the graph. */
export function applyWorkflowEdit(run: WorkflowRun, step: CheckedStep): void {
  const { deps, ...plan } = step;
  run.plan.steps = run.plan.steps.map(entry => entry.id === step.id ? plan : entry);
  const node = run.nodes.find(entry => entry.id === step.id)!;
  Object.assign(node, { title: plan.title ?? plan.id, profileId: plan.profile ?? null, after: deps, forEach: plan.forEach ?? null });
}

/** Marks a step that has not started skipped, as a false `when` does; or says why it cannot be. */
export function skipWorkflowStep(run: WorkflowRun, id: string, now: number, principal: Principal): string | null {
  const refusal = unchangeable(run, id);
  if (refusal) return refusal;
  // Skipping the checkpoint itself releases its dependents just as continuing it would.
  if (deviceBound(principal) && planStep(run, id)?.checkpoint) return 'skipping a checkpoint is an owner action';
  Object.assign(run.nodes.find(node => node.id === id)!, { status: 'skipped', error: SKIPPED_ON_REQUEST, startedAt: now, finishedAt: now });
  return null;
}

/**
 * Lets the steps after a checkpoint start: `stepId`'s, held now or still to
 * end, else every checkpoint that holds. The ids it continued, or why none.
 */
export function continueWorkflow(run: WorkflowRun, stepId?: string): string[] | string {
  if (run.status !== 'running' && run.status !== 'paused') return `the run is ${run.status}; only a running or paused run continues`;
  if (stepId === undefined) {
    const held = run.nodes.filter(node => workflowHeld(run, node));
    if (!held.length) return 'no checkpoint holds this run';
    for (const node of held) node.continued = true;
    return held.map(node => node.id);
  }
  const node = run.nodes.find(entry => entry.id === stepId);
  if (!node) throw new WorkflowPlanError(`stepId: no step ${stepId} in this run`);
  if (planStep(run, stepId)?.checkpoint !== true) return `step ${stepId} is not a checkpoint`;
  if (node.continued) return `step ${stepId} was continued already`;
  if (node.status !== 'waiting' && node.status !== 'running' && node.status !== 'done') return `step ${stepId} is ${node.status}; retry it first`;
  node.continued = true;
  return [stepId];
}
