<script lang="ts" generics="M extends { store: Store }">
  import { CheckCheck } from '@lucide/svelte';
  import { readableThreads, type FeedRow } from '../lib/activity-feed';
  import { fill, strings } from '../lib/strings';
  import { count } from '../lib/format';
  import type { Store } from '../lib/store.svelte';

  let { rows }: { rows: readonly Pick<FeedRow<M>, 'machine' | 'thread' | 'kind'>[] } = $props();
  /** What the list foot's middle click on Activity reads (SidebarFoot.svelte): the threads their agent finished. */
  const finished = $derived(readableThreads(rows));
  const finishedCount = $derived([...finished.values()].reduce((sum, requests) => sum + requests.length, 0));
  function markFinished() {
    for (const [machine, requests] of finished) void machine.store.markRead(requests);
  }
</script>

<div class="updates-head">
  <h2 class="section-label" data-testid="activity-updates">{strings.mobile.feed.updates}</h2>
  <!-- The list foot's middle click as a button, with how many it reads: read, not archived (the hint says it). -->
  {#if finishedCount > 0}<button type="button" class="ghost small mark-finished" data-testid="activity-mark-finished" title={strings.activity.markFinishedHint} onclick={markFinished}
    ><CheckCheck size={14} strokeWidth={1.75} aria-hidden="true" /><span class="ui-label">{fill(strings.activity.markFinished, { count: count(finishedCount) })}</span></button>{/if}
</div>

<style>
  /* The action belongs to the finished threads, even when the heading wraps. */
  .updates-head { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); min-width: 0; min-height: var(--control-sm); margin: var(--space-6) 0 var(--space-2); }
  .updates-head > h2 { margin: 0 0 0 10px; }
  .mark-finished { flex: none; gap: 6px; height: var(--control-sm); padding: 0 8px; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .mark-finished:hover:not(:disabled) { color: var(--color-foreground); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .updates-head { flex-wrap: wrap; margin-block: 20px 4px; }
    .mark-finished { min-height: var(--touch-target); }
  }
</style>
