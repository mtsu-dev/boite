<script lang="ts">
  import { MessageSquare, Plus } from '@lucide/svelte';
  import type { AgentProfile } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { count } from '../lib/format';
  import { machineName, workspace, type Machine } from '../lib/workspace.svelte';
  import { experimentOn } from '../lib/experiments.svelte';
  import { agentDirectory } from '../lib/agent-directory.svelte';
  import { AgentsView, agentRows, liveActivity, resetBuiltin, waitingOn, type AgentMood, type AgentRowData } from '../lib/agents.svelte';
  import { agentMenuItems, pickAgentAction } from '../lib/agent-menu';
  import { moveBot, moveItems } from '../lib/agent-move-flow';
  import type { AgentPane } from '../lib/store/layout.svelte';
  import { watchTeams, type TeamRow } from '../lib/teams.svelte';
  import { botEngine, newBot, newTeam, showTeam } from '../lib/agents-view.svelte';
  import { teamsParts } from '../lib/teams-entry';
  import { separator, type MenuItem } from '../lib/menu';
  import { contextMenu } from '../lib/context-menu.svelte';
  import { longPress } from '../lib/long-press';
  import { railBotState, type RailBotState } from '../lib/app-rail';
  import { avatarLit } from '../lib/avatar-lit';
  import { QuotaReorder } from '../lib/quota-reorder.svelte';
  import { railOrder } from '../lib/rail-order.svelte';
  import { mochiLine, moveInGroup, restingLabel, splitMochis } from '../lib/sidebar-mochis';
  import AgentAvatar from './agents/AgentAvatar.svelte';
  import BuiltinBadge from './agents/BuiltinBadge.svelte';
  import Elapsed from './Elapsed.svelte';
  import ForYou from './ForYou.svelte';

  /**
   * The head of the desktop's sidebar, above the threads: "For you" (ForYou.svelte),
   * then the mochis and teams of every machine. One with something in hand (a turn,
   * a queued one, a question for you, a failure) has a row: its robot in its state
   * ring, its name and a live line, the step and how long it has run or what it
   * asks, in the waiting colour. The others fold into small faces, then "N at rest";
   * hovering one names it and a click opens it. Teams lead, then the bots, pinned
   * first then oldest, until the user drags one (lib/rail-order.svelte.ts): rows up
   * and down, faces left and right, or the arrow keys, Home and End on a focused one.
   * A right click or a long press gives the menu the mochi lists share
   * (``agentMenuItems``), a team's its chat's. The "+" makes a mochi or a team.
   */
  let { store }: { store: Store } = $props();

  const labels = $derived(strings.sidebar.mochis);
  const machines = $derived(workspace.machinesOr(store));
  /** A name card says its machine once there are two. */
  const several = $derived(machines.length > 1);
  const botsOn = $derived(experimentOn('resident-agents'));
  const teamsOn = $derived(botsOn && experimentOn('teams'));
  const watchedTeams = watchTeams(() => teamsOn ? machines : []);

  type Bot = { machine: Machine; row: AgentRowData };
  type Entry = { key: string; state: RailBotState } & ({ kind: 'team'; team: TeamRow } | { kind: 'bot'; bot: Bot });

  /** Pinned bots first, then in the order they were made: a mochi keeps its place as it talks. */
  const bots = $derived(botsOn ? machines
    .flatMap(machine => agentRows(agentDirectory(machine.store).snapshot).map(row => ({ machine, row })))
    .sort((a, b) => Number(b.row.profile.pinned === true) - Number(a.row.profile.pinned === true) || a.row.profile.createdAt - b.row.profile.createdAt) : []);
  const teams = $derived(teamsOn ? watchedTeams() : []);
  const reorder = new QuotaReorder({
    order: () => railOrder.current,
    onreorder: () => async (order: string[]) => { railOrder.save(order); return true; },
    item: '.mochi-entry', attribute: 'railId', grip: '.mochi-entry',
    scroller: (root) => root.closest<HTMLElement>('.scroll'),
    axis: (item) => item.classList.contains('face') ? 'x' : 'y'
  });
  const entries = $derived(reorder.sort<Entry>([
    ...teams.map(team => ({ key: `${team.machine.id}:team:${team.team.id}`, kind: 'team' as const, team, state: teamState(team) })),
    ...bots.map(bot => ({ key: `${bot.machine.id}:bot:${bot.row.profile.id}`, kind: 'bot' as const, bot, state: botState(bot) }))
  ], entry => entry.key));
  const split = $derived(splitMochis(entries, entry => entry.state));

  /** The bot whose conversation the Mochis page shows, on the window's machine. */
  const openBot = $derived.by(() => {
    const thread = store.openThread;
    if (store.page !== 'agents' || !thread) return null;
    const directory = agentDirectory(store);
    return directory.agentOfThread(thread.id)?.id ?? directory.ownerOf(thread)?.id ?? null;
  });
  const openTeam = $derived(store.page === 'agents' ? store.openThread?.teamId ?? null : null);

  function threadOf(machine: Machine, threadId: string | null | undefined) {
    return threadId ? machine.store.threads.find(entry => entry.id === threadId) ?? null : null;
  }
  function botState({ machine, row }: Bot): RailBotState {
    const threadId = row.status?.threadId;
    return railBotState(row.profile, row.status, threadOf(machine, threadId), waitingOn(machine.store, threadId) !== null);
  }
  /** A team stands as its chat does: at work while a turn runs in it, waiting while it asks you something. */
  function teamState({ machine, team, chat }: TeamRow): RailBotState {
    return railBotState({ status: team.paused ? 'paused' : 'active' }, null, chat ?? null, waitingOn(machine.store, team.threadId) !== null);
  }
  function lineOf(entry: Entry) {
    if (entry.kind === 'team') {
      const { machine, team, chat } = entry.team;
      return mochiLine(entry.state, { asking: waitingOn(machine.store, team.threadId), since: chat?.status === 'running' ? chat.runningSince ?? null : null });
    }
    const { machine, row } = entry.bot;
    const thread = threadOf(machine, row.status?.threadId);
    return mochiLine(entry.state, {
      step: liveActivity(row.status, thread)?.text,
      asking: waitingOn(machine.store, row.status?.threadId),
      problem: row.status?.problem,
      since: thread?.status === 'running' ? thread.runningSince ?? thread.progress?.since ?? null : null
    });
  }
  function selectedOf(entry: Entry): boolean {
    return entry.kind === 'bot'
      ? entry.bot.machine.store === store && openBot === entry.bot.row.profile.id
      : entry.team.machine.store === store && openTeam === entry.team.team.id;
  }
  function nameOf(entry: Entry): string {
    return entry.kind === 'bot' ? entry.bot.row.profile.name : entry.team.team.name;
  }
  const unreadOf = (entry: Entry) => entry.kind === 'bot' ? entry.bot.row.status?.unread ?? 0 : entry.team.chat?.unread ? 1 : 0;
  function moodOf(entry: Entry, unread: boolean): AgentMood {
    if (entry.state === 'working') return 'working';
    if (entry.state === 'queued') return 'queued';
    if (entry.state === 'waiting') return 'waiting';
    if (entry.state === 'failed') return 'error';
    if (entry.state === 'paused') return 'asleep';
    return unread ? 'unread' : 'idle';
  }
  /**
   * What an entry says of itself: its name, a row's live line or a face's pause, its replies not read yet, then its
   * machine once there are several. Read out joined by commas; a face's name card shows them too.
   */
  function partsOf(entry: Entry, unread: number, line: string | null = null): string[] {
    const machine = entry.kind === 'bot' ? entry.bot.machine : entry.team.machine;
    const unreadWords = !unread ? null : entry.kind === 'team' ? strings.app.rail.unread : unread === 1 ? strings.app.rail.unreadOne : fill(strings.app.rail.unreadMany, { count: String(unread) });
    return [nameOf(entry), line ?? (entry.state === 'paused' ? strings.app.rail.state.paused : null), unreadWords, several ? machineName(machine) : null].filter((part): part is string => !!part);
  }
  /** The members as pictures: the bot's own when its machine's bots are read, else the robot its id picks. */
  function pictures({ machine, team }: TeamRow) {
    const profiles = agentDirectory(machine.store).snapshot?.profiles ?? [];
    return team.members.map(member => profiles.find(profile => profile.id === member.botId) ?? { id: member.botId, name: member.name, avatar: '' });
  }

  function open(entry: Entry) {
    if (entry.kind === 'bot') workspace.showAgents(entry.bot.machine.store, entry.bot.row.profile.id);
    else openTeamChat(entry.team);
  }
  /** A team's chat, in place of any form the Mochis page shows; with `edit` its edit dialog over it. */
  function openTeamChat({ machine, team }: TeamRow, edit = false) {
    workspace.showAgents(machine.store);
    showTeam(machine.store, team, edit);
  }

  /** The keyboard moves an entry within the group it is drawn in, so the eye sees every move. */
  function keys(event: KeyboardEvent, entry: Entry, group: Entry[], across: boolean) {
    if (event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) {
      event.preventDefault();
      event.currentTarget?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
      return;
    }
    const to = event.key === (across ? 'ArrowLeft' : 'ArrowUp') ? 'back' : event.key === (across ? 'ArrowRight' : 'ArrowDown') ? 'ahead'
      : event.key === 'Home' ? 'first' : event.key === 'End' ? 'last' : null;
    if (!to || reorder.saving) return;
    const shown = entries.map(item => item.key);
    const next = moveInGroup(shown, group.map(item => item.key), entry.key, to);
    if (!next) return;
    event.preventDefault();
    event.stopPropagation();
    railOrder.save([...next, ...railOrder.current.filter(key => !next.includes(key))]);
    const target = event.currentTarget as HTMLElement;
    queueMicrotask(() => target.focus());
  }

  function menu(event: MouseEvent, entry: Entry) {
    if (reorder.dragging !== null) { event.preventDefault(); return; }
    if (entry.kind === 'team') { teamMenu(event, entry.team); return; }
    const { machine, row } = entry.bot;
    const agent = row.profile;
    const items = agentMenuItems(machine.store, agent, { open: machine.store === store && openBot === agent.id, leaving: !!row.status?.leaving });
    contextMenu.open(event, items, action => void pickBot(machine, agent, action));
  }
  /**
   * `agent` is the profile the menu was drawn from: Pin and Pause do what their label said, and each save reads the
   * revision of a snapshot fetched after the pick, since the Mochis page's view may never have loaded. The list has no
   * name field: Rename opens its settings.
   */
  async function pickBot(machine: Machine, agent: AgentProfile, action: string) {
    const show = (pane?: AgentPane) => workspace.showAgents(machine.store, agent.id, pane);
    if (action === 'open') return show();
    if (action === 'edit' || action === 'rename') return show('settings');
    const owner = AgentsView.of(machine.store);
    if (action === 'move') {
      // The move's confirmation lists the projects it detaches: the fresh profile's, not the menu's.
      contextMenu.follow(moveItems(machine.store, agent.id), target => void current(owner, agent.id).then(fresh => fresh && moveBot(owner, fresh, target, store)));
      return;
    }
    if (!await current(owner, agent.id)) return;
    if (action === 'reset') {
      // A refusal lands in the Mochis view's banner, which may not be on screen: the window's toast says it.
      owner.error = '';
      if (!await resetBuiltin(owner, agent) && owner.error) store.reportError(new Error(owner.error), 'minor');
      return;
    }
    pickAgentAction(owner, agent, action, { open: () => show(), edit: () => show('settings'), rename: () => show('settings'), report: store });
  }
  /** Reads the bot's machine again: its profile now, or null, with the reason in the window's toast, when it is gone. */
  async function current(owner: AgentsView, id: string): Promise<AgentProfile | null> {
    await owner.refresh();
    const fresh = owner.snapshot?.profiles.find(profile => profile.id === id);
    if (fresh) return fresh;
    store.reportError(new Error(owner.loadError || strings.connection.unavailable), 'minor');
    return null;
  }

  /**
   * A team has the menu of its chat's head (`teamMenuItems`) after Open, answered through its own machine. The menu's
   * module comes with the Teams' screens (`lib/teams-entry.ts`), fetched once a team shows; a right click that comes
   * before it waits for it, unless a newer click, key or menu takes over meanwhile.
   */
  type TeamMenuModule = typeof import('../lib/team-menu');
  let teamMenuModule: TeamMenuModule | null = null;
  let teamMenuAsk = 0;
  $effect(() => {
    if (teams.length && !teamMenuModule && teamsParts) void teamsParts.teamMenu().then(module => { teamMenuModule = module; }).catch(() => {});
  });
  function teamMenu(event: MouseEvent, row: TeamRow) {
    if (!teamsParts) return;
    const ask = ++teamMenuAsk;
    if (teamMenuModule) { contextMenu.open(event, teamMenuItemsOf(teamMenuModule, row), action => pickTeam(teamMenuModule!, row, action)); return; }
    event.preventDefault();
    event.stopPropagation();
    const opener = event.currentTarget instanceof HTMLElement ? event.currentTarget : null;
    const rect = opener?.getBoundingClientRect();
    const at = event.clientX === 0 && event.clientY === 0 && rect ? { x: rect.left + 8, y: rect.bottom } : { x: event.clientX, y: event.clientY };
    const before = contextMenu.current;
    let overtaken = false;
    const overtake = () => { overtaken = true; };
    window.addEventListener('pointerdown', overtake, true);
    window.addEventListener('keydown', overtake, true);
    void teamsParts.teamMenu().then(module => {
      teamMenuModule = module;
      if (overtaken || ask !== teamMenuAsk || contextMenu.current !== before) return;
      contextMenu.show(at, teamMenuItemsOf(module, row), action => pickTeam(module, row, action), opener);
    }).catch(error => store.reportError(error, 'minor')).finally(() => {
      window.removeEventListener('pointerdown', overtake, true);
      window.removeEventListener('keydown', overtake, true);
    });
  }
  function teamMenuItemsOf(module: TeamMenuModule, row: TeamRow): MenuItem[] {
    return [{ id: 'open', label: strings.common.open, glyph: MessageSquare }, separator('sep-open'), ...module.teamMenuItems(row.machine.store, row.team)];
  }
  function pickTeam(module: TeamMenuModule, row: TeamRow, action: string) {
    if (action === 'open') openTeamChat(row);
    else if (action === 'edit') openTeamChat(row, true);
    else void module.pickTeamAction(row.machine.store, row.team, action, store);
  }

  let addButton = $state<HTMLButtonElement>();
  /** What the Mochis page's forms offer, from here: the page owns them (agents-view.svelte.ts). */
  function addMenu(anchor: HTMLElement) {
    const rect = anchor.getBoundingClientRect();
    contextMenu.show({ x: rect.left, y: rect.bottom + 4 }, [
      { id: 'bot', label: strings.agents.newAgent },
      ...(teamsOn && store.owner ? [{ id: 'team', label: strings.teamChat.newTeam }] : []),
      ...(store.owner ? [separator('sep-engine'), { id: 'engine', label: strings.agents.engineSettings }] : [])
    ], id => { if (id === 'bot') newBot(store); else if (id === 'team') newTeam(store); else botEngine(store); }, anchor);
  }
</script>

{#snippet picture(entry: Entry, size: number, selected: boolean, unread: boolean, ring: boolean)}
  {#if entry.kind === 'bot'}
    {@const profile = entry.bot.row.profile}
    <AgentAvatar kind="profile" id={profile.id} name={profile.name} avatar={profile.avatar} {size} {ring} mood={moodOf(entry, unread)}
      lit={entry.state === 'working' || avatarLit({ open: selected, attention: entry.state === 'waiting', failed: entry.state === 'failed', unread })} />
  {:else}
    <AgentAvatar kind="team" id={entry.team.team.id} name={entry.team.team.name} members={pictures(entry.team)} {size} squircle lit={avatarLit({ open: selected, unread })} />
  {/if}
{/snippet}

<div class="sidebar-mochis" data-testid="sidebar-mochis">
  <ForYou {store} />
  {#if botsOn}
    <section class="mochis" class:reordering={reorder.dragging !== null} aria-label={labels.heading} use:reorder.track>
      <div class="head">
        <h2 class="section-label">{labels.heading}</h2>
        <button type="button" class="ghost icon small add" title={labels.add} aria-label={labels.add} aria-haspopup="menu"
          aria-expanded={contextMenu.current !== null && contextMenu.anchor === addButton} bind:this={addButton}
          data-testid="sidebar-mochis-add" onclick={(event) => addMenu(event.currentTarget)}><Plus size={15} strokeWidth={1.75} /></button>
      </div>
      {#if split.rows.length}
        <ul class="rows">
          {#each split.rows as entry (entry.key)}
            {@const selected = selectedOf(entry)}
            {@const line = lineOf(entry)}
            {@const unread = selected ? 0 : unreadOf(entry)}
            <li class="mochi-entry" class:dragging={reorder.dragging === entry.key} data-rail-id={entry.key}>
              <button type="button" class="row" class:selected aria-current={selected ? 'page' : undefined} aria-haspopup="menu"
                aria-label={partsOf(entry, unread, line?.text).join(', ')}
                aria-keyshortcuts="ArrowUp ArrowDown Home End Shift+F10 ContextMenu" title={several ? `${nameOf(entry)} · ${machineName(entry.kind === 'bot' ? entry.bot.machine : entry.team.machine)}` : undefined}
                data-testid="sidebar-mochi" data-kind={entry.kind} data-state={entry.state}
                data-agent-id={entry.kind === 'bot' ? entry.bot.row.profile.id : undefined} data-team-id={entry.kind === 'team' ? entry.team.team.id : undefined}
                data-machine-id={entry.kind === 'bot' ? entry.bot.machine.id : entry.team.machine.id}
                data-preload-view={entry.kind === 'bot' ? 'agents' : 'team'} data-preload-thread={(entry.kind === 'bot' ? entry.bot.row.status?.threadId : entry.team.team.threadId) ?? undefined}
                use:longPress onpointerdown={(event) => reorder.start(event, entry.key)} onkeydown={(event) => keys(event, entry, split.rows, false)}
                onclick={() => open(entry)} oncontextmenu={(event) => menu(event, entry)}>
                {@render picture(entry, 28, selected, unread > 0, true)}
                <span class="who">
                  <span class="name-line"><span class="name">{nameOf(entry)}</span>{#if entry.kind === 'bot' && entry.bot.row.profile.builtin}<BuiltinBadge />{/if}</span>
                  {#if line}<span class="live" data-tone={line.tone} data-testid="sidebar-mochi-live"><span class="live-text">{line.text}</span>{#if line.since !== null}<span class="live-time">· <Elapsed startedAt={line.since} finishedAt={null} active /></span>{/if}</span>{/if}
                </span>
                {#if unread}<span class="unread" data-testid="sidebar-mochi-unread" aria-hidden="true">{entry.kind === 'team' ? '' : unread > 99 ? '99+' : count(unread)}</span>{/if}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
      {#if split.resting.length}
        <div class="rest">
          <ul class="faces" aria-label={restingLabel(split.resting.length)}>
            {#each split.resting as entry (entry.key)}
              {@const selected = selectedOf(entry)}
              {@const unread = selected ? 0 : unreadOf(entry)}
              {@const parts = partsOf(entry, unread)}
              <li class="mochi-entry face" class:dragging={reorder.dragging === entry.key} data-rail-id={entry.key}>
                <button type="button" class="face-button" class:selected aria-current={selected ? 'page' : undefined} aria-label={parts.join(', ')} title={parts.join(' · ')} aria-haspopup="menu"
                  aria-keyshortcuts="ArrowLeft ArrowRight Home End Shift+F10 ContextMenu"
                  data-testid="sidebar-mochi" data-kind={entry.kind} data-state={entry.state}
                  data-agent-id={entry.kind === 'bot' ? entry.bot.row.profile.id : undefined} data-team-id={entry.kind === 'team' ? entry.team.team.id : undefined}
                  data-machine-id={entry.kind === 'bot' ? entry.bot.machine.id : entry.team.machine.id}
                  data-preload-view={entry.kind === 'bot' ? 'agents' : 'team'} data-preload-thread={(entry.kind === 'bot' ? entry.bot.row.status?.threadId : entry.team.team.threadId) ?? undefined}
                  use:longPress onpointerdown={(event) => reorder.start(event, entry.key)} onkeydown={(event) => keys(event, entry, split.resting, true)}
                  onclick={() => open(entry)} oncontextmenu={(event) => menu(event, entry)}>
                  {@render picture(entry, 22, selected, unread > 0, false)}
                  {#if unread}<span class="mark" aria-hidden="true" data-testid="sidebar-mochi-unread"></span>{/if}
                </button>
              </li>
            {/each}
          </ul>
          <span class="rest-count" data-testid="sidebar-mochis-resting">{restingLabel(split.resting.length)}</span>
        </div>
      {/if}
    </section>
  {/if}
</div>

<style>
  /* The list snaps to its rows (RailFrame.svelte, Sidebar.svelte): the head is one too, or a list brought back to its top snaps down to the first project and hides it. */
  .sidebar-mochis { display: flex; flex-direction: column; gap: 2px; padding: 4px 0 8px; scroll-snap-align: start; }
  .mochis { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 6px; padding: 8px 4px 2px 8px; }
  .head .section-label { margin: 0; }
  .add { color: var(--color-subtle); }
  .add:hover, .add[aria-expanded='true'] { color: var(--color-foreground); }
  ul { margin: 0; padding: 0; list-style: none; }
  .rows { display: flex; flex-direction: column; gap: 2px; }
  .row {
    display: flex;
    align-items: center;
    justify-content: flex-start;
    gap: 9px;
    width: 100%;
    height: auto;
    min-height: 40px;
    padding: 5px 8px;
    border: 0;
    border-radius: var(--radius-md);
    background: none;
    box-shadow: none;
    text-align: left;
    color: var(--color-foreground);
  }
  .row:hover { background: var(--color-hover); }
  .row.selected { background: var(--color-active); }
  .row :global(.agent-avatar) { flex: none; }
  .who { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px; }
  .name-line { display: flex; align-items: center; gap: 5px; min-width: 0; }
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--text-sm); font-weight: 600; line-height: 1.3; }
  .live { display: flex; gap: 4px; min-width: 0; font-size: var(--text-xs); line-height: 1.35; color: var(--color-muted-foreground); }
  .live-text { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  /* A flex line: the elapsed time is a block label (controls.css), and would drop below the dot. */
  .live-time { flex: none; display: flex; align-items: baseline; gap: 4px; white-space: nowrap; color: var(--color-subtle); font-variant-numeric: tabular-nums; }
  /* What it asks, in the waiting colour; a failure in the danger one. */
  .live[data-tone='waiting'] { color: var(--color-live); }
  .live[data-tone='failed'] { color: var(--color-danger); }
  .unread {
    flex: none;
    min-width: 8px;
    height: 16px;
    padding: 0 5px;
    border-radius: var(--radius-full);
    background: var(--color-foreground);
    color: var(--color-background);
    font-size: var(--text-xs);
    font-weight: 600;
    line-height: 16px;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }
  .unread:empty { min-width: 0; width: 8px; height: 8px; padding: 0; }
  .rest { display: flex; align-items: center; gap: 8px; min-width: 0; padding: 4px 8px; }
  .faces { display: flex; flex-wrap: wrap; gap: 4px; min-width: 0; }
  .face-button {
    position: relative;
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-md);
    background: none;
    box-shadow: none;
  }
  .face-button:hover { background: var(--color-hover); }
  .face-button.selected { background: var(--color-active); }
  .mark {
    position: absolute;
    top: 2px;
    right: 2px;
    width: 7px;
    height: 7px;
    border-radius: var(--radius-full);
    background: var(--color-foreground);
    box-shadow: 0 0 0 2px var(--color-surface-2, var(--color-background));
  }
  .rest-count { flex: none; font-size: var(--text-xs); color: var(--color-subtle); white-space: nowrap; }
  .mochi-entry.dragging { opacity: 0.55; }
  .reordering { cursor: grabbing; }
</style>
