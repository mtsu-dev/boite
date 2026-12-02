import { gatewayPoolHasRoom, LIMIT_SWITCH_NO_QUOTA, limitQuotaRoute, limitWindowsHaveRoom, matchGatewayProvider, type GatewayQuotaProvider, type LimitQuotaRoute, type ProviderDescriptor, type QuotaWindow, type Settings, type SubscriptionProxyQuotas, type ThreadSummary, type Turn, type TurnId } from '@boite/contracts';
import { abortable } from '../abortable.ts';
import type { Core } from '../core.ts';
import { childMayRetry } from '../delegation/interruption.ts';
import { confirmQuotaResume, PARENT_REFUSED_RESUME, quotaResumeAssignment } from '../delegation/quota-resume.ts';
import { ACCOUNT_UNAVAILABLE, ownAccountUsable } from './account-fallback.ts';
import { messageOf } from '../errors.ts';
import { isOpenCode } from '../providers/opencode.ts';
import { AGENT_OWN_MODEL } from '../drivers/codex/protocol.ts';
import { codexOwnModel } from '../quotas.ts';
import { activeSubscriptionProxy } from '../subscription-proxy.ts';
import { RESUME_TEXT } from './resume-text.ts';
import { RESUME_TIMING, type ResumePlanner } from './resume.ts';
import { defaultModel } from './selection.ts';

/** Mutable so a test can shorten them (`threads/resume.ts`). */
export const LIMIT_RESUME = RESUME_TIMING.limit;

/** Two readings of the same window can differ by the second their reset was rounded to. */
const SAME_WINDOW_MS = 120_000;
/** A route a gateway refresh keeps changing confirms nothing after this many reads. */
const ROUTE_READS = 3;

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
   * in memory from its admission to its dispatch. A turn without one, from a
   * previous core or an older receipt, is checked again (`dispatchRefusal`).
   */
  readonly #proofs = new Map<TurnId, string>();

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
    if (turn.execution?.quotaResume) this.#proofs.set(turn.id, this.proof(thread, turn));
  }

  /**
   * Just before a queued quota resume reaches its agent: null when the proof
   * taken at its admission still stands, else why it must not run. A changed
   * or missing proof is checked once more on the effective model pinned at
   * admission, the account's current reading and the current route, then
   * the parent's Stop and assignment decision again, all under one snapshot.
   * The turn keeps its id and receipt either way.
   */
  dispatchRefusal(thread: ThreadSummary, turn: Turn, signal: AbortSignal): Promise<string | null> | null {
    if (!turn.execution?.quotaResume) return null;
    const proof = this.#proofs.get(turn.id);
    this.#proofs.delete(turn.id);
    // Synchronous when it stands: an unchanged proof neither reads nor waits.
    if (proof !== undefined && proof === this.proof(thread, turn)) return null;
    return this.#recheck(thread, turn, signal);
  }

  async #recheck(thread: ThreadSummary, turn: Turn, signal: AbortSignal): Promise<string | null> {
    const execution = turn.execution!;
    const pinned = { ...thread, providerId: execution.providerId, accountId: execution.accountId, model: execution.effectiveModel ?? execution.model };
    for (let attempt = 0; attempt < ROUTE_READS; attempt++) {
      if (!ownAccountUsable(this.core, pinned)) return ACCOUNT_UNAVAILABLE;
      const before = this.proof(thread, turn);
      const room = await abortable(this.roomOn(pinned).catch(() => null), signal);
      if (this.proof(thread, turn) !== before) continue;
      if (room === null) return LIMIT_SWITCH_NO_QUOTA;
      if (this.core.journal.stopRequested(turn.id)) return 'the subagent was stopped';
      const link = this.core.delegation.remote.parentOf(thread.id);
      if (link) {
        if (!childMayRetry(this.core, thread)) return 'the subagent team no longer accepts work';
        const allowed = await abortable(confirmQuotaResume(this.core, link, thread.id), signal);
        if (this.core.journal.stopRequested(turn.id)) return 'the subagent was stopped';
        if (this.proof(thread, turn) !== before) continue;
        if (!childMayRetry(this.core, thread)) return 'the subagent team no longer accepts work';
        if (allowed !== true) return PARENT_REFUSED_RESUME;
      }
      return null;
    }
    return LIMIT_SWITCH_NO_QUOTA;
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
    const route = proxy ? [proxy.kind, this.core.quotas.gateway.generation()] : null;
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
