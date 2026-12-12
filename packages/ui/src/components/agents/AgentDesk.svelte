<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { Clock, Monitor, SlidersHorizontal } from '@lucide/svelte';
  import { AgentsView, agentOfThread, liveState, statusOf, waitingOn } from '../../lib/agents.svelte';
  import { mochiPanel, MOCHI_TABS, type MochiTab } from '../../lib/mochi-panel.svelte';
  import type { Store } from '../../lib/store.svelte';
  import { fill, strings } from '../../lib/strings';
  import SurfaceHead from '../SurfaceHead.svelte';
  import MochiActivityTab from './MochiActivityTab.svelte';
  import MochiCardTab from './MochiCardTab.svelte';
  import MochiScreenTab from './MochiScreenTab.svelte';
  import './agents.css';

  /**
   * The open mochi's panel, in three tabs, one component each: Activity (what
   * it does now, its day and the threads it handles), Screen (the browser it
   * drives) and Info (who it is, its routines and memory). On a desktop's
   * Mochis page the three icons of the conversation's head pick the tab
   * (AgentHeader.svelte); elsewhere, and on a phone, the panel draws them as
   * tabs of its own. Its head says what the mochi is for.
   */
  let { store }: { store: Store } = $props();
  const view = AgentsView.of(untrack(() => store));
  onMount(() => { view.start(); return () => view.pause(); });
  const phone = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');

  const t = $derived(strings.agents.deskPanel);
  const thread = $derived(store.openThread?.agentSessionId ? store.openThread : null);
  const agent = $derived(thread ? agentOfThread(view.snapshot, thread.id) : null);
  const status = $derived(agent ? statusOf(view.snapshot, agent.id) : null);
  const standing = $derived(agent ? liveState(agent, status, thread, !!waitingOn(store, thread?.id)) : 'idle');
  /** The conversation's head holds the tabs on a desktop's Mochis page; anywhere else the panel draws its own. */
  const ownTabs = $derived(phone.current || store.page !== 'agents');
  const ICONS = { activity: Clock, screen: Monitor, card: SlidersHorizontal } as const;
  const uid = $props.id();

  // The snapshot carries the open agent's desk only; the Agents page asks for it too, this asks wherever the desk is drawn.
  let activeAgentId = '';
  $effect(() => {
    const id = agent?.id;
    if (!id) return;
    untrack(() => {
      if (activeAgentId && activeAgentId !== id) view.error = '';
      activeAgentId = id;
      view.showDesk(id);
    });
  });

  /** Arrow keys move along the tabs, as a tab list does. */
  function tabKeys(event: KeyboardEvent, tab: MochiTab) {
    const step = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0;
    if (!step) return;
    event.preventDefault();
    const next = MOCHI_TABS[(MOCHI_TABS.indexOf(tab) + step + MOCHI_TABS.length) % MOCHI_TABS.length]!;
    mochiPanel.tab = next;
    document.getElementById(`${uid}-${next}`)?.focus();
  }
</script>

<div class="agent-desk" data-state={standing} data-tab={mochiPanel.tab} data-testid="agent-desk">
  {#if !agent || !thread}
    <p class="agent-empty">{strings.app.loading}</p>
  {:else}
    <!-- Its head says what it is for, as a page's would; the door names the panel. -->
    {#if agent.domain}<SurfaceHead><span class="desk-domain" title={agent.domain} data-testid="desk-domain">{agent.domain}</span></SurfaceHead>{/if}
    {#if ownTabs}
      <div class="mochi-tabs" role="tablist" aria-label={fill(t.tabs.label, { name: agent.name })}>
        {#each MOCHI_TABS as tab (tab)}
          {@const Icon = ICONS[tab]}
          <button type="button" role="tab" id="{uid}-{tab}" class="mochi-tab" aria-selected={mochiPanel.tab === tab} aria-controls="{uid}-panel"
            tabindex={mochiPanel.tab === tab ? 0 : -1} data-testid="mochi-panel-tab" data-tab={tab}
            onclick={() => { mochiPanel.tab = tab; }} onkeydown={(event) => tabKeys(event, tab)}>
            <Icon size={14} strokeWidth={1.75} /><span class="ui-label">{t.tabs[tab]}</span>
          </button>
        {/each}
      </div>
    {/if}
    <div class="mochi-tab-body" id="{uid}-panel" role={ownTabs ? 'tabpanel' : undefined} aria-labelledby={ownTabs ? `${uid}-${mochiPanel.tab}` : undefined} data-testid="mochi-panel-body" data-tab={mochiPanel.tab}>
      {#if mochiPanel.tab === 'activity'}
        <MochiActivityTab {store} {view} {agent} {status} {thread} />
      {:else if mochiPanel.tab === 'screen'}
        {#key thread.id}<MochiScreenTab {store} threadId={thread.id} />{/key}
      {:else}
        <MochiCardTab {store} {view} {agent} {status} />
      {/if}
    </div>
  {/if}
</div>

<style>
  .desk-domain { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--color-foreground); font-weight: 500; }
  /* In the body (a phone, or the desk alone) the line has the room to wrap. */
  :global(.panel-toolbar) .desk-domain { white-space: normal; line-height: 1.45; }
  .mochi-tabs { display: flex; gap: 2px; padding: 10px 16px 8px; border-bottom: 1px solid var(--color-border); }
  .mochi-tab { display: inline-flex; align-items: center; gap: 6px; height: var(--control); padding: 0 10px; border: 0; border-radius: var(--radius-sm); background: none; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .mochi-tab:hover { color: var(--color-foreground); background: var(--color-hover); }
  .mochi-tab[aria-selected='true'] { color: var(--color-foreground); background: var(--color-active); }
  .mochi-tab-body { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  /* Activity's cards take the Info tab's insets (agents.css `.desk-body`); the browser fills the panel. */
  .agent-desk[data-tab='activity'] .mochi-tab-body { padding: 8px 20px 24px; }
  .agent-desk[data-tab='screen'] .mochi-tab-body { flex: 1; }
</style>
