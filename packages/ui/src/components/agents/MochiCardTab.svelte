<script lang="ts">
  import { untrack } from 'svelte';
  import { Brain, CalendarDays, CircleAlert, Monitor, Pencil, TriangleAlert } from '@lucide/svelte';
  import Notice from '../Notice.svelte';
  import type { AgentBrain, AgentProfile, AgentStatus } from '@boite/contracts';
  import type { AgentsView } from '../../lib/agents.svelte';
  import { calendarDay, memoryNotes } from '../../lib/agent-desk';
  import { minuteClock } from '../../lib/clock.svelte';
  import { count } from '../../lib/format';
  import type { Store } from '../../lib/store.svelte';
  import { machineName, workspace } from '../../lib/workspace.svelte';
  import { fill, strings } from '../../lib/strings';
  import ProviderLogo from '../ProviderLogo.svelte';
  import AgentBrainEditor from './AgentBrainEditor.svelte';
  import AgentRoutines from './AgentRoutines.svelte';
  import AgentTriggers from './AgentTriggers.svelte';
  import './agents.css';

  /**
   * The Info tab of a mochi's panel (AgentDesk.svelte), one calm column that
   * inspects: its model, machine and age, its routines and its memory. Its
   * face and name are the conversation's head, what it is for the panel's.
   */
  let { store, view, agent, status }: { store: Store; view: AgentsView; agent: AgentProfile; status: AgentStatus | null } = $props();

  const t = $derived(strings.agents.deskPanel);
  const now = $derived(minuteClock.now);
  const machine = $derived(workspace.machinesOr(store).find(entry => entry.store === store) ?? null);
  const model = $derived(agent.selection.model
    ? store.modelsOf(agent.selection.providerId, agent.selection.accountId).find(entry => entry.id === agent.selection.model)?.name ?? agent.selection.model
    : store.providers.find(entry => entry.id === agent.selection.providerId)?.name ?? agent.selection.providerId);

  /** Its brain files, kept beside the snapshot and read again when the agent changes. */
  let brain = $state<AgentBrain | null>(null);
  let brainFor: string | null = null;
  let editing = $state(false);
  /** The memory card shows its first three notes; the brain pane has them all. */
  const notes = $derived(brain ? memoryNotes(brain.memory) : []);
  const revision = $derived(view.snapshot?.revision ?? 0);
  $effect(() => {
    const id = agent.id, client = store.client;
    void revision;
    if (brainFor !== id) { brain = null; editing = false; brainFor = id; }
    if (!client) return;
    let live = true;
    untrack(() => {
      void client.call('agents.brain.get', { agentId: id }).then(value => { if (live) brain = value; }).catch(() => {});
    });
    return () => { live = false; };
  });
</script>

<header class="desk-ident" data-testid="desk-ident">
  <div class="desk-chips">
    <span class="desk-meta" data-testid="desk-model"><ProviderLogo providerId={agent.selection.providerId} size={13} />{model}</span>
    {#if machine}<span class="desk-meta" data-testid="desk-machine"><Monitor size={13} strokeWidth={1.75} />{machineName(machine)}</span>{/if}
    <span class="desk-meta" data-testid="desk-since"><CalendarDays size={13} strokeWidth={1.75} />{fill(t.since, { date: calendarDay(agent.createdAt, now) })}</span>
  </div>
</header>

<div class="desk-body">
  <div class="desk-col">
    {#if view.error}<div class="desk-error"><Notice icon={CircleAlert} tone="danger" role="alert" detail={view.error} ondismiss={() => { view.error = ''; }} /></div>{/if}

    <section class="desk-card desk-schedule" data-testid="desk-schedule">
      <!-- Paused, nothing listed here wakes it: said once above the routines and triggers it keeps. -->
      {#if agent.status === 'paused'}<p class="desk-empty" data-testid="desk-schedule-paused">{t.pausedHint}</p>{/if}
      {#key agent.id}
        <AgentRoutines {view} agentId={agent.id} compact />
        <AgentTriggers {view} agentId={agent.id} compact />
      {/key}
    </section>
  </div>

  <div class="desk-col">
    <section class="desk-card" data-testid="desk-memory">
      <p class="desk-label">
        <Brain size={13} strokeWidth={1.75} /><span>{t.memory}</span>
        {#if status?.memory?.status === 'error'}<span class="desk-memory-alert" role="img" aria-label={t.memoryProblem} title={status.memory.summary ?? t.memoryProblem} data-testid="desk-memory-alert"><TriangleAlert size={12} /></span>{/if}
        <span class="desk-label-value">{#if brain && notes.length}{notes.length === 1 ? t.noteOne : fill(t.noteMany, { count: count(notes.length) })}{/if}</span>
        {#if store.owner && brain && !editing && brain.memory.trim()}<button type="button" class="ghost small icon" title={strings.agents.edit} aria-label={strings.agents.edit} onclick={() => { editing = true; }} data-testid="desk-memory-edit"><Pencil size={13} strokeWidth={1.75} /></button>{/if}
      </p>
      {#if editing}
        {@const editAgentId = untrack(() => agent.id)}
        <AgentBrainEditor {view} agentId={editAgentId} ondone={saved => {
          if (agent.id === editAgentId) { brain = saved; editing = false; }
        }} oncancel={() => { editing = false; }} />
      {:else if brain}
        {#if !brain.memory.trim()}
          <p class="desk-empty desk-empty-row">
            <span>{t.memoryEmpty}</span>
            {#if store.owner}<button type="button" class="small" onclick={() => { editing = true; }} data-testid="desk-memory-edit"><Pencil size={13} strokeWidth={1.75} /><span class="ui-label">{t.memoryAdd}</span></button>{/if}
          </p>
        {:else}
          <ul class="desk-notes" data-testid="desk-memory-text">
            {#each notes.slice(0, 3) as note, index (index)}<li>{note}</li>{/each}
          </ul>
        {/if}
      {/if}
    </section>
  </div>
</div>

<style>
  /*
   * Two columns once both fit (the panel floating or wide): its routines on the left, what it knows on the right,
   * each flush at the top. Narrower, the columns dissolve into the one flowing list, parted like any two sections.
   */
  .desk-col { display: contents; }
  .desk-col + .desk-col > :global(:first-child) { margin-top: 6px; }
  @container (min-width: 660px) {
    .desk-body { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); column-gap: 36px; align-items: start; }
    .desk-col { display: flex; flex-direction: column; min-width: 0; }
    .desk-col + .desk-col > :global(:first-child) { margin-top: 0; }
  }
</style>
