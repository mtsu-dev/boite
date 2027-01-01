import type { DelegationWorktree, PauseOrigin, ProjectId, ProviderId, ThreadId, Timestamp, Usage } from './index';
import type { ContextPreset, ContextRequest, ThreadContextMode } from './context-mode';
import type { SharedComputeResult, SharedProjectRef, SharedThreadRef } from './shared-projects';

/**
 * The shape a step promises for its structured output: a type name, a list of
 * one shape, or an object of shapes. Extra object keys are accepted, missing
 * ones are refused, so a model that says more than asked still passes.
 */
export type WorkflowShape = 'string' | 'number' | 'boolean' | 'any' | WorkflowShape[] | { [key: string]: WorkflowShape };

export type WorkflowScalar = string | number | boolean | null;

/**
 * Exactly one of `equals`, `notEquals`, `in`, `notEmpty` or `empty`, on a path
 * such as `triage.severity`. A path through a fan-out reads a list: `equals`
 * and `in` hold when it is not empty and every item matches, and `notEquals`
 * holds whenever `equals` would not.
 */
export interface WorkflowCondition {
  path: string;
  equals?: WorkflowScalar;
  notEquals?: WorkflowScalar;
  in?: WorkflowScalar[];
  notEmpty?: true;
  empty?: true;
}

/**
 * Set on the step that closes a loop. Once it ends, `until` is checked; while
 * it does not hold, `from`, this step and every step between them run again,
 * each in the conversation it had, up to `max` rounds in all.
 */
export interface WorkflowRepeat {
  /** This step, or a step it depends on, directly or not. */
  from: string;
  /** Reads a step of the loop. */
  until: WorkflowCondition;
  /** Rounds in all, the first included: 2 to `WORKFLOW_LIMITS.rounds`. */
  max: number;
}

export interface WorkflowStepPlan {
  /** Letters, digits, `_` and `-`, starting with a letter; referenced by `after`, paths and `{{...}}`. */
  id: string;
  title?: string;
  /** A delegation profile id of the thread. Left out, the step runs on the conversation's own model. */
  profile?: string;
  /** `provider/model` or a model id from `boite delegate models`; wins over `profile`. */
  model?: string;
  /** A reasoning level the step's model offers. */
  effort?: string;
  /** Start the step without part of the user's setup: a preset name or a `ContextRequest`. */
  context?: ContextRequest | ContextPreset;
  /** The brief. `{{step.field}}`, `{{item}}` and `{{index}}` are filled in when the step starts. */
  task: string;
  /** Steps that must end first. Steps named in `forEach`, `when` or the task are added automatically. */
  after?: string[];
  /** A path to a list; the step runs once per item, up to the run's step limit. */
  forEach?: string;
  /** Skip the step when false. Evaluated once its dependencies end. */
  when?: WorkflowCondition;
  /** Structured output the step must return, validated by the core. */
  output?: WorkflowShape;
  /** Closes a loop: the steps from `repeat.from` to this one run again until `repeat.until` holds. */
  repeat?: WorkflowRepeat;
  /**
   * Once the step ends done, the steps that depend on it and the run's own end
   * wait until the run's conversation continues it (`workflows.control`
   * `continue`). Meanwhile it reads the result and may change, skip or add the
   * steps that have not started. Independent steps go on. In a loop, only the
   * step that closes it may hold, once the loop is over.
   */
  checkpoint?: boolean;
  /**
   * Once the step ends done, the run's conversation reads its result in a turn
   * of its own, while the steps after it go on. Not with `checkpoint`, and in a
   * loop only on the step that closes it.
   */
  milestone?: boolean;
  /**
   * Run the step in a git worktree of its own, on a new branch from the
   * conversation's current HEAD, instead of the shared checkout. Uncommitted
   * edits are not copied. The run's summary names the branch to merge.
   */
  worktree?: boolean;
  /** Explicit shared-project host route. Accounts, tools, checkout and permissions belong to that host. */
  compute?: { sharedProjectId: string; host: SharedProjectRef; profileId: string; baseCommit: string };
  /**
   * Another machine of the group, by name or core id prefix as `delegate spawn --machine` takes it:
   * the step runs there as a subagent of the run's conversation. Not with `compute`.
   */
  machine?: string;
  /** A named local project or a project on the selected machine. */
  project?: string;
}

export interface WorkflowLimits {
  /** Steps running at once in this run, also held to the team's concurrency. */
  maxConcurrent: number;
  /** Step executions in this run, fan-out included. */
  maxSteps: number;
}

export interface WorkflowPlan {
  name: string;
  steps: WorkflowStepPlan[];
  limits?: Partial<WorkflowLimits>;
}

export const WORKFLOW_LIMITS = {
  steps: 32,
  maxConcurrent: 8,
  maxSteps: 64,
  taskChars: 12000,
  resultChars: 4000,
  /** A step's output after validation, as JSON. */
  outputChars: 16000,
  /** A structured output that does not match gets this many turns in total. */
  attempts: 2,
  /** Rounds of one loop, the first included. */
  rounds: 10,
  /** Rounds of a loop that leaves `max` out. */
  defaultRounds: 3,
} as const;

export const DEFAULT_WORKFLOW_LIMITS: WorkflowLimits = { maxConcurrent: 3, maxSteps: 24 };

export type WorkflowStatus = 'running' | 'paused' | 'done' | 'failed' | 'stopped';
export type WorkflowStepStatus = 'waiting' | 'running' | 'done' | 'failed' | 'skipped' | 'stopped';

/** One execution of a step: the step itself, or one item of its `forEach`. */
export interface WorkflowInstance {
  /** Stable execution key, for example `scan` or `review#2`. The current list position is `index`. */
  key: string;
  index: number | null;
  /** A short preview of the item, empty for a step without `forEach`. */
  label: string;
  /** Canonical JSON for an item in a loop, independent of its position. */
  itemIdentity?: string;
  threadId: ThreadId | null;
  /** Earlier local conversations replaced by an explicit retry and when their workflow execution started (missing on older runs) and stopped. */
  previousAttempts?: { threadId: ThreadId; startedAt?: number | null; finishedAt: number | null }[];
  providerId: ProviderId | null;
  /** The resolved account on the execution machine. Missing before admission and on older runs. */
  accountId?: string;
  model: string | null;
  /** The reasoning level it runs at; null or missing on older runs: the model's default. */
  effort?: string | null;
  /** The context of the admitted child. Null for its full context. */
  contextMode?: ThreadContextMode | null;
  /** All reported turns of this execution, retries and cache included. Null when none reported; missing on older cores. */
  usage?: Usage | null;
  status: WorkflowStepStatus;
  attempts: number;
  /** A durable output correction awaiting admission, including while paused. */
  outputCorrection?: string;
  /** The brief after substitution, once the step started. */
  task: string | null;
  /** Bounded final answer. */
  result: string | null;
  /** The validated structured output, null without `output`. */
  output: unknown;
  error: string | null;
  startedAt: Timestamp | null;
  finishedAt: Timestamp | null;
  /** The step's own worktree, for a step that set `worktree`. Missing otherwise and on older runs. */
  worktree?: DelegationWorktree;
  /** A remote worker is never used as a local threadId. Persisted across reconnect/restart. */
  compute?: { requestId: string; jobId: string; host: SharedProjectRef; worker: SharedThreadRef | null; result: SharedComputeResult | null };
  /**
   * A step with `machine`: its subagent on that machine. `childId` is that machine's thread id, never a local
   * `threadId`; `turnId` is its last turn already judged, so a report of it again settles nothing.
   * `correction`: an output correction decided and not yet taken there, sent again with the same request id
   * until it is, a core restart included. `accepted`: a turn that ended on live background work with the step's
   * result in its answer, and that result as it was read then; that work was stopped there, and the step ends on
   * that result once its worktree there is kept or removed, with no second read.
   */
  machine?: { name: string; coreId: string | null; requestId: string; childId: string | null; turnId: string | null; corrections: number; correction?: { requestId: string; text: string }; accepted?: { turnId: string; result: string | null; output: unknown };
    /** IDs of measurements saved as a single total by an older core. */
    usageTurnIds?: string[];
    /** The current attempt's revisable snapshots, plus usage from earlier attempts and legacy totals. */
    usageLedger?: { prior: Usage | null; turns: { id: string; usage: Usage }[] };
  };
}

export interface WorkflowNode {
  id: string;
  title: string;
  /** Null: the conversation's own model. */
  profileId: string | null;
  /** Normalized dependencies: `after` plus every step a path names. */
  after: string[];
  forEach: string | null;
  status: WorkflowStepStatus;
  instances: WorkflowInstance[];
  error: string | null;
  startedAt: Timestamp | null;
  finishedAt: Timestamp | null;
  /** In a loop: the round it is at, from 1. Absent outside loops and before a second round. */
  round?: number;
  /** In a loop: executions of its earlier rounds, which still count toward `maxSteps`. */
  spent?: number;
  /** In a loop: the executions of its last round, whose conversations the next round reuses. */
  previous?: WorkflowInstance[];
  /** An explicit retry of an exhausted loop starts fresh conversations for its next round. */
  freshRound?: boolean;
  /** Measured usage across every round of this step, when it has run more than one round. */
  usage?: Usage;
  /** Some of the step's finished turns across all its rounds reported no usage. */
  usagePartial?: boolean;
  /** Closes a loop that ran out of rounds: a retry runs one round more. */
  exhausted?: boolean;
  /** A checkpoint step its conversation continued, before or after it ended: it holds nothing. */
  continued?: boolean;
}

export interface WorkflowRun {
  id: string;
  rootThreadId: ThreadId;
  name: string;
  status: WorkflowStatus;
  plan: WorkflowPlan;
  nodes: WorkflowNode[];
  limits: WorkflowLimits;
  /** Why the run stopped, failed or paused by itself. */
  error: string | null;
  /** Who paused it, while paused: a step held by a paused team takes the team's. Absent on older runs, read as the owner's. */
  pausedBy?: PauseOrigin;
  pausedAt?: Timestamp;
  launchedBy: 'agent' | 'user';
  templateId: string | null;
  /** Whether the final summary reached the root thread as a turn. */
  delivered: boolean;
  /**
   * Why the summary has not reached the root yet (the team's turn budget spent,
   * delegation paused), cleared once it does. It is tried again when the root
   * ends a turn or its delegation settings change. Absent on older runs.
   */
  deliveryError?: string | null;
  /**
   * The failed executions the root was already told about while other steps
   * still ran, as `key@finishedAt`: a new failure, or the same step failing
   * again after a retry, is told once more. Absent on older runs.
   */
  failuresNoticed?: string[];
  /** The held checkpoints and the milestones the root was told about, as `step@finishedAt`. Absent on older runs. */
  checkpointsNoticed?: string[];
  usage: Usage;
  createdAt: Timestamp;
  updatedAt: Timestamp;
  finishedAt: Timestamp | null;
}

/** A plan kept for a project, or for projectless threads when `projectId` is null. */
export interface WorkflowTemplate {
  id: string;
  projectId: ProjectId | null;
  name: string;
  plan: WorkflowPlan;
  createdAt: Timestamp;
  updatedAt: Timestamp;
}

export type WorkflowControlAction = 'pause' | 'resume' | 'stop' | 'retry' | 'continue' | 'skip';

/** A change to a step that has not started: its id, then the fields to replace, `null` for a field to remove. */
export type WorkflowStepEdit = { id: string } & { [K in Exclude<keyof WorkflowStepPlan, 'id'>]?: WorkflowStepPlan[K] | null };

export interface WorkflowsRpcMethods {
  /** Runs rooted at this thread (or at its parent for a step), newest first, at most 20. */
  'workflows.list': { params: { threadId: ThreadId }; result: WorkflowRun[] };
  'workflows.get': { params: { threadId: ThreadId; runId: string }; result: WorkflowRun };
  /** Validates without starting: the plan's columns, or a refusal naming the field. */
  'workflows.check': { params: { threadId: ThreadId; plan: WorkflowPlan }; result: { levels: string[][] } };
  'workflows.start': { params: { threadId: ThreadId; plan: WorkflowPlan; requestId: string; templateId?: string }; result: WorkflowRun };
  /** Adds steps to a running or paused run. */
  'workflows.extend': { params: { threadId: ThreadId; runId: string; steps: WorkflowStepPlan[]; requestId: string }; result: WorkflowRun };
  /**
   * Changes one step that has not started yet, outside loops: the fields given
   * replace the step's, `null` removes one, and the result is checked as
   * `extend` checks a new step. `id` names the step and cannot change.
   */
  'workflows.edit': { params: { threadId: ThreadId; runId: string; step: WorkflowStepEdit; requestId: string }; result: WorkflowRun };
  /**
   * `retry` restarts the failed or stopped executions, of `stepId` only when
   * named. An agent resumes, or retries on a paused run, only a pause it may
   * lift (`PauseOrigin`). `continue` lets the steps after a checkpoint start:
   * `stepId`'s, which may not have ended yet, or every held one. `skip` marks
   * `stepId`, a step that has not started, skipped, as a false `when` does.
   */
  'workflows.control': { params: { threadId: ThreadId; runId: string; action: WorkflowControlAction; stepId?: string }; result: WorkflowRun };
  /** Called from a step's own thread: records its structured output, refused with the mismatch. */
  'workflows.output': { params: { threadId: ThreadId; value: unknown }; result: { runId: string; step: string } };
  'workflows.templates.list': { params: { threadId: ThreadId }; result: WorkflowTemplate[] };
  'workflows.templates.save': { params: { threadId: ThreadId; name: string; plan: WorkflowPlan; templateId?: string }; result: WorkflowTemplate };
  'workflows.templates.remove': { params: { threadId: ThreadId; templateId: string }; result: { removed: boolean } };
}

export interface WorkflowsRpcEvents {
  /** Run changes target subscribed threads; template changes invalidate the project's library on every client. */
  'workflows.changed': {
    threadId: ThreadId;
    runId: string;
    /** Present only for a template save/remove. Null is the projectless library; absent on older cores. */
    templatesProjectId?: ProjectId | null;
  };
}
