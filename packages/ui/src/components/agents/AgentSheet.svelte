<script lang="ts">
  import { untrack } from 'svelte';
  import { CircleAlert, X } from '@lucide/svelte';
  import type { AgentProfile } from '@boite/contracts';
  import type { AgentsView } from '../../lib/agents.svelte';
  import { Closing } from '../../lib/closing.svelte';
  import type { AgentPane } from '../../lib/store/layout.svelte';
  import { fill, strings } from '../../lib/strings';
  import Notice from '../Notice.svelte';
  import AgentEditor from './AgentEditor.svelte';
  import AgentRuntimeSettings from './AgentRuntimeSettings.svelte';
  import AgentRoutines from './AgentRoutines.svelte';
  import AgentTriggers from './AgentTriggers.svelte';
  import AgentRemoteAccess from './AgentRemoteAccess.svelte';
  import AgentBrainEditor from './AgentBrainEditor.svelte';

  /**
   * An agent's settings or its brain, as a sheet over its conversation: the
   * chat stays where it was underneath, and Escape or the cross puts it back.
   * Settings hold who it is, what it does on its own (routines) and how it
   * runs; the brain is MEMORY.md and AGENTS.md, then the notebooks.
   */
  let { view, agent, pane, onclose, onpane }: { view: AgentsView; agent: AgentProfile; pane: AgentPane | null; onclose: () => void; onpane?: (pane: AgentPane) => void } = $props();
  /** Its thread: a reset gives a built-in bot a new one, and the forms start again from what Boite put back. */
  const session = $derived(view.snapshot?.sessions.find(s => s.agentId === agent.id)?.threadId ?? '');
  const labels = $derived(strings.agents);
  const sheet = new Closing();
  /** What the sheet shows while it plays its exit: the pane it had. */
  let shown = $state<AgentPane>('settings');
  /** The notebooks a merged mochi's domain card asked to see: the brain opens on them. */
  let notebooks = $state<string[]>([]);
  let activeAgentId = '';
  let wasOpen = false;
  $effect(() => {
    const next = pane;
    const id = agent.id;
    untrack(() => {
      if (activeAgentId && activeAgentId !== id) view.error = '';
      activeAgentId = id;
      if (next !== 'brain') notebooks = [];
      if (next) { shown = next; sheet.show(); }
      else {
        if (wasOpen) view.error = '';
        sheet.hide();
      }
      wasOpen = next !== null;
    });
  });
  let body = $state<HTMLElement>();
  $effect(() => { if (sheet.open) body?.focus({ preventScroll: true }); });
  function openNotebook(names: string[]) {
    notebooks = names;
    if (onpane) onpane('brain'); else shown = 'brain';
  }
  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || event.defaultPrevented) return;
    event.preventDefault();
    onclose();
  }
</script>

{#if sheet.shown}
  <div class="agent-sheet" class:closing={sheet.closing} use:sheet.attach onanimationend={sheet.end} role="dialog" aria-label={shown === 'brain' ? labels.brain : labels.settings} tabindex="-1" bind:this={body} {onkeydown} data-testid="agent-sheet">
    <header class="agent-sheet-head">
      <h2>{fill(shown === 'brain' ? labels.brainOf : labels.settingsOf, { name: agent.name })}</h2>
      <button type="button" class="ghost icon" aria-label={strings.common.close} title={strings.common.close} onclick={onclose} data-testid="agent-sheet-close"><X size={16} strokeWidth={1.75} /></button>
    </header>
    {#if view.error}
      <div class="agent-sheet-error"><Notice icon={CircleAlert} tone="danger" role="alert" detail={view.error} ondismiss={() => { view.error = ''; }} /></div>
    {/if}
    <div class="agent-sheet-body">
      {#key `${agent.id}:${shown}:${session}`}
        {#if shown === 'brain'}
          <AgentBrainEditor {view} agentId={agent.id} notebooks focus={notebooks} />
        {:else}
          <AgentEditor {view} record={agent} embedded ondone={() => {}} oncancel={() => {}} onnotebook={openNotebook} />
          <AgentRoutines {view} agentId={agent.id} />
          <AgentTriggers {view} agentId={agent.id} />
          <AgentRemoteAccess {view} agentId={agent.id} />
          <AgentRuntimeSettings {view} {agent} />
        {/if}
      {/key}
    </div>
  </div>
{/if}
