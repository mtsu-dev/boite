<script lang="ts">
  import { Square } from '@lucide/svelte';
  import { fill, strings } from '../lib/strings';
  import type { projectRollup } from '../lib/thread-state';
  import FailMark from './FailMark.svelte';

  /**
   * What a folded project's threads do when its counters (ProjectThreadCounters: Needs you, else working) say
   * nothing, beside its name in the sidebar and on a phone: the most urgent other state, its mark and count. A folded
   * card of the sidebar's Mochis category says its threads with it too, Needs you included: the rows' amber dot for
   * the user's turn, their disc for a failure (lib/mochi-desk.ts `deskRollup`).
   */
  let { rollup }: { rollup: NonNullable<ReturnType<typeof projectRollup>> } = $props();
  const label = $derived(fill(rollup.count === 1 ? strings.sidebar.rollupOne : strings.sidebar.rollupMany, { count: String(rollup.count), state: strings.sidebar.state[rollup.kind] }));
</script>

<span class="rollup {rollup.kind}" data-testid="project-rollup" data-state={rollup.kind} title={label} aria-label={label}
  >{#if rollup.kind === 'interrupted'}<Square size={9} fill="currentColor" aria-hidden="true" />{:else if rollup.kind === 'waiting'}<span class="dot" aria-hidden="true"></span>{:else if rollup.kind === 'error'}<FailMark />{:else}<span class="work-ring" aria-hidden="true"></span>{/if}{#if rollup.count > 1}<span class="ui-label">{rollup.count}</span>{/if}</span>

<style>
  .rollup {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 4px;
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
    color: var(--color-muted-foreground);
  }
  /* The rows' marks: the turning arc for work (a still dotted ring in the queue), the stop's grey square for work that stopped short. */
  .rollup .work-ring { box-sizing: border-box; width: 8px; height: 8px; border: 1.5px dashed var(--color-accent); border-radius: var(--radius-full); }
  .rollup:not(.queued) .work-ring { border-style: solid; border-top-color: transparent; animation: spin 0.9s steps(54) infinite var(--loops); }
  .rollup.queued .work-ring { border-style: dotted; border-color: var(--color-muted-foreground); }
  .rollup.interrupted :global(svg) { color: var(--color-subtle); }
  /* Needs you, as a project card's count (ProjectThreadCounters.svelte): the amber dot or the failure's disc, the number in their colour. */
  .rollup .dot { width: 8px; height: 8px; flex: none; border-radius: var(--radius-full); background: var(--color-live); }
  .rollup.waiting .ui-label { color: var(--color-live); font-weight: var(--weight-title); }
  .rollup.error .ui-label { color: var(--color-danger); font-weight: var(--weight-title); }
  /* Still under reduced motion, as Spinner.svelte. */
  @media (prefers-reduced-motion: reduce) { .rollup:not(.queued) .work-ring { animation: none; } }
  :global(html[data-motion='reduced']) .rollup:not(.queued) .work-ring { animation: none; }
</style>
