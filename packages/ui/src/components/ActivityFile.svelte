<script lang="ts" generics="M extends { store: Store }">
  import { CheckCheck } from '@lucide/svelte';
  import { readableThreads, type FeedRow } from '../lib/activity-feed';
  import { fill, strings } from '../lib/strings';
  import { count } from '../lib/format';
  import type { Store } from '../lib/store.svelte';

  /**
   * Activity's head (ActivityList.svelte, the phone's MobileNavigation.svelte): the list foot's middle click as a
   * button, with how many it reads: the threads their agent finished and the failures, read, not archived (the hint
   * says it). Questions, permissions and stops stay.
   */
  let { rows }: { rows: readonly Pick<FeedRow<M>, 'machine' | 'thread' | 'kind'>[] } = $props();
  const readable = $derived(readableThreads(rows));
  const readableCount = $derived([...readable.values()].reduce((sum, requests) => sum + requests.length, 0));
  function markRead() {
    for (const [machine, requests] of readable) void machine.store.markRead(requests);
  }
</script>

{#if readableCount > 0}<button type="button" class="ghost small mark-finished" data-testid="activity-mark-finished" title={strings.activity.markFinishedHint} onclick={markRead}
  ><CheckCheck size={14} strokeWidth={1.75} aria-hidden="true" /><span class="ui-label">{fill(strings.activity.markFinished, { count: count(readableCount) })}</span></button>{/if}

<style>
  /* On the head's far edge, whatever its first line says. */
  .mark-finished { flex: none; gap: 6px; height: var(--control-sm); margin-left: auto; padding: 0 8px; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .mark-finished:hover:not(:disabled) { color: var(--color-foreground); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .mark-finished { min-height: var(--touch-target); }
  }
</style>
