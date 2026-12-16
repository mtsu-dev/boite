<script lang="ts">
  import { Archive, CheckCheck } from '@lucide/svelte';
  import type { ProjectEntry } from '../lib/project-view.svelte';
  import { archiveCount, projectGroupOpen, toggleProjectGroup } from '../lib/project-threads.svelte';
  import { doneFilter } from '../lib/inbox.svelte';
  import { count as formatCount, projectName } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import { recentPreferences } from '../lib/recent.svelte';
  import FailMark from './FailMark.svelte';

  /**
   * A project card's one count: the threads that need the user (`waiting`), on every device, wearing the mark of
   * what they are: the rows' amber dot while one waits on the user's turn (it ranks first), the failure's disc and
   * colour when all of them failed (`failed`: how many of `waiting` are failures). The tooltip names both counts. Each of those rows says "Needs you" itself, so the head says it only while one of them is out of
   * sight (`listed`: how many the card shows as rows; a folded card shows none), or while a list too narrow for the
   * rows' words leaves them their dot alone (ThreadState.svelte `fit`). The tooltip and the accessible name always
   * say it. The working count stands only where no row says it:
   * a folded card, or the fold of working threads (the display menu's grouping), whose toggle it is, so there it
   * stays beside Needs you. The done ones keep a count of their own, the toggle of the card's done fold, unless the
   * display menu's switch already lists every card's done threads. The archived ones keep the last count, the
   * toggle of the card's archived fold under Done.
   * `away`: the machine is not connected; its last known counts stay, the working one without its live colour, the
   * one that asks as Activity and the rail's badge count it.
   * The amber count stands alone in the header: with threads that need the user, the working fold's toggle moves
   * into the card, over the fold it opens (`place="fold"`, a row of its own with the same test id). A narrow sidebar
   * brings the archived count down the same way, over its own fold (`place="archived"`).
   * `worded`: a phone's list, where no pointer shows a tooltip, writes Done and Archived beside their marks.
   */
  let { entry, working, controls, collapsed = false, searching = false, away = false, waiting = 0, failed = 0, listed = 0, place = 'head', worded = false }: {
    entry: ProjectEntry; working: number; controls: string; collapsed?: boolean; searching?: boolean; away?: boolean; waiting?: number; failed?: number; listed?: number; place?: 'head' | 'fold' | 'archived'; worded?: boolean;
  } = $props();
  const grouped = $derived(recentPreferences.groupWorking);
  const open = $derived(!collapsed && !searching && projectGroupOpen(entry, 'working'));
  const failOnly = $derived(failed > 0 && failed >= waiting);
  const name = $derived(projectName(entry.project));
  const waitingLabel = $derived(fill(
    failOnly ? strings.sidebar.projectFailedThreads : failed > 0 ? strings.sidebar.projectMixedThreads : strings.sidebar.projectWaitingThreads,
    { count: String(waiting), waiting: String(waiting - failed), failed: String(failed), project: name }));
  const done = $derived(archiveCount(entry.project, 'done'));
  const doneOpen = $derived(!collapsed && projectGroupOpen(entry, 'done'));
  const doneLabel = $derived(fill(done === 1 ? strings.sidebar.projectDoneThreadsOne : strings.sidebar.projectDoneThreads, { count: String(done), project: name }));
  const archived = $derived(archiveCount(entry.project, 'archived'));
  const archivedOpen = $derived(!collapsed && projectGroupOpen(entry, 'archived'));
  const archivedLabel = $derived(fill(archived === 1 ? strings.sidebar.projectArchivedThreadsOne : strings.sidebar.projectArchivedThreads, { count: String(archived), project: name }));
  const workingLabel = $derived(fill(strings.sidebar.projectWorkingThreads, { count: String(working), project: name }));
</script>

{#snippet workingCounter(fold: boolean)}
  <button type="button" class={fold ? 'ghost fold-toggle' : 'ghost counter working'} class:away class:active={open && grouped} data-testid="project-working-toggle" data-count={working}
    title={workingLabel} aria-label={workingLabel} aria-expanded={fold || grouped ? open : undefined} aria-controls={fold || grouped ? `${controls}-working` : undefined} disabled={searching || (!fold && !grouped)}
    onclick={() => toggleProjectGroup(entry, 'working', collapsed)}>
    <span class="work-ring" aria-hidden="true"></span><span class="ui-label word">{strings.sidebar.workingThreads}</span><span class="ui-label count">{formatCount(working)}</span>
  </button>
{/snippet}

{#if place === 'fold'}
  {#if working > 0 && grouped && waiting > 0 && !collapsed}
    {@render workingCounter(true)}
  {/if}
{:else if place === 'archived'}
  {#if archived > 0 && !collapsed}
    <!-- A sidebar too narrow for a third count in the head: Archived comes down into the card, a row over its fold. -->
    <button type="button" class="ghost fold-toggle archived-fold" class:active={archivedOpen} data-testid="project-archived-fold-toggle" data-count={archived}
      title={archivedLabel} aria-label={archivedLabel} aria-expanded={archivedOpen} aria-controls="{controls}-archived"
      onclick={() => toggleProjectGroup(entry, 'archived', collapsed)}>
      <Archive size={12} aria-hidden="true" /><span class="ui-label">{strings.sidebar.archivedGroup}</span><span class="ui-label count">{formatCount(archived)}</span>
    </button>
  {/if}
{:else}<div class="counters">
  {#if waiting > 0}
    <span class="counter waiting" class:failed={failOnly} data-testid="project-waiting-count" data-count={waiting} data-state={failOnly ? 'error' : 'waiting'} role="img" title={waitingLabel} aria-label={waitingLabel}><span class="mark-word">{#if failOnly}<FailMark />{:else}<span class="dot" aria-hidden="true"></span>{/if}<span class="ui-label word" class:spare={!collapsed && listed >= waiting}>{failOnly ? strings.sidebar.state.error : strings.sidebar.state.waiting}</span></span><span class="ui-label number">{formatCount(waiting)}</span></span>
  {/if}
  {#if working > 0 && waiting === 0 && (grouped || collapsed)}
    {@render workingCounter(false)}
  {/if}
  {#if done > 0 && !doneFilter.shown}
    <button type="button" class="ghost counter done" class:worded class:active={doneOpen} data-testid="project-done-toggle" data-count={done}
      title={doneLabel} aria-label={doneLabel} aria-expanded={doneOpen} aria-controls="{controls}-done"
      onclick={() => toggleProjectGroup(entry, 'done', collapsed)}>
      {#if worded}<span class="mark-word"><CheckCheck size={14} aria-hidden="true" /><span class="ui-label word">{strings.sidebar.doneThreads}</span></span>{:else}<CheckCheck size={14} aria-hidden="true" />{/if}<span class="ui-label">{formatCount(done)}</span>
    </button>
  {/if}
  {#if archived > 0}
    <button type="button" class="ghost counter archived" class:worded class:active={archivedOpen} data-testid="project-archived-toggle" data-count={archived}
      title={archivedLabel} aria-label={archivedLabel} aria-expanded={archivedOpen} aria-controls="{controls}-archived"
      onclick={() => toggleProjectGroup(entry, 'archived', collapsed)}>
      {#if worded}<span class="mark-word"><Archive size={14} aria-hidden="true" /><span class="ui-label word">{strings.sidebar.archivedGroup}</span></span>{:else}<Archive size={14} aria-hidden="true" />{/if}<span class="ui-label">{formatCount(archived)}</span>
    </button>
  {/if}
</div>{/if}

<style>
  .counters { display: flex; flex: none; align-items: center; gap: 2px; }
  /* The card's tag: a count, the details in the tooltip. The user's turn takes the rows' amber, the one mark of
     what needs the user, its word before it in the header's grey. A label, so regular weight; the count a step up.
     The box of the project's "..." beside it, a small ghost icon button grown to the 32 px floor of every icon button
     (controls.css): its height, corner and hover ground. */
  .counter { display: inline-flex; align-items: center; height: 32px; min-width: min-content; padding: 0 8px; gap: 5px; border: none; border-radius: var(--radius-md);
    background: transparent; color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 400; font-variant-numeric: tabular-nums; }
  .counter:disabled { opacity: 1; }
  /* Keep the numbers clear of their neighbours with room for the project's chevron. */
  @container sidebar (max-width: 320px) {
    .counter { padding-inline: 4px; }
  }
  /* With all three counts, keep the same spacing as the sidebar widens. */
  @container sidebar (width > 320px) {
    .counters:has(> :nth-child(3)) .counter { padding-inline: 4px; }
  }
  .waiting .number { margin-left: 4px; color: var(--color-live); font-weight: var(--weight-title); }
  .waiting.failed .number { color: var(--color-danger); }
  /* The word beside the mark the rows wear, so the dot is learned where it is first named. */
  .dot { width: 8px; height: 8px; flex: none; border-radius: var(--radius-full); background: var(--color-live); }
  .counter .word { margin-right: 2px; }
  /* Said by every row that needs the user, so not here, unless the rows drop their word: a row's word gives way under
     a 200 px row in English, 220 px in French (ThreadState.svelte), a 236 or 256 px list, its 36 px of edges around
     the row's text. */
  /* The word gives way whole, never cut, when the head it sits in lets the count shrink (Sidebar.svelte: the project
     name keeps priority). The mark and the word share one wrapping line, its end against the number: short of room,
     the word wraps under a zero-width strut, out of sight, and the mark stays beside the number. */
  .waiting { display: inline-grid; grid-template-columns: auto auto; gap: 0; }
  .mark-word { display: flex; flex-wrap: wrap; justify-content: flex-end; align-items: center; min-width: 12px; height: 32px; overflow: hidden; }
  .mark-word::before { content: ''; width: 0; height: 32px; }
  .waiting .word { margin: 0 2px 0 4px; }
  /* A phone's Done and Archived write their word the same way: it leaves whole before the project's name shrinks. */
  /* Its fixed floor keeps the word out of the count's min-content, so the head can take that room back. */
  .counter.worded { display: inline-grid; grid-template-columns: minmax(14px, max-content) auto; gap: 5px; }
  .worded .mark-word { min-width: 14px; }
  .worded .word { margin: 0 0 0 5px; }
  .spare { display: none; }
  /* Working keeps its word whole and cannot fold it under a strut as above: pressed, its ground would stay as wide as
     the word. So the word leaves at the widths where the rows drop theirs, and the project's name keeps its room. */
  @container sidebar (max-width: 235.98px) {
    .counter .spare { display: block; }
    .working .word { display: none; }
  }
  @container sidebar (max-width: 255.98px) {
    :global(html:lang(fr)) .counter .spare { display: block; }
    :global(html:lang(fr)) .working .word { display: none; }
  }
  /* Archived is the head's last count and the first to give way: under 264 px of list its row comes down into the
     card (`.archived-fold`), so the project's name keeps its room. Off the desktop sidebar (a phone's list), it stays up. */
  .fold-toggle.archived-fold { display: none; }
  @container sidebar (max-width: 263.98px) {
    .counter.archived { display: none; }
    .fold-toggle.archived-fold { display: flex; }
  }
  /* Work: the rows' turning accent arc (ThreadState.svelte), on the same loop. */
  .work-ring { box-sizing: border-box; width: 10px; height: 10px; border: 1.5px solid var(--color-accent); border-top-color: transparent; border-radius: var(--radius-full); animation: spin 0.9s steps(54) infinite var(--loops); }
  /* Offline: the last known count, not live work, so its ring takes the header's grey and stands still. */
  .away .work-ring { border-color: var(--color-muted-foreground); border-top-color: transparent; animation: none; transform: rotate(45deg); }
  .counter:hover:not(:disabled) { background: var(--color-hover); color: var(--color-foreground); }
  /* Open, a count shows it by its fill and its ink, Working, Done and Archived alike, as long as its fold stays open. */
  .counter.active, .counter.active:hover:not(:disabled) { background: var(--color-active); color: var(--color-foreground); }
  /* The working fold's toggle inside the card, a quiet row over the fold, as the group labels read. */
  .fold-toggle { display: flex; align-items: center; gap: 6px; width: 100%; height: 28px; padding: 0 10px; justify-content: flex-start; border-radius: var(--radius-sm);
    color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 500; }
  .fold-toggle .count { margin-left: auto; font-variant-numeric: tabular-nums; }
  .fold-toggle:hover:not(:disabled) { color: var(--color-foreground); }
  .fold-toggle.active, .fold-toggle.active:hover:not(:disabled) { background: var(--color-active); color: var(--color-foreground); }

  /* A phone: the tag a 32px target of its own, and a finger's 44px around it. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .counter { height: 32px; min-width: 32px; justify-content: center; font-size: var(--text-sm); }
    .fold-toggle { height: var(--touch-target); padding: 0 12px; border-radius: 0; font-size: var(--text-sm); }
    button.counter { position: relative; }
    button.counter::after { content: ''; position: absolute; inset: -6px -2px; }
  }
  /* Still under reduced motion, as Spinner.svelte. */
  @media (prefers-reduced-motion: reduce) { .work-ring { animation: none; } }
  :global(html[data-motion='reduced']) .work-ring { animation: none; }
</style>
