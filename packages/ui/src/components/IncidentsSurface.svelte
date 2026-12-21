<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { AgentsView, agentOfThread } from '../lib/agents.svelte';
  import type { Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';
  import SurfaceHead from './SurfaceHead.svelte';
  import AgentIncidents from './AgentIncidents.svelte';

  let { store }: { store: Store } = $props();
  // RightPanel keys this component by machine and conversation.
  const thread = untrack(() => store.openThread!);
  const view = untrack(() => thread.agentSessionId ? AgentsView.of(store) : null);
  onMount(() => {
    view?.start();
    return () => view?.pause();
  });
  const mochi = $derived(view && agentOfThread(view.snapshot, thread.id));
  const projects = $derived(mochi && !mochi.builtin && mochi.status !== 'archived'
    ? store.projects.filter(p => !p.archived && p.kind !== 'drafts')
    : []);
</script>

<SurfaceHead>
  <span class="ui-label">{strings.incidents.thisAgent}</span>
</SurfaceHead>
<section data-testid="incidents-panel" aria-label={strings.incidents.thisAgent}>
  {#if thread.projectId}
    <AgentIncidents {store} threadId={thread.id} project={thread.projectId} />
  {:else if view && !view.snapshot}
    <p>{strings.incidents.loading}</p>
  {:else}
    {#each projects as project (project.id)}
      <AgentIncidents {store} threadId={thread.id} project={project.id} name={project.name} />
    {:else}
      <p>{strings.incidents.noProject}</p>
    {/each}
  {/if}
</section>

<style>
  section { min-height: 0; overflow-y: auto; padding: var(--space-2) var(--space-3); }
  p { color: var(--color-muted-foreground); text-align: center; margin: var(--space-5) auto; font-size: var(--text-sm); }
</style>
