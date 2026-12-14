import { JOB_WAKE_ID_MAX, JOB_WAKE_SEEN, JOB_WAKE_TEXT_MAX, RpcErrorCode, threadActive, type JobWakeResult, type RpcParams, type ThreadId } from '@boite/contracts';
import { RpcFailure } from '../client';
import { coordinationConfig } from './coordination';
import type { FakeContext } from './context';

/** The core's `threads/job-wakes.ts` label for the turn a job wake opens. */
const LABEL = 'Job ended';

interface Entry { pending: { job: string; text: string }[]; seen: string[]; waiting: boolean }
const entries = new WeakMap<FakeContext, Map<ThreadId, Entry>>();

function entryOf(ctx: FakeContext, threadId: ThreadId): Entry {
  let threads = entries.get(ctx);
  if (!threads) entries.set(ctx, threads = new Map());
  let entry = threads.get(threadId);
  if (!entry) threads.set(threadId, entry = { pending: [], seen: [], waiting: false });
  return entry;
}

function prompt(pending: Entry['pending']): string {
  const head = pending.length === 1
    ? 'A BoiteOS job this thread started ended; BoiteOS has marked it read. Act on its result, or end your turn if you already have it.'
    : `${pending.length} BoiteOS jobs this thread started ended; BoiteOS has marked them read. Act on their results, or end your turn if you already have them.`;
  return [head, ...pending.map(wake => `\nJob ${wake.job}:\n${wake.text}`)].join('\n');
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
        queueMicrotask(() => { deliver(ctx, threadId); });
      });
    }
    return null;
  }
  const turn = ctx.startTurn(threadId, prompt(entry.pending), [], 'background', undefined, undefined, [], false, LABEL);
  entry.pending = [];
  return turn.id;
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
  if (coordinationConfig(ctx, thread.id).paused) return { outcome: 'ignored', reason: 'the thread is paused' };
  const entry = entryOf(ctx, thread.id);
  if (entry.seen.includes(params.job)) return { outcome: 'duplicate' };
  const text = params.text.trim().slice(0, JOB_WAKE_TEXT_MAX);
  if (!text) return { outcome: 'ignored', reason: 'empty text' };
  entry.seen = [...entry.seen, params.job].slice(-JOB_WAKE_SEEN);
  entry.pending.push({ job: params.job, text });
  const turnId = deliver(ctx, thread.id);
  return turnId ? { outcome: 'started', turnId } : { outcome: 'queued' };
}
