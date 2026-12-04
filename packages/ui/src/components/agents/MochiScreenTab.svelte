<script lang="ts">
  import { MonitorOff } from '@lucide/svelte';
  import type { Store } from '../../lib/store.svelte';
  import { strings } from '../../lib/strings';
  import { watchAgentBrowser } from '../../lib/agent-browser-watch.svelte';
  import AgentBrowserSurface from '../AgentBrowserSurface.svelte';
  import './agents.css';

  /**
   * The Screen tab of a mochi's panel (AgentDesk.svelte): the browser it
   * drives, drawn as the panel's own browser surface draws it, once its
   * machine says one is open. Until then a quiet line says there is none.
   */
  let { store, threadId }: { store: Store; threadId: string } = $props();

  let live = $state(false);
  $effect(() => {
    const target = store, id = threadId;
    void target.connection;
    live = false;
    if (target.client?.state !== 'ready') return;
    return watchAgentBrowser(target, id, value => { live = value; });
  });
</script>

{#if live}
  <div class="mochi-screen"><AgentBrowserSurface {store} {threadId} /></div>
{:else}
  <div class="mochi-screen-empty" data-testid="mochi-screen-empty">
    <MonitorOff size={20} strokeWidth={1.75} aria-hidden="true" />
    <p class="heading">{strings.agents.deskPanel.screenEmpty}</p>
    <p class="muted">{strings.agents.deskPanel.screenEmptyHint}</p>
  </div>
{/if}

<style>
  .mochi-screen { display: flex; flex-direction: column; min-height: 0; flex: 1; }
  .mochi-screen-empty { display: grid; justify-items: center; gap: 6px; padding: 40px 16px; text-align: center; color: var(--color-muted-foreground); }
  .mochi-screen-empty p { margin: 0; }
  .mochi-screen-empty .heading { color: var(--color-foreground); font-weight: 500; }
  .mochi-screen-empty .muted { font-size: var(--text-sm); max-width: 32ch; }
</style>
