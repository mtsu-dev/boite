import { gatewayPoolHasRoom, gatewayPoolSpent, LIMIT_SWITCH_NO_QUOTA, limitQuotaRoute, limitWindowsHaveRoom, limitWindowsSpent, matchGatewayProvider, subscriptionProxyOrigin, subscriptionProxyServes, type GatewayQuotaProvider, type LimitQuotaRoute, type ProviderDescriptor, type QuotaWindow, type Settings, type SubscriptionProxyQuotas, type ThreadSummary, type Turn, type TurnId } from '@boite/contracts';
import { abortable } from '../abortable.ts';
import type { Core } from '../core.ts';
import { childMayRetry } from '../delegation/interruption.ts';
import { confirmQuotaResume, PARENT_REFUSED_RESUME, quotaResumeAssignment } from '../delegation/quota-resume.ts';
import { LIMIT_RESUME_REQUEST } from '../delegation/restart-cut.ts';
import { ACCOUNT_UNAVAILABLE, ownAccountUsable } from './account-fallback.ts';
import { messageOf } from '../errors.ts';
import { isOpenCode } from '../providers/opencode.ts';
import { AGENT_OWN_MODEL } from '../drivers/codex/protocol.ts';
import { codexOwnModel } from '../quotas.ts';
import { activeSubscriptionProxy } from '../subscription-proxy.ts';
import { RESUME_TEXT } from './resume-text.ts';
import { RESUME_TIMING, userPausedTeam, type ResumePlanner } from './resume.ts';
import { defaultModel } from './selection.ts';

/** Mutable so a test can shorten them (`threads/resume.ts`). */
export const LIMIT_RESUME = RESUME_TIMING.limit;

/** Two readings of the same window can differ by the second their reset was rounded to. */
const SAME_WINDOW_MS = 120_000;
/** A route a gateway refresh keeps changing confirms nothing after this many reads; a parent out of reach is asked as many times. */
const ROUTE_READS = 3;
/** Why a quota resume whose parent stayed out of reach does not go. */
const PARENT_UNREACHABLE = 'its parent could not be reached to confirm the resume';

/**
 * Automatic resume after a usage limit (`autoResumeLimitedThreads`, on unless
 * set to `false`). A turn that failed on a spent subscription window plans one
 * resume for its thread, a little after that window resets: the reset the agent
 * reported, else the spent window of the account's quota reading (or Douane
 * pool when routed through Douane). `ResumePlanner` journals the plan and
 * checks everything again when it fires: a thread answered, stopped, archived,
 * a paused team or a pending approval cancels it. A user selection change
 * replaces the reset timer with a quota check on the new target.
 * A failure that reports a window already reset plans
 * nothing, and a thread resumes once per window, so a limit never turns into
 * a retry loop.
 */
export class LimitResumes {
  /**
   * What an admitted quota resume was checked under, by turn (`proof`): kept
   * in memory from its admission to its dispatch, `fresh` until the tick of
   * its admission ends. A turn without one, from a previous core or an older
   * receipt, or one that waited, is checked again (`authorize`).
   */
  readonly #proofs = new Map<TurnId, { proof: string; fresh: boolean }>();

  constructor(private readonly core: Core, private readonly resumes: ResumePlanner) {
    // A setting that rolls back keeps the plans.
    core.bus.onCommitted((name, payload) => {
      if (name === 'turn.finished') this.#proofs.delete((payload as Turn).id);
      if (name === 'settings.updated' && (payload as Settings).autoResumeLimitedThreads === false) {
        resumes.cancelLimits('automatic resume was turned off');
      }
    });
  }

  /**
   * A turn of the thread failed on a spent usage window. `resetsAt` is the
   * reset the agent reported, null when it said none. Ordinary threads
   * publish their failure while the reset is read.
   */
  async turnFailed(thread: ThreadSummary, turn: Turn, resetsAt: number | null): Promise<void> {
    const operation = turn.execution?.operation;
    if (operation !== undefined && operation !== 'resume' && operation !== 'routine' && operation !== 'event') return;
    this.resumes.offer(turn, { kind: 'usage-limit', resetsAt });
    if (this.core.settings.get().autoResumeLimitedThreads === false) return;
    const recovery = this.resumes.entry(thread.id)?.recovery;
    try {
      const reset = await this.resetOf(thread, turn, resetsAt);
      const entry = this.resumes.entry(thread.id);
      // Stop, a new turn or a switch can take ownership while the reset is read.
      if (entry?.plan || entry?.recovery !== recovery) return;
      this.plan(thread.id, turn, reset, false)?.();
    } catch (error) {
      this.planFailed(thread.id, error);
    }
  }

  /** Replace the reset plan in the transaction that saves the owner's new selection. */
  stageSelectionChange(before: ThreadSummary, next: ThreadSummary): (() => void) | undefined {
    if (next.archived || (before.accountId === next.accountId && before.model === next.model)) return;
    if (this.core.settings.get().autoResumeLimitedThreads === false) return;
    const entry = this.resumes.entry(next.id);
    const plan = entry?.plan;
    const turn = this.resumes.lastTurn(next.id);
    if (turn?.status !== 'error' || plan?.dispatching) return;
    if (plan ? plan.reason !== 'limit' || plan.turnId !== turn.id
      : entry?.recovery?.kind !== 'usage-limit' || entry.recovery.turnId !== turn.id || entry.handled === turn.id) return;
    return this.#stageSwitched(next, turn, plan?.delegated === true);
  }

  /** The reset timer replaced by a quota check of the thread's current selection, due now. */
  #stageSwitched(next: ThreadSummary, turn: Turn, delegated: boolean): (() => void) | undefined {
    return this.resumes.stageSchedule(next.id, turn, {
      reason: 'limit', at: Date.now(), afterSwitch: true, prompt: RESUME_TEXT.limitSwitch.prompt,
      ...(delegated ? { delegated: true } : {}),
      selection: { providerId: next.providerId, accountId: next.accountId, model: next.model, sessionGeneration: next.sessionGeneration ?? 0 },
    }, `Checking quota on the new selection to resume turn ${turn.id}`);
  }

  /**
   * The proof of a quota resume's frozen execution: its selection, its
   * account's reading generation, its route and gateway generation
   * (`snapshot`), and the effective model it was admitted to run.
   */
  proof(thread: ThreadSummary, turn: Turn): string {
    const execution = turn.execution;
    const frozen = execution ? { ...thread, providerId: execution.providerId, accountId: execution.accountId, model: execution.model, selectionVersion: execution.selectionVersion } : thread;
    const link = this.core.delegation.remote.parentOf(thread.id);
    return JSON.stringify([this.snapshot(frozen), execution?.effectiveModel ?? null, link && quotaResumeAssignment(link)]);
  }

  /** A quota resume admitted now, right after its check, on `thread`. */
  admitted(thread: ThreadSummary, turn: Turn): void {
    if (!turn.execution?.quotaResume) return;
    const entry = { proof: this.proof(thread, turn), fresh: true };
    this.#proofs.set(turn.id, entry);
    // A start in the admission's own tick: nothing could stale its read or its parent's answer.
    queueMicrotask(() => { entry.fresh = false; });
  }

  /** A usage limit resume, recorded so or, from an older core, known by its receipt (`HandoffAdmission.quotaOrigin`). */
  isQuotaResume(turn: Turn): boolean {
    return turn.execution?.quotaResume === true || this.core.threads.handoff.admission.quotaOrigin(turn);
  }

  /**
   * Taken synchronously as the scheduler starts `turn`: null for any other
   * turn, else the proof of its admission when it starts in that same tick.
   */
  claim(turn: Turn): { proof?: string } | null {
    if (!this.isQuotaResume(turn)) return null;
    const entry = this.#proofs.get(turn.id);
    this.#proofs.delete(turn.id);
    return entry?.fresh ? { proof: entry.proof } : {};
  }

  /**
   * The launch guard of a queued quota resume (`claim`), while it is still
   * queued, once its preparation is done: the proof it accepted, taken in
   * the same synchronous step that accepted it, else why not. What this
   * machine allows is checked every time. An admission proof taken in this
   * tick that still stands and no newer reading contradicts keeps its room;
   * after a preparation that `waited`, a remote parent, whose answer came
   * before that wait, is asked again. Otherwise its room is read again on
   * the effective model pinned at admission, the account's current reading
   * and the current route, then the parent asked again, all under one
   * snapshot. A resume admitted on its provider's reset (`quotaBasis`) is
   * never read: a provider may have no reader. It keeps that basis unless a
   * known reading contradicts it, and its parent is asked again as above.
   * The turn keeps its id and receipt.
   */
  async authorize(thread: ThreadSummary, turn: Turn, claim: { proof?: string }, waited: boolean, signal: AbortSignal): Promise<{ proof: string } | { refusal: string }> {
    const local = this.#localRefusal(thread, turn);
    if (local !== null) return { refusal: local };
    const proof = this.proof(thread, turn);
    const contradicted = this.#contradicted(thread, turn);
    const stands = claim.proof !== undefined && claim.proof === proof && !contradicted;
    if (stands && (!waited || this.core.delegation.remote.parentOf(thread.id) === undefined)) return { proof };
    if (contradicted && this.resetBasis(turn)) return { refusal: LIMIT_SWITCH_NO_QUOTA };
    return await this.#recheck(thread, turn, !stands, signal);
  }

  /**
   * At the launch boundary, synchronous, right before the driver: the proof
   * `authorize` accepted must still stand, else the resume does not go.
   */
  launchRefusal(thread: ThreadSummary, turn: Turn, proof: string): string | null {
    const local = this.#localRefusal(thread, turn);
    if (local !== null) return local;
    return this.proof(thread, turn) !== proof || this.#contradicted(thread, turn) ? 'its account, route or quota changed before it started' : null;
  }

  /** What this machine still allows, with no read: the Stop, the setting, the team and the pinned account. */
  #localRefusal(thread: ThreadSummary, turn: Turn): string | null {
    if (this.core.journal.stopRequested(turn.id)) return 'the turn was stopped';
    if (this.core.settings.get().autoResumeLimitedThreads === false) return 'automatic resume was turned off';
    if ((thread.parentThreadId || this.core.delegation.remote.parentOf(thread.id)) && !childMayRetry(this.core, thread)) return 'the subagent team no longer accepts work';
    const paused = userPausedTeam(this.core, thread.id);
    if (paused !== null) return paused;
    const execution = turn.execution;
    const pinned = execution ? { ...thread, providerId: execution.providerId, accountId: execution.accountId } : thread;
    if (!ownAccountUsable(this.core, pinned)) return ACCOUNT_UNAVAILABLE;
    // An older resume recorded no effective model: one left to Codex's configuration cannot say which bucket it would spend.
    const provider = this.core.providers.get(pinned.providerId);
    if (execution?.quotaResume !== true && execution?.effectiveModel === undefined && provider && codexOwn(pinned, provider)) return 'the model this resume was admitted to run is not recorded';
    return null;
  }

  /**
   * A reading known now that shows the pinned route spent: a window that
   * applies to it, unexpired, used up (`limitWindowsSpent`). An expired
   * window, or no reading, contradicts no reset.
   */
  #contradicted(thread: ThreadSummary, turn: Turn): boolean {
    const execution = turn.execution;
    const provider = this.core.providers.get(execution?.providerId ?? thread.providerId);
    if (!provider) return false;
    const model = execution?.effectiveModel ?? execution?.model ?? thread.model ?? defaultModel(provider);
    const route = this.#route(provider, model);
    if (route?.kind === 'gateway') {
      const gateway = this.core.quotas.gateway.state();
      return gateway.status === 'ready' && gatewayPoolSpent(matchGatewayProvider(gateway.providers, provider, model), route);
    }
    const accountId = execution?.accountId ?? thread.accountId;
    const known = route ? this.core.quotas.cached().find(row => row.accountId === accountId) : undefined;
    return known?.status === 'ready' && limitWindowsSpent(route!.windows(known));
  }

  /**
   * The proof read and answered for, from the step that accepted it, else
   * why not (`authorize`). `read` false keeps the room of a proof that still
   * stands, for a parent's answer only, until the proof changes. A reset
   * basis (`resetBasis`) is never read, and refused once a known reading
   * contradicts it. A parent out of reach (null, not a refusal) is asked
   * again after `LIMIT_RESUME.startDelayMs`, the turn still queued, once what
   * this machine allows and the room were checked again.
   */
  async #recheck(thread: ThreadSummary, turn: Turn, read: boolean, signal: AbortSignal): Promise<{ proof: string } | { refusal: string }> {
    const refusal = (reason: string) => ({ refusal: reason });
    const execution = turn.execution!;
    const pinned = { ...thread, providerId: execution.providerId, accountId: execution.accountId, model: execution.effectiveModel ?? execution.model };
    let exhausted = LIMIT_SWITCH_NO_QUOTA;
    for (let attempt = 0; attempt < ROUTE_READS; attempt++) {
      if (!ownAccountUsable(this.core, pinned)) return refusal(ACCOUNT_UNAVAILABLE);
      const local = attempt > 0 ? this.#localRefusal(thread, turn) : null;
      if (local !== null) return refusal(local);
      const reset = this.resetBasis(turn);
      const before = this.proof(thread, turn);
      const room = reset ? (this.#contradicted(thread, turn) ? null : {})
        : read || attempt > 0 ? await abortable(this.roomOn(pinned).catch(() => null), signal) : {};
      if (this.proof(thread, turn) !== before) { exhausted = LIMIT_SWITCH_NO_QUOTA; continue; }
      if (room === null) return refusal(LIMIT_SWITCH_NO_QUOTA);
      if (this.core.journal.stopRequested(turn.id)) return refusal('the subagent was stopped');
      const link = this.core.delegation.remote.parentOf(thread.id);
      if (link) {
        if (!childMayRetry(this.core, thread)) return refusal('the subagent team no longer accepts work');
        const allowed = await abortable(confirmQuotaResume(this.core, link, thread.id), signal);
        if (this.core.journal.stopRequested(turn.id)) return refusal('the subagent was stopped');
        if (this.proof(thread, turn) !== before) { exhausted = LIMIT_SWITCH_NO_QUOTA; continue; }
        if (!childMayRetry(this.core, thread)) return refusal('the subagent team no longer accepts work');
        if (allowed === null) {
          exhausted = PARENT_UNREACHABLE;
          if (attempt + 1 < ROUTE_READS) await abortable(Bun.sleep(LIMIT_RESUME.startDelayMs), signal);
          continue;
        }
        if (!allowed) return refusal(PARENT_REFUSED_RESUME);
        if (reset && this.#contradicted(thread, turn)) return refusal(LIMIT_SWITCH_NO_QUOTA);
      }
      const last = this.#localRefusal(thread, turn);
      return last !== null ? refusal(last) : { proof: before };
    }
    return refusal(exhausted);
  }

  /**
   * The route a selection's turns go by, as a stable name with no secret in
   * it: `native`, or the kind and origin of the gateway serving it
   * (`subscriptionProxyOrigin` leaves credentials out). A gateway that does
   * not serve the provider, or an OpenCode model of its own providers, leaves
   * it native.
   */
  routeOf(providerId: string, model: string | null): string {
    const provider = this.core.providers.get(providerId);
    const proxy = provider ? activeSubscriptionProxy(this.core, provider) : null;
    if (!provider || !proxy || (isOpenCode(provider.id) && !model?.startsWith(`${proxy.kind}/`))) return 'native';
    return `${proxy.kind}:${subscriptionProxyOrigin(proxy)}`;
  }

  /**
   * Whether `recorded` (`routeOf`) is still the route the selection goes by.
   * An older core recorded none: only a provider no gateway can serve rules
   * out a change.
   */
  sameRoute(providerId: string, model: string | null, recorded: string | undefined): boolean {
    if (recorded !== undefined) return recorded === this.routeOf(providerId, model);
    const provider = this.core.providers.get(providerId);
    return !!provider && provider.id !== 'muse' && !isOpenCode(provider.id) && !subscriptionProxyServes(provider);
  }

  /**
   * Whether `turn` still stands on the reset its provider reported, with no
   * read (`quotaBasis`): only on the route it was admitted for. An older
   * core's resume recorded no basis; its journal proves one only through its
   * own `limit-resume_` receipt, an opening that names the reset, not a
   * switch, and the failed turn's own selection.
   */
  resetBasis(turn: Turn): boolean {
    const execution = turn.execution;
    if (!execution) return false;
    const reset = execution.quotaBasis === 'reset' || (execution.quotaBasis === undefined && execution.quotaResume !== true && this.#legacyReset(turn));
    return reset && this.sameRoute(execution.providerId, execution.effectiveModel ?? execution.model, execution.quotaRoute);
  }

  #legacyReset(turn: Turn): boolean {
    const execution = turn.execution!;
    const ran = execution.operation === 'resume' ? this.admittedSource(turn)?.execution : undefined;
    if (!ran || ran.providerId !== execution.providerId || ran.accountId !== execution.accountId || ran.model !== execution.model) return false;
    for (const message of this.core.journal.walkTurnMessages(turn.threadId, turn.id, { blobs: false })) {
      const opening = message.parts[0];
      return message.role === 'system' && opening?.type === 'text' && opening.displayText === RESUME_TEXT.limit.label;
    }
    return false;
  }

  /** The failed turn of its own thread whose `limit-resume_` receipt `turn` holds, or null. */
  admittedSource(turn: Turn): Turn | null {
    const receipts = this.core.journal.db.query('SELECT request_id FROM turn_requests WHERE thread_id = ? AND turn_id = ?')
      .all(turn.threadId, turn.id) as { request_id: string }[];
    for (const { request_id: id } of receipts) {
      if (!id.startsWith(LIMIT_RESUME_REQUEST)) continue;
      const source = this.core.journal.getTurn(id.slice(LIMIT_RESUME_REQUEST.length));
      if (source?.threadId === turn.threadId && source.status === 'error') return source;
    }
    return null;
  }

  /** Only a fresh, ready reading of the selected route with usable subscription windows can confirm room. */
  async hasQuota(thread: ThreadSummary): Promise<boolean> {
    return await this.roomOn(thread) !== null;
  }

  /**
   * What a room read (`roomOn`) and a parent's answer given after it stand
   * for: the thread's selection, the generation of its account's readings
   * (`QuotaStore.generation`, which a reconnect as the same login changes)
   * and the route its provider is served by, including the proxy generation
   * when it uses one. Taken before the read and
   * compared after it and after that answer (`HandoffAdmission`,
   * `ResumePlanner`): another one means a fresh read and a fresh answer. Ids
   * and counters only, no credential.
   */
  snapshot(thread: ThreadSummary): string {
    const provider = this.core.providers.get(thread.providerId);
    const proxy = provider ? activeSubscriptionProxy(this.core, provider) : null;
    const route = proxy ? [proxy.kind, subscriptionProxyOrigin(proxy), this.core.quotas.gateway.generation()] : null;
    return JSON.stringify([thread.providerId, thread.accountId, thread.model, thread.selectionVersion ?? 0, this.core.quotas.generation(thread.accountId), route]);
  }

  /**
   * As `hasQuota`, null without room. Codex left to its own model gets the
   * model its configuration named as `model`: the resume must run that one,
   * since a saved session would keep the model it last ran.
   */
  async roomOn(thread: ThreadSummary): Promise<{ model?: string } | null> {
    const provider = this.core.providers.get(thread.providerId);
    if (!provider) return null;
    const model = await this.#effectiveModel(thread, provider);
    if (model === undefined) return null;
    const own = model !== null && codexOwn(thread, provider) ? { model } : {};
    // A gateway refresh can start or stop serving Muse natively: the room counts only for the route still in force after the read.
    for (let attempt = 0; attempt < ROUTE_READS; attempt++) {
      const proxy = this.core.settings.get().subscriptionProxy;
      // Muse's own reading stands only while a Douane in use still does not serve it natively: that refresh comes first,
      // so the account is read once the route is known, under the login it has then.
      const refreshed = provider.protocol === 'muse' && proxy?.enabled && proxy.kind === 'douane'
        ? await this.core.quotas.gateway.read(true).catch(() => null) : undefined;
      const served = activeSubscriptionProxy(this.core, provider)?.kind ?? null;
      const room = await this.#routeHasRoom(thread, provider, model, refreshed);
      if ((activeSubscriptionProxy(this.core, provider)?.kind ?? null) === served) return room ? own : null;
    }
    return null;
  }

  /**
   * The model the thread's turn would run. Codex left to its own model runs
   * what its configuration names for this account and folder: that bucket is
   * the one to check, and undefined when Codex cannot say.
   */
  async #effectiveModel(thread: ThreadSummary, provider: ProviderDescriptor): Promise<string | null | undefined> {
    if (!codexOwn(thread, provider)) return thread.model ?? defaultModel(provider);
    const account = this.core.journal.getAccount(thread.accountId);
    return account === null ? undefined : await codexOwnModel(this.core, account, thread.cwd) ?? undefined;
  }

  /** `refreshed`: the gateway read this check just made, or null when it failed. */
  async #routeHasRoom(thread: ThreadSummary, provider: ProviderDescriptor, model: string | null, refreshed?: SubscriptionProxyQuotas | null): Promise<boolean> {
    const route = this.#route(provider, model);
    if (route?.kind === 'gateway') {
      const gateway = refreshed === undefined ? await this.core.quotas.gateway.read(true) : refreshed;
      return gatewayPoolHasRoom(gateway?.status === 'ready' ? matchGatewayProvider(gateway.providers, provider, model) : null, route);
    }
    if (!route) return false;
    const quota = await this.core.quotas.readCurrent(thread.accountId);
    return quota?.status === 'ready' && limitWindowsHaveRoom(route.windows(quota));
  }

  #route(provider: ProviderDescriptor, model: string | null): LimitQuotaRoute | null {
    return limitQuotaRoute(provider, model, activeSubscriptionProxy(this.core, provider), isOpenCode(provider.id));
  }

  /** Read before settling the child so waits cannot mistake it for a final result. */
  async prepareChild(thread: ThreadSummary, turn: Turn, resetsAt: number | null, signal: AbortSignal): Promise<(() => (() => void) | undefined) | undefined> {
    const delegation = this.core.delegation;
    if (!delegation.delegated(thread.id) && !delegation.remote.parentOf(thread.id)) return;
    const operation = turn.execution?.operation;
    if (operation !== undefined && operation !== 'resume' && operation !== 'delegation') return;
    if (this.core.settings.get().autoResumeLimitedThreads === false || !childMayRetry(this.core, thread) || signal.aborted) return;
    try {
      const reset = await abortable(this.resetOf(thread, turn, resetsAt), signal);
      return () => signal.aborted ? undefined : this.plan(thread.id, turn, reset, true);
    } catch (error) {
      if (!signal.aborted) this.planFailed(thread.id, error);
    }
  }

  private async resetOf(thread: ThreadSummary, turn: Turn, reported: number | null): Promise<number | null> {
    const failedAt = turn.finishedAt ?? Date.now();
    if (reported !== null && reported > failedAt) return reported;
    const providerId = turn.execution?.providerId ?? thread.providerId;
    const accountId = turn.execution?.accountId ?? thread.accountId;
    // The bucket of the model the turn ran, which a resume on Codex's own model read from its configuration.
    const model = turn.execution ? turn.execution.effectiveModel ?? turn.execution.model : thread.model;
    return await this.spentWindowReset(providerId, accountId, model, failedAt) ?? reported;
  }

  private planFailed(threadId: string, error: unknown): void {
    this.resumes.log('warn', threadId, `Planning the usage limit resume failed: ${messageOf(error)}`, 'failed', null, {}, 'limit');
  }

  private plan(threadId: string, turn: Turn, resetsAt: number | null, delegate: boolean): (() => void) | undefined {
    if (this.core.journal.isClosed()) return;
    if (this.core.settings.get().autoResumeLimitedThreads === false) return;
    const thread = this.core.journal.getThread(threadId);
    // The user moved on while the reset was read.
    if (thread === null || thread.archived || this.resumes.lastTurn(threadId)?.id !== turn.id) return;
    if (delegate && !childMayRetry(this.core, thread)) return;
    // A child whose owner switched it while its reset was read, before its failure settled (`stageSelectionChange` found no failed turn then):
    // the new selection is checked as soon as it settles, whatever the old reset; the old account's is never resumed on.
    const ran = turn.execution;
    if (delegate && ran && (thread.providerId !== ran.providerId || thread.accountId !== ran.accountId || thread.model !== ran.model)) {
      return this.core.journal.stopRequested(turn.id) ? undefined : this.#stageSwitched(thread, turn, true);
    }
    const skip = (message: string, reason: string): undefined => {
      if (!delegate) this.resumes.offer(turn, { kind: 'usage-limit', resetsAt, detail: message });
      this.resumes.log('info', threadId, `Turn ${turn.id}: ${message}`, 'skipped', null, { reason }, 'limit');
      return undefined;
    };
    const failedAt = turn.finishedAt ?? Date.now();
    if (resetsAt === null) return skip('the quota reset time is unknown', 'unknown-reset');
    // A failure that reports a window already reset would resume at once and fail again: no loop.
    if (resetsAt <= failedAt) return skip('the reported quota window already reset', 'expired-window');
    const resumed = this.resumes.entry(threadId)?.resumedWindow;
    if (resumed !== undefined && Math.abs(resumed - resetsAt) < SAME_WINDOW_MS) return skip('the thread already resumed once for this quota window', 'same-window');
    if (!delegate && this.resumes.recoveryOf(thread)?.resetsAt !== resetsAt) this.resumes.offer(turn, { kind: 'usage-limit', resetsAt });
    const at = resetsAt + LIMIT_RESUME.marginMs;
    return this.resumes.stageSchedule(threadId, turn, {
      reason: 'limit', at, prompt: RESUME_TEXT.limit.prompt, resetsAt,
      ...(delegate ? { delegated: true } : {}),
      selection: {
        providerId: turn.execution?.providerId ?? thread.providerId,
        accountId: turn.execution?.accountId ?? thread.accountId,
        model: turn.execution ? turn.execution.model : thread.model,
        // The resume runs again the model whose window it waits for.
        ...(turn.execution?.effectiveModel === undefined ? {} : { effectiveModel: turn.execution.effectiveModel }),
        sessionGeneration: thread.sessionGeneration ?? 0,
        // Anchored now: a resume whose route changed while it waited reads its room.
        route: this.routeOf(turn.execution?.providerId ?? thread.providerId, turn.execution?.effectiveModel ?? (turn.execution ? turn.execution.model : thread.model)),
      },
    }, `Turn ${turn.id} failed on a usage limit; the thread resumes at ${new Date(at).toISOString()}`);
  }

  /**
   * The reset of the latest future spent window of the turn's account (or
   * Douane pool when the provider routes through Douane), or null when none is
   * spent or none could be read.
   */
  private async spentWindowReset(providerId: string, accountId: string, model: string | null, failedAt: number): Promise<number | null> {
    const provider = this.core.providers.get(providerId);
    if (!provider) return null;
    const selected = model ?? defaultModel(provider);
    const route = this.#route(provider, selected);
    if (!route) return null;
    if (route.kind === 'gateway') {
      const gateway = await this.core.quotas.gateway.read(true).catch(() => null);
      if (gateway && gateway.providers.length > 0) {
        const matched = matchGatewayProvider(gateway.providers, provider, selected);
        if (matched !== null) return gatewayPoolReset(matched, failedAt, route.windows);
      }
      return null;
    }
    const quota = await this.core.quotas.readAccount(accountId, true, true).catch(() => null);
    let latest: number | null = null;
    for (const window of quota ? route.windows(quota) : []) {
      if (window.usedPercent < 100 || window.resetsAt === null || window.resetsAt <= failedAt) continue;
      if (latest === null || window.resetsAt > latest) latest = window.resetsAt;
    }
    return latest;
  }
}

/**
 * In a Douane pool, one entry is blocked until its latest spent window resets,
 * and the pool as a whole unblocks as soon as the earliest active entry does.
 */
function gatewayPoolReset(provider: GatewayQuotaProvider, failedAt: number, applicable: (windows: QuotaWindow[]) => QuotaWindow[]): number | null {
  let earliest: number | null = null;
  for (const entry of provider.entries) {
    if (entry.status === 'disabled') continue;
    let blocking: number | null = null;
    for (const window of applicable(entry.windows)) {
      if (window.usedPercent < 100 || window.resetsAt === null || window.resetsAt <= failedAt) continue;
      if (blocking === null || window.resetsAt > blocking) blocking = window.resetsAt;
    }
    if (blocking !== null && (earliest === null || blocking < earliest)) earliest = blocking;
  }
  return earliest;
}

/** Codex left to its own model: it runs what its configuration names. */
function codexOwn(thread: ThreadSummary, provider: ProviderDescriptor): boolean {
  return provider.protocol === 'codex-appserver' && (thread.model === null || thread.model === AGENT_OWN_MODEL);
}
