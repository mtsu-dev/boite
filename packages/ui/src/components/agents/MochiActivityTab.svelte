<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { Check, ChevronRight, Sun, TriangleAlert } from '@lucide/svelte';
  import type { AgentProfile, AgentStatus, Thread } from '@boite/contracts';
  import { liveState, liveStep, waitingOn, type AgentsView } from '../../lib/agents.svelte';
  import { dayLine, runningTurn, turnSteps } from '../../lib/agent-desk';
  import { routeGone } from '../../lib/agent-route';
  import type { Store } from '../../lib/store.svelte';
  import { keptText } from '../../lib/kept-words';
  import { fill, strings } from '../../lib/strings';
  import { toolLine } from '../../lib/tool-groups';
  import { focusComposer } from '../../lib/focus';
  import Elapsed from '../Elapsed.svelte';
  import Spinner from '../Spinner.svelte';
  import BotWorkList from './BotWorkList.svelte';
  import './agents.css';

  /**
   * The Activity tab of a mochi's panel (AgentDesk.svelte): Now while it has
   * something in hand (the step its turn is on with the calls so far, the
   * question it waits on, its failure or its pause), its day (the wakes it
   * took alone and what they cost), then the threads it handles and the ones
   * it is done with, which the desktop's sidebar no longer lists.
   */
  let { store, view, agent, status, thread }: { store: Store; view: AgentsView; agent: AgentProfile; status: AgentStatus | null; thread: Thread | null } = $props();
  const phone = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');

  const t = $derived(strings.agents.deskPanel);
  /** A task is written in the message box. A phone's panel covers it: the panel steps aside first. */
  function giveTask(): void {
    if (!phone.current) { focusComposer({ typing: true }); return; }
    store.panel.hide();
    void tick().then(() => focusComposer({ typing: true }));
  }
  const pending = $derived(waitingOn(store, thread?.id));
  const standing = $derived(liveState(agent, status, thread, !!pending));
  /** A removed account: the thread's banner (AgentProblem.svelte) says it with its remedy, so Now only names it. */
  const gone = $derived(routeGone(store, agent.selection));
  const turn = $derived(standing === 'working' ? runningTurn(thread) : null);
  const steps = $derived(turn && thread ? turnSteps(thread.messages, turn.id) : []);
  /** The last calls, newest at the bottom: each new one slides in under the others. */
  const recent = $derived(steps.slice(-4));
  const step = $derived(liveStep(status, thread));
  const since = $derived(thread?.runningSince ?? turn?.startedAt ?? null);
  const busy = $derived(standing !== 'idle' && standing !== 'archived');

  /** Its daily budget, read with its runtime settings: another mochi's never stands in while this one's is read. */
  let budget = $state<number | null>(null);
  let budgetFor: string | null = null;
  const revision = $derived(view.snapshot?.revision ?? 0);
  $effect(() => {
    const id = agent.id, client = store.client;
    void revision;
    if (!client) { budget = null; budgetFor = null; return; }
    if (budgetFor !== id) { budget = null; budgetFor = id; }
    let live = true;
    untrack(() => {
      void client.call('agents.runtime.get', { agentId: id }).then(value => { if (live) budget = value.dailyBudgetUsd ?? null; }).catch(() => { if (live) budget = null; });
    });
    return () => { live = false; };
  });
  const day = $derived(agent.status === 'archived' ? '' : dayLine(status?.today ?? null, budget));
</script>

{#if busy}
  <section class="desk-card desk-now" data-state={standing} data-testid="desk-now" aria-live="polite">
    <p class="desk-label">
      {#if standing === 'working'}<Spinner size={11} />{:else if standing === 'error'}<TriangleAlert size={13} strokeWidth={1.75} />{/if}
      <span>{t.now}</span>
      {#if standing === 'working' && since !== null}<span class="desk-label-value"><Elapsed startedAt={since} finishedAt={null} active /></span>{/if}
    </p>
    {#if standing === 'working'}
      {#key step}<strong class="desk-now-line" data-testid="desk-now-step">{step ?? strings.agents.state.working}</strong>{/key}
      {#if steps.length && !recent.length}<span class="desk-now-meta">{steps.length === 1 ? t.stepOne : fill(t.stepMany, { count: String(steps.length) })}</span>{/if}
      <span class="desk-progress" aria-hidden="true"><span></span></span>
    {:else if standing === 'waiting' || standing === 'queued'}
      <strong class="desk-now-line">{standing === 'queued' ? strings.agents.state.queued : pending ?? strings.agents.state.waiting}</strong>
      <span class="desk-now-meta">{t.waitingHint}</span>
    {:else if standing === 'error'}
      <strong class="desk-now-line">{gone ? strings.agents.needsAccount : keptText(status?.problem ?? '') || strings.agents.state.error}</strong>
    {:else if standing === 'paused'}
      <strong class="desk-now-line">{strings.agents.state.paused}</strong>
      <span class="desk-now-meta">{t.pausedHint}</span>
    {/if}
    {#if recent.length}
      <details class="desk-activity" data-testid="desk-activity">
        <summary><ChevronRight size={12} class="fold-caret" />{steps.length === 1 ? t.stepOne : fill(t.stepMany, { count: String(steps.length) })}</summary>
        <ol class="desk-steps" data-testid="desk-steps">
          {#each recent as part (part.toolId)}
            {@const line = toolLine(part)}
            <li data-status={part.status}>
              <span class="desk-step-mark" aria-hidden="true">
                {#if part.status === 'running'}<Spinner size={10} />{:else if part.status === 'error'}<TriangleAlert size={12} strokeWidth={1.75} />{:else}<Check size={12} strokeWidth={1.75} />{/if}
              </span>
              <span class="desk-step-text" class:mono={line.mono} title={line.title}>{line.text}</span>
            </li>
          {/each}
        </ol>
      </details>
    {/if}
  </section>
{/if}

{#if day}
  <section class="desk-card" data-testid="desk-today">
    <p class="desk-label"><Sun size={13} strokeWidth={1.75} /><span>{t.today}</span></p>
    <p class="desk-day" data-testid="desk-day">{day}</p>
  </section>
{/if}

<section class="desk-card desk-work-card"><BotWorkList {view} agentId={agent.id} ontask={giveTask} /></section>

<style>
  .desk-day { margin: 0; color: var(--color-muted-foreground); font-size: var(--text-sm); line-height: 1.45; }
</style>
