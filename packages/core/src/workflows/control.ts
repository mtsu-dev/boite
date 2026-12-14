import { continueWorkflow, deviceBound, retryWorkflowSteps, skipWorkflowStep } from '@boite/contracts';
import type { Principal, RpcParams, WorkflowRun } from '@boite/contracts';
import type { Core } from '../core.ts';
import { invalidParams, refused } from '../errors.ts';
import { mayResume, resumeTeam, running } from './resume.ts';
import { planError } from './validation.ts';

/**
 * The run as `workflows.control` leaves it for every action but `stop`, which
 * ends steps and stays with the engine: checked for who asks, not saved yet.
 */
export function controlled(core: Core, run: WorkflowRun, params: RpcParams<'workflows.control'>, principal: Principal, now: number): WorkflowRun {
  switch (params.action) {
    case 'pause':
      if (run.status !== 'running') throw refused(`the run is ${run.status}, not running`);
      return { ...run, status: 'paused', error: null, pausedBy: principal === 'agent' ? 'agent' : 'owner', pausedAt: now };
    case 'resume':
      if (run.status !== 'paused') throw refused(`the run is ${run.status}, not paused`);
      mayResume(core, run, principal);
      resumeTeam(core, run.rootThreadId, principal);
      return running(run);
    case 'retry': {
      if (deviceBound(principal)) throw refused('retrying a workflow step is an owner action');
      if (run.status === 'done') throw refused('the run finished; start it again instead');
      // A retry leaves the run running: on a paused run that is a resume.
      if (run.status === 'paused') mayResume(core, run, principal);
      if (params.stepId !== undefined && !run.nodes.some(node => node.id === params.stepId)) throw invalidParams(`stepId: no step ${params.stepId} in this run`);
      if (!retryWorkflowSteps(run, params.stepId)) throw refused('there is no failed or stopped execution to retry');
      resumeTeam(core, run.rootThreadId, principal);
      return { ...running(run), finishedAt: null, delivered: false, updatedAt: now };
    }
    case 'continue': {
      // As a retry: the steps it lets start spend budget.
      if (deviceBound(principal)) throw refused('continuing a workflow past a checkpoint is an owner action');
      const continued = planError(() => continueWorkflow(run, params.stepId));
      if (typeof continued === 'string') throw refused(continued);
      return run;
    }
    case 'skip': {
      // Only takes work away, as a stop does: a phone may.
      if (params.stepId === undefined) throw invalidParams('stepId: name the step to skip');
      const refusal = planError(() => skipWorkflowStep(run, params.stepId!, now));
      if (refusal) throw refused(refusal);
      return run;
    }
    default:
      throw invalidParams('action: expected pause, resume, stop, retry, continue or skip');
  }
}
