import type { ThreadId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { recordStopTarget, stopUnscheduled } from '../delegation/composer-results.ts';

export function stopThreadWork(core: Core, threadId: ThreadId): { stopped: boolean; childrenStopped: number } {
  const { threads } = core;
  const thread = threads.require(threadId);
  const running = core.journal.runningTurn(threadId);
  // A subagent commits its Stop and the result its cut owes through delegation before its handoff entry goes, so a failed clearing loses neither.
  const subagent = Boolean(thread.parentThreadId || core.delegation.remote.parentOf(threadId));
  if (running) threads.handoff.recordUserStop(running.id);
  else if (!subagent) recordStopTarget(core, threadId);
  const forgotten = !subagent && threads.handoff.forget(threadId);
  threads.cacheKeepalive.forget(threadId);
  // Stop on a thread waiting for a usage limit to reset, or for the wake its agent scheduled, means: do not resume it.
  // A limited thread with no resume planned still loses its chance of one after a switch, but no planned work stopped.
  const resumePlanned = threads.resumes.entry(threadId)?.plan !== undefined;
  const resumeCancelled = threads.resumes.cancel(threadId, 'the thread was stopped') && resumePlanned;
  const wakeCancelled = core.wakes.cancel(threadId, 'the thread was stopped');
  const recoveryCancelled = threads.backgroundLosses.hold(threadId);
  const jobWakeCancelled = core.jobWakes.stopped(threadId);
  core.coordination.pause(threadId);
  // Runs first: once they are stopped, a team with no child has nothing left to pause. A mochi's routine passes run apart stop with its thread too.
  const childrenStopped = core.workflows.stopRoot(threadId, 'Stopped with its thread') + core.delegation.stop(threadId) + (core.workforce?.apart.haltUnder(threadId) ?? 0);
  const handoffCancelled = subagent ? threads.handoff.forget(threadId) : forgotten;
  const planned = handoffCancelled || resumeCancelled || wakeCancelled || jobWakeCancelled || recoveryCancelled;
  const stopped = core.scheduler.stop(threadId) || stopUnscheduled(core, threadId);
  if (stopped || childrenStopped > 0) return { stopped: stopped || planned, childrenStopped };
  // No turn left, but the agent still runs work in the background: Stop ends
  // the agent process, and that work with it.
  if ((threads.agentState.background.get(threadId)?.length ?? 0) === 0) return { stopped: planned, childrenStopped };
  threads.releaseAgent(threadId);
  threads.agentState.noteBackground(threadId, []);
  return { stopped: true, childrenStopped };
}
