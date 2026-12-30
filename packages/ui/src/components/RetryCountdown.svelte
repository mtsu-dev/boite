<script lang="ts">
  import type { ThreadRetry } from '@boite/contracts';
  import { clockTime, elapsed } from '../lib/format';
  import { fill, strings } from '../lib/strings';

  /**
   * The line of a retry the core planned: when it goes out, counted down to
   * the second, and which try it is. The docked notice (`ThreadRetry`) and an
   * error card that holds its turn's resume (`TurnErrorCard`) both say it.
   */
  let { retry }: { retry: ThreadRetry } = $props();
  let now = $state(Date.now());

  $effect(() => {
    // A quota check after a switch counts nothing down.
    if (retry.kind === 'usage-limit' && retry.resetsAt === null) return;
    now = Date.now();
    // A second is the countdown's finest step; a long wait for a reset needs no more.
    const timer = setInterval(() => { now = Date.now(); }, 1000);
    return () => clearInterval(timer);
  });

  let isLimitRetry = $derived(retry.kind === 'usage-limit' && retry.resetsAt !== null && retry.attempt > 1);
  let left = $derived(elapsed(Math.max(0, retry.at - now)));
  let body = $derived(retry.kind === 'capacity' || isLimitRetry
    ? fill(strings.thread.retryCapacityBody, { time: left, attempt: String(retry.attempt), attempts: String(retry.attempts) })
    : retry.kind === 'auto-continue'
      ? fill(strings.thread.retryContinueBody, { time: left, attempt: String(retry.attempt), attempts: String(retry.attempts) })
      : retry.resetsAt === null ? strings.thread.retryLimitSwitchBody
        : fill(strings.thread.retryLimitBody, { time: clockTime(retry.at, now), in: left }));
</script>

<span class="countdown" role="timer" aria-live="off" data-testid="retry-countdown">{body}</span>
{#if retry.kind === 'usage-limit' && retry.resetsAt !== null && !isLimitRetry}
  <span>{fill(strings.thread.resumeKnownReset, { time: clockTime(retry.resetsAt, now) })}</span>
{/if}

<style>
  .countdown { font-variant-numeric: tabular-nums; }
</style>
