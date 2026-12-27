<script lang="ts">
  import { strings } from '../lib/strings';
  import { count } from '../lib/format';
  import { inbox } from '../lib/inbox.svelte';
  import { activityReturn } from '../lib/activity-return.svelte';
  import { feedTarget, type FeedKind, type FeedVerb } from '../lib/activity-feed';

  type Entry = { kind?: FeedKind | null; verb?: FeedVerb | null };
  let { needs, contacts, held = false }: { needs: readonly { row: Entry; helpers: readonly Entry[] }[]; contacts: number; held?: boolean } = $props();
  const needsCount = $derived(needs.length + contacts);
  /**
   * The requests by type, each with its number, while two types or more wait: a filter for this visit only. A trip
   * to a thread an action made keeps it (lib/activity-return.svelte.ts); a type left empty, its last request
   * answered, gives the whole list back. `held`: the mouse is over the rows, which the line would push as it comes or goes.
   */
  const KINDS = ['question', 'permission', 'failed', 'contacts'] as const;
  const kindCounts = $derived(Object.fromEntries(KINDS.map(kind => [kind,
    kind === 'contacts' ? contacts : needs.filter(({ row, helpers }) => feedTarget(row, helpers).kind === kind).length])) as Record<(typeof KINDS)[number], number>);
  const filters = $derived(KINDS.filter(kind => kindCounts[kind] > 0));
  let drawn = false;
  const filtering = $derived.by(() => held ? drawn : (drawn = filters.length > 1));
  if (activityReturn.back === null) inbox.kind = 'all';
  $effect(() => {
    if (inbox.kind !== 'all' && (!filtering || kindCounts[inbox.kind] === 0)) inbox.kind = 'all';
  });
</script>

{#if filtering}
  <div class="filters" role="group" aria-label={strings.activity.filter.label} data-testid="activity-filters">
    {#each ['all', ...filters] as const as choice (choice)}
      <button type="button" class="filter" aria-pressed={inbox.kind === choice} data-testid="activity-filter" data-kind={choice} onclick={() => { inbox.kind = choice; }}
        ><span class="ui-label">{strings.activity.filter[choice]}</span><span class="n">{count(choice === 'all' ? needsCount : kindCounts[choice])}</span></button>
    {/each}
  </div>
{/if}

<style>
  /* The filter by type: one segment per type present, its number beside its word, under the first line. */
  .filters { display: flex; flex-wrap: wrap; gap: 4px; margin: 0 0 var(--space-3) 4px; }
  .filter { display: inline-flex; align-items: center; gap: 6px; height: var(--control-sm); padding: 0 10px; border: 1px solid var(--color-border); border-radius: var(--radius-full); background: none; color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 500; }
  .filter:hover { background: var(--color-hover); color: var(--color-foreground); }
  .filter[aria-pressed='true'] { background: var(--color-active); border-color: var(--color-edge); color: var(--color-foreground); }
  .filter .n { font-variant-numeric: tabular-nums; color: var(--color-subtle); }
  .filter[aria-pressed='true'] .n { color: var(--color-foreground); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .filters { margin: 4px 8px 8px; }
    .filter { min-height: 36px; }
  }
</style>
