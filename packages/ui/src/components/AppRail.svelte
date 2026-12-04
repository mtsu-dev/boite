<script lang="ts">
  import PrivateText from './PrivateText.svelte';
  import { desktopShell } from '../lib/shell-platform';
  import { MediaQuery } from 'svelte/reactivity';
  import { Inbox, MessageSquare, Plus, Settings, UsersRound } from '@lucide/svelte';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { count } from '../lib/format';
  import { machineName, workspace, type Machine } from '../lib/workspace.svelte';
  import { experimentOn } from '../lib/experiments.svelte';
  import { featureOn } from '../lib/features.svelte';
  import { agentDirectory, followAgentDirectories } from '../lib/agent-directory.svelte';
  import { AgentsView, agentRows, resetBuiltin, waitingOn, type AgentRowData } from '../lib/agents.svelte';
  import { agentMenuItems, pickAgentAction } from '../lib/agent-menu';
  import { moveBot, moveItems } from '../lib/agent-move-flow';
  import type { AgentProfile } from '@boite/contracts';
  import type { AgentPane } from '../lib/store/layout.svelte';
  import { watchTeams, type TeamRow } from '../lib/teams.svelte';
  import { contactsShown } from '../lib/contacts-rail.svelte';
  import { contactsShownAnywhere } from '../lib/contacts-anywhere';
  import { contactsParts } from '../lib/contacts-entry';
  import { machineFilter } from '../lib/machine-filter.svelte';
  import { projectView } from '../lib/project-view.svelte';
  import { botEngine, newBot, newTeam, showTeam } from '../lib/agents-view.svelte';
  import { teamsParts } from '../lib/teams-entry';
  import { separator, type MenuItem } from '../lib/menu';
  import { contextMenu } from '../lib/context-menu.svelte';
  import { longPress } from '../lib/long-press';
  import { dragWindow } from '../lib/window-drag';
  import { isMac } from '../lib/keybindings';
  import { railBotState, threadsNeedingYou, type RailBotState } from '../lib/app-rail';
  import { feedThread, inbox } from '../lib/inbox.svelte';
  import { activityFeed, readableThreads } from '../lib/activity-feed';
  import AgentAvatar from './agents/AgentAvatar.svelte';
  import { avatarLit } from '../lib/avatar-lit';
  import MachineStatus, { type MachineLine } from './MachineStatus.svelte';
  import { whipEntry } from '../lib/whip-entry.svelte';
  import FailMark from './FailMark.svelte';
  import Deferred from './Deferred.svelte';
  import LimitsButton from './LimitsButton.svelte';
  import { parts } from '../lib/deferred-parts';
  import { QuotaReorder } from '../lib/quota-reorder.svelte';
  import { railOrder } from '../lib/rail-order.svelte';
  import { subagentsAtWork, threadsAtWork, workCountLabel } from '../lib/work-counts';

  /**
   * The column down the window's left edge, on a desktop, the same in every
   * view: where to be (the threads, Activity with what asks, Contacts), then one picture
   * per team and per bot of every machine, in the order the user dragged them, then the machines when there is
   * more than one, and Settings. The open place is the filled tile; a bot's
   * picture says how it stands: asleep, at work, or with an answer not read. The limits are the ring above
   * Settings (LimitsButton.svelte). It stands on the window's chrome from top to bottom;
   * a phone keeps its own navigation and never draws it.
   */
  let { store }: { store: Store } = $props();
  /** Below 720 pixels the rail is not drawn: the thread list's drawer holds the update button (RailFrame.svelte), one card for the window. */
  const narrow = new MediaQuery('(max-width: 720px)');

  const machines = $derived(workspace.machinesOr(store));
  const stores = $derived(machines.map(machine => machine.store));
  /** A bot's name card says its machine once there are two. */
  const several = $derived(machines.length > 1);
  const botsOn = $derived(experimentOn('resident-agents'));
  const teamsOn = $derived(botsOn && experimentOn('teams'));
  const contactsOn = $derived(contactsShown(store));
  /** A request waits on the machine that holds the contact, which may not be the one in view. */
  const contactsAnywhere = $derived(contactsShownAnywhere(store));

  // Every machine's bots stay read while the rail is drawn, so their pictures say how each one stands.
  followAgentDirectories(() => stores, () => botsOn);
  const watchedTeams = watchTeams(() => teamsOn ? machines : []);

  /** Pinned bots first, then in the order they were made: a picture keeps its place as its bot talks. */
  const bots = $derived(botsOn ? machines
    .flatMap(machine => agentRows(agentDirectory(machine.store).snapshot).map(row => ({ machine, row })))
    .sort((a, b) => Number(b.row.profile.pinned === true) - Number(a.row.profile.pinned === true) || a.row.profile.createdAt - b.row.profile.createdAt) : []);
  const teams = $derived(teamsOn ? watchedTeams() : []);
  /**
   * Bots and teams in one list the user orders by dragging a picture up or down (or the arrow keys, Home and End on a focused
   * one): a press that does not move 6 px stays a click. Untouched, the teams lead, then the bots as sorted above.
   */
  const reorder = new QuotaReorder({
    order: () => railOrder.current,
    onreorder: () => async (order: string[]) => { railOrder.save(order); return true; },
    item: '.bots > .slot', attribute: 'railId', grip: '.bot', scroller: (root) => root
  });
  type RailEntry = { key: string } & ({ kind: 'team'; team: TeamRow } | { kind: 'bot'; bot: Bot });
  const entries = $derived(reorder.sort<RailEntry>([
    ...teams.map(team => ({ key: `${team.machine.id}:team:${team.team.id}`, kind: 'team' as const, team })),
    ...bots.map(bot => ({ key: `${bot.machine.id}:bot:${bot.row.profile.id}`, kind: 'bot' as const, bot }))
  ], entry => entry.key));
  /** What Activity holds for the user: the threads waiting on them and what contacts ask. */
  const waiting = $derived(threadsNeedingYou(stores) + inbox.contacts);
  const waitingLabel = $derived(waiting === 1 ? strings.app.rail.waitingOne : fill(strings.app.rail.waitingMany, { count: String(waiting) }));
  /** The conversations at work on every machine, as the projects' Working counts read them: the Threads button's count. */
  const working = $derived(threadsAtWork(stores));
  /** Their subagents at work, the lighter number under it. */
  const helpers = $derived(subagentsAtWork(stores));
  const busyLabel = $derived(workCountLabel(working, helpers));
  const tally = (value: number) => value > 99 ? '99+' : count(value);
  const unreadLabel = (value: number) => value === 1 ? strings.app.rail.unreadOne : fill(strings.app.rail.unreadMany, { count: String(value) });
  /**
   * The working arc follows the picture's outline, a disc or the open bot's squircle (AgentAvatar.svelte: a third of
   * the side): a 2.5 px ring 1.25 px outside it, whose outer corner is the outline's plus 3.75 px. On the disc that
   * corner is half the ring's side, so the ring is a circle.
   */
  const AVATAR = 44;
  const ORBIT_REACH = 3.75;
  const orbitRadius = (squircle: boolean) => (squircle ? Math.round(AVATAR * 0.32) : AVATAR / 2) + ORBIT_REACH;

  /** The bot whose conversation the Bots page shows, on the window's machine. */
  const openBot = $derived.by(() => {
    const thread = store.openThread;
    if (store.page !== 'agents' || !thread) return null;
    const directory = agentDirectory(store);
    return directory.agentOfThread(thread.id)?.id ?? directory.ownerOf(thread)?.id ?? null;
  });
  const openTeam = $derived(store.page === 'agents' ? store.openThread?.teamId ?? null : null);
  const onList = $derived(store.page === 'chat' || store.page === 'home');
  // The Contacts page is a place of its own, not the threads: neither of these is open there.
  const onThreads = $derived(store.page === 'chat' && !inbox.open);
  const onActivity = $derived(store.page === 'chat' && inbox.open);
  const onContacts = $derived(store.page === 'home');
  /** macOS draws its traffic lights over the window's top left corner: only there does the card leave them the band. */
  const lights = desktopShell() && isMac();

  type Bot = { machine: Machine; row: AgentRowData };
  function stateOf({ machine, row }: Bot): RailBotState {
    const threadId = row.status?.threadId;
    const thread = threadId ? machine.store.threads.find(entry => entry.id === threadId) ?? null : null;
    const state = railBotState(row.profile, row.status, thread, waitingOn(machine.store, threadId) !== null);
    // A queued turn is work on its way: the picture draws it as work.
    return state === 'queued' ? 'working' : state;
  }
  /**
   * What the picture draws. A bot with nothing to do sleeps, and its face says so (eyes shut, a "z" rising beside
   * it); at work it is awake, in its colours, an arc turning around it; an answer not read wakes it and rings it.
   * The open bot is awake: it is the one being talked to.
   */
  type Look = 'asleep' | 'working' | 'answered' | 'awake';
  function lookOf(state: RailBotState, unread: boolean, selected: boolean): Look {
    if (state === 'working') return 'working';
    if (state === 'waiting' || state === 'failed' || selected) return 'awake';
    return unread ? 'answered' : 'asleep';
  }
  const moodOfState = (state: RailBotState, look: Look) => look === 'asleep' ? 'asleep' as const : state === 'working' ? 'working' as const : state === 'waiting' ? 'waiting' as const : state === 'failed' ? 'error' as const : 'idle' as const;
  function labelOf(name: string, state: RailBotState): string {
    if (state === 'waiting') return fill(strings.app.rail.botWaiting, { name });
    if (state === 'failed') return fill(strings.app.rail.botFailed, { name });
    if (state === 'working') return fill(strings.app.rail.botWorking, { name });
    if (state === 'paused') return fill(strings.app.rail.botPaused, { name });
    return name;
  }
  /** What the hover name adds after a bot's name: what its badge means, in words, then its machine when there are several. */
  function noteOf(state: RailBotState, unread: number, machine: string | null): string | null {
    const words = state === 'waiting' || state === 'failed' || state === 'working' || state === 'paused' ? strings.app.rail.state[state] : unread ? unreadLabel(unread) : null;
    return [words, machine].filter(Boolean).join(' · ') || null;
  }
  /** The members as pictures: the bot's own when its machine's bots are read, else the robot its id picks. */
  function pictures({ machine, team }: TeamRow) {
    const profiles = agentDirectory(machine.store).snapshot?.profiles ?? [];
    return team.members.map(member => profiles.find(profile => profile.id === member.botId) ?? { id: member.botId, name: member.name, avatar: '' });
  }

  /** The thread list, or the Bots page or its Contacts side left for it. */
  function showThreads() {
    inbox.open = false;
    if (store.page !== 'chat') store.showChat();
    store.sidebarCollapsed = false;
  }
  /**
   * A middle click on Activity takes its finished rows off on every machine without opening it, each machine's on its
   * own core; failures, stops, questions and permissions stay. The feed is read at the click, not kept by the rail.
   */
  function holdMiddle(event: MouseEvent) {
    // The middle button scrolls by default; here it clears instead, once released on the button.
    if (event.button === 1) event.preventDefault();
  }
  function clearFinished(event: MouseEvent) {
    if (event.button !== 1) return;
    const rows = activityFeed(machines.flatMap(machine => machine.store.threads.filter(feedThread).map(thread => ({ machine, thread, project: undefined }))));
    for (const [machine, requests] of readableThreads(rows, ['done'])) void machine.store.markRead(requests);
  }
  /** Activity takes the main card, as the phone's tab takes the screen: the open thread steps back to a draft, its panels with it. */
  function showActivity() {
    inbox.open = true;
    // The Contacts page holds the main card: Activity takes it back.
    if (store.page === 'home') store.showChat();
    if (!onList || store.openThread) store.startDraft(undefined, { refresh: false });
    store.sidebarCollapsed = false;
  }
  /** A team's chat, in place of any form the Mochis page shows; with `edit` its edit dialog over it. */
  function openTeamChat({ machine, team }: TeamRow, edit = false) {
    workspace.showAgents(machine.store);
    showTeam(machine.store, team, edit);
  }
  /**
   * A team's picture has the menu of its chat's head (`teamMenuItems`) on a right click, after Open, answered through
   * its own machine; a refusal shows in this window. Edit opens its chat with the team's dialog over it. The menu's
   * module comes with the Teams' screens (`lib/teams-entry.ts`), fetched once a team shows; a right click that comes
   * before it waits for it, unless a newer click, key or menu takes over meanwhile.
   */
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
  type TeamMenuModule = typeof import('../lib/team-menu');
  let teamMenuModule: TeamMenuModule | null = null;
  /** The last team menu asked for: an older one still loading gives way. */
  let teamMenuAsk = 0;
  $effect(() => {
    if (teams.length && !teamMenuModule && teamsParts) void teamsParts.teamMenu().then(module => { teamMenuModule = module; }).catch(() => {});
  });
  function teamMenuItemsOf(module: TeamMenuModule, row: TeamRow): MenuItem[] {
    return [{ id: 'open', label: strings.common.open, glyph: MessageSquare }, separator('sep-open'), ...module.teamMenuItems(row.machine.store, row.team)];
  }
  function pickTeam(module: TeamMenuModule, row: TeamRow, action: string) {
    if (action === 'open') openTeamChat(row);
    else if (action === 'edit') openTeamChat(row, true);
    else void module.pickTeamAction(row.machine.store, row.team, action, store);
  }
  /** Add, expanded while the menu it opened is up: what keeps it shown once the pointer leaves the rail. */
  let addButton = $state<HTMLButtonElement>();
  /** What the Bots page's head offers, from anywhere: the page owns the forms (agents-view.svelte.ts). */
  function addMenu(anchor: HTMLElement) {
    const rect = anchor.getBoundingClientRect();
    contextMenu.show({ x: rect.right + 8, y: rect.top }, [
      { id: 'bot', label: strings.agents.newAgent },
      ...(teamsOn && store.owner ? [{ id: 'team', label: strings.teamChat.newTeam }] : []),
      ...(store.owner ? [separator('sep-engine'), { id: 'engine', label: strings.agents.engineSettings }] : [])
    ], id => { if (id === 'bot') newBot(store); else if (id === 'team') newTeam(store); else botEngine(store); }, anchor);
  }
  /**
   * A bot's picture has its row's menu (`agentMenuItems`), answered through its own machine since
   * ids can collide between machines. The rail has no name field: Rename opens its settings, as the column's head does.
   */
  function botMenu(event: MouseEvent, { machine, row }: Bot) {
    if (reorder.dragging !== null) { event.preventDefault(); return; }
    const agent = row.profile;
    const items = agentMenuItems(machine.store, agent, { open: machine.store === store && openBot === agent.id, leaving: !!row.status?.leaving });
    contextMenu.open(event, items, action => void pickBot(machine, agent, action));
  }

  function botKeys(event: KeyboardEvent, id: string) {
    if (event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) {
      event.preventDefault();
      event.currentTarget?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
      return;
    }
    reorder.keyboard(event, id);
  }
  /**
   * `agent` is the profile the menu was drawn from: Pin and Pause do what their label said, and each save reads the
   * revision of a snapshot fetched after the pick, since the Bots page's view may never have loaded or kept its last
   * visit's.
   */
  async function pickBot(machine: Machine, agent: AgentProfile, action: string) {
    const show = (pane?: AgentPane) => workspace.showAgents(machine.store, agent.id, pane);
    if (action === 'open') return show();
    if (action === 'edit' || action === 'rename') return show('settings');
    const owner = AgentsView.of(machine.store);
    // The machines' picker opens where the menu stood at once; the snapshot is read once a destination is picked.
    if (action === 'move') {
      // The move's confirmation lists the projects it detaches: the fresh profile's, not the menu's.
      contextMenu.follow(moveItems(machine.store, agent.id), target => void current(owner, agent.id).then(fresh => fresh && moveBot(owner, fresh, target, store)));
      return;
    }
    if (!await current(owner, agent.id)) return;
    if (action === 'reset') {
      // A refusal lands in the Bots view's banner, which may not be on screen: the window's toast says it.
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
  function pickMachine(id: string | null) {
    const entries = machines.flatMap(machine => machine.store.projects.map(project => ({ machine, project })));
    const selected = projectView.selected(entries);
    if (id && selected && selected.machine.id !== id) projectView.pick('all');
    machineFilter.set(id);
  }

  /**
   * The bots scroll when there are more than the rail holds, and a scroller clips what passes its edge: their name
   * cards stand fixed in the window instead, placed against their slot when the pointer, the keyboard or a scroll
   * brings one up.
   */
  function placeName(slot: Element | null) {
    const name = slot?.querySelector<HTMLElement>(':scope > .rail-name');
    if (!slot || !name) return;
    const box = slot.getBoundingClientRect();
    name.style.setProperty('--name-x', `${box.right + 4}px`);
    name.style.setProperty('--name-y', `${box.top + box.height / 2}px`);
  }
  const slotOf = (event: Event) => (event.target as Element | null)?.closest('.bots > .slot') ?? null;
  function placeShownNames(event: Event) {
    for (const slot of (event.currentTarget as HTMLElement).querySelectorAll(':scope > .slot:hover, :scope > .slot:focus-within')) placeName(slot);
  }

  /** Settings' shortcut, from the keybindings table: its name card shows it and the button's description reads it. */
  const settingsKey = $derived(store.keyLabel('settings'));

  let ContactRequestNotice = $state<typeof import('./home/ContactRequestNotice.svelte').default>();
  $effect(() => {
    if (!contactsParts || !contactsAnywhere || ContactRequestNotice) return;
    void contactsParts.ContactRequestNotice().then(module => { ContactRequestNotice = module.default; }).catch(() => {});
  });
</script>

<!-- Its name beside a rail button under the pointer or the keyboard, and its key when it has one: the button's
     own accessible name already says it, so the label is drawn for the eye alone. -->
{#snippet railName(label: string, key: string | null = null, note: string | null = null, keyId: string | undefined = undefined)}
  <span class="rail-name tooltip-surface" aria-hidden="true"><span class="ui-label">{label}</span>{#if note}<span class="ui-label note">{note}</span>{/if}{#if key}<span class="kbd" id={keyId}>{key}</span>{/if}</span>
{/snippet}
{#snippet statusName(label: string, note: string | null)}{@render railName(label, null, note)}{/snippet}
<!-- The limits' card: the sentence, then a line each for the wait and the use outside Douane; an address in them blurred. -->
{#snippet limitsName(label: string, lines: string[])}
  <span class="rail-name tooltip-surface stack-name" aria-hidden="true" data-testid="limits-card"><span class="ui-label"><PrivateText text={label} /></span>{#each lines as line, index (index)}<span class="ui-label note"><PrivateText text={line} /></span>{/each}</span>
{/snippet}
<!-- The machines' card: its name and what a click does ("Machines · click to filter"), the trouble if any, then each
     machine on a line of its own with the state dot the filter's menu shows. -->
{#snippet machinesName(label: string, hint: string | null, note: string | null, lines: MachineLine[])}
  <span class="rail-name tooltip-surface machines-name" aria-hidden="true" data-testid="machine-status-card">
    <span class="title"><span class="ui-label">{label}</span>{#if hint}<span class="ui-label note">· {hint}</span>{/if}</span>{#if note}<span class="ui-label note">{note}</span>{/if}
    {#each lines as line (line.id)}<span class="machine-line" data-tone={line.tone}><span class="state-dot" aria-hidden="true"></span><span class="ui-label">{line.name}</span><span class="ui-label note">{line.state}</span></span>{/each}
  </span>
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<nav class="app-rail" class:lights aria-label={strings.app.rail.label} data-testid="app-rail" onmousedown={dragWindow}>
  <!-- The rail's card, under its buttons: rounded and edged like the chat card (app.css `.framed`). It reaches the
       window's top as the list column's head does, so no empty band stands over it; on macOS its top is the chat
       card's, leaving the band to the traffic lights. Its empty parts still drag the window. -->
  <span class="rail-card framed" aria-hidden="true"></span>
  <div class="slot" class:selected={onThreads}>
    <button type="button" class="rail-button" class:on={onThreads} aria-current={onThreads ? 'page' : undefined}
      aria-label={busyLabel ? `${strings.sidebar.threads}, ${busyLabel}` : strings.sidebar.threads}
      data-testid="view-threads" onclick={showThreads}>
      <MessageSquare size={19} strokeWidth={1.75} />
      {#if working || helpers}<span class="count work" class:pair={working && helpers} class:wide={working > 9 || helpers > 9}
        >{#if working}<span data-testid="rail-threads-working">{tally(working)}</span>{/if}{#if helpers}<span class="helpers" data-testid="rail-threads-subagents">{tally(helpers)}</span>{/if}</span
      >{/if}
    </button>
    {@render railName(strings.sidebar.threads, null, busyLabel)}
  </div>
  <div class="slot" class:selected={onActivity}>
    <button type="button" class="rail-button" class:on={onActivity} aria-current={onActivity ? 'page' : undefined}
      aria-label={waiting ? `${strings.mobile.activity}, ${waitingLabel}` : strings.mobile.activity}
      data-testid="nav-activity" onclick={showActivity} onmousedown={holdMiddle} onauxclick={clearFinished}>
      <Inbox size={19} strokeWidth={1.75} />
      {#if waiting}<span class="count" data-testid="rail-activity-waiting">{tally(waiting)}</span>{/if}
    </button>
    {@render railName(strings.mobile.activity, null, [waiting ? waitingLabel : null, strings.app.rail.middleClickFinished].filter(Boolean).join(' · '))}
  </div>
  <!-- Contacts, a place beside the threads and Activity, never a side of the Bots column. -->
  {#if contactsOn}
    <div class="slot" class:selected={onContacts}>
      <button type="button" class="rail-button" class:on={onContacts} aria-current={onContacts ? 'page' : undefined} aria-label={strings.contacts.heading}
        data-testid="rail-contacts" data-preload-view="home" onclick={() => store.showHome()}><UsersRound size={19} strokeWidth={1.75} /></button>
      {@render railName(strings.contacts.heading)}
    </div>
  {/if}
  <!-- What contacts ask arrives as a toast; Activity lists it, the Bots list's Contacts side holds the rest. -->
  {#if contactsAnywhere && ContactRequestNotice}<ContactRequestNotice {store} />{/if}

  {#if botsOn}
    <span class="separator" aria-hidden="true"></span>
    <div class="bots" class:scroll-edges={entries.length > 0} class:reordering={reorder.dragging !== null} role="list" aria-label={strings.app.rail.bots} use:reorder.track onpointerover={(event) => placeName(slotOf(event))} onfocusin={(event) => placeName(slotOf(event))} onscroll={placeShownNames}>
      {#each entries as entry (entry.key)}
        {#if entry.kind === 'bot'}
          {@const bot = entry.bot}
          {@const state = stateOf(bot)}
          {@const selected = bot.machine.store === store && openBot === bot.row.profile.id}
          {@const unreadCount = bot.row.status?.unread ?? 0}
          {@const unread = unreadCount > 0}
          {@const look = lookOf(state, unread, selected)}
          <div class="slot" class:selected class:dragging={reorder.dragging === entry.key} role="listitem" data-rail-id={entry.key}>
            <button type="button" class="bot" class:dim={state === 'paused'} aria-label={unread && !selected ? `${labelOf(bot.row.profile.name, state)}, ${unreadLabel(unreadCount)}` : labelOf(bot.row.profile.name, state)}
              aria-current={selected ? 'page' : undefined} aria-keyshortcuts="ArrowUp ArrowDown Home End Shift+F10 ContextMenu" aria-haspopup="menu"
              data-testid="rail-bot" data-agent-id={bot.row.profile.id} data-machine-id={bot.machine.id} data-preload-view="agents" data-preload-thread={bot.row.status?.threadId ?? undefined} data-state={state} data-look={look}
              use:longPress onpointerdown={(event) => reorder.start(event, entry.key)} onkeydown={(event) => botKeys(event, entry.key)}
              onclick={() => workspace.showAgents(bot.machine.store, bot.row.profile.id)} oncontextmenu={(event) => botMenu(event, bot)}>
              <AgentAvatar kind="profile" id={bot.row.profile.id} name={bot.row.profile.name} avatar={bot.row.profile.avatar} size={44} squircle={selected} mood={moodOfState(state, look)}
                lit={look === 'working' || avatarLit({ open: selected, attention: state === 'waiting', failed: state === 'failed', unread })} />
              <!-- At work: an arc of the accent runs around the whole picture, its disc or its squircle. Asleep: a "z" rises beside it. -->
              {#if look === 'working'}<span class="orbit" style:--orbit-radius="{orbitRadius(selected)}px" aria-hidden="true" data-testid="rail-bot-orbit"></span>
              {:else if look === 'asleep'}<span class="sleep" aria-hidden="true"><svg viewBox="0 0 16 16"><path class="z big" d="M2.5 8.5h5l-5 5.5h5" /><path class="z" d="M10 2.5h3.5L10 6.5h3.5" /></svg></span>{/if}
              <!-- One overlay, in one slot: the user's turn first, then a failure, work, then how many replies wait unread. -->
              {#if state === 'waiting'}<span class="badge" aria-hidden="true"><span class="needs"></span></span>
              {:else if state === 'failed'}<span class="badge" aria-hidden="true"><FailMark /></span>
              {:else if look === 'answered'}<span class="unread" data-testid="rail-bot-unread" data-count={unreadCount} aria-hidden="true">{tally(unreadCount)}</span>{/if}
            </button>
            {@render railName(bot.row.profile.name, null, noteOf(state, selected ? 0 : unreadCount, several ? machineName(bot.machine) : null))}
          </div>
        {:else}
          {@const row = entry.team}
          {@const selected = row.machine.store === store && openTeam === row.team.id}
          {@const news = !!row.chat?.unread && !selected}
          <div class="slot" class:selected class:dragging={reorder.dragging === entry.key} role="listitem" data-rail-id={entry.key}>
            <button type="button" class="bot team" aria-label={news ? `${row.team.name}, ${strings.app.rail.unread}` : row.team.name} aria-current={selected ? 'page' : undefined}
              aria-keyshortcuts="ArrowUp ArrowDown Home End" data-testid="rail-team" data-team-id={row.team.id} data-machine-id={row.machine.id} data-preload-view="team" data-preload-thread={row.team.threadId}
              onpointerdown={(event) => reorder.start(event, entry.key)} onkeydown={(event) => reorder.keyboard(event, entry.key)}
              onclick={() => openTeamChat(row)} oncontextmenu={(event) => teamMenu(event, row)}>
              <AgentAvatar kind="team" id={row.team.id} name={row.team.name} members={pictures(row)} size={44} squircle lit={avatarLit({ open: selected, unread: news })} />
              {#if news}<span class="badge" aria-hidden="true"><span class="news"></span></span>{/if}
            </button>
            {@render railName(row.team.name)}
          </div>
        {/if}
      {/each}
    </div>
    <div class="slot" class:tucked={entries.length > 0}>
      <button type="button" class="rail-button add" class:tucked={entries.length > 0} aria-label={strings.app.rail.add} aria-haspopup="menu"
        aria-expanded={contextMenu.current !== null && contextMenu.anchor === addButton} bind:this={addButton}
        data-testid="rail-add" onclick={(event) => addMenu(event.currentTarget)}><Plus size={19} strokeWidth={1.75} /></button>
      {@render railName(strings.app.rail.add)}
    </div>
  {/if}

  <span class="grow"></span>

  <!-- The machines, once there are two or one is in trouble, then the limits' ring, then Settings. -->
  <div class="foot">
    <!-- Lit like the buttons above while it filters the list or its menu is open. -->
    <div class="slot status" class:selected={machineFilter.shown(machines) !== null}>
      <MachineStatus {store} filter={machineFilter.shown(machines)} onfilter={pickMachine} card={machinesName} />
    </div>
    <!-- Each with the same name card as every rail button; a slot with no button (nothing to update) takes no room. -->
    {#if !narrow.current}<div class="slot extra"><Deferred part={parts.UpdatesNotice} quiet>{#snippet children(UpdatesNotice)}<UpdatesNotice name={statusName} />{/snippet}</Deferred></div>{/if}
    {#if !narrow.current}<div class="slot extra"><Deferred part={parts.AnnouncementsButton} quiet>{#snippet children(AnnouncementsButton)}<AnnouncementsButton {store} name={statusName} />{/snippet}</Deferred></div>{/if}
    {#if featureOn('whip') && whipEntry.feature}{@const WhipButton = whipEntry.feature.WhipButton}<div class="slot extra"><WhipButton name={statusName} /></div>{/if}
    <div class="slot extra limits-slot"><LimitsButton {store} name={limitsName} /></div>
    <div class="slot" class:selected={store.page === 'settings'}>
      <button type="button" class="ghost icon" class:on={store.page === 'settings'} aria-current={store.page === 'settings' ? 'page' : undefined}
        aria-label={strings.sidebar.settings} aria-describedby={settingsKey ? 'rail-settings-key' : undefined}
        data-testid="nav-settings" data-preload-view="settings" onclick={() => store.showSettings()}><Settings size={19} strokeWidth={1.75} /></button>
      {@render railName(strings.sidebar.settings, settingsKey, null, 'rail-settings-key')}
    </div>
  </div>
</nav>

<style>
  .app-rail {
    position: absolute;
    inset: 0 auto 0 0;
    z-index: 2;
    width: var(--app-rail);
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: calc(var(--rail-top) + 10px) 0 calc(var(--frame-gap) + 12px);
    user-select: none;
    -webkit-user-select: none;
    /* The card's own ground: the badges and counts are cut out of it. */
    --rail-ground: var(--color-background);
    /* The card's top: the window's own, inset by the frame gap as on its other sides. */
    --rail-top: var(--frame-gap);
  }
  .app-rail.lights { --rail-top: var(--titlebar); }
  /* A card of the frame like the chat's, inset by the frame gap on every side but macOS's top (--rail-top).
     Behind every button (z-index -1 in the rail's own stacking context). */
  .rail-card { position: absolute; inset: var(--rail-top) var(--frame-gap) var(--frame-gap); z-index: -1; pointer-events: none; }
  .grow { flex: 1; min-height: 8px; }

  /* One place per button. */
  .slot { position: relative; display: grid; place-items: center; width: 100%; }

  .rail-button, .bot {
    position: relative;
    width: var(--rail-button);
    height: var(--rail-button);
    padding: 0;
    display: grid;
    place-items: center;
    border: none;
    border-radius: var(--radius-rail);
    color: var(--color-muted-foreground);
    box-shadow: none;
  }
  /* Where you are is the one filled tile: the others stand bare on the card, and the pointer lights one a step
     under the open place's fill, so hover never reads as a second selection. */
  .rail-button { background: transparent; }
  .rail-button:hover:not(:disabled) { background: var(--color-surface-2); color: var(--color-foreground); }
  .rail-button.on, .rail-button.on:hover:not(:disabled) { background: var(--color-surface-3); color: var(--color-foreground); box-shadow: inset 0 0 0 1px var(--color-edge); }
  .rail-button.add { background: transparent; box-shadow: inset 0 0 0 1px var(--color-edge); border-radius: var(--radius-full); }
  .rail-button.add:hover:not(:disabled) { background: var(--color-hover); }
  /* Under a mouse, Add waits out of sight until the pointer comes to the rail and fades in and out on the edge
     scrollbars' thumbs' duration and curve; its open menu and the keyboard in the rail keep it shown. Hidden, it keeps
     its name for a screen reader and leaves its room to the mochis: its slot's margin takes back its height and the
     rail's gap under it, so a rail too short for them is not cut above an empty place. Shown, it takes its room
     again on the same duration and curve. Where the rail has room nothing moves, Add fades where it stands. While
     the pointer or the keyboard is on the mochis it stays hidden: taking its room there would pull the list's end,
     and the mochi under the pointer, behind it. A touch screen, high contrast and a rail with no mochi yet always
     show it, under the edge scrollbars' own gate (lib/edge-scrollbars.ts). */
  @media (hover: hover) and (pointer: fine) and (forced-colors: none) {
    .rail-button.add.tucked { opacity: 0; transition: background var(--dur-2) var(--ease-out-quint), opacity var(--dur-2) var(--ease-out-quint); }
    .app-rail:hover:not(:has(.bots:hover)) .rail-button.add.tucked, .app-rail:has(:global(:focus-visible)):not(:has(.bots :global(:focus-visible))) .rail-button.add.tucked, .rail-button.add.tucked[aria-expanded='true'] { opacity: 1; }
    .slot.tucked { margin-bottom: calc(-1 * var(--rail-button) - 8px); transition: margin-bottom var(--dur-2) var(--ease-out-quint); }
    .app-rail:hover:not(:has(.bots:hover)) .slot.tucked, .app-rail:has(:global(:focus-visible)):not(:has(.bots :global(:focus-visible))) .slot.tucked, .slot.tucked:has(.rail-button.add[aria-expanded='true']) { margin-bottom: 0; }
  }
  /* A circle, as the bots it stands under: ringed at rest, filled where you are. */

  .bot { background: none; border-radius: var(--radius-full); }
  .bot:hover:not(:disabled) { background: none; }
  /* Grey at rest, lit when open, under the pointer or with news: one rule for every bot picture (lib/avatar-lit.ts). */
  .bot.dim :global(.agent-avatar) { opacity: 0.55; }
  /* Its colours come and go slowly enough to be seen: the list rows' 150 ms reads as a switch on a 44 px picture. */
  .bot :global(.agent-avatar:not([data-ring])) { transition: filter var(--dur-tint) ease-in-out; }
  /* Asleep is drawn (eyes shut, the "z"), so the picture keeps a little of its colour, dimmed as a room at night. */
  .bot[data-look='asleep'] { --avatar-rest: var(--avatar-asleep); }
  /* An answer not read: the picture ringed in the text's own ink, cut out of the card. */
  .bot[data-look='answered'] :global(.agent-avatar) { box-shadow: 0 0 0 2px var(--rail-ground), 0 0 0 4px var(--color-foreground); }
  /* The ring stays still, cut to the picture's outline by its mask, and only a sector of accent turns inside it: a
     transform the compositor moves, and the open bot's squircle keeps its corners where a turning circle cut them.
     The ring clips what turns, so the sector's corners never reach past it into how far the list scrolls. */
  .orbit {
    position: absolute;
    inset: -3.75px;
    padding: 2.5px;
    box-sizing: border-box;
    border-radius: var(--orbit-radius);
    overflow: hidden;
    pointer-events: none;
    -webkit-mask: linear-gradient(var(--color-foreground) 0 0) content-box, linear-gradient(var(--color-foreground) 0 0);
    -webkit-mask-composite: xor;
    mask: linear-gradient(var(--color-foreground) 0 0) content-box, linear-gradient(var(--color-foreground) 0 0);
    mask-composite: exclude;
  }
  .orbit::before {
    content: '';
    position: absolute;
    inset: -25%;
    background: conic-gradient(transparent 0, var(--color-accent) 2%, var(--color-accent) 26%, transparent 28%);
    animation: spin 1.2s steps(72) infinite var(--loops);
  }
  /* The "z" on the card's ground at the picture's top right, the small one rising and fading after the large. Twelve
     steps over four seconds: three frames a second, and none while the window rests (--loops). */
  .sleep { position: absolute; right: -4px; top: -4px; width: 18px; height: 18px; display: grid; place-items: center; border-radius: 50%; background: var(--rail-ground); pointer-events: none; }
  .sleep svg { width: 14px; height: 14px; overflow: visible; }
  .sleep .z { fill: none; stroke: var(--color-muted-foreground); stroke-width: 1.6; stroke-linecap: round; stroke-linejoin: round; animation: rail-doze 4s steps(12) infinite var(--loops); }
  .sleep .z:not(.big) { animation-delay: -2s; }
  @keyframes rail-doze { 0%, 100% { opacity: 0.35; transform: translateY(1px); } 50% { opacity: 1; transform: translateY(-1px); } }
  .bot:active:not(:disabled) { transform: translateY(1px); }
  .team :global(.agent-avatar) { background: var(--color-surface-3); }

  /* The name card right of the rail, as a menu's surface: it waits a beat under the pointer, so a sweep down the
     rail does not flash every name, and shows at once for the keyboard. */
  /* The card opens against its button, over the list's edge, so it reads as the button's own: placed past the list
     column, it stood 300 px from the pointer and went unseen (2026-11-13). */
  .rail-name {
    position: absolute;
    left: calc(100% + 4px);
    top: 50%;
    z-index: 3;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 9px;
    --tooltip-radius: var(--radius-sm);
    font-weight: 500;
    white-space: nowrap;
    pointer-events: none;
    opacity: 0;
    transform: translate(-4px, -50%);
    transition: opacity var(--dur-1) var(--ease-out-quint), transform var(--dur-1) var(--ease-out-quint);
  }
  .rail-name .note { color: var(--color-muted-foreground); font-weight: 400; }
  /* A card of several lines (the limits'): each on its own line, left-aligned. */
  .rail-name.stack-name { flex-direction: column; align-items: flex-start; gap: 6px; padding: 7px 10px; }
  /* The machines' card opens against its button, the way its menu does, so it reads as the button's own: over the
     list's foot while the pointer is on the button, its foot level with the button's, so a long list of machines
     grows up, inside the window. Its name, then one 20 px line per machine: mark, name, state. */
  .rail-name.machines-name { left: calc(100% + 4px); top: auto; bottom: 0; transform: translateX(-4px); width: max-content; display: grid; grid-template-columns: 7px auto auto; grid-auto-rows: 20px; align-items: center; gap: 4px 8px; padding: 8px 12px; line-height: 20px; }
  .machines-name > :is(.title, .ui-label) { grid-column: 1 / -1; margin-bottom: 2px; }
  .machines-name > .title { display: flex; align-items: center; gap: 4px; }
  /* One grid for every machine, so the names and the states each start on one edge. */
  .machine-line { display: contents; font-weight: 400; }
  .machine-line .ui-label { font-weight: 400; }
  .machine-line .note { padding-left: 12px; }
  .state-dot { width: 7px; height: 7px; border-radius: var(--radius-full); background: var(--color-live); }
  .machine-line[data-tone='success'] .state-dot { background: var(--color-success); }
  /* Out of reach: the offline ring of its list line (MachineOffline), never a filled dot that reads as on. */
  .machine-line[data-tone='offline'] .state-dot { background: transparent; box-shadow: inset 0 0 0 1.5px var(--color-muted-foreground); }
  /* Descendants: the machines button and its card sit inside MachineStatus. An open menu keeps its card away. */
  /* The wait is a tooltip's, not motion: reduced motion cuts every transition's delay (app.css), which showed the
     name the instant the pointer entered, so this one is kept against that cut. */
  .slot:hover .rail-name { opacity: 1; transform: translate(0, -50%); transition-delay: var(--tip-delay) !important; }
  .slot:has(:global(:focus-visible)) .rail-name { opacity: 1; transform: translate(0, -50%); }
  .slot:has(:global([aria-expanded='true'])) .rail-name { opacity: 0; transition-delay: 0ms !important; }
  .slot:hover .rail-name.machines-name, .slot:has(:global(:focus-visible)) .rail-name.machines-name { transform: none; }
  .separator { flex: none; width: 28px; height: 1px; background: var(--color-edge); }
  /* 4 px of its own above and below, taken back from the rail's gaps: the scroller clips what passes its edge, and
     the first and last pictures' rings and arcs pass theirs by that much. */
  .bots { display: flex; flex: 0 1 auto; flex-direction: column; align-items: center; width: 100%; min-height: 0; padding: 4px 0; margin: -4px 0; overflow-y: auto; scrollbar-width: none; }
  .bots > .slot + .slot { margin-top: 8px; }
  /* Match the thread list's deep fade. Paint over the pictures inside the card so their fixed name cards can still escape. */
  .bots.scroll-edges {
    --scroll-edge: var(--row);
    --scroll-edge-top: 4px;
    --scroll-edge-bottom: 4px;
    --scroll-edge-stops: var(--rail-ground), color-mix(in srgb, var(--rail-ground) 92%, transparent) 14%, color-mix(in srgb, var(--rail-ground) 66%, transparent) 40%, color-mix(in srgb, var(--rail-ground) 28%, transparent) 70%, transparent;
    scroll-padding-block: var(--scroll-edge);
  }
  .app-rail .bots.scroll-edges::before, .app-rail .bots.scroll-edges::after { margin-inline: calc(var(--frame-gap) + 1px); z-index: 2; }
  /* Ramp up over the avatar clearance, so a few pixels of overflow still fade the whole edge. */
  .app-rail .bots.scroll-edges::before { animation-range: 0px var(--scroll-edge-top); }
  .app-rail .bots.scroll-edges::after { animation-range: calc(100% - var(--scroll-edge-bottom)) 100%; }
  /* A picture held to move: it dims where it will land; the name cards stay away while it moves. */
  .slot.dragging > .bot { opacity: 0.55; }
  .bots.reordering { cursor: grabbing; }
  .bots.reordering .rail-name { visibility: hidden; }
  /* Fixed against the window, so the scroller does not clip it (placeName), beside its slot as every other card. */
  .bots .rail-name { position: fixed; left: var(--name-x, var(--app-rail)); top: var(--name-y, 0px); }

  /* Activity's count in a small pill on the inbox glyph's lower right corner: a neutral raised ground with the
     digit in the amber ink (amber is a dot or a count, never a filled badge), ringed in the tile's own ground so
     it reads cut out of the glyph and held to it rather than floating beside it. */
  .rail-button { --count-ring: var(--rail-ground); }
  .count {
    position: absolute;
    left: calc(50% + 2px);
    top: calc(50% + 1px);
    min-width: 18px;
    height: 16px;
    box-sizing: border-box;
    padding: 0 5px;
    display: grid;
    place-items: center;
    border-radius: var(--radius-full);
    background: var(--segment-on);
    box-shadow: 0 0 0 2px var(--count-ring);
    color: var(--color-live);
    font-size: 11px;
    font-weight: 700;
    line-height: 1;
    font-variant-numeric: tabular-nums;
  }
  /* The threads at work: the same pill, the digit in the accent the working rows' arc wears. */
  .count.work { color: var(--color-accent); }
  /* Their subagents at work: a second number in the same pill, the accent lightened, so it reads as theirs, a step under. */
  .count .helpers { color: color-mix(in oklch, var(--color-accent) 60%, var(--color-foreground)); }
  /* Both numbers: stacked in one upright pill, the threads over their subagents, its foot where the single pill's
     stands. It sits past the tile, its ring flush with the rail's right edge (the column beside starts there), so it
     stays clear of the glyph; nothing clips it there, the rail's overflow is visible. Its ring keeps the rail's
     ground when the tile is hovered or open: it stands on the rail, not on the tile. */
  .count.pair {
    left: auto; right: calc((var(--rail-button) - var(--app-rail)) / 2 + 2px); top: auto; bottom: calc(50% - 17px);
    height: auto; padding: 3px 5px; display: flex; flex-direction: column; align-items: center; gap: 2px;
    --count-ring: var(--rail-ground);
  }
  /* Two digits or "99+" in either: a tighter pill, the text still at 11 px, the smallest a count reads at (MobileTabs.svelte). */
  .count.pair.wide { padding: 2px 3px; gap: 1px; }
  .rail-button:hover:not(:disabled) { --count-ring: var(--color-surface-2); }
  .rail-button.on, .rail-button.on:hover:not(:disabled) { --count-ring: var(--color-surface-3); }
  /* A bot's or a team's one overlay, bottom right of its picture, cut out of the card: the amber dot for its turn,
     the failure's "!", a full ink dot for an answer not read, a ring leaving it now and then so it is not missed. */
  .badge {
    position: absolute;
    right: -3px;
    bottom: -3px;
    width: 18px;
    height: 18px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: var(--rail-ground);
  }
  .needs, .news { width: 10px; height: 10px; border-radius: 50%; background: var(--color-live); }
  .news { position: relative; background: var(--color-foreground); }
  /* A mochi's replies not read: how many, in the ink of its ring, on a pill cut out of the card where the dot stood. */
  .unread {
    position: absolute;
    right: -4px;
    bottom: -4px;
    min-width: 18px;
    height: 18px;
    box-sizing: border-box;
    padding: 0 5px;
    display: grid;
    place-items: center;
    border-radius: var(--radius-full);
    background: var(--color-foreground);
    box-shadow: 0 0 0 2px var(--rail-ground);
    color: var(--color-on-foreground);
    font-size: 11px;
    font-weight: 700;
    line-height: 1;
    font-variant-numeric: tabular-nums;
  }
  /* The ring grows by a transform, and a transformed box adds to what a scroller can scroll: under the last picture
     it would move the end of the list at every beat. The mark contains its layout, so the ring is ink only. */
  .news, .unread { contain: layout; }
  .news::after, .unread::after { content: ''; position: absolute; inset: 0; border-radius: inherit; box-shadow: 0 0 0 1.5px var(--color-foreground); opacity: 0; animation: rail-ping 2.4s steps(36) infinite var(--loops); }
  @keyframes rail-ping { 0%, 55% { opacity: 0; transform: scale(1); } 60% { opacity: 0.8; transform: scale(1); } 100% { opacity: 0; transform: scale(2.2); } }
  /* The count's pill is wider than the dot: its ring leaves it by less, so it stays a ring around the number. */
  .unread::after { animation-name: rail-ping-count; }
  @keyframes rail-ping-count { 0%, 55% { opacity: 0; transform: scale(1); } 60% { opacity: 0.8; transform: scale(1); } 100% { opacity: 0; transform: scale(1.6); } }

  .foot { display: flex; flex-direction: column; align-items: center; gap: 4px; align-self: stretch; }
  .foot :global(button.icon.on) { background: var(--color-surface-3); color: var(--color-foreground); box-shadow: inset 0 0 0 1px var(--color-edge); border-radius: var(--radius-rail); }
  /* The rail's glyph size, as the buttons above draw theirs: a ghost button alone drew its glyph at 16 px. */
  .foot :global(button.icon) { --button-icon: 19px; width: var(--control-touch); height: var(--control-touch); color: var(--color-subtle); }
  .foot :global(button.icon:hover:not(:disabled)) { color: var(--color-foreground); }
  .foot :global(.machines .trigger) { width: var(--control-touch); height: var(--control-touch); }
  /* One machine says nothing: the wrapper stays, empty, for its connection state. */
  .foot :global(.machines:not(:has(.trigger))) { display: none; }
  .foot .status:not(:has(:global(.trigger))) { display: none; }
  .foot .extra:not(:has(:global(button))) { display: none; }
  .foot :global(.machines.filtered .trigger), .foot :global(.machines .trigger[aria-expanded='true']) { background: var(--color-surface-3); color: var(--color-foreground); box-shadow: inset 0 0 0 1px var(--color-edge); border-radius: var(--radius-rail); }
  /* A filter names its machine beside the button: the rail has no room, so the button alone says it, lit. */
  .foot :global(.machines .name) { display: none; }

  @media (max-width: 720px) {
    .app-rail { display: none; }
  }
  /* Still under reduced motion, as Spinner.svelte. */
  @media (prefers-reduced-motion: reduce) { .orbit::before, .sleep .z, .news::after, .unread::after { animation: none; } .sleep .z { opacity: 0.8; } }
  :global(html[data-motion='reduced']) :is(.orbit::before, .sleep .z, .news::after, .unread::after) { animation: none; }
  :global(html[data-motion='reduced']) .sleep .z { opacity: 0.8; }
</style>
