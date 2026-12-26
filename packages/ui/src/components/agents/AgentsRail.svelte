<script lang="ts">
  import { threadWait } from '../../lib/background';
  import type { Component } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { Bot, Brain, FilePen, FileText, Globe, Hourglass, Layers, MessageCircleQuestionMark, Moon, PenLine, Play, RotateCw, Search, SquareTerminal, TriangleAlert, Wrench } from '@lucide/svelte';
  import type { AgentStatus, ThreadSummary } from '@boite/contracts';
  import { agentMenuItems, pickAgentAction, saveAgent } from '../../lib/agent-menu';
  import { hasConversation } from '../../lib/agent-new-session';
  import { botLeaving, leavingLine } from '../../lib/agent-move-flow';
  import { railBotState, type RailBotState } from '../../lib/app-rail';
  import { agentRows, liveActivity, previewOf, statusOf, waitingOn, type ActivityKind, type AgentMood, type AgentRowData, type AgentsView } from '../../lib/agents.svelte';
  import { contextMenu } from '../../lib/context-menu.svelte';
  import type { AgentPane } from '../../lib/store/layout.svelte';
  import { keptText } from '../../lib/kept-words';
  import { strings } from '../../lib/strings';
  import { workspace, type Machine } from '../../lib/workspace.svelte';
  import RailFrame from '../RailFrame.svelte';
  import EmptyState from '../EmptyState.svelte';
  import AgentAvatar from './AgentAvatar.svelte';
  import { avatarLit } from '../../lib/avatar-lit';
  import AgentRow from './AgentRow.svelte';
  import { minuteClock } from '../../lib/clock.svelte';
  import { nextWakeLine } from '../../lib/schedule';
  import { tabHeader } from '../../lib/tab-header.svelte';

  /**
   * The Bots screen on a phone, and in a window as narrow. A desktop lists the
   * mochis at the head of its sidebar instead (`SidebarMochis.svelte`), beside
   * the open mochi's conversation.
   *
   * The screen lists the agents
   * listed the way a messenger lists its chats in the thread list's frame
   * (`RailFrame`) under the phone header, which this page lends its search and
   * its one "+" (`tabHeader`): one card of rows,
   * each with its robot by state, its name, what it does this second or the
   * last thing it said, the missed answers or the time, and its next wake.
   * Like the thread list, it holds every connected machine's agents, pinned
   * ones first then newest first, each row with its machine's icon once there
   * are two. A row has the thread
   * rows' menu, cut to what a bot has (`agentMenuItems`), on a right click or
   * a long press. A bot waiting to move once its turn ends says where it goes.
   */
  type MachineAgents = { machine: Machine; view: AgentsView };
  let { view, lists, active, onopen, oncreate }: {
    /** The page's machine: the one a new agent and the engine settings belong to. */
    view: AgentsView;
    /** Each listed machine's agents, the page's own first. */
    lists: MachineAgents[];
    /** The agent whose thread is open, on the page's machine. */
    active: string | null;
    /** Opens the agent, with one of its panes when named. */
    onopen: (machine: Machine, agentId: string, pane?: AgentPane) => void;
    oncreate: () => void;
  } = $props();


  const labels = $derived(strings.agents);
  const now = $derived(minuteClock.now);

  const phone = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');
  const multi = $derived(workspace.machinesOr(view.store).length > 1);
  /** A row names its machine only when the bot lives on another one, or its own is out of reach: on this window's machine the glyph says nothing. */
  const elsewhere = (machine: Machine) => multi && (machine.store !== workspace.primary || machine.store.connectionShown !== 'ready') ? machine : undefined;
  /** The phone header's search, which this page lent it; a desktop column has none. */
  const needle = $derived(tabHeader.query.trim().toLowerCase());
  const rows = $derived(lists
    .flatMap(list => agentRows(list.view.snapshot).filter(row => !needle || row.profile.name.toLowerCase().includes(needle)).map(row => ({ ...list, row })))
    .sort((a, b) => Number(b.row.profile.pinned === true) - Number(a.row.profile.pinned === true) || b.row.at - a.row.at || a.row.profile.name.localeCompare(b.row.profile.name)));
  /** A search also reaches what the list leaves out: archived agents. */
  const found = $derived(needle ? lists.flatMap(({ machine, view: owner }) =>
    (owner.snapshot?.profiles ?? []).filter(a => a.status === 'archived' && a.name.toLowerCase().includes(needle)).map(profile => ({ machine, profile }))) : []);

  /** The thread's row, live between two snapshots, when this client holds it. */
  function threadOf(machine: Machine, status: AgentStatus | null): ThreadSummary | null {
    return status?.threadId ? machine.store.rowOf(status.threadId) ?? null : null;
  }
  type Tone = 'idle' | 'working' | 'queued' | 'waiting' | 'error' | 'asleep';
  /** The row's words for the rail's states: one decision (`railBotState`) for both. */
  const TONES: Record<RailBotState, Tone> = { idle: 'idle', working: 'working', queued: 'queued', waiting: 'waiting', failed: 'error', paused: 'asleep' };
  function toneOf(row: AgentRowData, thread: ThreadSummary | null, asking: boolean): Tone {
    return TONES[railBotState(row.profile, row.status, thread, asking)];
  }
  /** The glyph of each kind of step, the way the timeline draws its calls. */
  const GLYPHS: Record<ActivityKind, Component<{ size?: number; strokeWidth?: number }>> = {
    command: SquareTerminal, edit: FilePen, write: FilePen, read: FileText, search: Search, fetch: Globe, web: Globe, agent: Bot, other: Wrench,
    sleep: Hourglass, thinking: Brain, compacting: Layers, starting: Play, retrying: RotateCw, provider: Hourglass, writing: PenLine,
  };
  /**
   * What the row says under the name, with its glyph: the step it is on while
   * it works, the question it waits on, why it failed, that it sleeps, else
   * the last thing it said; a new agent shows what it is for.
   */
  function lineOf(machine: Machine, row: AgentRowData, thread: ThreadSummary | null, tone: Tone): { text: string; icon?: Component<{ size?: number; strokeWidth?: number }> } {
    if (tone === 'asleep') return { text: labels.state.paused, icon: Moon };
    if (tone === 'working') {
      const step = liveActivity(row.status, thread);
      return { text: step?.text ?? labels.state.working, icon: GLYPHS[step?.kind ?? 'thinking'] };
    }
    if (tone === 'queued') return { text: labels.state.queued, icon: Hourglass };
    if (tone === 'waiting') return { text: waitingOn(machine.store, row.status?.threadId) ?? labels.state.waiting, icon: MessageCircleQuestionMark };
    if (tone === 'error') return { text: keptText(row.status?.problem ?? '') || labels.state.error, icon: TriangleAlert };
    // At rest, as the desktop card: an answer not read yet, else its next wake, else what it last said, never its description.
    const last = row.status?.last ? previewOf(row.status.last.text) : null;
    const wake = row.profile.status === 'active' ? row.status?.nextWake : null;
    if (last && (row.status?.unread ?? 0) > 0) return { text: last };
    return { text: wake ? nextWakeLine(wake, now) : last ?? labels.state.idle };
  }
  /** How the face looks: the tone, with answers not read yet over a rest. The row's mark says the state (AgentRow.svelte). */
  function moodOf(tone: Tone, unread: number): AgentMood {
    return tone === 'idle' && unread > 0 ? 'unread' : tone;
  }
  function earliest(a: number | null | undefined, b: number | null | undefined): number | null {
    return a == null ? b ?? null : b == null ? a : Math.min(a, b);
  }
  /** The row whose name is a field, `[machine, agent]`: ids can collide between machines. */
  let renaming = $state<string | null>(null);
  const rowKey = (machine: Machine, id: string) => JSON.stringify([machine.id, id]);
  /** The row's menu, answered through the bot's own machine; the toast it may raise is the page's. */
  function menu(event: MouseEvent, machine: Machine, owner: AgentsView, id: string) {
    const agent = owner.snapshot?.profiles.find(p => p.id === id);
    const items = agent ? agentMenuItems(owner.store, agent, { open: owner === view && active === id, phone: phone.current, leaving: botLeaving(owner, id) !== null, conversation: hasConversation(owner, id), merged: statusOf(owner.snapshot, id)?.merged ?? null }) : [];
    if (!agent || !items.length) return;
    contextMenu.open(event, items, action => pickAgentAction(owner, agent, action, {
      open: () => onopen(machine, id),
      edit: () => onopen(machine, id, 'settings'),
      rename: () => { renaming = rowKey(machine, id); },
      report: view.store
    }));
  }
  function rename(owner: AgentsView, id: string, name: string | null) {
    renaming = null;
    const next = name?.trim() ?? '';
    const agent = owner.snapshot?.profiles.find(p => p.id === id);
    if (next && agent && next !== agent.name) void saveAgent(owner, id, { name: next }, view.store);
  }
  // On a phone the tab header owns the search and create buttons.
  $effect(() => {
    if (!phone.current) return;
    const owner = view.store.owner;
    return tabHeader.lend({
      searchLabel: labels.search,
      searchTestid: 'agents-search-toggle',
      create: owner ? {
        label: labels.newAgent,
        testid: 'agents-create',
        onpick: oncreate,
      } : null,
    });
  });
</script>

<RailFrame store={view.store} kind="agents-rail" label={labels.heading}>
  <!-- A phone's page head is the tab header's (tabHeader above). -->
  {#snippet head()}{/snippet}
  {@render list()}
</RailFrame>

{#snippet list()}
  {#if rows.length}
    <section class="agents-card" aria-label={labels.heading}>
      {#each rows as { machine, view: owner, row } (JSON.stringify([machine.id, row.profile.id]))}
        {@const thread = threadOf(machine, row.status)}
        {@const tone = toneOf(row, thread, !!waitingOn(machine.store, row.status?.threadId))}
        {@const line = lineOf(machine, row, thread, tone)}
        {@const unread = row.status?.unread ?? 0}
        {@const wait = machine.store.connectionShown === 'ready' && row.profile.status === 'active' && tone !== 'error' ? threadWait(thread, machine.store) : null}
        <AgentRow title={row.profile.name} builtin={!!row.profile.builtin} open={owner === view && active === row.profile.id} {unread} away={machine.store.connectionShown !== 'ready'}
          at={row.status?.last?.at ?? 0} {now} tone={wait && tone === 'idle' ? 'working' : tone === 'queued' ? 'idle' : tone} detail={line.text} icon={line.icon} {wait}
          since={tone === 'working' ? earliest(thread?.requestSince, thread?.runningSince) : null}
          wake={tone === 'idle' && row.profile.status === 'active' && row.status?.nextWake ? row.status.nextWake : null}
          machine={elsewhere(machine)} machineId={machine.id} preloadThread={row.status?.threadId ?? null} testid="agent-entry-{row.profile.id}" onclick={() => onopen(machine, row.profile.id)}
          pending={leavingLine(owner, row.profile.id)} pinned={row.profile.pinned === true} onmenu={event => menu(event, machine, owner, row.profile.id)}
          renaming={renaming === rowKey(machine, row.profile.id)} onrename={name => rename(owner, row.profile.id, name)}>
          {#snippet picture()}<AgentAvatar kind="profile" id={row.profile.id} name={row.profile.name} avatar={row.profile.avatar} mood={moodOf(tone, unread)} size={34}
            lit={avatarLit({ open: owner === view && active === row.profile.id, attention: tone === 'waiting', failed: tone === 'error', unread })} />{/snippet}
        </AgentRow>
      {/each}
    </section>
    <!-- A paired device reads its mochis and makes or changes none: the line says where that is done. -->
    {#if !view.store.owner && !needle}<p class="agents-guest-note" data-testid="agents-guest">{labels.onComputer}</p>{/if}
  {/if}
  {#if found.length}
    <section class="agents-card">
      {#each found as entry (JSON.stringify([entry.machine.id, entry.profile.id]))}
        <AgentRow title={entry.profile.name} at={0} {now} detail={labels.state.archived} machine={elsewhere(entry.machine)} machineId={entry.machine.id} testid="agent-entry-{entry.profile.id}" onclick={() => onopen(entry.machine, entry.profile.id)}>
          {#snippet picture()}<AgentAvatar kind="profile" id={entry.profile.id} name={entry.profile.name} avatar={entry.profile.avatar} size={34} />{/snippet}
          {#snippet aside()}{/snippet}
        </AgentRow>
      {/each}
    </section>
  {/if}
  <!-- A phone shows no card beside the list: an empty list says so here, in the card's own drawing (AgentsPage.svelte). -->
  {#if !needle && !rows.length}
    {#if lists.length && lists.every(list => list.view.snapshot)}
      <EmptyState line={labels.noAgents} testid="agents-rail-empty">
        {#snippet action()}
          <p>{labels.welcomeHint}</p>
          {#if view.store.owner}<button type="button" class="primary" onclick={oncreate} data-testid="agents-rail-first"><span class="ui-label">{labels.createAgent}</span></button>
          {:else}<p data-testid="agents-guest">{labels.onComputer}</p>{/if}
        {/snippet}
      </EmptyState>
    {:else if lists.some(list => !list.view.snapshot && list.view.loadError)}
      <p class="agent-empty" data-testid="agents-rail-offline">{labels.offline}</p>
    {/if}
  {/if}
  {#if needle && !rows.length && !found.length}<p class="agent-empty">{labels.noMatch}</p>{/if}

{/snippet}
