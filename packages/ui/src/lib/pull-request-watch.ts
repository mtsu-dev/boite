import { pullRequestWatchWaits, type PullRequestWatch } from '@boite/contracts';
import { dayClock, exactTime } from './format';
import { fill, strings } from './strings';

/**
 * An individual pause never hides checks or queue work another watch is still following,
 * and a paused watch whose checks settled waits for nothing.
 */
export function pullRequestWait(watches: readonly PullRequestWatch[] | undefined) {
  const active = (watches ?? []).filter(watch => !watch.paused && pullRequestWatchWaits(watch));
  const paused = active.length === 0 ? watches?.find(watch => watch.paused && pullRequestWatchWaits(watch)) : undefined;
  return { active, paused };
}

/** What a pull request watch last saw, or why it waits: the line beside its number in the panel and the header's menu. */
export function watchStatus(watch: PullRequestWatch): string {
  if (watch.paused) return fill(watch.paused.reason === 'rate-limit' ? strings.tasks.watchRateLimited : strings.tasks.watchUnreachable, { time: dayClock(watch.paused.until) });
  const seen = watch.seen;
  if (!seen) return strings.tasks.watchNotRead;
  const { total, running, failed } = seen.checks;
  const parts = total === 0 ? [strings.tasks.watchNoChecks] : [
    fill(strings.tasks.watchChecks, { total: String(total) }),
    ...(running > 0 ? [fill(strings.tasks.watchRunning, { count: String(running) })] : []),
    ...(failed > 0 ? [fill(strings.tasks.watchFailed, { count: String(failed) })] : []),
  ];
  if (seen.conflicting) parts.push(fill(strings.tasks.watchConflict, { base: seen.base }));
  if (seen.queue) parts.push(fill(strings.tasks.watchQueued, { position: String(seen.queue.position) }));
  return parts.join(' · ');
}

/** A check time is evidence of a read, not the start of the current CI job. */
export function watchDetails(watch: PullRequestWatch): string {
  const next = watch.paused ? null : watch.seen?.checks.running ? strings.thread.nextCheck : watch.seen?.queue ? strings.thread.nextQueue : null;
  return [watchStatus(watch), watch.seen && fill(strings.thread.readAt, { time: exactTime(watch.seen.checkedAt) }), next].filter(Boolean).join(' · ');
}
