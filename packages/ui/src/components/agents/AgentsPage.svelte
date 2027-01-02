<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { ArrowLeft, CircleAlert, WifiOff } from '@lucide/svelte';
  import Notice from '../Notice.svelte';
  import EmptyState from '../EmptyState.svelte';
  import { AgentsView, agentOfThread, agentRows, firstDeskVisit, lastOpenedAgent, openAgent, rememberAgent, statusOf, type AgentFocus } from '../../lib/agents.svelte';
  import { agentDirectory } from '../../lib/agent-directory.svelte';
  import { agentsIntent, takeAgentsIntent } from '../../lib/agents-view.svelte';
  import { mobileOverlay } from '../../lib/mobile-history';
  import { mobileChrome } from '../../lib/mobile-chrome.svelte';
  import { agentsChat } from '../../lib/keep-screen-on.svelte';
  import { titleSlot } from '../../lib/title-slot.svelte';
  import { rightPanel } from '../../lib/right-panel.svelte';
  import type { AgentPane } from '../../lib/store/layout.svelte';
  import type { Store } from '../../lib/store.svelte';
  import { keptText } from '../../lib/kept-words';
  import { fill, strings } from '../../lib/strings';
  import { workspace, type Machine } from '../../lib/workspace.svelte';
  import ChatView from '../ChatView.svelte';
  import ThreadLoading from '../ThreadLoading.svelte';
  import { awaitsFirstTask } from '../../lib/bot-first-task';
  import { focusComposer } from '../../lib/focus';
  import AgentAvatar from './AgentAvatar.svelte';
  import { avatarLit } from '../../lib/avatar-lit';
  import AgentsRail from './AgentsRail.svelte';
  import AgentHeader from './AgentHeader.svelte';
  import AgentSheet from './AgentSheet.svelte';
  import AgentProblem from './AgentProblem.svelte';
  import AgentEditor from './AgentEditor.svelte';
  import AgentEngineSettings from './AgentEngineSettings.svelte';
  import CoordinationDialog from '../CoordinationDialog.svelte';
  import { closeCoordination, coordinationRequest } from '../../lib/coordination-request.svelte';
  import './agents.css';

  /**
   * The Agents page is the chat beside the window's sidebar, which lists the
   * mochis at its head: an agent's conversation is its own thread, opened on the machine that owns
   * it and drawn by the ordinary chat view with the ordinary composer, under
   * the agent's header. The right panel beside it is that thread's, drawn by
   * the app like any thread's. The card shows a form instead while a new agent
   * is written, and the engine settings when asked.
   *
   * A phone shows the list, then the conversation full screen with a back
   * arrow to the list.
   */
  let { store }: { store: Store } = $props();
  const view = AgentsView.of(untrack(() => store));
  const narrow = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');
  /** A phone held sideways, or any window too short to give the desk room beside the conversation. */
  const short = new MediaQuery('(max-height: 500px)');
  const labels = $derived(strings.agents);
  let focus = $state<AgentFocus | null>(null);
  let pane = $state<AgentPane | null>(null);
  // A form's error leaves with the form (New mochi, engine settings), as a sheet's leaves with its pane.
  let formShown: AgentFocus['kind'] | null = null;
  // Leaving the thread drops its Linked threads dialog, as the chat page's header does.
  $effect(() => {
    if (coordinationRequest.threadId && (coordinationRequest.store !== store || store.openThread?.id !== coordinationRequest.threadId)) closeCoordination();
  });
  $effect(() => {
    const kind = focus?.kind ?? null;
    untrack(() => { if (formShown !== null && formShown !== kind) view.error = ''; formShown = kind; });
  });
  /** A phone went back to the list: the thread stays open behind it. */
  let listShown = $state(false);
  /** The pane a link asked for, opened once its agent's thread is on screen. */
  let wanted: { agentId: string; pane: AgentPane } | null = null;
  /** The agent currently being opened so its header and skeleton show immediately instead of a blank screen. */
  let openingAgentId = $state<string | null>(untrack(() => store.agentsTarget?.agentId ?? null));

  /**
   * The list shows every connected machine's agents, the way the thread list
   * shows every machine's threads. The page itself works on one machine at a
   * time: a row of another opens that machine.
   */
  const machines = $derived(workspace.machinesOr(store));
  const here = $derived(machines.find(m => m.store === store) ?? null);
  const others = $derived(machines.filter(m => m.store !== store).map(machine => ({ machine, view: AgentsView.of(machine.store) })));
  const lists = $derived([...(here ? [{ machine: here, view }] : []), ...others]);
  const snapshot = $derived(view.snapshot);
  const rows = $derived(agentRows(snapshot));
  const elsewhere = $derived(others.some(o => agentRows(o.view.snapshot).length > 0));

  /** The agent thread on screen: an ordinary thread left open from the chat is not drawn here. */
  const thread = $derived(store.openThread?.agentSessionId ? store.openThread : null);
  const directory = $derived(agentDirectory(store));
  const threadId = $derived(thread?.id ?? null);
  const agent = $derived(thread ? agentOfThread(snapshot, thread.id) ?? directory.ownerOf(thread) : null);
  /** The open agent's id: every snapshot brings a new profile object, the id moves only when another agent opens. */
  const agentId = $derived(agent?.id ?? null);
  const status = $derived(agent ? statusOf(snapshot, agent.id) : null);
  /** The profile of an agent currently opening before its thread lands, from the snapshot or rail directory. */
  const pendingAgent = $derived.by(() => {
    if (focus || (thread && agent) || !openingAgentId) return null;
    return snapshot?.profiles.find(p => p.id === openingAgentId)
      ?? directory.snapshot?.profiles.find(p => p.id === openingAgentId)
      ?? null;
  });
  const pendingStatus = $derived(
    pendingAgent
      ? statusOf(snapshot, pendingAgent.id) ?? statusOf(directory.snapshot, pendingAgent.id)
      : null
  );
  /** The conversation of an archived agent reads, and takes nothing more. */
  const locked = $derived(agent?.status === 'archived' ? labels.archivedNotice : null);
  const detail = $derived(!!focus || (!!(thread || pendingAgent) && !listShown));
  /** A bot with nothing yet: its first task is the page's one prompt, centred over the empty conversation. */
  const firstTask = $derived(!!agent && !locked && awaitsFirstTask(store, view, agent.id));

  onMount(() => {
    view.primeDesk(store.agentsTarget?.agentId ?? openingAgentId ?? agentId);
    view.start();
    return () => view.pause();
  });
  // The other machines' snapshots load while their rows are listed.
  $effect(() => {
    const shown = others.map(o => o.view);
    untrack(() => { for (const other of shown) other.start(); });
    return () => { for (const other of shown) other.pause(); };
  });
  // The snapshot carries the open agent's desk only.
  $effect(() => { const id = agentId ?? openingAgentId; untrack(() => view.showDesk(id)); });
  // The directory names the agent of a thread the snapshot does not list yet, a new one.
  $effect(() => { const target = directory; return untrack(() => target.watch()); });
  // A reconnect reads the snapshot again; the first visit already asked in `start`.
  let wasReady = untrack(() => store.connection === 'ready');
  $effect(() => {
    const ready = store.connection === 'ready';
    if (ready && !wasReady) void view.refresh();
    wasReady = ready;
  });
  // The agent on screen is the one this machine reopens next time; a new thread brings the conversation back on a phone.
  $effect(() => {
    const id = agentId;
    void threadId;
    untrack(() => {
      if (id) {
        rememberAgent(store, id);
        if (openingAgentId === id) openingAgentId = null;
      }
      listShown = false;
      pane = wanted && wanted.agentId === id ? wanted.pane : null;
      if (wanted?.agentId === id) wanted = null;
    });
  });
  // The first time an agent opens on a wide and tall enough window, its desk opens beside the conversation.
  // A panel already in use keeps the visit unspent: the desk opens the next time it is free.
  $effect(() => {
    const id = agentId;
    if (!id || !threadId || narrow.current || short.current) return;
    untrack(() => { if (!store.panel.isOpen && store.panel.surfaces.length === 0 && firstDeskVisit(id)) store.panel.open('desk'); });
  });
  // The rail opens this page's creation and engine settings forms.
  $effect(() => {
    void agentsIntent.request;
    untrack(() => {
      const intent = takeAgentsIntent(store);
      if (intent?.kind === 'new-bot') focus = { kind: 'new' };
      else if (intent?.kind === 'engine') focus = { kind: 'engine' };
    });
  });
  /** The desktop's default agent was opened, or gave way to one named on the way in. */
  let tried = false;
  /** The default agent could not be opened: the card offers a retry instead of loading. */
  let openFailed = $state(false);
  /** Monotonic token for the active `beginOpen` so a cancelled or superseded call never clears a newer open. */
  let openToken = 0;
  function clearOpening() {
    openToken += 1;
    openingAgentId = null;
  }
  function beginOpen(id: string): Promise<string | null> {
    const token = ++openToken;
    openingAgentId = id;
    return openAgent(store, id).finally(() => {
      if (openToken !== token) return;
      openingAgentId = null;
      // The agent on screen was read again under the same IDs, so the effect that hands over `wanted` does not run: its pane opens here.
      if (wanted?.agentId === id && agentId === id) { pane = wanted.pane; wanted = null; }
    });
  }
  // A link from elsewhere (a thread an agent runs, a settings card) names the agent to open.
  $effect(() => {
    const target = store.agentsTarget;
    if (!target) return;
    untrack(() => {
      store.agentsTarget = null;
      // The named agent is this visit's choice: the default below gives way to it.
      tried = true;
      focus = null;
      listShown = false;
      if (target.agentId === agent?.id && thread && shown(thread.id)) {
        if (openingAgentId !== null) store.showAgents();
        clearOpening();
        wanted = null;
        pane = target.pane ?? null;
        return;
      }
      wanted = target.pane ? { agentId: target.agentId, pane: target.pane } : null;
      void beginOpen(target.agentId);
    });
  });
  /**
   * A desktop always has a conversation in the card: the agent shown last on
   * this machine, else the one that spoke last. Asked once per visit, so an
   * agent that cannot be opened leaves the card alone.
   */
  $effect(() => {
    if (narrow.current || focus || thread || !snapshot || !rows.length || store.agentsTarget || tried) return;
    tried = true;
    untrack(openDefault);
  });
  function openDefault() {
    openFailed = false;
    const last = lastOpenedAgent(store);
    const chosen = rows.some(r => r.profile.id === last) ? last! : rows[0]!.profile.id;
    const token = openToken + 1;
    void beginOpen(chosen).then(opened => { if (!opened && openToken === token) openFailed = true; });
  }
  // On a phone the open conversation hides the list; the root carries it as a class, as `.app:has(...)` would restyle every node.
  $effect(() => {
    const root = document.documentElement;
    root.classList.toggle('agents-detail-open', detail);
    return () => root.classList.remove('agents-detail-open');
  });
  // On a phone every level past the list holds one history entry: Back steps out of it.
  $effect(() => { if (narrow.current && detail) return mobileOverlay(back); });
  // An agent's page on a phone is pushed over the list, as a thread is: the bottom bar steps aside.
  $effect(() => {
    if (!narrow.current || !detail) return;
    mobileChrome.detail = true;
    return () => { mobileChrome.detail = false; };
  });

  // The screen's hold follows the conversation this page has on screen (lib/keep-screen-on.svelte.ts).
  $effect(() => {
    agentsChat.shown = !focus && !pane && !!thread && !(narrow.current && listShown);
    return () => { agentsChat.shown = false; };
  });

  // On desktop the bot's name and buttons appear in the window's top bar.
  $effect(() => {
    if (narrow.current || focus || !((thread && agent) || pendingAgent)) return;
    titleSlot.current = barHead;
    return () => { if (titleSlot.current === barHead) titleSlot.current = null; };
  });

  /** The open conversation needs no new read: offline nothing can read it, and online it is followed and read since the link came back (`caughtUp`). */
  function shown(threadId: string): boolean {
    return store.connection !== 'ready' || (store.subscribedThreadId === threadId && store.caughtUp);
  }
  /** Opens an agent from the list, with one of its panes when named (its row's Edit opens its settings). */
  function open(machine: Machine, agentId: string, next?: AgentPane) {
    // Read now: the page, and the row's values with it, is drawn again for the other machine.
    const target = machine.store;
    if (target !== store) { workspace.showAgents(target, agentId, next); return; }
    focus = null; listShown = false;
    if (agentId === agent?.id && thread && shown(thread.id)) {
      if (openingAgentId !== null) store.showAgents();
      clearOpening();
      wanted = null;
      pane = next ?? null;
      return;
    }
    pane = null;
    wanted = next ? { agentId, pane: next } : null;
    void beginOpen(agentId);
  }
  /** One step out: a form, then the conversation, then the list. */
  function back() {
    clearOpening();
    wanted = null;
    if (focus) focus = null;
    else {
      listShown = true;
      store.showAgents();
    }
  }
</script>

{#snippet barHead()}
  {#if thread && agent}
    <AgentHeader {store} {view} {agent} {status} {thread} onpane={next => { pane = pane === next ? null : next; }} />
  {:else if pendingAgent}
    <AgentHeader {store} {view} agent={pendingAgent} status={pendingStatus} thread={null} onpane={next => { pane = pane === next ? null : next; }} />
  {/if}
{/snippet}

<!-- A phone lists the mochis on a screen of their own; a desktop keeps its sidebar beside the card, the mochis at its head (SidebarMochis.svelte). -->
{#if narrow.current}
  <AgentsRail {view} {lists} active={focus ? null : (agent?.id ?? openingAgentId)}
    onopen={open} oncreate={() => { focus = { kind: 'new' }; }} />
{/if}

<!-- The panel's Linked threads asks for it (RightPanel.svelte); the chat page's header draws it there, this page in a mochi's thread. -->
{#if coordinationRequest.threadId && coordinationRequest.store === store && store.openThread?.id === coordinationRequest.threadId}
  <CoordinationDialog {store} threadId={coordinationRequest.threadId} onclose={closeCoordination} />
{/if}

<main class="agents-main" class:open={detail} inert={rightPanel.maximized && !rightPanel.floating && store.panelOpen && !narrow.current} data-testid="agents-page">
  <div class="agents-card framed" class:chat={!focus && !!(thread || pendingAgent)}>
    {#if view.error || view.loadError}
      <div class="agent-error"><Notice icon={CircleAlert} tone="danger" role="alert" detail={view.error || view.loadError}>
        {#snippet actions()}<button type="button" class="small" onclick={() => { view.error = ''; void view.refresh(); }}>{labels.retry}</button>{/snippet}
      </Notice></div>
    {/if}
    {#if snapshot && store.connectionShown !== 'ready'}<div class="agent-error"><Notice icon={WifiOff} detail={labels.stale} /></div>{/if}

    {#if focus}
      <header class="agents-detail-head">
        <button type="button" class="ghost icon agent-mobile-back" aria-label={labels.backToChat} title={labels.backToChat} onclick={back}><ArrowLeft size={18} strokeWidth={1.75} /></button>
        <h2 class="agents-detail-heading">{focus.kind === 'new' ? labels.newAgent : labels.engineSettings}</h2>
      </header>
      <div class="agents-body">
        {#if focus.kind === 'new'}
          <AgentEditor {view} ondone={created => { focus = null; void beginOpen(created.id); }} oncancel={() => { focus = null; }} />
        {:else}
          <AgentEngineSettings {view} />
        {/if}
      </div>
    {:else if thread && agent}
      {#if narrow.current}<AgentHeader {store} {view} {agent} {status} {thread} onpane={next => { pane = pane === next ? null : next; }} onback={back} />{/if}
      {#if status?.problem && agent.status !== 'archived'}
        <AgentProblem {view} {agent} problem={keptText(status.problem)} onfix={() => { pane = 'settings'; }} />
      {/if}
      <div class="agents-chat">
        <ChatView {store} {locked} />
        {#if firstTask && agent}
          <div class="agent-first-task" data-testid="bot-first-task">
            <AgentAvatar kind="profile" id={agent.id} name={agent.name} avatar={agent.avatar} size={40} lit={avatarLit({ open: true })} />
            <p>{labels.deskPanel.workEmpty}</p>
            {#if store.owner}<button type="button" class="small" data-testid="desk-work-start" onclick={() => focusComposer({ typing: true })}><span class="ui-label">{labels.deskPanel.workStart}</span></button>{/if}
          </div>
        {/if}
      </div>
      <AgentSheet {view} {agent} {pane} onclose={() => { pane = null; }} onpane={next => { pane = next; }} />
    {:else if thread}
      <!-- A thread the snapshot does not name yet, a moment after the agent was created. -->
      <div class="agents-chat"><ChatView {store} /></div>
    {:else if !snapshot && view.loadError}
      <p class="agent-empty">{labels.offline}</p>
    {:else if snapshot && !rows.length}
      <!-- The app's one empty view: the house bot, the line, then what a bot is for and the way to make one. -->
      <EmptyState line={elsewhere && here ? fill(labels.noAgentsOn, { machine: here.label }) : labels.noAgents} testid="agents-empty">
        {#snippet action()}
          <p>{labels.welcomeHint}</p>
          {#if store.owner}<button type="button" class="primary" onclick={() => { focus = { kind: 'new' }; }} data-testid="agents-first"><span class="ui-label">{labels.createAgent}</span></button>
          {:else}<p data-testid="agents-guest">{labels.onComputer}</p>{/if}
        {/snippet}
      </EmptyState>
    {:else if openFailed}
      <div class="agent-error"><Notice icon={CircleAlert} tone="danger" role="alert" detail={labels.openFailed}>
        {#snippet actions()}<button type="button" class="small" onclick={openDefault} data-testid="agents-open-retry">{labels.retry}</button>{/snippet}
      </Notice></div>
    {:else}
      {#if pendingAgent && narrow.current}<AgentHeader {store} {view} agent={pendingAgent} status={pendingStatus} thread={null} onpane={next => { pane = pane === next ? null : next; }} onback={back} />{/if}
      <div class="agents-chat"><ThreadLoading progress={store.loadingBytes ?? null} /></div>
    {/if}
  </div>
</main>
