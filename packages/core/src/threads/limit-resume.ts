import type { GatewayQuotaProvider, ProviderDescriptor, Settings, ThreadSummary, Turn } from '@boite/contracts';
import { abortable } from '../abortable.ts';
import type { Core } from '../core.ts';
import { childMayRetry } from '../delegation/interruption.ts';
import { messageOf } from '../errors.ts';
import { activeSubscriptionProxy } from '../subscription-proxy.ts';
import { RESUME_TEXT } from './resume-text.ts';
import { RESUME_TIMING, type ResumePlanner } from './resume.ts';

/** Mutable so a test can shorten them (`threads/resume.ts`). */
export const LIMIT_RESUME = RESUME_TIMING.limit;

/** Two readings of the same window can differ by the second their reset was rounded to. */
const SAME_WINDOW_MS = 120_000;

/**
 * Automatic resume after a usage limit (`autoResumeLimitedThreads`, on unless
 * set to `false`). A turn that failed on a spent subscription window plans one
 * resume for its thread, a little after that window resets: the reset the agent
 * reported, else the spent window of the account's quota reading (or Douane
 * pool when routed through Douane). `ResumePlanner` journals the plan and
 * checks everything again when it fires: a thread answered, stopped, archived,
 * switched to another account, model or provider, a paused team or a pending
 * approval cancels it. A failure that reports a window already reset plans
 * nothing, and a thread resumes once per window, so a limit never turns into
 * a retry loop.
 */
export class LimitResumes {
  constructor(private readonly core: Core, private readonly resumes: ResumePlanner) {
    // A setting that rolls back keeps the plans.
    core.bus.onCommitted((name, payload) => {
      if (name === 'settings.updated' && (payload as Settings).autoResumeLimitedThreads === false) {
        resumes.cancelAll('automatic resume was turned off', plan => plan.reason === 'limit');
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
    try {
      this.plan(thread.id, turn, await this.resetOf(thread, turn, resetsAt), false)?.();
    } catch (error) {
      this.planFailed(thread.id, error);
    }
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
    const model = turn.execution ? turn.execution.model : thread.model;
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
    const proxy = provider ? activeSubscriptionProxy(this.core, provider) : null;
    if (proxy?.kind === 'douane' && provider) {
      const gateway = await this.core.quotas.gateway.read(true).catch(() => null);
      if (gateway && gateway.providers.length > 0) {
        const matched = matchGatewayProvider(gateway.providers, provider, model);
        if (matched !== null) return gatewayPoolReset(matched, failedAt);
      }
      return null;
    }
    const quota = await this.core.quotas.readAccount(accountId, true, true).catch(() => null);
    let latest: number | null = null;
    for (const window of quota?.windows ?? []) {
      if (window.usedPercent < 100 || window.resetsAt === null || window.resetsAt <= failedAt) continue;
      if (latest === null || window.resetsAt > latest) latest = window.resetsAt;
    }
    return latest;
  }
}

const GATEWAY_ALIAS: Record<string, string[]> = {
  grok: ['xai', 'grok'],
  anthropic: ['claude', 'anthropic'],
  openai: ['codex', 'openai'],
};

function gatewayCandidates(provider: ProviderDescriptor, model: string | null): string[] {
  const out: string[] = [];
  const add = (id: string | null | undefined): void => {
    if (!id) return;
    const lower = id.toLowerCase();
    if (!out.includes(lower)) out.push(lower);
    for (const alias of GATEWAY_ALIAS[lower] ?? []) if (!out.includes(alias)) out.push(alias);
  };
  if (model) {
    const stripped = model.replace(/^douane\//i, '');
    const slash = stripped.indexOf('/');
    if (slash > 0) add(stripped.slice(0, slash));
  }
  add(provider.id);
  if (provider.protocol === 'claude-sdk') add('claude');
  if (provider.protocol === 'codex-appserver') add('codex');
  return out;
}

function matchGatewayProvider(providers: GatewayQuotaProvider[], provider: ProviderDescriptor, model: string | null): GatewayQuotaProvider | null {
  for (const candidate of gatewayCandidates(provider, model)) {
    const found = providers.find((entry) => entry.providerId.toLowerCase() === candidate);
    if (found !== undefined) return found;
  }
  return null;
}

/**
 * In a Douane pool, one entry is blocked until its latest spent window resets,
 * and the pool as a whole unblocks as soon as the earliest active entry does.
 */
function gatewayPoolReset(provider: GatewayQuotaProvider, failedAt: number): number | null {
  let earliest: number | null = null;
  for (const entry of provider.entries) {
    if (entry.status === 'disabled') continue;
    let blocking: number | null = null;
    for (const window of entry.windows) {
      if (window.usedPercent < 100 || window.resetsAt === null || window.resetsAt <= failedAt) continue;
      if (blocking === null || window.resetsAt > blocking) blocking = window.resetsAt;
    }
    if (blocking !== null && (earliest === null || blocking < earliest)) earliest = blocking;
  }
  return earliest;
}
