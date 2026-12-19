<script lang="ts">
  import type { Store } from '../lib/store.svelte';
  import { experimentOn } from '../lib/experiments.svelte';
  import { strings } from '../lib/strings';
  let { store, onopenthread }: { store: Store; onopenthread: () => void } = $props();
  const projectId = $derived(store.incidentPage?.projectId);
  let page = $state.raw(import('./IncidentsPage.svelte'));

  $effect(() => {
    if (!experimentOn('incidents') || !projectId) store.showChat();
  });
</script>

{#if projectId && experimentOn('incidents')}
  {#await page}
    <p class="empty">{strings.app.loading}</p>
  {:then module}
    {@const IncidentsPage = module.default}
    {#key projectId}<IncidentsPage {store} {projectId} {onopenthread} />{/key}
  {:catch}
    <p class="empty">{strings.incidents.failed} <button type="button" class="ghost" onclick={() => page = import('./IncidentsPage.svelte')}>{strings.incidents.retry}</button></p>
  {/await}
{/if}
