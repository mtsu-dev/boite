<script module lang="ts">
  /** A phone's Recent filter on the rows at work: how many there are, whether it is on, and its switch. */
  export type AtWork = { count: number; on: boolean; toggle: () => void };
</script>

<script lang="ts">
  import { tick, type Snippet } from 'svelte';
  import { on } from 'svelte/events';
  import { Archive, Check, ChevronDown, ChevronLeft, ChevronRight, Folder, FolderPlus, Layers } from '@lucide/svelte';
  import type { Closing } from '../lib/closing.svelte';
  import { floating } from '../lib/floating';
  import { listedName, workspace } from '../lib/workspace.svelte';
  import { machineFilter } from '../lib/machine-filter.svelte';
  import { projectKey, projectView, type ProjectEntry } from '../lib/project-view.svelte';
  import { recentPreferences } from '../lib/recent.svelte';
  import { categoriesShown } from '../lib/project-categories.svelte';
  import { doneFilter } from '../lib/inbox.svelte';
  import { projectName, shortPath } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import type { Project } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import Menu from './Menu.svelte';
  import ProjectTile from './ProjectTile.svelte';
  import MachineIcon from './MachineIcon.svelte';
  import { openArchived } from '../lib/archived-view.svelte';
  import { moreBelow } from '../lib/scroll-cue';

  /**
   * The display menu over the thread list (DisplayOptions.svelte loads it on
   * its own, out of the entry chunk), one named group after another, each a
   * label over rows of one height: the view (Projects or Recent, on a phone
   * named in its title instead), the project Recent lists, the project
   * order, the machine, what the list folds away (Display), the open project's
   * own rules for finished work behind one row (After work, the project's
   * name beside it: its own page in the menu, so cleanup never sits among the
   * filters), then the two ways out of the list on its last lines, the
   * archive and Add a project. It stays open while the user adjusts it, and
   * closes once the focus leaves it; a display switch says in a line under its
   * name what it does, its tooltip the details. `target` is the project
   * the project section speaks for, owned by `owner`, which may be another
   * machine's Store.
   */
  let { popover, anchor, onclose, entries, target, owner, prefix = '', compact = false, atWork, onaddproject }: {
    popover: Closing;
    anchor: () => HTMLElement | null;
    onclose: (refocus?: boolean) => void;
    entries: ProjectEntry[];
    target: Project | undefined;
    owner: Store;
    prefix?: string;
    /** A phone's menu: its title names the views, and a project's own switches stay on the desktop. */
    compact?: boolean;
    atWork?: AtWork;
    /** Given, the menu ends on Add a project. */
    onaddproject?: () => void;
  } = $props();

  let panel = $state<HTMLDivElement>();
  const uid = $props.id();

  const projects = $derived(workspace.view === 'projects');
  const selected = $derived(projectView.selected(entries));
  const machines = $derived(compact ? [] : workspace.machinesOr(owner));
  const shownMachine = $derived(machineFilter.shown(machines));
  const filterItems = $derived([
    { id: 'all', label: strings.sidebar.allProjects, active: !selected },
    ...entries.map(entry => ({ id: projectKey(entry), label: projectName(entry.project), hint: workspace.machines.length > 1 ? entry.machine.label : shortPath(entry.project.path), title: entry.project.path, clip: true, active: projectKey(entry) === projectView.filter, projectTile: { project: entry.project, store: entry.machine.store } }))
  ]);
  /** The merged-PR switch is the project's, on cores that know it, for a repository the owner controls. */
  const merged = $derived(!compact && target && owner.owner && target.autoArchiveMergedPr !== undefined && target.repository !== false && target.kind !== 'drafts' ? target : null);
  // Both follow the project on screen: the heading names the project a press writes to, and a lost connection disables it.
  const mergedBusy = $derived(merged ? owner.connection !== 'ready' || owner.projectAutoArchiveMergedPrBusy(merged.id) : true);
  /** The worktree removal switch, beside it on cores that know it. */
  const removal = $derived(merged && merged.autoRemoveWorktrees !== undefined ? merged : null);
  const removalBusy = $derived(removal ? owner.connection !== 'ready' || owner.projectAutoRemoveWorktreesBusy(removal.id) : true);
  /** The menu's second page: the project's rules for finished work, reached from its row and left by Back or Escape. */
  let page = $state<'view' | 'after-work'>('view');
  $effect(() => { if ((!merged || !popover.open) && page !== 'view') page = 'view'; });
  async function showPage(next: 'view' | 'after-work'): Promise<void> {
    page = next;
    await tick();
    // The keyboard lands where the eye goes: the page's first switch, or back on the row that opened it.
    panel?.querySelector<HTMLElement>(next === 'after-work' ? '[data-page=after-work] [role=switch]' : '[data-testid$=after-work-entry]')?.focus();
  }

  $effect(() => {
    if (!popover.open) return;
    // The menu takes the keyboard, so Tab reaches its first row and Escape works, without a ring on a row nobody pointed at.
    void tick().then(() => panel?.focus({ preventScroll: true }));
  });

  $effect(() => {
    const node = panel;
    if (!node) return;
    return on(node, 'animationcancel', event => {
      if (event.target !== node) return;
      // A resize can replace the exit animation. A hidden menu cannot finish its exit and would strand the backdrop.
      if (node.checkVisibility?.({ visibilityProperty: true }) === false || !node.getAnimations?.().length) popover.end(event);
    });
  });

  function onkeydown(event: KeyboardEvent): void {
    if (event.key === 'Escape' && popover.open) {
      event.stopPropagation();
      if (page !== 'view') void showPage('view');
      else onclose(true);
      return;
    }
    // Inside a group of choices the arrows move between its options, the radio way.
    if (!(event.target instanceof HTMLElement) || event.target.getAttribute('role') !== 'radio') return;
    if (!['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'].includes(event.key)) return;
    const group = [...(event.target.parentElement?.querySelectorAll<HTMLButtonElement>('[role=radio]') ?? [])];
    const at = group.indexOf(event.target as HTMLButtonElement);
    const next = group[(at + (event.key === 'ArrowUp' || event.key === 'ArrowLeft' ? group.length - 1 : 1)) % group.length];
    event.preventDefault();
    next?.click();
    next?.focus();
  }
  function setView(view: 'projects' | 'recent'): void {
    if (workspace.view === view) return;
    workspace.setView(view);
  }
  function setOrder(order: 'recent' | 'manual'): void {
    if (projectView.order !== order) projectView.toggle(entries);
  }
  /** A project picked in Recent on another machine would list nothing under that machine's filter. */
  function pickMachine(id: string | null): void {
    if (id && selected && selected.machine.id !== id) projectView.pick('all');
    machineFilter.set(id);
  }
  /** Focus goes back to the menu's button first, so the form returns there when it closes. */
  function addProject(): void {
    onclose(true);
    onaddproject?.();
  }
  /** The archive opens in Settings, on the project Recent lists when one is picked, else on the machine the list shows. */
  function showArchived(): void {
    onclose();
    if (selected && !projects) void openArchived(selected.machine.store, selected.project.id);
    else void openArchived(machines.find(machine => machine.id === shownMachine)?.store ?? owner);
  }
</script>

{#snippet choice(value: string, label: string, checked: boolean, onclick: () => void, glyph?: Snippet)}
  <button type="button" role="radio" class="row" class:on={checked} aria-checked={checked} tabindex={checked ? 0 : -1} data-value={value} {onclick}>
    {#if glyph}<span class="glyph" aria-hidden="true">{@render glyph()}</span>{/if}<span class="ui-label">{label}</span>
    <span class="check" aria-hidden="true">{#if checked}<Check size={14} />{/if}</span>
  </button>
{/snippet}

{#snippet toggle(value: string, label: string, checked: boolean, hint: string, onclick: () => void, disabled = false, line?: string)}
  <button type="button" role="switch" class="row" class:on={checked} aria-checked={checked} data-value={value} title={hint} {disabled} {onclick}>
    <span class="words"><span class="ui-label">{label}</span>{#if line}<span class="line" data-testid="display-switch-line">{line}</span>{/if}</span><span class="switch" class:on={checked} aria-hidden="true"></span>
  </button>
{/snippet}

<div
  bind:this={panel}
  class="panel"
  class:closing={popover.closing}
  role="dialog"
  tabindex="-1"
  aria-label={strings.sidebar.groupingOptions}
  data-testid={`${prefix}grouping-options-menu`}
  {onkeydown}
  onfocusout={event => { if (popover.open && event.relatedTarget instanceof Node && !panel?.contains(event.relatedTarget) && !anchor()?.contains(event.relatedTarget)) onclose(); }}
  {@attach moreBelow}
  use:popover.attach
  use:floating={{ anchor, placement: 'bottom', align: 'end', cap: 640, dismiss: () => onclose() }}
  onanimationend={popover.end}
>
  {#if page === 'after-work' && merged}
    {@const project = merged}
    <!-- The project's rules for finished work, a page of its own: its name heads it, Back returns to the view's choices. -->
    <section class="group" data-page="after-work" data-testid={`${prefix}after-work`}>
      <button type="button" class="row back" data-testid={`${prefix}after-work-back`} onclick={() => void showPage('view')}>
        <span class="glyph" aria-hidden="true"><ChevronLeft size={16} /></span><span class="ui-label">{strings.sidebar.groupingOptions}</span>
      </button>
      <h3 class="ui-label project" id="{uid}-after-work"><ProjectTile {project} store={owner} size={14} /><span>{fill(strings.sidebar.afterWorkOf, { project: projectName(project) })}</span></h3>
      <div role="group" aria-labelledby="{uid}-after-work">
        {@render toggle('merged', strings.sidebar.autoArchiveMergedPr, project.autoArchiveMergedPr === true, strings.sidebar.autoArchiveMergedPrHint,
          () => { if (!mergedBusy) void owner.setProjectAutoArchiveMergedPr(project.id, !project.autoArchiveMergedPr); }, mergedBusy)}
        {#if removal}
          {@render toggle('auto-remove-worktrees', strings.sidebar.autoRemoveWorktrees, removal.autoRemoveWorktrees === true, strings.sidebar.autoRemoveWorktreesHint,
            () => { if (!removalBusy) void owner.setProjectAutoRemoveWorktrees(removal.id, !removal.autoRemoveWorktrees); }, removalBusy)}
        {/if}
      </div>
    </section>
  {:else}
  <!-- A phone names both views in its title (ViewSwitch.svelte); the desktop head holds Back and Forward instead. -->
  {#if !compact}
    <section class="group">
      <h3 class="ui-label" id="{uid}-view">{strings.sidebar.displayView}</h3>
      <div role="radiogroup" aria-labelledby="{uid}-view" data-testid={`${prefix}view-switch`} data-view={workspace.view}>
        {@render choice('view:projects', strings.sidebar.projectsView, projects, () => setView('projects'))}
        {@render choice('view:recent', strings.sidebar.recentView, !projects, () => setView('recent'))}
      </div>
    </section>
  {/if}
  {#if !projects && entries.length}
    <!-- The project Recent lists: its own menu, so a long list of projects scrolls there and not here. -->
    <section class="group">
      <h3 class="ui-label">{strings.sidebar.filterProject}</h3>
      <div class="filter">
        <Menu items={filterItems} onpick={key => projectView.pick(key)} label={strings.sidebar.filterProject} placement="bottom" variant="text" testid={`${prefix}project-filter`}>
          <span class="glyph">{#if selected}<ProjectTile project={selected.project} store={selected.machine.store} size={16} />{:else}<Folder size={16} />{/if}</span><span class="ui-label">{selected ? projectName(selected.project) : strings.sidebar.allProjects}</span><ChevronDown size={14} />
        </Menu>
      </div>
    </section>
  {/if}
  {#if projects && entries.length}
    <section class="group">
      <h3 class="ui-label" id="{uid}-order">{strings.sidebar.displayOrder}</h3>
      <div role="radiogroup" aria-labelledby="{uid}-order" data-testid={`${prefix}project-sort`} data-order={projectView.order}>
        {@render choice('order:recent', strings.sidebar.recentOrder, projectView.order === 'recent', () => setOrder('recent'))}
        {@render choice('order:manual', strings.sidebar.customOrder, projectView.order === 'manual', () => setOrder('manual'))}
      </div>
    </section>
  {/if}
  {#if machines.length > 1}
    <section class="group">
      <h3 class="ui-label" id="{uid}-machine">{strings.machines.filter}</h3>
      <div role="radiogroup" aria-labelledby="{uid}-machine" data-testid={`${prefix}machine-filter`}>
        {#snippet every()}<Layers size={16} />{/snippet}
        {@render choice('machine:all', strings.machines.all, shownMachine === null, () => pickMachine(null), every)}
        {#each machines as machine (machine.id)}
          {#snippet glyph()}<MachineIcon icon={machine.icon} os={machine.store.core?.os} size={16} />{/snippet}
          {@render choice(`machine:${machine.id}`, listedName(machine), shownMachine === machine.id, () => pickMachine(machine.id), glyph)}
        {/each}
      </div>
    </section>
  {/if}
  <section class="group">
    <h3 class="ui-label">{strings.sidebar.filterDisplay}</h3>
    {#if atWork && atWork.count > 0}
      <button type="button" role="switch" class="row" class:on={atWork.on} aria-checked={atWork.on} data-value="at-work" data-testid={`${prefix}at-work`} title={strings.mobile.atWorkFilter} onclick={atWork.toggle}>
        <span class="ui-label">{fill(strings.mobile.atWork, { count: String(atWork.count) })}</span><span class="switch" class:on={atWork.on} aria-hidden="true"></span>
      </button>
    {/if}
    {@render toggle('working', strings.sidebar.groupWorkingRow, recentPreferences.groupWorking, strings.settings.groupWorkingThreadsHint,
      () => recentPreferences.setGroupWorking(!recentPreferences.groupWorking), false, strings.sidebar.groupWorkingLine)}
    {@render toggle('done', strings.sidebar.showDoneRow, doneFilter.shown, strings.sidebar.showDoneHint, () => doneFilter.set(!doneFilter.shown), false, strings.sidebar.showDoneLine)}
    <!-- With project categories in the custom order the user's categories replace the Inactive and No conversations folds: no switch that would do nothing. -->
    {#if projects && !categoriesShown()}
      {@render toggle('other', strings.sidebar.groupIdleRow, recentPreferences.groupOtherProjects, strings.settings.groupOtherProjectsHint,
        () => recentPreferences.setGroupOtherProjects(!recentPreferences.groupOtherProjects), false, strings.sidebar.groupIdleLine)}
    {/if}

  </section>
  {#if merged}
    {@const project = merged}
    {@const on = [project.autoArchiveMergedPr === true, removal?.autoRemoveWorktrees === true].filter(Boolean).length}
    <!-- The project's rules for finished work behind one row, so the view's choices stay together above it. -->
    <section class="group">
      <button type="button" class="row after-work" aria-haspopup="true" data-testid={`${prefix}after-work-entry`} title={strings.sidebar.afterWorkHint} onclick={() => void showPage('after-work')}>
        <span class="glyph" aria-hidden="true"><ProjectTile {project} store={owner} size={16} /></span>
        <span class="after-work-words"><span class="ui-label">{strings.sidebar.afterWork}</span><span class="ui-label project-name">{projectName(project)}</span></span>
        <span class="after-work-count ui-label" data-testid={`${prefix}after-work-count`}>{fill(strings.sidebar.afterWorkOn, { count: String(on) })}</span>
        <span class="check" aria-hidden="true"><ChevronRight size={14} /></span>
      </button>
    </section>
  {/if}
  <!-- The ways out of the list: the archive, which takes the list's place, and a new project. -->
  {#if entries.length || onaddproject}
  <section class="group">
    {#if entries.length}
      <button type="button" class="row" data-testid={`${prefix}archived-entry`} onclick={showArchived}>
        <span class="glyph" aria-hidden="true"><Archive size={16} /></span><span class="ui-label">{strings.settings.archived.heading}</span><span class="check" aria-hidden="true"><ChevronRight size={14} /></span>
      </button>
    {/if}
    {#if onaddproject}
      <button type="button" class="row" data-testid="add-project" data-preload-view="project" onclick={addProject}>
        <span class="glyph" aria-hidden="true"><FolderPlus size={16} /></span><span class="ui-label">{strings.sidebar.addProject}</span>
      </button>
    {/if}
  </section>
  {/if}
  {/if}
</div>

<style>
  /* The app's menu (Menu.svelte): its surface, edge and shadow. Groups of rows, each under its label, a hairline
     between two groups; every row 32 px with the same 10 px sides, its glyph in a 16 px slot, its mark or switch
     at the right end. */
  .panel {
    width: min(256px, calc(100vw - 24px));
    max-height: min(640px, calc(100dvh - 80px));
    overflow-x: hidden;
    overflow-y: auto;
    padding: 6px;
    display: flex;
    flex-direction: column;
    background: var(--overlay-surface);
    border: 1px solid var(--overlay-edge);
    border-radius: var(--radius-overlay);
    box-shadow: var(--shadow-overlay);
    font-size: var(--text-sm);
    z-index: 40;
    animation: pop var(--dur-2) var(--ease-out-quint);
    transform-origin: top right;
    outline: none;
  }
  .panel > * { flex: none; }
  .panel.closing { animation-name: pop-out; pointer-events: none; }
  .group { display: flex; flex-direction: column; gap: 1px; }
  .group + .group { margin-top: 6px; padding-top: 6px; border-top: 1px solid var(--color-border); }
  /* A group's label: a step under the rows in size and ink, on the rows' text edge. */
  h3 {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    padding: 6px 10px 4px;
    color: var(--color-muted-foreground);
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.01em;
  }
  h3.project span { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    height: 32px;
    padding: 0 10px;
    border: none;
    border-radius: var(--radius-overlay-row);
    background: transparent;
    color: var(--color-foreground);
    font-size: var(--text-sm);
    font-weight: 500;
    text-align: left;
    transition: background var(--dur-1) var(--ease-out-quint);
  }
  .row .ui-label { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  /* A switch's label may run to two lines rather than lose its end: a project's switches have long names. */
  .row[role='switch'] { height: auto; min-height: 32px; padding-block: 6px; line-height: 1.3; }
  .row[role='switch'] .ui-label { white-space: normal; }
  .words { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px; }
  /* What a display switch does, a line under its name in the quiet ink: a phone has no tooltip. */
  .line { color: var(--color-muted-foreground); font-size: 12px; font-weight: 400; white-space: normal; }
  .row:hover:not(:disabled), .row:focus-visible { background: var(--color-hover); }
  .row:active:not(:disabled) { transform: none; background: var(--color-active); }
  .row:disabled { opacity: 0.55; }
  /* The After work row: the word over the project it speaks for, how many of its rules are on, then the way in. */
  .row.after-work { height: auto; min-height: 40px; padding-block: 5px; }
  .after-work-words { display: flex; flex: 1; flex-direction: column; min-width: 0; gap: 1px; }
  .after-work-words .ui-label { flex: none; }
  .after-work-words .project-name { color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 400; }
  .row .after-work-count { flex: none; color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 400; }
  .row.back { color: var(--color-muted-foreground); }
  /* The picked choice shows by its fill and its tick. */
  .row.on[role='radio'] { background: var(--color-active); }
  .glyph, .check { display: inline-flex; flex: none; align-items: center; justify-content: center; }
  .glyph { width: 16px; color: var(--color-muted-foreground); }
  .row.on .glyph, .row:hover .glyph { color: var(--color-foreground); }
  .check { width: 14px; color: var(--color-muted-foreground); }
  .row.on .check { color: var(--color-foreground); }
  /* The app's one switch (app.css), a size down for a menu row. */
  .switch { --switch-width: 28px; --switch-height: 16px; flex: none; pointer-events: none; }
  /* The project picker reads as a row of the menu: same height, sides and glyph slot, its chevron at the end. */
  .filter :global(.menu) { display: flex; min-width: 0; }
  .filter :global(.trigger) { width: 100%; min-width: 0; height: 32px; padding: 0 10px; justify-content: flex-start; gap: 10px; border-radius: var(--radius-overlay-row); font-size: var(--text-sm); font-weight: 500; color: var(--color-foreground); background: var(--color-hover); }
  .filter :global(.trigger:hover) { background: var(--color-active); }
  .filter :global(.trigger .ui-label) { flex: 1; min-width: 0; text-align: left; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .filter :global(.trigger svg) { flex: none; color: var(--color-muted-foreground); }
  /* Close in the same tick on desktop and mobile when motion is reduced. A desktop exit must not
     survive long enough to acquire a sheet backdrop after the viewport changes. */
  @media (prefers-reduced-motion: reduce) {
    .panel.closing { animation: none !important; }
    .row, .switch, .switch::after { transition: none; }
  }
  :global(html[data-motion='reduced']) .panel.closing { animation: none !important; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .panel { width: auto; padding: 8px 6px max(8px, env(safe-area-inset-bottom)); }
    .row, .filter :global(.trigger) { height: var(--touch-target); }
    .row[role='switch'] { min-height: var(--touch-target); }
  }
</style>
