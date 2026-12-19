import { withLoad } from './threads/records.ts';
import { activityControls, experimentStartRefusal, threadActive } from '@boite/contracts';
import type { ActivityIteration, ActivityTurn, AgentTask, Attachment, ComposerChoice, GoalReview, MessagePart, RpcParams, ThreadActivity, ThreadSummary, Turn } from '@boite/contracts';
import type { Core } from './core.ts';
import { invalidParams, messageOf, refused } from './errors.ts';
import { isAgentHeld } from './agents/runtime.ts';
import { activityResult, loopCommand, parseVerdict, reviewPrompt } from './activity-prompt.ts';
import { checkAttachmentArray, checkAttachments } from './threads/inputs.ts';
import { assertDriverRunnable } from './drivers/index.ts';
import type { ChildRoute } from './delegation/routes.ts';
import { GoalTracker, modelRead, newChecklist } from './goal-tracker.ts';
import type { ProviderProbe } from './providers/probe.ts';
import { imageInputModel, needsModelDiscovery } from './threads/selection.ts';
import { backgroundWork } from './threads/background-work.ts';
import { unlinkGoalCards } from './todos.ts';
import { autoGoalCode } from './auto-goal-entry.ts';

const empty = (): ThreadActivity => ({ goal: null, loop: null, tasks: [] });
type PendingAttachments = Partial<Record<'goal' | 'loop', Attachment[]>>;
/** How a goal stopped working: met, waiting on the user, or paused by a failed or stopped turn. */
export interface GoalOutcome { threadId: string; outcome: 'complete' | 'blocked' | 'stopped'; text: string }
/** Reviews of a `/goal2` before it stops for the user. */
const GOAL_REVIEW_ROUNDS = 5;
const newReview = (): GoalReview => ({ phase: 'working', maxRounds: GOAL_REVIEW_ROUNDS, reviewerThreadId: null, claimTurnId: null, delivered: 0, verdicts: [] });
/** Completion claims one open checklist item may send back before the review decides alone. */
const CHECKLIST_BOUNCES = 2;
/** Goal turns in a row that end without a completion or blocker claim before the goal pauses itself. */
export const GOAL_TURNS_WITHOUT_CLAIM = 20;
/**
 * How often a goal held by work its agent started looks again. The turn that
 * brings that work's result back reschedules it at once; this only covers
 * work that ends without waking the conversation.
 */
const BACKGROUND_RECHECK_MS = 30_000;
/** The review a reviewer conversation's first turn answers. */
interface ReviewRun { threadId: string; generation: number; round: number }

const composerFollowUpKey = (threadId: string) => `activity-composer-follow-up:${threadId}`;
type ComposerFollowUp = { turnId: string; requestId: string; kind: 'goal' | 'loop' };

/** Activity survives reconnects; a restarted core requires an explicit resume. */
export class ActivityStore {
  readonly #controls = new Map<string, NonNullable<ThreadSummary['activityControls']>>();
  readonly #states = new Map<string, ThreadActivity>();
  readonly #timers = new Map<string, ReturnType<typeof setTimeout>>();
  /** The loop iterations the last undo cut, kept while their messages can still come back. */
  readonly #cutIterations = new Map<string, { loop: NonNullable<ThreadActivity['loop']>; runs: ActivityIteration[]; iterations: number; status: 'active' | 'paused' | 'complete' }>();
  readonly #ownTurns = new Map<string, { kind: 'goal' | 'loop'; generation: number; iteration: number }>();
  readonly #generations = new Map<string, number>();
  readonly #goalListeners = new Set<(event: GoalOutcome) => void>();
  /** Every reviewer conversation of a `/goal2`: delegation treats them as steps it does not own. */
  readonly #reviewers = new Set<string>();
  /** Reviewer conversation to the review its first turn answers, until that turn ends. */
  readonly #reviewing = new Map<string, ReviewRun>();
  /** Goals whose last completion claim the checklist sent back: their next turn says so. */
  readonly #bounced = new Set<string>();
  /** Goal turns since the last claim, start or resume: at `GOAL_TURNS_WITHOUT_CLAIM` the goal pauses. */
  readonly #unclaimed = new Map<string, number>();
  /** Keeps each `/goal2`'s checklist ([goal-tracker](./goal-tracker.ts)). */
  readonly tracker: GoalTracker;
  /** Reads an agent's models before a reviewer starts on one; set by `modules.ts`. */
  #probe: ProviderProbe | null = null;
  /** Goals whose reviewer waits for its agent's models to be read. */
  readonly #readingModels = new Set<string>();
  /** The goal generation and round whose reviewer already had its models read: one read per review. */
  readonly #modelsRead = new Map<string, string>();
  readonly #readingTurnModels = new Set<string>();
  #closed = false;

  /** `threadJsonChecked`: the core validated visible thread JSON just before, with nothing written since. */
  readonly #core: Core;

  constructor(core: Core, threadJsonChecked = false) { this.#core = core;
    if (!threadJsonChecked) core.journal.validateVisibleThreadJson();
    this.tracker = new GoalTracker(core, {
      goal: threadId => this.#states.get(threadId)?.goal ?? null,
      generation: threadId => this.#generations.get(`${threadId}:goal`) ?? 0,
      save: threadId => this.#save(threadId),
      checked: threadId => this.#checklistChecked(threadId),
    });
    const savedThreads = core.journal.db.query(`SELECT threads.id FROM threads JOIN settings ON settings.key = 'activity:' || threads.id
      WHERE threads.id NOT IN (SELECT thread_id FROM thread_deletions) ORDER BY threads.rowid`).all() as { id: string }[];
    for (const thread of savedThreads) {
      const saved = core.journal.getSetting(`activity:${thread.id}`) as ThreadActivity | undefined;
      if (!saved) continue;
      // An automatic goal's first turn still in line runs as the goal's after the restart: with its rules, its claim or blocker counting.
      const first = firstInLine(core, thread.id, saved);
      if (first) this.#ownTurns.set(first, { kind: 'goal', generation: 0, iteration: 1 });
      let changed = !first && pauseActivity(saved, RESTARTED);
      const review = saved.goal?.review;
      for (const verdict of review?.verdicts ?? []) this.#reviewers.add(verdict.threadId);
      // The interrupted review is not adopted: resuming starts a fresh one.
      if (review?.reviewerThreadId) { this.#reviewers.add(review.reviewerThreadId); review.reviewerThreadId = null; changed = true; }
      if (saved.goal?.checklist && this.tracker.adopt(thread.id, saved.goal.checklist)) changed = true;
      for (const run of saved.loop?.history ?? []) {
        if (run.status !== 'running') continue;
        const turn = core.journal.getTurn(run.turnId);
        if (turn?.threadId === thread.id && core.threads.handoff.requeues(turn)) {
          this.#ownTurns.set(turn.id, { kind: 'loop', generation: 0, iteration: run.iteration });
          continue;
        }
        run.status = 'error'; run.summary = 'Core restarted before this iteration finished.'; run.finishedAt = Date.now(); changed = true;
      }
      this.#states.set(thread.id, saved);
      const controls = activityControls(saved);
      if (controls) this.#controls.set(thread.id, controls);
      if (changed) this.#save(thread.id);
    }
    core.bus.onAny((name, payload) => {
      if (this.#closed) return;
      if (name === 'turn.finished') this.#finished(payload as Turn);
      if (name === 'message.part') {
        const event = payload as { threadId: string; part: MessagePart };
        this.#observeTool(event.threadId, event.part);
      }
    });
    // An archive or removal that rolls back pauses, stops and forgets nothing.
    core.bus.onCommitted((name, payload) => {
      if (this.#closed) return;
      if (name === 'thread.updated') {
        const thread = payload as { id: string; archived: boolean };
        if (thread.archived) this.pauseAll(thread.id);
      }
      if (name === 'message.truncated' || name === 'message.restored') this.#followRewind((payload as { threadId: string }).threadId);
      if (name === 'thread.removed' && !(payload as { undoable?: boolean }).undoable) {
        const { threadId } = payload as { threadId: string };
        const review = this.#reviewing.get(threadId);
        if (review) this.#reviewEnded(review, threadId, 'The reviewer conversation was removed. Resume to review again.');
        for (const [reviewer, run] of this.#reviewing) if (run.threadId === threadId) this.#reviewing.delete(reviewer);
        this.#reviewers.delete(threadId);
        this.tracker.removed(threadId);
        this.#bounced.delete(threadId);
        this.#readingModels.delete(threadId);
        this.#modelsRead.delete(threadId);
        this.#clearTimer(threadId);
        this.#states.delete(threadId);
        this.#controls.delete(threadId);
        core.journal.deleteSetting(composerFollowUpKey(threadId));
        core.journal.deleteSetting(`activity:${threadId}`);
        core.journal.deleteSetting(`activity-input:${threadId}`);
        core.journal.deleteSetting(`activity:shared:${threadId}`);
        core.journal.deleteSetting(`auto-goal:${threadId}`);
      }
    });
  }

  /** How reviewers and checklist trackers read an agent's models before starting on one. */
  useProbe(probe: ProviderProbe): void { this.#probe = probe; this.tracker.useProbe(probe); }

  /** Called after the goal's new state is saved. Returns the unsubscribe. */
  onGoal(listener: (event: GoalOutcome) => void): () => void {
    this.#goalListeners.add(listener);
    return () => { this.#goalListeners.delete(listener); };
  }

  #goalEnded(event: GoalOutcome): void {
    for (const listener of this.#goalListeners) {
      try { listener(event); } catch (error) { this.#core.log('warn', `goal outcome listener: ${error instanceof Error ? error.message : String(error)}`); }
    }
  }

  /** Pause after a failed or stopped turn, and tell observers when that stopped an active goal. */
  #stop(threadId: string, error: string): void {
    const active = this.#states.get(threadId)?.goal?.status === 'active';
    // A stop the shutdown caused is read once the core is back: it says so, not that the core is stopping.
    if (this.#closed || this.#core.stopping) error = RESTARTED;
    this.pauseAll(threadId, error);
    if (active) this.#goalEnded({ threadId, outcome: 'stopped', text: error });
  }

  controls(threadId: string) { return this.#controls.get(threadId) ?? null; }

  get(threadId: string): ThreadActivity { return structuredClone(this.#states.get(threadId) ?? empty()); }

  /** A `/goal2` reviewer: its answers go to the goal, never to the parent as mail. */
  ownsReviewer(threadId: string): boolean { return this.#reviewers.has(threadId); }

  /** A `/goal2` checklist's tracker: its answers go to the checklist, never to the parent as mail. */
  ownsTracker(threadId: string): boolean { return this.tracker.owns(threadId); }

  /** A message of the user on a thread whose `/goal2` runs: its checklist may change. */
  userMessage(threadId: string, text: string): void {
    const goal = this.#states.get(threadId)?.goal;
    if (goal?.checklist && goal.status !== 'complete') this.tracker.message(threadId, text);
  }

  /** A goal or a loop not finished yet, paused included: an automatic goal never replaces it. */
  busy(threadId: string): boolean {
    const state = this.#states.get(threadId);
    return [state?.goal, state?.loop].some(item => item && item.status !== 'complete');
  }

  /**
   * An automatic goal (`auto-goal.ts`): the user's message becomes a
   * reviewed goal's objective. False, and nothing changes, when it cannot start.
   */
  autoGoal(threadId: string, turnId: string, messageId: string, objective: string, executionChoice?: ComposerChoice): boolean {
    if (this.#core.settings.get().autoGoals !== true) return false;
    return autoGoalCode()?.autoGoal(this.#core, this, threadId, turnId, messageId, objective, executionChoice) ?? false;
  }

  /** `boite goal track`: an automatic goal on the user's last prompt. */
  track(threadId: string): ThreadActivity {
    const unavailable = experimentStartRefusal('auto-goal', this.#core.version);
    if (unavailable !== null) throw refused(unavailable, { reason: 'experiment-off' });
    const code = autoGoalCode();
    if (!code) throw refused('automatic goals are not in this build', { reason: 'experiment-off' });
    return code.track(this.#core, this, threadId);
  }

  /** The goal just set takes the turn still under way as its first run: its claim or blocker counts, and no second run starts before them. */
  takeFirstTurn(threadId: string, turnId: string): void {
    this.#ownTurns.set(turnId, { kind: 'goal', generation: this.#generations.get(`${threadId}:goal`) ?? 0, iteration: 1 });
    this.#states.get(threadId)!.goal!.iterations = 1;
    this.#save(threadId);
  }

  /** A user's turn an automatic goal took as its first: the agent hears the goal's rules on it. */
  autoGoalTurn(turnId: string): boolean { return this.#ownTurns.get(turnId)?.kind === 'goal'; }

  /** The interrupted child waits for this specific admitted activity to start. */
  composerFollowUp(threadId: string): ComposerFollowUp | undefined {
    const state = this.#states.get(threadId);
    if (!state?.goal && !state?.loop) return undefined;
    const followUp = this.#core.journal.getSetting(composerFollowUpKey(threadId)) as ComposerFollowUp | undefined;
    const item = followUp && state[followUp.kind];
    return item && item.status !== 'complete' ? followUp : undefined;
  }

  #releaseComposerFollowUp(threadId: string): void {
    this.#core.journal.deleteSetting(composerFollowUpKey(threadId));
    this.#core.bus.whenCommitted(() => this.#core.delegation.composerQueueEmptied(threadId));
  }

  set(params: RpcParams<'threads.activity.set'>, sharedClaim?: {sharedProjectId: string; cardId: string; claimId: string}, executionChoice?: ComposerChoice, auto = false, followUp?: Omit<ComposerFollowUp, 'kind'>): ThreadActivity {
    const thread = this.#core.journal.getThread(params.threadId);
    if (!thread || thread.archived) throw refused('activity requires an existing, unarchived thread');
    const attachments = params.attachments ?? [];
    checkAttachmentArray(attachments);
    if (attachments.length) {
      // The goal or loop runs on the composer's choice when one came with it, as a sent turn would.
      const runs = executionChoice ?? thread;
      const provider = this.#core.providers.require(runs.providerId);
      // On the thread's own account, a turn resumes its session and the model pi restores there; any account starts in its folder.
      const session = runs.providerId === thread.providerId && runs.accountId === thread.accountId ? { id: thread.id, sessionId: thread.sessionId } : {};
      checkAttachments(attachments, provider, () => imageInputModel(this.#core, provider, { ...runs, cwd: thread.cwd, runsIn: thread.id, ...session }));
    }
    if (attachments.length && Number(!!params.goal) + Number(!!params.loop) !== 1) throw invalidParams('attachments require exactly one new goal or loop');
    const state = this.get(params.threadId);
    const waiting = this.composerFollowUp(params.threadId);
    if (params.goal !== undefined) {
      if (params.goal !== null && (typeof params.goal.objective !== 'string' || !params.goal.objective.trim())) throw invalidParams('goal.objective must be non-empty text');
      if (params.goal && params.goal.review !== undefined && typeof params.goal.review !== 'boolean') throw invalidParams('goal.review must be a boolean');
      if (params.goal?.onlyIfMissing !== undefined && typeof params.goal.onlyIfMissing !== 'boolean') throw invalidParams('goal.onlyIfMissing must be a boolean');
      if (params.goal?.onlyIfMissing && state.goal) throw refused('This conversation already has a goal. Open it to review the goal.');
      if (params.goal?.review && thread.parentThreadId) throw refused('a reviewed goal starts reviewer conversations; start it in a top-level thread');
      this.#stopReview(params.threadId);
      this.#bounced.delete(params.threadId);
      this.#unclaimed.delete(params.threadId);
      // A goal that replaces an automatic one leaves its card in To do, linked to nothing.
      if (state.goal?.auto) unlinkGoalCards(this.#core, params.threadId);
      state.goal = params.goal === null ? null : { objective: auto ? params.goal.objective : params.goal.objective.trim(), status: 'active', iterations: 0, error: null, ...(params.goal.review ? { review: newReview(), checklist: newChecklist() } : {}), ...(auto ? { auto: true as const } : {}) };
      // This second argument is core-only. An ordinary RPC goal replacement cannot inherit another claim's stop authority.
      if (sharedClaim && params.goal) this.#core.journal.setSetting(`activity:shared:${params.threadId}`, sharedClaim);
      else this.#core.journal.deleteSetting(`activity:shared:${params.threadId}`);
    }
    if (params.loop !== undefined) {
      if (params.loop !== null) validateLoop(params.loop);
      state.loop = params.loop === null ? null : { prompt: params.loop.prompt.trim(), intervalMs: params.loop.intervalMs, maxIterations: params.loop.maxIterations ?? null, status: 'active', iterations: 0, nextRunAt: Date.now(), error: null, history: [] };
    }
    const pending = this.#pendingAttachments(params.threadId);
    const choices = (this.#core.journal.getSetting(`activity-choice:${params.threadId}`) as Partial<Record<'goal' | 'loop', ComposerChoice>> | undefined) ?? {};
    for (const kind of ['goal', 'loop'] as const) if (params[kind] !== undefined) {
      const key = `${params.threadId}:${kind}`;
      this.#generations.set(key, (this.#generations.get(key) ?? 0) + 1);
      if (params[kind] && attachments.length) pending[kind] = structuredClone(attachments);
      else delete pending[kind];
      if (params[kind] && executionChoice) choices[kind] = executionChoice;
      else delete choices[kind];
    }
    if (Object.keys(choices).length) this.#core.journal.setSetting(`activity-choice:${params.threadId}`, choices);
    else this.#core.journal.deleteSetting(`activity-choice:${params.threadId}`);
    this.#saveAttachments(params.threadId, pending);
    this.#states.set(params.threadId, state);
    if (followUp) this.#core.journal.setSetting(composerFollowUpKey(params.threadId), { ...followUp, kind: params.loop ? 'loop' : 'goal' });
    // Editing a pending activity keeps its place as the child's next instruction.
    else if (waiting && params[waiting.kind] === null) this.#releaseComposerFollowUp(params.threadId);
    this.#save(params.threadId);
    if (params.goal !== undefined) {
      if (state.goal?.checklist) this.tracker.begin(params.threadId);
      else this.tracker.stop(params.threadId);
    }
    this.#schedule(params.threadId, 0);
    return this.get(params.threadId);
  }

  control(params: RpcParams<'threads.activity.control'>): ThreadActivity {
    if (!['goal', 'loop'].includes(params.kind) || !['pause', 'resume', 'remove', 'complete'].includes(params.action)) throw invalidParams('activity kind or action is invalid');
    const thread = this.#core.journal.getThread(params.threadId);
    if (!thread) throw refused('activity requires an existing thread');
    if (params.action === 'resume' && thread.archived) throw refused('cannot resume activity on an archived thread');
    const state = this.get(params.threadId);
    const item = state[params.kind];
    const waiting = this.composerFollowUp(params.threadId);
    if (!item) throw refused(`this thread has no ${params.kind}`);
    if (params.action === 'resume' && params.kind === 'loop' && state.loop?.maxIterations && state.loop.iterations >= state.loop.maxIterations) throw refused('this loop has finished all its iterations; start a new loop');
    if (params.action === 'complete' && params.kind !== 'goal') throw invalidParams('only a goal can be completed');
    // A finished loop cannot resume, so pausing it would leave it stuck on `paused`.
    if (params.action === 'pause' && item.status === 'complete') throw refused(`this ${params.kind} is complete; there is nothing to pause`);
    // Paused, removed or finished by hand, a goal stops paying for its review.
    if (params.kind === 'goal' && params.action !== 'resume') this.#stopReview(params.threadId);
    if (params.kind === 'goal') this.#unclaimed.delete(params.threadId);
    // A removed automatic goal leaves its card in To do, linked to nothing.
    if (params.action === 'remove' && params.kind === 'goal' && state.goal?.auto) unlinkGoalCards(this.#core, params.threadId);
    if (params.action === 'remove') state[params.kind] = null;
    else if (params.action === 'complete' && state.goal) {
      state.goal.status = 'complete'; delete state.goal.blocked;
      if (state.goal.review) Object.assign(state.goal.review, { phase: 'working', reviewerThreadId: null });
    }
    else { item.status = params.action === 'resume' ? 'active' : 'paused'; item.error = null; if (params.kind === 'goal' && state.goal) { state.goal.dismissed = false; delete state.goal.blocked; } }
    if (params.action === 'remove' || params.action === 'complete') {
      const key = `${params.threadId}:${params.kind}`;
      // Removed, a goal or loop also stops the turn it started that still runs or waits: no iteration lands after it.
      const generation = this.#generations.get(key) ?? 0;
      const target = this.#core.scheduler.stopTarget(params.threadId);
      const own = target === undefined ? undefined : this.#ownTurns.get(target);
      // Bumped first: stopping can settle a queued turn at once, and its end must read as removed.
      this.#generations.set(key, generation + 1);
      if (params.action === 'remove' && own?.kind === params.kind && own.generation === generation) {
        this.#core.threads.handoff.recordUserStop(target!);
        this.#core.scheduler.stop(params.threadId);
      }
      const pending = this.#pendingAttachments(params.threadId);
      delete pending[params.kind];
      this.#saveAttachments(params.threadId, pending);
    }
    if (state.loop && state.loop.status !== 'active') state.loop.nextRunAt = null;
    if (params.kind === 'loop' && params.action === 'resume' && state.loop) state.loop.nextRunAt = Date.now();
    this.#install(params.threadId, state);
    // A paused goal's checklist still follows the conversation; a removed or finished one stops, on the state just stored.
    if (params.kind === 'goal' && (params.action === 'remove' || params.action === 'complete')) { this.tracker.stop(params.threadId); this.#bounced.delete(params.threadId); }
    this.#save(params.threadId);
    if ((params.action === 'remove' || params.action === 'complete') && waiting?.kind === params.kind) this.#releaseComposerFollowUp(params.threadId);
    this.#schedule(params.threadId, 0);
    return this.get(params.threadId);
  }

  tasks(threadId: string, tasks: AgentTask[]): void {
    const state = this.get(threadId);
    if (tasks.some(task => task.status !== 'completed' || !state.tasks.some(old => old.id === task.id && old.text === task.text))) state.tasksDismissed = false;
    state.tasks = tasks;
    this.#install(threadId, state);
    this.#save(threadId);
  }

  /**
   * A new user request retires the finished overlay without deleting its
   * history, and answers a blocked goal: the goal resumes after that turn.
   */
  userPrompt(threadId: string, answers = true): void {
    this.prepareUserPrompt(threadId, answers)?.();
  }

  /** Write the dismissal row in the caller's transaction; apply memory and notify after commit. */
  prepareUserPrompt(threadId: string, answers = true): (() => void) | undefined {
    const previous = this.#states.get(threadId);
    if (!previous) return;
    const state = { ...previous, goal: previous.goal ? { ...previous.goal } : null };
    let changed = false;
    if (state.tasks.length && state.tasks.every(task => task.status === 'completed') && !state.tasksDismissed) { state.tasksDismissed = true; changed = true; }
    if (state.goal?.status === 'complete' && !state.goal.dismissed) { state.goal.dismissed = true; changed = true; }
    // The reply turn runs first; its `turn.finished` schedules the next goal turn.
    // A native command such as `/cost` is not an answer.
    if (answers && state.goal?.status === 'paused' && state.goal.blocked) { state.goal.status = 'active'; state.goal.error = null; delete state.goal.blocked; changed = true; }
    if (!changed) return;
    this.#core.journal.setSetting(`activity:${threadId}`, state);
    return () => {
      this.#states.set(threadId, state);
      this.#publish(threadId, this.get(threadId));
    };
  }

  #observeTool(threadId: string, part: MessagePart): void {
    if (part.type !== 'tool' || part.status !== 'done' || !part.input || typeof part.input !== 'object') return;
    const input = part.input as Record<string, unknown>;
    if (/^(?:TodoWrite|write_todos|update_plan|functions[.]update_plan)$/i.test(part.name)) {
      const items = input.todos ?? input.plan;
      if (Array.isArray(items)) this.tasks(threadId, normalizeTasks(items));
    }
    if (/^(?:TaskCreate|TaskUpdate)$/i.test(part.name)) {
      const state = this.get(threadId);
      let createdId: string | null = null;
      if (part.name.toLowerCase() === 'taskcreate') {
        createdId = createdTaskId(part.output);
        if (!createdId) return;
      }
      const id = String(input.taskId ?? createdId);
      const old = state.tasks.find((task) => task.id === id);
      const text = typeof input.subject === 'string' ? input.subject : old?.text;
      if (!text) return;
      const task = { id, text, status: taskStatus(input.status ?? old?.status) };
      state.tasks = [...state.tasks.filter((entry) => entry.id !== id), task];
      this.tasks(threadId, state.tasks);
    }
  }

  #finished(turn: Turn): void {
    const review = this.#reviewing.get(turn.threadId);
    if (review) { this.#reviewFinished(turn, review); return; }
    if (this.tracker.finished(turn)) return;
    const owned = this.#ownTurns.get(turn.id);
    this.#ownTurns.delete(turn.id);
    const state = this.#states.get(turn.threadId);
    // Every finished turn of the conversation, the user's included: the goal's next turn waits for this check.
    if (turn.status === 'done' && !turn.execution?.operation && state?.goal?.checklist && state.goal.status !== 'complete') this.tracker.turnEnded(turn.threadId, turn.id);
    const current = owned && owned.generation === (this.#generations.get(`${turn.threadId}:${owned.kind}`) ?? 0);
    if (current && owned.kind === 'loop' && state?.loop) {
      const run = state.loop.history?.find(run => run.turnId === turn.id);
      if (run) {
        run.status = turn.status === 'done' ? 'done' : turn.status === 'stopped' ? 'stopped' : 'error';
        run.finishedAt = turn.finishedAt ?? Date.now();
        run.summary = this.#answer(turn).slice(0, 4000) || turn.error || '';
      }
      if (turn.status === 'done' && state.loop.maxIterations && state.loop.iterations >= state.loop.maxIterations) { state.loop.status = 'complete'; state.loop.nextRunAt = null; }
      else if (state.loop.status === 'active') state.loop.nextRunAt = Date.now() + state.loop.intervalMs;
      this.#save(turn.threadId);
    }
    // The core's own housekeeping turns (a compaction, a cache ping, a coordination
    // wake) are not the conversation's work: one of them failing pauses no goal or
    // loop, as `AutoContinues.#eligible` already holds for automatic resumes.
    const operation = turn.execution?.operation;
    const housekeeping = operation === 'compact' || operation === 'keepalive' || operation === 'coordination';
    if (turn.status !== 'done' && !housekeeping && (!owned || current)) { this.#stop(turn.threadId, turn.error ?? 'Turn stopped. Resume to continue.'); return; }
    if (!state) return;
    if (owned?.kind === 'goal' && current && state.goal?.status === 'active') {
      const signal = this.#goalResult(turn);
      // Clients that know `blocked` show their own words; the error serves older ones.
      const reviewed = state.goal.review;
      if (signal === 'blocked') { state.goal.status = 'paused'; state.goal.blocked = true; state.goal.error = 'The agent reported a blocker. Reply to resume.'; this.#save(turn.threadId); }
      // A reviewed goal's completion is a claim; the scheduled run starts its review.
      else if (signal === 'complete' && reviewed) { Object.assign(reviewed, { phase: 'reviewing', claimTurnId: turn.id }); this.#save(turn.threadId); }
      else if (signal === 'complete') { state.goal.status = 'complete'; this.#save(turn.threadId); }
      if (signal && !(signal === 'complete' && reviewed) && this.#goalListeners.size) this.#goalEnded({ threadId: turn.threadId, outcome: signal, text: this.#answer(turn) });
      // An agent that never claims would otherwise take turn after turn without end.
      const unclaimed = signal ? 0 : (this.#unclaimed.get(turn.threadId) ?? 0) + 1;
      this.#unclaimed.set(turn.threadId, unclaimed);
      if (unclaimed >= GOAL_TURNS_WITHOUT_CLAIM) {
        const error = `Paused after ${GOAL_TURNS_WITHOUT_CLAIM} turns without a completion claim. Resume to continue.`;
        Object.assign(state.goal, { status: 'paused', error });
        this.#unclaimed.delete(turn.threadId);
        this.#save(turn.threadId);
        this.#goalEnded({ threadId: turn.threadId, outcome: 'stopped', text: error });
      }
    }
    // Let the scheduler release its running slot and clients submit queued user input first.
    this.#schedule(turn.threadId, 250);
  }

  /** The turn's assistant text without goal markers. */
  #answer(turn: Pick<Turn, 'threadId' | 'id'>): string {
    return activityResult(Array.from(this.#core.journal.walkTurnMessages(turn.threadId, turn.id, { blobs: false })).filter(message => message.role === 'assistant').flatMap(message => message.parts.filter(part => part.type === 'text').map(part => part.text)).join('\n'));
  }

  #goalResult(turn: Turn): 'complete' | 'blocked' | null {
    let result: 'complete' | null = null;
    for (const message of this.#core.journal.walkTurnMessages(turn.threadId, turn.id, { blobs: false })) {
      if (message.role !== 'assistant') continue;
      for (const part of message.parts) {
        if (part.type !== 'text') continue;
        const signal = goalSignal(part.text);
        if (signal === 'blocked') return signal;
        if (signal === 'complete') result = signal;
      }
    }
    return result;
  }

  #run(threadId: string, discovered?: string): void {
    if (this.#closed || this.#readingTurnModels.has(threadId)) return;
    const thread = this.#core.journal.getThread(threadId);
    const state = this.#states.get(threadId);
    if (!thread || !state || thread.archived) return;
    if (threadActive(thread.status)) return;
    const kind = state.loop?.status === 'active' && (state.loop.nextRunAt ?? 0) <= Date.now() ? 'loop' : state.goal?.status === 'active' ? 'goal' : null;
    if (!kind) {
      if (state.loop?.status === 'active') this.#schedule(threadId, Math.max(0, (state.loop.nextRunAt ?? Date.now()) - Date.now()));
      return;
    }
    const review = kind === 'goal' ? state.goal!.review : undefined;
    // The checklist's check of the last turn decides what the next turn hears, or whether a claim goes back.
    if (kind === 'goal' && this.tracker.holds(threadId)) return;
    if (review?.phase === 'reviewing') { this.#startReview(threadId, thread); return; }
    // While its subagents or a workflow run, a goal turn past its first could only say they still run: the goal waits,
    // and the turn that brings their result back schedules the next run (`#finished`). The agent's own tasks may be a
    // server that runs for hours, so they hold nothing.
    if (kind === 'goal' && state.goal!.iterations > 0 && backgroundWork(this.#core, threadId, { ownTasks: false, skip: child => this.#reviewers.has(child) || this.tracker.owns(child) })) {
      // An active loop keeps its own time: the look comes at the nearer of the two.
      const loopDue = state.loop?.status === 'active' && state.loop.nextRunAt !== null ? Math.max(0, state.loop.nextRunAt - Date.now()) : Infinity;
      this.#schedule(threadId, Math.min(BACKGROUND_RECHECK_MS, loopDue));
      return;
    }
    const last = review?.verdicts.at(-1);
    // Only the first turn after a review carries its findings; later ones have them in the history.
    const feedback = review && last && last.verdict !== 'pass' && review.delivered < review.verdicts.length ? { round: last.round, feedback: last.summary } : undefined;
    const list = kind === 'goal' ? state.goal!.checklist : undefined;
    const prompt = kind === 'goal' ? `/${review ? 'goal-reviewed' : kind} ${state.goal!.objective}` : loopCommand(state.loop!);
    const iteration = state[kind]!.iterations + 1;
    try {
      const pending = this.#pendingAttachments(threadId);
      const choice = (this.#core.journal.getSetting(`activity-choice:${threadId}`) as Partial<Record<'goal' | 'loop', ComposerChoice>> | undefined)?.[kind];
      const provider = choice ? this.#core.providers.require(choice.providerId) : null;
      const generation = this.#generations.get(`${threadId}:${kind}`) ?? 0;
      const attempt = JSON.stringify([kind, generation, choice]);
      if (choice && this.#probe && provider && discovered !== attempt && needsModelDiscovery(provider, choice.accountId, choice.model, choice.effort, choice.speed ?? null)) {
        const read = this.#probe({ providerId: choice.providerId, accountId: choice.accountId, ...(provider.protocol === 'acp' && choice.model !== null && choice.effort !== null ? { model: choice.model } : {}) });
        this.#readingTurnModels.add(threadId);
        void read.then(() => {
          this.#readingTurnModels.delete(threadId);
          // Validate this attempt once, even when the target read has no effort
          // metadata. A changed activity still discovers its own selection.
          this.#run(threadId, attempt);
        }, error => {
          this.#readingTurnModels.delete(threadId);
          if (this.#closed || !this.#core.journal.getThread(threadId)) return;
          if (generation === (this.#generations.get(`${threadId}:${kind}`) ?? 0) && this.#states.get(threadId)?.[kind]?.status === 'active') this.#stop(threadId, messageOf(error));
          else this.#schedule(threadId, 0);
        });
        return;
      }
      const checklist = list?.items.length ? { open: list.items.filter(item => item.status === 'open').map(item => item.text), bounced: this.#bounced.delete(threadId) } : undefined;
      const turnActivity: ActivityTurn = { kind, iteration, ...(feedback ? { review: feedback } : {}), ...(checklist ? { checklist } : {}) };
      const followUp = this.composerFollowUp(threadId);
      const requestId = followUp?.kind === kind ? followUp.requestId : undefined;
      const turn = this.#core.threads.startTurn(threadId, { prompt, attachments: pending[kind] ?? [] }, { kind: 'goal', activity: turnActivity, requestId }, {
        choice,
        ...(requestId ? { persistAdmission: () => {
          this.#core.journal.deleteSetting(composerFollowUpKey(threadId));
          return () => {};
        } } : {}),
      });
      delete pending[kind];
      this.#saveAttachments(threadId, pending);
      this.#ownTurns.set(turn.id, { kind, generation: this.#generations.get(`${threadId}:${kind}`) ?? 0, iteration });
      // Drivers may synchronously report tasks while startTurn runs.
      const current = this.#states.get(threadId)!;
      current[kind]!.iterations++;
      if (feedback && current.goal?.review) current.goal.review.delivered = current.goal.review.verdicts.length;
      if (kind === 'loop') {
        current.loop!.nextRunAt = null;
        current.loop!.history = [...(current.loop!.history ?? []), { iteration, turnId: turn.id, status: 'running' as const, summary: '', startedAt: Date.now(), finishedAt: null }].slice(-50);
      }
      this.#save(threadId);
    } catch (error) {
      // A persistent agent that is paused or out of budget: the goal waits for it rather than ending.
      if (isAgentHeld(error)) { this.#core.agentRuntime.whenAdmitted(threadId, 'goal', () => this.#run(threadId)); return; }
      this.#stop(threadId, error instanceof Error ? error.message : String(error));
    }
  }

  #schedule(threadId: string, delay: number): void {
    this.#clearTimer(threadId);
    if (this.#closed) return;
    const state = this.#states.get(threadId);
    if (state?.goal?.status !== 'active' && state?.loop?.status !== 'active') return;
    this.#timers.set(threadId, setTimeout(() => { this.#timers.delete(threadId); this.#run(threadId); }, delay));
  }

  #clearTimer(threadId: string): void { const timer = this.#timers.get(threadId); if (timer) clearTimeout(timer); this.#timers.delete(threadId); }

  /** Pending uploads survive pause/restart without bloating activity snapshots sent to clients. */
  #pendingAttachments(threadId: string): PendingAttachments {
    return this.#core.journal.getSetting(`activity-input:${threadId}`) as PendingAttachments | undefined ?? {};
  }

  #saveAttachments(threadId: string, pending: PendingAttachments): void {
    if (Object.keys(pending).length) this.#core.journal.setSetting(`activity-input:${threadId}`, pending);
    else this.#core.journal.deleteSetting(`activity-input:${threadId}`);
  }

  pauseAll(threadId: string, error: string | null = null): void {
    const state = this.#states.get(threadId);
    if (!state) return;
    this.#clearTimer(threadId);
    if (!this.#closed) this.#stopReview(threadId);
    if (pauseActivity(state, error)) this.#save(threadId);
  }

  // -- reviewed goals (`/goal2`) ----------------------------------------------

  /** A fresh child conversation with none of the agent's context judges the claim. */
  #startReview(threadId: string, parent: ThreadSummary): void {
    const goal = this.#states.get(threadId)?.goal;
    const review = goal?.review;
    if (!goal || !review || goal.status !== 'active' || review.phase !== 'reviewing' || this.#readingModels.has(threadId)) return;
    for (const run of this.#reviewing.values()) if (run.threadId === threadId) return;
    const round = review.verdicts.length + 1;
    const generation = this.#generations.get(`${threadId}:goal`) ?? 0;
    let reviewer: string | null = null;
    try {
      const route = this.#reviewerRoute(parent);
      // An account change since the last read forgets its agent's models: read them, as a spawn does, then
      // start through the scheduler, which finds the goal as it is then: replaced, paused or still reviewing.
      const attempt = `${generation}:${round}`;
      const read = this.#modelsRead.get(threadId) === attempt ? null : modelRead(this.#core, this.#probe, route);
      if (read) {
        this.#modelsRead.set(threadId, attempt);
        this.#readingModels.add(threadId);
        void read.catch(() => undefined).then(() => { this.#readingModels.delete(threadId); this.#schedule(threadId, 0); });
        return;
      }
      const provider = this.#core.providers.require(route.providerId);
      assertDriverRunnable(provider.protocol, this.#core.providers.summary(provider.id), this.#core.accounts.require(route.accountId), () => this.#core.providers.launcherScriptOnly(provider.id));
      const claim = review.claimTurnId ? this.#answer({ threadId, id: review.claimTurnId }) : '';
      reviewer = this.#core.delegation.createChild(parent, route, `Review ${round} · ${goal.objective}`.slice(0, 120), id => { this.#reviewers.add(id); });
      this.#reviewing.set(reviewer, { threadId, generation, round });
      review.reviewerThreadId = reviewer;
      this.#save(threadId);
      this.#core.threads.startTurn(reviewer, { prompt: reviewPrompt(goal.objective, claim, round, goal.checklist?.items ?? []), display: `Review the goal: ${goal.objective}`.slice(0, 500) }, { kind: 'delegation' });
    } catch (error) {
      if (reviewer) this.#reviewing.delete(reviewer);
      review.reviewerThreadId = null;
      this.#stop(threadId, `The review could not start: ${messageOf(error)}`);
    }
  }

  /** The owner's delegation profile named "reviewer" (another agent, say), else this conversation's own model. */
  #reviewerRoute(parent: ThreadSummary): ChildRoute {
    const named = this.#core.delegation.config(parent.id).profiles.find(p => p.id.toLowerCase() === 'reviewer' || p.name.trim().toLowerCase() === 'reviewer');
    return this.#core.delegation.resolve(parent.id, { profileId: named?.id ?? null });
  }

  #reviewFinished(turn: Turn, run: ReviewRun): void {
    if (turn.status !== 'done') { this.#reviewEnded(run, turn.threadId, `The review ${turn.status === 'stopped' ? 'was stopped' : `failed: ${turn.error ?? 'no error given'}`}. Resume to review again.`); return; }
    this.#reviewing.delete(turn.threadId);
    const goal = this.#states.get(run.threadId)?.goal;
    const review = goal?.review;
    if (!goal || !review || run.generation !== (this.#generations.get(`${run.threadId}:goal`) ?? 0) || review.reviewerThreadId !== turn.threadId) return;
    const { verdict, summary } = parseVerdict(this.#answer(turn));
    review.verdicts.push({ round: run.round, verdict, summary, threadId: turn.threadId, finishedAt: turn.finishedAt ?? Date.now() });
    Object.assign(review, { phase: 'working', reviewerThreadId: null });
    let outcome: GoalOutcome['outcome'] | null = null;
    if (verdict === 'pass') { goal.status = 'complete'; goal.error = null; delete goal.blocked; outcome = 'complete'; }
    else if (goal.status === 'active' && review.verdicts.length >= review.maxRounds) {
      Object.assign(goal, { status: 'paused', blocked: true, error: `${review.verdicts.length} reviews did not pass. Reply to steer the agent; the goal resumes after your reply.` });
      outcome = 'blocked';
    }
    this.#save(run.threadId);
    if (outcome) this.#goalEnded({ threadId: run.threadId, outcome, text: outcome === 'complete' && review.claimTurnId ? this.#answer({ threadId: run.threadId, id: review.claimTurnId }) : summary });
    this.#schedule(run.threadId, 250);
  }

  /** A review that ended without a verdict leaves the goal paused on review, so a resume starts another. */
  #reviewEnded(run: ReviewRun, reviewer: string, error: string): void {
    this.#reviewing.delete(reviewer);
    const goal = this.#states.get(run.threadId)?.goal;
    if (!goal?.review || run.generation !== (this.#generations.get(`${run.threadId}:goal`) ?? 0) || goal.review.reviewerThreadId !== reviewer) return;
    goal.review.reviewerThreadId = null;
    if (goal.status === 'active') this.#stop(run.threadId, error);
    else this.#save(run.threadId);
  }

  /**
   * The checklist read the agent's last turn. A completion claim with an item
   * still open goes back to the agent instead of to a reviewer, at most
   * `CHECKLIST_BOUNCES` times per item; after that the review judges alone.
   */
  #checklistChecked(threadId: string): void {
    const goal = this.#states.get(threadId)?.goal;
    const review = goal?.review;
    if (goal?.status === 'active' && review?.phase === 'reviewing' && !review.reviewerThreadId && goal.checklist) {
      const open = goal.checklist.items.filter(item => item.status === 'open' && (item.bounced ?? 0) < CHECKLIST_BOUNCES);
      if (open.length) {
        for (const item of open) item.bounced = (item.bounced ?? 0) + 1;
        Object.assign(review, { phase: 'working', claimTurnId: null });
        this.#bounced.add(threadId);
        this.#save(threadId);
      }
    }
    this.#schedule(threadId, 0);
  }

  #stopReview(threadId: string): void {
    for (const [reviewer, run] of this.#reviewing) {
      if (run.threadId !== threadId) continue;
      try { this.#core.threads.stopTurn(reviewer); } catch (error) { this.#core.log('warn', `goal review ${reviewer}: ${messageOf(error)}`); }
    }
  }

  /**
   * An undo that cuts a loop's last iterations takes them off the loop's count, so the bar and the
   * conversation agree; a finished loop it reopens waits paused. Putting the messages back brings them back.
   */
  /** Installs a copy `get()` handed out: iterations an undo cut from the loop stay held for that loop. */
  #install(threadId: string, state: ThreadActivity): void {
    const held = this.#cutIterations.get(threadId);
    if (held && held.loop === this.#states.get(threadId)?.loop && state.loop) held.loop = state.loop;
    this.#states.set(threadId, state);
  }

  #followRewind(threadId: string): void {
    const loop = this.#states.get(threadId)?.loop;
    if (!loop) return;
    const present = (turnId: string) => { for (const _ of this.#core.journal.walkTurnMessages(threadId, turnId, { blobs: false })) return true; return false; };
    const held = this.#cutIterations.get(threadId);
    if (held?.loop === loop && held.runs.every(run => present(run.turnId))) {
      this.#cutIterations.delete(threadId);
      loop.history = [...(loop.history ?? []), ...held.runs].sort((a, b) => a.iteration - b.iteration).slice(-50);
      loop.iterations = Math.max(loop.iterations, held.iterations);
      if (held.status === 'complete' && loop.status === 'paused') { loop.status = 'complete'; loop.nextRunAt = null; }
      this.#save(threadId);
      return;
    }
    const cut = (loop.history ?? []).filter(run => run.status !== 'running' && !present(run.turnId));
    if (!cut.length) return;
    this.#cutIterations.set(threadId, { loop, runs: cut, iterations: loop.iterations, status: loop.status });
    loop.history = loop.history!.filter(run => !cut.includes(run));
    loop.iterations = Math.min(loop.iterations, Math.min(...cut.map(run => run.iteration)) - 1);
    if (loop.status === 'complete') { loop.status = 'paused'; loop.nextRunAt = null; }
    this.#save(threadId);
  }

  #save(threadId: string): void {
    const activity = this.get(threadId);
    // The settings row alone restores the state. An event row per save held the
    // whole loop history, up to 200 KB on every task-list update, and nothing read it.
    this.#core.journal.setSetting(`activity:${threadId}`, activity);
    this.#publish(threadId, activity);
  }

  #publish(threadId: string, activity: ThreadActivity): void {
    // Only subscribers receive thread.activity. Refresh the list only when a shortcut changes.
    const before = this.controls(threadId);
    const next = activityControls(activity);
    if (before?.goal !== next?.goal || before?.loop !== next?.loop) {
      if (next) this.#controls.set(threadId, next);
      else this.#controls.delete(threadId);
      const thread = this.#core.journal.getThread(threadId);
      if (thread && !thread.archived && !this.#closed) this.#core.bus.emit('thread.updated', withLoad(this.#core, thread));
    }
    this.#core.bus.emit('thread.activity', { threadId, activity });
  }

  close(): void {
    this.#closed = true;
    this.tracker.close();
    for (const [threadId, state] of this.#states) {
      // The next core runs an automatic goal's first turn still in line as the goal's (constructor).
      if (firstInLine(this.#core, threadId, state)) this.#clearTimer(threadId);
      else this.pauseAll(threadId);
    }
  }
}

export function validateLoop(loop: NonNullable<RpcParams<'threads.activity.set'>['loop']>): void {
  if (typeof loop.prompt !== 'string' || !loop.prompt.trim()) throw invalidParams('loop.prompt must be non-empty text');
  if (loop.maxIterations != null && (!Number.isInteger(loop.maxIterations) || loop.maxIterations < 1 || loop.maxIterations > 1000)) throw invalidParams('loop.maxIterations must be an integer from 1 to 1000');
  if (!Number.isInteger(loop.intervalMs) || loop.intervalMs > 86_400_000 || (loop.intervalMs !== 0 && loop.intervalMs < 1000) || (loop.intervalMs === 0 && !loop.maxIterations)) throw invalidParams('loop.intervalMs must be from 1000 to 86400000, or 0 with maxIterations');
}

function taskStatus(value: unknown): AgentTask['status'] { return value === 'completed' ? 'completed' : value === 'in_progress' || value === 'inProgress' ? 'in_progress' : 'pending'; }

function createdTaskId(text: string | null): string | null {
  try {
    const output = JSON.parse(text ?? 'null');
    const id = output?.task?.id ?? output?.taskId ?? output?.id;
    if (typeof id === 'string' || typeof id === 'number') return String(id);
  } catch { /* Older agents return a human-readable confirmation. */ }
  return /Task\s+#?(\d+)\s+created/i.exec(text ?? '')?.[1] ?? null;
}

/** The queued user's turn an automatic goal took as its first, while the goal waits on it: `autoGoal` stores `first`. */
function firstInLine(core: Core, threadId: string, state: ThreadActivity): string | null {
  const started = core.journal.getSetting(`auto-goal:${threadId}`) as { turnId?: string; first?: boolean } | undefined;
  const goal = state.goal;
  if (!started?.first || !started.turnId || !goal?.auto || goal.status !== 'active' || goal.iterations !== 1 || state.loop?.status === 'active') return null;
  return core.journal.getTurn(started.turnId)?.status === 'queued' ? started.turnId : null;
}

/** Why a goal or loop the last core ran is paused. */
const RESTARTED = 'Core restarted. Resume to continue.';

function pauseActivity(state: ThreadActivity, error: string | null): boolean {
  let changed = false;
  for (const item of [state.goal, state.loop]) {
    if (item?.status !== 'active') continue;
    item.status = 'paused';
    item.error = error;
    changed = true;
  }
  if (state.loop && state.loop.nextRunAt !== null) {
    state.loop.nextRunAt = null;
    changed = true;
  }
  return changed;
}

/** Only a final standalone marker outside fenced or indented code is a signal. */
function goalSignal(text: string): 'complete' | 'blocked' | null {
  let fence: string | null = null;
  let last = '';
  for (const line of text.split(/\r?\n/)) {
    const mark = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line);
    if (fence !== null) {
      if (mark && mark[1]![0] === fence[0] && mark[1]!.length >= fence.length && mark[2]!.trim() === '') fence = null;
      if (line.trim()) last = '';
      continue;
    }
    if (mark) { fence = mark[1]!; last = ''; continue; }
    if (line.trim()) last = line;
  }
  if (/^ {0,3}\[BOITE_GOAL_COMPLETE\][ \t]*$/.test(last)) return 'complete';
  if (/^ {0,3}\[BOITE_GOAL_BLOCKED\][ \t]*$/.test(last)) return 'blocked';
  return null;
}
function normalizeTasks(items: unknown[]): AgentTask[] {
  return items.flatMap((value, index) => {
    if (!value || typeof value !== 'object') return [];
    const row = value as Record<string, unknown>;
    const text = row.content ?? row.step ?? row.text;
    return typeof text === 'string' ? [{ id: String(row.id ?? index), text, status: taskStatus(row.status) }] : [];
  });
}
