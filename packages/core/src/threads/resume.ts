import { imageAttachmentBlocker, LIMIT_SWITCH_NO_QUOTA, type Attachment, resumeModelSelection, resumeReceiptConflict, type PluginActor, type ResumeSelectionReceipt, type RpcEvents, type RpcParams, type ThreadId, type ThreadRecovery, type ThreadRetry, type ThreadSummary, type Turn, type TurnId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { plannedFileReference } from '../attachments.ts';
import { historyHasImages, switchBackImages } from '../continuation.ts';
import { childMayRetry } from '../delegation/interruption.ts';
import { stageComposerResult } from '../delegation/composer-results.ts';
import { CARRY_ON_REQUEST, LIMIT_RESUME_REQUEST } from '../delegation/restart-cut.ts';
import { confirmQuotaResume, PARENT_REFUSED_RESUME, quotaResumeAssignment } from '../delegation/quota-resume.ts';
import type { ParentLink } from '../delegation/remote-wire.ts';
import { journalLocked, messageOf, refused } from '../errors.ts';
import type { ThreadStore } from '../threads.ts';
import { ACCOUNT_UNAVAILABLE, ownAccountUsable } from './account-fallback.ts';
import { withLoad } from './records.ts';
import { CARRY_ON, RESUME_TEXT, type PlannedReason } from './resume-text.ts';
import { imageInputModel, modelsFor } from './selection.ts';

/**
 * Mutable so a test can shorten them. `limit`: how long after a window's reset
 * the thread resumes, so the provider has rolled it over, and the least a
 * plan waits after a core start. `carryOn`: how long after a stop the first
 * and the second resume of a row go out, past the last one Boite gives up,
 * and the least a resume waits after a core start.
 */
export const RESUME_TIMING = {
  limit: { marginMs: 60_000, startDelayMs: 2_000, maxStepMs: 60_000 },
  carryOn: { delaysMs: [60_000, 300_000], startDelayMs: 3_000 },
};

/** The journal setting holding every planned resume and each thread's row of resumes. */
const KEY = 'resumes';
/** Where the two planners this one replaced kept theirs: read once, then removed. */
const LEGACY_LIMIT_KEY = 'limit-resumes';
const LEGACY_CARRY_ON_KEY = 'auto-continues';
/** How long a resume waits for a cache ping it stopped to end. */
const PING_YIELD_MS = 1_000;

/** The selection the plan is allowed to resume on. */
interface LimitSelection {
  providerId: string;
  accountId: string;
  model: string | null;
  /** The model the failed turn ran instead of `model`, Codex's own as its configuration named it: the reset is that model's. */
  effectiveModel?: string;
  sessionGeneration: number;
  /** The route the limit was hit on (`LimitResumes.routeOf`); a plan from an older core has none. */
  route?: string;
}

/**
 * A plan's check as it goes out (`ResumePlanner.#fire`): the room read under
 * `snapshot` (`LimitResumes.snapshot`), undefined until read and null without
 * any, then the parent's answer for that snapshot and the assignment and Stops
 * `confirmed` names. `read`: the room must be read, after a switch or since a
 * check went stale; otherwise the plan runs the model it waited for.
 */
interface PlanCheck { snapshot: string; read: boolean; room?: { model?: string } | null; confirmed?: string }

export interface Plan {
  reason: PlannedReason;
  /** The turn that stopped: the thread's last turn while the plan stands. */
  turnId: TurnId;
  at: number;
  prompt: string;
  /** A usage limit's: the reset of the spent window, and what it was spent on. */
  resetsAt?: number;
  selection?: LimitSelection;
  /** A user switch replaced the reset timer. Check the destination's quota before sending. */
  afterSwitch?: true;
  /** Its parent still awaits the result while the quota plan stands. */
  delegated?: true;
  /** Written just before dispatch; the request receipt records its durable admission. */
  dispatching?: true;
}

export interface Entry {
  plan?: Plan;
  recovery?: ThreadRecovery;
  /** Carry-on resumes sent since the user last wrote or a turn of another kind finished well. */
  streak?: number;
  /** The last turn a plan was made for: a turn is resumed once. */
  handled?: TurnId;
  /** The last carry-on resume sent: its own good end does not reset the row, so background work dying each time cannot loop. */
  resumeTurnId?: TurnId;
  /** The reset of the window this thread last resumed after: one usage limit resume per window. */
  resumedWindow?: number;
}

type Record_ = Record<ThreadId, Entry>;

/**
 * Every resume the core plans for a thread by itself, whatever stopped it: a
 * usage limit (`threads/limit-resume.ts`) or a turn that stopped before its
 * answer (`threads/auto-continue.ts`). One journalled record survives a
 * restart. At startup the request receipt settles an admitted plan, and a
 * plan without a receipt is armed again. Everything is checked when it fires. A cache ping
 * neither cancels a plan nor holds it back: it gives way.
 */
export class ResumePlanner {
  readonly #timers = new Map<ThreadId, ReturnType<typeof setTimeout>>();
  readonly #confirming = new Map<ThreadId, Plan>();
  readonly #checkingQuota = new Map<ThreadId, Plan>();
  /** Plans whose check went stale while their parent was away: the next step reads the room, on the selection they waited for too. */
  readonly #stale = new Map<ThreadId, Plan>();
  /** Planner refusals whose write failed, by thread: how many times this core decided them again (`#refuse`). */
  readonly #refusalRetries = new Map<ThreadId, number>();
  /** Starts of a new turn still preparing the thread's folder or uploads, by thread. */
  readonly #starting = new Map<ThreadId, number>();
  /** What waits for such a start, by thread and key: a plan due meanwhile, a restart's continuation. Each runs once the last one ended, admitted or refused. */
  readonly #afterStart = new Map<ThreadId, Map<string, () => void>>();
  #closed = false;
  #cached: Record_ | null = null;

  readonly #core: Core;

  constructor(core: Core, private readonly threads: ThreadStore) {
    this.#core = core;
    // An archive that rolls back keeps the plan and its timer.
    core.bus.onCommitted((name, payload) => {
      if (this.#closed) return;
      if (name === 'turn.started') this.#turnStarted(payload as RpcEvents['turn.started']);
      else if (name === 'thread.updated' && (payload as ThreadSummary).archived) this.cancel((payload as ThreadSummary).id, 'the thread was archived');
    });
  }

  /** Once recovery ran: plans a previous core left are armed again, those of threads that are gone dropped. */
  start(): void {
    const record = this.#load();
    let changed = false;
    for (const [threadId, entry] of Object.entries(record)) {
      const thread = this.#core.journal.getThread(threadId);
      if (thread === null || (thread.archived && entry.resumedWindow === undefined)) {
        delete record[threadId];
        changed = true;
        continue;
      }
      // An archived thread can come back: the window it resumed after stays, as `forget` keeps it.
      if (thread.archived) {
        if (Object.keys(entry).length > 1) {
          record[threadId] = { resumedWindow: entry.resumedWindow };
          changed = true;
        }
        continue;
      }
      let plan = entry.plan;
      if (plan === undefined) continue;
      if (plan.dispatching) {
        const receipt = this.#core.journal.turnRequest(threadId, requestId(plan.turnId, plan.reason === 'limit'));
        changed = true;
        if (receipt !== null) {
          record[threadId] = settled(entry, plan, receipt.turn_id as TurnId);
          continue;
        }
        const { dispatching: _, ...unsent } = plan;
        plan = unsent;
        record[threadId] = { ...entry, plan };
      }
      // Plans from before recovery notices still carry the interrupted turn and quota reset.
      if (entry.recovery === undefined) {
        record[threadId] = { ...entry, plan, recovery: recoveryForPlan(plan) };
        changed = true;
      }
      const startDelay = plan.reason === 'limit' ? RESUME_TIMING.limit.startDelayMs : RESUME_TIMING.carryOn.startDelayMs;
      this.#arm(threadId, Math.max(startDelay, plan.at - Date.now()));
    }
    if (changed) this.#save(record);
  }

  /** A queued automatic resume already has its own journalled prompt and receipt. */
  admitted(turn: Turn): boolean {
    if (turn.execution?.operation !== 'resume') return false;
    const entry = this.#load()[turn.threadId];
    const source = entry?.plan?.turnId ?? entry?.handled ?? entry?.recovery?.turnId;
    return source !== undefined && [requestId(source, false), requestId(source, true)].some(id =>
      this.#core.journal.turnRequest(turn.threadId, id)?.turn_id === turn.id);
  }

  manuallyAdmitted(turn: Turn): boolean {
    if (turn.execution?.operation !== 'resume') return false;
    const source = this.#load()[turn.threadId]?.handled;
    return source !== undefined && this.#core.journal.turnRequest(turn.threadId, manualRequestId(source))?.turn_id === turn.id;
  }

  close(): void {
    this.#closed = true;
    for (const timer of this.#timers.values()) clearTimeout(timer);
    this.#timers.clear();
    this.#afterStart.clear();
  }

  /**
   * Runs a start of a new turn on the thread, `turns.start`, while it prepares
   * the folder and uploads: a resume that fires meanwhile waits for it. Once
   * the last start ended, the resume fires again: a prompt it admitted
   * answered the thread and cancels the resume, one it refused leaves the
   * resume to go, its quota and its parent asked again.
   */
  async starting<T>(threadId: ThreadId, start: () => Promise<T>): Promise<T> {
    this.#starting.set(threadId, (this.#starting.get(threadId) ?? 0) + 1);
    try {
      return await start();
    } finally {
      const left = (this.#starting.get(threadId) ?? 1) - 1;
      if (left > 0) this.#starting.set(threadId, left);
      else {
        this.#starting.delete(threadId);
        const waiting = this.#afterStart.get(threadId);
        this.#afterStart.delete(threadId);
        // After the start's own commit and its events.
        if (waiting !== undefined) setTimeout(() => { for (const wake of waiting.values()) this.#core.journal.unattended.run('thread resume', wake); }, 0).unref?.();
      }
    }
  }

  /**
   * Whether a start of a new turn still prepares on the thread (`starting`):
   * then `wake`, the one under `key`, runs once the last one ended.
   */
  awaitStart(threadId: ThreadId, key: string, wake: () => void): boolean {
    if (!this.#starting.has(threadId) || this.#closed) return false;
    const waiting = this.#afterStart.get(threadId) ?? new Map<string, () => void>();
    waiting.set(key, wake);
    this.#afterStart.set(threadId, waiting);
    return true;
  }

  /** The thread's row of resumes, a copy. */
  entry(threadId: ThreadId): Entry | undefined {
    const entry = this.#load()[threadId];
    return entry === undefined ? undefined : { ...entry };
  }

  /** Whether a resume is planned or going out. */
  planned(threadId: ThreadId): boolean {
    return this.#load()[threadId]?.plan !== undefined;
  }

  /** The resume planned for the thread, as its row shows it; null when none or while it goes out. */
  retryOf(threadId: ThreadId): ThreadRetry | null {
    const entry = this.#load()[threadId];
    const plan = entry?.plan;
    if (plan === undefined || plan.dispatching) return null;
    if (plan.reason === 'limit') return { kind: 'usage-limit', turnId: plan.turnId, at: plan.at, attempt: 1, attempts: 1, resetsAt: plan.resetsAt ?? null };
    return { kind: 'auto-continue', turnId: plan.turnId, at: plan.at, attempt: (entry!.streak ?? 0) + 1, attempts: RESUME_TIMING.carryOn.delaysMs.length, resetsAt: null };
  }

  recoveryOf(thread: ThreadSummary): ThreadRecovery | null {
    if (thread.archived || thread.parentThreadId || (thread.status !== 'error' && thread.status !== 'idle')) return null;
    const recovery = this.#load()[thread.id]?.recovery;
    return recovery && this.lastTurn(thread.id)?.id === recovery.turnId ? recovery : null;
  }

  offer(turn: Turn, recovery: Omit<ThreadRecovery, 'turnId'>): void {
    if (this.#closed || this.#core.journal.isClosed() || this.lastTurn(turn.threadId)?.id !== turn.id) return;
    const record = this.#load();
    record[turn.threadId] = { ...record[turn.threadId], recovery: { ...recovery, turnId: turn.id } };
    this.#save(record);
    this.#announce(turn.threadId);
  }

  resume({ threadId, turnId, model, effort, expectedSelectionVersion }: RpcParams<'turns.resume'>, plugin?: PluginActor): Turn {
    const thread = this.threads.require(threadId);
    const id = manualRequestId(turnId);
    const receipt = this.#core.journal.turnRequest(threadId, id);
    const accepted = receipt && this.#core.journal.getTurn(receipt.turn_id);
    if (accepted) {
      const execution = accepted.execution;
      const provider = execution && this.#core.providers.get(execution.providerId);
      const conflict = resumeReceiptConflict(provider ? modelsFor(provider, execution.accountId) : [], execution, { model, effort }, parseResumeReceipt(receipt.fingerprint));
      if (conflict === 'model') throw refused('this turn already resumed on another model');
      if (conflict === 'effort') throw refused('this turn already resumed with another reasoning effort');
      return accepted;
    }
    const source = this.lastTurn(threadId);
    const recovery = this.recoveryOf(thread) ?? failedRecovery(thread, source);
    if (recovery?.turnId !== turnId || source?.id !== turnId) throw refused('turnId must name the latest interrupted turn of this thread', { field: 'turnId', threadId, turnId });
    const provider = this.#core.providers.get(thread.providerId);
    const { model: requestedModel, effort: nextEffort, aliasEffort, changedModel, changed } =
      resumeModelSelection(provider ? modelsFor(provider, thread.accountId) : [], thread, { model, effort });
    if (changed && (recovery.kind !== 'usage-limit' || thread.agentSessionId)) throw refused('the model or reasoning effort can only change when resuming an ordinary conversation after a usage limit');
    const lead = recovery.kind === 'usage-limit' ? `A usage limit interrupted the previous turn. ${CARRY_ON}` : CARRY_ON;
    const choice = changed ? { ...thread, model: requestedModel, effort: nextEffort, speed: changedModel ? null : thread.speed } : undefined;
    return this.threads.startTurn(threadId, { ...this.threads.handoff.continuation(source, lead), display: 'Resumed interrupted work' },
      { kind: 'resume', reason: 'manual', requestId: id, plugin }, {
        choice, expectedSelectionVersion,
        persistAdmission: () => {
          this.#core.journal.db
            .query('UPDATE turn_requests SET fingerprint = ? WHERE thread_id = ? AND request_id = ?')
            .run(formatResumeReceipt({ model, effort, aliasEffort }), threadId, id);
          const record = this.#load();
          record[threadId] = { handled: turnId, resumedWindow: record[threadId]?.resumedWindow };
          this.#core.journal.setSetting(KEY, record);
          return () => {
            this.#cached = record;
            this.#disarm(threadId);
          };
        },
      });
  }

  /** Plans the resume of `turn`, the thread's last, at `plan.at`. The caller decided it is due. */
  schedule(threadId: ThreadId, turn: Turn, plan: Omit<Plan, 'turnId' | 'dispatching'>, message: string): void {
    this.stageSchedule(threadId, turn, plan, message)?.();
  }

  /** Persist with turn settlement, then update the cache and arm the timer once it commits. */
  stageSchedule(threadId: ThreadId, turn: Turn, plan: Omit<Plan, 'turnId' | 'dispatching'>, message: string): (() => void) | undefined {
    if (this.#closed || this.#core.journal.isClosed()) return;
    const full: Plan = { ...plan, turnId: turn.id };
    const record = this.#load();
    const current = record[threadId];
    // A switch drops the old reset: the recovery no longer shows when the spent window comes back.
    const recovery = current?.recovery?.turnId === turn.id && !full.afterSwitch ? current.recovery : recoveryForPlan(full);
    record[threadId] = { ...current, handled: turn.id, plan: full, recovery };
    this.#write(record);
    return () => {
      this.#cached = record;
      this.#arm(threadId, full.at - Date.now());
      this.log('info', threadId, message, 'planned', full);
      this.#announce(threadId);
    };
  }

  /** Writes the thread's row with no plan: a turn resumes nothing more. */
  settle(threadId: ThreadId, entry: Omit<Entry, 'plan'>): void {
    if (this.#core.journal.isClosed()) return;
    const record = this.#load();
    const previousRecovery = record[threadId]?.recovery;
    record[threadId] = entry;
    this.#save(record);
    if (entry.recovery !== previousRecovery) this.#announce(threadId);
  }

  /** The reason the interrupted turn names no longer holds (its folder was replaced): its Resume stays, without it. */
  forgetDetail(threadId: ThreadId, turnId: TurnId): void {
    const record = this.#load();
    const recovery = record[threadId]?.recovery;
    if (recovery?.turnId !== turnId || recovery.detail === undefined) return;
    const { detail: _, ...rest } = recovery;
    record[threadId] = { ...record[threadId], recovery: rest };
    this.#save(record);
    this.#announce(threadId);
  }

  /** Cancels automatic recovery while keeping the interrupted turn available for manual resume. */
  cancel(threadId: ThreadId, reason: string, allowAnotherSwitch = false): boolean {
    const record = this.#load();
    const entry = record[threadId];
    const plan = entry?.plan;
    if (entry === undefined || plan?.dispatching) return false;
    const turnId = plan?.turnId ?? (entry.recovery?.kind === 'usage-limit' && entry.recovery.turnId !== entry.handled ? entry.recovery.turnId : undefined);
    if (turnId === undefined) return false;
    this.#disarm(threadId);
    const { plan: _, ...rest } = entry;
    const recovery = rest.recovery?.turnId === turnId ? { ...rest.recovery, detail: reason } : rest.recovery;
    record[threadId] = { ...rest, handled: allowAnotherSwitch && !plan?.delegated ? undefined : turnId, recovery };
    this.#save(record, plan && this.#owedResult(threadId, plan));
    if (plan) {
      this.log('info', threadId, `The ${what(plan)} of turn ${turnId} is cancelled: ${reason}`, 'cancelled', plan);
      this.#settleChildLimit(threadId, plan);
    }
    this.#announce(threadId);
    return true;
  }

  cancelLimits(reason: string): void {
    if (this.#core.journal.isClosed()) return;
    for (const [threadId, entry] of Object.entries(this.#load())) {
      if (entry.plan ? entry.plan.reason === 'limit' : entry.recovery?.kind === 'usage-limit') this.cancel(threadId, reason);
    }
  }

  /**
   * The row of carry-on resumes ends: the thread is back in the user's hands
   * or answered well. The usage window it resumed after stays, so a limit
   * never turns into a loop.
   */
  forget(threadId: ThreadId): void {
    const record = this.#load();
    const entry = record[threadId];
    if (entry === undefined || entry.plan?.dispatching) return;
    if (entry.plan !== undefined) this.#disarm(threadId);
    if (entry.resumedWindow === undefined) delete record[threadId];
    else record[threadId] = { resumedWindow: entry.resumedWindow };
    this.#save(record);
    if (entry.plan !== undefined) this.#announce(threadId);
  }

  /** The thread's latest turn that is not a cache ping. */
  lastTurn(threadId: ThreadId): Turn | null {
    return this.#core.journal.lastTurn(threadId, true);
  }

  log(level: 'info' | 'warn', threadId: ThreadId, message: string, event: string, plan: Plan | null = null, extra: Record<string, string> = {}, reason: PlannedReason | undefined = plan?.reason): void {
    try {
      this.#core.logs.record(level, message, {
        source: 'turns', event: `${reason === 'limit' ? 'limit-resume' : 'auto-continue'}.${event}`, threadId, ...(plan ? { turnId: plan.turnId } : {}),
        data: { ...extra, ...(plan ? { reason: plan.reason, at: plan.at, ...(plan.resetsAt !== undefined ? { resetsAt: plan.resetsAt } : {}), ...(plan.selection ? { providerId: plan.selection.providerId } : {}) } : {}) },
      });
    } catch { /* the plan stands without its record */ }
  }

  #arm(threadId: ThreadId, delayMs: number): void {
    this.#disarm(threadId);
    if (this.#closed) return;
    // Cap each timer slice so wall-clock jumps across OS sleep or hibernation still fire promptly,
    // and never exceed 2^31 - 1 ms (which fires at once).
    const cap = Math.max(1, RESUME_TIMING.limit.maxStepMs);
    const remaining = Math.max(0, delayMs);
    const step = Math.min(remaining, cap, 2_000_000_000);
    const stepped = step < remaining;
    const timer = setTimeout(() => {
      this.#timers.delete(threadId);
      this.#core.journal.unattended.run('thread resume', () => this.#fire(threadId, undefined, stepped));
    }, step);
    timer.unref?.();
    this.#timers.set(threadId, timer);
  }

  #disarm(threadId: ThreadId): void {
    const timer = this.#timers.get(threadId);
    if (timer === undefined) return;
    clearTimeout(timer);
    this.#timers.delete(threadId);
  }

  /**
   * `check`: the plan's quota read and its parent's answer so far
   * (`PlanCheck`). Either outcome goes through the same guards as the plan.
   * Both hold only under the snapshot they were taken for: compared here once
   * the read landed and again once the parent answered, another one drops
   * them, and the room is read, on the selection the plan waited for too,
   * before the parent is asked again. A Stop committed here after that answer
   * still refuses the plan (`#refusal`).
   */
  #fire(threadId: ThreadId, expected?: Plan, stepped = false, check?: PlanCheck): void {
    if (this.#closed || this.#core.stopping || this.#core.journal.isClosed()) return;
    const record = this.#load();
    const entry = record[threadId];
    const plan = entry?.plan;
    if (entry === undefined || plan === undefined || plan.dispatching || (expected !== undefined && plan !== expected)) return;
    const remaining = plan.at - Date.now();
    if (remaining > (stepped ? 25 : 1_000)) { this.#arm(threadId, remaining); return; }
    // A cache ping holds the thread only to keep it warm: it gives way, and the resume goes once it stopped.
    if (this.threads.cacheKeepalive.yieldTo(threadId)) { this.#arm(threadId, PING_YIELD_MS); return; }
    const thread = this.#core.journal.getThread(threadId);
    if (thread === null) { this.cancel(threadId, 'the thread is gone'); return; }
    const refusal = this.#refusal(thread, plan);
    if (refusal !== null) { this.#refuse(threadId, refusal); return; }
    // A prompt still preparing its folder or uploads goes first, if it is admitted: the resume waits for it, and confirms nothing before.
    // A check taken before such a wait is dropped, not carried: once back, a room it read is read again before anything goes.
    const again = (): void => {
      if (check?.read) this.#stale.set(threadId, plan);
      this.#fire(threadId, plan);
    };
    if (this.awaitStart(threadId, 'plan', again)) return;
    const version = this.#core.providers.pendingVersion(thread.providerId);
    if (version !== undefined) {
      const retry = () => this.#core.journal.unattended.run('thread resume', again);
      void version.then(retry, retry);
      return;
    }
    const snapshot = this.threads.limitResumes.snapshot(thread);
    // Under another snapshot a room read is read again, and the parent asked again. A plan on its reset has no reading to
    // lose: an agent list announced meanwhile leaves it that basis, since its provider may have no quota reader.
    if (check !== undefined && check.snapshot !== snapshot) check = check.read ? { snapshot, read: true } : undefined;
    // A reset proves room only on the route that reported it.
    const selection = plan.selection;
    const moved = selection !== undefined && !this.threads.limitResumes.sameRoute(selection.providerId, selection.accountId, selection.effectiveModel ?? selection.model, selection.route);
    check ??= { snapshot, read: plan.afterSwitch === true || moved || this.#stale.get(threadId) === plan };
    // No room on the new selection, once nothing holds the plan back: a later switch may still resume it.
    if (check.read && check.room === null) { this.#refuse(threadId, LIMIT_SWITCH_NO_QUOTA, true); return; }
    if (check.read && check.room === undefined) {
      if (this.#checkingQuota.get(threadId) !== plan) {
        this.#checkingQuota.set(threadId, plan);
        void this.#checkQuota(thread, plan, check);
      }
      return;
    }
    // Asked last, for this check: a Stop the parent filed during the read refuses it there.
    const link = plan.delegated ? this.#core.delegation.remote.parentOf(threadId) : undefined;
    const assignment = link && quotaResumeAssignment(link);
    if (link && assignment !== check.confirmed) {
      if (this.#confirming.get(threadId) !== plan) {
        this.#confirming.set(threadId, plan);
        void this.#confirm(threadId, plan, link, { ...check, confirmed: assignment });
      }
      return;
    }
    const { room } = check;
    this.#stale.delete(threadId);
    const limit = plan.reason === 'limit';
    const source = this.#core.journal.getTurn(plan.turnId);
    const input = source ? this.threads.handoff.continuation(source, plan.prompt, { includeSystemOpening: limit }) : { prompt: plan.prompt };
    // The model the quota check confirmed, else the one whose reset the plan waited for, is the one the turn runs: its images are checked on it.
    const model = room?.model ?? (plan.afterSwitch ? undefined : plan.selection?.effectiveModel);
    // Refused as any planner refusal, before the plan is marked dispatching: one write ends it with any result owed, retried if it fails.
    try { if (limit) this.historyImagesFit(model === undefined ? thread : { ...thread, model }, input.attachments ?? []); }
    catch (error) {
      this.log('warn', threadId, `The ${what(plan)} of turn ${plan.turnId} could not start: ${messageOf(error)}`, 'failed', plan);
      this.#refuse(threadId, messageOf(error), true);
      return;
    }
    record[threadId] = { ...entry, plan: { ...plan, dispatching: true } };
    this.#save(record);
    let sent: TurnId | null = null;
    let failure: string | undefined;
    try {
      // The request id makes the resume one turn whatever happens: a second call returns the first.
      const label = plan.afterSwitch ? RESUME_TEXT.limitSwitch.label : RESUME_TEXT[plan.reason].label;
      // Admitted on the reset its provider reported, on the selection that hit the limit, with no read: its launch guard keeps that basis.
      const basis = limit ? { quotaRoute: this.threads.limitResumes.routeOf(thread.providerId, thread.accountId, model ?? thread.model), ...(check.read ? {} : { quotaBasis: 'reset' as const }) } : {};
      const turn = this.threads.startTurn(threadId, { ...input, display: label },
        { kind: 'resume', reason: limit ? 'limit' : 'carry-on', requestId: requestId(plan.turnId, limit) },
        model === undefined ? basis : { model, ...basis });
      sent = turn.id;
      this.log('info', threadId, `Turn ${turn.id} resumes the thread after turn ${plan.turnId} stopped (${plan.reason})`, 'started', plan);
    } catch (error) {
      if (journalLocked(error)) {
        // A held journal lock refuses nothing: the plan stands, not dispatching, for the caller's next try, unless its turn is already in.
        sent = (this.#core.journal.turnRequest(threadId, requestId(plan.turnId, limit))?.turn_id ?? null) as TurnId | null;
        if (sent === null) { this.#cached = { ...this.#load(), [threadId]: entry }; throw error; }
      } else {
        failure = messageOf(error);
        this.log('warn', threadId, `The ${what(plan)} of turn ${plan.turnId} could not start: ${failure}`, 'failed', plan);
      }
    }
    const after = this.#load();
    const updated = settled(after[threadId] ?? entry, plan, sent);
    if (failure && updated.recovery?.turnId === plan.turnId) updated.recovery = { ...updated.recovery, detail: failure };
    // Refused before any turn or receipt: a later switch to a selection that can take the request may still resume it.
    if (failure && plan.reason === 'limit' && !plan.delegated && this.#core.journal.turnRequest(threadId, requestId(plan.turnId, true)) === null) delete updated.handled;
    after[threadId] = updated;
    if (sent) {
      // Its turn is in: a held journal lock leaves the row to the next save, and to the turn's receipt after a restart.
      try { this.#save(after); } catch (error) { if (!journalLocked(error)) throw error; this.#cached = after; }
    } else {
      try { this.#save(after, this.#owedResult(threadId, plan)); }
      catch (error) {
        // Refused with no receipt, and the refusal not saved: the plan stands, not dispatching, and is decided again.
        if (this.#core.journal.turnRequest(threadId, requestId(plan.turnId, limit)) !== null) throw error;
        this.#cached = { ...this.#load(), [threadId]: entry };
        this.#refusalFailed(threadId, failure ?? 'the resume did not start', error);
        return;
      }
      this.#refusalRetries.delete(threadId);
      this.#settleChildLimit(threadId, plan);
    }
    this.#announce(threadId);
  }

  /**
   * The history a resume carries besides its input, which admission does not
   * see: a fresh session reads the conversation, a saved session the thread
   * switched back to the exchanges it missed (`switchBackInput`). A selection
   * that cannot take their images refuses here, before the resume's receipt,
   * as the turn would once it ran, so a later switch to one that can still
   * resumes. A restart's continuation of a quota resume checks the same
   * (`threads/handoff-admission.ts`).
   */
  historyImagesFit(thread: ThreadSummary, attachments: Attachment[]): void {
    const provider = this.#core.providers.require(thread.providerId);
    const blocker = imageAttachmentBlocker(provider, imageInputModel(this.#core, provider, thread));
    if (blocker === null) return;
    if (thread.sessionId === null) {
      if (!historyHasImages(this.#core.journal, thread.id)) return;
    } else {
      const missed = this.threads.accountSessions.gap(thread);
      if (missed === null) return;
      const images = switchBackImages(this.#core.journal, thread.id, missed, provider, attachments, file => plannedFileReference(this.#core.dataDir, file));
      // As the turn would: a provider without images refuses any, a model without them the ones that would travel to it.
      if ((provider.capabilities.images ? images.carried : images.count) === 0) return;
    }
    throw refused(`${blocker.name} cannot continue this conversation with its historical images; choose an image-capable model`, {
      threadId: thread.id, field: 'images', providerId: provider.id, ...(blocker.modelId === undefined ? {} : { model: blocker.modelId }),
    });
  }

  /** Reads the room under `check.snapshot`, taken just before: `#fire` compares it once the read landed. */
  async #checkQuota(thread: ThreadSummary, plan: Plan, check: PlanCheck): Promise<void> {
    const { id } = thread;
    // A plan that waited for the model its agent served reads that model's room, not the one the agent's configuration names now.
    const pinned = plan.afterSwitch ? undefined : plan.selection?.effectiveModel;
    const room = await this.threads.limitResumes.roomOn(pinned === undefined ? thread : { ...thread, model: pinned }).catch(() => null);
    if (this.#checkingQuota.get(id) === plan) this.#checkingQuota.delete(id);
    if (this.#closed || this.#core.stopping || this.#load()[id]?.plan !== plan) return;
    this.#core.journal.unattended.run('thread resume', () => this.#fire(id, plan, false, { ...check, room }));
  }

  /**
   * A refusal the planner decided itself. Its write, which stages a
   * subagent's result with the plan's removal, keeps the plan when it fails:
   * decided again after `RESUME_TIMING.limit.maxStepMs`, at most
   * `REFUSAL_RETRIES` times by this core, then left for a later wake or core.
   */
  #refuse(threadId: ThreadId, reason: string, allowAnotherSwitch = false): void {
    try {
      this.cancel(threadId, reason, allowAnotherSwitch);
      this.#refusalRetries.delete(threadId);
    } catch (error) { this.#refusalFailed(threadId, reason, error); }
  }

  #refusalFailed(threadId: ThreadId, reason: string, error: unknown): void {
    const tries = (this.#refusalRetries.get(threadId) ?? 0) + 1;
    this.log('warn', threadId, `Refusing the resume could not be saved (${reason}): ${messageOf(error)}`, 'failed', null, {}, 'limit');
    if (tries > REFUSAL_RETRIES) return;
    this.#refusalRetries.set(threadId, tries);
    this.#arm(threadId, RESUME_TIMING.limit.maxStepMs);
  }

  /**
   * Asks the parent for `check.confirmed`, its assignment and Stops. An
   * accepting answer goes back to `#fire`, which compares the snapshot and the
   * assignment once more before anything starts. A parent away leaves no
   * reading behind: the next step reads and asks again.
   */
  async #confirm(threadId: ThreadId, plan: Plan, link: ParentLink, check: PlanCheck): Promise<void> {
    const allowed = await confirmQuotaResume(this.#core, link, threadId);
    if (this.#confirming.get(threadId) === plan) this.#confirming.delete(threadId);
    if (this.#closed || this.#core.stopping || this.#load()[threadId]?.plan !== plan) return;
    if (allowed === null) {
      // The room read before, or the reset waited for, may be spent by the next try, even on an unchanged selection: read it again then.
      this.#stale.set(threadId, plan);
      this.#arm(threadId, RESUME_TIMING.limit.maxStepMs);
    } else if (!allowed) this.#refuse(threadId, PARENT_REFUSED_RESUME);
    else this.#core.journal.unattended.run('thread resume', () => this.#fire(threadId, plan, false, check));
  }

  /**
   * The failed turn whose result its parent is owed once `plan` goes without
   * a receipt: staged in the commit that removes the plan (`#save`), so a
   * delivery that fails after it is recovered by the next core. A committed
   * Stop staged its own disposition; a replaced turn or an admitted resume has
   * a later result.
   */
  #owedResult(threadId: ThreadId, plan: Plan): Turn | null {
    if (!plan.delegated) return null;
    const turn = this.lastTurn(threadId);
    if (turn?.id !== plan.turnId || turn.status !== 'error' || this.#core.journal.stopRequested(turn.id)) return null;
    return this.#core.journal.turnRequest(threadId, requestId(plan.turnId, true)) === null ? turn : null;
  }

  /** A replaced turn has a later result. A cancelled or refused resume leaves the failure as the result. */
  #settleChildLimit(threadId: ThreadId, plan: Plan): void {
    if (!plan.delegated) return;
    const turn = this.lastTurn(threadId);
    // A Stop the turn holds stays its decision (`Journal.requestStop`).
    if (turn?.id === plan.turnId && turn.status === 'error') this.#core.delegation.quotaResumeEnded(turn);
  }

  /** Why the plan must not go out now, or null. */
  #refusal(thread: ThreadSummary, plan: Plan): string | null {
    const threadId = thread.id;
    const limit = plan.reason === 'limit';
    if (limit && this.#core.settings.get().autoResumeLimitedThreads === false) return 'automatic resume was turned off';
    if (thread.archived) return 'the thread was archived';
    if (plan.delegated) {
      if (this.#core.journal.stopRequested(plan.turnId)) return 'the subagent was stopped';
      if (!childMayRetry(this.#core, thread)) return 'the subagent team no longer accepts work';
    }
    if (this.threads.isBusy(threadId)) return 'the thread is busy';
    if (this.lastTurn(threadId)?.id !== plan.turnId) return 'the thread was answered since';
    // Sent through the outbox but not yet admitted: the user's prompt goes first, and the resume gives way to it.
    if (this.#core.composer.hasPendingSend(threadId)) return 'the user sent a new prompt';
    if (limit && this.#core.journal.getTurn(plan.turnId)?.status !== 'error') return 'the turn is no longer the failed one';
    const selection = plan.selection;
    if (selection && (thread.providerId !== selection.providerId || thread.accountId !== selection.accountId || thread.model !== selection.model || (thread.sessionGeneration ?? 0) !== selection.sessionGeneration)) {
      return "the thread's provider, account or model changed";
    }
    // Any usage limit resume relies on the quota of the thread's own account: never another one's.
    if (limit && !ownAccountUsable(this.#core, thread)) return ACCOUNT_UNAVAILABLE;
    if (this.threads.cards.listPermissions(threadId).length > 0 || this.threads.cards.listQuestions(threadId).some(question => !question.async)) return 'a card waits for the user';
    return userPausedTeam(this.#core, threadId);
  }

  /** A turn of the user's, or any other, opened on the thread: the resume is no longer the next thing. */
  #turnStarted(turn: Turn): void {
    // A cache ping answers nothing (`cache-keepalive.ts`).
    if (turn.execution?.operation === 'keepalive') return;
    const entry = this.#load()[turn.threadId];
    if (entry === undefined) return;
    if (entry.plan !== undefined && !entry.plan.dispatching) this.cancel(turn.threadId, 'the thread was answered since');
    // The user's own words end the row: whatever stops next is a new problem.
    if (turn.execution?.operation === undefined) this.forget(turn.threadId);
    else if (entry.recovery && !entry.plan?.dispatching) {
      const current = this.#load();
      current[turn.threadId] = { ...current[turn.threadId], recovery: undefined };
      this.#save(current);
    }
  }

  /** A copy of the record: read from the journal once, then kept, since every thread row asks for it. */
  #load(): Record_ {
    if (this.#cached === null) {
      if (this.#core.journal.isClosed()) return {};
      this.#cached = this.#read();
    }
    return { ...this.#cached };
  }

  /** The record, with the two legacy records merged into it once and removed. */
  #read(): Record_ {
    const journal = this.#core.journal;
    const own = asRecord(journal.getSetting(KEY));
    const limits = asRecord(journal.getSetting(LEGACY_LIMIT_KEY));
    const carryOns = asRecord(journal.getSetting(LEGACY_CARRY_ON_KEY));
    if (Object.keys(limits).length === 0 && Object.keys(carryOns).length === 0) return own;
    const merged: Record_ = { ...own };
    for (const [threadId, legacy] of Object.entries(carryOns) as [ThreadId, Entry & { plan?: Plan & { reason: PlannedReason } }][]) {
      merged[threadId] = { ...legacy, ...merged[threadId] };
    }
    for (const [threadId, legacy] of Object.entries(limits) as [ThreadId, LegacyLimitEntry][]) {
      const entry: Entry = { ...merged[threadId], ...(legacy.resumedWindow !== undefined ? { resumedWindow: legacy.resumedWindow } : {}) };
      const old = legacy.plan;
      if (old !== undefined && entry.plan === undefined) {
        entry.plan = {
          reason: 'limit', turnId: old.turnId, at: old.at, prompt: RESUME_TEXT.limit.prompt, resetsAt: old.resetsAt,
          selection: { providerId: old.providerId, accountId: old.accountId, model: old.model, sessionGeneration: old.sessionGeneration },
          ...(old.dispatching ? { dispatching: true as const } : {}),
        };
      }
      merged[threadId] = entry;
    }
    journal.db.transaction(() => {
      if (Object.keys(merged).length === 0) journal.deleteSetting(KEY);
      else journal.setSetting(KEY, merged);
      journal.deleteSetting(LEGACY_LIMIT_KEY);
      journal.deleteSetting(LEGACY_CARRY_ON_KEY);
    })();
    return merged;
  }

  /** `owed`: a failed turn whose result is staged in the same commit (`#owedResult`). */
  #save(record: Record_, owed?: Turn | null): void {
    if (this.#core.journal.isClosed()) return;
    if (owed) this.#core.journal.db.transaction(() => { this.#write(record); stageComposerResult(this.#core, owed); })();
    else this.#write(record);
    this.#cached = record;
  }

  #write(record: Record_): void {
    for (const [threadId, entry] of Object.entries(record)) if (Object.values(entry).every(value => value === undefined)) delete record[threadId];
    if (Object.keys(record).length === 0) this.#core.journal.deleteSetting(KEY);
    else this.#core.journal.setSetting(KEY, record);
  }

  #announce(threadId: ThreadId): void {
    if (this.#core.journal.isClosed()) return;
    const thread = this.#core.journal.getThread(threadId);
    if (thread !== null) this.#core.bus.emit('thread.updated', withLoad(this.#core, thread));
  }
}

/**
 * Why a resume the core sends by itself waits for the user: a team the user
 * paused or stopped is his to restart; one a crash held is the agent's to resume.
 */
export function userPausedTeam(core: Core, threadId: ThreadId): string | null {
  const team = core.delegation.config(threadId);
  return team.paused && (team.pausedBy === undefined || team.pausedBy === 'owner' || team.pausedBy === 'stop') ? 'the user paused its subagent team' : null;
}

interface LegacyLimitEntry {
  plan?: { turnId: TurnId; resetsAt: number; at: number; providerId: string; accountId: string; model: string | null; sessionGeneration: number; dispatching?: true };
  resumedWindow?: number;
}

function asRecord(value: unknown): Record_ {
  return value !== null && typeof value === 'object' && !Array.isArray(value) ? value as Record_ : {};
}

function what(plan: Plan): string {
  return plan.reason === 'limit' ? 'usage limit resume' : 'automatic resume';
}

/** How many times one core decides again a planner refusal whose write failed (`ResumePlanner.#refuse`). */
const REFUSAL_RETRIES = 3;

function recoveryForPlan(plan: Plan): ThreadRecovery {
  return plan.reason === 'limit'
    ? { kind: 'usage-limit', turnId: plan.turnId, resetsAt: plan.resetsAt ?? null }
    : { kind: 'interrupted', turnId: plan.turnId };
}


/**
 * A failed last turn no recovery was offered for (a refusal, a delegated
 * agent's turn) still resumes by hand: its error card's Resume carries on
 * in the same session rather than sending the prompt again.
 */
function failedRecovery(thread: ThreadSummary, source: Turn | null): ThreadRecovery | null {
  if (thread.archived || source?.status !== 'error' || (thread.status !== 'error' && thread.status !== 'idle')) return null;
  return { kind: 'interrupted', turnId: source.id };
}

function requestId(turnId: TurnId, limit: boolean): string {
  return `${limit ? LIMIT_RESUME_REQUEST : CARRY_ON_REQUEST}${turnId}`;
}

function manualRequestId(turnId: TurnId): string { return `manual-resume_${turnId}`; }

const RESUME_RECEIPT_PREFIX = 'resume:';

function formatResumeReceipt(selection: ResumeSelectionReceipt): string {
  return `${RESUME_RECEIPT_PREFIX}${JSON.stringify(selection)}`;
}

function parseResumeReceipt(fingerprint: string): ResumeSelectionReceipt | undefined {
  if (!fingerprint.startsWith(RESUME_RECEIPT_PREFIX)) return undefined;
  try {
    const parsed: unknown = JSON.parse(fingerprint.slice(RESUME_RECEIPT_PREFIX.length));
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return undefined;
    const { model, effort, aliasEffort } = parsed as Record<string, unknown>;
    const valid = (value: unknown): value is string | null => value === null || typeof value === 'string';
    return {
      ...(valid(model) ? { model } : {}),
      ...(valid(effort) ? { effort } : {}),
      ...(typeof aliasEffort === 'string' ? { aliasEffort } : {}),
    };
  } catch { return undefined; }
}

/**
 * The row once `plan` went out, failed to or may have: the turn is handled, a
 * usage limit's window is spent, and a carry-on resume `sent` counts in the
 * row of resumes.
 */
function settled(entry: Entry, plan: Plan, sent: TurnId | null | false): Entry {
  const { plan: _, ...rest } = entry;
  if (sent && rest.recovery?.turnId === plan.turnId) delete rest.recovery;
  if (plan.reason === 'limit') return { ...rest, handled: plan.turnId, ...(plan.resetsAt !== undefined ? { resumedWindow: plan.resetsAt } : {}) };
  return { ...rest, handled: plan.turnId, streak: (rest.streak ?? 0) + (sent ? 1 : 0), ...(sent ? { resumeTurnId: sent } : {}) };
}
