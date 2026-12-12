/**
 * `threads.snooze`, as the core's `threads/snoozes.ts`: a thread put off until
 * later hides from the lists until its time, then comes back unread. A new
 * ask of its agent or a message of the user brings it back early; an archive
 * or a deletion drops it. Times are the wall clock's, as the user picks them.
 */
import { snoozeUntilRefusal, type Thread, type ThreadId, type ThreadSummary } from '@boite/contracts';
import { refusal, toSummary } from './shared';
import type { FakeContext, FakeMethods } from './context';

const LONGEST_TIMER_MS = 2_000_000_000;

function asking(thread: Pick<ThreadSummary, 'status' | 'openQuestions'>): boolean {
  return thread.status === 'waiting' || (thread.openQuestions ?? 0) > 0;
}

export function threadSnoozeMethods(ctx: FakeContext): Pick<FakeMethods, 'threads.snooze'> {
  /** Per snoozed thread: its user messages when put off, and whether it was already asking. */
  const held = new Map<ThreadId, { messages: number; asking: boolean; timer: ReturnType<typeof setTimeout> }>();
  const userMessages = (thread: Thread) => thread.messages.filter(message => message.role === 'user').length;

  const forget = (threadId: ThreadId) => {
    const entry = held.get(threadId);
    if (entry) clearTimeout(entry.timer);
    held.delete(threadId);
    const thread = ctx.threads.get(threadId);
    if (thread) thread.snoozedUntil = null;
  };
  const wake = (threadId: ThreadId, due: boolean) => {
    if (!held.has(threadId)) return;
    forget(threadId);
    const thread = ctx.threads.get(threadId);
    if (!thread) return;
    if (due) thread.unread = true;
    ctx.touch(thread);
  };
  const arm = (threadId: ThreadId, until: number) => {
    const timer = setTimeout(() => {
      const entry = held.get(threadId);
      if (!entry) return;
      if (until > Date.now()) { entry.timer = arm(threadId, until); return; }
      wake(threadId, true);
    }, Math.max(0, Math.min(until - Date.now(), LONGEST_TIMER_MS)));
    (timer as { unref?: () => void }).unref?.();
    return timer;
  };

  ctx.bus.observe('thread.updated', summary => {
    const entry = held.get(summary.id);
    if (!entry) return;
    const thread = ctx.threads.get(summary.id);
    if (!thread || summary.archived) { forget(summary.id); return; }
    // Moving to another machine: the copy there starts listed, so the source does too.
    if (summary.machineMove?.status === 'moving' || summary.machineMove?.status === 'confirming') { wake(summary.id, false); return; }
    if (userMessages(thread) > entry.messages) { wake(summary.id, false); return; }
    const now = asking(summary);
    if (now && !entry.asking) { wake(summary.id, false); return; }
    entry.asking = now;
  });
  ctx.bus.observe('thread.removed', ({ threadId }) => forget(threadId));

  return {
    'threads.snooze': async ({ threadId, until }) => {
      const thread = ctx.thread(threadId);
      const status = thread.machineMove?.status;
      if (status === 'moving' || status === 'confirming') throw refusal('This thread is moving to another machine', { threadId });
      const why = snoozeUntilRefusal(until, Date.now());
      if (why !== null) throw refusal(why, { threadId, field: 'until', expected: 'a future timestamp within a year, or null' });
      if (until !== null && thread.incognito) throw refusal(`threadId: ${threadId} is an incognito conversation, which no list shows`, { threadId, field: 'threadId', expected: 'a thread that is not incognito' });
      if (until !== null && thread.archived) throw refusal(`threadId: ${threadId} is archived; restore it before putting it off`, { threadId, field: 'threadId', expected: 'a thread that is not archived' });
      if ((thread.snoozedUntil ?? null) === until) return structuredClone(toSummary(thread));
      forget(threadId);
      if (until !== null) {
        thread.snoozedUntil = until;
        held.set(threadId, { messages: userMessages(thread), asking: asking(toSummary(thread)), timer: arm(threadId, until) });
      }
      return ctx.touch(thread);
    },
  };
}
