import { gatewayPoolHasRoom, LIMIT_SWITCH_NO_QUOTA, limitQuotaRoute, limitWindowsHaveRoom, matchGatewayProvider, subscriptionProxyOf, threadActive, type Thread, type ThreadRetry } from '@boite/contracts';
import { gatewayQuotas, isOpenCodeProvider, quotas } from './accounts';
import type { FakeContext, FakeMethods } from './context';
import { delegationConfig } from './delegation';
import { failLastTurn, interruptedInput } from './recovery';

const MINUTE = 60_000;

/**
 * `?retry=capacity` shows a running thread waiting for its second try after
 * the model was at capacity, `?retry=usage-limit` a failed thread that resumes
 * once its usage window resets, `?retry=usage-retry` one waiting for a second
 * try after the reset still refused, `?retry=usage-unknown` one whose reset time is
 * unknown, which only a switch resumes, `?retry=auto-continue` a failed thread
 * that resumes by itself in a minute: the core's automatic retries, for captures.
 */
export function seedRetry(ctx: FakeContext): void {
  const kind = new URLSearchParams(typeof location === 'undefined' ? '' : location.search).get('retry');
  if (kind !== 'capacity' && kind !== 'usage-limit' && kind !== 'usage-retry' && kind !== 'usage-switch' && kind !== 'usage-unknown' && kind !== 'auto-continue') return;
  const thread = ctx.threads.get(kind === 'capacity' ? 't-scheduler' : 't-trace');
  const turn = thread?.turns.at(-1);
  if (!thread || !turn) return;
  // Real time, not the fake's clock: the banner counts down against the screen's own.
  const now = Date.now();
  const retry: ThreadRetry | null = kind === 'capacity'
    ? { kind, turnId: turn.id, at: now + 2 * MINUTE, attempt: 2, attempts: 3, resetsAt: null }
    : kind === 'auto-continue'
      ? { kind, turnId: turn.id, at: now + MINUTE, attempt: 1, attempts: 2, resetsAt: null }
      : kind === 'usage-unknown' ? null
        : kind === 'usage-retry'
          ? { kind: 'usage-limit', turnId: turn.id, at: now + 2 * MINUTE, attempt: 2, attempts: 4, resetsAt: now - MINUTE }
          : { kind: 'usage-limit', turnId: turn.id, at: kind === 'usage-switch' ? now : now + 95 * MINUTE, attempt: 1, attempts: kind === 'usage-switch' ? 1 : 4, resetsAt: kind === 'usage-switch' ? null : now + 94 * MINUTE };
  // As the core plans it: after a failure, which the answer's card draws, and with the turn offered for a manual resume.
  if (retry?.kind === 'auto-continue') {
    failLastTurn(ctx, thread.id, 'API Error: 502 Bad Gateway');
    thread.recovery = { kind: 'interrupted', turnId: turn.id };
  }
  thread.retry = retry;
  if (retry === null || retry.kind === 'usage-limit') {
    thread.status = 'error';
    thread.providerId = 'claude';
    thread.accountId = 'a-claude-main';
    thread.model = 'claude-sonnet-5-5';
    turn.status = 'error';
    // As `LimitResumes.plan`: a reset nobody reported plans nothing, and says why.
    thread.recovery = retry === null
      ? { kind: 'usage-limit', turnId: turn.id, resetsAt: null, detail: 'the quota reset time is unknown' }
      : { kind: 'usage-limit', turnId: retry.turnId, resetsAt: retry.resetsAt !== null && retry.resetsAt > now ? retry.resetsAt : null };
  }
}

/** As the core's `handled`: the limited turn a switch no longer resumes. */
const handled = new WeakMap<Thread, string>();

/**
 * As `LimitResumes.stageSelectionChange`: a new account or model on a thread
 * a usage limit stopped replaces its reset timer with a quota check, which
 * the update answers and which runs once it is saved.
 */
export function retargetLimitRetry(ctx: FakeContext, thread: Thread): void {
  if (thread.archived || ctx.settings.autoResumeLimitedThreads === false) return;
  const recovery = thread.recovery;
  const source = lastTurn(thread);
  if (recovery?.kind !== 'usage-limit' || source?.id !== recovery.turnId || source.status !== 'error') return;
  const planned = thread.retry?.kind === 'usage-limit' && thread.retry.turnId === source.id;
  if (!planned && handled.get(thread) === source.id) return;
  const retry: ThreadRetry = { kind: 'usage-limit', turnId: source.id, at: Date.now(), attempt: 1, attempts: 1, resetsAt: null };
  thread.retry = retry;
  // A switch drops the old reset: the recovery no longer shows when the spent window comes back.
  thread.recovery = { kind: 'usage-limit', turnId: source.id, resetsAt: null };
  handled.set(thread, source.id);
  setTimeout(() => checkSwitch(ctx, thread, retry), 0);
}

/** As `ResumePlanner.#fire` and `#checkQuota`: Stop, a new message or another switch replaced `retry`. */
function checkSwitch(ctx: FakeContext, thread: Thread, retry: ThreadRetry): void {
  if (thread.retry !== retry) return;
  const refusal = switchRefusal(ctx, thread, retry.turnId);
  if (refusal !== null) cancelLimitRetry(thread, refusal);
  else if (!confirmedRoom(ctx, thread)) cancelLimitRetry(thread, LIMIT_SWITCH_NO_QUOTA, true);
  else {
    const { text, attachments } = interruptedInput(thread, retry.turnId);
    try {
      ctx.startTurn(thread.id, `Continue the interrupted task.\n\n${text}`, attachments, 'resume', undefined, undefined, [], false, 'Resumed after switching away from a usage limit');
      return;
    } catch (error) {
      // Refused before admission: a later switch to a selection that can take the request may still resume it.
      cancelLimitRetry(thread, error instanceof Error ? error.message : String(error), true);
    }
  }
  ctx.touch(thread);
}

function switchRefusal(ctx: FakeContext, thread: Thread, turnId: string): string | null {
  if (ctx.settings.autoResumeLimitedThreads === false) return 'automatic resume was turned off';
  if (thread.archived) return 'the thread was archived';
  if (threadActive(thread.status)) return 'the thread is busy';
  const source = lastTurn(thread);
  if (source?.id !== turnId) return 'the thread was answered since';
  if (source.status !== 'error') return 'the turn is no longer the failed one';
  const account = ctx.accounts.find(entry => entry.id === thread.accountId);
  if (!account || account.providerId !== thread.providerId || ('status' in account && account.status === 'unauthenticated')) return 'the selected account is no longer available';
  if ([...ctx.pendingPermissions.values()].some(entry => entry.request.threadId === thread.id) ||
    [...ctx.pendingQuestions.values()].some(entry => entry.request.threadId === thread.id && !entry.request.async)) return 'a card waits for the user';
  if (delegationConfig(ctx, thread.parentThreadId ?? thread.id).paused) return 'the user paused its subagent team';
  return null;
}

/** As `LimitResumes.hasQuota`: only a ready reading of the selected route with usable windows confirms room. */
function confirmedRoom(ctx: FakeContext, thread: Thread): boolean {
  const provider = ctx.providers.find(entry => entry.id === thread.providerId);
  if (!provider) return false;
  const model = thread.model ?? provider.models.find(entry => entry.default === true)?.id ?? provider.models[0]?.id ?? null;
  const gateway = gatewayQuotas(ctx);
  const route = limitQuotaRoute(provider, model, subscriptionProxyOf(ctx.settings, provider, gateway), isOpenCodeProvider(provider.id));
  if (route?.kind === 'gateway') return gatewayPoolHasRoom(gateway.status === 'ready' ? matchGatewayProvider(gateway.providers, provider, model) : null, route);
  const quota = route && quotas(ctx).find(row => row.accountId === thread.accountId);
  return route?.kind === 'account' && quota?.status === 'ready' && limitWindowsHaveRoom(route.windows(quota));
}

function lastTurn(thread: Thread) {
  return thread.turns.findLast(turn => turn.execution?.operation !== 'keepalive');
}

/** As `ResumePlanner.cancel`: a planned resume, or a limit a switch could still resume, ends with `reason`. */
export function cancelLimitRetry(thread: Thread, reason: string, allowAnotherSwitch = false): boolean {
  const recovery = thread.recovery;
  if (recovery?.kind !== 'usage-limit') return false;
  const planned = thread.retry?.kind === 'usage-limit' && thread.retry.turnId === recovery.turnId;
  if (!planned && handled.get(thread) === recovery.turnId) return false;
  thread.retry = null;
  thread.recovery = { ...recovery, detail: reason };
  if (allowAnotherSwitch) handled.delete(thread);
  else handled.set(thread, recovery.turnId);
  return true;
}

/** As `LimitResumes`: automatic resume turned off cancels every limit resume. */
export function cancelLimitRetries(ctx: FakeContext, reason: string): void {
  for (const thread of ctx.threads.values()) if (cancelLimitRetry(thread, reason)) ctx.touch(thread);
}

export function planRetry(ctx: FakeContext, threadId: string, retry: ThreadRetry): void {
  const thread = ctx.thread(threadId);
  thread.retry = retry;
  ctx.touch(thread);
}

/** As the core: a planned retry goes; a capacity retry's turn then fails with the refusal. */
export function retryMethods(ctx: FakeContext): Pick<FakeMethods, 'turns.cancelRetry'> {
  return {
    'turns.cancelRetry': async ({ threadId }) => {
      const thread = ctx.thread(threadId);
      if (!cancelLimitRetry(thread, 'the user cancelled automatic resume')) {
        if (!thread.retry) return { cancelled: false };
        thread.retry = null;
      }
      ctx.touch(thread);
      return { cancelled: true };
    },
  };
}
