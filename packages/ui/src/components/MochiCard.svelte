<script lang="ts">
  import { agentDirectory } from '../lib/agent-directory.svelte';
  import type { AgentMood } from '../lib/agents.svelte';
  import { avatarLit } from '../lib/avatar-lit';
  import { count } from '../lib/format';
  import { longPress } from '../lib/long-press';
  import type { DeskThread, deskRollup } from '../lib/mochi-desk';
  import { atRest, type MochiEntry, type MochiLine } from '../lib/sidebar-mochis';
  import { strings } from '../lib/strings';
  import type { TeamRow } from '../lib/teams.svelte';
  import AgentAvatar from './agents/AgentAvatar.svelte';
  import BuiltinBadge from './agents/BuiltinBadge.svelte';
  import Elapsed from './Elapsed.svelte';
  import FailMark from './FailMark.svelte';
  import MochiDeskRows from './MochiDeskRows.svelte';
  import ProjectRollup from './ProjectRollup.svelte';

  /**
   * One card of the sidebar's Mochis category (SidebarMochis.svelte), in the shape of a project card: its head is the
   * mochi's portrait in its state ring, the state's mark on its corner (the amber dot while it needs the user, the red
   * disc once it failed, the arc while it works), its name and the line its state gives (lib/sidebar-mochis.ts
   * `mochiLine`): what it asks or why it failed comes whole on up to two lines, nothing beside it cutting it. A card at
   * rest with nothing to read is one line: its name, its next wake's routine or Paused, the wake's time kept whole at
   * the right end, the full date under it once the card has the keyboard. The head opens its conversation; a right click or a long
   * press gives the menu the parent draws. Under it, the threads the mochi still handles (MochiDeskRows.svelte),
   * folded as a project's rows fold (`disclosure-fold`) unless the parent unfolds them (`unfolded`): its
   * conversation or one of those threads is on screen. Folded, the head says their most urgent state beside the name,
   * as a folded project does (ProjectRollup.svelte); a card without threads is its head alone.
   */
  let { entry, selected, unread, line, label, title, wake = null, pinned = false, desk, unfolded, rollup, dragging, onopen, onmenu, onkeydown, onpointerdown }: {
    entry: MochiEntry;
    /** Its conversation is the one on screen. */
    selected: boolean;
    unread: number;
    line: MochiLine;
    /** The head's spoken name: name, line, its folded threads' state, unread replies, machine. */
    label: string;
    title?: string;
    /** Its next wake: `short` at the head's right end, `full` (the local date, a remote machine's zone with it) under it in focus. */
    wake?: { at: number; short: string; full: string } | null;
    /** The user pinned it: it sits in the category's first zone. */
    pinned?: boolean;
    desk: DeskThread[];
    /** Its threads show: the one card of the category whose conversation or thread is on screen. */
    unfolded: boolean;
    /** Folded, what its threads do (lib/mochi-desk.ts `deskRollup`). */
    rollup: ReturnType<typeof deskRollup>;
    dragging: boolean;
    onopen: () => void;
    onmenu: (event: MouseEvent) => void;
    onkeydown: (event: KeyboardEvent) => void;
    onpointerdown: (event: PointerEvent) => void;
  } = $props();
  const deskId = $props.id();

  const name = $derived(entry.kind === 'bot' ? entry.bot.row.profile.name : entry.team.team.name);
  const machine = $derived(entry.kind === 'bot' ? entry.bot.machine : entry.team.machine);
  /** At rest with nothing to read: the head is one line. A request, a failure, work or a reply keeps the second. */
  const oneLine = $derived(atRest(entry.state) && !unread);
  /** The line's words on one line, its own when at rest: Idle says nothing a picture at rest does not. */
  const restText = $derived(entry.state === 'paused' ? line.text : wake ? line.text : '');

  function mood(): AgentMood {
    if (entry.state === 'working') return 'working';
    if (entry.state === 'queued') return 'queued';
    if (entry.state === 'waiting') return 'waiting';
    if (entry.state === 'failed') return 'error';
    if (entry.state === 'paused') return 'asleep';
    return unread ? 'unread' : 'idle';
  }
  /** The members as pictures: the bot's own when its machine's bots are read, else the robot its id picks. */
  function pictures({ machine, team }: TeamRow) {
    const profiles = agentDirectory(machine.store).snapshot?.profiles ?? [];
    return team.members.map(member => profiles.find(profile => profile.id === member.botId) ?? { id: member.botId, name: member.name, avatar: '' });
  }
</script>

<li class="mochi-entry card" class:dragging class:selected class:one-line={oneLine} class:pinned data-rail-id={entry.key} data-testid="sidebar-mochi-card" data-pinned={pinned ? 'true' : undefined}>
  <button type="button" class="ghost mochi-head" aria-current={selected ? 'page' : undefined} aria-haspopup="menu" aria-label={label} {title}
    aria-expanded={desk.length ? unfolded : undefined} aria-controls={desk.length ? deskId : undefined}
    aria-keyshortcuts="ArrowUp ArrowDown Home End Shift+F10 ContextMenu"
    data-testid="sidebar-mochi" data-kind={entry.kind} data-state={entry.state}
    data-agent-id={entry.kind === 'bot' ? entry.bot.row.profile.id : undefined} data-team-id={entry.kind === 'team' ? entry.team.team.id : undefined}
    data-machine-id={machine.id}
    data-preload-view={entry.kind === 'bot' ? 'agents' : 'team'} data-preload-thread={(entry.kind === 'bot' ? entry.bot.row.status?.threadId : entry.team.team.threadId) ?? undefined}
    use:longPress {onpointerdown} {onkeydown} onclick={onopen} oncontextmenu={onmenu}>
    <span class="face">
      {#if entry.kind === 'bot'}
        {@const profile = entry.bot.row.profile}
        <AgentAvatar kind="profile" id={profile.id} name={profile.name} avatar={profile.avatar} size={oneLine ? 20 : 26} ring mood={mood()}
          lit={entry.state === 'working' || avatarLit({ open: selected, attention: entry.state === 'waiting', failed: entry.state === 'failed', unread: unread > 0 })} />
      {:else}
        <AgentAvatar kind="team" id={entry.team.team.id} name={entry.team.team.name} members={pictures(entry.team)} size={oneLine ? 20 : 26} squircle lit={avatarLit({ open: selected, unread: unread > 0 })} />
      {/if}
      <!-- The state's mark on the picture's corner: the line beside it keeps the card's width for what it says. -->
      {#if entry.state === 'waiting' || entry.state === 'failed' || entry.state === 'working'}
        <span class="state-mark" data-state={entry.state} data-testid="sidebar-mochi-mark" aria-hidden="true">{#if entry.state === 'waiting'}<span class="dot"></span>{:else if entry.state === 'failed'}<FailMark size={10} />{:else}<span class="work-ring"></span>{/if}</span>
      {/if}
    </span>
    {#if oneLine}
      <span class="who single">
        <span class="name-line"><span class="name">{name}</span>{#if entry.kind === 'bot' && entry.bot.row.profile.builtin}<BuiltinBadge />{/if}{#if rollup && !unfolded}<ProjectRollup {rollup} />{/if}{#if restText}<span class="rest-text" data-tone={line.tone} data-testid="sidebar-mochi-live">{restText}</span>{/if}</span>
        {#if wake}<span class="wake-full" data-testid="sidebar-mochi-wake-full">{wake.full}</span>{/if}
      </span>
    {:else}
      <span class="who">
        <span class="name-line"><span class="name">{name}</span>{#if entry.kind === 'bot' && entry.bot.row.profile.builtin}<BuiltinBadge />{/if}{#if rollup && !unfolded}<ProjectRollup {rollup} />{/if}</span>
        <span class="live" data-tone={line.tone} data-testid="sidebar-mochi-live" title={line.text}><span class="live-text">{line.text}</span>{#if line.since !== null}<span class="live-time">· <Elapsed startedAt={line.since} finishedAt={null} active /></span>{/if}</span>
        {#if wake}<span class="wake-full" data-testid="sidebar-mochi-wake-full">{wake.full}</span>{/if}
      </span>
    {/if}
    {#if wake}<time class="wake" datetime={new Date(wake.at).toISOString()} title={wake.full} data-testid="sidebar-mochi-wake">{wake.short}</time>{/if}
    {#if unread}<span class="unread" data-testid="sidebar-mochi-unread" aria-hidden="true">{entry.kind === 'team' ? '' : unread > 99 ? '99+' : count(unread)}</span>{/if}
  </button>
  {#if desk.length}
    <div id={deskId} class="disclosure-fold" class:open={unfolded} inert={!unfolded}><div><MochiDeskRows threads={desk} {name} /></div></div>
  {/if}
</li>

<style>
  /* A project card's surface (Sidebar.svelte `.project`): no edge of its own, the panel is the one frame. */
  .card { margin-bottom: 6px; padding: 4px; border-radius: var(--radius-lg); background: var(--color-surface); }
  .card.dragging { opacity: 0.55; }
  .mochi-head {
    display: flex;
    align-items: center;
    justify-content: flex-start;
    gap: 9px;
    width: 100%;
    height: auto;
    min-height: 42px;
    padding: 4px 6px;
    border-radius: var(--radius-md);
    text-align: left;
    color: var(--color-foreground);
  }
  .mochi-head:hover:not(:disabled) { background: var(--color-hover); }
  .selected .mochi-head { background: var(--color-active); }
  .mochi-head:active:not(:disabled) { transform: none; }
  .mochi-head:focus-visible { outline-offset: -2px; }
  .face { position: relative; display: inline-flex; flex: none; align-self: flex-start; margin-top: 1px; }
  .one-line .face { align-self: center; margin-top: 0; }
  .face :global(.agent-avatar) { flex: none; }
  .who { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px; }
  .name-line { display: flex; align-items: center; gap: 5px; min-width: 0; }
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--text-sm); font-weight: var(--weight-title); line-height: 1.3; }
  .live { display: flex; gap: 4px; min-width: 0; font-size: var(--text-xs); line-height: 1.35; color: var(--color-muted-foreground); }
  .live-text { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  /* What it asks or why it failed: whole up to two lines, the reason the card is there. */
  .live:is([data-tone='waiting'], [data-tone='failed']) .live-text { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; white-space: normal; overflow-wrap: anywhere; }
  /* A card at rest: one line, its picture a size down, its name then its routine or Paused in the rest ink. */
  .one-line .mochi-head { min-height: 30px; padding-block: 3px; gap: 8px; }
  .rest-text { flex: 0 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--text-xs); color: var(--color-subtle); }
  .card.one-line { margin-bottom: 2px; padding-block: 1px; }
  /* The wake's time owns the head's right end, never cut; its whole date shows under the name once the keyboard is on the card. */
  .wake { flex: none; font-size: var(--text-xs); color: var(--color-muted-foreground); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .wake-full { display: none; font-size: var(--text-xs); line-height: 1.35; color: var(--color-muted-foreground); white-space: normal; overflow-wrap: anywhere; }
  .mochi-head:focus-visible .wake-full { display: block; }
  /* A flex line: the elapsed time is a block label (controls.css), and would drop below the dot. */
  .live-time { flex: none; display: flex; align-items: baseline; gap: 4px; white-space: nowrap; color: var(--color-subtle); font-variant-numeric: tabular-nums; }
  /* What it asks, in the waiting colour; a failure in the danger one. At rest the line steps back. */
  .live[data-tone='waiting'] { color: var(--color-live); }
  .live[data-tone='failed'] { color: var(--color-danger); }
  .live[data-tone='rest'] { color: var(--color-subtle); }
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
  /* The state's mark on the picture's lower right corner, on a disc of the card's ground so it reads over any face. */
  .state-mark { position: absolute; right: -3px; bottom: -3px; display: inline-flex; align-items: center; justify-content: center; width: 12px; height: 12px;
    border-radius: var(--radius-full); background: var(--color-surface); }
  .dot { width: 8px; height: 8px; flex: none; border-radius: var(--radius-full); background: var(--color-live); }
  .work-ring { box-sizing: border-box; width: 8px; height: 8px; border: 1.5px solid var(--color-accent); border-top-color: transparent; border-radius: var(--radius-full); animation: spin 0.9s steps(54) infinite var(--loops); }
  @media (prefers-reduced-motion: reduce) { .work-ring { animation: none; } }
  :global(html[data-motion='reduced']) .work-ring { animation: none; }
</style>
