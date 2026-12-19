<script lang="ts">
  import { floating } from '../lib/floating';
  import { onDestroy, untrack } from 'svelte';
  import { Bot as BotIcon, MessageSquare, Plus } from '@lucide/svelte';
  import type { AgentProfile } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { count } from '../lib/format';
  import { routineTitle } from '../lib/schedule';
  import { minuteClock } from '../lib/clock.svelte';
  import { machineName, workspace, type Machine } from '../lib/workspace.svelte';
  import { experimentOn } from '../lib/experiments.svelte';
  import { agentDirectory } from '../lib/agent-directory.svelte';
  import { AgentsView, agentRows, liveActivity, resetBuiltin, waitingOn } from '../lib/agents.svelte';
  import { agentMenuItems, askName, pickAgentAction } from '../lib/agent-menu';
  import { moveBot, moveItems } from '../lib/agent-move-flow';
  import type { AgentPane } from '../lib/store/layout.svelte';
  import { watchTeams, type TeamRow } from '../lib/teams.svelte';
  import { botEngine, newBot, newTeam, showTeam } from '../lib/agents-view.svelte';
  import { teamsParts } from '../lib/teams-entry';
  import { separator, type MenuItem } from '../lib/menu';
  import { contextMenu } from '../lib/context-menu.svelte';
  import { railBotState, type RailBotState } from '../lib/app-rail';
  import { QuotaReorder } from '../lib/quota-reorder.svelte';
  import { railOrder } from '../lib/rail-order.svelte';
  import { projectThreadView } from '../lib/project-threads.svelte';
  import { deskInHand, DESK_UNDER_MOCHI, mochiGroup, mochiLine, moveInGroup, orderMochis, restingLabel, wakeFull, wakeShort, type MochiEntry } from '../lib/sidebar-mochis';
  import { deskRollup, deskThreads, holdsOpen, type DeskThread } from '../lib/mochi-desk';
  import { SteadyAfter } from '../lib/steady-after';
  import FoldHeader from './FoldHeader.svelte';
  import FoldMore from './FoldMore.svelte';
  import MochiCard from './MochiCard.svelte';

  /**
   * The head of the desktop's sidebar, above the project cards: the Mochis category (what the mochis ask the user is
   * listed in Activity too), a fold like Inactive or No threads whose open state the list's layout keeps. Its header counts the mochis and
   * teams of every machine and, folded or open, says how many need the user. Inside, a card each (MochiCard.svelte):
   * the ones the user pinned first, in their place whatever they do, then the ones that need the user, then the ones at
   * work, then the rest, each group in the order the user dragged
   * (lib/rail-order.svelte.ts), the arrow keys, Home and End moving a focused card within its group. Under a card, the
   * threads its mochi still handles (MochiDeskRows.svelte), which its project's card lists as well: folded, its line
   * saying their most urgent state, until its conversation or one of them is on screen, one card at a time. Past four cards at
   * rest without threads, the others fold under "N more at rest". A right click or a long press gives the menu the
   * mochi lists share (``agentMenuItems``), a team's its chat's. The "+" makes a mochi or a team. Folded or open, the
   * header keeps two ways in: To do lists the mochis that ask something, To read the ones with replies not read; a
   * conversation can be in both, and listing them marks nothing read.
   */
  let { store }: { store: Store } = $props();

  const labels = $derived(strings.sidebar.mochis);
  const machines = $derived(workspace.machinesOr(store));
  /** A name card says its machine once there are two. */
  const several = $derived(machines.length > 1);
  const botsOn = $derived(experimentOn('resident-agents'));
  const teamsOn = $derived(botsOn && experimentOn('teams'));
  const watchedTeams = watchTeams(() => teamsOn ? machines : []);
  const uid = $props.id();
  const open = $derived(projectThreadView.foldOpen('mochis'));
  /** The cards at rest past the fourth, shown for the session. */
  let restingOpen = $state(false);

  type Bot = Extract<MochiEntry, { kind: 'bot' }>['bot'];

  /** Pinned bots first, then in the order they were made: a mochi keeps its place as it talks. */
  const bots = $derived(botsOn ? machines
    .flatMap(machine => agentRows(agentDirectory(machine.store).snapshot).map(row => ({ machine, row })))
    .sort((a, b) => Number(b.row.profile.pinned === true) - Number(a.row.profile.pinned === true) || a.row.profile.createdAt - b.row.profile.createdAt) : []);
  const teams = $derived(teamsOn ? watchedTeams() : []);
  const reorder = new QuotaReorder({
    order: () => railOrder.current,
    onreorder: () => async (order: string[]) => { railOrder.save(order); return true; },
    item: '.mochi-entry', attribute: 'railId', grip: '.mochi-head',
    scroller: (root) => root.closest<HTMLElement>('.scroll')
  });
  const entries = $derived(reorder.sort<MochiEntry>([
    ...teams.map(team => ({ key: teamKey(team), kind: 'team' as const, team, state: teamState(team) })),
    ...bots.map(bot => ({ key: botKey(bot.machine, bot.row.profile.id), kind: 'bot' as const, bot, state: botState(bot) }))
  ], entry => entry.key));
  function botKey(machine: Machine, id: string): string { return `${machine.id}:bot:${id}`; }
  function teamKey({ machine, team }: TeamRow): string { return `${machine.id}:team:${team.id}`; }

  /** The threads each mochi still handles, from its machine's desks (read while the category is open), each on the machine that holds it. */
  const desks = $derived(new Map(entries.map(entry => [entry.key, deskOf(entry)])));
  function deskOf(entry: MochiEntry): DeskThread[] {
    if (!DESK_UNDER_MOCHI || entry.kind !== 'bot') return [];
    const watches = deskInHand(agentDirectory(entry.bot.machine.store).snapshot?.watches ?? [], entry.bot.row.profile.id);
    return deskThreads(entry.bot.machine, watches, machines);
  }
  /**
   * The one card whose threads show: the mochi whose conversation is on screen, else the one that handles the thread
   * on screen. Opening another mochi or another thread folds it again.
   */
  const unfolded = $derived.by(() => {
    const picked = entries.find(entry => selectedOf(entry));
    if (picked) return picked.key;
    const open = store.openThread?.id;
    return entries.find(entry => holdsOpen(desks.get(entry.key) ?? [], store, open))?.key ?? null;
  });
  // Every machine's snapshot carries every desk while the open category lists them, none otherwise. One reader per
  // machine: a machine that joins the group takes its own without the others reading again, one that leaves gives it back.
  const deskReaders = new Map<Store, () => void>();
  $effect(() => {
    const wanted = DESK_UNDER_MOCHI && botsOn && open ? machines.map(machine => machine.store) : [];
    untrack(() => {
      for (const [owner, release] of deskReaders) if (!wanted.includes(owner)) { release(); deskReaders.delete(owner); }
      for (const owner of wanted) if (!deskReaders.has(owner)) deskReaders.set(owner, agentDirectory(owner).readDesks());
    });
  });
  $effect(() => () => { for (const release of deskReaders.values()) release(); deskReaders.clear(); });

  /** A card with threads, or whose conversation is on screen, never folds away. */
  const order = $derived(orderMochis(entries, entry => entry.state, entry => !desks.get(entry.key)?.length && !selectedOf(entry), pinnedOf));
  /** The cards drawn, top to bottom: the pinned zone, then the groups, then the resting ones once unfolded. */
  const drawnCards = $derived([...order.pinned, ...order.shown, ...(restingOpen ? order.folded : [])]);
  /** The header's two ways in, folded or open, over every card, pinned or not: what asks something, what has replies to read. */
  const asking = $derived(entries.filter(entry => mochiGroup(entry.state) === 'asks'));
  const toRead = $derived(entries.filter(entry => unreadOf(entry) > 0));
  function pinnedOf(entry: MochiEntry): boolean {
    return entry.kind === 'bot' && entry.bot.row.profile.pinned === true;
  }

  /** The bot whose conversation the Mochis page shows, on the window's machine. */
  const openBot = $derived.by(() => {
    const thread = store.openThread;
    if (store.page !== 'agents' || !thread) return null;
    const directory = agentDirectory(store);
    return directory.agentOfThread(thread.id)?.id ?? directory.ownerOf(thread)?.id ?? null;
  });
  const openTeam = $derived(store.page === 'agents' ? store.openThread?.teamId ?? null : null);

  /**
   * The category heads the project cards: a card that folds away or comes out as a turn ends or starts leaves them
   * where they are on screen (lib/steady-after.ts). What the user does in it opens under the hand, as before: opening
   * or folding the category or the cards at rest, moving a card, and the threads of a card opened from here unfolding
   * once its conversation is on screen. A pre effect runs as it is made: it comes after every value it reads.
   */
  const steady = new SteadyAfter(root => root.closest<HTMLElement>('.scroll'));
  /** The card opened from here, until its conversation is on screen or the Mochis page is left. */
  let opening: string | null = null;
  let asked: { open: boolean; resting: boolean; unfolded: string | null; order: readonly string[]; dragging: string | null } | null = null;
  $effect.pre(() => {
    const now = { open, resting: restingOpen, unfolded, order: reorder.draft ?? railOrder.current, dragging: reorder.dragging };
    const away = store.page !== 'agents';
    untrack(() => {
      const was = asked;
      asked = now;
      if (away) opening = null;
      if (!was) return;
      const opened = opening !== null && now.unfolded !== was.unfolded;
      if (now.unfolded === opening) opening = null;
      if (opened || now.open !== was.open || now.resting !== was.resting || now.order !== was.order || now.dragging !== was.dragging) steady.hold();
    });
  });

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
  function lineOf(entry: MochiEntry) {
    if (entry.kind === 'team') {
      const { machine, team, chat } = entry.team;
      return mochiLine(entry.state, { asking: waitingOn(machine.store, team.threadId), since: chat?.status === 'running' ? chat.runningSince ?? null : null });
    }
    const { machine, row } = entry.bot;
    const thread = threadOf(machine, row.status?.threadId);
    const wake = row.profile.status === 'active' ? row.status?.nextWake : null;
    return mochiLine(entry.state, {
      step: liveActivity(row.status, thread)?.text,
      asking: waitingOn(machine.store, row.status?.threadId),
      problem: row.status?.problem,
      since: thread?.status === 'running' ? thread.runningSince ?? thread.progress?.since ?? null : null,
      wake: wake ? routineTitle(wake.label).replace(/[\s.]+$/, '') : null
    });
  }
  /** A bot's next wake: its routine's name goes under its name, the time to the card's right end, whole. */
  function wakeOf(entry: MochiEntry): { at: number; short: string; full: string } | null {
    if (entry.kind !== 'bot') return null;
    const { machine, row } = entry.bot;
    const wake = row.profile.status === 'active' ? row.status?.nextWake : null;
    if (!wake) return null;
    const remote = machine.store !== workspace.primary;
    const routine = remote ? agentDirectory(machine.store).snapshot?.routines.find(item => item.id === wake.routineId) : undefined;
    const zone = routine && 'timezone' in routine.schedule ? routine.schedule.timezone : null;
    return { at: wake.at, short: wakeShort(wake.at, minuteClock.now), full: wakeFull(wake.at, remote ? { zone } : null) };
  }
  function selectedOf(entry: MochiEntry): boolean {
    return entry.kind === 'bot'
      ? entry.bot.machine.store === store && openBot === entry.bot.row.profile.id
      : entry.team.machine.store === store && openTeam === entry.team.team.id;
  }
  function nameOf(entry: MochiEntry): string {
    return entry.kind === 'bot' ? entry.bot.row.profile.name : entry.team.team.name;
  }
  function machineOf(entry: MochiEntry): Machine {
    return entry.kind === 'bot' ? entry.bot.machine : entry.team.machine;
  }
  const unreadOf = (entry: MochiEntry) => selectedOf(entry) ? 0 : entry.kind === 'bot' ? entry.bot.row.status?.unread ?? 0 : entry.team.chat?.unread ? 1 : 0;
  /** What a card says of itself, read out joined by commas: its name, its line, its replies not read yet, then its machine once there are several. */
  function partsOf(entry: MochiEntry, unread: number, line: string, wake: string | null = null): string[] {
    return [nameOf(entry), line, wake, unreadWords(entry, unread), several ? machineName(machineOf(entry)) : null].filter((part): part is string => !!part);
  }
  function unreadWords(entry: MochiEntry, unread: number): string | null {
    return !unread ? null : entry.kind === 'team' ? strings.app.rail.unread : unread === 1 ? strings.app.rail.unreadOne : fill(strings.app.rail.unreadMany, { count: String(unread) });
  }

  /**
   * To do and To read: each lists its mochis under the header, the pick opening that conversation. Listing them reads
   * nothing; only the conversation opened does, as anywhere else.
   */
  let preview = $state.raw<{ anchor: HTMLElement; kind: 'asks' | 'unread' } | null>(null);
  let delay: ReturnType<typeof setTimeout>;
  const previewRows = $derived(preview?.kind === 'asks' ? asking : toRead);

  function hidePreview() {
    clearTimeout(delay);
    preview = null;
  }

  function peek(event: PointerEvent, kind: 'asks' | 'unread') {
    if (event.pointerType !== 'mouse' || !(event.currentTarget instanceof HTMLElement)) return;
    const anchor = event.currentTarget;
    hidePreview();
    delay = setTimeout(() => { if (anchor.isConnected && !contextMenu.current) preview = { anchor, kind }; }, 180);
  }

  function leave() {
    clearTimeout(delay);
    delay = setTimeout(hidePreview, 180);
  }

  onDestroy(() => clearTimeout(delay));
  $effect(() => {
    if (!preview) return;
    if (!previewRows.length || contextMenu.current) return hidePreview();
    const escape = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      hidePreview();
    };
    window.addEventListener('keydown', escape, true);
    return () => window.removeEventListener('keydown', escape, true);
  });

  function showList(anchor: HTMLElement, list: MochiEntry[], kind: 'asks' | 'unread') {
    hidePreview();
    const rect = anchor.getBoundingClientRect();
    const items: MenuItem[] = list.map(entry => ({
      id: entry.key,
      label: several ? `${nameOf(entry)} · ${machineName(machineOf(entry))}` : nameOf(entry),
      hint: kind === 'asks' ? lineOf(entry).text : unreadWords(entry, unreadOf(entry)) ?? undefined,
      live: kind === 'asks',
    }));
    contextMenu.show({ x: rect.left, y: rect.bottom + 4 }, items, key => {
      const entry = entries.find(item => item.key === key);
      if (entry) openEntry(entry);
    }, anchor);
  }

  function openEntry(entry: MochiEntry) {
    if (entry.kind === 'bot') { opening = entry.key; workspace.showAgents(entry.bot.machine.store, entry.bot.row.profile.id); }
    else openTeamChat(entry.team);
  }
  /** A team's chat, in place of any form the Mochis page shows; with `edit` its edit dialog over it. */
  function openTeamChat(row: TeamRow, edit = false) {
    opening = teamKey(row);
    workspace.showAgents(row.machine.store);
    showTeam(row.machine.store, row.team, edit);
  }

  /** The keyboard moves a card within the group it is drawn in, so the eye sees every move. */
  function keys(event: KeyboardEvent, entry: MochiEntry) {
    if (event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) {
      event.preventDefault();
      event.currentTarget?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
      return;
    }
    const to = event.key === 'ArrowUp' ? 'back' : event.key === 'ArrowDown' ? 'ahead' : event.key === 'Home' ? 'first' : event.key === 'End' ? 'last' : null;
    if (!to || reorder.saving) return;
    const drawn = drawnCards;
    const groupOf = (item: MochiEntry) => mochiGroup(item.state, pinnedOf(item));
    const group = drawn.filter(item => groupOf(item) === groupOf(entry)).map(item => item.key);
    const next = moveInGroup(entries.map(item => item.key), group, entry.key, to);
    if (!next) return;
    event.preventDefault();
    event.stopPropagation();
    railOrder.save([...next, ...railOrder.current.filter(key => !next.includes(key))]);
    const target = event.currentTarget as HTMLElement;
    queueMicrotask(() => target.focus());
  }

  function menu(event: MouseEvent, entry: MochiEntry) {
    if (reorder.dragging !== null) { event.preventDefault(); return; }
    if (entry.kind === 'team') { teamMenu(event, entry.team); return; }
    const { machine, row } = entry.bot;
    const agent = row.profile;
    const items = agentMenuItems(machine.store, agent, { open: machine.store === store && openBot === agent.id, leaving: !!row.status?.leaving, merged: row.status?.merged ?? null });
    contextMenu.open(event, items, action => void pickBot(machine, agent, action));
  }
  /**
   * `agent` is the profile the menu was drawn from: Pin and Pause do what their label said, and each save reads the
   * revision of a snapshot fetched after the pick, since the Mochis page's view may never have loaded. The list has no
   * name field: Rename opens its settings on the Name field.
   */
  async function pickBot(machine: Machine, agent: AgentProfile, action: string) {
    const show = (pane?: AgentPane) => { opening = botKey(machine, agent.id); workspace.showAgents(machine.store, agent.id, pane); };
    if (action === 'open') return show();
    if (action === 'rename') askName(agent.id);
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
    pickAgentAction(owner, agent, action, { open: () => show(), edit: () => show('settings'), rename: () => { askName(agent.id); show('settings'); }, report: store });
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
  const addOpen = $derived(contextMenu.current !== null && contextMenu.anchor === addButton);
  /** It promises a team only when its menu offers one. */
  const addLabel = $derived(teamsOn && store.owner ? labels.add : strings.agents.newAgent);
  /** What the Mochis page's forms offer, from here: the page owns them (agents-view.svelte.ts). */
  function addMenu(anchor: HTMLElement) {
    hidePreview();
    const rect = anchor.getBoundingClientRect();
    contextMenu.show({ x: rect.left, y: rect.bottom + 4 }, [
      { id: 'bot', label: strings.agents.newAgent },
      ...(teamsOn && store.owner ? [{ id: 'team', label: strings.teamChat.newTeam, hint: strings.teamChat.newTeamHint }] : []),
      ...(store.owner ? [separator('sep-engine'), { id: 'engine', label: strings.agents.engineSettings, hint: strings.agents.engineSettingsHint }] : [])
    ], id => { if (id === 'bot') newBot(store); else if (id === 'team') newTeam(store); else botEngine(store); }, anchor);
  }
</script>

{#snippet card(entry: MochiEntry)}
  {@const unread = unreadOf(entry)}
  {@const line = lineOf(entry)}
  {@const wake = wakeOf(entry)}
  {@const desk = desks.get(entry.key) ?? []}
  {@const threadsShown = unfolded === entry.key}
  {@const rollup = threadsShown ? null : deskRollup(desk)}
  {@const rollupWords = rollup ? fill(rollup.count === 1 ? strings.sidebar.rollupOne : strings.sidebar.rollupMany, { count: String(rollup.count), state: strings.sidebar.state[rollup.kind] }) : null}
  <MochiCard {entry} selected={selectedOf(entry)} {unread} {line} label={partsOf(entry, unread, rollupWords ? `${line.text}, ${rollupWords}` : line.text, wake?.full).join(', ')}
    title={several ? `${nameOf(entry)} · ${machineName(machineOf(entry))}` : nameOf(entry)} {wake} pinned={pinnedOf(entry)} {desk} unfolded={threadsShown} {rollup}
    dragging={reorder.dragging === entry.key} onopen={() => openEntry(entry)} onmenu={(event) => menu(event, entry)}
    onkeydown={(event) => keys(event, entry)} onpointerdown={(event) => reorder.start(event, entry.key)} />
{/snippet}

{#snippet add()}
  <!-- Its tooltip leaves once the menu opens, never over the first item. -->
  <button type="button" class="ghost icon small add" title={addOpen ? undefined : addLabel} aria-label={addLabel} aria-haspopup="menu"
    aria-expanded={addOpen} bind:this={addButton}
    data-testid="sidebar-mochis-add" onclick={(event) => addMenu(event.currentTarget)}><Plus size={15} strokeWidth={1.75} /></button>
{/snippet}

<div class="sidebar-mochis" data-testid="sidebar-mochis" use:steady.track>
  {#if botsOn && entries.length === 0}
    <!-- No mochi and no team on any machine: one quiet row to the Mochis page, whose empty state explains and creates. -->
    <section class="category empty" aria-label={labels.heading} data-testid="sidebar-mochis-category">
      <div class="category-head">
        <button type="button" class="ghost empty-row" title={labels.none} data-testid="sidebar-mochis-open" onclick={() => workspace.showAgents(store)}>
          <span class="glyph"><BotIcon size={14} aria-hidden="true" /></span><span class="label ui-label">{labels.heading}</span>
        </button>
        {#if store.owner}{@render add()}{/if}
      </div>
    </section>
  {:else if botsOn}
    <section class="category" class:reordering={reorder.dragging !== null} aria-label={labels.heading} data-testid="sidebar-mochis-category">
      <div class="category-head">
        <FoldHeader label={labels.heading} count={entries.length} {open} controls={uid} testid="sidebar-mochis-toggle" hint={labels.hint}
          onclick={() => projectThreadView.toggleFold('mochis')}>
          {#snippet icon()}<span class="glyph"><BotIcon size={14} aria-hidden="true" /></span>{/snippet}
        </FoldHeader>
        {#if asking.length > 0 || toRead.length > 0}<div class="ways">
        {#if asking.length > 0}
          {@const asksLabel = asking.length === 1 ? labels.yourTurnOne : fill(labels.yourTurnMany, { count: String(asking.length) })}
          <button type="button" class="ghost small way asks" data-testid="sidebar-mochis-asks" data-count={asking.length} onpointerenter={event => peek(event, 'asks')} onpointerleave={leave} aria-label={asksLabel} aria-haspopup="menu"
            onclick={(event) => showList(event.currentTarget, asking, 'asks')}><span class="dot" aria-hidden="true"></span><span class="ui-label word" aria-hidden="true">{labels.toDo}</span><span class="ui-label number" aria-hidden="true">{count(asking.length)}</span></button>
        {/if}
        {#if toRead.length > 0}
          {@const readLabel = toRead.length === 1 ? labels.toReadOne : fill(labels.toReadMany, { count: String(toRead.length) })}
          <button type="button" class="ghost small way unread" data-testid="sidebar-mochis-unread" data-count={toRead.length} onpointerenter={event => peek(event, 'unread')} onpointerleave={leave} aria-label={readLabel} aria-haspopup="menu"
            onclick={(event) => showList(event.currentTarget, toRead, 'unread')}><span class="ring" aria-hidden="true"></span><span class="ui-label word" aria-hidden="true">{labels.toRead}</span><span class="ui-label number" aria-hidden="true">{count(toRead.length)}</span></button>
        {/if}
        </div>{/if}
        {#if store.owner}{@render add()}{/if}
      </div>
      <div id={uid} class="disclosure-fold" class:open inert={!open}><div class="cards">
        <ul class="list" use:reorder.track>
          <!-- One keyed list, so a card pinned or unpinned moves with its focus instead of being drawn again. -->
          {#each drawnCards as entry, at (entry.key)}
            {#if at > 0 && at === order.pinned.length}<li class="zone-break" role="separator" aria-hidden="true" data-testid="sidebar-mochis-pinned-end"></li>{/if}
            {@render card(entry)}
          {/each}
        </ul>
        {#if order.folded.length}
          <FoldMore count={order.folded.length} open={restingOpen} label={restingLabel(order.folded.length)} testid="sidebar-mochis-resting" ontoggle={() => { restingOpen = !restingOpen; }} />
        {/if}
      </div></div>
    </section>
  {/if}
</div>

{#if preview}
  <div class="mochi-preview tooltip-surface" role="group" data-testid="mochi-preview"
    aria-label={preview.kind === 'asks' ? labels.toDo : labels.toRead}
    use:floating={{ anchor: () => preview?.anchor ?? null, sheet: false, dismiss: hidePreview }}
    onpointerenter={() => clearTimeout(delay)} onpointerleave={leave}>
    {#each previewRows as entry (entry.key)}
      <button type="button" class="ghost" onclick={() => { hidePreview(); openEntry(entry); }}>
        <strong>{nameOf(entry)}{#if several} · {machineName(machineOf(entry))}{/if}</strong>
        <span>{preview.kind === 'asks' ? lineOf(entry).text : unreadWords(entry, unreadOf(entry))}</span>
      </button>
    {/each}
  </div>
{/if}

<style>
  .mochi-preview { width: min(300px, 100vw - 24px); padding: var(--space-1); max-height: 48vh; overflow-y: auto; }
  .mochi-preview button { display: grid; width: 100%; justify-content: stretch; height: auto; gap: 2px; padding: var(--space-2); text-align: left; }
  .mochi-preview span { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .sidebar-mochis { display: flex; flex-direction: column; gap: 2px; padding: 4px 0 0; }
  /* Above the project cards, set apart from them as the working projects are (ProjectCardsSection.svelte). */
  .category { --separator-gap: 10px; margin-bottom: var(--separator-gap); border-bottom: 1px solid var(--color-border); }
  /* The heading, its two ways in, the add button; a list too narrow for all three puts the ways on a line of their
     own under the heading, so the heading is never cut for them. */
  .category-head { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; align-items: center; column-gap: 2px; padding-right: 4px; }
  .category-head :global(.fold-header) { grid-column: 1; grid-row: 1; width: auto; min-width: 0; }
  .category-head .add { grid-column: 3; grid-row: 1; }
  .ways { grid-column: 2; grid-row: 1; display: flex; align-items: center; gap: 2px; min-width: 0; }
  @container sidebar (max-width: 379.98px) { .ways { grid-column: 1 / -1; grid-row: 2; padding: 0 0 4px 22px; } }
  .glyph { display: inline-flex; flex: none; color: var(--color-muted-foreground); }
  .add { flex: none; color: var(--color-subtle); }
  .add:hover, .add[aria-expanded='true'] { color: var(--color-foreground); }
  /* The header's two ways in, folded or open: To do as a project card's count (ProjectThreadCounters.svelte), the
     rows' amber dot, the word in the header's grey, the number in amber; To read with the unread mark's ink. */
  .way { display: inline-flex; flex: none; align-items: center; gap: 4px; height: 24px; padding: 0 6px; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .way:hover { color: var(--color-foreground); }
  .way .dot { width: 8px; height: 8px; flex: none; border-radius: var(--radius-full); background: var(--color-live); }
  .way .ring { width: 8px; height: 8px; flex: none; border-radius: var(--radius-full); background: var(--color-foreground); }
  .way .number { font-weight: var(--weight-title); font-variant-numeric: tabular-nums; color: var(--color-foreground); }
  .asks .number { color: var(--color-live); }
  /* The pinned zone's end: a hairline before the cards sorted by what they do. */
  .zone-break { height: 1px; margin: 2px 8px 8px; background: var(--color-border); list-style: none; }
  /* Clipped for the fold without being a scroll box. */
  .cards { padding-top: 2px; overflow: clip; }
  .list { margin: 0; padding: 0; list-style: none; }
  .cards > :global(:last-child) { margin-bottom: var(--separator-gap); }
  /* Empty, the category is one row of the fold headers' height and ink, its icon where their caret sits. */
  .category.empty { padding: 0; margin-bottom: 6px; }
  .empty-row { width: auto; min-width: 0; height: auto; min-height: var(--row); justify-content: flex-start; gap: var(--fold-gap); padding: 8px var(--fold-inset); color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .empty-row:hover { color: var(--color-foreground); }
  .empty-row .label { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .category.empty .category-head > .empty-row { grid-column: 1; grid-row: 1; justify-self: stretch; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .empty-row { min-height: var(--touch-target); } }
  .reordering { cursor: grabbing; }
</style>
