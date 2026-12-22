<script lang="ts">
  import { Siren } from '@lucide/svelte';
  import { experimentOn } from '../lib/experiments.svelte';
  import { strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';

  let { store }: { store: Store } = $props();
</script>

{#if experimentOn('incidents')}
  <button type="button" class="ghost" data-testid="global-incidents"
    aria-current={store.page === 'incidents' && store.incidentPage?.projectId === null ? 'page' : undefined}
    onclick={() => store.showIncidents()}>
    <Siren size={16} strokeWidth={1.75} /><span class="ui-label">{strings.rightPanel.incidents}</span>
  </button>
{/if}

<style>
  button { width: 100%; justify-content: flex-start; gap: var(--space-2); min-height: var(--row); padding-inline: var(--space-3); margin-bottom: var(--space-2); }
  button[aria-current] { background: var(--color-accent-soft); color: var(--color-foreground); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    button { min-height: var(--control-touch); }
  }
</style>
