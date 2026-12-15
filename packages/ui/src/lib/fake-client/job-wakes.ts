import { JOB_WAKE_ID_MAX, JOB_WAKE_PENDING_MAX, JOB_WAKE_SEEN, RpcErrorCode, jobWakePrompt, jobWakeText, threadActive, type JobWakeResult, type RpcParams, type ThreadId } from '@boite/contracts';
import { RpcFailure } from '../client';
import { coordinationConfig } from './coordination';
import type { FakeContext } from './context';

/** The core's `threads/job-wakes.ts` label for the turn a job wake opens. */
const LABEL = 'Job ended';

/** `held`: Stopped and not prompted since, the core's `backgroundLosses.held`. */
interface Entry { pending: { job: string; text: string }[]; seen: string[]; waiting: boolean; held: boolean }
const entries = new WeakMap<FakeContext, Map<ThreadId, Entry>>();

function entryOf(ctx: FakeContext, threadId: ThreadId): Entry {
  let threads = entries.get(ctx);
  if (!threads) entries.set(ctx, threads = new Map());
  let entry = threads.get(threadId);
  if (!entry) threads.set(threadId, entry = { pending: [], seen: [], waiting: false, held: false });
  return entry;
}

/** The core's `delegation.delegated`: a child its parent delegated, not a workflow step or a reviewer. */
function delegated(ctx: FakeContext, threadId: ThreadId, parentId: ThreadId | null | undefined): boolean {
  return !!parentId && (ctx.delegationAgents.get(parentId) ?? []).some(row => row.threadId === threadId);
}

/** One turn for every pending job of a free thread; a busy one waits for its turn end, as the core does. */
function deliver(ctx: FakeContext, threadId: ThreadId): string | null {
  const thread = ctx.threads.get(threadId);
  const entry = entryOf(ctx, threadId);
  if (!thread || thread.archived) { entry.pending = []; return null; }
  if (!entry.pending.length) return null;
  if (threadActive(thread.status) || ctx.inFlight.has(threadId)) {
    if (!entry.waiting) {
      entry.waiting = true;
      const off = ctx.bus.observe('turn.finished', turn => {
        if (turn.threadId !== threadId) return;
        off();
        entry.waiting = false;
        queueMicrotask(() => { try { deliver(ctx, threadId); } catch { /* the wake stays for the next turn end */ } });
      });
    }
    return null;
  }
  try {
    const turn = ctx.startTurn(threadId, jobWakePrompt(entry.pending, delegated(ctx, threadId, thread.parentThreadId)), [], 'background', undefined, undefined, [], false, LABEL);
    entry.pending = [];
    return turn.id;
  } catch {
    // As the core: nothing was queued, the wake stays for the thread's next turn end.
    return null;
  }
}

/** Stop in the fake core: the pending wakes go, and new ones are ignored until the user writes. Whether one went. */
export function fakeJobWakesStopped(ctx: FakeContext, threadId: ThreadId): boolean {
  const entry = entryOf(ctx, threadId);
  const dropped = entry.pending.length > 0;
  entry.pending = [];
  entry.held = true;
  return dropped;
}

/** The user's own prompt lifts Stop's hold. */
export function fakeJobWakesPrompted(ctx: FakeContext, threadId: ThreadId): void {
  const entry = entries.get(ctx)?.get(threadId);
  if (entry) entry.held = false;
}

/** `threads.jobWake` in the fake core: the same outcomes as `JobWakes.take`. */
export function fakeJobWake(ctx: FakeContext, params: RpcParams<'threads.jobWake'>): JobWakeResult {
  if (typeof params.job !== 'string' || !params.job || params.job.length > JOB_WAKE_ID_MAX || !/^[\w.:-]+$/.test(params.job)) {
    throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'job: expected a BoiteOS job id such as j123', data: { field: 'job', expected: 'a BoiteOS job id' } });
  }
  if (typeof params.text !== 'string') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'text: expected a string', data: { field: 'text' } });
  const thread = ctx.threads.get(params.threadId);
  if (!thread || ctx.deletedThreads.has(params.threadId)) return { outcome: 'ignored', reason: 'unknown or deleted thread' };
  if (thread.archived) return { outcome: 'ignored', reason: 'archived thread' };
  if (thread.parentThreadId && !delegated(ctx, thread.id, thread.parentThreadId)) return { outcome: 'ignored', reason: 'a workflow step or a reviewer answers its run once' };
  if (thread.machineMove?.status === 'moved') return { outcome: 'ignored', reason: 'the thread moved to another machine' };
  if (coordinationConfig(ctx, thread.id).paused || entries.get(ctx)?.get(thread.id)?.held) return { outcome: 'ignored', reason: 'the thread is paused' };
  const entry = entryOf(ctx, thread.id);
  if (entry.seen.includes(params.job)) return { outcome: 'duplicate' };
  const text = jobWakeText(params.text.trim());
  if (!text) return { outcome: 'ignored', reason: 'empty text' };
  entry.seen = [...entry.seen, params.job].slice(-JOB_WAKE_SEEN);
  entry.pending.push({ job: params.job, text: entry.pending.length < JOB_WAKE_PENDING_MAX ? text : '' });
  const turnId = deliver(ctx, thread.id);
  return turnId ? { outcome: 'started', turnId } : { outcome: 'queued' };
}
