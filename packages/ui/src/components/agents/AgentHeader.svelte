<script lang="ts">
  import { ArrowLeft, Brain, ChevronDown, Clock, Ellipsis, Monitor, Search, Settings2, SlidersHorizontal } from '@lucide/svelte';
  import type { AgentProfile, AgentStatus, ThreadSummary } from '@boite/contracts';
  import { moodOf, liveState, liveStep, waitingOn, type AgentsView } from '../../lib/agents.svelte';
  import { agentLifecycleItems, pickAgentLifecycle } from '../../lib/agent-menu';
  import { threadWait } from '../../lib/background';
  import { dateTime } from '../../lib/schedule';
  import type { AgentPane } from '../../lib/store/layout.svelte';
  import type { Store } from '../../lib/store.svelte';
  import { fill, strings } from '../../lib/strings';
  import { minuteClock } from '../../lib/clock.svelte';
  import Menu from '../Menu.svelte';
  import Elapsed from '../Elapsed.svelte';
  import WaitLine from '../WaitLine.svelte';
  import AgentAvatar from './AgentAvatar.svelte';
  import { avatarLit } from '../../lib/avatar-lit';
  import StatusMark from '../StatusMark.svelte';
  import BuiltinBadge from './BuiltinBadge.svelte';
  import PanelDoor from '../PanelDoor.svelte';
  import { separator, type MenuItem } from '../../lib/menu';
  import { routeGone } from '../../lib/agent-route';
  import { threadExportItem } from '../../lib/thread-menu';
  import { openThreadExport } from '../../lib/thread-export-request.svelte';
  import { tick } from 'svelte';
  import { MOCHI_TABS, mochiTabOpen, toggleMochiTab } from '../../lib/mochi-panel.svelte';

  /**
   * The top of an agent's conversation: its robot (in its state ring on a
   * desktop), its name and one live line that says what it does this second
   * (the step its turn is on, with the time it has run), what it waits on, or
   * when it next wakes. A problem that keeps it from running shows under it,
   * from the page, with the way to fix it.
   *
   * On a desktop the page draws it in the window's top bar: the chevron after
   * the name opens its view menu (find in the conversation, then its settings,
   * its brain, a new conversation, pause and archive), and three icons open the
   * right panel on one of its tabs, Activity, Screen and Info
   * (`lib/mochi-panel.svelte.ts`), or close it when that tab is the one shown.
   * On a phone (`onback`) it is the screen's only head, with the "Panels" door
   * (`PanelDoor.svelte`) that opens on the desk and its tabs.
   */
  let { store, view, agent, status, thread, onpane, onback }: {
    store: Store;
    view: AgentsView;
    agent: AgentProfile;
    status: AgentStatus | null;
    /** Its thread as the list holds it, live between two snapshots. */
    thread: ThreadSummary | null;
    onpane: (pane: AgentPane) => void;
    /** A phone's way back to the list. */
    onback?: () => void;
  } = $props();

  const labels = $derived(strings.agents);
  const TAB_ICONS = { activity: Clock, screen: Monitor, card: SlidersHorizontal } as const;
  const now = $derived(minuteClock.now);
  /** What it waits on: the question it asked, else the permission it needs. */
  const pending = $derived(waitingOn(store, thread?.id));
  const state = $derived(liveState(agent, status, thread, !!pending));
  /** A failure outranks what the thread still waits on: its line says the error, never the shell or the checks left running. */
  const wait = $derived(store.connection === 'ready' && agent.status === 'active' && state !== 'error' ? threadWait(thread, store) : null);
  const step = $derived(liveStep(status, thread));
  const since = $derived(thread?.status === 'running' ? thread.runningSince ?? thread.progress?.since ?? null : null);
  /** The panel button, as on a thread's header: it opens the panel on the desk, whose selector holds every other panel. */
  function togglePanel() {
    if (store.panelOpen) store.panel.hide();
    else store.panel.toggleKind('desk');
  }

  /** A bot whose account was removed failed for that reason: the line says what it needs, the banner how to give it. */
  const gone = $derived(routeGone(store, agent.selection));

  /**
   * The desktop's way back once the bot column is folded: the column again,
   * its open row focused, as a thread's project crumb does for its list.
   */
  async function backToList() {
    if (store.sidebarCollapsed) store.toggleSidebar();
    await tick();
    document.querySelector<HTMLElement>(`[data-testid="sidebar-mochi"][data-agent-id="${CSS.escape(agent.id)}"]`)?.focus({ preventScroll: true });
  }

  /** How many panels the door holds, as a thread's header counts them. */
  const panelCount = $derived(store.panel.surfaces.length);

  /** The thread menu's order: the view's own Find first, then what is done to the bot, its danger last. */
  const menuItems = $derived<MenuItem[]>([
    ...(thread ? [{ id: 'find', preload: 'find', label: strings.palette.find, glyph: Search }, threadExportItem(), separator('sep-find')] : []),
    { id: 'settings', label: labels.settings, glyph: Settings2 },
    { id: 'brain', label: labels.brain, glyph: Brain },
    ...(store.owner && agent.status !== 'archived' ? agentLifecycleItems(store, agent, !!thread) : []),
  ]);

  function pick(id: string) {
    if (id === 'find') {
      store.findOpen = true;
      store.findRequest += 1;
    } else if (id === 'export-thread' && thread) openThreadExport(store, thread);
    else if (id === 'settings' || id === 'brain') onpane(id);
    else pickAgentLifecycle(view, agent, id, store);
  }
</script>

<header class="agent-head" class:compact={!onback} data-state={state} data-testid="agent-header">
  {#if onback}
    <button type="button" class="ghost icon agent-mobile-back" aria-label={labels.list} title={labels.list} onclick={onback} data-testid="agent-back"><ArrowLeft size={18} strokeWidth={1.75} /></button>
  {/if}
  {#if !onback && store.sidebarCollapsed}
    <!-- The column folded away: a named way back to every bot, before this one's name. -->
    <button type="button" class="ghost agent-crumb" data-testid="agent-list-crumb" title={labels.backToList} onclick={() => void backToList()}><span class="ui-label">{labels.heading}</span></button>
    <span class="agent-crumb-sep" aria-hidden="true">/</span>
  {/if}
  <button type="button" class="ghost agent-head-identity" onclick={() => onpane('settings')} aria-label={fill(labels.settingsOf, { name: agent.name })}>
    <span class="agent-head-robot"><AgentAvatar kind="profile" id={agent.id} name={agent.name} avatar={agent.avatar} mood={moodOf(state)} size={onback ? 32 : 26} ring={!onback} lit={avatarLit({ open: true })} /></span>
    <span class="agent-head-text">
      <span class="agent-head-name"><strong>{agent.name}</strong>{#if agent.builtin}<BuiltinBadge word />{/if}</span>
      <span class="agent-live" data-state={state} aria-live="polite" data-testid="agent-live">
        <!-- One signal per state: the mark carries the hue, the words stay neutral (AgentRow.svelte). -->
        {#if state === 'working' || state === 'waiting' || state === 'error'}<StatusMark tone={state === 'working' ? 'running' : state} label={labels.state[state]} />{/if}
        {#if wait}<WaitLine {wait} />
        {:else if state === 'working'}
          <span class="agent-live-text">{step ?? labels.state.working}</span>
          {#if since !== null}<span class="agent-live-time">· <Elapsed startedAt={since} finishedAt={null} active /></span>{/if}
        {:else if state === 'queued'}
          <span class="agent-live-text">{labels.state.queued}</span>
        {:else if state === 'waiting'}
          <span class="agent-live-text">{pending ? fill(labels.waitingOn, { what: pending }) : labels.state.waiting}</span>
        {:else if state === 'error'}
          <span class="agent-live-text" data-testid="agent-live-error">{gone ? labels.needsAccount : labels.state.error}</span>
        {:else if state === 'paused' || state === 'archived'}
          <span class="agent-live-text">{labels.state[state]}</span>
        {:else if status?.nextWake}
          <span class="agent-live-text">{fill(labels.nextWake, { name: status.nextWake.label, when: dateTime(status.nextWake.at, now) })}</span>
        {:else}
          <span class="agent-live-text">{agent.domain || labels.state.idle}</span>
        {/if}
      </span>
    </span>
  </button>
  {#if !onback}
    <!-- The view menu right after the name, as a thread's chevron after its title. -->
    <span class="agent-head-menu">
      <Menu placement="bottom" variant="text" label={labels.more} heading={agent.name} testid="agent-menu" items={menuItems} onpick={pick}>
        <ChevronDown size={16} />
      </Menu>
    </span>
  {/if}
  <nav class="agent-head-actions" aria-label={agent.name}>
    {#if !onback}
      {#each MOCHI_TABS as tab (tab)}
        {@const Icon = TAB_ICONS[tab]}
        {@const shown = mochiTabOpen(store, tab)}
        <button type="button" class="ghost icon mochi-tab-door" aria-pressed={shown} aria-label={labels.deskPanel.tabs[tab]} title={labels.deskPanel.tabs[tab]}
          data-testid="mochi-tab-{tab}" onclick={() => toggleMochiTab(store, tab)}><Icon size={17} strokeWidth={1.75} /></button>
      {/each}
    {:else}
      <PanelDoor {store} count={panelCount} ontoggle={togglePanel} testid="agent-desk-toggle" />
      <Menu placement="bottom" align="end" variant="ghost" label={labels.more} heading={agent.name} testid="agent-menu" items={menuItems} onpick={pick}>
        <Ellipsis size={18} strokeWidth={1.75} />
      </Menu>
    {/if}
  </nav>
</header>

<style>
  .mochi-tab-door[aria-pressed='true'] { color: var(--color-foreground); background: var(--color-active); }
  .agent-crumb { flex: none; height: var(--control); padding: 0 6px; margin-left: -6px; color: var(--color-muted-foreground); font-weight: 500; }
  .agent-crumb:hover { color: var(--color-foreground); }
  /* The slash sits midway, as in a thread's "project / title": the name's button has a narrower inset than a title's. */
  .agent-crumb-sep { flex: none; margin: 0 3px 0 -4px; color: var(--color-subtle); }
</style>
