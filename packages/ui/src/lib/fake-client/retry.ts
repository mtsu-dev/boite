import type { Thread, ThreadRetry } from '@boite/contracts';
import { quotas } from './accounts';
import type { FakeContext, FakeMethods } from './context';
import { delegationConfig } from './delegation';
import { interruptedInput } from './recovery';

const MINUTE = 60_000;
const NO_QUOTA = 'the selected account or model has no confirmed quota left';

/**
 * `?retry=capacity` shows a running thread waiting for its second try after
 * the model was at capacity, `?retry=usage-limit` a failed thread that resumes
 * once its usage window resets, `?retry=auto-continue` a failed thread that
 * resumes by itself in a minute: the core's automatic retries, for captures.
 */
export function seedRetry(ctx: FakeContext): void {
  const kind = new URLSearchParams(typeof location === 'undefined' ? '' : location.search).get('retry');
  if (kind !== 'capacity' && kind !== 'usage-limit' && kind !== 'usage-switch' && kind !== 'auto-continue') return;
  const thread = ctx.threads.get(kind === 'capacity' ? 't-scheduler' : 't-trace');
  const turn = thread?.turns.at(-1);
  if (!thread || !turn) return;
  // Real time, not the fake's clock: the banner counts down against the screen's own.
  const now = Date.now();
  const retry: ThreadRetry = kind === 'capacity'
    ? { kind, turnId: turn.id, at: now + 2 * MINUTE, attempt: 2, attempts: 3, resetsAt: null }
    : kind === 'auto-continue'
      ? { kind, turnId: turn.id, at: now + MINUTE, attempt: 1, attempts: 2, resetsAt: null }
      : { kind: 'usage-limit', turnId: turn.id, at: kind === 'usage-switch' ? now : now + 95 * MINUTE, attempt: 1, attempts: 1, resetsAt: kind === 'usage-switch' ? null : now + 94 * MINUTE };
  thread.retry = retry;
  if (retry.kind === 'usage-limit') {
    thread.status = 'error';
    thread.providerId = 'claude';
    thread.accountId = 'a-claude-main';
    thread.model = 'claude-sonnet-5-5';
    turn.status = 'error';
    thread.recovery = { kind: retry.kind, turnId: retry.turnId, resetsAt: retry.resetsAt };
  }
}

/** Retarget a seeded usage retry when the conversation picker changes its selection. */
export function retargetLimitRetry(ctx: FakeContext, thread: Thread): void {
  const recovery = thread.recovery;
  if (recovery?.kind !== 'usage-limit' || (thread.retry?.kind !== 'usage-limit' && recovery.detail !== NO_QUOTA)) return;
  const source = thread.turns.findLast(turn => turn.execution?.operation !== 'keepalive');
  if (ctx.settings.autoResumeLimitedThreads === false || thread.archived || thread.status !== 'error' ||
      source?.id !== recovery.turnId || source.status !== 'error' || delegationConfig(ctx, thread.parentThreadId ?? thread.id).paused ||
      [...ctx.pendingPermissions.values()].some(entry => entry.request.threadId === thread.id) ||
      [...ctx.pendingQuestions.values()].some(entry => entry.request.threadId === thread.id && !entry.request.async)) {
    cancelLimitRetry(thread, 'the thread cannot resume automatically');
    return;
  }
  const quota = quotas(ctx).find(row => row.accountId === thread.accountId);
  if (quota?.status !== 'ready' || quota.windows.length === 0 || quota.windows.some(window => window.usedPercent >= 100)) {
    cancelLimitRetry(thread, NO_QUOTA);
    return;
  }
  const { text, attachments } = interruptedInput(thread, source.id);
  try {
    ctx.startTurn(thread.id, `Continue the interrupted task.\n\n${text}`, attachments, 'resume', undefined, undefined, [], false, 'Resumed after switching away from a usage limit');
  } catch { cancelLimitRetry(thread, 'the selected account or model could not start'); }
}

export function cancelLimitRetry(thread: Thread, reason: string): boolean {
  const recovery = thread.recovery;
  if (recovery?.kind !== 'usage-limit' || (thread.retry?.kind !== 'usage-limit' && recovery.detail !== NO_QUOTA)) return false;
  thread.retry = null;
  thread.recovery = { ...recovery, detail: reason };
  return true;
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
