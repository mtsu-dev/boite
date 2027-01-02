<script lang="ts">
  import { ArrowUpRight, Circle, CircleCheck, CircleDot } from '@lucide/svelte';
  import { untrack } from 'svelte';
  import { ago } from '../lib/format';
  import { strings } from '../lib/strings';
  import { IncidentList } from '../lib/incident-list.svelte';
  import { participation, sortIncidents } from '../lib/incidents';
  import type { Store } from '../lib/store.svelte';

  let { store, threadId, project, name }: { store: Store; threadId: string; project: string; name?: string } = $props();
  const list = untrack(() => new IncidentList(store, project, threadId));
  const rows = $derived(sortIncidents(list.items));
</script>

<div class="group">
  <button type="button" class="ghost project" data-testid="incidents-project" onclick={() => store.showIncidents(project)}>
    {name ?? strings.incidents.projectPage}<ArrowUpRight size={15} />
  </button>
  {#if list.phase === 'loading'}
    <p>{strings.incidents.loading}</p>
  {:else if list.phase === 'failed'}
    <p>{strings.incidents.failed} <button type="button" class="ghost" onclick={() => list.retry?.()}>{strings.incidents.retry}</button></p>
  {:else if !rows.length}
    <p data-testid="incidents-empty">{strings.incidents.noneHere}</p>
  {:else}
    {#each rows as row (row.id)}
      {@const role = participation(row, threadId)}
      <button type="button" class="ghost entry" data-testid="agent-incident" data-id={row.id} onclick={() => store.showIncidents(project, row.id)}>
        <span class="state" role="img" aria-label={strings.incidents.status[row.status]} data-status={row.status} title={strings.incidents.status[row.status]}>
          {#if row.status === 'resolved'}<CircleCheck size={15} />{:else if row.status === 'in_progress'}<CircleDot size={15} />{:else}<Circle size={15} />{/if}
        </span>
        <span class="summary">
          <span class="title"><span class="number">!{row.id}</span> {row.title}</span>
          <span class="meta">{role ? strings.incidents.involvement[role] : strings.incidents.status[row.status]}</span>
        </span>
        <span class="meta">{ago(row.updatedAt)}</span>
      </button>
    {/each}
  {/if}
</div>

<style>
  .group { margin-bottom: var(--space-3); }
  .project, .entry { display: flex; width: 100%; gap: var(--space-2); align-items: center; min-height: var(--control); }
  .project { justify-content: space-between; color: var(--color-foreground); margin-bottom: var(--space-2); }
  .entry { text-align: start; height: auto; padding-block: var(--space-3); }
  .state, .number, .meta, p { color: var(--color-muted-foreground); }
  .state[data-status='resolved'] { color: var(--color-success); }
  .state[data-status='in_progress'] { color: var(--color-accent-text); }
  .summary { flex: 1; display: grid; gap: var(--space-1); min-width: 0; }
  .title { font-size: var(--text-sm); white-space: normal; overflow-wrap: anywhere; }
  .number { font-family: var(--font-mono); }
  .meta, .number { font-size: var(--text-xs); }
  p { text-align: center; margin: var(--space-5) auto; font-size: var(--text-sm); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .project, .entry { min-height: var(--control-touch); } }
</style>
