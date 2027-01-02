<script lang="ts">
  import type { CategoryCounts } from '../lib/project-categories.svelte';
  import { count as formatCount } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import FailMark from './FailMark.svelte';

  /**
   * A folded category's head, before its count of projects: how many of its threads need the user, else how many
   * work, each with its mark, its word and its own number, as a folded project card says them
   * (ProjectThreadCounters.svelte), in a tinted tag: a mark alone beside the project count read as that many threads
   * at work.
   * The word gives way first in a narrow sidebar; the tooltip and the accessible name always say it.
   */
  let { counts, name }: { counts: CategoryCounts; name: string } = $props();
  const failOnly = $derived(counts.failed > 0 && counts.failed >= counts.waiting);
  const kind = $derived(counts.waiting > 0 ? (failOnly ? 'error' : 'waiting') : 'working');
  const number = $derived(counts.waiting > 0 ? counts.waiting : counts.working);
  const label = $derived(fill(
    kind === 'working' ? strings.sidebar.projectWorkingThreads
      : failOnly ? strings.sidebar.projectFailedThreads
        : counts.failed > 0 ? strings.sidebar.projectMixedThreads : strings.sidebar.projectWaitingThreads,
    { count: String(number), waiting: String(counts.waiting - counts.failed), failed: String(counts.failed), working: String(counts.working), project: name }));
  const word = $derived(kind === 'working' ? strings.sidebar.workingThreads : strings.sidebar.state[kind]);
</script>

<span class="counts {kind}" data-testid="category-counts" data-state={kind} data-count={number} role="img" title={label} aria-label={label}
  >{#if kind === 'error'}<FailMark />{:else if kind === 'waiting'}<span class="dot" aria-hidden="true"></span>{:else}<span class="work-ring" aria-hidden="true"></span>{/if}<span class="ui-label word">{word}</span><span class="ui-label number">{formatCount(number)}</span></span>

<style>
  .counts {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 5px;
    margin-right: 4px;
    padding: 2px 8px;
    border-radius: var(--radius-full);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
    color: var(--color-muted-foreground);
  }
  /* The project card's marks: the amber dot of the user's turn, the failure's disc, the turning accent arc of work. */
  .dot { width: 8px; height: 8px; flex: none; border-radius: var(--radius-full); background: var(--color-live); }
  .work-ring { box-sizing: border-box; width: 10px; height: 10px; flex: none; border: 1.5px solid var(--color-accent); border-top-color: transparent; border-radius: var(--radius-full); animation: spin 0.9s steps(54) infinite var(--loops); }
  /* A tinted tag of its own, so its number never reads as the project count beside it. */
  .counts.waiting { background: var(--color-live-soft); }
  .counts.error { background: color-mix(in srgb, var(--color-danger) 12%, transparent); }
  .counts.working { background: var(--color-accent-soft); }
  .waiting .number { color: var(--color-live-text); font-weight: var(--weight-title); }
  .error .number { color: var(--color-danger); font-weight: var(--weight-title); }
  .working .number { color: var(--color-accent-text); font-weight: var(--weight-title); }
  /* A narrow sidebar keeps the category's name before the word. */
  @container sidebar (max-width: 279.98px) {
    .word { display: none; }
  }
  /* Still under reduced motion, as Spinner.svelte. */
  @media (prefers-reduced-motion: reduce) { .work-ring { animation: none; } }
  :global(html[data-motion='reduced']) .work-ring { animation: none; }
</style>
