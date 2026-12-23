import { threadActive } from '@boite/contracts';
import { createHash } from 'node:crypto';
import {
  DEFAULT_WORKFLOW_LIMITS, WORKFLOW_LIMITS, applyWorkflowEdit, checkPlan, checkSteps, checkWorkflowEdit,
  openWorkflowNode, settleWorkflowNodes, shapeMismatch, workflowComplete, workflowHeld,
  workflowInstance, workflowLevels, workflowPassed, workflowValues,
} from '@boite/contracts';
import type {
  DelegationConfig, Principal, RpcParams, ThreadSummary, Turn, WorkflowInstance, WorkflowNode, WorkflowPlan, WorkflowRun,
  WorkflowShape, WorkflowStepPlan, WorkflowStepStatus, WorkflowTemplate,
} from '@boite/contracts';
import type { Core } from './core.ts';
import { invalidParams, journalLocked, messageOf, refused } from './errors.ts';
import { isAgentHeld } from './agents/runtime.ts';
import { checkContext } from './context-mode.ts';
import { newId } from './ids.ts';
import { assertDriverRunnable } from './drivers/index.ts';
import { childProject } from './delegation/projects.ts';
import type { ChildRoute } from './delegation/routes.ts';
import type { ProviderProbe } from './providers/probe.ts';
import { WorkflowLog } from './workflow-log.ts';
import { controlled } from './workflows/control.ts';
import { listTemplates, removeTemplate, saveTemplate } from './workflows/templates.ts';
import { planError, text } from './workflows/validation.ts';
import { NOT_STARTED, checkpointNotice, clip, failureNotice, runSummary, tooLong, unnoticed, unnoticedCheckpoints } from './workflows/notices.ts';
import { askFinal, childEnd, taskTurn, unwoken } from './delegation/completion.ts';
import { announceWorkflow, workflowUsage } from './workflows/usage.ts';
import { SharedWorkflowCompute } from './workflows/shared-compute.ts';
import { MachineWorkflowSteps } from './workflows/machine-steps.ts';
import { loopPrompt, stepPrompt, stepRole } from './workflows/prompt.ts';
import { sentBack } from './workflows/follow-up.ts';
import { delivered, endLeftovers, shapedOutput, stepAnswer } from './workflows/step-result.ts';
import { composerOwnsFollowUp } from './threads/stopped-input.ts';
export { registerWorkflowMethods } from './workflows/register.ts';

interface DataRow { data: string }
interface StepRow { thread_id: string; run_id: string; step_key: string }
interface RequestRow { fingerprint: string; run_id: string }

const hash = (value: unknown) => createHash('sha256').update(JSON.stringify(value)).digest('hex');
const ACTIVE_RUNS = 3;
const LIST_LIMIT = 20;
const ended = (status: WorkflowStepStatus) => status === 'done' || status === 'failed' || status === 'skipped' || status === 'stopped';
const broken = (status: WorkflowStepStatus) => status === 'failed' || status === 'stopped';
const INTERRUPTED = 'Interrupted by a core restart';

/**
 * The core runs the graph: every step is an ordinary child thread on the
 * conversation's own model, or on a delegation profile the step names, with
 * concurrency set by the plan and no orchestrating model. A workflow needs no
 * enabled team; only a team the owner paused holds its runs. A run is one JSON record; every change reloads
 * it from SQLite, because a turn can finish synchronously
 * inside the `startTurn` that started it.
 */
export class Workflows {
  readonly #stepOf = new Map<string, { runId: string; key: string }>();
  #probe: ProviderProbe | null = null;
  /** Steps whose model was missing at launch, by run and key: false while its list is read again, true once read. */
  readonly #modelReads = new Map<string, boolean>();
  /**
   * Runs that ended or paused with their result not handed over yet, by root. A team
   * event or a root's own turn end looks for held results only in a root listed here,
   * instead of parsing every finished run of the conversation.
   */
  readonly #undelivered = new Map<string, Set<string>>();
  readonly #log: WorkflowLog;
  readonly #advancing = new Set<string>();
  readonly #again = new Set<string>();
  readonly #off: () => void;
  #closed = false;
  #recovering = true;
  readonly #interruptedInputs: Turn[] = [];
  readonly #compute: SharedWorkflowCompute;
  /** Steps that name `machine`, run on another machine of the group. */
  readonly #machines: MachineWorkflowSteps;

  readonly #core: Core;

  constructor(core: Core) {
    this.#core = core;
    this.#log = new WorkflowLog(core);
    const hooks = {load: (id: string) => this.#load(id), save: (run: WorkflowRun) => this.#save(run), advance: (id: string) => this.#advance(id), runs: () => this.#runsWhere("status IN ('running', 'paused')"), rooted: (rootId: string) => this.#runsWhere("root_id = ? AND instr(data, '\"machine\":{') > 0", rootId)};
    this.#compute = new SharedWorkflowCompute(core, hooks);
    this.#machines = new MachineWorkflowSteps(core, hooks);
    for (const row of core.journal.db.query('SELECT * FROM workflow_steps').all() as StepRow[]) this.#stepOf.set(row.thread_id, { runId: row.run_id, key: row.step_key });
    // A running one may hold a failure or a checkpoint its root was not told yet: its root's next turn end tells it.
    for (const run of this.#runsWhere("status IN ('done', 'failed', 'paused', 'running') AND json_extract(data, '$.delivered') = 0")) this.#trackDelivery(run);
    // An interrupted step waits on its own thread, so a resume runs it again with the interruption in its prompt.
    // After a handoff, the run goes on once the server listens (`resumeAfterRestart`), as its conversation does.
    // A core that died resumes no paid work by itself: the run waits for its agent or its owner.
    const handedOver = core.threads.handoff.handedOver;
    for (const run of this.#runsWhere("status IN ('running', 'paused')")) {
      let interrupted = false;
      for (const node of run.nodes) for (const inst of node.instances) {
        if (inst.status !== 'running') continue;
        const turn = inst.threadId && !inst.machine && !inst.compute ? taskTurn(core, inst.threadId) : null;
        if (turn && core.threads.handoff.requeues(turn)) continue;
        if (turn && composerOwnsFollowUp(turn)) {
          // Recover a queue removal committed just before shutdown as well.
          this.#interruptedInputs.push(turn);
          continue;
        }
        // Let recovery settle the result or leave the next turn to the composer.
        if (turn?.status === 'running' && (core.threads.handoff.inheritedQueuedInputOutcome(turn.id)
          || core.journal.stopRequested(turn.id))) continue;
        Object.assign(inst, { status: 'waiting', error: INTERRUPTED, finishedAt: null });
        interrupted = true;
      }
      if (run.status === 'running' && !handedOver) this.#save({ ...run, status: 'paused', error: 'The core restarted. Resume to continue.', pausedBy: 'restart', pausedAt: Date.now() });
      else if (interrupted) this.#save(run);
    }
    this.#off = core.bus.onCommitted((name, payload) => { // An archive or removal that rolls back stops and forgets nothing.
      if (this.#closed) return;
      if (name === 'turn.finished') this.#turnFinished(payload as Turn);
      else if (name === 'turn.started') this.#adopt(payload as Turn);
      else if (name === 'delegation.changed') this.#redeliver((payload as { threadId: string }).threadId);
      else if (name === 'thread.updated') {
        const thread = payload as ThreadSummary;
        if (thread.archived && !thread.parentThreadId) this.stopRoot(thread.id, 'The thread was archived.');
      } else if (name === 'thread.removed' && !(payload as { undoable?: boolean }).undoable) this.#forget((payload as { threadId: string }).threadId);
    });
  }

  /** Close steps whose queue removal committed before the previous core could settle them. */
  finishRecovery(): void {
    for (const turn of this.#interruptedInputs.splice(0)) {
      const current = taskTurn(this.#core, turn.threadId);
      if (current?.id === turn.id) this.#turnFinished(current);
    }
    this.#recovering = false;
  }

  owns(threadId: string): boolean { return this.#stepOf.has(threadId); }
  /** Whether the conversation has a run that can still start steps. */
  active(rootId: string): boolean {
    return this.#core.journal.db.query("SELECT 1 FROM workflow_runs WHERE root_id = ? AND status IN ('running', 'paused') LIMIT 1").get(rootId) !== null;
  }
  /** Whether a run of the conversation is at work now; a paused one waits for a resume that putting it away cancels. */
  atWork(rootId: string): boolean {
    return this.#core.journal.db.query("SELECT 1 FROM workflow_runs WHERE root_id = ? AND status = 'running' LIMIT 1").get(rootId) !== null;
  }

  // -- records ---------------------------------------------------------------

  #runsWhere(where: string, ...args: (string | number)[]): WorkflowRun[] {
    return (this.#core.journal.db.query(`SELECT data FROM workflow_runs WHERE ${where}`).all(...args) as DataRow[]).map(row => JSON.parse(row.data) as WorkflowRun);
  }
  #load(runId: string): WorkflowRun | null {
    const row = this.#core.journal.db.query('SELECT data FROM workflow_runs WHERE id = ?').get(runId) as DataRow | null;
    return row ? JSON.parse(row.data) as WorkflowRun : null;
  }
  #heldLogs: WorkflowRun[] | null = null;
  /** A transaction whose saves are logged and announced once it commits: a rolled-back run leaves no record. */
  #committed(write: () => void): void {
    const held: WorkflowRun[] = [];
    this.#heldLogs = held;
    try { this.#core.bus.afterCommit(() => this.#core.journal.db.transaction(write)()); } finally { this.#heldLogs = null; }
    for (const run of held) {
      this.#trackDelivery(run);
      try { this.#log.saved(run); } catch { /* as in save */ }
    }
  }
  #trackDelivery(run: WorkflowRun): void {
    const ids = this.#undelivered.get(run.rootThreadId);
    if (run.delivered === false && (run.status === 'done' || run.status === 'failed' || run.status === 'paused' || unnoticed(run).length > 0 || unnoticedCheckpoints(run).length > 0)) {
      if (ids) ids.add(run.id);
      else this.#undelivered.set(run.rootThreadId, new Set([run.id]));
    } else if (ids?.delete(run.id) && !ids.size) this.#undelivered.delete(run.rootThreadId);
  }
  #write(run: WorkflowRun): void {
    run.updatedAt = Date.now();
    this.#core.journal.append({ type: 'workflow.changed', threadId: run.rootThreadId, version: 1, payload: { runId: run.id, status: run.status } }, db => {
      db.query('INSERT OR REPLACE INTO workflow_runs VALUES (?, ?, ?, ?, ?, ?)').run(run.id, run.rootThreadId, run.status, run.createdAt, run.updatedAt, JSON.stringify(run));
    });
  }
  #published(run: WorkflowRun): void {
    // After the write: a failed append leaves no record of a transition that did not persist,
    // and inside `committed` the record waits for the outer transaction.
    if (this.#heldLogs !== null) this.#heldLogs.push(run);
    else {
      this.#trackDelivery(run);
      try { this.#log.saved(run); } catch { /* A diagnostic storage failure must not break workflows. */ }
    }
    announceWorkflow(this.#core, run);
  }
  #save(run: WorkflowRun): void {
    this.#write(run);
    this.#published(run);
  }
  /** Load, change, save. `change` returns false to leave the record untouched. */
  #mutate(runId: string, change: (run: WorkflowRun) => boolean | void): WorkflowRun | null {
    const run = this.#load(runId);
    if (!run) return null;
    if (change(run) === false) return run;
    this.#save(run);
    return run;
  }
  useProbe(probe: ProviderProbe): void { this.#probe = probe; }
  #view(run: WorkflowRun): WorkflowRun {
    return workflowUsage(this.#core, run);
  }
  #rootOf(threadId: string): ThreadSummary {
    const thread = this.#core.threads.require(threadId);
    return thread.parentThreadId ? this.#core.threads.require(thread.parentThreadId) : thread;
  }
  #own(threadId: string, runId: unknown, principal: Principal): WorkflowRun {
    const run = typeof runId === 'string' ? this.#load(runId) : null;
    if (!run) throw invalidParams(`runId: no workflow run ${String(runId)}; boite workflow list shows this thread's runs`);
    if (run.rootThreadId !== threadId) throw refused('runId belongs to another thread; only the thread that started a run controls it');
    if (principal === 'agent' && run.launchedBy !== 'agent') throw refused('the user started this run; an agent changes only the runs it started');
    return run;
  }
  /** Every step that names a model or a level runs on a route that exists and the owner allows, checked before anything starts. */
  #checkRoutes(rootId: string, steps: WorkflowStepPlan[], field = 'steps'): void {
    steps.forEach((step, i) => {
      const at = field === 'step' ? field : `${field}[${i}]`;
      if (this.#compute.check(rootId, step) || this.#machines.check(rootId, step, at)) return;
      if (step.project !== undefined) {
        try { childProject(this.#core, this.#core.threads.require(rootId), step.project); }
        catch (error) { throw invalidParams(`${at}.project (${step.id}): ${messageOf(error)}`); }
      }
      if (step.model === undefined && step.effort === undefined && step.context === undefined) return;
      try {
        const route = this.#core.delegation.resolve(rootId, { profileId: step.profile ?? null, ...(step.model === undefined ? {} : { model: step.model }), ...(step.effort === undefined ? {} : { effort: step.effort }) });
        if (step.context !== undefined) checkContext(this.#core.providers.require(route.providerId), step.context);
      } catch (error) {
        throw invalidParams(`${at} (${step.id}): ${messageOf(error)}`);
      }
    });
  }
  #team(rootId: string): DelegationConfig {
    const config = this.#core.delegation.config(rootId);
    if (config.enabled && config.paused) throw refused('subagents are paused for this thread; the owner resumes them in Subagents > Settings');
    return config;
  }
  #request(scope: string, requestId: unknown, fingerprint: string): WorkflowRun | null {
    const id = text(requestId, 'requestId', 128);
    const row = this.#core.journal.db.query('SELECT fingerprint, run_id FROM workflow_requests WHERE scope = ? AND request_id = ?').get(scope, id) as RequestRow | null;
    if (!row) return null;
    if (row.fingerprint !== fingerprint) throw refused('requestId already used for different content');
    return this.#load(row.run_id);
  }

  // -- reading -----------------------------------------------------------------

  list(threadId: string): WorkflowRun[] {
    const root = this.#rootOf(threadId);
    return (this.#core.journal.db.query('SELECT data FROM workflow_runs WHERE root_id = ? ORDER BY created_at DESC LIMIT ?').all(root.id, LIST_LIMIT) as DataRow[])
      .map(row => this.#view(JSON.parse(row.data) as WorkflowRun));
  }
  get(threadId: string, runId: string): WorkflowRun {
    const run = typeof runId === 'string' ? this.#load(runId) : null;
    if (!run || run.rootThreadId !== this.#rootOf(threadId).id) throw invalidParams(`runId: no workflow run ${String(runId)} on this thread`);
    return this.#view(run);
  }
  check(threadId: string, plan: WorkflowPlan): { levels: string[][] } {
    const root = this.#rootOf(threadId);
    const config = this.#team(root.id);
    const checked = planError(() => checkPlan(plan, { profiles: config.profiles.map(p => p.id) }));
    this.#checkRoutes(root.id, checked.steps);
    return { levels: workflowLevels(checked.steps.map(s => ({ id: s.id, after: s.deps }))) };
  }

  // -- starting ------------------------------------------------------------------

  start(params: RpcParams<'workflows.start'>, by: 'agent' | 'user'): WorkflowRun {
    const root = this.#core.threads.require(params.threadId);
    // A subagent for another machine too: delegation is one level, and its steps would escape that parent's lineage.
    if (root.parentThreadId || this.#core.delegation?.remote.parentOf(root.id)) throw refused('a workflow step or delegated agent cannot start a workflow; ask its parent');
    if (root.archived) throw refused('cannot start a workflow on an archived thread');
    const fingerprint = hash([params.plan, params.templateId ?? null]);
    const existing = this.#request(root.id, params.requestId, fingerprint);
    if (existing) return this.#view(existing);
    const config = this.#team(root.id);
    const checked = planError(() => checkPlan(params.plan, { profiles: config.profiles.map(p => p.id) }));
    this.#checkRoutes(root.id, checked.steps);
    if (params.templateId !== undefined && !this.#core.journal.db.query('SELECT 1 FROM workflow_templates WHERE id = ?').get(params.templateId)) throw invalidParams(`templateId: no template ${params.templateId}`);
    const active = this.#core.journal.db.query("SELECT count(*) AS n FROM workflow_runs WHERE root_id = ? AND status IN ('running', 'paused')").get(root.id) as { n: number };
    if (active.n >= ACTIVE_RUNS) throw refused(`this thread already has ${active.n} unfinished workflows; stop or finish one first`);
    const now = Date.now();
    const run: WorkflowRun = {
      id: newId('wfr_'), rootThreadId: root.id, name: checked.plan.name, status: 'running', plan: checked.plan,
      nodes: checked.steps.map(step => this.#node(step, step.deps)), limits: checked.limits, error: null, launchedBy: by,
      templateId: params.templateId ?? null, delivered: false,
      usage: { inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null },
      createdAt: now, updatedAt: now, finishedAt: null,
    };
    this.#committed(() => {
      this.#save(run);
      this.#core.journal.db.query('INSERT INTO workflow_requests VALUES (?, ?, ?, ?)').run(root.id, params.requestId, fingerprint, run.id);
    });
    this.#advance(run.id);
    return this.#view(this.#load(run.id)!);
  }

  #node(step: WorkflowStepPlan, after: string[]): WorkflowNode {
    return { id: step.id, title: step.title ?? step.id, profileId: step.profile ?? null, after, forEach: step.forEach ?? null, status: 'waiting', instances: [], error: null, startedAt: null, finishedAt: null };
  }

  extend(params: RpcParams<'workflows.extend'>, principal: Principal): WorkflowRun {
    const run = this.#own(params.threadId, params.runId, principal);
    const fingerprint = hash(params.steps);
    const existing = this.#request(run.id, params.requestId, fingerprint);
    if (existing) return this.#view(existing);
    if (run.status !== 'running' && run.status !== 'paused') throw refused(`the run is ${run.status}; only a running or paused run takes new steps`);
    const config = this.#team(run.rootThreadId);
    const steps = planError(() => checkSteps(params.steps, { profiles: config.profiles.map(p => p.id), existing: run.nodes.map(n => ({ id: n.id, after: n.after, repeat: run.plan.steps.find(s => s.id === n.id)?.repeat })) }));
    this.#checkRoutes(run.rootThreadId, steps);
    this.#committed(() => {
      this.#mutate(run.id, current => {
        current.plan.steps.push(...steps.map(({ deps: _deps, ...step }) => step));
        current.nodes.push(...steps.map(step => this.#node(step, step.deps)));
      });
      this.#core.journal.db.query('INSERT INTO workflow_requests VALUES (?, ?, ?, ?)').run(run.id, params.requestId, fingerprint, run.id);
    });
    this.#advance(run.id);
    return this.#view(this.#load(run.id)!);
  }

  /** Changes a step that has not started, checked as `extend` checks a new one. */
  edit(params: RpcParams<'workflows.edit'>, principal: Principal): WorkflowRun {
    const run = this.#own(params.threadId, params.runId, principal);
    const fingerprint = hash(['edit', params.step]);
    const existing = this.#request(run.id, params.requestId, fingerprint);
    if (existing) return this.#view(existing);
    const config = this.#team(run.rootThreadId);
    const step = planError(() => checkWorkflowEdit(run, params.step, config.profiles.map(p => p.id)));
    if (typeof step === 'string') throw refused(step);
    this.#checkRoutes(run.rootThreadId, [step], 'step');
    this.#committed(() => {
      this.#mutate(run.id, current => applyWorkflowEdit(current, step));
      this.#core.journal.db.query('INSERT INTO workflow_requests VALUES (?, ?, ?, ?)').run(run.id, params.requestId, fingerprint, run.id);
    });
    this.#advance(run.id);
    return this.#view(this.#load(run.id)!);
  }

  // -- the graph ---------------------------------------------------------------

  #advance(runId: string): void {
    if (this.#closed) return;
    if (this.#advancing.has(runId)) {
      this.#again.add(runId);
      return;
    }
    this.#advancing.add(runId);
    try {
      do {
        this.#again.delete(runId);
        this.#step(runId);
      } while (this.#again.has(runId));
    } finally {
      this.#advancing.delete(runId);
    }
  }

  #step(runId: string): void {
    let run = this.#load(runId);
    if (!run) return;
    // Paused, nothing new launches, but the turns already out still end their steps.
    if (run.status === 'paused') return this.#settle(runId);
    if (run.status !== 'running') return;
    if (this.#settleNodes(run)) this.#save(run);
    const config = this.#core.delegation.config(run.rootThreadId);
    if (config.enabled && config.paused) {
      // Held by the team, the run takes its pause: whoever may lift that one may resume this run.
      this.#save({ ...run, status: 'paused', error: 'Subagents are paused for this thread. Resume to continue.', pausedBy: config.pausedBy ?? 'owner', pausedAt: config.pausedAt ?? Date.now() });
      return;
    }
    // Open every step whose dependencies ended; a skip can open the next one.
    let opened = false;
    for (let progress = true; progress;) {
      progress = false;
      const values = workflowValues(run);
      for (const node of run.nodes) {
        if (node.status !== 'waiting' || node.instances.length) continue;
        const deps = node.after.map(id => run!.nodes.find(n => n.id === id)!);
        // A checkpoint holds the steps after it until the conversation continues it.
        if (!deps.every(dep => workflowPassed(run!, dep))) continue;
        openWorkflowNode(run, node, values, Date.now(), id => this.#core.journal.getThread(id)?.archived === false);
        progress = opened = true;
      }
    }
    if (opened) this.#save(run);
    // One launch at a time, reloading after each: its turn may already have ended.
    for (;;) {
      run = this.#load(runId)!;
      if (run.status !== 'running') break;
      const running = run.nodes.reduce((n, node) => n + node.instances.filter(i => i.status === 'running').length, 0);
      if (running >= run.limits.maxConcurrent) break;
      const localRunning = run.nodes.filter(n => !run!.plan.steps.find(s => s.id === n.id)!.compute).reduce((n, node) => n + node.instances.filter(i => i.status === 'running').length, 0);
      const localLimit = run.plan.limits?.maxConcurrent ?? DEFAULT_WORKFLOW_LIMITS.maxConcurrent;
      const ready = (inst: WorkflowInstance) => inst.status === 'waiting' && this.#modelReads.get(`${runId}\0${inst.key}`) !== false && (!inst.outputCorrection || !inst.threadId || !threadActive(this.#core.journal.getThread(inst.threadId)?.status ?? 'idle'));
      const node = run.nodes.find(n => (localRunning < localLimit || run!.plan.steps.find(s => s.id === n.id)!.compute) && n.instances.some(ready));
      if (!node) break;
      this.#launch(run, node, node.instances.find(ready)!, config);
    }
    this.#settle(runId);
  }
  #launch(run: WorkflowRun, node: WorkflowNode, inst: WorkflowInstance, config: DelegationConfig): void {
    if (this.#compute.launch(run, node, inst) || this.#machines.launch(run, node, inst)) return;
    const now = Date.now();
    const failNow = (error: string) => {
      Object.assign(inst, { status: 'failed', error, finishedAt: now, startedAt: inst.startedAt ?? now });
      this.#save(run);
    };
    // A loop's next round: the step again, in the conversation it had, with what closed the last round.
    const again = (node.round ?? 1) > 1 && inst.attempts === 0 && !inst.outputCorrection;
    const retry = !again && (inst.threadId !== null || !!inst.previousAttempts?.length);
    let threadId = inst.threadId;
    if (threadId === null) {
      try {
        const root = this.#core.threads.require(run.rootThreadId);
        // No model or profile named: the step is one more conversation on the model the user already chose here.
        const step = run.plan.steps.find(s => s.id === node.id);
        let profile: ChildRoute;
        const read = `${run.id}\0${inst.key}`;
        try {
          profile = this.#core.delegation.resolve(root.id, { profileId: node.profileId, ...(step?.model === undefined ? {} : { model: step.model }), ...(step?.effort === undefined ? {} : { effort: step.effort }) });
          this.#modelReads.delete(read);
        } catch (error) {
          // A list dropped a moment ago (an account changed) lacks a model the agent lists again once asked:
          // the step waits for that read and launches again, and fails only if the model is still missing.
          const model = step?.model;
          if (model !== undefined && this.#probe !== null && !this.#modelReads.has(read)) {
            this.#modelReads.set(read, false);
            void this.#core.delegation.prepareRoutes(root.id, this.#probe, [model]).catch(() => undefined)
              .finally(() => { this.#modelReads.set(read, true); this.#advance(run.id); });
            return;
          }
          this.#modelReads.delete(read);
          return failNow(step?.model === undefined && node.profileId !== null && !config.profiles.some(p => p.id === node.profileId) ? `profile ${node.profileId} is no longer a profile of this thread` : messageOf(error));
        }
        const provider = this.#core.providers.require(profile.providerId);
        assertDriverRunnable(provider.protocol, this.#core.providers.summary(provider.id), this.#core.accounts.require(profile.accountId), () => this.#core.providers.launcherScriptOnly(provider.id));
        const title = `${run.name} · ${node.title}${inst.label ? ` · ${inst.label}` : ''}`.slice(0, 120);
        const key = inst.key;
        threadId = this.#core.delegation.createChild(root, profile, title, id => {
          this.#core.journal.db.query('INSERT INTO workflow_steps VALUES (?, ?, ?)').run(id, run.id, key);
          const prior = inst.previousAttempts?.at(-1)?.threadId;
          const base = (prior ? this.#core.delegation.worktrees.get(prior)?.base : null) ?? inst.worktree?.base;
          const planned = base ? this.#core.delegation.worktrees.get(id) : undefined;
          if (planned && base) this.#core.delegation.worktrees.record(id, { ...planned, base });
        }, step?.context, step?.worktree === true, undefined, step?.project);
        this.#stepOf.set(threadId, { runId: run.id, key });
        const worktree = this.#core.delegation.worktrees.get(threadId);
        Object.assign(inst, { threadId, providerId: profile.providerId, model: profile.model, effort: profile.effort, ...(worktree ? { worktree } : {}) });
      } catch (error) {
        return failNow(messageOf(error));
      }
    }
    const child = this.#core.journal.getThread(threadId);
    if (child) Object.assign(inst, { accountId: child.accountId, contextMode: child.contextMode ?? null });
    const previous = inst.error;
    const correction = inst.outputCorrection;
    Object.assign(inst, { status: 'running', attempts: correction ? inst.attempts : 1, error: null, result: null, output: null, startedAt: correction ? inst.startedAt : now, finishedAt: null });
    delete inst.outputCorrection;
    this.#save(run);
    const prompt = correction ?? (again ? loopPrompt(this.#core, run, node, inst) : retry
      ? `Try this workflow step again. The previous attempt ended with: ${previous ?? 'no result'}. The task is unchanged.\n${stepPrompt(this.#core, run, node, inst)}`
      : stepPrompt(this.#core, run, node, inst));
    try {
      this.#core.threads.startTurn(threadId, { prompt, display: correction ? 'Workflow output did not match' : inst.task ?? undefined }, { kind: 'delegation' });
    } catch (error) {
      this.#mutate(run.id, current => {
        const found = workflowInstance(current, inst.key);
        if (!found || found.status !== 'running') return false;
        Object.assign(found, { status: 'failed', error: `${correction ? 'output retry: ' : ''}${messageOf(error)}`, finishedAt: Date.now() });
      });
      if (correction) this.#ended({ runId: run.id, key: inst.key }, threadId);
    }
  }

  /** Node and run states from their executions; delivers the summary once the run ends by itself. */
  #settle(runId: string): void {
    const run = this.#load(runId);
    if (!run) return;
    let changed = this.#settleNodes(run);
    const now = Date.now();
    const running = run.nodes.some(node => node.status === 'running');
    const was = run.status;
    if ((was === 'running' || was === 'paused') && !running) {
      // The step that failed names the run's failure, not one stopped because of it.
      const failure = run.nodes.find(node => node.status === 'failed') ?? run.nodes.find(node => broken(node.status));
      // A paused run fails only once resumed, where retry is offered; one with every step done is over either way.
      // A held checkpoint defers the failure too: once continued, the steps after it run as they would have without it.
      if (failure && was === 'running' && !run.nodes.some(node => workflowHeld(run, node))) Object.assign(run, { status: 'failed', error: `${failure.title}: ${failure.error ?? failure.status}`, finishedAt: now });
      // A held checkpoint keeps the run open: its conversation may still add steps before it continues.
      else if (!failure && workflowComplete(run)) Object.assign(run, { status: 'done', error: null, finishedAt: now });
      changed ||= run.status !== was;
    }
    if (changed) this.#save(run);
    if (run.status === 'done' || run.status === 'failed') this.#deliver(run.id);
    else if (unnoticed(run).length > 0 || unnoticedCheckpoints(run).length > 0) this.#notice(run.id);
  }

  /** Every execution of an opened node finishes, including siblings of failed items. */
  #settleNodes(run: WorkflowRun): boolean {
    return settleWorkflowNodes(run, Date.now(), threadId => this.#core.delegation.worktrees.isSettling(threadId));
  }

  // -- turns -------------------------------------------------------------------

  #turnFinished(turn: Turn): void {
    const entry = this.#stepOf.get(turn.threadId);
    if (!entry) {
      // A failed turn of the conversation leaves its runs going: their steps run in threads of
      // their own, and the result waits for the conversation's next turn. Only a Stop holds them.
      // The root finished a turn of its own: an undelivered result may go now.
      if (!this.#undelivered.has(turn.threadId)) return;
      const pending = this.#runsWhere("root_id = ? AND status IN ('done', 'failed', 'running') AND json_extract(data, '$.delivered') = 0", turn.threadId);
      if (pending.length) this.#later(() => {
        for (const run of pending) {
          if (run.status === 'running') this.#notice(run.id);
          else this.#deliver(run.id);
        }
      });
      return;
    }
    if (sentBack(this.#core, turn.threadId, turn)) return this.#core.delegation.followUpFinished(turn);
    const end = childEnd(this.#core, turn);
    if (end.kind === 'maintenance' || end.kind === 'composer') return;
    let correction = false, cut = false, leftovers = false, checkpoint = false;
    this.#mutate(entry.runId, run => {
      const inst = workflowInstance(run, entry.key);
      // A replaced attempt cannot report into its successor.
      if (!inst || inst.status !== 'running' || inst.threadId !== turn.threadId) return false;
      // A checkpoint is no answer: the step runs on until the turn its background work wakes ends.
      // A turn that delivered the step's result is its answer, whatever it left running.
      const step = run.plan.steps.find(s => s.id === entry.key.split('#')[0])!;
      if (end.kind === 'checkpoint') {
        checkpoint = !delivered(this.#core, turn, inst, step.output);
        if (checkpoint) return false;
        leftovers = true;
      }
      // A restart handoff stopped it on purpose: the step waits, and the next core runs it again.
      // A Stop of the run or its conversation recorded the run stopped before stopping the turn.
      if (turn.status === 'stopped' && this.#core.threads.handoff.active && (run.status === 'running' || run.status === 'paused')
        && !composerOwnsFollowUp(turn) && !this.#core.delegation.childStopped(turn.threadId)) {
        Object.assign(inst, { status: 'waiting', error: INTERRUPTED, finishedAt: null });
        cut = true;
        return;
      }
      const now = Date.now();
      if (turn.status === 'done') {
        const answer = stepAnswer(this.#core, turn);
        inst.result = answer ? clip(answer, WORKFLOW_LIMITS.resultChars) : null;
        if (step.output !== undefined && inst.output === null) {
          const shaped = shapedOutput(answer, step.output);
          if ('value' in shaped) inst.output = shaped.value;
          else if (inst.attempts < WORKFLOW_LIMITS.attempts) {
            inst.attempts += 1;
            inst.outputCorrection = `Your result does not match this workflow step's output shape: ${shaped.mismatch}. Reply with only one \`\`\`json block matching ${JSON.stringify(step.output)}, or run boite workflow output '<json>'.`;
            inst.status = 'waiting';
            correction = true;
            return;
          } else return void Object.assign(inst, { status: 'failed', error: `output: ${shaped.mismatch}`, finishedAt: now });
        }
        Object.assign(inst, { status: 'done', finishedAt: now });
      } else if (turn.status === 'stopped') {
        Object.assign(inst, { status: 'stopped', error: 'Stopped', finishedAt: now });
      } else Object.assign(inst, { status: 'failed', error: turn.error ?? 'The turn failed', finishedAt: now });
    });
    // Still at work: its worktree and background work stay as they are.
    if (checkpoint) return;
    // Its leftover background work would only wake a finished step: it ends before the worktree settles.
    if (leftovers) endLeftovers(this.#core, turn.threadId);
    // Its worktree stays for the next attempt, and nothing new launches while the core stops.
    if (!cut) this.#ended(entry, turn.threadId, correction);
  }

  finishComposerTurn(turn: Turn): void { this.#turnFinished(turn); }

  /** A step's execution is over: its worktree is kept or removed, so the summary names what to merge, then the run goes on. */
  #ended(entry: { runId: string; key: string }, threadId: string, correction = false): void {
    const recovering = this.#recovering;
    const settling = correction ? null : this.#core.delegation.worktrees.settle(threadId);
    const next = () => {
      const worktree = this.#core.delegation.worktrees.get(threadId);
      if (worktree) this.#mutate(entry.runId, run => {
        const inst = workflowInstance(run, entry.key);
        if (!inst || inst.threadId !== threadId) return false;
        inst.worktree = worktree;
      });
      if (!recovering || this.#core.boundEndpoint().port !== 0) this.#advance(entry.runId);
    };
    if (settling) void settling.then(() => this.#core.journal.unattended.run('workflows', () => { if (!this.#closed) next(); }));
    // Admission rereads the durable run after the previous turn becomes idle.
    else if (correction) this.#later(next);
    else next();
  }

  /**
   * A checkpointed step whose background work completed without waking it is
   * asked for its final answer; it fails if none can start. A paused run starts
   * nothing: its resume asks.
   */
  unwoken(threadId: string, tasks: string): void {
    const entry = this.#stepOf.get(threadId);
    const run = entry && !this.#closed ? this.#load(entry.runId) : null;
    const inst = run?.status === 'running' ? workflowInstance(run, entry!.key) : undefined;
    if (inst?.status !== 'running' || inst.threadId !== threadId) return;
    // A team paused since the checkpoint has not reached the run yet: the run takes that pause, and its resume asks.
    const config = this.#core.delegation.config(run!.rootThreadId);
    if (config.enabled && config.paused) return this.#advance(run!.id);
    const error = askFinal(this.#core, threadId, tasks);
    if (error !== null) this.waitLost(threadId, `completed without waking it, and asking for its final result failed: ${error}`, tasks);
  }

  /** A checkpointed step lost the background work that was to wake it: it fails with why, which a retry clears, instead of waiting forever. */
  waitLost(threadId: string, how: string, tasks: string): void {
    this.#rested(threadId, { status: 'failed', error: `It was waiting on its background work (${tasks}), which ${how}. Its last answer was a checkpoint, not its result.` });
  }

  /** Its agent was stopped while the step rested on its checkpoint: it reads stopped, as one stopped mid-turn does. */
  stepStopped(threadId: string): void {
    if (threadActive(this.#core.journal.getThread(threadId)?.status ?? 'idle')) return;
    this.#rested(threadId, { status: 'stopped', error: 'Stopped' });
  }

  /** Ends a step still running between turns, once: its worktree settles and the run moves on. */
  #rested(threadId: string, end: { status: 'failed' | 'stopped'; error: string }): void {
    const entry = this.#stepOf.get(threadId);
    if (!entry || this.#closed || this.#core.threads.handoff.active) return;
    let ended = false;
    this.#mutate(entry.runId, run => {
      const inst = workflowInstance(run, entry.key);
      // A Stop records the run stopped before it ends that work.
      if (run.status === 'stopped' || !inst || inst.status !== 'running' || inst.threadId !== threadId) return false;
      Object.assign(inst, { ...end, finishedAt: Date.now() });
      ended = true;
    });
    if (ended) this.#ended(entry, threadId);
  }

  /**
   * A turn started in a step's conversation that the run did not launch: the
   * user or the parent agent sent the step back to work after a stop, a
   * failure or a restart. The run takes that turn as the step's attempt, so
   * its answer counts, instead of leaving the step failed beside it. A step
   * that finished, or a run that was stopped or finished, is left alone.
   */
  #adopt(turn: Turn): void {
    if (turn.execution?.operation === 'compact' || turn.execution?.operation === 'keepalive') return;
    const entry = this.#stepOf.get(turn.threadId);
    if (!entry) return;
    let adopted = false;
    this.#mutate(entry.runId, run => {
      if (run.status !== 'running' && run.status !== 'paused' && run.status !== 'failed') return false;
      const node = run.nodes.find(n => n.instances.some(i => i.key === entry.key));
      const inst = node?.instances.find(i => i.key === entry.key);
      if (!node || !inst || inst.threadId !== turn.threadId) return false;
      // Waiting with its thread set and no correction: cut by a restart, not yet launched again.
      const cut = inst.status === 'waiting' && !inst.outputCorrection && inst.error === INTERRUPTED;
      if (!cut && (!broken(inst.status) || inst.error === NOT_STARTED)) return false;
      const now = Date.now();
      Object.assign(inst, { status: 'running', error: null, result: null, output: null, finishedAt: null, startedAt: inst.startedAt ?? now });
      Object.assign(node, { status: 'running', error: null, finishedAt: null });
      // The steps that never started because this one failed wait for it again.
      for (const other of run.nodes) for (const waiting of other.instances) {
        if (waiting.status === 'stopped' && waiting.error === NOT_STARTED) Object.assign(waiting, { status: 'waiting', error: null, finishedAt: null });
      }
      for (const other of run.nodes) if (other !== node && broken(other.status) && other.instances.some(i => i.status === 'waiting')) Object.assign(other, { status: 'running', error: null, finishedAt: null });
      if (run.status === 'failed') Object.assign(run, { status: 'running', error: null, finishedAt: null, delivered: false, deliveryError: null });
      adopted = true;
    });
    if (adopted) this.#core.log('info', `workflow ${entry.runId}: step ${entry.key} took turn ${turn.id}, started in its conversation`);
  }

  #later(run: () => void): void {
    const timer = setTimeout(() => this.#core.journal.unattended.run('workflows', () => { if (!this.#closed) run(); }), 0);
    timer.unref?.();
  }

  output(threadId: string, value: unknown): { runId: string; step: string } {
    const entry = this.#stepOf.get(threadId);
    if (!entry) throw refused('boite workflow output works only inside a workflow step');
    const run = this.#load(entry.runId)!;
    const inst = workflowInstance(run, entry.key);
    if (!inst || inst.status !== 'running' || inst.threadId !== threadId) throw refused(`step ${entry.key} is not running`);
    const shape: WorkflowShape | undefined = run.plan.steps.find(s => s.id === entry.key.split('#')[0])?.output;
    const mismatch = (shape === undefined ? null : shapeMismatch(value, shape)) ?? tooLong(value);
    if (mismatch) throw invalidParams(`${mismatch}${shape === undefined ? '' : `; expected shape ${JSON.stringify(shape)}`}`);
    inst.output = value;
    this.#save(run);
    return { runId: run.id, step: entry.key };
  }

  /** Hands the result to the root as one turn once it is idle; its next finished turn retries. */
  #deliver(runId: string): void {
    const run = this.#closed ? null : this.#load(runId);
    if (!run || run.delivered || (run.status !== 'done' && run.status !== 'failed')) return;
    const root = this.#core.journal.getThread(run.rootThreadId);
    if (!root || root.archived) {
      this.#mutate(run.id, current => { current.delivered = true; });
      return;
    }
    if (threadActive(root.status)) { this.#core.threads.cacheKeepalive.yieldTo(root.id); return; }
    const display = `Workflow "${run.name}" ${run.status === 'done' ? 'finished' : 'failed'}`;
    try {
      this.#core.threads.startTurn(root.id, { prompt: runSummary(run), display }, { kind: 'delegation', workflowSummary: true }, { persistAdmission: () => {
        // Commit the delivery with its turn so a restarted core cannot admit it twice.
        const accepted = { ...run, delivered: true, deliveryError: null };
        this.#write(accepted);
        return () => this.#published(accepted);
      } });
    } catch (error) {
      if (journalLocked(error)) return this.#later(() => this.#deliver(run.id));
      // Said on the run, so the panel shows why the summary is held rather than waiting in silence.
      const reason = messageOf(error);
      // A persistent agent that is paused or out of budget gets the summary once it may run.
      if (isAgentHeld(error)) this.#core.agentRuntime.whenAdmitted(root.id, `workflow:${run.id}`, () => this.#deliver(run.id));
      this.#core.log('warn', `workflow ${run.id} result not delivered: ${reason}`);
      this.#mutate(run.id, current => current.delivered || current.deliveryError === reason ? false : void (current.deliveryError = reason));
    }
  }

  /**
   * What the root must hear while the run goes on, told once it is idle (its next finished turn retries):
   * the steps that failed first, then the checkpoints that hold steps for it, one turn each.
   */
  #notice(runId: string): void {
    const run = this.#closed ? null : this.#load(runId);
    if (!run) return;
    const failed = unnoticed(run), held = failed.length ? [] : unnoticedCheckpoints(run);
    const root = failed.length || held.length ? this.#core.journal.getThread(run.rootThreadId) : null;
    if (!root || root.archived || threadActive(root.status)) return;
    const notice = failed.length ? failureNotice(run, failed) : checkpointNotice(run, held);
    const what = failed.length ? 'failure' : 'checkpoint';
    try {
      this.#core.threads.startTurn(root.id, { prompt: notice.prompt, display: notice.display }, { kind: 'delegation' }, { persistAdmission: () => {
        // As the summary's: a write that failed after the turn was queued would send the notice again.
        if (failed.length) run.failuresNoticed = [...run.failuresNoticed ?? [], ...notice.keys];
        else run.checkpointsNoticed = [...run.checkpointsNoticed ?? [], ...notice.keys];
        this.#write(run);
        return () => this.#published(run);
      } });
    } catch (error) {
      if (journalLocked(error)) return this.#later(() => this.#notice(run.id));
      if (isAgentHeld(error)) this.#core.agentRuntime.whenAdmitted(root.id, `workflow-${what}s:${run.id}`, () => this.#notice(run.id));
      this.#core.log('warn', `workflow ${run.id} ${what} not told to ${root.id}: ${messageOf(error)}`);
    }
  }

  /** A held summary goes again once the owner resumes the team. */
  #redeliver(rootId: string): void {
    if (!this.#undelivered.has(rootId)) return;
    const config = this.#core.delegation.config(rootId);
    if (config.enabled && config.paused) return;
    const held = this.#runsWhere("root_id = ? AND status IN ('done', 'failed', 'paused') AND json_extract(data, '$.delivered') = 0", rootId)
      .filter(run => run.status === 'paused' ? workflowComplete(run) : run.deliveryError != null);
    if (held.length) this.#later(() => { for (const run of held) this.#settle(run.id); });
  }

  // -- control -----------------------------------------------------------------

  control(params: RpcParams<'workflows.control'>, principal: Principal): WorkflowRun {
    const run = this.#own(params.threadId, params.runId, principal);
    if (params.action === 'stop') {
      if (run.status !== 'running' && run.status !== 'paused') throw refused(`the run is ${run.status} already`);
      this.#stop(run, 'Stopped');
      return this.#view(this.#load(run.id)!);
    }
    this.#save(controlled(this.#core, run, params, principal, Date.now()));
    this.#advance(run.id);
    // Work that completed while the run was paused asked nothing then: its steps are asked now.
    const current = this.#load(run.id)!;
    if (current.status === 'running') for (const node of current.nodes) for (const inst of node.instances) {
      const tasks = inst.status === 'running' && inst.threadId ? unwoken(this.#core, inst.threadId) : null;
      if (tasks !== null) this.unwoken(inst.threadId!, tasks);
    }
    return this.#view(this.#load(run.id)!);
  }

  /** `boite delegate resume`: the root's paused runs this caller may resume and owns; the others stay as they are. */
  resumePaused(rootId: string, principal: Principal): string[] {
    const resumed: string[] = [];
    for (const run of this.#runsWhere("root_id = ? AND status = 'paused'", rootId)) {
      try {
        this.control({ threadId: rootId, runId: run.id, action: 'resume' }, principal);
        resumed.push(run.id);
      } catch (error) {
        this.#core.log('info', `workflow ${run.id} stays paused: ${messageOf(error)}`);
      }
    }
    return resumed;
  }

  /** Once the server listens, resume running steps and hand over results left pending. */
  resumeAfterRestart(): number {
    if (this.#closed || this.#core.journal.isClosed()) return 0;
    const runs = this.#runsWhere("status = 'running'");
    for (const run of runs) this.#advance(run.id);
    for (const run of this.#runsWhere("status = 'paused'")) this.#settle(run.id);
    for (const run of this.#runsWhere("status IN ('done', 'failed') AND json_extract(data, '$.delivered') = 0")) this.#deliver(run.id);
    return runs.length;
  }

  #stop(run: WorkflowRun, reason: string): void {
    const now = Date.now();
    // Record the stop first: the turns stopped below finish into a run that is no longer running.
    this.#mutate(run.id, current => {
      for (const node of current.nodes) {
        for (const inst of node.instances) if (inst.status === 'waiting') {
          Object.assign(inst, { status: 'stopped', error: reason, finishedAt: now });
          delete inst.outputCorrection;
        }
        if (node.status === 'waiting') Object.assign(node, { status: 'stopped', error: reason, finishedAt: now });
      }
      Object.assign(current, { status: 'stopped', error: reason, finishedAt: now, delivered: true });
    });
    this.#compute.stop(run);
    this.#machines.stop(run);
    for (const node of run.nodes) for (const inst of node.instances) {
      if (!inst.threadId || inst.status !== 'running' && inst.status !== 'waiting' || this.#core.scheduler.stop(inst.threadId)) continue;
      // A checkpoint or pending correction has no active turn left to release its checkout.
      this.#core.threads.releaseAgent(inst.threadId);
      this.#ended({ runId: run.id, key: inst.key }, inst.threadId);
    }
    this.#mutate(run.id, current => {
      for (const node of current.nodes) for (const inst of node.instances) if (inst.status === 'running') Object.assign(inst, { status: 'stopped', error: reason, finishedAt: now });
    });
    this.#settleStopped(run.id);
  }

  #settleStopped(runId: string): void {
    this.#mutate(runId, run => {
      for (const node of run.nodes) if (node.status === 'running') {
        const failed = node.instances.find(i => i.status === 'failed');
        Object.assign(node, { status: failed ? 'failed' : node.instances.every(i => i.status === 'done') ? 'done' : 'stopped', finishedAt: Date.now() });
      }
    });
  }

  stopRoot(rootId: string, reason: string): number {
    const runs = this.#runsWhere("root_id = ? AND status IN ('running', 'paused')", rootId);
    for (const run of runs) this.#stop(run, reason);
    return runs.length;
  }

  instructions(threadId: string): string {
    const entry = this.#stepOf.get(threadId);
    if (!entry) return '';
    const run = this.#load(entry.runId);
    if (!run) return '';
    const inst = workflowInstance(run, entry.key);
    if (inst?.threadId !== threadId || ended(inst.status)) return '';
    const shape = run.plan.steps.find(s => s.id === entry.key.split('#')[0])?.output;
    return `\n${stepRole(entry.runId, entry.key, shape !== undefined)}\n`;
  }

  #forget(threadId: string): void {
    this.#undelivered.delete(threadId);
    if (this.#stepOf.delete(threadId)) {
      this.#core.journal.db.query('DELETE FROM workflow_steps WHERE thread_id = ?').run(threadId);
      return;
    }
    const runs = this.#core.journal.db.query('SELECT id FROM workflow_runs WHERE root_id = ?').all(threadId) as { id: string }[];
    if (!runs.length) return;
    this.#core.journal.db.transaction(() => {
      for (const { id } of runs) {
        for (const row of this.#core.journal.db.query('SELECT thread_id FROM workflow_steps WHERE run_id = ?').all(id) as { thread_id: string }[]) this.#stepOf.delete(row.thread_id);
        this.#core.journal.db.query('DELETE FROM workflow_steps WHERE run_id = ?').run(id);
        this.#core.journal.db.query('DELETE FROM workflow_requests WHERE run_id = ?').run(id);
      }
      this.#core.journal.db.query('DELETE FROM workflow_runs WHERE root_id = ?').run(threadId);
    })();
  }

  // -- templates -----------------------------------------------------------------

  templates(threadId: string): WorkflowTemplate[] {
    return listTemplates(this.#core, this.#rootOf(threadId));
  }

  saveTemplate(params: RpcParams<'workflows.templates.save'>, principal: Principal): WorkflowTemplate {
    return saveTemplate(this.#core, this.#rootOf(params.threadId), params, principal);
  }

  removeTemplate(threadId: string, templateId: string): { removed: boolean } {
    return removeTemplate(this.#core, this.#rootOf(threadId), templateId);
  }

  beginClose(): void { this.#compute.beginClose(); this.#machines.beginClose(); this.#closed = true; this.#off(); }
  async close(): Promise<void> {this.beginClose(); await Promise.all([this.#compute.close(), this.#machines.close()]);}
}
